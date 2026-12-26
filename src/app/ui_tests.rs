//! Runs real input events through the widgets, without a window.

use std::time::{Duration, Instant};

use iced::keyboard::key::{Code, Physical};
use iced::keyboard::{self, Key, Location, Modifiers};
use iced::mouse::{self, Button, ScrollDelta};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use iced::{Event, Font, Point, Renderer, Theme};
use iced_test::{Simulator, simulator};

use super::sidebar::{CLOSE_TAB, NEW_TAB, SIDEBAR_WIDTH};
use super::icons::tool_id;
use super::pane_frame::HAIRLINE;
use super::top_bar::BAR_HEIGHT;
use super::view::{GAP, PANE_INSET};
use super::{App, Message};
use crate::sandbox::Isolation;
use crate::store::{SavedState, Store, WorkspaceRecord};
use crate::terminal::view::{Action, cell_size};
use crate::terminal::{Launch, TerminalEvent};

/// The top bar's height plus the terminal padding.
const GRID_TOP: f32 = GAP + BAR_HEIGHT + HAIRLINE + 4.0;
const GRID_LEFT: f32 = GAP + SIDEBAR_WIDTH + GAP + PANE_INSET + 4.0;
const FONT_SIZE: f32 = 14.0;

/// Each test gets its own folder, as sandbox homes live next to the state file.
fn temporary_store() -> Store {
    Store::at(crate::test_folder::test_folder("ui").join("state.json"))
}

fn app(script: &str) -> App {
    let program = (crate::git::script_shell(), vec!["-c".to_owned(), script.to_owned()]);
    let store = temporary_store();
    let workspace = WorkspaceRecord {
        id: 1,
        name: "test".to_owned(),
        directory: std::env::temp_dir(),
        isolation: Isolation::Full,
        ..Default::default()
    };
    // The layout the tests measure is the one under the system's frame, on every system.
    store.save(&SavedState { workspaces: vec![workspace], own_frame: Some(false), ..SavedState::default() }).expect("save");
    App::new(Launch { program: Some(program), directory: None, env: Vec::new() }, store)
}

fn ui(app: &App) -> Simulator<'_, Message, Theme, Renderer> {
    let mut ui = simulator(app.view());
    ui.point_at(Point::ORIGIN);
    ui
}

