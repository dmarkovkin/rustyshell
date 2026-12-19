//! Sandboxes on Windows, built with Microsoft Execution Containers (MXC).
//!
//! A terminal runs this program as a launcher in its pseudo console. The launcher asks MXC for
//! a process container (an AppContainer whose file and network access the system grants from
//! a policy, without changing the files' permissions) and starts the shell in it, sharing the
//! console. MXC does not yet attach a process container to a pseudo console of its own.
//!
//! Inside, the shell reaches the system's folders read-only, the project, its private home,
//! the tools on `PATH` read-only, and nothing else of the user's profile. Its environment is
//! built here; nothing of the application's crosses over.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Isolation, Policy, paths, text};
use crate::link;
use crate::terminal::Launch;

/// What the launcher hands to MXC, carried to it in [`super::ARGUMENTS_VARIABLE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub command_line: String,
    pub directory: String,
    pub env: Vec<(String, String)>,
    pub read_only: Vec<String>,
    pub writable: Vec<String>,
    pub network: bool,
    /// Destinations a sandbox with network may not reach.
    #[serde(default)]
    pub blocked: Vec<crate::network_rules::Block>,
    /// Whether the sandbox reaches the local network, and is reached from it.
    #[serde(default)]
    pub local_network: bool,
    /// Whether the sandbox reaches servers on this computer's loopback address, and is reached
    /// from there.
    #[serde(default)]
    pub localhost: bool,
}

/// Variables of the system that tell programs where Windows and its programs are. None of them
/// leads into the user's profile.
const SYSTEM_VARIABLES: [&str; 20] = [
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "OS",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_IDENTIFIER",
    "PROCESSOR_LEVEL",
    "PROCESSOR_REVISION",
    "NUMBER_OF_PROCESSORS",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "CommonProgramFiles",
    "CommonProgramFiles(x86)",
    "CommonProgramW6432",
    "ProgramData",
    "USERNAME",
    "COMPUTERNAME",
];

/// Quotes one argument so that the C runtime's parser reads it back unchanged.
pub fn quote(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '\n', '\u{b}', '"']) {
        return argument.to_owned();
    }
    let mut quoted = String::from("\"");
    let mut backslashes = 0;
    for character in argument.chars() {
        match character {
            '\\' => backslashes += 1,
            '"' => {
                quoted.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                quoted.push('"');
                backslashes = 0;
            }
            _ => {
                quoted.extend(std::iter::repeat_n('\\', backslashes));
                quoted.push(character);
                backslashes = 0;
            }
        }
    }
    quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
    quoted.push('"');
    quoted
}

/// The program is always quoted: the command prompt runs it from a variable, and takes an
/// unquoted path there with its arguments for one name. Windows paths hold no quotes.
fn command_line(program: &str, arguments: &[String]) -> String {
    std::iter::once(format!("\"{program}\"")).chain(arguments.iter().map(|argument| quote(argument))).collect::<Vec<_>>().join(" ")
}

/// The folders on `PATH` and of known toolchains, which a sandbox reads to run its tools. One a
/// sandbox may not read, such as the home itself, is left out rather than stopping the start.
fn tool_folders(policy: &Policy<'_>, extra: &[String]) -> Vec<String> {
    let mut folders: Vec<String> = extra.to_vec();
    if let Some(path) = std::env::var_os("PATH") {
        folders.extend(std::env::split_paths(&path).map(|folder| folder.display().to_string()));
    }
    folders.retain(|folder| {
        let path = Path::new(folder);
        !folder.is_empty() && path.is_dir() && paths::check_read_only_path(path, policy.real_home, policy.settings).is_ok()
    });
    folders
}

/// Folders of the private home where installers put their commands and then add them to the
/// user's `PATH`. A sandbox cannot write the user's `PATH`, which lives in the registry, so the
/// ones that exist go on its `PATH` when it starts.
const INSTALLED_TOOL_FOLDERS: [&str; 10] = [
    ".local\\bin",
    ".pi\\agent\\bin",
    "AppData\\Roaming\\npm",
    "AppData\\Local\\pi-node\\current",
    "AppData\\Local\\pnpm",
    ".cargo\\bin",
    ".bun\\bin",
    ".deno\\bin",
    "go\\bin",
    "scoop\\shims",
];

