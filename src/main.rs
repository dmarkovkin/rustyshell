// A window application on Windows: without this, a console opens next to the window.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod activity;
mod background;
mod app;
mod changes;
mod awake;
mod completion;
mod data_folders;
mod docker;
mod environment;
mod executable;
#[cfg(windows)]
mod fonts;
mod folder_dialog;
mod git;
mod graph;
mod keys;
mod library;
mod link;
mod look;
mod network_rules;
#[cfg(target_os = "linux")]
mod landlock;
mod opener;
mod ports;
mod preview;
mod sandbox;
mod sftp;
mod shells;
mod ssh;
mod ssh_agent;
mod ssh_config;
mod store;
mod sudo;
mod tabs;
mod terminal;
mod tile;
#[cfg(test)]
mod test_folder;
mod untrusted;
mod usage;

use std::process::ExitCode;
use std::sync::Mutex;

use app::App;
use iced::window;
use store::Store;
use terminal::Launch;

/// Reads `-e PROGRAM [ARGS...]`, the only command-line option.
fn parse_launch() -> Result<Launch, String> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        None => Ok(Launch::default()),
        Some("-e") => {
            let program = args.next().ok_or("-e needs a program")?;
            Ok(Launch { program: Some((program, args.collect())), directory: None, env: Vec::new() })
        }
        Some(other) => Err(format!("unknown argument: {other}")),
    }
}

const ICON: &[u8] = include_bytes!("../assets/icon.png");

fn window_icon() -> Option<window::Icon> {
    let image = image::load_from_memory(ICON).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    window::icon::from_rgba(image.into_raw(), width, height).ok()
}

/// Without the system's frame, the application draws its own, see `app::window_frame`.
fn window_settings(own_frame: bool) -> window::Settings {
    window::Settings {
        size: iced::Size::new(1000.0, 620.0),
        icon: window_icon(),
        decorations: !own_frame,
        // A close is asked about first while terminals are open.
        exit_on_close_request: false,
        // A window without the system's frame keeps its shadow and round corners.
        #[cfg(windows)]
        platform_specific: window::settings::PlatformSpecific {
            undecorated_shadow: true,
            corner_preference: window::settings::platform::CornerPreference::Round,
            ..Default::default()
        },
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            // Wayland finds the icon through the desktop entry with this name.
            application_id: "rustyshell".to_owned(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn run(launch: Launch) -> Result<(), String> {
    #[cfg(windows)]
    fonts::choose_monospace();
    let store = Store::in_user_config()?;
    let saves = store.saves();
    let app = App::new(launch, store);
    let links = app.link_folder();
    let window = window_settings(app.own_frame());
    let app = Mutex::new(Some(app));
    // iced accepts a reusable boot function, but boots only once.
    let boot = move || {
        let app = app.lock().ok().and_then(|mut app| app.take()).expect("single boot");
        let task = app.initial_task();
        (app, task)
    };
    let result = iced::application(boot, App::update, App::view)
        .title(App::title)
        .subscription(App::subscription)
        .theme(App::theme)
        .style(App::style)
        .window(window)
        .run()
        .map_err(|error| error.to_string());
    // The window is gone, but its last changes may still wait to be written. The sockets and
    // files of its terminals have nobody left to serve.
    saves.flush();
    let _ = std::fs::remove_dir_all(links);
    result
}

/// Becomes the sandbox: `bwrap` with the arguments the environment carries, then the program
/// to run inside. Under `scoped` the Landlock restriction is put in place first, before anything
/// inside runs.
#[cfg(target_os = "linux")]
fn run_restricted(mut arguments: impl Iterator<Item = String>) -> ExitCode {
    use std::os::unix::process::CommandExt;

    let fail = |reason: &str| {
        eprintln!("rustyshell: cannot start the sandbox: {reason}");
        ExitCode::FAILURE
    };
    let (Some(scope), Some(bubblewrap)) = (arguments.next(), arguments.next()) else {
        return fail("the launch is incomplete");
    };
    match scope.as_str() {
        sandbox::SCOPED => {
            if let Err(error) = landlock::scope_to_this_process() {
                return fail(&format!("it cannot be restricted: {error}"));
            }
        }
        sandbox::UNSCOPED => {}
        _ => return fail("the launch is not understood"),
    }
    let listed = std::env::var(sandbox::ARGUMENTS_VARIABLE).ok().and_then(|list| serde_json::from_str::<Vec<String>>(&list).ok());
    let Some(listed) = listed else { return fail("its arguments are missing") };
    let descriptor = match sandbox::arguments_descriptor(&listed) {
        Ok(descriptor) => descriptor,
        Err(error) => return fail(&error.to_string()),
    };
    let error = std::process::Command::new(&bubblewrap)
        .args(["--args", &descriptor.to_string(), "--"])
        .args(arguments)
        .env_remove(sandbox::ARGUMENTS_VARIABLE)
        .exec();
    fail(&format!("{bubblewrap}: {error}"))
}

/// The arguments of `command`, when this program was started under that name or with `word`
/// first: `rustyshell-link list` and `rustyshell link list` are the same.
fn arguments_of(command: &str, word: &str) -> Option<Vec<String>> {
    let mut arguments = std::env::args();
    let program = arguments.next().unwrap_or_default();
    let name = std::path::Path::new(&program).file_stem().map(|stem| stem.to_string_lossy().into_owned());
    let rest: Vec<String> = arguments.collect();
    if name.as_deref() == Some(command) {
        return Some(rest);
    }
    (rest.first().map(String::as_str) == Some(word)).then(|| rest[1..].to_vec())
}

fn main() -> ExitCode {
    if let Some(arguments) = arguments_of(link::COMMAND, "link") {
        return link::client::run(&arguments);
    }
    if let Some(arguments) = arguments_of(usage::COMMAND, usage::WORD) {
        return usage::run(&arguments);
    }
    #[cfg(target_os = "linux")]
    {
        let mut arguments = std::env::args().skip(1);
        if arguments.next().as_deref() == Some(sandbox::RESTRICTED_LAUNCH) {
            return run_restricted(arguments);
        }
    }
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some(sandbox::RESTRICTED_LAUNCH) {
        return sandbox::windows::run_launcher();
    }
    match parse_launch().and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rustyshell: {error}");
            show_error(&error);
            ExitCode::FAILURE
        }
    }
}

/// Shows why the window did not open to a user who started it from a menu or a shortcut, where
/// nothing shows what it prints.
#[cfg(unix)]
fn show_error(message: &str) {
    use std::io::IsTerminal;
    if std::io::stderr().is_terminal() {
        return;
    }
    let mut kdialog = std::process::Command::new("kdialog");
    kdialog.args(["--title", "rustyshell", "--error", message]);
    let mut zenity = std::process::Command::new("zenity");
    zenity.args(["--error", "--no-markup", "--title", "rustyshell", "--text", message]);
    for mut dialog in [kdialog, zenity] {
        if dialog.status().is_ok() {
            return;
        }
    }
}

#[cfg(windows)]
fn show_error(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (text, title) = (wide(message), wide("rustyshell"));
    // SAFETY: both strings are zero-terminated and outlive the call; no owner window.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
}
