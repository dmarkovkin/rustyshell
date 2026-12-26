//! Application state: workspaces, their tabs, and the messages that change them.

mod add_dialogs;
mod access;
mod access_view;
mod actions;
mod color_picker;
mod commands;
mod commands_view;
mod env_dialog;
mod file_panel;
mod forms;
mod git_actions;
mod git_dialogs;
mod graph_view;
mod groups;
mod icons;
mod item_menu;
mod launch;
mod level_menu;
mod link_view;
mod links;
mod list_view;
mod marks;
mod messages;
mod printed_paths;
mod remote;
mod remote_view;
mod rename;
mod resize;
mod reveal;
mod modal;
mod pane_frame;
mod popover;
mod ports_view;
mod settings;
mod settings_view;
mod shell_menu;
mod sidebar;
mod slots;
mod style;
mod subscriptions;
mod terminal_events;
mod tab_name;
mod tile_view;
mod top_bar;
mod update;
mod usage_view;
mod view;
mod window_frame;

use std::path::PathBuf;

use iced::futures::channel::mpsc::unbounded;
use iced::{Font, Task, window};

use crate::look::{self, LookColors, Paint, Theme};
use crate::git::GitStatus;
use crate::library::SavedCommand;
use crate::link::{Approval, Hub, LinkEvent};
use crate::shells::ShellCommand;
use crate::terminal::palette::ColorScheme;
use crate::sandbox::{self, Isolation};
use crate::store::{SavedState, Store, WorkspaceGroup, WorkspaceRecord, folder_name};
use crate::tabs::Tabs;
use crate::terminal::{EventSender, Launch, Terminal, TerminalEvent, TerminalId};
use commands::Palette;
use file_panel::FilePanel;
use git_dialogs::{BranchDialog, CommitDialog, KeysDialog};
use ports_view::PortsDialog;
use remote::RemotePanel;
use forms::{AddForm, EnvInput, SshForm};
use style::Status;
use subscriptions::Events;

pub use messages::Message;

const APP_NAME: &str = "rustyshell";

pub struct Tab {
    id: TerminalId,
    /// What the program calls the tab.
    title: String,
    /// What the user called it, which the program cannot change.
    name: Option<String>,
    /// What it runs, for a name when the title gives none.
    commands: tab_name::Commands,
    /// The program's name, such as `zsh` or `ssh`, for the top bar.
    shell: String,
    /// The code `ssh` failed with. Its tab stays with what it printed until the user closes it.
    failed: Option<i32>,
    /// It gives `ssh-agent` a key rather than connect to the bookmark's server.
    adds_key: bool,
    /// Its shell has an administrator's rights.
    admin: bool,
    /// Where its `ssh` offers its connection to the file panel.
    socket: Option<PathBuf>,
    /// The ports its `ssh` forwards.
    ports: Vec<crate::ports::Forward>,
    busy: bool,
    /// When its Claude Code began to wait for the user's answer, in milliseconds since 1970,
    /// or 0 when none waits.
    asked: u64,
    /// When the user last typed into it, on the same clock.
    typed: u64,
    /// When the terminal last started or stopped working or waiting.
    since: std::time::Instant,
    terminal: Terminal,
}

/// A terminal's name with its number, as the link window shows it.
pub(crate) fn numbered(label: &str, id: TerminalId) -> String {
    format!("{label} ({id})")
}

impl Tab {
    fn label(&self) -> &str {
        self.name.as_deref().unwrap_or_else(|| self.own_label().0)
    }

    /// What it is called by itself, and whether that is a command which has ended.
    fn own_label(&self) -> (&str, bool) {
        let shell = self.title == self.shell || tab_name::is_shell(&self.title);
        let folder = tab_name::is_folder(&self.title);
        if !shell && !folder {
            return (&self.title, false);
        }
        match (self.commands.running(), self.commands.last()) {
            (Some(running), _) => (running, false),
            (None, Some(last)) if shell => (last, true),
            _ => (&self.title, false),
        }
    }

