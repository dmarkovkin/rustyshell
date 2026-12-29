//! Draws frames as the window does: only where they differ from the one before. Also asks what
//! the cursor looks like, which the simulator does not tell.

use iced::advanced::graphics::{Viewport, damage};
use iced::advanced::widget::Id;
use iced::advanced::widget::operation::{Operation, Scrollable};
use iced::advanced::{clipboard, renderer};
use iced::theme::Base;
use iced::{Rectangle, Size, Vector, window};
use iced_test::runtime::UserInterface;
use iced_test::runtime::user_interface::{Cache, State};
use iced_tiny_skia::Layer;

use super::*;
use crate::app::commands::CommandMessage;
use crate::app::settings::SettingsMessage;
use crate::app::shell_menu::{ShellItem, admin_id};
use crate::shells::ShellCommand;

/// The size a new window has.
const SIZE: Size = Size::new(1000.0, 620.0);
/// How far a color may be off, as a smooth edge is drawn a little differently in parts.
const TOLERANCE: u8 = 8;
/// A line's worth of letters is far more; the end of a letter may reach past its own bounds.
const STRAY_PIXELS: usize = 8;

struct Window {
    renderer: Renderer,
    cache: Cache,
    scale: f32,
    cursor: Point,
    layers: Vec<Layer>,
    pixels: Vec<u8>,
}

/// What a frame looks like when all of it is drawn, and the cursor's shape.
struct Frame {
    whole: Vec<u8>,
    cursor: mouse::Interaction,
}

impl Window {
    fn new(scale: f32) -> Self {
        Self { renderer: Renderer::new(Font::DEFAULT, 16.0.into()), cache: Cache::default(), scale, cursor: Point::ORIGIN, layers: Vec::new(), pixels: Vec::new() }
    }

    fn size(&self) -> Size<u32> {
        Size::new((SIZE.width * self.scale) as u32, (SIZE.height * self.scale) as u32)
    }

    fn paint(&mut self, pixels: &mut [u8], areas: &[Rectangle], ground: iced::Color) {
        let size = self.size();
        let mut mask = tiny_skia::Mask::new(size.width, size.height).expect("mask");
        let mut pixels = tiny_skia::PixmapMut::from_bytes(pixels, size.width, size.height).expect("pixels");
        self.renderer.draw(&mut pixels, &mut mask, &Viewport::with_physical_size(size, self.scale), areas, ground);
    }

    /// Shows the application with the cursor at its place, over the frame before.
    fn show(&mut self, app: &App) -> Frame {
        let theme = app.theme();
        let style = theme.base();
        let cursor = mouse::Cursor::Available(self.cursor);
        let mut ui = UserInterface::build(app.view(), SIZE, std::mem::take(&mut self.cache), &mut self.renderer);
        let mut shape = mouse::Interaction::None;
        let redraw = window::Event::RedrawRequested(Instant::now());
        for event in [Event::Mouse(mouse::Event::CursorMoved { position: self.cursor }), Event::Window(redraw)] {
            let (state, _) = ui.update(&[event], cursor, &mut self.renderer, &mut clipboard::Null, &mut Vec::new());
            if let State::Updated { mouse_interaction, .. } = state {
                shape = mouse_interaction;
            }
        }
        ui.draw(&mut self.renderer, &theme, &renderer::Style { text_color: style.text_color }, cursor);
        self.cache = ui.into_cache();

        let all = Rectangle::with_size(SIZE);
        let layers = self.renderer.layers().to_vec();
        let mut whole = vec![0; self.size().width as usize * self.size().height as usize * 4];
        self.paint(&mut whole, &[all], style.background_color);
        if self.pixels.is_empty() {
            self.pixels.clone_from(&whole);
        } else {
            let changed = damage::diff(&self.layers, &layers, |layer| vec![layer.bounds], Layer::damage);
            let mut pixels = std::mem::take(&mut self.pixels);
            self.paint(&mut pixels, &damage::group(changed, all), style.background_color);
            self.pixels = pixels;
        }
        self.layers = layers;
        Frame { whole, cursor: shape }
    }
}

/// How many pixels two pictures differ in.
fn differences(one: &[u8], other: &[u8]) -> usize {
    one.chunks(4).zip(other.chunks(4)).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > TOLERANCE)).count()
}

