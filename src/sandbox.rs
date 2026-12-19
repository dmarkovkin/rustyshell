//! Runs a workspace's terminals in a sandbox.
//!
//! All terminals belong to one user, so only the operating system can keep them apart. Inside
//! a sandbox a program sees the system read-only, its project folder, and a private home. The
//! real home, other terminals, other processes and session sockets do not exist there.
//!
//! The project is at every path that leads to it outside, and the folders above it are empty
//! and read-only: a write that misses the project fails instead of making a copy nobody sees.
//!
//! A workspace that asks for a sandbox never falls back to running without one.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::link;
use crate::terminal::Launch;

#[path = "sandbox_paths.rs"]
mod paths;
#[path = "sandbox_windows.rs"]
pub mod windows;
use paths::check_project;
pub use paths::{check_project_folder, check_read_only_path, check_writable_folder};

/// How much a workspace's terminals are shut off.
///
/// The aliases read the names of earlier versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Isolation {
    /// Terminals run as ordinary user processes.
    #[default]
    #[serde(alias = "open")]
    Full,
    /// A sandbox with network access, which agents need to reach their services.
    #[serde(alias = "box")]
    Sandbox,
    /// A sandbox without network access.
    #[serde(alias = "sealed")]
    Offline,
}

impl Isolation {
    pub const ALL: [Self; 3] = [Self::Full, Self::Sandbox, Self::Offline];

    /// The level a new workspace starts with: the safest one that can run here.
    pub fn for_new_workspace() -> Self {
        if Self::available().contains(&Self::Sandbox) { Self::Sandbox } else { Self::Full }
    }

    /// The levels this system can run. Sandboxes are built with Linux namespaces, and on
    /// Windows with MXC's process containers where the system has them.
    pub fn available() -> &'static [Self] {
        if cfg!(target_os = "linux") || (cfg!(windows) && windows::available()) { &Self::ALL } else { &[Self::Full] }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Sandbox => "sandbox",
            Self::Offline => "offline",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Full => "all your files",
            Self::Sandbox => "project folder only",
            Self::Offline => "project only, no network",
        }
    }
}

/// What a workspace's sandbox may reach beyond its project.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Access {
    /// A Docker socket that passes only requests that keep containers inside the sandbox's
    /// folders, see [`crate::docker`]. Offline workspaces never get it: containers have network.
    pub docker: bool,
    /// Folders outside the project the sandbox may change.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub writable: Vec<PathBuf>,
    /// Destinations the sandbox may not reach, though it has network.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocked: Vec<crate::network_rules::Block>,
    /// Whether a Windows sandbox with network reaches the local network too, and machines there
    /// reach servers it runs. A Linux sandbox shares the host's network, local network included.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub local_network: bool,
    /// Whether a Windows sandbox with network reaches servers on this computer's own loopback
    /// address, such as a local model server, and they reach servers it runs. A Linux sandbox
    /// shares the host's network, loopback included.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub localhost: bool,
}

impl Access {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether a workspace at `isolation` gets the Docker socket.
    pub fn docker_at(&self, isolation: Isolation) -> bool {
        self.docker && isolation == Isolation::Sandbox
    }
}

/// Everything a sandbox is built from.
pub struct Policy<'a> {
    pub isolation: Isolation,
    pub project: &'a Path,
    /// The user's real home, which the private one replaces.
    pub real_home: &'a Path,
    /// The folder that appears as the home inside.
    pub private_home: &'a Path,
    /// The folders of the application's settings and of the private homes, which no sandbox
    /// may reach as a whole.
    pub settings: &'a [PathBuf],
    /// Paths the user chose to share, read-only.
    pub read_only: &'a [PathBuf],
    /// Folders of this workspace the sandbox may change besides the project.
    pub writable: &'a [PathBuf],
    /// The folder of the workspace's Docker proxy outside, shown read-only.
    pub docker: Option<&'a Path>,
    /// Variables the launch passes in. Nothing else crosses the boundary.
    pub env: &'a [(String, String)],
    /// The workspace's variables, set last. Their references read the environment made inside,
    /// so `PATH=$PATH:/x` extends the sandbox's own `PATH`.
    pub variables: &'a [crate::environment::Variable],
    /// Destinations a sandbox with network may not reach.
    pub blocked: &'a [crate::network_rules::Block],
    /// Whether a Windows sandbox with network reaches the local network.
    pub local_network: bool,
    /// Whether a Windows sandbox with network reaches this computer's loopback address.
    pub localhost: bool,
    /// The terminal's link folder and this program, for `rustyshell-link` and `rustyshell-usage`,
    /// both shown read-only.
    pub link: Option<LinkMount<'a>>,
}