/// Variables Windows sets anew for every process container, to a folder of its own named by a
/// new identifier each time, so that what is kept there is gone in the next terminal.
const REPLACED_VARIABLES: [&str; 3] = ["LOCALAPPDATA", "TEMP", "TMP"];

/// The variable that carries the shell's command line past the command prompt.
const COMMAND_VARIABLE: &str = "RUSTYSHELL_SANDBOX_COMMAND";

/// The copy of a variable Windows replaces, which survives into the container.
fn kept(name: &str) -> String {
    format!("RUSTYSHELL_SANDBOX_KEEP_{name}")
}

/// The variable that names the file a running container keeps open in its own folder.
const LOCK_VARIABLE: &str = "RUSTYSHELL_SANDBOX_LOCK";

/// The command line that puts back the variables Windows replaces and then runs `command`.
/// The command prompt carries them, and reads the values and `command` with delayed expansion,
/// which reads no `&`, `^`, `%` or quote in what it expands. The command's variable stays.
///
/// First it makes the container's own folder, which Windows names but does not make: programs
/// that ask Windows for the local application folder, PowerShell among them, get none without
/// it and write into the working folder instead. While the command runs the prompt keeps a file
/// open there, which keeps [`remove_stale_containers`] away from it.
fn restoring_command_line(env: &mut Vec<(String, String)>, command: &str) -> String {
    let mut steps = vec![format!(
        "set \"{LOCK_VARIABLE}=nul\"&(if /i \"!LOCALAPPDATA:~-3!\"==\"\\AC\" mkdir \"!LOCALAPPDATA!\" >nul 2>nul&set \"{LOCK_VARIABLE}=!LOCALAPPDATA!\\..\\{CONTAINER_LOCK}\")"
    )];
    for name in REPLACED_VARIABLES {
        let Some(value) = env.iter().find(|(other, _)| other.eq_ignore_ascii_case(name)).map(|(_, value)| value.clone()) else { continue };
        let copy = kept(name);
        steps.push(format!("set \"{name}=!{copy}!\"&set \"{copy}=\""));
        env.push((copy, value));
    }
    env.push((COMMAND_VARIABLE.to_owned(), command.to_owned()));
    steps.push(format!("(set \"{LOCK_VARIABLE}=\"&!{COMMAND_VARIABLE}!) 9>\"!{LOCK_VARIABLE}!\""));
    let prompt = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".to_owned());
    format!("{} /d /v:on /s /c \"{}\"", quote(&prompt), steps.join("&"))
}

/// The file a running container keeps open in the folder above its own.
const CONTAINER_LOCK: &str = "running";

/// Removes the folders of containers that ended, which Windows names anew for each one under
/// `Packages` and nobody removes when a terminal is closed. A running container's folder holds
/// an open file, so it cannot be renamed, and stays.
fn remove_stale_containers(packages: &Path) {
    let Ok(entries) = std::fs::read_dir(packages) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.starts_with("sandbox.{") || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let stale = if name.ends_with(".stale") { entry.path() } else { packages.join(format!("{name}.stale")) };
        if stale == entry.path() || std::fs::rename(entry.path(), &stale).is_ok() {
            let _ = std::fs::remove_dir_all(&stale);
        }
    }
}

/// Puts a folder of the private home in place, as programs expect it to exist.
fn home_folder(home: &Path, relative: &str) -> Result<String, String> {
    let folder = home.join(relative);
    std::fs::create_dir_all(&folder).map_err(|error| format!("Cannot prepare {}: {error}", folder.display()))?;
    Ok(text(&folder)?.to_owned())
}