    /// Whether it is called by a command that has ended.
    fn is_past(&self) -> bool {
        self.name.is_none() && self.own_label().1
    }

    /// The name other terminals of a link channel see: never a command, whose words may hold
    /// what is not for them, and which is another one a minute later.
    fn link_label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.title)
    }

    /// The label with the terminal's number, which tells apart tabs of the same name.
    fn numbered_label(&self) -> String {
        numbered(self.label(), self.id)
    }

    /// Whether its Claude Code waits for an answer the user has not started to give.
    fn waits(&self) -> bool {
        self.asked > self.typed
    }

    /// A question comes before work: other work may go on beside it, and it holds its own up.
    fn status(&self) -> Status {
        if self.waits() {
            Status::Waiting
        } else if self.busy {
            Status::Busy
        } else if self.terminal.unseen() {
            Status::Unseen
        } else {
            Status::Idle
        }
    }

    /// Sends what the user typed or pasted, which also answers what was asked there.
    fn input(&mut self, bytes: Vec<u8>) {
        if self.waits() {
            self.since = std::time::Instant::now();
        }
        self.typed = crate::usage::now_millis();
        self.terminal.input(bytes);
    }
}

pub struct Workspace {
    record: WorkspaceRecord,
    /// Terminals start on demand, so a saved workspace costs nothing until opened.
    tabs: Option<Tabs<Tab>>,
    files: Option<FilePanel>,
    /// Why the last terminal could not start.
    error: Option<String>,
    /// The repository's branch, when the folder is one.
    git: Option<GitStatus>,
    /// The tab the last git command ran in, which the next one runs in while it is at its prompt.
    git_tab: Option<TerminalId>,
    /// The file panel of a bookmark, once it was opened.
    remote: Option<RemotePanel>,
}

impl Workspace {
    /// The most pressing state among its terminals, if any runs.
    fn status(&self) -> Option<Status> {
        self.tabs.as_ref().map(|tabs| match tabs {
            tabs if tabs.iter().any(Tab::waits) => Status::Waiting,
            tabs if tabs.iter().any(|tab| tab.busy) => Status::Busy,
            tabs if tabs.iter().any(|tab| tab.status() == Status::Unseen) => Status::Unseen,
            _ => Status::Idle,
        })
    }
}

