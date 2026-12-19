//! Colors and small building blocks shared by the panels: a One Dark palette with one blue accent.

use iced::theme::Palette;
use iced::widget::{button, container, space, text_input};
use iced::{Background, Border, Color, Element, Length, Theme};

use crate::sandbox::Isolation;

/// Behind the panels, so each panel reads as a card of its own.
pub const WINDOW: Color = Color::from_rgb8(0x16, 0x18, 0x1c);
/// The sidebar, the tab bar and the status bar.
pub const PANEL: Color = Color::from_rgb8(0x21, 0x25, 0x2b);
/// Terminals, the file panel and dialogs.
pub const BASE: Color = Color::from_rgb8(0x28, 0x2c, 0x34);
/// Pressed controls and the outline of what floats.
pub const SURFACE: Color = Color::from_rgb8(0x3e, 0x44, 0x51);
/// The tab that is shown, lifted a little off the bar.
pub const RAISED: Color = Color::from_rgb8(0x32, 0x37, 0x41);
pub const HOVER: Color = Color::from_rgb8(0x2c, 0x31, 0x3a);
pub const SELECTED: Color = Color::from_rgb8(0x2f, 0x46, 0x59);
/// Dividers and the outlines of controls.
pub const LINE: Color = Color::from_rgb8(0x33, 0x38, 0x42);
pub const BRIGHT: Color = Color::from_rgb8(0xd7, 0xda, 0xe0);
pub const TEXT: Color = Color::from_rgb8(0xab, 0xb2, 0xbf);
pub const MUTED: Color = Color::from_rgb8(0x8b, 0x92, 0x9e);
pub const FAINT: Color = Color::from_rgb8(0x5c, 0x63, 0x70);
pub const ACCENT: Color = Color::from_rgb8(0x61, 0xaf, 0xef);
/// Behind accent text, such as a branch label.
pub const ACCENT_SOFT: Color = Color::from_rgb8(0x2b, 0x40, 0x56);
pub const ERROR: Color = Color::from_rgb8(0xe0, 0x6c, 0x75);
pub const GREEN: Color = Color::from_rgb8(0x98, 0xc3, 0x79);
pub const YELLOW: Color = Color::from_rgb8(0xe5, 0xc0, 0x7b);
pub const CYAN: Color = Color::from_rgb8(0x56, 0xb6, 0xc2);
pub const PURPLE: Color = Color::from_rgb8(0xc6, 0x78, 0xdd);
pub const ORANGE: Color = Color::from_rgb8(0xd1, 0x9a, 0x66);
pub const BRANCH: Color = ACCENT;
pub const CHANGED: Color = YELLOW;
/// A terminal that is done: darker than the theme's green, so it stands apart from a working one.
pub const STATUS_DONE: Color = Color::from_rgb8(0x4c, 0x7f, 0x35);
/// A terminal that works: brighter than the theme's yellow.
pub const STATUS_BUSY: Color = Color::from_rgb8(0xff, 0xc8, 0x2e);
/// A workspace in a sandbox.
pub const LEVEL_SANDBOX: Color = Color::from_rgb8(0x37, 0x63, 0x26);
/// A workspace without the network.
pub const LEVEL_OFFLINE: Color = Color::from_rgb8(0xa0, 0x3a, 0x40);
/// A workspace without a sandbox: its mark is barely seen, nothing guards it.
pub const LEVEL_FULL: Color = Color::from_rgb8(0x47, 0x4d, 0x58);
pub const TEXT_SIZE: f32 = 13.0;
pub const SMALL_TEXT_SIZE: f32 = 12.0;

/// Every round mark is this large: a terminal's state and a link group's color.
const DOT_SIZE: f32 = 8.0;
pub const CONTROL_RADIUS: f32 = 6.0;
pub const PANE_RADIUS: f32 = 10.0;
const DIALOG_RADIUS: f32 = 12.0;

/// The theme for what the widgets draw themselves, such as scrollbars and checkboxes.
pub fn theme() -> Theme {
    Theme::custom(
        "One Dark".to_owned(),
        Palette { background: BASE, text: TEXT, primary: ACCENT, success: GREEN, warning: YELLOW, danger: ERROR },
    )
}

/// Marks what a terminal can reach: only a sandbox shows a color, so a full-access one has none.
pub fn isolation_color(level: Isolation) -> Color {
    match level {
        Isolation::Full => LEVEL_FULL,
        Isolation::Sandbox => LEVEL_SANDBOX,
        Isolation::Offline => LEVEL_OFFLINE,
    }
}

/// The color of a workspace's level. A remote shell is a kind of its own.
pub fn level_color(level: Isolation, remote: bool) -> Color {
    if remote { CYAN } else { isolation_color(level) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// No terminal is running.
    Stopped,
    Idle,
    /// Done, with output the user has not looked at: it came while the terminal was hidden.
    Unseen,
    Busy,
    /// A program there waits for the user's answer.
    Waiting,
}

pub fn flat(background: Color, color: Color) -> button::Style {
    button::Style {
        background: Some(Background::Color(background)),
        text_color: color,
        border: Border { radius: CONTROL_RADIUS.into(), ..Border::default() },
        ..button::Style::default()
    }
}

/// A button that shows only its label until hovered.
pub fn plain(_: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Hovered | button::Status::Pressed => flat(HOVER, BRIGHT),
        _ => flat(Color::TRANSPARENT, MUTED),
    }
}