#[derive(Debug, Clone, Copy)]
pub struct LinkMount<'a> {
    pub folder: &'a Path,
    pub command: &'a Path,
}

/// Why a Linux sandbox with blocked addresses does not start: it shares the host's network.
pub const BLOCKS_NEED_WINDOWS: &str =
    "Only Windows sandboxes can block addresses so far. Remove them in the workspace's access window, or choose offline.";

/// System folders shared read-only. The ones missing on a system are skipped.
const SYSTEM_FOLDERS: [&str; 3] = ["/usr", "/etc", "/opt"];
/// Top-level names that are links into /usr on most systems.
const SYSTEM_LINKS: [&str; 4] = ["/bin", "/sbin", "/lib", "/lib64"];
/// Name resolution often lives here, behind a link in /etc.
const RESOLVER_FOLDER: &str = "/run/systemd/resolve";
const PASSED_VARIABLES: [&str; 3] = ["LANG", "LC_ALL", "LC_CTYPE"];
/// The internal command line that starts a sandbox: `--restricted-launch SCOPE BWRAP PROGRAM...`,
/// and on Windows `--restricted-launch` alone.
pub const RESTRICTED_LAUNCH: &str = "--restricted-launch";
/// The launcher's `SCOPE`: with network, where Landlock must close abstract sockets, or without.
pub const SCOPED: &str = "scoped";
pub const UNSCOPED: &str = "unscoped";
/// The variable that carries the sandbox's arguments to the launcher, as a JSON list. They hold
/// the values of the workspace's variables, and a command line is readable by every user of the
/// computer, while a process's environment is readable by its own user only.
pub const ARGUMENTS_VARIABLE: &str = "RUSTYSHELL_SANDBOX_ARGUMENTS";

/// The user's real home, which sandboxes replace.
pub fn real_home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Whether a sandbox of a workspace can see `path`: in the system's folders, the project, the
/// workspace's writable folders or the paths shared read-only. The home inside is the private
/// one, so a folder of the real home is out of sight unless shared.
pub fn shows(path: &Path, project: &Path, writable: &[PathBuf], read_only: &[PathBuf]) -> bool {
    let within = |folder: &Path| {
        if cfg!(windows) {
            let lower = |path: &Path| PathBuf::from(path.display().to_string().to_lowercase());
            lower(path).starts_with(lower(folder))
        } else {
            path.starts_with(folder)
        }
    };
    let system: Vec<PathBuf> = if cfg!(windows) {
        // What every AppContainer reads, and the folders of the tools on `PATH`, shared with each.
        let folders = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "CommonProgramFiles"].iter().filter_map(std::env::var_os);
        let tools = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect::<Vec<_>>()).unwrap_or_default();
        folders.map(PathBuf::from).chain(tools).collect()
    } else {
        SYSTEM_FOLDERS.iter().chain(&SYSTEM_LINKS).map(PathBuf::from).collect()
    };
    let mut shown = system.iter().map(PathBuf::as_path).chain([project]).chain(writable.iter().map(PathBuf::as_path)).chain(read_only.iter().map(PathBuf::as_path));
    shown.any(within)
}

fn text(path: &Path) -> Result<&str, String> {
    path.to_str().ok_or_else(|| format!("Path is not UTF-8: {}", path.display()))
}

