//! Opens the system's file and folder pickers.
//!
//! The picker is a separate program, so it follows the desktop's look and adds no toolkit here.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::background;

/// A picker program and how it says the user cancelled.
struct Picker {
    command: Command,
    /// The exit code for a cancel. Without one, any failure counts as a cancel, as the Linux
    /// pickers use the same code for both.
    cancel_code: Option<i32>,
}

#[cfg(not(windows))]
fn pickers(start: &Path) -> Vec<Picker> {
    let mut kdialog = background::command("kdialog");
    kdialog.arg("--getexistingdirectory").arg(start);
    let mut zenity = background::command("zenity");
    zenity.args(["--file-selection", "--directory", "--filename"]).arg(start);
    vec![Picker { command: kdialog, cancel_code: None }, Picker { command: zenity, cancel_code: None }]
}

/// Where the Windows picker starts. PowerShell joins every argument after `-Command` into the
/// script, so the folder comes through the environment, where it cannot become code.
#[cfg(any(windows, test))]
const START_VARIABLE: &str = "RUSTYSHELL_START";
#[cfg(any(windows, test))]
const WINDOWS_CANCEL: i32 = 3;

/// The dialog belongs to a hidden topmost form, so it opens in front of the application. The
/// path is printed as UTF-8, which the console's code page would garble.
#[cfg(any(windows, test))]
const FOLDER_SCRIPT: &str = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
    Add-Type -AssemblyName System.Windows.Forms; \
    $owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }; \
    $dialog = New-Object System.Windows.Forms.FolderBrowserDialog; \
    $dialog.SelectedPath = $env:RUSTYSHELL_START; \
    if ($dialog.ShowDialog($owner) -eq 'OK') { $dialog.SelectedPath } else { exit 3 }";

#[cfg(windows)]
fn pickers(start: &Path) -> Vec<Picker> {
    let mut powershell = background::command("powershell");
    powershell.args(["-NoProfile", "-STA", "-Command", FOLDER_SCRIPT]).env(START_VARIABLE, start);
    vec![Picker { command: powershell, cancel_code: Some(WINDOWS_CANCEL) }]
}

/// Asks for a folder. `Ok(None)` means the user cancelled.
pub fn pick_folder(start: &Path) -> Result<Option<PathBuf>, String> {
    run(pickers(start))
}

#[cfg(not(windows))]
fn file_pickers(start: &Path) -> Vec<Picker> {
    let mut kdialog = background::command("kdialog");
    kdialog.arg("--getopenfilename").arg(start);
    let mut zenity = background::command("zenity");
    zenity.args(["--file-selection", "--filename"]).arg(start);
    vec![Picker { command: kdialog, cancel_code: None }, Picker { command: zenity, cancel_code: None }]
}

#[cfg(windows)]
fn file_pickers(_start: &Path) -> Vec<Picker> {
    Vec::new()
}

/// Each chosen file comes on a line of its own.
#[cfg(any(windows, test))]
const FILES_SCRIPT: &str = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
    Add-Type -AssemblyName System.Windows.Forms; \
    $owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }; \
    $dialog = New-Object System.Windows.Forms.OpenFileDialog; \
    $dialog.Multiselect = $true; \
    $dialog.InitialDirectory = $env:RUSTYSHELL_START; \
    if ($dialog.ShowDialog($owner) -eq 'OK') { $dialog.FileNames } else { exit 3 }";

#[cfg(windows)]
fn files_pickers(start: &Path) -> Vec<Picker> {
    let mut powershell = background::command("powershell");
    powershell.args(["-NoProfile", "-STA", "-Command", FILES_SCRIPT]).env(START_VARIABLE, start);
    vec![Picker { command: powershell, cancel_code: Some(WINDOWS_CANCEL) }]
}

#[cfg(not(windows))]
fn files_pickers(start: &Path) -> Vec<Picker> {
    let mut kdialog = background::command("kdialog");
    kdialog.args(["--multiple", "--separate-output", "--getopenfilename"]).arg(start);
    let mut zenity = background::command("zenity");
    zenity.args(["--file-selection", "--multiple", "--separator=\n", "--filename"]).arg(start.join(""));
    vec![Picker { command: kdialog, cancel_code: None }, Picker { command: zenity, cancel_code: None }]
}

