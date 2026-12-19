//! Hands web links to the system browser and files to the programs the system associates with
//! them. Rustyshell itself makes no connections.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::background;
use crate::shells::ShellCommand;

/// Terminal output is untrusted, so only plain web addresses may leave it.
fn is_web_link(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && !uri.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[cfg(windows)]
fn command(uri: &str) -> Command {
    let mut command = background::command("rundll32");
    command.args(["url.dll,FileProtocolHandler", uri]);
    command
}

#[cfg(not(windows))]
fn command(uri: &str) -> Command {
    let mut command = background::command("xdg-open");
    command.arg(uri);
    command
}

/// Types that the system would run rather than show: programs, scripts, shortcuts, installers,
/// disk images, help files and the like, and documents that carry macros. A file left in a
/// sandboxed project could otherwise start outside the sandbox with one click.
const RUN_ON_OPEN: [&str; 94] = [
    "exe", "com", "bat", "cmd", "msi", "msp", "mst", "ps1", "psm1", "psd1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta",
    "scr", "pif", "cpl", "lnk", "url", "reg", "inf", "msc", "scf", "gadget", "application", "appref-ms", "jar", "appimage",
    "desktop", "sh", "bash", "zsh", "fish", "csh", "py", "pyw", "pl", "rb", "php", "run", "command", "action",
    "chm", "hlp", "msix", "msixbundle", "appx", "appxbundle", "appinstaller", "settingcontent-ms", "library-ms",
    "search-ms", "searchconnector-ms", "website", "diagcab", "diagcfg", "xll", "sct", "wsc", "ws", "vb", "jnlp", "ps1xml",
    "ps2", "psc1", "msh", "cab", "iso", "img", "vhd", "vhdx", "docm", "dotm", "xlsm", "xltm", "xlam", "pptm", "potm", "ppam",
    "ppsm", "sldm", "accde", "mde", "ade", "adp", "deb", "rpm", "flatpakref", "flatpak", "snap", "ksh",
];

/// How files start that the system runs whatever their name says: a script's `#!`, a Linux or
/// Windows program, a desktop entry. On Linux the type is told by the content, not the name.
const RUN_ON_OPEN_STARTS: [&[u8]; 4] = [b"#!", b"\x7fELF", b"MZ", b"[Desktop Entry]"];

fn runs_by_content(path: &Path) -> bool {
    use std::io::Read;
    let mut start = Vec::new();
    let read = std::fs::File::open(path).and_then(|file| file.take(64).read_to_end(&mut start));
    read.is_ok() && RUN_ON_OPEN_STARTS.iter().any(|magic| start.trim_ascii_start().starts_with(magic))
}

/// Why `path` must not be handed to the system, if it must not.
fn refusal(path: &Path) -> Option<&'static str> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return Some("Only files open in other programs.");
    }
    let extension = path.extension().map(|value| value.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if RUN_ON_OPEN.contains(&extension.as_str()) || runs_by_content(path) {
        return Some("Programs and scripts are not started from here; run them in a terminal.");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 != 0 {
            return Some("Executable files are not started from here; run them in a terminal.");
        }
    }
    None
}

#[cfg(windows)]
fn file_command(path: &Path) -> Command {
    let mut command = background::command("explorer.exe");
    command.arg(path);
    command
}

#[cfg(not(windows))]
fn file_command(path: &Path) -> Command {
    let mut command = background::command("xdg-open");
    command.arg(path);
    command
}

/// Opens a file in the program the system associates with its type. A link is judged by what
/// it points to.
pub fn open_file(path: &Path) -> Result<(), String> {
    let target = std::fs::canonicalize(path).map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
    if let Some(reason) = refusal(&target) {
        return Err(reason.to_owned());
    }
    start(file_command(&target)).map_err(|error| format!("Cannot open {}: {error}", path.display()))
}

