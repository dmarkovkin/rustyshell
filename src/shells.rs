//! The shells new tabs can start with: those found on this system, or a command of the user's.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A program with its arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellCommand {
    pub program: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
}

impl ShellCommand {
    fn new(program: impl Into<String>, args: &[&str]) -> Self {
        Self { program: program.into(), args: args.iter().map(|arg| (*arg).to_owned()).collect() }
    }

    /// The command as it would be typed, with spaces quoted.
    pub fn to_line(&self) -> String {
        let quote = |part: &str| if part.contains(char::is_whitespace) { format!("\"{part}\"") } else { part.to_owned() };
        std::iter::once(&self.program).chain(&self.args).map(|part| quote(part)).collect::<Vec<_>>().join(" ")
    }

    /// Reads a typed command. Double quotes keep spaces, as in `"C:\Program Files\x.exe" -l`.
    pub fn parse(line: &str) -> Result<Self, String> {
        let mut parts = Vec::new();
        let (mut current, mut quoted, mut started) = (String::new(), false, false);
        for character in line.trim().chars() {
            match character {
                '"' => {
                    quoted = !quoted;
                    started = true;
                }
                c if c.is_whitespace() && !quoted => {
                    if started {
                        parts.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                c => {
                    current.push(c);
                    started = true;
                }
            }
        }
        if quoted {
            return Err("A quote is not closed.".to_owned());
        }
        if started {
            parts.push(current);
        }
        let mut parts = parts.into_iter();
        let program = parts.next().filter(|program| !program.is_empty()).ok_or("Type a program.")?;
        Ok(Self { program, args: parts.collect() })
    }
}

/// A shell found on this system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellOption {
    pub name: String,
    pub command: ShellCommand,
}

/// The program as the folders of `PATH` have it.
pub fn in_path(program: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|folder| folder.join(program)).find(|candidate| candidate.is_file())
}

/// The shells listed in `/etc/shells` that exist, once per name: `/bin/zsh` and `/usr/bin/zsh`
/// are the same choice, while `sh` stays apart from `bash` even when it links there.
#[cfg(not(windows))]
pub fn available() -> Vec<ShellOption> {
    shells_in(&std::fs::read_to_string("/etc/shells").unwrap_or_default())
}

#[cfg(not(windows))]
fn shells_in(list: &str) -> Vec<ShellOption> {
    // Entries that refuse a login or serve the system, not a person at a terminal.
    const NOT_FOR_PEOPLE: [&str; 5] = ["nologin", "false", "git-shell", "rbash", "systemd-home-fallback-shell"];
    let mut options: Vec<ShellOption> = Vec::new();
    for line in list.lines().map(str::trim).filter(|line| line.starts_with('/')) {
        let path = Path::new(line);
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let known = options.iter().any(|option| option.name == name);
        if known || NOT_FOR_PEOPLE.contains(&name.as_str()) || !path.is_file() {
            continue;
        }
        options.push(ShellOption { name, command: ShellCommand::new(line, &[]) });
    }
    options
}

#[cfg(windows)]
pub fn available() -> Vec<ShellOption> {
    let mut options = vec![
        ShellOption { name: "PowerShell".to_owned(), command: ShellCommand::new("powershell.exe", &["-NoLogo"]) },
        ShellOption { name: "Command Prompt".to_owned(), command: ShellCommand::new("cmd.exe", &[]) },
    ];
    if in_path("pwsh.exe").is_some() {
        options.insert(1, ShellOption { name: "PowerShell 7".to_owned(), command: ShellCommand::new("pwsh.exe", &["-NoLogo"]) });
    }
    let git_bash = in_path("git.exe").and_then(|git| Some(git.parent()?.parent()?.join("bin").join("bash.exe")));
    if let Some(bash) = git_bash.filter(|bash| bash.is_file()) {
        options.push(ShellOption { name: "Git Bash".to_owned(), command: ShellCommand::new(bash.display().to_string(), &["--login", "-i"]) });
    }
    if in_path("wsl.exe").is_some() {
        options.push(ShellOption { name: "WSL".to_owned(), command: ShellCommand::new("wsl.exe", &[]) });
    }
    options
}

/// Whether a chosen program can be found, so a typo shows at once rather than as a dead tab.
pub fn exists(command: &ShellCommand) -> bool {
    let path = Path::new(&command.program);
    path.is_absolute() && path.is_file() || !path.is_absolute() && in_path(&command.program).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_command_keeps_quoted_spaces() {
        let command = ShellCommand::parse(r#" "C:\Program Files\Git\bin\bash.exe" --login -i "#).expect("command");
        assert_eq!(command.program, r"C:\Program Files\Git\bin\bash.exe");
        assert_eq!(command.args, ["--login", "-i"]);
        assert_eq!(ShellCommand::parse(&command.to_line()), Ok(command));
    }

    #[test]
    fn a_broken_command_is_refused() {
        assert!(ShellCommand::parse("  ").is_err());
        assert!(ShellCommand::parse("\"unclosed").is_err());
        assert!(ShellCommand::parse("\"\"").is_err());
    }

    #[cfg(not(windows))]
    #[test]
    fn listed_shells_appear_once_and_refusing_ones_never() {
        let options = shells_in("# comment\n/bin/sh\n/usr/bin/sh\n/usr/sbin/nologin\n/bin/false\n/usr/bin/systemd-home-fallback-shell\n/no/such/shell\n");
        let names: Vec<&str> = options.iter().map(|option| option.name.as_str()).collect();
        assert_eq!(names, ["sh"]);
    }

    #[test]
    fn a_missing_program_is_noticed() {
        assert!(!exists(&ShellCommand::new("no-such-shell-anywhere", &[])));
        assert!(exists(&ShellCommand::new(crate::git::script_shell(), &[])));
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn powershell_and_cmd_are_offered() {
        let names: Vec<String> = available().into_iter().map(|option| option.name).collect();
        assert!(names.contains(&"PowerShell".to_owned()) && names.contains(&"Command Prompt".to_owned()), "{names:?}");
        assert!(available().iter().all(|option| exists(&option.command)), "{names:?}");
    }
}