pub struct App {
    workspaces: Vec<Workspace>,
    active: Option<usize>,
    next_terminal: TerminalId,
    sender: EventSender,
    events: Events<TerminalEvent>,
    hub: Hub,
    link_events: Events<LinkEvent>,
    /// The terminal whose link window is open.
    link_dialog: Option<TerminalId>,
    link_error: Option<String>,
    /// What the terminals' Claude Codes last reported, while any runs.
    usage: crate::usage::Report,
    usage_events: Events<crate::usage::Report>,
    usage_sender: iced::futures::channel::mpsc::UnboundedSender<crate::usage::Report>,
    /// Stops the thread that reads the terminals' usage files, while one runs.
    usage_watch: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Whether the user had Claude Code's settings changed to report it.
    claude_usage: bool,
    /// Requests to type that wait for the user, oldest first.
    approvals: std::collections::VecDeque<Approval>,
    /// When the request at the front of `approvals` came on screen.
    approval_shown: std::time::Instant,
    /// Why the last close could not end what a terminal runs.
    notice: Option<String>,
    /// The closes, removals and changes of level whose terminals are still ending.
    ending: std::collections::HashSet<(bool, u64)>,
    /// Background work started while a message was handled, which leaves with that message.
    deferred: Vec<Task<Message>>,
    /// Holds the computer awake while set.
    keep_awake: Option<crate::awake::KeepAwake>,
    sidebar_width: f32,
    files_width: f32,
    drag: Option<resize::Drag>,
    store: Store,
    font_size: f32,
    font_family: Option<String>,
    font: Font,
    scale: f32,
    add_form: Option<AddForm>,
    ssh_form: Option<SshForm>,
    env_dialog: Option<u64>,
    commit_dialog: Option<CommitDialog>,
    branch_dialog: Option<BranchDialog>,
    keys_dialog: Option<KeysDialog>,
    ports_dialog: Option<PortsDialog>,
    env_input: EnvInput,
    confirming_removal: Option<u64>,
    level_menu: Option<level_menu::LevelMenu>,
    /// The workspace and the level it changes to once the user agrees to close its terminals.
    level_change: Option<(u64, Isolation)>,
    /// The workspace whose branch is pushed once the user agrees.
    push_question: Option<u64>,
    /// The menu of a line of the sidebar that is open.
    item_menu: Option<groups::ItemMenu>,
    /// The groups of workspaces, in the order the sidebar shows them.
    groups: Vec<WorkspaceGroup>,
    /// The shells the top bar offers for a new terminal, while its menu is open.
    shell_menu: Option<Vec<shell_menu::ShellItem>>,
    /// Why `sudo` opens no terminal, while the window that says so is open.
    sudo_problem: Option<crate::sudo::Problem>,
    files_open: bool,
    next_workspace: u64,
    sandbox_read_only: Vec<PathBuf>,
    /// Folders besides `~/.ssh` whose keys the SSH form offers.
    ssh_key_folders: Vec<PathBuf>,
    /// Whether Shift is held, which makes the workspaces handles to drag to other slots.
    shift_held: bool,
    slot_drag: Option<slots::SlotDrag>,
    /// The programs the file panel opens folders in.
    folder_programs: Vec<crate::opener::FolderProgram>,
    git_name: Option<String>,
    git_email: Option<String>,
    commands: Vec<SavedCommand>,
    palette: Option<Palette>,
    shell: Option<ShellCommand>,
    theme: Theme,
    /// Whether the desktop prefers a light look, which is asked only while the window follows it.
    desktop_light: bool,
    own_colors: LookColors,
    colors: ColorScheme,
    settings: Option<settings::SettingsDialog>,
    renaming: Option<rename::Renaming>,
    access_dialog: Option<access::AccessDialog>,
    /// The Docker proxies of the workspaces that have Docker on.
    docker: crate::docker::Proxies,
    /// The user's choice of frame, see [`App::own_frame`].
    own_frame: Option<bool>,
    window: window_frame::WindowState,
}

/// The font for `family`. iced keeps font names for the life of the program.
fn terminal_font(family: Option<&str>) -> Font {
    family.map_or(Font::MONOSPACE, |name| Font::with_name(Box::leak(name.to_owned().into_boxed_str())))
}

fn first_run_workspace(settings: &[PathBuf]) -> Option<WorkspaceRecord> {
    let directory = std::env::current_dir().ok()?;
    let name = folder_name(&directory);
    let home = sandbox::real_home();
    // Some folders cannot be sandboxed, and a first start must open something.
    let isolation = match home {
        Some(home) if sandbox::check_project_folder(&directory, &home, settings).is_ok() => {
            Isolation::for_new_workspace()
        }
        _ => Isolation::Full,
    };
    Some(WorkspaceRecord { id: 1, name, directory, isolation, ..Default::default() })
}

