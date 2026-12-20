//! Ctrl+click on a path a program printed: the file opens in the panel, at the line given.

use std::path::{Path, PathBuf};

use iced::Task;

use super::{App, Message};
use crate::preview::load::load;
use crate::store::plain_path;
use crate::terminal::paths::PrintedPath;

/// The file a printed path names inside `workspace`. Paths leading out of the workspace, or to
/// anything but a regular file, are refused: the panel shows the workspace and nothing else.
pub fn resolve(printed: &str, workspace: &Path, home: Option<&Path>) -> Result<PathBuf, String> {
    let path = match (printed.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => workspace.join(printed),
    };
    let not_here = || format!("{printed} is not a file in this workspace.");
    // Plain forms, as the tree holds them: Windows resolves to `\\?\C:\...` otherwise.
    let found = plain_path(std::fs::canonicalize(&path).map_err(|_| not_here())?);
    let root = plain_path(std::fs::canonicalize(workspace).map_err(|_| not_here())?);
    let inside = found.strip_prefix(&root).map_err(|_| not_here())?;
    if !found.is_file() {
        return Err(not_here());
    }
    // Under the workspace as it is written, which is the tree's root: it may differ from the
    // resolved one, as Windows' short names (`RUNNER~1`) do.
    Ok(workspace.join(inside))
}

const JUMP_TOKEN: u64 = 1 << 63;

impl App {
    pub(super) fn open_printed_path(&mut self, printed: PrintedPath) -> Task<Message> {
        let Some(index) = self.active else { return Task::none() };
        if self.workspaces[index].record.ssh.is_some() {
            return Task::none();
        }
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
        let path = match resolve(&printed.path, &self.workspaces[index].record.directory, home.as_deref()) {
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
        let workspace = &mut self.workspaces[index];
        let id = workspace.record.id;
        let Some(panel) = &mut workspace.files else { return Task::none() };
        panel.mode = super::file_panel::PanelMode::Files;
        panel.search = None;
        panel.tree.reveal(&path);
        panel.request += 1;
        // Its own range of tokens, so a search step of the same number does not count as done.
        panel.jump = printed.line.map(|line| (panel.request | JUMP_TOKEN, line.saturating_sub(1)));
        let request = panel.request;
        crate::background::task(move || load(&path), move |content| Message::FileLoaded { workspace: id, request, content })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_inside_the_workspace_open() {
        let root = std::env::temp_dir().join(format!("rustyshell-printed-{}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).expect("folder");
        std::fs::write(root.join("src").join("main.rs"), "fn main() {}").expect("file");
        let inside = resolve("src/main.rs", &root, None).expect("inside");
        assert!(inside.ends_with("src/main.rs"));
        assert!(resolve("./src/../src/main.rs", &root, None).is_ok());
        assert!(resolve("src", &root, None).is_err(), "a folder is not a file");
        assert!(resolve("../outside.txt", &root, None).is_err());
        assert!(resolve("/etc/hosts", &root, None).is_err(), "an absolute path outside");
        assert!(resolve("missing.rs", &root, None).is_err());
    }
}