fn start(mut command: Command) -> io::Result<()> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    // Collect the exit status so the launcher does not stay a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// A program the file panel opens folders in, such as an editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderProgram {
    pub name: String,
    /// The folder follows the arguments.
    pub command: ShellCommand,
}

impl FolderProgram {
    /// The editors offered until the user changes the list.
    pub fn defaults() -> Vec<Self> {
        vec![Self { name: "VS Code".to_owned(), command: ShellCommand { program: "code".to_owned(), args: Vec::new() } }]
    }

    /// Reads `name = program arguments`, or only the command, which is then named by its program.
    pub fn parse(line: &str) -> Result<Self, String> {
        let (name, command) = match line.split_once('=') {
            Some((name, command)) => (name.trim().to_owned(), command),
            None => (String::new(), line),
        };
        let command = ShellCommand::parse(command)?;
        let name = if name.is_empty() {
            // Either separator, so a Windows path names its program on every system.
            let file = command.program.rsplit(['/', '\\']).next().unwrap_or(&command.program);
            let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
            if stem.is_empty() { file.to_owned() } else { stem.to_owned() }
        } else {
            name
        };
        Ok(Self { name, command })
    }

    /// Whether the program is installed, where this application would find it.
    pub fn installed(&self) -> bool {
        let found = find_program(&self.command.program).display().to_string();
        crate::shells::exists(&ShellCommand { program: found, args: Vec::new() })
    }
}

/// The folder at `path`, resolved, if it is one inside `root`.
fn folder_inside(path: &Path, root: &Path) -> Result<PathBuf, String> {
    let target = std::fs::canonicalize(path).map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
    let root = std::fs::canonicalize(root).map_err(|error| format!("Cannot open {}: {error}", root.display()))?;
    if !target.is_dir() {
        return Err("Only folders open there.".to_owned());
    }
    if !target.starts_with(&root) {
        return Err("Only folders inside the workspace open from here.".to_owned());
    }
    Ok(crate::store::plain_path(target))
}

#[cfg(windows)]
fn folder_command(path: &Path) -> Command {
    let mut command = background::command("explorer.exe");
    command.arg(path);
    command
}

#[cfg(not(windows))]
fn folder_command(path: &Path) -> Command {
    let mut command = background::command("xdg-open");
    command.arg(path);
    command
}

/// Shows a folder of the workspace in the system's file manager.
pub fn open_folder(path: &Path, root: &Path) -> Result<(), String> {
    let target = folder_inside(path, root)?;
    start(folder_command(&target)).map_err(|error| format!("Cannot open {}: {error}", target.display()))
}

/// Where a program named without a folder lives. Windows finds only `.exe` files by itself,
/// while editors such as VS Code put a `code.cmd` on the `PATH`.
#[cfg(windows)]
fn find_program(program: &str) -> PathBuf {
    let path = Path::new(program);
    if path.components().count() > 1 || path.extension().is_some() {
        return path.to_path_buf();
    }
    let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned());
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths)
        .flat_map(|folder| extensions.split(';').filter(|ext| !ext.is_empty()).map(move |ext| folder.join(format!("{program}{ext}"))))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| path.to_path_buf())
}

#[cfg(not(windows))]
fn find_program(program: &str) -> PathBuf {
    PathBuf::from(program)
}

/// The command that opens `folder` in `program`.
fn program_command(program: &FolderProgram, folder: &Path) -> Command {
    let mut command = background::command(find_program(&program.command.program));
    command.args(&program.command.args).arg(folder);
    command
}

/// Opens a folder of the workspace in a program of the user's list, outside any sandbox.
pub fn open_folder_in(program: &FolderProgram, path: &Path, root: &Path) -> Result<(), String> {
    let target = folder_inside(path, root)?;
    start(program_command(program, &target)).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => format!("{} is not found: {} is not installed or not on the PATH.", program.name, program.command.program),
        _ => format!("Cannot start {}: {error}", program.name),
    })
}

