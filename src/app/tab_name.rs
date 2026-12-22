//! What a terminal is called when the user gave it no name. The title its program sets comes
//! first, then the command that runs, the folder the shell shows, the last command that took a
//! while, and the shell itself.

use std::time::{Duration, Instant};

use crate::terminal::command_name::typed_name;

/// A command that ran so long is remembered once it ended; shorter ones say little.
const WORTH_KEEPING: Duration = Duration::from_secs(5);
/// A command known only from the title shows after this long, or each quick one would flash.
const SETTLED: Duration = Duration::from_secs(1);
/// What a console of an administrator has before its title.
const ADMINISTRATOR: [&str; 2] = ["Administrator:", "Администратор:"];
/// What Git for Windows' shell has before the folder in its title.
const MSYS: [&str; 6] = ["MINGW64", "MINGW32", "UCRT64", "CLANG64", "CLANGARM64", "MSYS"];
const SHELLS: [&str; 13] = ["sh", "bash", "zsh", "fish", "dash", "ksh", "mksh", "ash", "tcsh", "nu", "cmd", "powershell", "wsl"];

/// A shell by the name people know, from its program's.
pub fn shell_name(program: &str) -> String {
    match program.to_ascii_lowercase().as_str() {
        "powershell" | "pwsh" => "PowerShell".to_owned(),
        "cmd" => "cmd".to_owned(),
        _ => program.to_owned(),
    }
}

/// The name of the program when `title` is nothing but the path of one, as Windows' consoles
/// start with.
fn program_of(title: &str) -> Option<&str> {
    let path = title.trim_matches('"');
    let file = path.rsplit('\\').next().filter(|file| file.len() < path.len())?;
    let at = file.len().checked_sub(4).filter(|at| *at > 0)?;
    file.get(at..).is_some_and(|end| end.eq_ignore_ascii_case(".exe")).then(|| &file[..at])
}

/// `/c/work` as Windows writes it.
fn windows_folder(folder: &str) -> String {
    let mut letters = folder.chars();
    match (letters.next(), letters.next(), letters.next()) {
        (Some('/'), Some(drive), None | Some('/')) if drive.is_ascii_alphabetic() => {
            format!("{}:\\{}", drive.to_ascii_uppercase(), folder[2..].trim_start_matches('/').replace('/', "\\"))
        }
        _ => folder.to_owned(),
    }
}

/// Reads a title a shell on Windows sets: what is left of it as a name, and the command that
/// `cmd` adds while it runs.
pub fn read_title(title: &str) -> (String, Option<String>) {
    let title = ADMINISTRATOR.iter().find_map(|prefix| title.strip_prefix(prefix)).unwrap_or(title).trim();
    if let Some((before, command)) = title.split_once(" - ")
        && let Some(program) = program_of(before)
    {
        return (shell_name(program), typed_name(command));
    }
    if let Some(program) = program_of(title) {
        return (shell_name(program), None);
    }
    if let Some((system, folder)) = title.split_once(':')
        && MSYS.contains(&system)
    {
        return (windows_folder(folder.trim()), None);
    }
    (title.to_owned(), None)
}

/// Whether a title is only the folder the shell is in.
pub fn is_folder(title: &str) -> bool {
    title == "~" || ["~/", "~\\", "/"].iter().any(|start| title.starts_with(start)) || title.get(1..3) == Some(":\\")
}

pub fn is_shell(title: &str) -> bool {
    SHELLS.iter().any(|shell| title.eq_ignore_ascii_case(shell))
}

/// The commands of a terminal, as far as they name it.
#[derive(Debug, Default)]
pub struct Commands {
    /// What runs by the look at the processes, once it ran for a moment.
    found: Option<String>,
    /// What runs by the title, as it was typed.
    typed: Option<String>,
    since: Option<Instant>,
    last: Option<String>,
}

impl Commands {
    fn latest(&self) -> Option<&String> {
        self.typed.as_ref().or(self.found.as_ref())
    }

    /// The command that runs now.
    pub fn running(&self) -> Option<&str> {
        let settled = self.found.is_some() || self.since.is_some_and(|since| since.elapsed() >= SETTLED);
        self.latest().filter(|_| settled).map(String::as_str)
    }

