//! What terminals report and what is typed into them: titles, activity, exits, shortcuts.

use alacritty_terminal::event::Event;

use super::update::DEFAULT_FONT_SIZE;
use super::{APP_NAME, App, Message};
use crate::opener::open_link;
use crate::terminal::input::Shortcut;
use crate::terminal::view::Action;
use crate::sandbox::Isolation;
use crate::tabs::Tabs;
use crate::terminal::{Closer, GridSize, Launch, TerminalEvent, TerminalId};

/// What goes on once the terminals in its way have ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterEnd {
    CloseTab(TerminalId),
    RemoveWorkspace(u64),
    /// `reopen` when the workspace ran a terminal, which then starts again at the new level.
    SetIsolation { workspace: u64, level: Isolation, reopen: bool },
}

impl AfterEnd {
    /// What it works on: a terminal or a workspace, one request at a time for each.
    fn key(&self) -> (bool, u64) {
        match self {
            Self::CloseTab(id) => (false, *id),
            Self::RemoveWorkspace(id) | Self::SetIsolation { workspace: id, .. } => (true, *id),
        }
    }
}

/// More of a title than a tab or a list ever shows.
const MAX_TITLE: usize = 200;
/// What `ssh` exits with when it fails itself, rather than passing on the remote command's code.
const SSH_FAILED: i32 = 255;

/// A program's title without the mark some put before it to show their state, such as an
/// agent's turning circle: the tab's own mark shows that. A mark is one symbol and a space.
fn without_mark(title: &str) -> &str {
    let mut characters = title.chars();
    match (characters.next(), characters.next()) {
        (Some(mark), Some(' ')) if !mark.is_ascii() && !mark.is_alphanumeric() && !characters.as_str().trim().is_empty() => {
            characters.as_str().trim_start()
        }
        _ => title,
    }
}

impl App {
    /// The workspace and tab position of a terminal.
    pub(super) fn locate(&self, id: TerminalId) -> Option<(usize, usize)> {
        self.workspaces.iter().enumerate().find_map(|(index, workspace)| {
            let tab = workspace.tabs.as_ref()?.position(|tab| tab.id == id)?;
            Some((index, tab))
        })
    }

    /// The user's close: what the tab runs ends first, and the tab stays if that cannot be confirmed.
    pub(super) fn close_tab_by_user(&mut self, id: TerminalId) {
        self.end_terminals(vec![id], AfterEnd::CloseTab(id));
    }

    /// Ends what these terminals run, away from the window: the processes may take seconds to
    /// go. [`Self::terminals_ended`] then goes on with `after`, or says why nothing is removed.
    pub(super) fn end_terminals(&mut self, ids: Vec<TerminalId>, after: AfterEnd) {
        // Asked for already, and still under way.
        if !self.ending.insert(after.key()) {
            return;
        }
        let closers: Vec<(String, Closer)> = ids
            .iter()
            .filter_map(|id| {
                let (workspace, tab) = self.locate(*id)?;
                let tab = self.workspaces[workspace].tabs.as_ref()?.iter().nth(tab)?;
                Some((tab.label().to_owned(), tab.terminal.closer()))
            })
            .collect();
        if closers.is_empty() {
            return self.terminals_ended(after, ids, Ok(()));
        }
        let end = move || closers.iter().try_for_each(|(label, closer)| closer.close().map_err(|error| format!("{label} stays open: {error}")));
        self.defer(crate::background::task(end, move |result| Message::TerminalsEnded { after, ended: ids, result }));
    }

    /// What follows the end of `ended`, or the notice of why they stay.
    pub(super) fn terminals_ended(&mut self, after: AfterEnd, ended: Vec<TerminalId>, result: Result<(), String>) {
        self.ending.remove(&after.key());
        if let Err(error) = result {
            self.notice = Some(error);
            return;
        }
        self.notice = None;
        match after {
            AfterEnd::CloseTab(id) => self.close_tab(id),
            AfterEnd::RemoveWorkspace(id) | AfterEnd::SetIsolation { workspace: id, .. } => {
                let Some(index) = self.workspaces.iter().position(|workspace| workspace.record.id == id) else { return };
                // A terminal opened there meanwhile must end as well.
                let running: Vec<TerminalId> = self.workspaces[index].tabs.iter().flat_map(|tabs| tabs.iter().map(|tab| tab.id)).collect();
                if running.iter().any(|id| !ended.contains(id)) {
                    return self.end_terminals(running, after);
                }
                match after {
                    AfterEnd::SetIsolation { level, reopen, .. } => self.finish_isolation(index, level, reopen),
                    _ => self.finish_removal(index),
                }
            }
        }
    }

    pub(super) fn close_tab(&mut self, id: TerminalId) {
        let Some((workspace, tab)) = self.locate(id) else { return };
        let tabs = &mut self.workspaces[workspace].tabs;
        if tabs.as_mut().is_some_and(|tabs| !tabs.remove(tab)) {
            *tabs = None;
        }
        self.stop_unused_docker(workspace);
        self.forget_terminals([id]);
        self.sync_visibility();
    }

