//! What terminals report and what is typed into them: titles, activity, exits, shortcuts.

use alacritty_terminal::event::Event;

use super::update::DEFAULT_FONT_SIZE;
use super::tab_name::read_title;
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

/// The name of this computer, as shells put it in titles.
fn host_name() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        #[cfg(unix)]
        {
            let mut name = [0_u8; 256];
            // SAFETY: the buffer is as long as the call is told, and stays alive during it.
            let read = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) };
            let end = name.iter().position(|byte| *byte == 0).unwrap_or(name.len());
            if read == 0 { String::from_utf8_lossy(&name[..end]).into_owned() } else { String::new() }
        }
        #[cfg(not(unix))]
        std::env::var("COMPUTERNAME").unwrap_or_default()
    })
}

/// A shell's title without the user, who is known: `me@host:~/project` becomes `~/project`. The
/// host stays unless it is `here`, as after `ssh` to another one it tells where one is.
fn without_user(title: &str, here: impl Fn(&str) -> bool) -> String {
    let word = |part: &str| !part.is_empty() && part.chars().all(|character| character.is_alphanumeric() || "._-".contains(character));
    let Some((user, rest)) = title.split_once('@') else { return title.to_owned() };
    let (host, place) = rest.split_once(':').unwrap_or((rest, ""));
    if !word(user) || !word(host) {
        return title.to_owned();
    }
    match place.trim() {
        "" => host.to_owned(),
        place if here(host) => place.to_owned(),
        place => format!("{host}: {place}"),
    }
}

/// A title that begins with the home folder, which has the user's name in it, begins with `~`.
fn with_short_home(title: String, home: Option<&str>) -> String {
    match home.filter(|home| !home.is_empty()).and_then(|home| title.strip_prefix(home)) {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\', ' ']) => format!("~{rest}"),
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
        let item = &mut self.workspaces[workspace];
        if item.tabs.as_mut().is_some_and(|tabs| !tabs.remove(tab)) {
            item.tabs = None;
            item.record.opened = Some(crate::usage::now());
        }
        self.open_missing_ports(workspace);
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
                    if tab.busy != busy && !(busy && tab.failed.is_some()) {
                        tab.busy = busy;
                        tab.since = std::time::Instant::now();
                    }
                }
                return;
            }
            TerminalEvent::Command { id, command } => {
                if let Some((workspace, tab)) = self.locate(id)
                    && let Some(tabs) = &mut self.workspaces[workspace].tabs
                {
                    let clean = |command: String| command.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).take(MAX_TITLE).collect();
                    tabs.get_mut(tab).commands.found(command.map(clean));
                }
                return;
            }
            TerminalEvent::Emulator { id, event } => (id, event),
        };
        if let Event::ChildExit(status) = &event
            && let Some((workspace, tab)) = self.locate(id)
            && self.workspaces[workspace].record.ssh.is_some()
            && let Some(tabs) = &mut self.workspaces[workspace].tabs
            && let tab = tabs.get_mut(tab)
            && let code = status.code().unwrap_or(SSH_FAILED)
            && (code == SSH_FAILED || tab.adds_key)
        {
            if code == 0 {
                self.close_tab(id);
                // The agent holds the key now, which may let the file panel in.
                return self.read_again(workspace);
            }
            tab.failed = Some(code);
            // Its last words count as work, whose end nobody would report.
            tab.busy = false;
            self.open_missing_ports(workspace);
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
        // A bookmark's name says where it leads, and a sandbox calls itself by a name of its own.
        let remote = self.workspaces[workspace].record.ssh.is_some();
        let here = |host: &str| remote || host == "localhost" || host == "sandbox" || host.split('.').next() == host_name().split('.').next();
        let Some(tabs) = &mut self.workspaces[workspace].tabs else { return };
        let tab = tabs.get_mut(index);
        match event {
            Event::Wakeup => tab.terminal.acknowledge_wakeup(),
            // A program names its tab, and may try any length.
            Event::Title(title) => {
                let title: String = without_mark(&title).chars().filter(|character| !character.is_control()).take(MAX_TITLE).collect();
                let (title, command) = read_title(&title);
                tab.commands.typed(command);
                let home = crate::sandbox::real_home();
                tab.title = with_short_home(without_user(&title, here), home.as_deref().and_then(std::path::Path::to_str));
                // Claude Code leaves an empty title behind.
                if tab.title.trim().is_empty() {
                    tab.title.clone_from(&tab.shell);
                }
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
    /// tabs of the workspaces laid out alike, which only the file panel tells apart: local folders
    /// share one state of it, and each bookmark has its own. A hidden terminal that kept its old size would take the new one as it appears,
    /// and its program would wipe and redraw its screen in the moment it is looked at.
    fn resize_terminals(&mut self, size: GridSize) {
        let Some(shown) = self.active_workspace().map(|workspace| self.shows_panel(workspace)) else { return };
        let alike: Vec<usize> = (0..self.workspaces.len()).filter(|index| self.shows_panel(&self.workspaces[*index]) == shown).collect();
        for index in alike {
            for tab in self.workspaces[index].tabs.iter_mut().flat_map(Tabs::iter_mut) {
                tab.terminal.resize(size);
            }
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
    use super::{with_short_home, without_mark, without_user};

    #[test]
    fn a_title_loses_the_user() {
        let title = |title: &str| without_user(title, |host| host == "desk");
        assert_eq!(title("me@desk:~/project"), "~/project");
        assert_eq!(title("me@desk: ~/project"), "~/project");
        assert_eq!(title("me@desk"), "desk");
        assert_eq!(title("root@prod.example.com: /etc"), "prod.example.com: /etc", "another computer is named");
        assert_eq!(title("vim me@desk:notes"), "vim me@desk:notes");
        assert_eq!(title("~/project"), "~/project");
        assert_eq!(title("@desk:~"), "@desk:~");
    }

    #[test]
    fn a_title_that_begins_with_the_home_folder_is_short() {
        let title = |title: &str| with_short_home(title.to_owned(), Some("/home/me"));
        assert_eq!(title("/home/me/project"), "~/project");
        assert_eq!(title("/home/me"), "~");
        assert_eq!(title("/home/mel/project"), "/home/mel/project");
        assert_eq!(title("vim /home/me/x"), "vim /home/me/x");
    }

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
