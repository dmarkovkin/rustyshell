//! SSH bookmarks. The system's `ssh` does the connecting and asks for any password itself,
//! so this program neither speaks its protocol nor sees a credential.
//!
//! On Unix a terminal's `ssh` also offers its connection at a socket. The file panel and new
//! ports go over it, so nobody signs in twice. Whoever reaches such a socket can run programs on
//! the server, so it lies in the settings folder, which no sandbox sees.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::ports::Forward;
use crate::sftp::channel::Ways;
use crate::ssh_config::SshConfig;

/// The longest path of a socket `ssh` can open: the system takes 104 bytes at least, and `ssh`
/// adds 17 of its own while it makes one.
const MAX_SOCKET: usize = 86;
/// How many seconds of silence make `ssh` ask the server whether it is still there. After three
/// questions without an answer the connection is given up, and the user can connect again.
const ALIVE: u32 = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshBookmark {
    /// A host, `user@host`, or a name from `~/.ssh/config`.
    pub destination: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// A private key to sign in with. Without one, `ssh` tries its standard names and agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<PathBuf>,
    /// The ports its terminals forward.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forwards: Vec<Forward>,
}

/// What a terminal's `ssh` does besides connecting.
#[derive(Debug, Default)]
pub struct Extras {
    /// Where it offers its connection to others.
    pub socket: Option<PathBuf>,
    pub forwards: Vec<Forward>,
    /// Whether it watches that the server is still there.
    pub watch: bool,
}

impl Extras {
    /// What suits the user's own settings, which come first: whoever set up shared connections
    /// or the watching of them keeps their ways.
    pub fn suiting(config: &SshConfig, socket: PathBuf, forwards: Vec<Forward>) -> Self {
        Self {
            socket: (shares_connections() && !config.mentions("control") && fits_socket(&socket)).then_some(socket),
            forwards,
            watch: !config.mentions("serveralive"),
        }
    }
}

/// OpenSSH for Windows cannot share a connection.
const fn shares_connections() -> bool {
    cfg!(unix)
}

/// `ssh` gives `%`, `$` and `~` in the path of a socket a meaning.
fn fits_socket(path: &Path) -> bool {
    path.is_absolute() && path.to_str().is_some_and(|text| text.len() <= MAX_SOCKET && !text.contains(['%', '$', '~']))
}

/// The socket as an argument.
fn at_socket(socket: &Path) -> [String; 2] {
    ["-S".to_owned(), socket.display().to_string()]
}

pub fn valid_destination(destination: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '@');
    // A leading dash would turn the value into an option such as -oProxyCommand.
    !destination.is_empty() && !destination.starts_with('-') && destination.chars().all(allowed)
}

impl SshBookmark {
    /// Reads `host`, `user@host` or `user@host:port`.
    pub fn parse(input: &str) -> Result<Self, String> {
        let input = input.trim();
        let (destination, port) = match input.rsplit_once(':') {
            Some((destination, port)) => {
                let port = port.parse::<u16>().map_err(|_| "Invalid port.".to_owned())?;
                (destination, Some(port))
            }
            None => (input, None),
        };
        if port == Some(0) {
            return Err("Invalid port.".to_owned());
        }
        if !valid_destination(destination) {
            return Err("Use host, user@host or user@host:port.".to_owned());
        }
        Ok(Self { destination: destination.to_owned(), port, key: None, forwards: Vec::new() })
    }

    /// The name shown for the bookmark.
    pub fn label(&self) -> String {
        match self.port {
            Some(port) => format!("{}:{port}", self.destination),
            None => self.destination.clone(),
        }
    }

    /// The arguments that say where to and with which key.
    pub fn login(&self) -> Vec<String> {
        let mut arguments = Vec::new();
        if let Some(port) = self.port {
            arguments.extend(["-p".to_owned(), port.to_string()]);
        }
        // Only this key is offered, so a server that allows a few attempts is not used up first.
        if let Some(key) = &self.key {
            arguments.extend(["-i".to_owned(), key.display().to_string(), "-o".to_owned(), "IdentitiesOnly=yes".to_owned()]);
        }
        arguments
    }

