//! The system's `ssh-agent`, which holds keys with a passphrase for the file panel.
//!
//! The panel's `ssh` cannot ask for a passphrase. On Linux it can go over a terminal's connection,
//! which Windows does not have. There the key goes into the agent: `ssh-add` asks for the
//! passphrase in a terminal, so this program never sees it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::background;
use crate::ssh::SshBookmark;
use crate::untrusted::read_small;

/// What could let the panel in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// Whether the agent runs. It takes keys only then.
    pub running: bool,
    /// The keys with a passphrase that `ssh` tries for the server and the agent does not hold.
    pub keys: Vec<PathBuf>,
}

/// `ssh-add` exits with it when it finds no agent.
const NO_AGENT: i32 = 2;
/// How long the agent may take to answer once it was started.
const START: Duration = Duration::from_secs(5);
/// Larger than any key.
const MAX_KEY_BYTES: u64 = 64 * 1024;
/// How the body of a key in OpenSSH's own format begins when no cipher protects it.
const NO_CIPHER: &str = "b3BlbnNzaC1rZXktdjEAAAAABG5vbm";

/// Whether a private key asks for a passphrase.
fn is_locked(key: &str) -> bool {
    let mut lines = key.lines().map(str::trim);
    match lines.next() {
        Some("-----BEGIN OPENSSH PRIVATE KEY-----") => lines.next().is_some_and(|body| !body.is_empty() && !body.starts_with(NO_CIPHER)),
        Some("-----BEGIN ENCRYPTED PRIVATE KEY-----") => true,
        Some(first) if first.starts_with("-----BEGIN") && first.contains("PRIVATE KEY") => lines.next().is_some_and(|line| line.starts_with("Proc-Type:") && line.contains("ENCRYPTED")),
        _ => false,
    }
}

/// The keys `ssh -G` names, which has read the user's settings for the server.
fn named_keys(settings: &str, home: &Path) -> Vec<PathBuf> {
    let paths = settings.lines().filter_map(|line| line.trim_end().strip_prefix("identityfile "));
    paths.map(|path| path.strip_prefix("~/").map_or_else(|| PathBuf::from(path), |rest| home.join(rest))).collect()
}

/// The part of a line of `ssh-add -l` or `ssh-keygen -l` that tells the key.
fn fingerprint(line: &str) -> Option<&str> {
    line.split_whitespace().nth(1)
}

/// What a helper prints, and its exit code.
fn ask(mut command: Command) -> Option<(String, i32)> {
    let output = command.stdin(Stdio::null()).output().ok()?;
    Some((String::from_utf8_lossy(&output.stdout).into_owned(), output.status.code()?))
}

/// What to offer after the server did not let the panel in, or nothing if no key with a
/// passphrase is the reason. `tool` makes the commands of OpenSSH.
pub fn offer(bookmark: &SshBookmark, home: &Path, tool: impl Fn(&str) -> Command) -> Option<Offer> {
    let keys = match &bookmark.key {
        Some(key) => vec![key.clone()],
        None => {
            let mut settings = tool("ssh");
            settings.arg("-G").args(bookmark.login()).args(["--", &bookmark.destination]);
            named_keys(&ask(settings)?.0, home)
        }
    };
    let mut keys: Vec<PathBuf> = keys.into_iter().filter(|key| read_small(key, MAX_KEY_BYTES).is_some_and(|(text, _)| is_locked(&text))).collect();
    if keys.is_empty() {
        return None;
    }
    let mut list = tool("ssh-add");
    list.arg("-l");
    let (held, code) = ask(list)?;
    let held: Vec<&str> = held.lines().filter_map(fingerprint).collect();
    keys.retain(|key| {
        let mut show = tool("ssh-keygen");
        show.arg("-lf").arg(key);
        !ask(show).is_some_and(|(line, _)| fingerprint(&line).is_some_and(|print| held.contains(&print)))
    });
    (!keys.is_empty()).then_some(Offer { running: code != NO_AGENT, keys })
}