impl App {
    pub fn new(launch: Launch, store: Store) -> Self {
        let (sender, receiver) = unbounded();
        let (link_sender, link_receiver) = unbounded();
        let (usage_sender, usage_receiver) = unbounded();
        let SavedState {
            font_size,
            font_family,
            active_workspace,
            next_workspace,
            sandbox_read_only,
            ssh_key_folders,
            folder_programs,
            git_name,
            git_email,
            commands,
            shell,
            theme,
            own_colors,
            colors,
            sidebar_width,
            files_width,
            claude_usage,
            own_frame,
            groups,
            mut workspaces,
        } = store.load();
        if workspaces.is_empty() {
            workspaces.extend(first_run_workspace(&store.protected()));
        }
        slots::normalize(&mut workspaces, &groups);
        slots::color(&mut workspaces);
        let now = crate::usage::now();
        for record in &mut workspaces {
            // Nobody wrote down when it was opened, so it counts from now.
            record.opened.get_or_insert(now);
        }
        let active = workspaces
            .iter()
            .position(|workspace| Some(workspace.id) == active_workspace)
            .or((!workspaces.is_empty()).then_some(0));

        let highest_id = workspaces.iter().map(|workspace| workspace.id).max().unwrap_or(0);

        let hub = Hub::new(store.folder().join("links"), link_sender);
        let docker = crate::docker::Proxies::new(hub.folder().to_path_buf());
        let mut app = Self {
            workspaces: workspaces
                .into_iter()
                .map(|record| Workspace { record, tabs: None, files: None, error: None, git: None, git_tab: None, remote: None })
                .collect(),
            active,
            next_terminal: 1,
            sender,
            events: Events::new(receiver),
            hub,
            usage: crate::usage::Report::default(),
            usage_events: Events::new(usage_receiver),
            usage_sender,
            usage_watch: None,
            claude_usage,
            link_events: Events::new(link_receiver),
            link_dialog: None,
            link_error: None,
            approvals: std::collections::VecDeque::new(),
            approval_shown: std::time::Instant::now(),
            notice: None,
            ending: std::collections::HashSet::new(),
            deferred: Vec::new(),
            keep_awake: None,
            sidebar_width: sidebar_width.filter(|width| *width != resize::FORMER_SIDEBAR).unwrap_or(resize::DEFAULT_SIDEBAR),
            files_width: files_width.unwrap_or(resize::DEFAULT_FILES),
            drag: None,
            store,
            font_size,
            font: terminal_font(font_family.as_deref()),
            font_family,
            scale: 1.0,
            add_form: None,
            ssh_form: None,
            env_dialog: None,
            commit_dialog: None,
            branch_dialog: None,
            keys_dialog: None,
            ports_dialog: None,
            env_input: EnvInput::default(),
            confirming_removal: None,
            level_menu: None,
            level_change: None,
            push_question: None,
            item_menu: None,
            groups,
            shell_menu: None,
            sudo_problem: None,
            files_open: false,
            next_workspace: next_workspace.max(highest_id + 1),
            sandbox_read_only,
            ssh_key_folders,
            shift_held: false,
            slot_drag: None,
            folder_programs,
            git_name,
            git_email,
            commands,
            palette: None,
            shell,
            theme,
            desktop_light: theme == Theme::System && look::desktop_is_light(),
            own_colors,
            colors,
            settings: None,
            renaming: None,
            access_dialog: None,
            docker,
            own_frame,
            window: window_frame::WindowState::default(),
        };
        // What an earlier version put into Claude Code's settings is brought up to date.
        if app.claude_usage {
            app.install_usage(true);
            app.watch_usage(true);
        }
        // A bookmark connects when chosen, not whenever the application starts.
        if app.active_workspace().is_some_and(|workspace| workspace.record.ssh.is_none()) {
            app.open_terminal(launch);
        }
        app.save();
        app
    }

    /// False while a form or the search bar owns the keyboard.
    fn keyboard_is_free(&self) -> bool {
        let panel_types = self.active_workspace().filter(|workspace| self.shows_panel(workspace)).is_some_and(|workspace| {
            workspace.viewer().is_some_and(|viewer| viewer.search.is_some()) || workspace.remote.as_ref().is_some_and(|remote| remote.path.is_some())
        });
        let dialogs_closed = self.env_dialog.is_none() && self.commit_dialog.is_none() && self.keys_dialog.is_none()
            && self.branch_dialog.is_none()
            && self.ports_dialog.is_none()
            && self.palette.is_none()
            && self.settings.is_none()
            && self.renaming.is_none()
            && self.link_dialog.is_none()
            && self.access_dialog.is_none()
            && self.item_menu.is_none()
            && self.level_change.is_none()
            && self.push_question.is_none()
            && self.sudo_problem.is_none()
            && self.approvals.is_empty()
            && !self.window.confirming_close;
        let forms_closed = self.add_form.is_none() && self.ssh_form.is_none() && dialogs_closed;
        forms_closed && !panel_types
    }