    pub(super) fn handle_terminal_event(&mut self, event: TerminalEvent) {
        let (id, event) = match event {
            TerminalEvent::Activity { id, busy } => {
                if let Some((workspace, tab)) = self.locate(id)
                    && let Some(tabs) = &mut self.workspaces[workspace].tabs
                {
                    let tab = tabs.get_mut(tab);
                    if tab.busy != busy {
                        tab.busy = busy;
                        tab.since = std::time::Instant::now();
                    }
                }
                return;
            }
            TerminalEvent::Emulator { id, event } => (id, event),
        };
        if let Event::ChildExit(status) = &event
            && let Some(code) = status.code().filter(|&code| code == SSH_FAILED)
            && let Some((workspace, tab)) = self.locate(id)
            && self.workspaces[workspace].record.ssh.is_some()
            && let Some(tabs) = &mut self.workspaces[workspace].tabs
        {
            tabs.get_mut(tab).failed = Some(code);
            return;
        }
        if matches!(event, Event::Exit | Event::ChildExit(_)) {
            let failed = self.locate(id).and_then(|(workspace, tab)| self.workspaces[workspace].tabs.as_ref()?.iter().nth(tab)?.failed);
            if failed.is_none() {
                self.close_tab(id);
            }
            return;
        }
        let Some((workspace, index)) = self.locate(id) else { return };
        let colors = self.colors;
        let Some(tabs) = &mut self.workspaces[workspace].tabs else { return };
        let tab = tabs.get_mut(index);
        match event {
            Event::Wakeup => tab.terminal.acknowledge_wakeup(),
            // A program names its tab, and may try any length.
            Event::Title(title) => {
                tab.title = without_mark(&title).chars().filter(|character| !character.is_control()).take(MAX_TITLE).collect();
            }
            Event::ResetTitle => tab.title.clone_from(&tab.shell),
            event => tab.terminal.answer(event, colors),
        }
    }

    fn handle_shortcut(&mut self, shortcut: Shortcut) {
        match shortcut {
            Shortcut::ToggleFiles => self.toggle_files(),
            Shortcut::NewTab => self.open_terminal(Launch::default()),
            Shortcut::CloseTab => {
                if let Some(id) = self.active_tabs().map(|tabs| tabs.active().id) {
                    self.close_tab_by_user(id);
                }
            }
            Shortcut::NextTab => {
                if let Some(tabs) = self.active_tabs_mut() {
                    tabs.next();
                }
                self.sync_visibility();
            }
            Shortcut::PreviousTab => {
                if let Some(tabs) = self.active_tabs_mut() {
                    tabs.previous();
                }
                self.sync_visibility();
            }
            Shortcut::NextWorkspace => self.step_workspace(true),
            Shortcut::PreviousWorkspace => self.step_workspace(false),
            Shortcut::ZoomIn => self.zoom(self.font_size + 1.0),
            Shortcut::ZoomOut => self.zoom(self.font_size - 1.0),
            Shortcut::ZoomReset => self.zoom(DEFAULT_FONT_SIZE),
            // The terminal widget handles these with its clipboard access, and `update` the
            // search, which needs a task to focus its input.
            Shortcut::Copy | Shortcut::Paste | Shortcut::Search | Shortcut::Commands => {}
        }
    }

    pub(super) fn handle_action(&mut self, action: Action) {
        match action {
            Action::Focus => self.release_keyboard(),
            Action::Shortcut(shortcut) => self.handle_shortcut(shortcut),
            Action::OpenLink(uri) => {
                if let Err(error) = open_link(&uri) {
                    eprintln!("{APP_NAME}: cannot open link: {error}");
                }
            }
            Action::Resize(size) => self.resize_terminals(size),
            Action::Input(bytes) => {
                if let Some(tabs) = self.active_tabs_mut() {
                    tabs.active_mut().input(bytes);
                }
            }
            action => {
                let Some(terminal) = self.active_terminal() else { return };
                match action {
                    Action::Send(bytes) => terminal.send(bytes),
                    Action::Scroll(lines) => terminal.scroll(lines),
                    _ => {}
                }
            }
        }
    }

    /// Gives the shown terminal's size to every terminal that would be shown in its place: all
    /// tabs of the workspaces laid out alike, which only the file panel of a local folder tells
    /// apart. A hidden terminal that kept its old size would take the new one as it appears,
    /// and its program would wipe and redraw its screen in the moment it is looked at.
    fn resize_terminals(&mut self, size: GridSize) {
        let Some(local) = self.active_workspace().map(|workspace| workspace.record.ssh.is_none()) else { return };
        let alike = self.workspaces.iter_mut().filter(|workspace| workspace.record.ssh.is_none() == local);
        for tab in alike.flat_map(|workspace| workspace.tabs.iter_mut().flat_map(Tabs::iter_mut)) {
            tab.terminal.resize(size);
        }
    }

    /// The workspace whose repository may have changed when a terminal stops or exits.
    pub(super) fn git_trigger(&self, event: &TerminalEvent) -> Option<usize> {
        match event {
            TerminalEvent::Activity { id, busy: false } => self.locate(*id).map(|(index, _)| index),
            TerminalEvent::Emulator { id, event: Event::Exit | Event::ChildExit(_) } => {
                self.locate(*id).map(|(index, _)| index)
            }
            _ => None,
        }
    }

}

#[cfg(test)]
mod tests {
    use super::without_mark;

    #[test]
    fn a_title_loses_the_mark_before_it() {
        assert_eq!(without_mark("◐ Активность"), "Активность");
        assert_eq!(without_mark("✳ Claude Code"), "Claude Code");
        assert_eq!(without_mark("⠂ build"), "build");
        assert_eq!(without_mark("vim notes"), "vim notes");
        assert_eq!(without_mark("~ notes"), "~ notes");
        assert_eq!(without_mark("я дома"), "я дома");
        assert_eq!(without_mark("◐ "), "◐ ");
        assert_eq!(without_mark(""), "");
    }
}
