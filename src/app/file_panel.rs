//! The panel on the right: files with a preview, or the repository's history.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::widget::{Id, Row, button, center, column, container, image, row, text, text_input};
use iced::{Alignment, Element, Font, Length};

use super::graph_view::{graph_view, scope_controls};
use super::icons::{Icon, SMALL, icon, icon_button, tool, tool_counted, tool_id, tool_owned};
use super::list_view::{ListView, PADDING, ROW_HEIGHT};
use super::modal::choice;
use super::popover::popover;
use super::style::{self, FAINT, LINE, MUTED, PANEL, SMALL_TEXT_SIZE, TEXT_SIZE};
use super::{Message, Workspace};
use crate::changes::{ChangeSet, list_rows};
use crate::git::GitStatus;
use crate::graph::{Graph, Scope};
use crate::opener::FolderProgram;
use crate::preview::{Line, ListRow};
use crate::preview::large::LargeFile;
use crate::preview::large_view::LargeView;
use crate::preview::lines::{LinesView, Marks, TEXT_INSET};
use crate::preview::load::Content;
use crate::preview::search::Match;
use crate::preview::selection::Held;
use crate::preview::tree::FileTree;
use crate::sandbox::Isolation;

const BORDER: f32 = 1.0;
const PREVIEW_FONT_SIZE: f32 = 13.0;
const MENU_WIDTH: f32 = 200.0;
/// How wide the panel is where its views and the repository's buttons fit on one line.
const ROOM_FOR_TOOLS: f32 = 420.0;
/// The space between the panel's views and the repository's buttons.
const GIT_GAP: f32 = 8.0;
/// A list of changes this short shows whole.
const SHORT_LIST: usize = 6;
pub const OPEN_EXTERNALLY: &str = "Open in its program";
pub const OPEN_FOLDER: &str = "Open the folder in the file manager";

pub fn search_input_id() -> Id {
    Id::new("file-search")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanelMode {
    #[default]
    Files,
    Git,
}

/// What the git view shows: the history, or what is not committed yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GitView {
    #[default]
    History,
    Changes,
}

/// The uncommitted changes in the git view, and the diff of the chosen one.
#[derive(Default)]
pub struct ChangesPanel {
    pub set: Option<Result<ChangeSet, String>>,
    /// The list's rows, made again when the changes or the choice change.
    pub list: Arc<Vec<ListRow>>,
    /// The chosen path; without one, all changes are shown.
    pub selected: Option<String>,
    pub diff: Option<Result<Arc<Vec<Line>>, String>>,
    /// Identifies the newest diff, so a slow older one cannot replace it.
    pub request: u64,
}

impl ChangesPanel {
    pub fn render(&mut self) {
        if let Some(Ok(set)) = &self.set {
            self.list = list_rows(&set.changes, self.selected.as_deref(), set.total);
        }
    }
}

/// A search in the open file.
#[derive(Default)]
pub struct Search {
    pub query: String,
    pub matches: Vec<Match>,
    pub current: usize,
    /// Grows on each step, so stepping to the same line scrolls again.
    pub step: u64,
    /// A large file is still being searched.
    pub pending: bool,
}

/// The largest count shown in full; more reads as `100000+`.
const COUNT_LIMIT: usize = crate::preview::search::MAX_MATCHES;

/// The tree and the open file of one workspace.
pub struct FilePanel {
    pub tree: FileTree,
    pub content: Option<Content>,
    /// Identifies the newest load, so a slow older one cannot replace it.
    pub request: u64,
    pub search: Option<Search>,
    pub mode: PanelMode,
    pub history: Option<Result<Arc<Graph>, String>>,
    pub scope: Scope,
    pub git_view: GitView,
    pub changes: ChangesPanel,
    /// A line to bring into view in the opened file, with the request that asked for it.
    pub jump: Option<(u64, usize)>,
    /// Whether the list of programs to open the folder in is shown.
    pub open_menu: bool,
}

impl FilePanel {
    pub fn new(root: PathBuf) -> Self {
        Self {
            tree: FileTree::new(root),
            content: None,
            request: 0,
            search: None,
            mode: PanelMode::Files,
            history: None,
            scope: Scope::default(),
            git_view: GitView::default(),
            changes: ChangesPanel::default(),
            jump: None,
            open_menu: false,
        }
    }