/// Runs events against a fresh view and applies the resulting messages.
fn apply(app: &mut App, run: impl FnOnce(&mut Simulator<'_, Message, Theme, Renderer>)) {
    for message in collect(app, run) {
        let _ = app.update(message);
    }
}

/// Applies a message and what its background work brings, as a real run does.
fn run(app: &mut App, message: Message) {
    use iced::futures::StreamExt;
    let task = app.update(message);
    let Some(actions) = iced_test::runtime::task::into_stream(task) else { return };
    let actions: Vec<_> = iced::futures::executor::block_on(actions.collect());
    for action in actions {
        if let iced_test::runtime::Action::Output(message) = action {
            run(app, message);
        }
    }
}

/// Like [`apply`], with the background work of each message, such as the end of a terminal.
fn apply_and_run(app: &mut App, events: impl FnOnce(&mut Simulator<'_, Message, Theme, Renderer>)) {
    for message in collect(app, events) {
        run(app, message);
    }
}

fn collect(
    app: &App,
    run: impl FnOnce(&mut Simulator<'_, Message, Theme, Renderer>),
) -> Vec<Message> {
    let mut ui = ui(app);
    run(&mut ui);
    ui.into_messages().collect()
}

fn screen(app: &App) -> String {
    app.active_tabs().expect("tabs").active().terminal.with_term(|term| {
        let mut text = String::new();
        for indexed in term.renderable_content().display_iter {
            text.push(indexed.cell.c);
        }
        text
    })
}

fn wait_for(app: &App, expected: &str) {
    let started = Instant::now();
    while !screen(app).contains(expected) {
        assert!(started.elapsed() < Duration::from_secs(10), "missing {expected:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Sizes the terminal to the window, as the first frame of a real run does.
fn settle(app: &mut App) {
    apply(app, |ui| {
        ui.simulate([Event::Mouse(mouse::Event::CursorEntered)]);
    });
}

/// An application whose terminal has its final size before `script` prints `expected`. After a
/// change of size Windows' console erases the screen and draws it anew, at any later moment.
fn app_showing(script: &str, expected: &str) -> App {
    let mut app = app(&format!("read -r go; {script}"));
    settle(&mut app);
    app.active_tabs().expect("tabs").active().terminal.input(b"\r".to_vec());
    wait_for(&app, expected);
    app
}

/// The screen row showing `needle`. Windows' console host may start output on the second row.
fn row_of(app: &App, needle: &str) -> usize {
    app.active_tabs().expect("tabs").active().terminal.with_term(|term| {
        let grid = term.grid();
        (0..grid.screen_lines())
            .find(|&row| {
                let line: String = (0..grid.columns()).map(|column| grid[Line(row as i32)][Column(column)].c).collect();
                line.contains(needle)
            })
            .expect("row with the text")
    })
}

fn cell_center(column: usize, row: usize) -> Point {
    let cell = cell_size(FONT_SIZE, Font::MONOSPACE, 1.0);
    Point::new(
        GRID_LEFT + (column as f32 + 0.5) * cell.width,
        GRID_TOP + (row as f32 + 0.5) * cell.height,
    )
}

/// A point past the middle of a cell, which includes the cell in a selection.
fn cell_right_half(column: usize, row: usize) -> Point {
    let center = cell_center(column, row);
    Point::new(center.x + cell_size(FONT_SIZE, Font::MONOSPACE, 1.0).width / 4.0, center.y)
}

fn press(button: Button) -> Event {
    Event::Mouse(mouse::Event::ButtonPressed(button))
}

fn release(button: Button) -> Event {
    Event::Mouse(mouse::Event::ButtonReleased(button))
}

fn moved(position: Point) -> Event {
    Event::Mouse(mouse::Event::CursorMoved { position })
}

fn key(letter: &str, code: Code, modifiers: Modifiers) -> Event {
    let key = Key::Character(letter.into());
    Event::Keyboard(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}

#[test]
fn the_plus_button_opens_a_tab() {
    let mut app = app("cat");
    apply(&mut app, |ui| {
        ui.click(tool_id(NEW_TAB)).expect("plus button");
    });
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), 2);
    assert_eq!(app.active_tabs().expect("tabs").active_index(), 1);
}

#[test]
fn many_terminals_leave_the_settings_in_the_window() {
    let mut app = app("cat");
    for _ in 0..30 {
        app.open_terminal(Launch::default());
    }
    let mut ui = ui(&app);
    let settings = ui.find(tool_id(super::sidebar::SETTINGS)).expect("settings button");
    assert!(settings.visible_bounds().is_some_and(|bounds| bounds.width > 0.0), "{settings:?}");
}

#[test]
fn a_new_terminal_opens_in_the_workspace_whose_button_was_pressed() {
    let mut app = workspaces::with_workspaces(&["one", "two"]);
    let _ = app.update(Message::NewTabIn(2));
    assert_eq!(app.active, Some(1));
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), 1, "the first terminal of a stopped workspace");
    let _ = app.update(Message::NewTabIn(1));
    assert_eq!(app.active, Some(0));
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), 2);
}

#[test]
fn terminals_of_the_same_name_show_their_numbers() {
    let mut app = app("cat");
    app.open_terminal(Launch::default());
    let ids: Vec<_> = app.active_tabs().expect("tabs").iter().map(|tab| tab.id).collect();
    for tab in app.active_tabs_mut().expect("tabs").iter_mut() {
        tab.title = "same".to_owned();
    }
    assert!(ids.iter().all(|id| ui(&app).find(id.to_string().as_str()).is_ok()));
    app.active_tabs_mut().expect("tabs").active_mut().title = "other".to_owned();
    assert!(ids.iter().all(|id| ui(&app).find(id.to_string().as_str()).is_err()));
}

#[test]
fn a_cyrillic_layout_shortcut_opens_a_tab() {
    let mut app = app("cat");
    apply(&mut app, |ui| {
        ui.simulate([key("е", Code::KeyT, Modifiers::CTRL | Modifiers::SHIFT)]);
    });
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), 2);
}

