//! Folders the user can choose for what rustyshell keeps: `RUSTYSHELL_DATA` for the settings and
//! the terminals' sockets, `RUSTYSHELL_SANDBOXES` for the sandboxes' private homes.
//!
//! A chosen folder is taken as it is and checked before anything is written there: a disk that is
//! not mounted must stop the start, not leave new empty settings to be saved over the real ones.

use std::path::{Path, PathBuf};

/// The folder of `state.json` and of the terminals' sockets.
pub const DATA_VARIABLE: &str = "RUSTYSHELL_DATA";
/// The folder of the sandboxes' private homes.
pub const SANDBOXES_VARIABLE: &str = "RUSTYSHELL_SANDBOXES";

/// What a folder holds, which decides what it must support.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// Settings and sockets.
    Data,
    /// Private homes, where programs inside a sandbox run what they installed.
    Sandboxes,
}

/// The folder a variable names, checked, or `None` when it is not set.
pub fn chosen(variable: &str, purpose: Use) -> Result<Option<PathBuf>, String> {
    match std::env::var_os(variable).filter(|value| !value.is_empty()) {
        Some(value) => check(variable, Path::new(&value), purpose).map(Some),
        None => Ok(None),
    }
}

/// Whether `folder` can hold what `purpose` keeps there.
pub fn check(variable: &str, folder: &Path, purpose: Use) -> Result<PathBuf, String> {
    let named = || format!("{variable} is {}", folder.display());
    if !folder.is_absolute() {
        return Err(format!("{}, which is not a full path. Name the folder from the root, as {}.", named(), example()));
    }
    if !folder.is_dir() {
        return Err(format!(
            "{}, which is not an existing folder. Is its disk mounted? Create the folder or unset {variable}.",
            named()
        ));
    }
    let folder = crate::store::plain_path(std::fs::canonicalize(folder).map_err(|error| format!("{}: {error}", named()))?);
    let longest = longest_socket(&folder);
    if purpose == Use::Data && longest.as_os_str().len() > SOCKET_PATH {
        return Err(format!(
            "{}, too long a path for the terminals' sockets, which may take {} characters of the {SOCKET_PATH} allowed. Choose a shorter one.",
            named(),
            longest.as_os_str().len()
        ));
    }
    platform::check(&folder, purpose).map_err(|reason| format!("{}: {reason}", named()))?;
    Ok(folder)
}

fn example() -> &'static str {
    if cfg!(windows) { r"D:\rustyshell" } else { "/mnt/data/rustyshell" }
}

/// The room for a socket's path, `sun_path` holding it with its closing zero, on Windows too.
const SOCKET_PATH: usize = 107;

/// The longest numbers that name a terminal's and a Docker proxy's folders in practice: they
/// count from one for each run and each workspace.
const LONGEST_NUMBER: u32 = 999_999;

/// The longest path a socket gets under the data folder: the instance's folder, named after any
/// process, then a terminal's, or a Docker proxy's where there is Docker.
fn longest_socket(folder: &Path) -> PathBuf {
    let instance = folder.join("links").join(u32::MAX.to_string());
    let terminal = instance.join(LONGEST_NUMBER.to_string()).join(crate::link::SOCKET);
    let docker = instance.join(format!("docker-{LONGEST_NUMBER}")).join(crate::docker::SOCKET);
    if cfg!(unix) && docker.as_os_str().len() > terminal.as_os_str().len() { docker } else { terminal }
}

#[cfg(unix)]
mod platform {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::path::Path;

    use super::Use;

    pub fn check(folder: &Path, purpose: Use) -> Result<(), String> {
        let probe = folder.join(format!(".rustyshell-probe-{}", std::process::id()));
        let result = probe_permissions(&probe).and_then(|()| match purpose {
            Use::Data => probe_socket(&probe),
            Use::Sandboxes => Ok(()),
        });
        let _ = std::fs::remove_file(&probe);
        result?;
        if mounted_noexec(folder) {
            return Err(match purpose {
                Use::Data => "its disk is mounted noexec, so the link commands could not run.".to_owned(),
                Use::Sandboxes => "its disk is mounted noexec, so programs a sandbox installs could not run.".to_owned(),
            });
        }
        Ok(())
    }

    /// The settings hold the values of variables and the homes hold logins, so the disk must
    /// keep a file private: FAT and most NTFS mounts show every file to everyone.
    fn probe_permissions(probe: &Path) -> Result<(), String> {
        let cannot = |error: std::io::Error| format!("cannot write there: {error}.");
        let file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(probe).map_err(cannot)?;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        let mode = std::fs::metadata(probe).map_err(cannot)?.mode() & 0o777;
        if mode != 0o600 {
            return Err(format!(
                "its disk does not keep files private (a file made for its owner alone has mode {mode:o}). Choose a folder on a disk with Unix permissions."
            ));
        }
        Ok(())
    }