/// An application whose terminal is full of letters.
fn app_full_of_text() -> App {
    let mut app = app("i=0; while [ $i -lt 60 ]; do echo \"$i WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW\"; i=$((i+1)); done; cat");
    let started = Instant::now();
    while !screen(&app).contains("59 W") {
        assert!(started.elapsed() < Duration::from_secs(10), "{}", screen(&app));
        for event in app.events.arrived() {
            run(&mut app, Message::Terminal(event));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    app
}

#[test]
fn a_window_hides_the_terminal_below_while_its_lines_light_up() {
    for scale in [1.0, 1.5] {
        let mut app = app_full_of_text();
        let _ = app.update(Message::ScaleChanged(scale));
        let _ = app.update(Message::Commands(CommandMessage::Open));
        let mut window = Window::new(scale);
        for y in (0..620).step_by(17) {
            window.cursor = Point::new(500.0, y as f32);
            let frame = window.show(&app);
            let wrong = differences(&window.pixels, &frame.whole);
            assert!(wrong <= STRAY_PIXELS, "{wrong} pixels of something else at {y}, scale {scale}");
        }
    }
}

/// A menu of shells that can start as an administrator, on every system.
fn open_shell_menu(app: &mut App) {
    let shell = ShellCommand { program: "/bin/one".to_owned(), args: Vec::new() };
    app.shell_menu = Some(vec![ShellItem { name: "one".to_owned(), command: Some(shell.clone()), admin: Some(shell) }]);
}

#[test]
fn a_hint_in_a_menu_leaves_the_cursor_to_its_button() {
    let mut app = app("cat");
    open_shell_menu(&mut app);
    let shield = ui(&app).find(admin_id("one")).expect("the shield").bounds().center();
    let mut window = Window::new(1.0);
    window.cursor = shield;
    // The hint comes with the first frame, and the second has it over the menu.
    for _ in 0..2 {
        assert_eq!(window.show(&app).cursor, mouse::Interaction::Pointer);
    }
}

#[test]
fn an_open_menu_shows_no_hint_of_its_button() {
    let mut app = app("cat");
    let arrow = ui(&app).find(tool_id(crate::app::top_bar::SHELLS)).expect("the arrow").bounds().center();
    open_shell_menu(&mut app);
    let below_the_bar = |cursor| {
        let mut window = Window::new(1.0);
        window.cursor = cursor;
        window.show(&app);
        let frame = window.show(&app);
        let bar = SIZE.width as usize * GRID_TOP as usize * 4;
        frame.whole[bar..].to_vec()
    };
    let (with, without) = (below_the_bar(arrow), below_the_bar(Point::ORIGIN));
    assert_eq!(differences(&with, &without), 0);
}

/// Finds how high the things that scroll are, and what is in them.
#[derive(Default)]
struct Scrolled(Vec<(f32, f32)>);

impl Operation for Scrolled {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(&mut self, _id: Option<&Id>, bounds: Rectangle, content: Rectangle, _translation: Vector, _state: &mut dyn Scrollable) {
        self.0.push((bounds.height, content.height));
    }
}

#[test]
fn the_first_page_of_the_settings_needs_no_scrolling() {
    let mut app = app("cat");
    let _ = app.update(Message::Settings(SettingsMessage::Open));
    let mut renderer = Renderer::new(Font::DEFAULT, 16.0.into());
    let mut ui = UserInterface::build(app.view(), SIZE, Cache::default(), &mut renderer);
    let mut found = Scrolled::default();
    ui.operate(&renderer, &mut found);
    let (room, page) = found.0.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).expect("the page");
    assert!(page <= room, "{page} in {room}");
}

impl Window {
    /// Hands events to the application one by one, as the window does: the widgets keep what they
    /// know from one to the next.
    fn send(&mut self, app: &mut App, events: &[Event]) {
        for event in events {
            if let Event::Mouse(mouse::Event::CursorMoved { position }) = event {
                self.cursor = *position;
            }
            let mut ui = UserInterface::build(app.view(), SIZE, std::mem::take(&mut self.cache), &mut self.renderer);
            let mut messages = Vec::new();
            let _ = ui.update(std::slice::from_ref(event), mouse::Cursor::Available(self.cursor), &mut self.renderer, &mut clipboard::Null, &mut messages);
            self.cache = ui.into_cache();
            for message in messages {
                run(app, message);
            }
        }
    }
}

const CLICK: [Event; 2] = [Event::Mouse(mouse::Event::ButtonPressed(Button::Left)), Event::Mouse(mouse::Event::ButtonReleased(Button::Left))];

fn hold(keys: Modifiers) -> Event {
    Event::Keyboard(keyboard::Event::ModifiersChanged(keys))
}

/// An application whose workspace has files, and whose terminal ran `script` in it, in a window.
fn app_in_project(label: &str, script: &str, expected: &str) -> (App, Window) {
    let root = crate::test_folder::test_folder(label);
    std::fs::create_dir_all(root.join("src/deep")).expect("folder");
    for name in ["src/main.rs", "src/deep/only.rs"] {
        std::fs::write(root.join(name), "line\n".repeat(100)).expect("file");
    }
    let mut app = app(&format!("read -r go; cd '{}'; {script}; cat", root.display().to_string().replace('\\', "/")));
    app.workspaces[0].record.directory = root;
    // The window gives the terminal its size before anything is printed.
    let mut window = Window::new(1.0);
    window.send(&mut app, &[hold(Modifiers::default())]);
    app.active_tabs().expect("tabs").active().terminal.input(b"\r".to_vec());
    wait_for(&app, expected);
    (app, window)
}

/// Waits until the screen holds still: Windows' console draws it anew some time after the
/// terminal got another size.
fn wait_for_rest(app: &App) {
    let started = Instant::now();
    let mut last = (screen(app), Instant::now());
    while last.1.elapsed() < Duration::from_millis(300) {
        assert!(started.elapsed() < Duration::from_secs(10), "the screen keeps changing");
        std::thread::sleep(Duration::from_millis(10));
        let now = screen(app);
        if now != last.0 {
            last = (now, Instant::now());
        }
    }
}

/// Where `needle` starts on the screen.
fn place_of(app: &App, needle: &str) -> Point {
    wait_for_rest(app);
    let row = row_of(app, needle);
    let line: String = app.active_tabs().expect("tabs").active().terminal.with_term(|term| {
        let grid = term.grid();
        (0..grid.columns()).map(|column| grid[Line(row as i32)][Column(column)].c).collect()
    });
    cell_center(line.find(needle).expect("the text"), row)
}

/// The file the panel shows, and the line it jumped to.
fn shown_file(app: &App) -> Option<(String, Option<usize>)> {
    let panel = app.workspaces[0].files.as_ref()?;
    let name = panel.tree.selected()?.file_name()?.to_string_lossy().into_owned();
    panel.viewer.content.as_ref()?;
    Some((name, panel.viewer.jump.map(|(_, line)| line + 1)))
}

#[test]
fn printed_paths_open_one_after_another_while_ctrl_is_held() {
    let (mut app, mut window) = app_in_project("paths-window", "printf 'src/main.rs:42\\nonly.rs:7-9 end\\n'", "end");
    window.cursor = place_of(&app, "main.rs");
    let before = window.show(&app).whole;
    window.send(&mut app, &[hold(Modifiers::CTRL)]);
    let frame = window.show(&app);
    assert_eq!(frame.cursor, mouse::Interaction::Pointer);
    assert!(differences(&before, &frame.whole) > 0, "it is underlined");
    window.send(&mut app, &CLICK);
    assert_eq!(shown_file(&app), Some(("main.rs".to_owned(), Some(42))));
    // The panel took room from the terminal, which must still know that Ctrl is down.
    let at = place_of(&app, "only.rs");
    window.send(&mut app, &[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
    window.send(&mut app, &CLICK);
    assert_eq!(shown_file(&app), Some(("only.rs".to_owned(), Some(7))), "found by its name alone");
    // Also while a field has the keyboard.
    window.send(&mut app, &[hold(Modifiers::default())]);
    run(&mut app, Message::ToggleSearch);
    assert!(!app.keyboard_is_free());
    let at = place_of(&app, "main.rs");
    window.send(&mut app, &[Event::Mouse(mouse::Event::CursorMoved { position: at }), hold(Modifiers::CTRL)]);
    window.send(&mut app, &CLICK);
    assert_eq!(shown_file(&app), Some(("main.rs".to_owned(), Some(42))));
}

#[cfg(target_os = "linux")]
#[test]
fn a_printed_path_starts_where_the_terminal_is() {
    // The workspace has another file of this name, so the name alone would not do.
    let (mut app, mut window) = app_in_project("paths-cd", "cp src/main.rs src/deep; cd src/deep; printf 'main.rs:3 end\\n'", "end");
    window.cursor = place_of(&app, "main.rs");
    window.send(&mut app, &[hold(Modifiers::CTRL)]);
    window.send(&mut app, &CLICK);
    assert!(app.workspaces[0].files.as_ref().and_then(|panel| panel.tree.selected()).is_some_and(|path| path.ends_with("src/deep/main.rs")), "{:?}", app.notice);
}

#[test]
fn a_path_printed_on_a_server_is_no_link() {
    let (mut app, mut window) = app_in_project("paths-server", "printf 'src/main.rs:42 end\\n'", "end");
    as_bookmark(&mut app, None);
    window.cursor = place_of(&app, "main.rs");
    window.send(&mut app, &[hold(Modifiers::CTRL)]);
    assert_ne!(window.show(&app).cursor, mouse::Interaction::Pointer);
    window.send(&mut app, &CLICK);
    assert!(app.workspaces[0].files.is_none() && app.notice.is_none());
}