#[test]
fn clicking_a_tab_selects_it_and_keeps_its_screen() {
    let mut app = app("printf 'first-tab\\n'; cat");
    wait_for(&app, "first-tab");
    app.open_terminal(Launch::default());
    assert!(!screen(&app).contains("first-tab"));
    app.active_tabs_mut().expect("tabs").active_mut().title = "second".to_owned();
    app.active_tabs_mut().expect("tabs").get_mut(0).title = "first".to_owned();

    apply(&mut app, |ui| {
        ui.click("first").expect("the first terminal in the list");
    });
    assert_eq!(app.active_tabs().expect("tabs").active_index(), 0);
    assert!(screen(&app).contains("first-tab"));
}

#[test]
fn the_close_button_removes_a_tab() {
    let mut app = app("cat");
    app.open_terminal(Launch::default());
    apply_and_run(&mut app, |ui| {
        ui.click(tool_id(CLOSE_TAB)).expect("close button");
    });
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), 1);
}

#[test]
fn zoom_changes_the_grid() {
    let mut app = app("cat");
    settle(&mut app);
    let before = app.active_tabs().expect("tabs").active().terminal.size();
    apply(&mut app, |ui| {
        ui.simulate([key("=", Code::Equal, Modifiers::CTRL | Modifiers::SHIFT)]);
    });
    settle(&mut app);
    let after = app.active_tabs().expect("tabs").active().terminal.size();
    assert!(after.columns < before.columns, "{before:?} -> {after:?}");
}

#[test]
fn dragging_selects_text() {
    let app = app_showing("printf 'hello world\\n'; cat", "world");
    let row = row_of(&app, "world");
    let messages = collect(&app, |ui| {
        ui.point_at(cell_center(0, row));
        ui.simulate([moved(cell_center(0, row)), press(Button::Left)]);
        ui.point_at(cell_right_half(4, row));
        ui.simulate([moved(cell_right_half(4, row)), release(Button::Left)]);
    });
    let sent = messages.iter().any(|message| {
        matches!(message, Message::View(Action::Input(_) | Action::Send(_)))
    });
    assert!(!sent, "{messages:?}");
    assert_eq!(app.active_tabs().expect("tabs").active().terminal.selected_text().as_deref(), Some("hello"));
}

#[test]
fn ctrl_click_opens_a_link() {
    let app = app_showing("printf 'see https://example.com/a\\n'; cat", "example");
    let row = row_of(&app, "example");
    let messages = collect(&app, |ui| {
        ui.point_at(cell_center(8, row));
        ui.simulate([
            Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::CTRL)),
            press(Button::Left),
        ]);
    });
    let opened = messages.iter().any(|message| {
        matches!(message, Message::View(Action::OpenLink(uri)) if uri == "https://example.com/a")
    });
    assert!(opened, "{messages:?}");
}

#[test]
fn a_program_with_mouse_mode_receives_clicks() {
    let app = app_showing("printf '\\033[?1000h\\033[?1006hready\\n'; cat", "ready");
    let messages = collect(&app, |ui| {
        ui.point_at(cell_center(2, 1));
        ui.simulate([press(Button::Left)]);
    });
    let reported = messages.iter().any(|message| {
        matches!(message, Message::View(Action::Send(bytes)) if bytes == b"\x1b[<0;3;2M")
    });
    assert!(reported, "{messages:?}");
    assert_eq!(app.active_tabs().expect("tabs").active().terminal.selected_text(), None);
}

