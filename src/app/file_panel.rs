//! The panel on the right: files with a preview, or the repository's history.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::widget::{Id, button, center, column, container, image, row, text, text_input};
use iced::{Alignment, Element, Font, Length};

use super::graph_view::{graph_view, scope_controls};
use super::icons::{Icon, SMALL, icon, icon_button, tool, tool_id, tool_owned};
use super::list_view::{ListView, PADDING, ROW_HEIGHT};
use super::style::{self, FAINT, LINE, MUTED, PANEL, SMALL_TEXT_SIZE, TEXT_SIZE};
use super::{Message, Workspace};
use crate::changes::{ChangeSet, list_rows};
use crate::git::GitStatus;
use crate::graph::{Graph, Scope};
use crate::opener::FolderProgram;
use crate::preview::{Line, ListRow};
use crate::preview::large::LargeFile;
use crate::preview::large_view::LargeView;
use crate::preview::lines::{LinesView, Marks};
use crate::preview::load::Content;
use crate::preview::search::Match;
use crate::preview::selection::Held;
use crate::preview::tree::FileTree;
use crate::sandbox::Isolation;

const BORDER: f32 = 1.0;
const PREVIEW_FONT_SIZE: f32 = 13.0;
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

/// One of the panel's views, in the switch at its top.
fn view_button<'a>(label: String, chosen: bool, message: Message) -> Element<'a, Message> {
    button(text(label).size(SMALL_TEXT_SIZE).wrapping(text::Wrapping::None)).padding([4, 10]).style(style::choice(chosen)).on_press(message).into()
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
        button(text(program.name.as_str()).size(SMALL_TEXT_SIZE))
            .padding([3, 10])
            .width(Length::Fill)
            .style(style::item(false))
            .on_press(Message::OpenFolderIn(index))
            .into()
    });
    container(column(items).spacing(1)).padding([2, 6]).into()
}

fn files_body<'a>(panel: &'a FilePanel, programs: &'a [FolderProgram], font: Font, scale: f32, held: &Held) -> Element<'a, Message> {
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
        tools = tools.push(tool_owned(Icon::Code, editor_hint(programs), Message::ToggleOpenMenu, panel.open_menu));
    }
    let mut body = column![
        container(Element::from(tree)).height(Length::FillPortion(2)),
        style::stripe(BORDER, LINE),
        container(tools).padding([0, 6]),
    ];
    if panel.open_menu && programs.len() > 1 {
        body = body.push(open_menu(programs));
    }
    if let Some(search) = &panel.search {
        body = body.push(search_bar(search));
    }
    body.push(container(preview(panel, font, scale, held)).height(Length::FillPortion(5))).into()
}

/// A git action with its name, found by its hint.
fn git_button<'a>(kind: Icon, label: String, hint: &'a str, main: bool, message: Message) -> Element<'a, Message> {
    let color = if main { style::ON_ACCENT } else { style::TEXT };
    let content = row![icon(kind, SMALL, color), text(label).size(TEXT_SIZE).wrapping(text::Wrapping::None)].spacing(7).align_y(Alignment::Center);
    let look = if main { style::primary } else { style::raised };
    container(button(content).padding([7, 12]).style(look).on_press(message)).id(tool_id(hint)).into()
}

/// What can be done with the repository, below its views. They wrap in a narrow panel.
fn git_actions<'a>(workspace: &Workspace, status: &GitStatus, count: usize) -> Element<'a, Message> {
    let commit = match count {
        0 => "Commit".to_owned(),
        1 => "Commit 1 file".to_owned(),
        count => format!("Commit {count} files"),
    };
    // An offline workspace has no network to pull over.
    let network = workspace.record.isolation != Isolation::Offline;
    let counted = |label: &str, count| if count > 0 { format!("{label} {count}") } else { label.to_owned() };
    let mut actions = row![git_button(Icon::Commit, commit, "Commit", count > 0, Message::OpenCommitDialog)].spacing(6).align_y(Alignment::Center);
    if network {
        actions = actions
            .push(git_button(Icon::Pull, counted("Pull", status.behind), "Pull", false, Message::GitPull))
            .push(git_button(Icon::Push, counted("Push", status.ahead), "Push", false, Message::GitPush));
    }
    actions = actions.push(tool(Icon::Branch, "Branches: switch or create", Message::OpenBranches, false));
    if workspace.record.isolation != Isolation::Full {
        actions = actions.push(tool(Icon::Key, "SSH keys of the sandbox", Message::OpenKeysDialog, false));
    }
    column![style::stripe(BORDER, LINE), container(actions.wrap().vertical_spacing(6)).padding([8, 10])].into()
}

/// How many files are not committed: the repository's count until the folder's own is read.
fn changed(panel: &FilePanel, status: &GitStatus) -> usize {
    match &panel.changes.set {
        Some(Ok(set)) => set.total,
        _ => status.changed,
    }
}

/// The history or the changes, with what can be done about them below.
fn git_body<'a>(workspace: &Workspace, panel: &'a FilePanel, status: &GitStatus, font: Font, scale: f32, held: &Held) -> Element<'a, Message> {
    let body = match panel.git_view {
        GitView::History => column![container(scope_controls(panel.scope)).padding([6, 10]), graph_view(panel.history.as_ref())].into(),
        GitView::Changes => changes_body(&panel.changes, font, scale, held),
    };
    column![container(body).height(Length::Fill), git_actions(workspace, status, changed(panel, status))].into()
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

/// `held` tells the terminal whether the preview holds a selection.
pub fn file_panel<'a>(
    workspace: &'a Workspace,
    programs: &'a [FolderProgram],
    font: Font,
    scale: f32,
    held: &Held,
) -> Element<'a, Message> {
    let Some(panel) = &workspace.files else { return column![].into() };
    let mut views = row![view_button("Files".to_owned(), panel.mode == PanelMode::Files, Message::SetPanelMode(PanelMode::Files))].spacing(2);
    if let Some(status) = &workspace.git {
        let shown = |view| panel.mode == PanelMode::Git && panel.git_view == view;
        let count = changed(panel, status);
        let changes = if count > 0 { format!("Changes {count}") } else { "Changes".to_owned() };
        views = views
            .push(view_button(changes, shown(GitView::Changes), Message::SetGitView(GitView::Changes)))
            .push(view_button("History".to_owned(), shown(GitView::History), Message::SetGitView(GitView::History)));
    }
    let header = row![
        container(views).padding(2).style(style::card(PANEL, PANEL)),
        iced::widget::space().width(Length::Fill),
        tool(Icon::Refresh, "Refresh", Message::RefreshFiles, false),
        tool(Icon::Close, "Close  Ctrl+Shift+E", Message::ToggleFiles, false),
    ]
    .align_y(Alignment::Center);
    let body = match (panel.mode, &workspace.git) {
        (PanelMode::Files, _) => files_body(panel, programs, font, scale, held),
        (PanelMode::Git, None) => notice("Not a git repository."),
        (PanelMode::Git, Some(status)) => git_body(workspace, panel, status, font, scale, held),
    };
    column![container(header).padding([6, 6]), body].into()
}