/// The plan of a sandbox for `program`, from the workspace's policy. `tools` are the folders of
/// toolchains the caller found besides those on `PATH`.
pub fn plan(policy: &Policy<'_>, program: &str, arguments: &[String], tools: &[String]) -> Result<Plan, String> {
    paths::check_project(policy)?;
    if policy.docker.is_some() {
        return Err("Docker is not available in sandboxes on Windows.".to_owned());
    }
    let home = text(policy.private_home)?.to_owned();
    let roaming = home_folder(policy.private_home, "AppData\\Roaming")?;
    let local = home_folder(policy.private_home, "AppData\\Local")?;
    let temporary = home_folder(policy.private_home, "AppData\\Local\\Temp")?;
    // Asked for the documents folder, Windows answers only when it exists.
    home_folder(policy.private_home, "Documents")?;

    let mut read_only: Vec<String> = Vec::new();
    let mut writable = vec![text(policy.project)?.to_owned(), home.clone()];
    for folder in policy.writable {
        writable.push(text(folder)?.to_owned());
    }
    for path in policy.read_only {
        read_only.push(text(path)?.to_owned());
    }
    read_only.extend(tool_folders(policy, tools));

    let mut env: Vec<(String, String)> = SYSTEM_VARIABLES
        .iter()
        .filter_map(|name| std::env::var(name).ok().map(|value| ((*name).to_owned(), value)))
        .collect();
    let mut path = std::env::var("PATH").unwrap_or_default();
    // What installers put on the user's PATH, which a sandbox cannot change, comes first.
    let installed: Vec<String> = INSTALLED_TOOL_FOLDERS
        .iter()
        .map(|relative| policy.private_home.join(relative))
        .filter(|folder| folder.is_dir())
        .map(|folder| text(&folder).map(str::to_owned))
        .collect::<Result<_, _>>()?;
    if !installed.is_empty() {
        path = format!("{};{path}", installed.join(";"));
    }
    if let Some(mount) = policy.link {
        // The commands are scripts that start this program, which must be readable too.
        let commands = text(mount.command)?;
        path = format!("{commands};{path}");
        read_only.push(commands.to_owned());
        if let Ok(program) = crate::executable::installed() {
            read_only.push(text(&program)?.to_owned());
        }
        // Writable, unlike on Linux: a Windows socket is a file that connecting must open for
        // writing, and the usage file is written there as well. The folder is this terminal's.
        writable.push(text(mount.folder)?.to_owned());
        env.push((link::SOCKET_VARIABLE.to_owned(), text(&mount.folder.join(link::SOCKET))?.to_owned()));
        let usage = mount.folder.join(crate::usage::FOLDER).join(crate::usage::FILE);
        env.push((crate::usage::VARIABLE.to_owned(), text(&usage)?.to_owned()));
    }
    let (drive, rest) = home.split_at(home.find('\\').unwrap_or(0));
    let pi_folder = format!("{home}\\.pi\\agent");
    env.extend(
        [
            ("PATH", path.as_str()),
            ("HOME", home.as_str()),
            ("USERPROFILE", home.as_str()),
            ("HOMEDRIVE", drive),
            ("HOMEPATH", rest),
            ("APPDATA", roaming.as_str()),
            ("LOCALAPPDATA", local.as_str()),
            ("TEMP", temporary.as_str()),
            ("TMP", temporary.as_str()),
            // Pi's installer finds its folder from the profile of the user's account, which
            // is the real one and closed. Pi itself finds the same folder from `USERPROFILE`.
            ("PI_CODING_AGENT_DIR", &pi_folder),
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
        ]
        .map(|(name, value)| (name.to_owned(), value.to_owned())),
    );
    // The workspace's own come last, so they win.
    for (name, value) in policy.env {
        env.retain(|(other, _)| !other.eq_ignore_ascii_case(name));
        env.push((name.clone(), value.clone()));
    }
    crate::environment::apply(policy.variables, &mut env, crate::environment::host_variable, true);
    let mut seen = std::collections::HashSet::new();
    read_only.retain(|path| !writable.contains(path) && seen.insert(path.to_ascii_lowercase()));
    let command_line = restoring_command_line(&mut env, &command_line(program, arguments));
    // Windows names the containers' folders from the local application folder they start with,
    // which may be the workspace's own; only those in the private home are this program's.
    if let Some((_, local)) = env.iter().find(|(name, _)| name.eq_ignore_ascii_case("LOCALAPPDATA"))
        && Path::new(local).starts_with(policy.private_home)
    {
        remove_stale_containers(&Path::new(local).join("Packages"));
    }

    Ok(Plan {
        command_line,
        directory: text(policy.project)?.to_owned(),
        env,
        read_only,
        writable,
        network: policy.isolation == Isolation::Sandbox,
        blocked: if policy.isolation == Isolation::Sandbox { policy.blocked.to_vec() } else { Vec::new() },
        local_network: policy.isolation == Isolation::Sandbox && policy.local_network,
        localhost: policy.isolation == Isolation::Sandbox && policy.localhost,
    })
}