/// The program a terminal adds a key with.
pub fn adding(key: &Path) -> (String, Vec<String>) {
    ("ssh-add".to_owned(), vec![key.display().to_string()])
}

/// `sc` exits with it for a service that is turned off, which only an administrator can change.
const DISABLED: i32 = 1058;
const ALREADY_RUNNING: i32 = 1056;
/// The script's own code for a user who answered no to Windows.
const DECLINED: i32 = 3;

/// Turns the service on for good, as an administrator, whom Windows asks for. Nothing from
/// outside becomes part of the script, and the program comes from the system's folder.
const TURN_ON_SCRIPT: &str = "$start = New-Object System.Diagnostics.ProcessStartInfo; \
    $start.FileName = [Environment]::SystemDirectory + '\\WindowsPowerShell\\v1.0\\powershell.exe'; \
    $start.Arguments = '-NoProfile -Command \"$ErrorActionPreference = ''Stop''; Set-Service ssh-agent -StartupType Automatic; Start-Service ssh-agent\"'; \
    $start.Verb = 'runas'; $start.UseShellExecute = $true; $start.WindowStyle = 'Hidden'; \
    try { $process = [System.Diagnostics.Process]::Start($start) } \
    catch { if ($_.Exception.InnerException.NativeErrorCode -eq 1223) { exit 3 }; [Console]::Error.WriteLine($_.Exception.Message); exit 1 }; \
    $process.WaitForExit(); exit $process.ExitCode";