    /// The folder of this instance's terminals, which is of no use once the window is gone.
    pub fn link_folder(&self) -> PathBuf {
        self.hub.folder().to_path_buf()
    }

    /// Asks for the window's scale, which is known only once it exists.
    pub fn initial_task(&self) -> Task<Message> {
        let scale = window::latest().and_then(window::scale_factor).map(Message::ScaleChanged);
        Task::batch([scale, self.refresh_active_git()])
    }

    fn active_workspace(&self) -> Option<&Workspace> {
        self.workspaces.get(self.active?)
    }

    fn active_tabs(&self) -> Option<&Tabs<Tab>> {
        self.active_workspace()?.tabs.as_ref()
    }

    fn active_tabs_mut(&mut self) -> Option<&mut Tabs<Tab>> {
        self.workspaces.get_mut(self.active?)?.tabs.as_mut()
    }

    fn active_terminal(&self) -> Option<&Terminal> {
        Some(&self.active_tabs()?.active().terminal)
    }

    fn save(&self) {
        let now = crate::usage::now();
        let record = |workspace: &Workspace| {
            let opened = if workspace.tabs.is_some() { Some(now) } else { workspace.record.opened };
            WorkspaceRecord { opened, ..workspace.record.clone() }
        };
        let state = SavedState {
            font_size: self.font_size,
            font_family: self.font_family.clone(),
            active_workspace: self.active_workspace().map(|workspace| workspace.record.id),
            next_workspace: self.next_workspace,
            sandbox_read_only: self.sandbox_read_only.clone(),
            ssh_key_folders: self.ssh_key_folders.clone(),
            folder_programs: self.folder_programs.clone(),
            git_name: self.git_name.clone(),
            git_email: self.git_email.clone(),
            commands: self.commands.clone(),
            shell: self.shell.clone(),
            theme: self.theme,
            own_colors: self.own_colors,
            colors: self.colors,
            sidebar_width: Some(self.sidebar_width),
            files_width: Some(self.files_width),
            claude_usage: self.claude_usage,
            own_frame: self.own_frame,
            groups: self.groups.clone(),
            workspaces: self.workspaces.iter().map(record).collect(),
        };
        if let Err(error) = self.store.save_later(&state) {
            eprintln!("{APP_NAME}: cannot save state: {error}");
        }
    }

    /// Only the shown terminal wakes the window. The others stay quiet in the background.
    fn sync_visibility(&self) {
        let shown = self.active_terminal().map(Terminal::id);
        for workspace in &self.workspaces {
            for tab in workspace.tabs.iter().flat_map(Tabs::iter) {
                tab.terminal.set_visible(Some(tab.id) == shown);
            }
        }
    }

    /// Tells the drawing code which look to draw, before each thing iced asks to draw the window.
    fn apply_look(&self) {
        look::set(self.paint());
    }

    /// The look to draw, with the user's own colors over it.
    fn paint(&self) -> Paint {
        let look = self.theme.look(self.desktop_light);
        Paint::new(look, self.own_colors.of(look))
    }

    /// The interface uses the system's proportional font; terminals and file contents are monospace.
    pub fn theme(&self) -> iced::Theme {
        self.apply_look();
        style::theme()
    }

    /// The window is called by the program's name alone. A tab's title shows on the tab, and
    /// programs set odd ones, such as cmd its own path.
    /// The window's own color, behind the sidebar and around the card. The renderer clears a changed
    /// area with it at no cost, where a background drawn as a shape would be filled in full.
    pub fn style(&self, _theme: &iced::Theme) -> iced::theme::Style {
        self.apply_look();
        iced::theme::Style { background_color: style::WINDOW.into(), text_color: style::TEXT.into() }
    }

    pub fn title(&self) -> String {
        APP_NAME.to_owned()
    }
}

#[cfg(test)]
#[path = "ui_tests.rs"]
mod tests;
