//! The window's own frame, when the application draws it instead of the system: the buttons
//! at the end of the tab bar, the bar's empty part to move the window by, and the edges to
//! resize it at. And the question before closing a window whose terminals still run.

use iced::widget::{Space, button, column, container, mouse_area, row, text};
use iced::window::{self, Direction};
use iced::{Alignment, Element, Length, Task, mouse};

use super::icons::{Icon, icon};
use super::modal::modal;
use super::style::{self, BRIGHT, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT_SIZE};
use super::{APP_NAME, App, Message};
use crate::tabs::Tabs;

/// How far into the window its edges resize it.
const EDGE: f32 = 5.0;
/// How far along an edge from a corner the corner resizes both ways.
const CORNER: f32 = 14.0;
const BUTTON_ICON: f32 = 14.0;
/// The room the window's three buttons take.
pub const CONTROLS_WIDTH: f32 = 3.0 * (BUTTON_ICON + 2.0 * BUTTON_PADDING_X) + 2.0 * CONTROLS_SPACING;
/// What of the bar stays free to move the window by, however many tabs there are.
pub const MIN_DRAG_WIDTH: f32 = 48.0;
const BUTTON_PADDING_X: f32 = 14.0;
const CONTROLS_SPACING: f32 = 2.0;
const DIALOG_WIDTH: f32 = 420.0;
/// Finds the window's close button, which has no text to find it by.
pub const CLOSE_WINDOW: &str = "window:close";

#[derive(Debug, Default)]
pub struct WindowState {
    pub maximized: bool,
    /// The left button went down on the bar and has not moved: moving now drags the window,
    /// while a second click maximizes it.
    pub pressed: bool,
    /// The question before closing is shown.
    pub confirming_close: bool,
}

#[derive(Debug, Clone)]
pub enum WindowMessage {
    Press,
    Move,
    Release,
    ToggleMaximize,
    Minimize,
    /// The system's menu of the window, as a right click on a title bar shows it.
    SystemMenu,
    ResizeFrom(Direction),
    /// The window's size changed, which may have been the system maximizing it.
    Resized,
    Maximized(bool),
    /// The close button, or the system's own close: Alt+F4, the taskbar, the window manager.
    CloseRequested,
    ConfirmClose,
}

fn send(message: WindowMessage) -> Message {
    Message::Window(message)
}

impl App {
    /// Whether the application draws the window's frame. Windows draws a title bar of its own
    /// colors, so there it does unless told otherwise; Linux desktops draw theirs to match.
    pub fn own_frame(&self) -> bool {
        self.own_frame.unwrap_or(cfg!(windows))
    }

    /// The terminals open in all workspaces, and how many of them work or wait for an answer.
    pub(super) fn open_terminals(&self) -> (usize, usize) {
        let tabs = self.workspaces.iter().filter_map(|workspace| workspace.tabs.as_ref()).flat_map(Tabs::iter);
        tabs.fold((0, 0), |(open, working), tab| (open + 1, working + usize::from(tab.busy || tab.waits())))
    }

    /// Leaves the application. On Windows its terminals end first: a console closed while its
    /// shell still starts may miss that it was, and the two would run on with no window. On Linux
    /// the terminals hang up as they close.
    fn quit(&self) -> Task<Message> {
        #[cfg(windows)]
        std::thread::scope(|scope| {
            for tab in self.workspaces.iter().filter_map(|workspace| workspace.tabs.as_ref()).flat_map(Tabs::iter) {
                let closer = tab.terminal.closer();
                // One that does not end in time must not keep the window open.
                scope.spawn(move || drop(closer.close()));
            }
        });
        iced::exit()
    }

    pub(super) fn window_message(&mut self, message: WindowMessage) -> Task<Message> {
        match message {
            WindowMessage::Press => self.window.pressed = true,
            WindowMessage::Move if self.window.pressed => {
                self.window.pressed = false;
                return window::latest().and_then(window::drag);
            }
            WindowMessage::Move => {}
            WindowMessage::Release => self.window.pressed = false,
            WindowMessage::ToggleMaximize => {
                self.window.pressed = false;
                return window::latest().and_then(window::toggle_maximize);
            }
            WindowMessage::Minimize => return window::latest().and_then(|id| window::minimize(id, true)),
            WindowMessage::SystemMenu => return window::latest().and_then(window::show_system_menu),
            WindowMessage::ResizeFrom(direction) => return window::latest().and_then(move |id| window::drag_resize(id, direction)),
            WindowMessage::Resized => return Self::check_maximized(),
            WindowMessage::Maximized(maximized) => self.window.maximized = maximized,
            WindowMessage::CloseRequested => {
                // Asked twice, the user means it.
                if self.window.confirming_close || self.open_terminals().0 == 0 {
                    return self.quit();
                }
                self.close_forms();
                self.window.confirming_close = true;
            }
            WindowMessage::ConfirmClose => return self.quit(),
        }
        Task::none()
    }