    /// The program and arguments a terminal connects with.
    pub fn command(&self, extras: &Extras) -> (String, Vec<String>) {
        let mut arguments = self.login();
        if extras.watch {
            arguments.extend(["-o".to_owned(), format!("ServerAliveInterval={ALIVE}")]);
        }
        if let Some(socket) = &extras.socket {
            arguments.push("-M".to_owned());
            arguments.extend(at_socket(socket));
        }
        arguments.extend(extras.forwards.iter().flat_map(Forward::arguments));
        // Everything after `--` is the destination, whatever it looks like.
        arguments.extend(["--".to_owned(), self.destination.clone()]);
        ("ssh".to_owned(), arguments)
    }

    /// The commands that carry the server's files: with a connection of its own, and over the
    /// first of `sockets` that is there. They ask nothing: nobody would see the question.
    pub fn files(&self, sockets: &[PathBuf]) -> Ways {
        let Some(socket) = sockets.iter().find(|socket| socket.exists()) else { return Ways { own: self.carrier(&[]), shared: None } };
        // A key in a device waits for a touch, which nobody would know of.
        let own = self.carrier(&["-o".to_owned(), "PubkeyAcceptedAlgorithms=-sk-*".to_owned()]);
        Ways { own, shared: Some(self.carrier(&at_socket(socket))) }
    }

    fn carrier(&self, more: &[String]) -> Command {
        let mut command = crate::background::command("ssh");
        // Nor does a server on the way there, whose `ssh` is not told of the settings below.
        command.env("SSH_ASKPASS_REQUIRE", "never").args(self.login());
        let settings = [
            "BatchMode=yes",
            "ConnectTimeout=15",
            "ServerAliveInterval=15",
            // It must not become the connection others share, as it comes and goes.
            "ControlMaster=no",
            "LogLevel=ERROR",
            // What the user's settings add for terminals.
            "ClearAllForwardings=yes",
            "ForwardAgent=no",
            "ForwardX11=no",
            "PermitLocalCommand=no",
            "RemoteCommand=none",
            "RequestTTY=no",
        ];
        for setting in settings {
            command.args(["-o", setting]);
        }
        command.args(more).args(["-s", "--", &self.destination, "sftp"]);
        command
    }

    /// Has the `ssh` behind `socket` forward a port from now on, or no longer.
    pub fn change_port(&self, socket: &Path, forward: &Forward, open: bool) -> Result<(), String> {
        let mut command = crate::background::command("ssh");
        command.args(at_socket(socket)).args(["-O", if open { "forward" } else { "cancel" }]).args(forward.arguments());
        command.args(["--", &self.destination]).stdin(std::process::Stdio::null());
        let output = command.output().map_err(|error| format!("Cannot run ssh: {error}."))?;
        if output.status.success() {
            return Ok(());
        }
        Err(crate::sftp::process::explain(&String::from_utf8_lossy(&output.stderr)).unwrap_or_else(|| "ssh could not change the port.".to_owned()))
    }
}

/// Why `ssh` would pass over this key without asking for its passphrase, if it would.
/// It skips a private key others may read with only a short warning, then tries other ways
/// in or gives up, so a key under a passphrase seems to be ignored.
pub fn key_problem(key: &Path) -> Option<String> {
    if !key.is_file() {
        return Some(format!("The key {} is not there.", key.display()));
    }
    platform::key_problem(key)
}

