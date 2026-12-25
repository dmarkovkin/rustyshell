//! Reads a repository's branch and history through the system's `git`.
//!
//! A repository's own configuration can make `git` run commands, even for `git status`. The
//! caller must therefore run these commands at the workspace's isolation level, where such a
//! command reaches no more than the terminals there could.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::graph::Scope;

/// A slow disk or a huge repository must not hold the panel forever.
const TIMEOUT: Duration = Duration::from_secs(15);
/// More than any status, history or diff the panel shows. In a sandbox the `git` that answers
/// may be the sandbox's own, which could print without end.
const MAX_OUTPUT: u64 = 64 * 1024 * 1024;

/// The `git` that reads a sandboxed repository. A sandbox can write to its home, which comes
/// first on its `PATH`, so there the system's own program is named in full where it exists.
pub fn program(sandboxed: bool) -> &'static str {
    const SYSTEM: &str = "/usr/bin/git";
    if sandboxed && std::path::Path::new(SYSTEM).is_file() { SYSTEM } else { "git" }
}

/// Options for every query: no locks taken, no file monitor started.
const SAFE: [&str; 3] = ["--no-optional-locks", "-c", "core.fsmonitor=false"];

pub fn status_arguments() -> Vec<String> {
    let query = ["status", "--porcelain=v2", "--branch"];
    SAFE.iter().chain(query.iter()).map(|value| (*value).to_owned()).collect()
}

fn safe(query: &[&str]) -> Vec<String> {
    SAFE.iter().chain(query).map(|value| (*value).to_owned()).collect()
}

/// Where the workspace's folder lies in its repository, such as `sub/dir/`.
pub fn prefix_arguments() -> Vec<String> {
    safe(&["rev-parse", "--show-prefix"])
}

/// The changed paths inside the workspace's folder, each new file on its own.
pub fn changes_arguments() -> Vec<String> {
    safe(&["status", "--porcelain=v1", "-z", "--untracked-files=all", "--", "."])
}

/// Diff options that keep the repository's drivers from running: an external diff or a text
/// conversion is a command the repository names.
const DIFF: [&str; 4] = ["diff", "--no-color", "--no-ext-diff", "--no-textconv"];

/// The tracked changes of `paths` against `base`: the last commit, or the empty tree in a
/// repository without one.
pub fn diff_arguments(paths: &[&str], base: &str) -> Vec<String> {
    let mut arguments = safe(&DIFF);
    arguments.extend([base.to_owned(), "--".to_owned()]);
    arguments.extend(paths.iter().map(|path| (*path).to_owned()));
    arguments
}

/// A new file shown as added in full.
pub fn new_file_arguments(path: &str) -> Vec<String> {
    let mut arguments = safe(&DIFF);
    arguments.extend(["--no-index", "--", "/dev/null", path].map(str::to_owned));
    arguments
}

