
use super::*;

#[test]
fn saved_verbatim_folders_load_plain() {
    let (store, _root) = temporary_store();
    let mut state = sample();
    state.workspaces[0].directory = PathBuf::from(r"\\?\D:\work");
    store.save(&state).expect("save");
    assert_eq!(store.load().workspaces[0].directory, PathBuf::from(r"D:\work"));
}

#[test]
fn drive_paths_lose_the_verbatim_prefix() {
    assert_eq!(plain_path(PathBuf::from(r"\\?\C:\Users\me")), PathBuf::from(r"C:\Users\me"));
    assert_eq!(plain_path(PathBuf::from(r"\\?\UNC\server\share")), PathBuf::from(r"\\?\UNC\server\share"));
    assert_eq!(plain_path(PathBuf::from("/home/me")), PathBuf::from("/home/me"));
}

#[cfg(windows)]
#[test]
fn a_resolved_folder_is_a_plain_drive_path() {
    let resolved = resolve_directory(&std::env::temp_dir().display().to_string()).expect("folder");
    assert!(!resolved.to_string_lossy().starts_with(r"\\?\"), "{}", resolved.display());
}

fn temporary_store() -> (Store, PathBuf) {
    let root = crate::test_folder::test_folder("store");
    (Store::at(root.join("nested").join(FILE_NAME)), root)
}

fn sample() -> SavedState {
    SavedState {
        font_size: 16.0,
        font_family: Some("Iosevka".to_owned()),
        active_workspace: Some(7),
        next_workspace: 8,
        sandbox_read_only: vec![PathBuf::from("/opt/agent")],
        ssh_key_folders: vec![PathBuf::from("/home/me/keys")],
        folder_programs: vec![crate::opener::FolderProgram::parse("Zed = zed").expect("zed")],
        git_name: Some("Me".to_owned()),
        git_email: Some("me@example.com".to_owned()),
        commands: vec![SavedCommand::new("gs", "git status").expect("command")],
        theme: crate::look::Theme::System,
        own_colors: {
            let mut colors = crate::look::LookColors::default();
            colors.of_mut(crate::look::Look::Light).background = crate::look::OwnColor::parse("#fdf6e3");
            colors
        },
        colors: crate::terminal::palette::ColorScheme::Tango,
        sidebar_width: Some(300.0),
        files_width: None,
        claude_usage: true,
        own_frame: Some(true),
        shell: Some(crate::shells::ShellCommand { program: "/bin/zsh".to_owned(), args: vec!["-l".to_owned()] }),
        groups: vec![WorkspaceGroup { id: 2, name: "Work".to_owned(), collapsed: true }],
        workspaces: vec![WorkspaceRecord {
            id: 7,
            name: "project".to_owned(),
            directory: PathBuf::from("/tmp/project"),
            isolation: Isolation::Offline,
            slot: 3,
            group: Some(2),
            hue: Some(crate::tile::Hue::Slate),
            letters: Some("PJ".to_owned()),
            opened: Some(1_790_000_000),
            ..WorkspaceRecord::default()
        }],
    }
}

#[test]
fn sandboxes_share_a_home_and_offline_workspaces_do_not() {
    let (store, _root) = temporary_store();
    assert_eq!(store.private_home(1, Isolation::Sandbox), store.private_home(2, Isolation::Sandbox));
    assert_ne!(store.private_home(1, Isolation::Offline), store.private_home(2, Isolation::Offline));
    assert_ne!(store.private_home(1, Isolation::Offline), store.private_home(1, Isolation::Sandbox));
}

#[test]
fn the_private_homes_can_live_apart_from_the_settings() {
    let (store, root) = temporary_store();
    let settings = store.folder().to_path_buf();
    assert_eq!(store.private_home(1, Isolation::Sandbox), settings.join("sandboxes").join("shared").join("home"));
    assert_eq!(store.protected(), std::slice::from_ref(&settings), "the homes are inside the settings' folder");

    let elsewhere = root.join("big-disk");
    let store = store.with_sandboxes(elsewhere.clone());
    assert_eq!(store.private_home(1, Isolation::Sandbox), elsewhere.join("shared").join("home"));
    assert_eq!(store.private_home(7, Isolation::Offline), elsewhere.join("7").join("home"));
    assert_eq!(store.protected(), [settings, elsewhere.clone()]);
    std::fs::create_dir_all(elsewhere.join("7").join("home")).expect("home");
    assert_eq!(store.private_homes(), [elsewhere.join("7").join("home")]);
}

#[test]
fn a_missing_file_gives_defaults() {
    let (store, _root) = temporary_store();
    assert_eq!(store.load(), SavedState::default());
}

#[test]
fn saved_state_survives_a_round_trip() {
    let (store, _root) = temporary_store();
    store.save(&sample()).expect("save");
    assert_eq!(store.load(), sample());
}

#[cfg(unix)]
#[test]
fn the_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let (store, _root) = temporary_store();
    store.save(&sample()).expect("save");
    let mode = fs::metadata(&store.path).expect("metadata").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_damaged_file_is_kept_for_recovery() {
    let (store, _root) = temporary_store();
    fs::create_dir_all(store.path.parent().expect("parent")).expect("directory");
    fs::write(&store.path, "{not json").expect("write");
    assert_eq!(store.load(), SavedState::default());
    assert!(store.path.with_extension("damaged").exists());
}

#[test]
fn a_file_that_cannot_be_read_is_not_replaced() {
    let (store, _root) = temporary_store();
    // A folder in the file's place stands for any failure to read what is there.
    fs::create_dir_all(store.path.join("kept")).expect("folder");
    assert_eq!(store.load(), SavedState::default());
    assert!(store.save(&sample()).is_err());
    assert!(store.path.join("kept").is_dir());
}

#[test]
fn missing_fields_take_their_defaults() {
    let (store, _root) = temporary_store();
    fs::create_dir_all(store.path.parent().expect("parent")).expect("directory");
    fs::write(&store.path, r#"{"workspaces":[]}"#).expect("write");
    assert_eq!(store.load().font_size, 14.0);
}

#[test]
fn resolves_only_existing_folders() {
    let temp = std::env::temp_dir();
    assert!(resolve_directory(temp.to_str().expect("utf-8")).is_ok());
    assert!(resolve_directory("/no/such/folder/anywhere").is_err());
    assert!(resolve_directory("   ").is_err());
}

#[test]
fn names_a_workspace_after_its_folder() {
    assert_eq!(folder_name(Path::new("/home/me/project")), "project");
    assert_eq!(folder_name(Path::new("/")), "/");
}

#[test]
fn a_save_made_later_is_there_when_the_state_is_read() {
    let (store, root) = temporary_store();
    let mut state = sample();
    // Several at once, as while zooming: the last one stays.
    for size in [10.0, 11.0, 12.0] {
        state.font_size = size;
        store.save_later(&state).expect("save");
    }
    assert_eq!(store.load().font_size, 12.0);
    state.font_size = 13.0;
    store.save_later(&state).expect("save");
    let path = root.join("nested").join(FILE_NAME);
    // Dropping the store waits for what it still has to write.
    drop(store);
    assert_eq!(Store::at(path).load().font_size, 13.0);
}

#[test]
fn the_local_network_is_saved_only_when_let_in() {
    let mut access = crate::sandbox::Access::default();
    assert_eq!(serde_json::to_string(&access).expect("json"), r#"{"docker":false}"#);
    access.local_network = true;
    let saved = serde_json::to_string(&access).expect("json");
    assert!(saved.contains(r#""local_network":true"#), "{saved}");
    assert_eq!(serde_json::from_str::<crate::sandbox::Access>(&saved).expect("json"), access);
}

#[test]
fn localhost_is_saved_only_when_let_in() {
    let access = crate::sandbox::Access { localhost: true, ..Default::default() };
    let saved = serde_json::to_string(&access).expect("json");
    assert_eq!(saved, r#"{"docker":false,"localhost":true}"#);
    assert_eq!(serde_json::from_str::<crate::sandbox::Access>(&saved).expect("json"), access);
}