    /// The folder the folder tools open: the folder clicked last, or the workspace's.
    pub fn chosen_folder(&self) -> &Path {
        self.tree.folder().unwrap_or_else(|| self.tree.root())
    }

    pub fn text_lines(&self) -> Option<&Arc<Vec<Line>>> {
        match &self.content {
            Some(Content::Text(lines)) => Some(lines),
            _ => None,
        }
    }

    pub fn large_file(&self) -> Option<&Arc<LargeFile>> {
        match &self.content {
            Some(Content::Large(file)) => Some(file),
            _ => None,
        }
    }

    pub fn searchable(&self) -> bool {
        self.text_lines().is_some() || self.large_file().is_some()
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn notice(message: &str) -> Element<'_, Message> {
    center(text(message).size(TEXT_SIZE).color(MUTED)).into()
}

/// The search's marks and the line to bring into view.
fn marks(search: &Search) -> (Marks<'_>, Option<(u64, usize)>) {
    let found = search.matches.get(search.current);
    (Marks { matches: &search.matches, current: found.map(|_| search.current) }, found.map(|item| (search.step, item.line)))
}

/// What the opened file marks and where it scrolls: to the search result, or else to the line a
/// printed path named.
fn marks_or_jump<'a>(panel: &'a FilePanel) -> (Marks<'a>, Option<(u64, usize)>) {
    match &panel.search {
        Some(search) => marks(search),
        None => (Marks::default(), panel.jump),
    }
}

fn text_view<'a>(lines: &'a Arc<Vec<Line>>, panel: &'a FilePanel, font: Font, scale: f32, held: &Held) -> Element<'a, Message> {
    let (marks, reveal) = marks_or_jump(panel);
    LinesView::new(lines, PREVIEW_FONT_SIZE, font, scale).search(marks, reveal).holding(held.clone()).into()
}

fn large_view<'a>(file: &'a Arc<LargeFile>, panel: &'a FilePanel, font: Font, scale: f32, held: &Held) -> Element<'a, Message> {
    let (marks, reveal) = marks_or_jump(panel);
    LargeView::new(file, PREVIEW_FONT_SIZE, font, scale).search(marks, reveal).holding(held.clone()).into()
}

fn preview<'a>(panel: &'a FilePanel, font: Font, scale: f32, held: &Held) -> Element<'a, Message> {
    match &panel.content {
        None => notice("Select a file."),
        Some(Content::Notice(message)) => notice(message),
        Some(Content::Image(handle)) => center(image(handle.clone())).padding(6).into(),
        Some(Content::Text(lines)) => text_view(lines, panel, font, scale, held),
        Some(Content::Large(file)) => large_view(file, panel, font, scale, held),
    }
}

fn search_bar(search: &Search) -> Element<'_, Message> {
    let input = text_input("find in file", &search.query)
        .id(search_input_id())
        .size(TEXT_SIZE)
        .padding(4)
        .style(style::input)
        .on_input(Message::SearchChanged)
        .on_submit(Message::SearchNext);
    let count = match search.matches.len() {
        _ if search.pending => "…".to_owned(),
        0 if search.query.is_empty() => String::new(),
        0 => "0".to_owned(),
        COUNT_LIMIT => format!("{}/{COUNT_LIMIT}+", search.current + 1),
        total => format!("{}/{total}", search.current + 1),
    };
    let step = |kind: Icon, message: Message| icon_button(kind, (!search.matches.is_empty()).then_some(message));
    container(
        row![
            input,
            text(count).size(SMALL_TEXT_SIZE).color(FAINT),
            step(Icon::Previous, Message::SearchPrevious),
            step(Icon::Next, Message::SearchNext),
            icon_button(Icon::Close, Some(Message::ToggleSearch)),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([3, 6])
    .into()
}

/// The hint of the editor tool: the one program, or the list of them.
fn editor_hint(programs: &[FolderProgram]) -> String {
    match programs {
        [program] => format!("Open the folder in {}", program.name),
        _ => "Open the folder in…".to_owned(),
    }
}

/// The programs of the user's list, to open the chosen folder in one.
fn open_menu(programs: &[FolderProgram]) -> Element<'_, Message> {
    let items = programs.iter().enumerate().map(|(index, program)| {
        let line = row![icon(Icon::Code, SMALL, MUTED), text(program.name.as_str()).size(TEXT_SIZE)].spacing(10).align_y(Alignment::Center);
        button(line).padding([6, 10]).width(Length::Fill).style(style::item(false)).on_press(Message::OpenFolderIn(index)).into()
    });
    container(column(items).spacing(2)).width(MENU_WIDTH).padding(6).into()
}