    /// The last one that took a while, if none runs.
    pub fn last(&self) -> Option<&str> {
        self.last.as_deref()
    }

    pub fn found(&mut self, command: Option<String>) {
        self.change(|commands| commands.found = command);
    }

    /// A title without a command also ends one that the processes showed.
    pub fn typed(&mut self, command: Option<String>) {
        if command.is_none() && self.typed.is_none() {
            return;
        }
        self.change(|commands| {
            commands.found = None;
            commands.typed = command;
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.latest().cloned();
        change(self);
        if self.latest() == before.as_ref() {
            return;
        }
        if self.since.is_some_and(|since| since.elapsed() >= WORTH_KEEPING) {
            self.last = before;
        }
        self.since = self.latest().is_some().then(Instant::now);
    }

    /// Has the command that runs have begun `ago`.
    #[cfg(test)]
    pub fn began(&mut self, ago: Duration) {
        self.since = Instant::now().checked_sub(ago);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_titles_of_windows_shells_are_read() {
        let read = |title: &str| {
            let (name, command) = read_title(title);
            (name, command.unwrap_or_default())
        };
        let pair = |name: &str, command: &str| (name.to_owned(), command.to_owned());
        assert_eq!(read(r"C:\WINDOWS\SYSTEM32\cmd.exe"), pair("cmd", ""));
        assert_eq!(read(r"Administrator: C:\WINDOWS\SYSTEM32\cmd.exe - ping  -n 4 localhost"), pair("cmd", "ping -n 4 localhost"));
        assert_eq!(read(r"Администратор: C:\WINDOWS\system32\cmd.exe - .\build.cmd  one"), pair("cmd", "build one"));
        assert_eq!(read(r"C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe"), pair("PowerShell", ""));
        assert_eq!(read(r"C:\Program Files\Git\bin\bash.exe"), pair("bash", ""));
        assert_eq!(read(r"C:\Program Files\PowerShell\7\pwsh.exe"), pair("PowerShell", ""));
        assert_eq!(read("Administrator:  my work"), pair("my work", ""));
        assert_eq!(read("UCRT64:/c/work/app"), pair(r"C:\work\app", ""));
        assert_eq!(read("MINGW64:/c"), pair(r"C:\", ""));
        assert_eq!(read("MINGW64:/tmp"), pair("/tmp", ""));
        assert_eq!(read("notes - vim"), pair("notes - vim", ""));
        assert_eq!(read("fix: the build"), pair("fix: the build", ""));
    }

    #[test]
    fn a_long_command_is_remembered_and_a_short_one_is_not() {
        let mut commands = Commands::default();
        commands.found(Some("cargo test".to_owned()));
        assert_eq!((commands.running(), commands.last()), (Some("cargo test"), None));
        commands.began(Duration::from_secs(6));
        commands.found(None);
        assert_eq!((commands.running(), commands.last()), (None, Some("cargo test")));
        commands.found(Some("git status".to_owned()));
        commands.found(None);
        assert_eq!(commands.last(), Some("cargo test"));
    }

    #[test]
    fn a_typed_command_goes_before_its_process_and_ends_with_the_title() {
        let mut commands = Commands::default();
        commands.typed(Some("build all".to_owned()));
        assert_eq!(commands.running(), None, "a quick one does not flash");
        commands.found(Some("ping -n 4 localhost".to_owned()));
        assert_eq!(commands.running(), Some("build all"));
        commands.began(Duration::from_secs(6));
        commands.typed(None);
        assert_eq!((commands.running(), commands.last()), (None, Some("build all")));
        // A shell that shows its folder at each prompt says nothing about what runs.
        commands.found(Some("make".to_owned()));
        commands.typed(None);
        assert_eq!(commands.running(), Some("make"));
    }

    #[test]
    fn folders_and_shells_are_told_from_names() {
        assert!(["~", "~/project", r"~\project", "/tmp", r"C:\work"].iter().all(|title| is_folder(title)));
        assert!(!["claude", "vim /tmp/x", "host: /etc", "~notes"].iter().any(|title| is_folder(title)));
        assert!(["cmd", "PowerShell", "bash"].iter().all(|title| is_shell(title)) && !is_shell("claude"));
    }
}