#[cfg(unix)]
mod platform {
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    /// The rule of OpenSSH's `sshkey_perm_ok`: a key of one's own that others may use at all.
    pub fn key_problem(key: &Path) -> Option<String> {
        let metadata = std::fs::metadata(key).ok()?;
        // SAFETY: `getuid` cannot fail.
        let own = metadata.uid() == unsafe { libc::getuid() };
        let mode = metadata.mode() & 0o777;
        (own && mode & 0o077 != 0).then(|| {
            format!(
                "ssh refuses the key {}: others may read it (mode {mode:o}). Keep it to yourself: chmod 600 \"{}\"",
                key.display(),
                key.display()
            )
        })
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, CopySid, DACL_SECURITY_INFORMATION, EqualSid, GetLengthSid, GetAce, GetTokenInformation, IsWellKnownSid,
        LookupAccountSidW, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser,
        WinBuiltinAdministratorsSid, WinLocalSystemSid,
    };
    use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// The rule of Win32-OpenSSH's `check_secure_file_permission` for private keys: the owner
    /// is the user, SYSTEM or Administrators, and no one else is let in at all.
    pub fn key_problem(key: &Path) -> Option<String> {
        let user_sid = current_user()?;
        let user: PSID = user_sid.as_ptr().cast_mut().cast();
        let path: Vec<u16> = key.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut owner: PSID = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: the path is zero-terminated; the outputs are written by the call, and the
        // descriptor is freed below.
        let status = unsafe {
            GetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &raw mut owner,
                std::ptr::null_mut(),
                &raw mut dacl,
                std::ptr::null_mut(),
                &raw mut descriptor,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        // SAFETY: the SIDs point into the descriptor, which lives until it is freed below.
        let trusted = |sid: PSID| unsafe {
            IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0 || IsWellKnownSid(sid, WinLocalSystemSid) != 0 || EqualSid(sid, user) != 0
        };
        let shown = key.display();
        let problem = if owner.is_null() || !trusted(owner) {
            let name = account(owner);
            Some(format!(
                "ssh refuses the key {shown}: it belongs to {name}. Make it yours: icacls \"{shown}\" /setowner \"%USERNAME%\""
            ))
        } else if dacl.is_null() {
            Some(format!("ssh refuses the key {shown}: everyone may read it. {}", keep_to_yourself(&shown.to_string(), None)))
        } else {
            // SAFETY: `dacl` points into the descriptor.
            let count = unsafe { (*dacl).AceCount };
            (0..u32::from(count)).find_map(|index| {
                let mut ace: *mut core::ffi::c_void = std::ptr::null_mut();
                // SAFETY: the index is below the count of the list.
                if unsafe { GetAce(dacl, index, &raw mut ace) } == 0 {
                    return None;
                }
                // SAFETY: every entry starts with a header; an allowing one is read as such.
                let header = unsafe { &*(ace as *const ACE_HEADER) };
                if u32::from(header.AceType) != ACCESS_ALLOWED_ACE_TYPE {
                    return None;
                }
                let allowed = unsafe { &*(ace as *const ACCESS_ALLOWED_ACE) };
                let sid: PSID = (&raw const allowed.SidStart).cast_mut().cast();
                if trusted(sid) {
                    return None;
                }
                let name = account(sid);
                // An entry set on the file itself stays when inheritance is cut, so it is named.
                let inherited = u32::from(header.AceFlags) & INHERITED_ACE != 0;
                let fix = keep_to_yourself(&shown.to_string(), (!inherited).then_some(name.as_str()));
                Some(format!("ssh refuses the key {shown}: {name} may use it. {fix}"))
            })
        };
        // SAFETY: the descriptor was allocated by `GetNamedSecurityInfoW`.
        unsafe { LocalFree(descriptor) };
        problem
    }

    const INHERITED_ACE: u32 = 0x10;

    fn keep_to_yourself(path: &str, explicit: Option<&str>) -> String {
        let remove = explicit.map(|name| format!(" /remove \"{name}\"")).unwrap_or_default();
        format!("Keep it to your account: icacls \"{path}\" /inheritance:r /grant:r \"%USERNAME%:F\"{remove}")
    }

    /// The SID of the user this program runs as, copied out of its token.
    fn current_user() -> Option<Vec<u64>> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: the process handle is a pseudo handle; the token is closed below.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
            return None;
        }
        // Aligned for the `TOKEN_USER` at its start.
        let mut buffer = vec![0u64; 128];
        let mut length = 0u32;
        // SAFETY: the buffer is writable for the length given.
        let read = unsafe {
            GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32, &raw mut length)
        };
        // SAFETY: the token was opened above.
        unsafe { CloseHandle(token) };
        if read == 0 {
            return None;
        }
        // SAFETY: the call filled a `TOKEN_USER` whose SID lies inside the buffer.
        let sid = unsafe { (*(buffer.as_ptr() as *const TOKEN_USER)).User.Sid };
        // SAFETY: the SID is valid; it is copied into storage of its own length.
        let length = unsafe { GetLengthSid(sid) };
        let mut copy = vec![0u64; (length as usize).div_ceil(8)];
        (unsafe { CopySid(length, copy.as_mut_ptr().cast(), sid) } != 0).then_some(copy)
    }

    /// The account's name as `DOMAIN\name`, or `an unknown account`.
    fn account(sid: PSID) -> String {
        if sid.is_null() {
            return "an unknown account".to_owned();
        }
        let mut name = [0u16; 256];
        let mut domain = [0u16; 256];
        let (mut name_length, mut domain_length) = (name.len() as u32, domain.len() as u32);
        let mut kind: SID_NAME_USE = 0;
        // SAFETY: the buffers are writable for the lengths given.
        let found = unsafe {
            LookupAccountSidW(
                std::ptr::null(),
                sid,
                name.as_mut_ptr(),
                &raw mut name_length,
                domain.as_mut_ptr(),
                &raw mut domain_length,
                &raw mut kind,
            )
        };
        if found == 0 {
            return "an unknown account".to_owned();
        }
        let name = String::from_utf16_lossy(&name[..name_length as usize]);
        let domain = String::from_utf16_lossy(&domain[..domain_length as usize]);
        if domain.is_empty() { name } else { format!("{domain}\\{name}") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_common_forms() {
        assert_eq!(SshBookmark::parse("host").expect("host").destination, "host");
        let full = SshBookmark::parse(" me@host.example:2222 ").expect("full");
        assert_eq!((full.destination.as_str(), full.port), ("me@host.example", Some(2222)));
    }

    #[test]
    fn refuses_anything_that_could_become_an_option_or_a_command() {
        for input in ["-oProxyCommand=touch x", "-p", "", "a b", "a;b", "a$(b)", "a`b`", "a\nb", "a/b"] {
            assert!(SshBookmark::parse(input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn refuses_bad_ports() {
        for input in ["host:", "host:0", "host:99999", "host:ab"] {
            assert!(SshBookmark::parse(input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn the_destination_cannot_be_read_as_an_option() {
        let bookmark = SshBookmark { destination: "host".to_owned(), port: Some(22), key: None, forwards: Vec::new() };
        let (program, arguments) = bookmark.command(&Extras::default());
        assert_eq!(program, "ssh");
        assert_eq!(arguments, ["-p", "22", "--", "host"]);
    }

    #[test]
    fn a_chosen_key_is_the_only_one_offered() {
        let key = PathBuf::from("/home/me/.ssh/id_ed25519_work");
        let bookmark = SshBookmark { destination: "me@host".to_owned(), port: None, key: Some(key), forwards: Vec::new() };
        let (_, arguments) = bookmark.command(&Extras::default());
        assert_eq!(arguments, ["-i", "/home/me/.ssh/id_ed25519_work", "-o", "IdentitiesOnly=yes", "--", "me@host"]);
    }

    #[test]
    fn a_terminal_offers_its_connection_and_forwards_ports() {
        let bookmark = SshBookmark::parse("host").expect("host");
        let forward = Forward::parse(crate::ports::Direction::Local, "8080:80").expect("port");
        let none = SshConfig::default();
        let extras = Extras::suiting(&none, PathBuf::from("/run/s/1"), vec![forward]);
        let (_, arguments) = bookmark.command(&extras);
        let socket: &[&str] = if cfg!(unix) { &["-M", "-S", "/run/s/1"] } else { &[] };
        assert_eq!(arguments, [&["-o", "ServerAliveInterval=20"], socket, &["-L", "8080:localhost:80", "--", "host"]].concat());
        for path in ["relative", "/a%b", "/$x", &format!("/{}", "x".repeat(90))] {
            assert_eq!(Extras::suiting(&none, PathBuf::from(path), Vec::new()).socket, None, "{path}");
        }
    }

    #[test]
    fn what_the_user_set_up_for_ssh_stays() {
        let folder = crate::test_folder::test_folder("ssh-own");
        std::fs::write(folder.join("config"), "Host *\n ControlPath ~/.ssh/c-%C\n ServerAliveInterval 5\n").expect("config");
        let extras = Extras::suiting(&SshConfig::read(&folder), PathBuf::from("/run/s/1"), Vec::new());
        assert!(extras.socket.is_none() && !extras.watch);
    }

    #[test]
    fn the_file_panel_can_go_over_a_connection_that_is_there() {
        let folder = crate::test_folder::test_folder("ssh-files");
        let bookmark = SshBookmark::parse("me@host:2222").expect("host");
        let sockets = [folder.join("gone"), folder.join("there")];
        let arguments = |command: &Command| command.get_args().map(|argument| argument.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let alone = bookmark.files(&sockets);
        assert!(alone.shared.is_none() && !arguments(&alone.own).iter().any(|argument| argument == "-S" || argument.contains("-sk-")));
        std::fs::write(&sockets[1], "").expect("socket");
        let beside = bookmark.files(&sockets);
        assert!(!arguments(&beside.own).contains(&"-S".to_owned()));
        let shared = arguments(&beside.shared.expect("the terminal's"));
        assert!(shared.windows(2).any(|pair| pair[0] == "-S" && pair[1] == sockets[1].display().to_string()));
        for shown in [arguments(&beside.own), shared] {
            assert!(shown.contains(&"BatchMode=yes".to_owned()));
            assert_eq!(shown[shown.len() - 4..], ["-s", "--", "me@host", "sftp"]);
        }
    }

    #[test]
    fn shows_the_port_only_when_set() {
        assert_eq!(SshBookmark::parse("h").expect("h").label(), "h");
        assert_eq!(SshBookmark::parse("h:2").expect("h").label(), "h:2");
    }

    fn scratch_key(name: &str) -> PathBuf {
        let folder = crate::test_folder::test_folder(&format!("ssh-{name}"));
        let key = folder.join("id_test");
        std::fs::write(&key, "-----BEGIN OPENSSH PRIVATE KEY-----\n").expect("key");
        key
    }

    #[test]
    fn a_missing_key_is_named() {
        let problem = key_problem(Path::new("/nowhere/id_missing")).expect("problem");
        assert!(problem.contains("id_missing"), "{problem}");
    }

    #[cfg(unix)]
    #[test]
    fn a_key_others_may_read_is_refused_as_ssh_would() {
        use std::os::unix::fs::PermissionsExt;
        let key = scratch_key("mode");
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).expect("mode");
        let problem = key_problem(&key).expect("problem");
        assert!(problem.contains("chmod 600") && problem.contains("644"), "{problem}");
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).expect("mode");
        assert_eq!(key_problem(&key), None);
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o400)).expect("mode");
        assert_eq!(key_problem(&key), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_key_others_may_read_is_refused_as_ssh_would() {
        let key = scratch_key("acl");
        let icacls = |arguments: &[&str]| {
            let status = std::process::Command::new("icacls").arg(&key).args(arguments).stdout(std::process::Stdio::null()).status();
            assert!(status.expect("icacls").success(), "{arguments:?}");
        };
        // Under the profile only the user, SYSTEM and Administrators are let in.
        assert_eq!(key_problem(&key), None);
        icacls(&["/grant", "*S-1-5-32-545:R"]);
        let problem = key_problem(&key).expect("problem");
        assert!(problem.contains("Users") && problem.contains("/remove"), "{problem}");
        icacls(&["/remove:g", "*S-1-5-32-545"]);
        assert_eq!(key_problem(&key), None);
    }
}