/// Turns a launch into the same launch inside a process container.
pub fn wrap(launch: Launch, policy: &Policy<'_>) -> Result<Launch, String> {
    super::prepare_private_home(policy.private_home)?;
    let (program, arguments) = launch.program.unwrap_or((super::login_shell(), Vec::new()));
    let plan = plan(policy, &program, &arguments, &known_tool_folders())?;
    let this = crate::executable::launcher().map_err(|error| error.to_string())?;
    let plan = serde_json::to_string(&plan).map_err(|error| error.to_string())?;
    // This program is a window program, which the pseudo console does not take in. The command
    // prompt does, waits for it, and lends it its console. The launcher's command line comes in a
    // variable, as the prompt reads quotes in its own way.
    let launcher = format!("{} {}", quote(text(&this)?), super::RESTRICTED_LAUNCH);
    let prompt = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".to_owned());
    Ok(Launch {
        program: Some((prompt, vec!["/d".to_owned(), "/c".to_owned(), format!("%{LAUNCHER_VARIABLE}%")])),
        directory: Some(policy.project.to_path_buf()),
        env: vec![(super::ARGUMENTS_VARIABLE.to_owned(), plan), (LAUNCHER_VARIABLE.to_owned(), launcher)],
    })
}

/// The variable that carries the launcher's command line to the command prompt.
const LAUNCHER_VARIABLE: &str = "RUSTYSHELL_SANDBOX_LAUNCHER";

/// Toolchains MXC knows besides `PATH`, such as `%LOCALAPPDATA%\Programs`.
#[cfg(windows)]
fn known_tool_folders() -> Vec<String> {
    use mxc_sdk::v1::policy::filesystem::{ToolsPolicyContainerType, ToolsPolicyOptions, available_tools_policy, user_profile_policy};
    let options = ToolsPolicyOptions { container_type: Some(ToolsPolicyContainerType::ProcessContainer) };
    let mut folders = available_tools_policy(None, options).readonly_paths;
    folders.extend(user_profile_policy(None).readonly_paths);
    folders
}

#[cfg(not(windows))]
fn known_tool_folders() -> Vec<String> {
    Vec::new()
}

/// Whether this system has MXC's process containers. Asked once: the answer comes from the
/// system's libraries, which do not change while the program runs.
#[cfg(windows)]
pub fn available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| mxc_sdk::v1::probe(None).is_ok_and(|output| output.tier.is_some()))
}

#[cfg(not(windows))]
pub fn available() -> bool {
    false
}

/// The request MXC gets for a plan.
#[cfg(windows)]
pub fn request(plan: Plan) -> mxc_sdk::v1::ContainerRequest {
    use mxc_sdk::v1::policy::{NetworkAction, NetworkEgressPolicy, NetworkIngressPolicy, NetworkPolicy, UiPolicy};
    use mxc_sdk::v1::{ContainerRequest, Containment, FilesystemPolicy};

    let filesystem =
        FilesystemPolicy { readwrite_paths: plan.writable, readonly_paths: plan.read_only, denied_paths: Vec::new(), clear_policy_on_exit: None };
    let network = if plan.network {
        // A blocked destination stays closed whatever else would allow it.
        let deny = (!plan.blocked.is_empty()).then(|| plan.blocked.iter().map(deny_rule).collect());
        // An AppContainer reaches the local network only with the capability that also lets
        // machines there connect to it, which MXC gives with incoming connections. The blocked
        // destinations stay closed with it.
        // Windows keeps a container off the computer's loopback address unless it is let in
        // there on its own, local network or not.
        let allow = |on: bool| on.then_some(NetworkAction::Allow);
        let ingress = (plan.local_network || plan.localhost)
            .then(|| NetworkIngressPolicy { default: allow(plan.local_network), host_loopback: allow(plan.localhost) });
        NetworkPolicy { egress: Some(NetworkEgressPolicy { default: Some(NetworkAction::Allow), deny, ..Default::default() }), ingress, ..Default::default() }
    } else {
        NetworkPolicy {
            egress: Some(NetworkEgressPolicy { default: Some(NetworkAction::Deny), ..Default::default() }),
            ingress: Some(NetworkIngressPolicy { default: Some(NetworkAction::Deny), host_loopback: Some(NetworkAction::Deny) }),
            ..Default::default()
        }
    };
    ContainerRequest {
        filesystem: Some(filesystem),
        network: Some(network),
        // PowerShell does not start without a desktop. The clipboard and input stay closed.
        ui: Some(UiPolicy { disable: false, ..Default::default() }),
        containment: Containment::Process,
        working_directory: Some(plan.directory),
        environment: Some(plan.env),
        inherit_default_environment: Some(false),
        ..ContainerRequest::new(plan.command_line)
    }
}