/// What a repository without commits is compared with.
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// The history for the graph, see [`crate::graph`].
pub fn graph_arguments(scope: Scope) -> Vec<String> {
    SAFE.iter().map(|value| (*value).to_owned()).chain(crate::graph::arguments(scope)).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitStatus {
    pub branch: String,
    /// The remote branch the counts compare with, such as `origin/main`, if there is one.
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    /// Changed, added, deleted and untracked paths.
    pub changed: usize,
}

/// Reads `git status --porcelain=v2 --branch`.
pub fn parse_status(output: &str) -> Option<GitStatus> {
    let mut status = GitStatus { branch: String::new(), upstream: None, ahead: 0, behind: 0, changed: 0 };
    let mut found_head = false;
    let mut counted = false;
    for line in output.lines() {
        if let Some(head) = line.strip_prefix("# branch.head ") {
            status.branch = head.to_owned();
            found_head = true;
        } else if let Some(upstream) = line.strip_prefix("# branch.upstream ") {
            status.upstream = Some(upstream.to_owned());
        } else if let Some(counts) = line.strip_prefix("# branch.ab ") {
            counted = true;
            let mut parts = counts.split_whitespace();
            status.ahead = parts.next().and_then(|value| value.strip_prefix('+')?.parse().ok()).unwrap_or(0);
            status.behind = parts.next().and_then(|value| value.strip_prefix('-')?.parse().ok()).unwrap_or(0);
        } else if !line.starts_with('#') && !line.is_empty() {
            status.changed += 1;
        }
    }
    // Without counts the remote has no such branch, or has it no more.
    status.upstream = status.upstream.filter(|_| counted);
    found_head.then_some(status)
}

/// Runs a prepared command and returns what it printed.
pub fn run(command: Command) -> Result<String, String> {
    run_accepting(command, &[0])
}

/// Runs a diff, which ends with 1 when it found differences.
pub fn run_diff(command: Command) -> Result<String, String> {
    run_accepting(command, &[0, 1])
}

/// Ends a helper that took too long, with what it started: a helper of its own that kept the
/// output open would otherwise hold the reader forever.
#[cfg(unix)]
fn end(child: &mut std::process::Child) {
    // SAFETY: the child leads a process group of its own, made at its start, and has not been
    // awaited, so the number still names that group.
    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
    let _ = child.wait();
}

#[cfg(windows)]
fn end(child: &mut std::process::Child) {
    // With everything below it; the process alone would leave its helpers holding the output.
    let _ = crate::background::command("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).output();
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(not(any(unix, windows)))]
fn end(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn run_accepting(mut command: Command, codes: &[i32]) -> Result<String, String> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|error| format!("Cannot run git: {error}"))?;
    let stdout = child.stdout.take().ok_or("Cannot read git's output.")?;
    // Reading runs alongside waiting, so a large output cannot block the process. Past the
    // limit the reader lets go of the output, which ends a `git` that still writes.
    let (sender, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut output = Vec::new();
        let _ = sender.send(stdout.take(MAX_OUTPUT + 1).read_to_end(&mut output).map(|_| output));
    });
    let deadline = Instant::now() + TIMEOUT;
    let slow = |child: &mut std::process::Child| {
        end(child);
        "git took too long.".to_owned()
    };
    // The output ends when the last program that holds it lets go, which may be a helper that
    // outlives `git`; so the output is awaited first, before the process is, and both in time.
    let output = match read.recv_timeout(TIMEOUT) {
        Ok(output) => output.map_err(|error| error.to_string())?,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Err(slow(&mut child)),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            end(&mut child);
            return Err("Cannot read git's output.".to_owned());
        }
    };
    let mut pause = Duration::from_millis(1);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {}
            Ok(None) => return Err(slow(&mut child)),
            Err(error) => {
                end(&mut child);
                return Err(error.to_string());
            }
        }
        // A program is usually gone a moment after its output ended.
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(15));
    };
    if output.len() as u64 > MAX_OUTPUT {
        return Err("git printed more than the panel can show.".to_owned());
    }
    if !status.code().is_some_and(|code| codes.contains(&code)) {
        return Err("Not a git repository.".to_owned());
    }
    Ok(String::from_utf8_lossy(&output).into_owned())
}

/// Reads a value from the user's global settings. No repository is involved, so no
/// repository can influence it.
pub fn global_setting(key: &str) -> Option<String> {
    let output = crate::background::command("git").args(["config", "--global", "--get", key]).output().ok()?;
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !value.is_empty()).then_some(value)
}

/// The variables that name a commit's author, which also work where no settings exist, such as
/// in a sandbox's empty home.
pub fn identity(name: &str, email: &str) -> Vec<(String, String)> {
    [
        ("GIT_AUTHOR_NAME", name),
        ("GIT_COMMITTER_NAME", name),
        ("GIT_AUTHOR_EMAIL", email),
        ("GIT_COMMITTER_EMAIL", email),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .collect()
}

/// What [`then_shell`] runs. Its arguments are the shell's own, counted first, then the
/// script's. The script runs with only its own; the loop then turns the list until the shell's
/// come first again, and the rest is dropped.
const THEN_SHELL: [&str; 2] = [
    "k=$1; shift; n=$#; ( shift \"$k\"; ",
    " ); i=0; while [ \"$i\" -lt \"$k\" ]; do set -- \"$@\" \"$1\"; shift; i=$((i+1)); done; \
     shift $((n-k)); exec \"$0\" \"$@\"",
];

/// Runs `script` with `arguments` as `$1`…, then stays in the interactive `shell`, started with
/// its own arguments, so the output can be read. Arguments never become part of the script.
pub fn then_shell(script: &str, arguments: &[String], shell: (String, Vec<String>)) -> (String, Vec<String>) {
    let (shell, shell_arguments) = shell;
    let mut all = vec!["-c".to_owned(), format!("{}{script}{}", THEN_SHELL[0], THEN_SHELL[1]), shell, shell_arguments.len().to_string()];
    all.extend(shell_arguments);
    all.extend(arguments.iter().cloned());
    (script_shell(), all)
}

/// `text` as one word of a POSIX shell script, whatever it holds.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// A file for the POSIX shell that runs `script` in `directory` with `arguments` as `$1`… and
/// `env` set: what [`then_shell`] runs first in a new tab, for a tab that is already at its
/// prompt. Arguments are quoted whole, so none becomes part of the script.
pub fn script_file(script: &str, arguments: &[String], env: &[(String, String)], directory: &std::path::Path) -> String {
    let mut file = format!("#!/bin/sh\ncd -- {} || exit\n", quoted(&directory.display().to_string()));
    for (name, value) in env {
        file.push_str(&format!("export {name}={}\n", quoted(value)));
    }
    file.push_str("set --");
    for argument in arguments {
        file.push(' ');
        file.push_str(&quoted(argument));
    }
    file.push('\n');
    file.push_str(script);
    file.push('\n');
    file
}

#[cfg(not(windows))]
pub fn script_shell() -> String {
    "/bin/sh".to_owned()
}

/// Windows has no POSIX shell of its own, so the scripts use the one Git for Windows brings:
/// `git.exe` lives in `Git\cmd` and the shell in `Git\bin`.
#[cfg(windows)]
pub fn script_shell() -> String {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths)
        .map(|folder| folder.join("git.exe"))
        .find(|candidate| candidate.is_file())
        .and_then(|git| Some(git.parent()?.parent()?.join("bin").join("sh.exe")))
        .filter(|shell| shell.is_file())
        .map_or_else(|| "sh.exe".to_owned(), |shell| shell.display().to_string())
}