fn add(arguments: &mut Vec<String>, values: &[&str]) {
    arguments.extend(values.iter().map(|value| (*value).to_owned()));
}

fn system_arguments(arguments: &mut Vec<String>) {
    for folder in SYSTEM_FOLDERS {
        add(arguments, &["--ro-bind-try", folder, folder]);
    }
    for name in SYSTEM_LINKS {
        match std::fs::read_link(name) {
            Ok(target) => {
                if let Some(target) = target.to_str() {
                    add(arguments, &["--symlink", target, name]);
                }
            }
            Err(_) => add(arguments, &["--ro-bind-try", name, name]),
        }
    }
    add(arguments, &["--proc", "/proc", "--dev", "/dev"]);
    add(arguments, &["--tmpfs", "/tmp", "--tmpfs", "/var", "--tmpfs", "/run"]);
    add(arguments, &["--ro-bind-try", RESOLVER_FOLDER, RESOLVER_FOLDER]);
}

/// The variables every sandbox starts with. Nothing is inherited: the application's environment
/// may hold tokens and socket paths.
fn environment(home: &str, linked: bool) -> Vec<(String, String)> {
    let path = format!("{home}/.local/bin:{home}/.cargo/bin:/usr/local/bin:/usr/bin");
    let path = if linked { format!("{}:{path}", link::SANDBOX_BIN) } else { path };
    let mut env = vec![("HOME".to_owned(), home.to_owned()), ("PATH".to_owned(), path)];
    env.extend([("TERM", "xterm-256color"), ("COLORTERM", "truecolor")].map(|(name, value)| (name.to_owned(), value.to_owned())));
    env.extend(PASSED_VARIABLES.iter().filter_map(|name| std::env::var(name).ok().map(|value| ((*name).to_owned(), value))));
    if let Ok(user) = std::env::var("USER") {
        env.extend([("USER".to_owned(), user.clone()), ("LOGNAME".to_owned(), user)]);
    }
    env
}

