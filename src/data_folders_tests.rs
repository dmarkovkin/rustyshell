use std::path::{Path, PathBuf};

use super::{SANDBOXES_VARIABLE, Use, check};

/// An empty folder of its own for each test, removed after it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("rusty-data-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("folder");
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_usable_folder_is_taken_and_left_as_it_was() {
    let folder = Folder::new("usable");
    for purpose in [Use::Data, Use::Sandboxes] {
        let taken = check("RUSTYSHELL_DATA", &folder.0, purpose).expect("usable");
        assert_eq!(taken, crate::store::plain_path(std::fs::canonicalize(&folder.0).expect("real")));
    }
    assert_eq!(std::fs::read_dir(&folder.0).expect("list").count(), 0, "the probes are gone");
}

#[test]
fn a_relative_path_is_refused() {
    let error = check(SANDBOXES_VARIABLE, Path::new("relative/folder"), Use::Sandboxes).expect_err("relative");
    assert!(error.starts_with("RUSTYSHELL_SANDBOXES is relative"), "{error}");
    assert!(error.contains("not a full path"), "{error}");
}

#[test]
fn a_missing_folder_stops_the_start_rather_than_being_made() {
    let folder = Folder::new("missing");
    let missing = folder.0.join("unmounted");
    let error = check("RUSTYSHELL_DATA", &missing, Use::Data).expect_err("missing");
    assert!(error.contains("Is its disk mounted?"), "{error}");
    assert!(!missing.exists(), "nothing is made");
    std::fs::write(&missing, "a file").expect("file");
    assert!(check("RUSTYSHELL_DATA", &missing, Use::Data).is_err(), "a file is no folder");
}

#[test]
fn a_path_too_long_for_sockets_holds_only_sandboxes() {
    let folder = Folder::new("long");
    let deep = folder.0.join("a".repeat(80));
    std::fs::create_dir_all(&deep).expect("deep");
    let error = check("RUSTYSHELL_DATA", &deep, Use::Data).expect_err("too long");
    assert!(error.contains("too long a path for the terminals' sockets"), "{error}");
    assert!(check(SANDBOXES_VARIABLE, &deep, Use::Sandboxes).is_ok());
}

#[test]
fn the_longest_socket_is_counted_with_the_longest_names() {
    let longest = super::longest_socket(Path::new("/d"));
    let expected = if cfg!(unix) {
        format!("/d/links/{}/docker-999999/{}", u32::MAX, crate::docker::SOCKET)
    } else {
        format!("/d/links/{}/999999/{}", u32::MAX, crate::link::SOCKET)
    };
    assert_eq!(longest.as_os_str().len(), expected.len());
}

#[cfg(unix)]
#[test]
fn a_folder_open_to_everyone_still_keeps_files_private() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new("open");
    std::fs::set_permissions(&folder.0, std::fs::Permissions::from_mode(0o777)).expect("mode");
    // The files in it are made for their owner alone, which this disk keeps.
    assert!(check("RUSTYSHELL_DATA", &folder.0, Use::Data).is_ok());
}

/// A folder made at the top of a drive inherits the drive's access, which lets every user of
/// the computer read it, unlike one in the profile.
#[cfg(windows)]
#[test]
fn a_folder_other_users_can_read_is_refused() {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned());
    let open = PathBuf::from(format!("{drive}\\rusty-data-open-{}", std::process::id()));
    if std::fs::create_dir(&open).is_err() {
        eprintln!("skipped: cannot make a folder at the top of {drive}");
        return;
    }
    let result = check("RUSTYSHELL_DATA", &open, Use::Data);
    let _ = std::fs::remove_dir_all(&open);
    let error = result.expect_err("open to others");
    assert!(error.contains("can read it"), "{error}");
    assert!(error.contains("icacls"), "{error}");
}

#[cfg(windows)]
#[test]
fn a_network_share_is_refused() {
    let error = check("RUSTYSHELL_DATA", Path::new(r"\\localhost\C$"), Use::Data).expect_err("share");
    assert!(error.contains("network") || error.contains("not an existing folder"), "{error}");
}