#[test]
fn shift_keeps_the_mouse_for_selection_in_mouse_mode() {
    let app = app_showing("printf '\\033[?1000h\\033[?1006hhello\\n'; cat", "hello");
    let row = row_of(&app, "hello");
    collect(&app, |ui| {
        ui.point_at(cell_center(0, row));
        ui.simulate([
            Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::SHIFT)),
            press(Button::Left),
        ]);
        ui.point_at(cell_right_half(4, row));
        ui.simulate([moved(cell_right_half(4, row)), release(Button::Left)]);
    });
    assert_eq!(app.active_tabs().expect("tabs").active().terminal.selected_text().as_deref(), Some("hello"));
}

#[test]
fn the_wheel_scrolls_history() {
    let app = app_showing("seq 1 200; cat", "200");
    let messages = collect(&app, |ui| {
        ui.point_at(cell_center(2, 2));
        ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
            delta: ScrollDelta::Lines { x: 0.0, y: 1.0 },
        })]);
    });
    let scrolled = messages.iter().any(|message| matches!(message, Message::View(Action::Scroll(3))));
    assert!(scrolled, "{messages:?}");
}

/// Windows gives a minimized window no size.
#[test]
fn a_minimized_window_leaves_the_terminals_their_size() {
    let mut app = app("cat");
    settle(&mut app);
    let size = app.active_tabs().expect("tabs").active().terminal.size();
    for window in [(0.0, 0.0), (160.0, 28.0)] {
        let mut view: Simulator<'_, Message, Theme, Renderer> = Simulator::with_size(iced::Settings::default(), window, app.view());
        view.simulate([Event::Window(iced::window::Event::Unfocused), Event::Mouse(mouse::Event::CursorLeft)]);
        let messages: Vec<Message> = view.into_messages().collect();
        assert!(!messages.iter().any(|message| matches!(message, Message::View(Action::Resize(_)))), "{window:?}: {messages:?}");
        messages.into_iter().for_each(|message| run(&mut app, message));
    }
    assert_eq!(app.active_tabs().expect("tabs").active().terminal.size(), size);
}

/// Arrows would take an agent through what was typed into it before.
#[test]
fn the_wheel_with_shift_sends_no_arrows_to_a_program_with_the_mouse() {
    let app = app_showing("printf '\\033[?1049h\\033[?1000h\\033[?1006hready'; sleep 5", "ready");
    let messages = collect(&app, |ui| {
        ui.point_at(cell_center(2, 2));
        let wheel = Event::Mouse(mouse::Event::WheelScrolled { delta: ScrollDelta::Lines { x: 0.0, y: 1.0 } });
        ui.simulate([Event::Keyboard(iced::keyboard::Event::ModifiersChanged(Modifiers::SHIFT)), wheel]);
    });
    assert!(!messages.iter().any(|message| matches!(message, Message::View(Action::Send(_)))), "{messages:?}");
}

#[test]
fn hidden_tabs_take_the_new_size_with_the_shown_one() {
    let mut app = app("cat");
    settle(&mut app);
    let program = (crate::git::script_shell(), vec!["-c".to_owned(), "cat".to_owned()]);
    app.open_terminal(Launch { program: Some(program), directory: None, env: Vec::new() });
    settle(&mut app);
    // The panel narrows the terminal while the first tab is hidden.
    apply(&mut app, |ui| {
        ui.click(tool_id(super::top_bar::FILES)).expect("files button");
    });
    settle(&mut app);
    let tabs = app.active_tabs().expect("tabs");
    let sizes: Vec<_> = tabs.iter().map(|tab| tab.terminal.size()).collect();
    assert_eq!(sizes[0], sizes[1]);
}