/// The arguments for `bwrap`, up to and excluding the command.
pub fn arguments(policy: &Policy<'_>) -> Result<Vec<String>, String> {
    check_project(policy)?;
    // Without a filter here, starting would quietly let the sandbox reach them.
    if policy.isolation == Isolation::Sandbox && !policy.blocked.is_empty() {
        return Err(BLOCKS_NEED_WINDOWS.to_owned());
    }
    let (project, home) = (text(policy.project)?, text(policy.real_home)?);
    let mut arguments = Vec::new();

    add(&mut arguments, &["--unshare-user", "--unshare-pid", "--unshare-ipc", "--unshare-uts"]);
    add(&mut arguments, &["--unshare-cgroup-try", "--disable-userns", "--die-with-parent"]);
    add(&mut arguments, &["--hostname", "sandbox"]);
    if policy.isolation == Isolation::Offline {
        add(&mut arguments, &["--unshare-net"]);
    }

    system_arguments(&mut arguments);
    add(&mut arguments, &["--bind", text(policy.private_home)?, home]);
    // The layers go first, so the project's folders are made in them, and turn read-only last.
    let spellings = paths::spellings(policy.project, policy.real_home);
    let writable: Vec<(&Path, Vec<PathBuf>)> =
        policy.writable.iter().map(|folder| (folder.as_path(), paths::spellings(folder, policy.real_home))).collect();
    let every: Vec<PathBuf> = spellings.iter().chain(writable.iter().flat_map(|(_, spellings)| spellings)).cloned().collect();
    let layers = paths::layers(&every, policy.real_home);
    for layer in &layers {
        add(&mut arguments, &["--tmpfs", text(layer)?]);
    }
    for path in policy.read_only {
        let path = text(path)?;
        add(&mut arguments, &["--ro-bind-try", path, path]);
    }
    for spelling in &spellings {
        add(&mut arguments, &["--bind", project, text(spelling)?]);
    }
    for (folder, spellings) in &writable {
        for spelling in spellings {
            add(&mut arguments, &["--bind", text(folder)?, text(spelling)?]);
        }
    }
    add(&mut arguments, &["--chdir", project]);
    for layer in &layers {
        add(&mut arguments, &["--remount-ro", text(layer)?]);
    }
    if let Some(mount) = policy.link {
        // Read-only: the sandbox reaches the socket the application puts there and nothing else.
        let command = format!("{}/{}", link::SANDBOX_BIN, link::COMMAND);
        add(&mut arguments, &["--ro-bind", text(mount.folder)?, link::SANDBOX_FOLDER]);
        add(&mut arguments, &["--ro-bind", text(mount.command)?, &command]);
        let usage_command = format!("{}/{}", link::SANDBOX_BIN, crate::usage::COMMAND);
        add(&mut arguments, &["--ro-bind", text(mount.command)?, &usage_command]);
        // The one place there a sandbox may write: its Claude Code's usage, for the status bar.
        let usage = format!("{}/{}", link::SANDBOX_FOLDER, crate::usage::FOLDER);
        add(&mut arguments, &["--bind-try", text(&mount.folder.join(crate::usage::FOLDER))?, &usage]);
    }
    if let Some(folder) = policy.docker {
        // Read-only, as the link's: connecting to a socket needs no write access to its folder.
        let socket = format!("{}/{}", crate::docker::SANDBOX_FOLDER, crate::docker::SOCKET);
        add(&mut arguments, &["--ro-bind", text(folder)?, crate::docker::SANDBOX_FOLDER]);
        // Where tools look for the socket when DOCKER_HOST is not set.
        add(&mut arguments, &["--symlink", &socket, "/run/docker.sock", "--symlink", &socket, "/var/run/docker.sock"]);
    }
    let mut env = environment(home, policy.link.is_some());
    if policy.docker.is_some() {
        env.push(("DOCKER_HOST".to_owned(), format!("unix://{}/{}", crate::docker::SANDBOX_FOLDER, crate::docker::SOCKET)));
    }
    if policy.link.is_some() {
        env.push((link::SOCKET_VARIABLE.to_owned(), format!("{}/{}", link::SANDBOX_FOLDER, link::SOCKET)));
        let usage = format!("{}/{}/{}", link::SANDBOX_FOLDER, crate::usage::FOLDER, crate::usage::FILE);
        env.push((crate::usage::VARIABLE.to_owned(), usage));
    }
    for (name, value) in policy.env {
        env.retain(|(other, _)| other != name);
        env.push((name.clone(), value.clone()));
    }
    crate::environment::apply(policy.variables, &mut env, crate::environment::host_variable, false);
    add(&mut arguments, &["--clearenv"]);
    for (name, value) in &env {
        add(&mut arguments, &["--setenv", name, value]);
    }
    Ok(arguments)
}

#[cfg(unix)]
fn find_bubblewrap() -> Result<PathBuf, String> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths)
        .map(|folder| folder.join("bwrap"))
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| "Isolation needs bubblewrap (bwrap), which is not installed.".to_owned())
}

#[cfg(not(unix))]
fn find_bubblewrap() -> Result<PathBuf, String> {
    Err("Isolation is not available on this system yet.".to_owned())
}

#[cfg(unix)]
fn make_private_folder(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let describe = |error: std::io::Error| format!("Cannot prepare {}: {error}", path.display());
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path).map_err(describe)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(describe)
}

#[cfg(not(unix))]
fn make_private_folder(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|error| format!("Cannot prepare {}: {error}", path.display()))
}

/// Finds the login shell in a `passwd` file, the same one ordinary terminals start.
#[cfg(unix)]
fn shell_in_passwd(passwd: &str, uid: u32) -> Option<String> {
    passwd.lines().find_map(|line| {
        let fields: Vec<&str> = line.split(':').collect();
        let matches = fields.get(2)?.parse::<u32>().ok()? == uid;
        matches.then(|| fields.get(6).map(|shell| (*shell).to_owned())).flatten()
    })
}