/// Starts the agent of Windows. False when the user did not allow it.
pub fn turn_on() -> Result<bool, String> {
    let mut start = background::command("sc.exe");
    start.args(["start", "ssh-agent"]);
    match ask(start) {
        Some((_, 0 | ALREADY_RUNNING)) => {}
        Some((_, DISABLED)) => {
            let mut script = background::command("powershell");
            script.args(["-NoProfile", "-Command", TURN_ON_SCRIPT]).stdin(Stdio::null());
            let output = script.output().map_err(|error| format!("Cannot run powershell: {error}."))?;
            match output.status.code() {
                Some(0) => {}
                Some(DECLINED) => return Ok(false),
                _ => {
                    let words = String::from_utf8_lossy(&output.stderr);
                    let reason = words.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("Windows did not say why.");
                    return Err(format!("Cannot turn on ssh-agent: {reason}"));
                }
            }
        }
        Some((_, code)) => return Err(format!("Cannot start ssh-agent (code {code}). Is OpenSSH of Windows installed?")),
        None => return Err("Cannot start ssh-agent.".to_owned()),
    }
    let started = Instant::now();
    while started.elapsed() < START {
        let mut list = background::command("ssh-add");
        list.arg("-l");
        if ask(list).is_some_and(|(_, code)| code != NO_AGENT) {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("ssh-agent was started but does not answer.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folder::test_folder;

    fn key(folder: &Path, name: &str, passphrase: &str, more: &[&str]) -> PathBuf {
        let path = folder.join(name);
        let made = background::command("ssh-keygen").args(["-q", "-N", passphrase, "-f"]).arg(&path).args(more).stdin(Stdio::null()).status();
        assert!(made.expect("ssh-keygen").success());
        path
    }

    #[test]
    fn a_key_with_a_passphrase_is_told_from_one_without() {
        let folder = test_folder("agent-keys");
        let locked = |name: &str, passphrase: &str, more: &[&str]| is_locked(&std::fs::read_to_string(key(&folder, name, passphrase, more)).expect("key"));
        for (format, more) in [("new", &["-t", "ed25519"][..]), ("pem", &["-t", "rsa", "-b", "2048", "-m", "PEM"]), ("pkcs8", &["-t", "rsa", "-b", "2048", "-m", "PKCS8"])] {
            assert!(locked(&format!("{format}-locked"), "some words", more), "{format}");
            assert!(!locked(&format!("{format}-open"), "", more), "{format}");
        }
        for other in ["", "ssh-ed25519 AAAA", "-----BEGIN OPENSSH PRIVATE KEY-----"] {
            assert!(!is_locked(other), "{other}");
        }
    }

    #[test]
    fn keys_are_read_from_what_ssh_would_use() {
        let settings = "user me\r\nidentityfile ~/.ssh/id_rsa\r\nidentityfile /keys/work key\r\nidentitiesonly no\r\n";
        assert_eq!(named_keys(settings, Path::new("/home/me")), [Path::new("/home/me").join(".ssh/id_rsa"), PathBuf::from("/keys/work key")]);
    }

    /// Without an agent at the address, as each test must not depend on the user's own.
    fn no_agent(name: &str) -> Command {
        let mut command = background::command(name);
        command.env("SSH_AUTH_SOCK", if cfg!(windows) { "\\\\.\\pipe\\rustyshell-no-such-agent" } else { "/no-such-agent" });
        command
    }

    #[test]
    fn only_a_key_with_a_passphrase_is_offered() {
        let folder = test_folder("agent-offer");
        let mut bookmark = SshBookmark::parse("me@host").expect("bookmark");
        bookmark.key = Some(key(&folder, "open", "", &[]));
        assert_eq!(offer(&bookmark, &folder, no_agent), None);
        bookmark.key = Some(folder.join("missing"));
        assert_eq!(offer(&bookmark, &folder, no_agent), None);
        let locked = key(&folder, "locked", "some words", &[]);
        bookmark.key = Some(locked.clone());
        assert_eq!(offer(&bookmark, &folder, no_agent), Some(Offer { running: false, keys: vec![locked] }));
    }

    /// Against a real agent, which is of the test alone. The one of Windows is a service.
    #[cfg(unix)]
    #[test]
    fn a_key_the_agent_holds_is_not_offered_again() {
        use std::os::unix::fs::PermissionsExt;
        struct Agent(std::process::Child);
        impl Drop for Agent {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let folder = test_folder("agent-held");
        let socket = folder.join("a");
        let _agent = Agent(Command::new("ssh-agent").arg("-D").arg("-a").arg(&socket).stdout(Stdio::null()).spawn().expect("ssh-agent"));
        let started = Instant::now();
        while !socket.exists() {
            assert!(started.elapsed() < START, "the agent starts");
            std::thread::sleep(Duration::from_millis(10));
        }
        let tool = |name: &str| {
            let mut command = background::command(name);
            command.env("SSH_AUTH_SOCK", &socket);
            command
        };
        let mut bookmark = SshBookmark::parse("me@host").expect("bookmark");
        let locked = key(&folder, "locked", "words", &[]);
        bookmark.key = Some(locked.clone());
        assert_eq!(offer(&bookmark, &folder, tool), Some(Offer { running: true, keys: vec![locked.clone()] }));
        let answer = folder.join("answer");
        std::fs::write(&answer, "#!/bin/sh\necho words\n").expect("script");
        std::fs::set_permissions(&answer, std::fs::Permissions::from_mode(0o700)).expect("mode");
        let (program, arguments) = adding(&locked);
        let added = tool(&program).args(arguments).env("SSH_ASKPASS", &answer).env("SSH_ASKPASS_REQUIRE", "force").stdin(Stdio::null()).output().expect("ssh-add");
        assert!(added.status.success(), "{}", String::from_utf8_lossy(&added.stderr));
        assert_eq!(offer(&bookmark, &folder, tool), None);
    }

    /// The script must parse, and say no with its own code.
    #[test]
    fn the_script_uses_its_own_code_for_a_no() {
        assert!(TURN_ON_SCRIPT.contains(&format!("exit {DECLINED}")));
        #[cfg(windows)]
        {
            let check = "$errors = $null; $null = [Management.Automation.Language.Parser]::ParseInput($env:SCRIPT_UNDER_TEST, [ref]$null, [ref]$errors); exit $errors.Count";
            let output = background::command("powershell").args(["-NoProfile", "-Command", check]).env("SCRIPT_UNDER_TEST", TURN_ON_SCRIPT).output().expect("powershell");
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        }
    }
}
