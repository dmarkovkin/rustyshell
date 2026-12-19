//! Where this program's own executable is, for starting sandboxes and the link command.
//!
//! Reinstalling replaces the file while the program runs, and Linux then reports the path with
//! ` (deleted)` appended, which starts nothing.

use std::io;
use std::path::PathBuf;

/// What a terminal starts to launch its sandbox. The terminal is a child of this process, and
/// in it `/proc/self/exe` is the running program, even when the file on disk was replaced.
pub fn launcher() -> io::Result<PathBuf> {
    if cfg!(target_os = "linux") { Ok(PathBuf::from("/proc/self/exe")) } else { std::env::current_exe() }
}

/// The installed program, for `rustyshell-link`: after a reinstall that is the newer version,
/// which speaks the same protocol. A sandbox cannot be shown the running copy instead, as its
/// user namespace may not open another process's executable.
pub fn installed() -> io::Result<PathBuf> {
    let path = std::env::current_exe()?;
    let text = path.to_string_lossy();
    Ok(text.strip_suffix(" (deleted)").map_or_else(|| path.clone(), PathBuf::from))
}

/// Whether a process with this id runs, so an instance's folder is not taken from it.
#[cfg(target_os = "linux")]
pub fn running(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(windows)]
pub fn running(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: the handle is checked, read once and closed.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code = 0;
        let alive = GetExitCodeProcess(handle, &mut code) != 0 && code == STILL_ACTIVE as u32;
        CloseHandle(handle);
        alive
    }
}

/// Elsewhere every folder is taken as in use, and stays.
#[cfg(not(any(target_os = "linux", windows)))]
pub fn running(_pid: u32) -> bool {
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_installed_program_is_a_real_path() {
        let path = super::installed().expect("path");
        assert!(path.exists() && !path.to_string_lossy().ends_with(" (deleted)"), "{}", path.display());
    }

    #[test]
    fn this_process_runs_and_a_made_up_one_does_not() {
        assert!(super::running(std::process::id()));
        assert!(!super::running(u32::MAX - 7));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_child_starts_the_running_program_by_its_own_name() {
        // A child runs /proc/self/exe as the parent's image, which a sandbox launch relies on.
        let output = std::process::Command::new(super::launcher().expect("launcher")).arg("--list").output().expect("start");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }
}