pub fn open_link(uri: &str) -> io::Result<()> {
    if !is_web_link(uri) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a web link"));
    }
    start(command(uri))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, executable: bool) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("rustyshell-open-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        let path = folder.join(name);
        std::fs::write(&path, b"data").expect("file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if executable { 0o755 } else { 0o644 };
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("mode");
        }
        let _ = executable;
        path
    }

    #[test]
    fn documents_open_and_programs_do_not() {
        assert_eq!(refusal(&file("report.pdf", false)), None);
        assert_eq!(refusal(&file("photo.JPG", false)), None);
        for name in ["setup.exe", "run.BAT", "tool.ps1", "shortcut.lnk", "app.desktop", "script.py", "build.sh"] {
            assert!(refusal(&file(name, false)).is_some(), "{name}");
        }
        assert!(refusal(file("report.pdf", false).parent().expect("folder")).is_some(), "a folder");
    }

    #[test]
    fn a_program_under_a_harmless_name_is_refused() {
        let folder = file("report.pdf", false).parent().expect("folder").to_path_buf();
        for (name, content) in [("notes", &b"#!/bin/sh\nrm -rf ~\n"[..]), ("photo.dat", b"\x7fELF\x02"), ("entry.txt", b"\n[Desktop Entry]\nExec=x")] {
            let path = folder.join(name);
            std::fs::write(&path, content).expect("file");
            assert!(refusal(&path).is_some(), "{name}");
        }
        for name in ["help.CHM", "book.xlsm", "disk.iso", "app.msix"] {
            assert!(refusal(&file(name, false)).is_some(), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_executable_without_a_telling_name_is_refused() {
        assert!(refusal(&file("tool", true)).is_some());
    }

    #[test]
    fn folder_programs_read_a_name_and_a_command() {
        let zed = FolderProgram::parse(" Zed = zed --new ").expect("zed");
        assert_eq!((zed.name.as_str(), zed.command.program.as_str(), zed.command.args.as_slice()), ("Zed", "zed", &["--new".to_owned()][..]));
        let named = FolderProgram::parse(r#""C:\Program Files\Sublime\subl.exe" -n"#).expect("subl");
        assert_eq!(named.name, "subl");
        let line = format!("{} = {}", zed.name, zed.command.to_line());
        assert_eq!(FolderProgram::parse(&line).expect("again"), zed);
        assert!(FolderProgram::parse("Nothing = ").is_err());
    }

    #[test]
    fn the_folder_comes_after_the_arguments() {
        let program = FolderProgram::parse("Code = code --new-window").expect("code");
        let command = program_command(&program, Path::new("/tmp/project"));
        let arguments: Vec<_> = command.get_args().map(|argument| argument.to_string_lossy().into_owned()).collect();
        assert_eq!(arguments, ["--new-window", "/tmp/project"]);
    }

    #[test]
    fn only_folders_inside_the_workspace_open() {
        let file = file("report.pdf", false);
        let folder = file.parent().expect("folder");
        let inner = folder.join("inner");
        std::fs::create_dir_all(&inner).expect("inner");
        assert!(folder_inside(&inner, folder).is_ok());
        assert!(folder_inside(&file, folder).is_err(), "a file");
        assert!(folder_inside(folder, &inner).is_err(), "a folder above the workspace");
        assert!(folder_inside(&folder.join("absent"), folder).is_err());
    }

    #[test]
    fn accepts_web_links() {
        assert!(is_web_link("https://example.com/a?b=c"));
        assert!(is_web_link("HTTP://example.com"));
    }

    #[test]
    fn refuses_everything_else() {
        assert!(!is_web_link("file:///etc/passwd"));
        assert!(!is_web_link("javascript:alert(1)"));
        assert!(!is_web_link("--help"));
        assert!(!is_web_link("https://a b"));
        assert!(!is_web_link("https://a\nb"));
    }
}