/// Asks for any number of files. None means the user cancelled.
pub fn pick_files(start: &Path) -> Result<Vec<PathBuf>, String> {
    let chosen = answer(files_pickers(start))?.unwrap_or_default();
    Ok(chosen.lines().map(|line| line.trim_end_matches('\r')).filter(|line| !line.is_empty()).map(PathBuf::from).collect())
}

/// Where the user keeps what is downloaded, or else their home folder.
pub fn downloads() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map_or_else(|| PathBuf::from("."), PathBuf::from);
    // The folder has another name in another language.
    let named = background::command("xdg-user-dir").arg("DOWNLOAD").output().ok().filter(|_| cfg!(unix));
    let named = named.map(|output| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()));
    named.into_iter().chain([home.join("Downloads")]).find(|folder| folder.is_absolute() && folder.is_dir()).unwrap_or(home)
}

/// Asks for a file. `Ok(None)` means the user cancelled.
pub fn pick_file(start: &Path) -> Result<Option<PathBuf>, String> {
    run(file_pickers(start))
}

fn run(pickers: Vec<Picker>) -> Result<Option<PathBuf>, String> {
    let path = answer(pickers)?.map(|path| path.trim().to_owned());
    Ok(path.filter(|path| !path.is_empty()).map(PathBuf::from))
}

/// What the first picker there is prints, or nothing after a cancel.
fn answer(pickers: Vec<Picker>) -> Result<Option<String>, String> {
    for mut picker in pickers {
        let Ok(output) = picker.command.output() else { continue };
        if !output.status.success() {
            let code = output.status.code();
            if picker.cancel_code.is_none() || code == picker.cancel_code {
                return Ok(None);
            }
            // A failing picker must say so, or the button seems to do nothing.
            let reason = String::from_utf8_lossy(&output.stderr);
            let reason = reason.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("no details");
            return Err(format!("The file dialog failed: {reason}"));
        }
        return Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()));
    }
    Err("No file dialog found: kdialog or zenity shows one.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picker(script: &str, cancel_code: Option<i32>) -> Picker {
        let mut command = Command::new(crate::git::script_shell());
        command.args(["-c", script]);
        Picker { command, cancel_code }
    }

    #[test]
    fn the_chosen_path_comes_back() {
        let found = run(vec![picker("echo /some/folder", None)]);
        assert_eq!(found, Ok(Some(PathBuf::from("/some/folder"))));
    }

    #[test]
    fn a_cancel_is_not_an_error() {
        assert_eq!(run(vec![picker("exit 1", None)]), Ok(None));
        assert_eq!(run(vec![picker("exit 3", Some(WINDOWS_CANCEL))]), Ok(None));
    }

    #[test]
    fn a_broken_picker_reports_why() {
        let found = run(vec![picker("echo 'Unexpected token' >&2; exit 1", Some(WINDOWS_CANCEL))]);
        assert!(found.as_ref().is_err_and(|error| error.contains("Unexpected token")), "{found:?}");
    }

    #[test]
    fn the_windows_script_cancels_with_its_own_code() {
        for script in [FOLDER_SCRIPT, FILES_SCRIPT] {
            assert!(script.contains(&format!("exit {WINDOWS_CANCEL}")));
            assert!(script.contains(&format!("$env:{START_VARIABLE}")));
        }
    }

    /// The script must parse, or PowerShell fails before any dialog opens.
    #[cfg(windows)]
    #[test]
    fn the_windows_script_parses() {
        for script in [FOLDER_SCRIPT, FILES_SCRIPT] {
            let output = Command::new("powershell")
                .args(["-NoProfile", "-Command", "$null = [ScriptBlock]::Create($env:SCRIPT_UNDER_TEST)"])
                .env("SCRIPT_UNDER_TEST", script)
                .output()
                .expect("powershell");
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_start_folder_never_becomes_part_of_the_script() {
        let start = Path::new("C:\\a'; Remove-Item x; '");
        let pickers = pickers(start);
        let command = &pickers[0].command;
        assert!(command.get_args().all(|argument| argument != start.as_os_str()));
        assert!(command.get_envs().any(|(name, value)| name == START_VARIABLE && value == Some(start.as_os_str())));
    }
}