pub const PULL: &str = "git pull";
/// Pushes the current branch to its upstream; a branch without one goes to `origin` under its own
/// name and keeps it as its upstream.
pub const PUSH: &str =
    "if git rev-parse --abbrev-ref --symbolic-full-name '@{u}' >/dev/null 2>&1; then git push; else git push -u origin HEAD; fi";
/// Switches to a local branch.
pub const SWITCH: &str = "git switch \"$1\"";
/// Makes a local branch from a remote one, such as `origin/feature`, and switches to it.
pub const SWITCH_TRACK: &str = "git switch --track \"$1\"";
/// Makes a branch at the current commit and switches to it.
pub const CREATE_BRANCH: &str = "git switch -c \"$1\"";

/// Why `name` cannot be a new branch, by git's rules for a branch's name.
pub fn branch_name_error(name: &str) -> Option<&'static str> {
    let bad_char = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\');
    if name.is_empty() {
        Some("Type a name for the branch.")
    } else if name.starts_with('-') {
        Some("A branch's name cannot start with a dash.")
    } else if name.chars().any(bad_char) {
        Some("A branch's name cannot hold spaces or any of ~ ^ : ? * [ \\.")
    } else if name.contains("..") || name.contains("@{") || name.contains("//") || name == "@" {
        Some("A branch's name cannot hold .., // or @{.")
    } else if name.starts_with(['/', '.']) || name.ends_with(['/', '.']) || name.ends_with(".lock") || name.contains("/.") {
        Some("A branch's name cannot start or end with / or ., nor end with .lock.")
    } else {
        None
    }
}

/// The local and remote branches.
pub fn branches_arguments() -> Vec<String> {
    safe(&["for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes"])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// `main`, or `origin/feature` for a remote one.
    pub name: String,
    pub remote: bool,
}

/// The branches from [`branches_arguments`]: local ones, then remote ones with no local branch of
/// the same name, as switching to those makes one.
pub fn parse_branches(output: &str) -> Vec<Branch> {
    let lines: Vec<&str> = output.lines().map(str::trim).collect();
    let local: Vec<&str> = lines.iter().filter_map(|line| line.strip_prefix("refs/heads/")).collect();
    let remote = lines
        .iter()
        .filter_map(|line| line.strip_prefix("refs/remotes/"))
        .filter(|name| !name.ends_with("/HEAD"))
        .filter(|name| name.split_once('/').is_some_and(|(_, short)| !local.contains(&short)));
    let local = local.iter().map(|name| Branch { name: (*name).to_owned(), remote: false });
    local.chain(remote.map(|name| Branch { name: name.to_owned(), remote: true })).collect()
}
/// Commits every change in the workspace's folder, new files too, except the paths given after
/// the message. Paths left out stay as they are, even when staged.
pub const COMMIT: &str = "m=\"$1\"; shift; git add -A -- . \"$@\" && git commit -m \"$m\" -- . \"$@\"";