/// The button that closes the window, which turns red when hovered, as the system's does.
pub fn window_close(_: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Hovered | button::Status::Pressed => flat(LEVEL_OFFLINE, BRIGHT),
        _ => flat(Color::TRANSPARENT, MUTED),
    }
}

/// A row in a list, filled in when selected.
pub fn item(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| match (active, status) {
        (true, _) => flat(SELECTED, BRIGHT),
        (false, button::Status::Hovered) => flat(HOVER, BRIGHT),
        (false, _) => flat(Color::TRANSPARENT, TEXT),
    }
}

/// A tab's name: bright on the tab that is shown, quiet on the others until hovered. The box
/// around the whole tab carries the background.
pub fn tab(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| match (active, status) {
        (true, _) | (false, button::Status::Hovered | button::Status::Pressed) => flat(Color::TRANSPARENT, BRIGHT),
        (false, _) => flat(Color::TRANSPARENT, MUTED),
    }
}

/// One choice among a few, with the current one filled in.
pub fn choice(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| match (chosen, status) {
        (true, _) => flat(SURFACE, BRIGHT),
        (false, button::Status::Hovered) => flat(HOVER, BRIGHT),
        (false, _) => flat(Color::TRANSPARENT, MUTED),
    }
}

/// A toggle that shows its state with the accent, like the panel buttons.
pub fn toggle(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| match (on, status) {
        (true, _) => flat(ACCENT_SOFT, ACCENT),
        (false, button::Status::Hovered) => flat(HOVER, BRIGHT),
        (false, _) => flat(Color::TRANSPARENT, MUTED),
    }
}

/// A rounded box behind a row, a tab or a label.
pub fn card(background: Color, border: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(background)),
        border: Border { color: border, width: 1.0, radius: CONTROL_RADIUS.into() },
        ..container::Style::default()
    }
}

/// A box with a strong outline, which marks what a link channel joins.
pub fn outlined(background: Color, border: Color, width: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(background)),
        border: Border { color: border, width, radius: CONTROL_RADIUS.into() },
        ..container::Style::default()
    }
}

/// A part of the window: the sidebar, the tab bar, the status bar.
pub fn chrome(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PANEL)),
        border: Border { radius: PANE_RADIUS.into(), ..Border::default() },
        ..container::Style::default()
    }
}

/// A terminal or the file panel: a card without an outline, as the window behind it is darker.
pub fn pane(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BASE)),
        border: Border { radius: PANE_RADIUS.into(), ..Border::default() },
        ..container::Style::default()
    }
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(PANEL),
        border: Border { color: if focused { ACCENT } else { LINE }, width: 1.0, radius: CONTROL_RADIUS.into() },
        icon: MUTED,
        placeholder: FAINT,
        value: BRIGHT,
        selection: SELECTED,
    }
}

/// The color of a terminal's state: working is yellow, done green.
/// One that asks the user something is blue. Done with output still unseen stays yellow
/// without blinking.
pub fn status_color(status: Status) -> Color {
    match status {
        Status::Stopped => SURFACE,
        Status::Idle => STATUS_DONE,
        Status::Unseen | Status::Busy => STATUS_BUSY,
        Status::Waiting => ACCENT,
    }
}

/// How often a blinking mark changes; the window is drawn again each time.
pub const PULSE_STEP: std::time::Duration = std::time::Duration::from_millis(250);

/// How strongly a blinking mark shows now: it fades and returns once a second.
fn pulse() -> f32 {
    const STEPS: [f32; 4] = [1.0, 0.65, 0.3, 0.65];
    static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let elapsed = STARTED.get_or_init(std::time::Instant::now).elapsed();
    STEPS[(elapsed.as_millis() / PULSE_STEP.as_millis()) as usize % STEPS.len()]
}

/// A round mark of a terminal's state. It blinks while the terminal works or asks.
pub fn status_dot<'a, Message: 'a>(status: Status) -> Element<'a, Message> {
    let color = status_color(status);
    dot(if matches!(status, Status::Busy | Status::Waiting) { Color { a: pulse(), ..color } } else { color })
}

/// A round mark in `color`, such as a linked terminal's.
pub fn dot<'a, Message: 'a>(color: Color) -> Element<'a, Message> {
    container(space())
        .width(DOT_SIZE)
        .height(DOT_SIZE)
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border { radius: (DOT_SIZE / 2.0).into(), ..Border::default() },
            ..container::Style::default()
        })
        .into()
}

/// A horizontal line of the given height and color.
pub fn stripe<'a, Message: 'a>(height: f32, color: Color) -> Element<'a, Message> {
    container(space())
        .width(Length::Fill)
        .height(height)
        .style(move |_| container::background(color))
        .into()
}

/// A floating window.
pub fn dialog(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BASE)),
        border: Border { color: SURFACE, width: 1.0, radius: DIALOG_RADIUS.into() },
        // No shadow: the CPU renderer draws shadows without clipping to the damaged area, so
        // every partial redraw darkens it further until it hides the window.
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dialogs_cast_no_shadow() {
        // A shadow piles up on every partial redraw of the CPU renderer and hides the dialog.
        let style = super::dialog(&super::theme());
        assert_eq!(style.shadow.color.a, 0.0);
    }
}