fn files_body<'a>(panel: &'a FilePanel, state: PanelState<'a>, held: &Held) -> Element<'a, Message> {
    let programs = state.programs;
    let tree = ListView::new(panel.tree.list(), Message::FileClicked);
    let name = panel.tree.folder().or(panel.tree.selected()).map(file_name).unwrap_or_default();
    let tools = row![
        container(text(name).size(SMALL_TEXT_SIZE).color(FAINT).wrapping(text::Wrapping::None))
            .clip(true)
            .width(Length::Fill),
        icon_button(Icon::Search, panel.searchable().then_some(Message::ToggleSearch)),
    ]
    .align_y(Alignment::Center);
    // A file that cannot be shown here may still open in the program the system has for it.
    let mut tools = match (panel.tree.folder(), panel.tree.selected()) {
        (None, Some(_)) => tools.push(tool(Icon::External, OPEN_EXTERNALLY, Message::OpenExternally, false)),
        _ => tools,
    };
    tools = tools.push(tool(Icon::Folder, OPEN_FOLDER, Message::OpenFolder, false));
    if !programs.is_empty() {
        let open = tool_owned(Icon::Code, editor_hint(programs), Message::ToggleOpenMenu, panel.open_menu);
        let menu = panel.open_menu && state.free && programs.len() > 1;
        tools = tools.push(popover(open, menu.then(|| open_menu(programs))));
    }
    let mut body = column![
        container(Element::from(tree)).height(Length::FillPortion(2)),
        style::stripe(BORDER, LINE),
        container(tools).padding(iced::Padding { left: TEXT_INSET, right: 6.0, ..iced::Padding::ZERO }),
    ];
    if let Some(search) = &panel.search {
        body = body.push(search_bar(search));
    }
    body.push(container(preview(panel, state.font, state.scale, held)).height(Length::FillPortion(5))).into()
}

fn commits(verb: &str, count: usize) -> String {
    match count {
        0 => verb.to_owned(),
        1 => format!("{verb} 1 commit"),
        count => format!("{verb} {count} commits"),
    }
}

/// What switches the branch and brings commits in and out, at the panel's top.
fn git_tools<'a>(workspace: &Workspace, status: &GitStatus) -> Row<'a, Message> {
    let mut tools = row![tool(Icon::Branch, "Branches: switch or create", Message::OpenBranches, false)];
    // An offline workspace has no network to pull over.
    if workspace.record.isolation != Isolation::Offline {
        tools = tools
            .push(tool_counted(Icon::Pull, "Pull", commits("Pull", status.behind), 0, Message::GitPull))
            .push(tool_counted(Icon::Push, "Push", commits("Push", status.ahead), status.ahead, Message::GitPush));
    }
    tools
}

/// What finishes the work on the changes, below the views.
fn git_actions<'a>(workspace: &Workspace, count: usize) -> Element<'a, Message> {
    let label = match count {
        0 => "Commit".to_owned(),
        1 => "Commit 1 file".to_owned(),
        count => format!("Commit {count} files"),
    };
    let (color, look): (_, fn(&iced::Theme, button::Status) -> button::Style) = if count > 0 { (style::ON_ACCENT, style::primary) } else { (style::TEXT, style::raised) };
    let commit = row![icon(Icon::Commit, SMALL, color), text(label).size(TEXT_SIZE).wrapping(text::Wrapping::None)].spacing(7).align_y(Alignment::Center);
    let commit = button(commit).padding([7, 12]).style(look).on_press(Message::OpenCommitDialog);
    let mut actions = row![container(commit).id(tool_id("Commit")), iced::widget::space().width(Length::Fill)].align_y(Alignment::Center);
    if workspace.record.isolation != Isolation::Full {
        actions = actions.push(tool(Icon::Key, "SSH keys of the sandbox", Message::OpenKeysDialog, false));
    }
    column![style::stripe(BORDER, LINE), container(actions).padding(iced::Padding { top: 8.0, bottom: 8.0, left: TEXT_INSET, right: 6.0 })].into()
}

/// How many files are not committed: the repository's count until the folder's own is read.
fn changed(panel: &FilePanel, status: &GitStatus) -> usize {
    match &panel.changes.set {
        Some(Ok(set)) => set.total,
        _ => status.changed,
    }
}