#[test]
fn output_in_a_hidden_tab_marks_it_until_it_is_shown() {
    use super::style::Status;
    let mut app = app("cat");
    let first = app.active_tabs().expect("tabs").active().id;
    let program = (crate::git::script_shell(), vec!["-c".to_owned(), "read line; printf 'news\\n'; sleep 5".to_owned()]);
    app.open_terminal(Launch { program: Some(program), directory: None, env: Vec::new() });
    let second = app.active_tabs().expect("tabs").active().id;
    let _ = app.update(Message::FocusTab(first));
    let tab = |app: &App, id| app.active_tabs().expect("tabs").iter().find(|tab| tab.id == id).map(|tab| (tab.status(), tab.terminal.unseen())).expect("tab");
    app.active_tabs().expect("tabs").iter().find(|tab| tab.id == second).expect("tab").terminal.send(b"\r".to_vec());
    let started = Instant::now();
    while !tab(&app, second).1 {
        assert!(started.elapsed() < Duration::from_secs(5), "the hidden tab's output was never noticed");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(tab(&app, second).0, Status::Unseen);
    assert_eq!(app.workspaces[0].status(), Some(Status::Unseen));
    assert_eq!(tab(&app, first).0, Status::Idle);
    let _ = app.update(Message::FocusTab(second));
    assert_eq!(tab(&app, second).0, Status::Idle);
    assert_eq!(app.workspaces[0].status(), Some(Status::Idle));
}

fn exited(id: u64) -> TerminalEvent {
    TerminalEvent::Emulator { id, event: alacritty_terminal::event::Event::Exit }
}

#[test]
fn the_workspace_stays_open_after_its_last_program_exits() {
    let mut app = app("cat");
    let id = app.active_tabs().expect("tabs").active().id;
    app.handle_terminal_event(exited(id));
    assert!(app.active_tabs().is_none());
    assert_eq!(app.title(), "rustyshell");
    apply(&mut app, |ui| {
        ui.click("Open terminal").expect("open button");
    });
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), 1);
}

#[test]
fn a_finished_program_closes_its_tab() {
    let mut app = app("cat");
    app.open_terminal(Launch::default());
    let id = app.active_tabs().expect("tabs").active().id;
    app.handle_terminal_event(exited(id));
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), 1);
    assert_ne!(app.active_tabs().expect("tabs").active().id, id);
}

fn ssh_exited(id: u64, code: i32) -> TerminalEvent {
    #[cfg(unix)]
    let status = std::os::unix::process::ExitStatusExt::from_raw(code << 8);
    #[cfg(windows)]
    let status = std::os::windows::process::ExitStatusExt::from_raw(code as u32);
    TerminalEvent::Emulator { id, event: alacritty_terminal::event::Event::ChildExit(status) }
}

fn as_bookmark(app: &mut App, key: Option<std::path::PathBuf>) {
    app.workspaces[0].record.ssh = Some(crate::ssh::SshBookmark { destination: "me@host".to_owned(), port: None, key, forwards: Vec::new() });
}

#[test]
fn a_failed_ssh_keeps_its_tab_so_its_reason_can_be_read() {
    let mut app = app("cat");
    as_bookmark(&mut app, None);
    let id = app.active_tabs().expect("tabs").active().id;
    app.handle_terminal_event(ssh_exited(id, 255));
    app.handle_terminal_event(exited(id));
    assert_eq!(app.active_tabs().expect("tabs").active().failed, Some(255));
    apply(&mut app, |ui| {
        ui.find("ssh failed (exit code 255)").expect("the failure is shown");
    });
    // Closing it needs nothing ended: its program is gone.
    run(&mut app, Message::CloseTab(id));
    assert!(app.active_tabs().is_none());
}

#[test]
fn a_session_that_ends_with_its_remote_code_closes_its_tab() {
    let mut app = app("cat");
    as_bookmark(&mut app, None);
    let id = app.active_tabs().expect("tabs").active().id;
    app.handle_terminal_event(ssh_exited(id, 1));
    app.handle_terminal_event(exited(id));
    assert!(app.active_tabs().is_none());
}