/// The arguments for [`COMMIT`]: the message, then each path to leave out, taken literally so a
/// name such as `*.rs` means only that file.
pub fn commit_arguments(message: &str, excluded: &[&str]) -> Vec<String> {
    let mut arguments = vec![message.to_owned()];
    arguments.extend(excluded.iter().map(|path| format!(":(exclude,literal){path}")));
    arguments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_branch_counts_and_changes() {
        let output = "# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -3\n1 .M N... a\n? new.txt\n";
        let status = parse_status(output).expect("status");
        assert_eq!(status, GitStatus { branch: "main".to_owned(), upstream: Some("origin/main".to_owned()), ahead: 2, behind: 3, changed: 2 });
    }

    #[test]
    fn a_detached_head_is_shown_as_such() {
        let status = parse_status("# branch.oid abc\n# branch.head (detached)\n").expect("status");
        assert_eq!(status.branch, "(detached)");
    }

    #[test]
    fn output_without_a_branch_is_not_a_repository() {
        assert_eq!(parse_status(""), None);
        let gone = parse_status("# branch.head side\n# branch.upstream origin/side\n").expect("status");
        assert_eq!(gone.upstream, None, "the remote has it no more");
    }

    #[test]
    fn branch_names_follow_git_s_rules() {
        for name in ["feature", "fix/login-42", "release-1.2", "ünicode"] {
            assert_eq!(branch_name_error(name), None, "{name:?}");
        }
        for name in ["", "-f", "a b", "a..b", "a~1", "a^", "a:b", "a?", "a*", "a[", "a\\b", "a@{1}", "@", "/a", "a/", ".a", "a.", "a.lock", "a//b", "a/.b", "a\tb"] {
            assert!(branch_name_error(name).is_some(), "{name:?}");
        }
    }

    #[test]
    fn remote_branches_with_a_local_one_are_left_out() {
        let output = "refs/heads/main\nrefs/heads/fix\nrefs/remotes/origin/HEAD\nrefs/remotes/origin/main\nrefs/remotes/origin/feature/x\n";
        let branches = parse_branches(output);
        let names: Vec<(&str, bool)> = branches.iter().map(|branch| (branch.name.as_str(), branch.remote)).collect();
        assert_eq!(names, [("main", false), ("fix", false), ("origin/feature/x", true)]);
    }

    #[test]
    fn a_commit_message_cannot_become_a_command() {
        let message = "x\"; touch pwned; echo \"".to_owned();
        let (program, arguments) = then_shell(COMMIT, &commit_arguments(&message, &[]), ("zsh".to_owned(), Vec::new()));
        assert_eq!(program, script_shell());
        assert!(!arguments[1].contains("pwned"));
        assert_eq!(arguments.last(), Some(&message));
    }

    #[test]
    fn the_script_gets_its_arguments_and_the_shell_its_own() {
        // `echo` stands for the shell, so what it was started with can be read.
        let shell = ("echo".to_owned(), vec!["--login".to_owned(), "-d Ubuntu".to_owned()]);
        let script_arguments = ["a b".to_owned(), "$c".to_owned()];
        let (program, arguments) = then_shell("printf '<%s>' \"$@\"; echo", &script_arguments, shell);
        let output = Command::new(program).args(arguments).output().expect("shell");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "<a b><$c>\n--login -d Ubuntu\n");
        let (program, arguments) = then_shell("echo \"$#\"", &[], ("echo".to_owned(), Vec::new()));
        let output = Command::new(program).args(arguments).output().expect("shell");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "0\n\n");
    }

    #[test]
    fn a_script_file_keeps_its_arguments_whole() {
        let folder = crate::test_folder::test_folder("script");
        let arguments = ["it's $(echo pwned)\n`two` \"lines\"".to_owned(), "*".to_owned()];
        let env = [("RUSTY_TEST_NAME".to_owned(), "A 'B' $C".to_owned())];
        let script = "printf '<%s>' \"$RUSTY_TEST_NAME\" \"$@\"";
        let file = folder.join("script");
        std::fs::write(&file, script_file(script, &arguments, &env, &folder)).expect("file");
        let output = Command::new(script_shell()).arg(&file).output().expect("shell");
        assert_eq!(String::from_utf8_lossy(&output.stdout), format!("<A 'B' $C><{}><*>", arguments[0]));
        let none = script_file("echo \"$#\"", &[], &[], std::path::Path::new("."));
        assert!(none.contains("\nset --\necho"), "{none}");
    }

    #[cfg(unix)]
    #[test]
    fn output_without_end_is_cut_off() {
        let mut endless = Command::new("/bin/sh");
        endless.args(["-c", "exec yes"]);
        let started = Instant::now();
        assert!(run(endless).is_err_and(|error| error.contains("more than")));
        assert!(started.elapsed() < TIMEOUT, "the writer ended with its reader");
    }
}