/// The history or the changes, with what can be done about them below.
fn git_body<'a>(workspace: &Workspace, panel: &'a FilePanel, status: &GitStatus, state: PanelState<'_>, held: &Held) -> Element<'a, Message> {
    let body = match panel.git_view {
        GitView::History => column![container(scope_controls(panel.scope)).padding([6, 6]), graph_view(panel.history.as_ref())].into(),
        GitView::Changes => changes_body(&panel.changes, state.font, state.scale, held),
    };
    column![container(body).height(Length::Fill), git_actions(workspace, changed(panel, status))].into()
}

/// The changed files above, the diff of the chosen one, or of all, below.
fn changes_body<'a>(changes: &'a ChangesPanel, font: Font, scale: f32, held: &Held) -> Element<'a, Message> {
    match &changes.set {
        None => return notice("Reading changes…"),
        Some(Err(error)) => return notice(error),
        Some(Ok(set)) if set.changes.is_empty() => return notice("Nothing to commit here."),
        Some(Ok(_)) => {}
    }
    let list = ListView::new(&changes.list, Message::ChangeClicked);
    let diff: Element<'_, Message> = match &changes.diff {
        None => notice("Reading the diff…"),
        Some(Err(error)) => notice(error),
        Some(Ok(lines)) => LinesView::new(lines, PREVIEW_FONT_SIZE, font, scale).holding(held.clone()).into(),
    };
    // A short list takes only the room it needs.
    let rows = changes.list.len();
    let list_height = if rows <= SHORT_LIST { Length::Fixed(rows as f32 * ROW_HEIGHT + 2.0 * PADDING) } else { Length::FillPortion(2) };
    column![
        container(Element::from(list)).height(list_height),
        style::stripe(BORDER, LINE),
        container(diff).height(Length::FillPortion(5)),
    ]
    .into()
}

/// What the panel needs to know besides the workspace it belongs to.
#[derive(Clone, Copy)]
pub struct PanelState<'a> {
    pub programs: &'a [FolderProgram],
    pub font: Font,
    pub scale: f32,
    pub width: f32,
    /// No dialog is open, so menus may drop.
    pub free: bool,
}

/// `held` tells the terminal whether the preview holds a selection.
pub fn file_panel<'a>(workspace: &'a Workspace, state: PanelState<'a>, held: &Held) -> Element<'a, Message> {
    let Some(panel) = &workspace.files else { return column![].into() };
    let mut views = row![choice("Files", panel.mode == PanelMode::Files, Message::SetPanelMode(PanelMode::Files))].spacing(2);
    if let Some(status) = &workspace.git {
        let shown = |view| panel.mode == PanelMode::Git && panel.git_view == view;
        let count = changed(panel, status);
        let changes = if count > 0 { format!("Changes {count}") } else { "Changes".to_owned() };
        views = views
            .push(choice(changes, shown(GitView::Changes), Message::SetGitView(GitView::Changes)))
            .push(choice("History", shown(GitView::History), Message::SetGitView(GitView::History)));
    }
    let views = container(views).padding(2).style(style::card(PANEL, PANEL));
    let tools = row![
        tool(Icon::Refresh, "Refresh", Message::RefreshFiles, false),
        tool(Icon::Close, "Close  Ctrl+Shift+E", Message::ToggleFiles, false),
    ];
    let git = workspace.git.as_ref().filter(|_| panel.mode == PanelMode::Git).map(|status| git_tools(workspace, status));
    let space = iced::widget::space().width(Length::Fill);
    // A narrow panel has the repository's buttons on a line of their own.
    let header = match git {
        Some(git) if state.width < ROOM_FOR_TOOLS => column![row![views, space, tools].align_y(Alignment::Center), git].spacing(4),
        // Beside the views they belong to, apart from the buttons of the panel itself.
        git => column![row![views].push(git).push(space).push(tools).spacing(GIT_GAP).align_y(Alignment::Center)],
    };
    let body = match (panel.mode, &workspace.git) {
        (PanelMode::Files, _) => files_body(panel, state, held),
        (PanelMode::Git, None) => notice("Not a git repository."),
        (PanelMode::Git, Some(status)) => git_body(workspace, panel, status, state, held),
    };
    column![container(header).padding([6, 6]), body].into()
}