#[test]
fn a_bookmark_with_a_missing_key_says_so_instead_of_connecting() {
    let mut app = app("cat");
    let id = app.active_tabs().expect("tabs").active().id;
    app.handle_terminal_event(exited(id));
    let key = std::env::temp_dir().join("rusty-ui-no-such-key");
    as_bookmark(&mut app, Some(key));
    apply(&mut app, |ui| {
        ui.click("Connect").expect("connect button");
    });
    assert!(app.active_tabs().is_none());
    assert!(app.workspaces[0].error.as_deref().is_some_and(|error| error.contains("rusty-ui-no-such-key")));
}

fn typed(letter: &str, code: Code) -> Event {
    let key = Key::Character(letter.into());
    Event::Keyboard(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: Some(letter.into()),
        repeat: false,
    })
}

fn reaches_terminal(messages: &[Message]) -> bool {
    messages.iter().any(|message| matches!(message, Message::View(Action::Input(bytes)) if bytes == b"a"))
}

#[test]
fn typing_reaches_the_terminal() {
    let app = app("cat");
    let messages = collect(&app, |ui| {
        ui.simulate([typed("a", Code::KeyA)]);
    });
    assert!(reaches_terminal(&messages), "{messages:?}");
}

#[test]
fn typing_works_with_the_file_panel_open() {
    let mut app = app("cat");
    let _ = app.update(Message::ToggleFiles);
    let messages = collect(&app, |ui| {
        ui.simulate([typed("a", Code::KeyA)]);
    });
    assert!(reaches_terminal(&messages), "{messages:?}");
}

#[test]
fn typing_survives_a_lost_focus_event() {
    let app = app("cat");
    let messages = collect(&app, |ui| {
        ui.simulate([Event::Window(iced::window::Event::Unfocused), typed("a", Code::KeyA)]);
    });
    assert!(reaches_terminal(&messages), "{messages:?}");
}

#[test]
fn clicking_the_terminal_gives_the_keyboard_back_from_the_form() {
    let mut app = app("cat");
    settle(&mut app);
    let _ = app.update(Message::StartAddWorkspace);
    apply(&mut app, |ui| {
        // Beside the form's window, which covers the middle.
        ui.point_at(cell_center(72, 2));
        ui.simulate([press(Button::Left), release(Button::Left)]);
    });
    let messages = collect(&app, |ui| {
        ui.simulate([typed("a", Code::KeyA)]);
    });
    assert!(reaches_terminal(&messages), "{messages:?}");
}

#[test]
fn selecting_a_tab_gives_the_keyboard_back_from_the_form() {
    let mut app = app("cat");
    app.open_terminal(Launch::default());
    let _ = app.update(Message::StartAddWorkspace);
    let id = app.active_tabs().expect("tabs").active().id;
    let _ = app.update(Message::FocusTab(id));
    let messages = collect(&app, |ui| {
        ui.simulate([typed("a", Code::KeyA)]);
    });
    assert!(reaches_terminal(&messages), "{messages:?}");
}

#[path = "workspace_tests.rs"]
mod workspaces;

#[path = "commands_tests.rs"]
mod commands;

#[path = "layout_tests.rs"]
mod layout;

#[path = "settings_tests.rs"]
mod settings;

#[path = "big_file_tests.rs"]
mod big_files;

#[path = "rename_tests.rs"]
mod rename;

#[path = "links_tests.rs"]
mod links;

#[path = "slot_tests.rs"]
mod slots;

#[path = "remote_tests.rs"]
mod remote;

#[path = "group_tests.rs"]
mod groups;

#[path = "redraw_tests.rs"]
mod redraw;

fn interrupts(messages: &[Message]) -> bool {
    messages.iter().any(|message| matches!(message, Message::View(Action::Input(bytes)) if bytes == b"\x03"))
}

/// Drags over the start of the preview's one line, whose panel begins at `left`.
fn select_in_preview(ui: &mut Simulator<'_, Message, Theme, Renderer>, left: f32) {
    let (from, to) = (Point::new(left + 12.0, 600.0), Point::new(left + 60.0, 600.0));
    ui.point_at(from);
    ui.simulate([moved(from), press(Button::Left)]);
    ui.point_at(to);
    ui.simulate([moved(to), release(Button::Left)]);
}