    /// Asks whether the window is maximized, which shows on the button that changes it.
    pub(super) fn check_maximized() -> Task<Message> {
        window::latest().and_then(window::is_maximized).map(|maximized| send(WindowMessage::Maximized(maximized)))
    }
}

/// The bar's empty part, which moves the window as a title bar does.
pub fn drag_area<'a>(state: &WindowState) -> Element<'a, Message> {
    let mut area = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(send(WindowMessage::Press))
        .on_release(send(WindowMessage::Release))
        .on_double_click(send(WindowMessage::ToggleMaximize))
        .on_right_press(send(WindowMessage::SystemMenu));
    // Moves over the bar matter only while the button is down; others would redraw for nothing.
    if state.pressed {
        area = area.on_move(|_| send(WindowMessage::Move));
    }
    area.into()
}

/// Minimize, maximize or restore, and close.
pub fn controls<'a>(state: &WindowState) -> Element<'a, Message> {
    let control = |kind, message, close: bool| {
        let style = if close { style::window_close } else { style::plain };
        button(icon(kind, BUTTON_ICON, MUTED)).padding([8.0, BUTTON_PADDING_X]).style(style).on_press(send(message))
    };
    let size = if state.maximized { Icon::Restore } else { Icon::Maximize };
    row![
        control(Icon::Minimize, WindowMessage::Minimize, false),
        control(size, WindowMessage::ToggleMaximize, false),
        container(control(Icon::Close, WindowMessage::CloseRequested, true)).id(iced::widget::Id::new(CLOSE_WINDOW)),
    ]
    .spacing(CONTROLS_SPACING)
    .align_y(Alignment::Center)
    .into()
}

/// The edges and corners that resize the window, laid over all of it. Inside them the events
/// pass to what lies below.
pub fn edges<'a>() -> Element<'a, Message> {
    let area = |direction, interaction, width: Length, height: Length| -> Element<'a, Message> {
        mouse_area(Space::new().width(width).height(height))
            .interaction(interaction)
            .on_press(send(WindowMessage::ResizeFrom(direction)))
            .into()
    };
    let (edge, corner, fill) = (Length::Fixed(EDGE), Length::Fixed(CORNER), Length::Fill);
    let (across, along) = (mouse::Interaction::ResizingHorizontally, mouse::Interaction::ResizingVertically);
    let (falling, rising) = (mouse::Interaction::ResizingDiagonallyDown, mouse::Interaction::ResizingDiagonallyUp);
    let line = |first, middle, last, rising_first: bool| {
        let (start, end) = if rising_first { (rising, falling) } else { (falling, rising) };
        row![area(first, start, corner, edge), area(middle, along, fill, edge), area(last, end, corner, edge)]
    };
    let sides = row![
        area(Direction::West, across, edge, fill),
        Space::new().width(fill).height(fill),
        area(Direction::East, across, edge, fill),
    ];
    column![
        line(Direction::NorthWest, Direction::North, Direction::NorthEast, false),
        sides.height(fill),
        line(Direction::SouthWest, Direction::South, Direction::SouthEast, true),
    ]
    .width(fill)
    .height(fill)
    .into()
}

/// Asks before the window closes with terminals open, as closing ends what runs in them.
pub fn close_dialog<'a>(open: usize, working: usize) -> Element<'a, Message> {
    let title = text(format!("Close {APP_NAME}?")).size(TEXT_SIZE).color(BRIGHT);
    let terminals = if open == 1 { "1 terminal is open".to_owned() } else { format!("{open} terminals are open") };
    let state = match working {
        0 => format!("{terminals}."),
        _ if open == 1 => format!("{terminals}, and it is working."),
        working => format!("{terminals}, {working} of them working."),
    };
    let note = column![
        text(state).size(TEXT_SIZE).color(MUTED),
        text("Closing ends the programs that run in them.").size(TEXT_SIZE).color(MUTED),
        text("Enter closes, Escape keeps the window.").size(SMALL_TEXT_SIZE).color(FAINT),
    ]
    .spacing(4);
    let actions = row![
        container(text("")).width(Length::Fill),
        button(text("cancel").size(TEXT_SIZE)).padding([6, 14]).style(style::plain).on_press(Message::Escape),
        button(text("close").size(TEXT_SIZE).color(ERROR)).padding([6, 14]).style(style::plain).on_press(send(WindowMessage::ConfirmClose)),
    ]
    .spacing(6);
    modal(column![title, note, actions].spacing(12).into(), DIALOG_WIDTH)
}