#[cfg(unix)]
pub fn login_shell() -> String {
    use std::os::unix::fs::MetadataExt;
    let uid = std::fs::metadata("/proc/self").map(|metadata| metadata.uid());
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    uid.ok()
        .and_then(|uid| shell_in_passwd(&passwd, uid))
        .filter(|shell| !shell.is_empty())
        .or_else(|| std::env::var("SHELL").ok())
        .unwrap_or_else(|| "/bin/sh".to_owned())
}

#[cfg(not(unix))]
pub fn login_shell() -> String {
    "powershell.exe".to_owned()
}

/// An empty home makes zsh open its setup wizard, which ignores everything but three keys
/// and looks like a dead keyboard. An existing file is left alone.
///
/// Sandboxes change this home, so a link placed there must not lead the write outside: the
/// file is only ever created new, which fails on any existing name, broken links included.
fn prepare_private_home(home: &Path) -> Result<(), String> {
    use std::io::Write;
    make_private_folder(home)?;
    let startup_file = home.join(".zshrc");
    let describe = |error: std::io::Error| format!("Cannot prepare {}: {error}", startup_file.display());
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&startup_file) {
        Ok(mut file) => file.write_all(b"# Created by rustyshell.\n").map_err(describe),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(describe(error)),
    }
}

/// Turns a launch into the same launch inside a sandbox.
pub fn wrap(launch: Launch, policy: &Policy<'_>) -> Result<Launch, String> {
    if cfg!(windows) {
        return windows::wrap(launch, policy);
    }
    let bubblewrap = find_bubblewrap()?;
    prepare_private_home(policy.private_home)?;
    let mut arguments = arguments(policy)?;
    let bubblewrap = text(&bubblewrap)?.to_owned();
    let (program, program_arguments) = launch.program.unwrap_or((login_shell(), Vec::new()));
    let directory = Some(policy.project.to_path_buf());

    // The tests' own binary is no launcher. An offline sandbox needs no scope, so there it
    // starts directly, with its arguments on the command line.
    if cfg!(test) && policy.isolation == Isolation::Offline {
        arguments.push("--".to_owned());
        arguments.push(program);
        arguments.extend(program_arguments);
        return Ok(Launch { program: Some((bubblewrap, arguments)), directory, env: Vec::new() });
    }

    // Without a shared network there are no outside abstract sockets to reach.
    let scope = if policy.isolation == Isolation::Offline { UNSCOPED } else { SCOPED };
    let this = crate::executable::launcher().map_err(|error| error.to_string())?;
    let mut launcher = vec![RESTRICTED_LAUNCH.to_owned(), scope.to_owned(), bubblewrap, program];
    launcher.extend(program_arguments);
    let arguments = serde_json::to_string(&arguments).map_err(|error| error.to_string())?;
    Ok(Launch {
        program: Some((text(&this)?.to_owned(), launcher)),
        directory,
        env: vec![(ARGUMENTS_VARIABLE.to_owned(), arguments)],
    })
}

/// Hands `arguments` to `bwrap` through a descriptor it reads them from, and returns what its
/// command line names instead. The descriptor stays open for the program that replaces this one.
#[cfg(target_os = "linux")]
pub fn arguments_descriptor(arguments: &[String]) -> std::io::Result<i32> {
    use std::io::{Seek, Write};
    use std::os::fd::{FromRawFd, IntoRawFd};

    // SAFETY: a terminated name and no flags; the result is a new descriptor or -1. Without
    // the close-on-exec flag it reaches `bwrap`, which is the point.
    let descriptor = unsafe { libc::memfd_create(c"rustyshell-sandbox".as_ptr(), 0) };
    if descriptor < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the descriptor was just returned to us and is owned by nothing else.
    let mut file = unsafe { std::fs::File::from_raw_fd(descriptor) };
    for argument in arguments {
        file.write_all(argument.as_bytes())?;
        file.write_all(&[0])?;
    }
    file.rewind()?;
    Ok(file.into_raw_fd())
}

#[cfg(all(test, target_os = "linux"))]
#[path = "sandbox_tests.rs"]
mod tests;
