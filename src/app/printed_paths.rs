//! Ctrl+click on a path a program printed: the file opens in the panel, at the line given.

use std::collections::VecDeque;
use std::path::{Component, Path, PathBuf};

use iced::Task;

use super::{App, Message};
use crate::preview::load::load;
use crate::store::plain_path;
use crate::terminal::paths::PrintedPath;

/// Folders that hold what programs made or fetched, whose files a bare name does not mean.
const PASSED_OVER: [&str; 3] = [".git", "node_modules", "target"];
/// How many entries of a workspace are looked at for a file.
const MAX_LOOKED_AT: usize = 200_000;
/// How many files of one name the notice lists.
const NAMED: usize = 3;

fn not_here(printed: &str) -> String {
    format!("{printed} is not a file in this workspace.")
}

/// The file `path` inside `workspace`. Paths leading out of the workspace, or to anything but a
/// regular file, are refused: the panel shows the workspace and nothing else.
fn inside(path: &Path, workspace: &Path) -> Option<PathBuf> {
    // Plain forms, as the tree holds them: Windows resolves to `\\?\C:\...` otherwise.
    let found = plain_path(std::fs::canonicalize(path).ok()?);
    let root = plain_path(std::fs::canonicalize(workspace).ok()?);
    let inside = found.strip_prefix(&root).ok()?;
    // Under the workspace as it is written, which is the tree's root: it may differ from the
    // resolved one, as Windows' short names (`RUNNER~1`) do.
    found.is_file().then(|| workspace.join(inside))
}

/// The file a printed path names: from one of `folders`, where the terminal is, or from the
/// workspace.
fn resolve(printed: &str, workspace: &Path, folders: &[PathBuf], home: Option<&Path>) -> Option<PathBuf> {
    if let (Some(rest), Some(home)) = (printed.strip_prefix("~/"), home) {
        return inside(&home.join(rest), workspace);
    }
    // Git writes `a/` and `b/` before the paths of a diff.
    let of_diff = printed.strip_prefix("a/").or_else(|| printed.strip_prefix("b/"));
    let from = |path: &str| folders.iter().map(PathBuf::as_path).chain([workspace]).find_map(|folder| inside(&folder.join(path), workspace));
    from(printed).or_else(|| of_diff.and_then(from))
}

/// Whether a file may be looked for by the end of its path, as programs leave out where it is.
fn is_end_of_path(printed: &str) -> bool {
    Path::new(printed).components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir)) && !printed.starts_with("~/")
}

/// The one file of `workspace` whose path ends in `printed`.
fn look_for(printed: &str, workspace: &Path) -> Result<PathBuf, String> {
    let end: PathBuf = Path::new(printed).components().filter(|part| matches!(part, Component::Normal(_))).collect();
    let mut found = Vec::new();
    let mut folders = VecDeque::from([workspace.to_path_buf()]);
    let mut left = MAX_LOOKED_AT;
    while let Some(folder) = folders.pop_front() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            left = left.saturating_sub(1);
            // Links are not followed, as they may lead around in a circle.
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() && !PASSED_OVER.iter().any(|name| entry.file_name() == *name) {
                folders.push_back(path);
            } else if kind.is_file() && path.ends_with(&end) {
                found.push(path);
            }
        }
        if left == 0 {
            break;
        }
    }
    match found.as_slice() {
        [] => Err(not_here(printed)),
        [file] => Ok(file.clone()),
        several => {
            let mut names: Vec<String> = several.iter().map(|path| path.strip_prefix(workspace).unwrap_or(path).display().to_string()).collect();
            names.sort();
            let more = if names.len() > NAMED { ", …" } else { "" };
            names.truncate(NAMED);
            Err(format!("Several files here end in {printed}: {}{more}", names.join(", ")))
        }
    }
}

impl App {
    pub(super) fn open_printed_path(&mut self, printed: PrintedPath) -> Task<Message> {
        let Some(workspace) = self.active_workspace().filter(|workspace| workspace.record.ssh.is_none()) else { return Task::none() };
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
        let folders = workspace.tabs.as_ref().map(|tabs| tabs.active().terminal.folders()).unwrap_or_default();
        let (id, root) = (workspace.record.id, workspace.record.directory.clone());
        let PrintedPath { path, line } = printed;
        if let Some(file) = resolve(&path, &root, &folders, home.as_deref()) {
            return self.show_printed(id, line, Ok(file));
        }
        if !is_end_of_path(&path) {
            return self.show_printed(id, line, Err(not_here(&path)));
        }
        crate::background::task(move || look_for(&path, &root), move |found| Message::PathFound { workspace: id, line, found })
    }

    /// Shows the file a printed path was found to name.
    pub(super) fn show_printed(&mut self, id: u64, line: Option<usize>, found: Result<PathBuf, String>) -> Task<Message> {
        // The user may have gone elsewhere meanwhile.
        let Some(index) = self.active.filter(|index| self.workspaces[*index].record.id == id) else { return Task::none() };
        let path = match found {
            Ok(path) => path,
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        self.notice = None;
        if !self.files_open {
            self.toggle_files();
        }
        let Some(panel) = &mut self.workspaces[index].files else { return Task::none() };
        panel.mode = super::file_panel::PanelMode::Files;
        panel.tree.reveal(&path);
        let request = panel.viewer.next();
        if let Some(line) = line {
            panel.viewer.jump_to(line.saturating_sub(1));
        }
        crate::background::task(move || load(&path), move |content| Message::FileLoaded { workspace: id, request, content })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(label: &str) -> PathBuf {
        let root = crate::test_folder::test_folder(label);
        for name in ["src/main.rs", "src/deep/only.rs", "src/deep/mod.rs", "src/mod.rs", "target/built.rs"] {
            let file = root.join(name);
            std::fs::create_dir_all(file.parent().expect("folder")).expect("folder");
            std::fs::write(file, "fn main() {}").expect("file");
        }
        root
    }

    #[test]
    fn only_files_inside_the_workspace_open() {
        let root = folder("printed");
        let found = |printed: &str| resolve(printed, &root, &[], None);
        assert!(found("src/main.rs").expect("inside").ends_with("src/main.rs"));
        assert!(found("./src/../src/main.rs").is_some());
        assert!(found("b/src/main.rs").is_some(), "from a diff");
        assert!(found("src").is_none(), "a folder is not a file");
        assert!(found("../outside.txt").is_none());
        assert!(found("/etc/hosts").is_none(), "an absolute path outside");
        assert!(found("missing.rs").is_none());
        assert!(resolve("only.rs", &root, &[root.join("src/deep")], None).is_some(), "where the terminal is");
        assert!(resolve("hosts", &root, &["/etc".into()], None).is_none(), "the terminal is outside");
    }

    #[test]
    fn a_file_is_found_by_the_end_of_its_path() {
        let root = folder("printed-end");
        assert_eq!(look_for("only.rs", &root), Ok(root.join("src/deep/only.rs")));
        assert_eq!(look_for("./deep/mod.rs", &root), Ok(root.join("src/deep/mod.rs")));
        assert!(look_for("mod.rs", &root).is_err_and(|error| error.contains("Several") && error.contains("deep")));
        assert!(look_for("built.rs", &root).is_err(), "made by a program");
        assert!(look_for("ly.rs", &root).is_err(), "only whole names");
        assert!(!is_end_of_path("../only.rs") && !is_end_of_path("/only.rs") && !is_end_of_path("~/only.rs"));
    }
}
