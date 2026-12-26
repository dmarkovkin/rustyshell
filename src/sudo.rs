//! Terminals with an administrator's rights, through the `sudo` of Windows.
//!
//! Windows asks in a window of its own, so this program neither sees a password nor has any
//! right itself. On Linux `sudo` is typed in any terminal, so nothing is offered there.

use std::path::{Path, PathBuf};

use crate::shells::{ShellCommand, in_path};

/// Windows' `sudo`, or nothing where there is none, as before Windows 11 24H2 and on Linux.
pub fn program() -> Option<PathBuf> {
    if cfg!(windows) { in_path("sudo.exe") } else { None }
}

/// The command that starts `shell` as an administrator in a terminal.
pub fn as_administrator(sudo: &Path, shell: &ShellCommand) -> ShellCommand {
    let args = std::iter::once(shell.program.clone()).chain(shell.args.iter().cloned()).collect();
    ShellCommand { program: sudo.display().to_string(), args }
}

/// Why `sudo` cannot start a shell in a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub enum Problem {
    /// It is turned off in Windows' settings, as it is at first.
    Off,
    /// It is set to open a window of its own, or to take no input.
    NotInline,
    /// The computer's administrator does not allow it.
    Forbidden,
}

/// The mode of `sudo` in which a program runs in the terminal that started it and reads from it.
#[cfg(any(windows, test))]
const INLINE: u32 = 3;

/// `set` is the user's setting and `allowed` the most that the computer's policy lets it be.
#[cfg(any(windows, test))]
fn problem_of(set: Option<u32>, allowed: Option<u32>) -> Option<Problem> {
    match (set.unwrap_or(0), allowed) {
        (_, Some(allowed)) if allowed < INLINE => Some(Problem::Forbidden),
        (0, _) => Some(Problem::Off),
        (set, _) if set < INLINE => Some(Problem::NotInline),
        _ => None,
    }
}

#[cfg(windows)]
pub fn problem(sudo: &Path) -> Option<Problem> {
    // Another program of the name, such as gsudo, has settings of its own.
    let folder = sudo.parent().and_then(Path::file_name);
    if !folder.is_some_and(|folder| folder.eq_ignore_ascii_case("system32")) {
        return None;
    }
    let read = |key| crate::look::registry_number(windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE, key, "Enabled");
    problem_of(read("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Sudo"), read("SOFTWARE\\Policies\\Microsoft\\Windows\\Sudo"))
}

#[cfg(not(windows))]
pub fn problem(_sudo: &Path) -> Option<Problem> {
    None
}

/// Opens the page of Windows' settings that has `sudo`.
pub fn open_settings() -> std::io::Result<()> {
    crate::background::command("explorer.exe").arg("ms-settings:developers").spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_inline_mode_suits_a_terminal() {
        assert_eq!(problem_of(None, None), Some(Problem::Off));
        assert_eq!(problem_of(Some(0), None), Some(Problem::Off));
        assert_eq!(problem_of(Some(1), None), Some(Problem::NotInline));
        assert_eq!(problem_of(Some(2), Some(3)), Some(Problem::NotInline));
        assert_eq!(problem_of(Some(3), None), None);
        assert_eq!(problem_of(Some(3), Some(3)), None);
        assert_eq!(problem_of(Some(3), Some(0)), Some(Problem::Forbidden));
    }

    #[test]
    fn the_shell_follows_sudo() {
        let shell = ShellCommand { program: "powershell.exe".to_owned(), args: vec!["-NoLogo".to_owned()] };
        let command = as_administrator(Path::new("C:\\Windows\\System32\\sudo.exe"), &shell);
        assert_eq!(command, ShellCommand { program: "C:\\Windows\\System32\\sudo.exe".to_owned(), args: vec!["powershell.exe".to_owned(), "-NoLogo".to_owned()] });
    }
}