/// A selection in the preview takes Ctrl+C from the terminal until a press in the terminal ends it.
#[test]
fn ctrl_c_copies_a_preview_selection_instead_of_interrupting() {
    let mut app = app("cat");
    settle(&mut app);
    let _ = app.update(Message::ToggleFiles);
    let lines = vec![crate::preview::Line::plain("hello world", crate::preview::PLAIN)];
    let panel = app.workspaces[0].files.as_mut().expect("panel");
    panel.viewer.content = Some(crate::preview::load::Content::Text(std::sync::Arc::new(lines)));
    let ctrl_c = || key("c", Code::KeyC, Modifiers::CTRL);
    let left = 1024.0 - app.files_width;
    let messages = collect(&app, |ui| {
        ui.simulate([ctrl_c()]);
    });
    assert!(interrupts(&messages), "{messages:?}");

    let messages = collect(&app, |ui| {
        select_in_preview(ui, left);
        ui.simulate([ctrl_c()]);
    });
    assert!(!interrupts(&messages), "{messages:?}");

    let messages = collect(&app, |ui| {
        select_in_preview(ui, left);
        ui.point_at(cell_center(2, 2));
        ui.simulate([moved(cell_center(2, 2)), press(Button::Left), release(Button::Left), ctrl_c()]);
    });
    assert!(interrupts(&messages), "{messages:?}");
}

#[test]
fn closing_with_open_terminals_asks_first() {
    use super::window_frame::WindowMessage;
    let mut app = app("cat");
    let _ = app.update(Message::Window(WindowMessage::CloseRequested));
    assert!(app.window.confirming_close);
    assert!(!app.keyboard_is_free(), "the question owns the keyboard");
    let messages = collect(&app, |ui| {
        ui.find("1 terminal is open.").expect("the question names the terminals");
        ui.click("Close").expect("close button");
    });
    assert!(matches!(messages.as_slice(), [Message::Window(WindowMessage::ConfirmClose)]), "{messages:?}");
    apply(&mut app, |ui| {
        ui.click("Cancel").expect("cancel button");
    });
    assert!(!app.window.confirming_close);
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), 1, "the terminal stays");
}

#[cfg(windows)]
#[test]
fn quitting_ends_the_terminals() {
    use super::window_frame::WindowMessage;
    let mut app = app("cat");
    let closer = app.active_tabs().expect("tabs").active().terminal.closer();
    assert!(!closer.ended());
    let _ = app.update(Message::Window(WindowMessage::ConfirmClose));
    assert!(closer.ended(), "the shell of a terminal opened just before quitting");
}

#[test]
fn closing_without_terminals_does_not_ask() {
    use super::window_frame::WindowMessage;
    let mut app = app("cat");
    let id = app.active_tabs().expect("tabs").active().id;
    app.handle_terminal_event(exited(id));
    let _ = app.update(Message::Window(WindowMessage::CloseRequested));
    assert!(!app.window.confirming_close);
}

#[test]
fn the_built_in_frame_puts_the_close_button_in_the_bar() {
    use super::window_frame::{CLOSE_WINDOW, WindowMessage};
    let mut app = app("cat");
    let _ = app.update(Message::Settings(super::settings::SettingsMessage::Open));
    let _ = app.update(Message::Settings(super::settings::SettingsMessage::OwnFrame(true)));
    assert!(app.own_frame());
    let _ = app.update(Message::Escape);
    let close = iced::widget::Id::new(CLOSE_WINDOW);
    let messages = collect(&app, |ui| {
        ui.click(close.clone()).expect("the window's close button");
    });
    assert!(messages.iter().any(|message| matches!(message, Message::Window(WindowMessage::CloseRequested))), "{messages:?}");
    // A workspace without terminals keeps the buttons in a bar of their own.
    let id = app.active_tabs().expect("tabs").active().id;
    app.handle_terminal_event(exited(id));
    let _ = collect(&app, |ui| {
        ui.find(close).expect("the close button over the empty workspace");
    });
}