    fn probe_socket(probe: &Path) -> Result<(), String> {
        let _ = std::fs::remove_file(probe);
        let listener = std::os::unix::net::UnixListener::bind(probe)
            .map_err(|error| format!("its disk cannot hold the terminals' sockets: {error}. Choose a folder on a local disk."))?;
        drop(listener);
        Ok(())
    }

    fn mounted_noexec(folder: &Path) -> bool {
        let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else { return false };
        let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: the path is a valid C string and `stats` is a writable `statvfs`.
        let result = unsafe { libc::statvfs(path.as_ptr(), &raw mut stats) };
        result == 0 && stats.f_flag & libc::ST_NOEXEC != 0
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Path, Prefix};

    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, GENERIC_ALL, GENERIC_READ, LocalFree};
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce, IsWellKnownSid, PSECURITY_DESCRIPTOR,
        WELL_KNOWN_SID_TYPE, WinAnonymousSid, WinAuthenticatedUserSid, WinBuiltinUsersSid, WinInteractiveSid, WinWorldSid,
    };
    use windows_sys::Win32::Storage::FileSystem::{FILE_READ_DATA, GetDriveTypeW, GetVolumeInformationW};
    use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;

    use super::Use;

    const DRIVE_REMOTE: u32 = 4;

    fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    pub fn check(folder: &Path, _purpose: Use) -> Result<(), String> {
        let root = match folder.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => format!("{}:\\", char::from(letter)),
                _ => return Err("it is on a network share, which sandboxes cannot reach. Choose a folder on a local disk.".to_owned()),
            },
            _ => return Err("it is not on a drive.".to_owned()),
        };
        let root = wide(std::ffi::OsStr::new(&root));
        // SAFETY: `root` is a zero-terminated wide string.
        if unsafe { GetDriveTypeW(root.as_ptr()) } == DRIVE_REMOTE {
            return Err("it is on a network drive, which sandboxes cannot reach. Choose a folder on a local disk.".to_owned());
        }
        let mut system = [0u16; 32];
        // SAFETY: the buffers are valid for the lengths given; the others may be null.
        let read = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                system.as_mut_ptr(),
                system.len() as u32,
            )
        };
        let system = String::from_utf16_lossy(&system[..system.iter().position(|&unit| unit == 0).unwrap_or(0)]);
        if read == 0 || !system.eq_ignore_ascii_case("NTFS") {
            return Err(format!(
                "its disk is {}, not NTFS, which sandboxes' access and the terminals' sockets need.",
                if system.is_empty() { "of an unknown kind" } else { system.as_str() }
            ));
        }
        if let Some(group) = readable_by_others(folder)? {
            return Err(format!(
                "{group} can read it, and it would hold your settings or logins. Keep it to your account: icacls \"{}\" /inheritance:r /grant:r \"%USERNAME%:(OI)(CI)F\" /grant:r \"SYSTEM:(OI)(CI)F\"",
                folder.display()
            ));
        }
        Ok(())
    }

    /// The broad group the folder lets read, if any. Under the profile only its owner can, but a
    /// folder made at the top of another drive lets every user of the computer in.
    fn readable_by_others(folder: &Path) -> Result<Option<&'static str>, String> {
        let path = wide(folder.as_os_str());
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: the path is zero-terminated; the outputs are written by the call, and the
        // descriptor is freed below.
        let status = unsafe {
            GetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut dacl,
                std::ptr::null_mut(),
                &raw mut descriptor,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!("its access cannot be read (error {status})."));
        }
        let groups: [(WELL_KNOWN_SID_TYPE, &str); 5] = [
            (WinWorldSid, "Everyone"),
            (WinBuiltinUsersSid, "Every user of this computer"),
            (WinAuthenticatedUserSid, "Every signed-in user"),
            (WinInteractiveSid, "Every interactive user"),
            (WinAnonymousSid, "Anyone anonymous"),
        ];
        let found = if dacl.is_null() {
            Some("Everyone")
        } else {
            // SAFETY: `dacl` points into the descriptor, which lives until it is freed below.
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
                // Entries for what the folder will hold count too: they reach `state.json`.
                if allowed.Mask & (FILE_READ_DATA | GENERIC_READ | GENERIC_ALL) == 0 {
                    return None;
                }
                let sid = (&raw const allowed.SidStart).cast_mut().cast();
                // SAFETY: the SID follows the mask inside the entry.
                groups.iter().find(|(kind, _)| unsafe { IsWellKnownSid(sid, *kind) } != 0).map(|(_, name)| *name)
            })
        };
        // SAFETY: the descriptor was allocated by `GetNamedSecurityInfoW`.
        unsafe { LocalFree(descriptor) };
        Ok(found)
    }
}

#[cfg(test)]
#[path = "data_folders_tests.rs"]
mod tests;