/// The rule that keeps a sandbox from `block`. MXC's exceptions inside a rule are not used: a
/// Windows container ignores them and blocks the whole range.
#[cfg(windows)]
fn deny_rule(block: &crate::network_rules::Block) -> mxc_sdk::v1::policy::NetworkRulePolicy {
    use crate::network_rules::Protocol;
    use mxc_sdk::v1::policy::{NetworkPeerPolicy, NetworkPortPolicy, NetworkProtocol, NetworkRulePolicy};
    let to = block.network.map(|(address, bits)| vec![NetworkPeerPolicy { cidr: format!("{address}/{bits}"), except: None }]);
    let ports = block.ports.map(|(protocol, range)| {
        let protocol = match protocol {
            Protocol::Tcp => NetworkProtocol::Tcp,
            Protocol::Udp => NetworkProtocol::Udp,
            Protocol::Any => NetworkProtocol::Any,
        };
        vec![NetworkPortPolicy { protocol: Some(protocol), port: range.map(|(first, _)| first), end_port: range.filter(|(first, last)| first != last).map(|(_, last)| last) }]
    });
    NetworkRulePolicy { to, ports }
}

/// Becomes the sandbox: starts the plan in the environment in a process container that shares
/// this console, and ends with the shell's exit code.
#[cfg(windows)]
pub fn run_launcher() -> std::process::ExitCode {
    use mxc_sdk::v1::{SpawnExtendedOptions, SpawnStdio, WaitResult};

    let fail = |reason: &str| {
        eprintln!("rustyshell: cannot start the sandbox: {reason}");
        std::process::ExitCode::FAILURE
    };
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};

    /// Ctrl+C and Ctrl+Break in the terminal are for the shell, and would otherwise end this
    /// process, and with it every process in the container. Closing the terminal still ends it.
    /// A handler, unlike ignoring the keys, is not passed on to the shell.
    unsafe extern "system" fn keep_running(event: u32) -> i32 {
        i32::from(event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT)
    }

    // SAFETY: the console is the command prompt's, which is the terminal's, and the handler is
    // a function that lives as long as the program.
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return fail("it has no console");
        }
        SetConsoleCtrlHandler(Some(keep_running), 1);
    }
    let plan = std::env::var(super::ARGUMENTS_VARIABLE).ok().and_then(|plan| serde_json::from_str::<Plan>(&plan).ok());
    let Some(plan) = plan else { return fail("its plan is missing") };
    let mut options = SpawnExtendedOptions::default();
    options.stdio = SpawnStdio::Inherit;
    let mut process = match mxc_sdk::v1::spawn_with_extended_options(request(plan), options) {
        Ok(process) => process,
        Err(error) => return fail(&error.to_string()),
    };
    match process.wait() {
        Ok(WaitResult::Exited(code)) => std::process::exit(code),
        Ok(other) => fail(&format!("{other:?}")),
        Err(error) => fail(&error.to_string()),
    }
}

#[cfg(test)]
#[path = "sandbox_windows_tests.rs"]
mod tests;
