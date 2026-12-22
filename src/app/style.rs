//! Colors and small building blocks shared by the panels: a dark graphite palette with one blue accent.

use iced::theme::Palette;
use iced::widget::{button, container, scrollable, space, text_input};
use iced::{Background, Border, Color, Element, Length, Theme};

use crate::sandbox::Isolation;

/// Behind everything: the sidebar lies directly on it, and the card with the terminal stands out.
pub const WINDOW: Color = Color::from_rgb8(0x15, 0x17, 0x1b);
/// Inputs, hints and lists set into a card or a dialog.
pub const PANEL: Color = WINDOW;
/// Terminals, the file panel and dialogs.
pub const BASE: Color = Color::from_rgb8(0x1d, 0x20, 0x25);
/// Pressed controls and the outline of what floats.
pub const SURFACE: Color = Color::from_rgb8(0x3c, 0x42, 0x4d);
/// Buttons that show their shape at rest, such as the branch in the top bar.
pub const RAISED: Color = Color::from_rgb8(0x2a, 0x2e, 0x35);
pub const HOVER: Color = Color::from_rgb8(0x22, 0x25, 0x2b);
pub const SELECTED: Color = Color::from_rgb8(0x2a, 0x2f, 0x38);
/// Dividers and the outlines of controls.
pub const LINE: Color = Color::from_rgb8(0x2c, 0x30, 0x38);
pub const BRIGHT: Color = Color::from_rgb8(0xec, 0xee, 0xf2);
pub const TEXT: Color = Color::from_rgb8(0xc6, 0xcb, 0xd4);
pub const MUTED: Color = Color::from_rgb8(0x9d, 0xa4, 0xb0);
/// The quietest text that is still easy to read, for what is rarely looked at.
pub const FAINT: Color = Color::from_rgb8(0x88, 0x8f, 0x9c);
/// Icons and marks that only need to be made out, and controls that cannot be used now.
pub const DIM: Color = Color::from_rgb8(0x6d, 0x74, 0x80);
pub const ACCENT: Color = Color::from_rgb8(0x7a, 0xb4, 0xf5);
/// Behind accent text.
pub const ACCENT_SOFT: Color = Color::from_rgb8(0x22, 0x34, 0x4a);
/// Text on the accent.
pub const ON_ACCENT: Color = Color::from_rgb8(0x0e, 0x1a, 0x28);
pub const ERROR: Color = Color::from_rgb8(0xf0, 0x8a, 0x90);
pub const GREEN: Color = Color::from_rgb8(0x8f, 0xcf, 0x86);
pub const YELLOW: Color = Color::from_rgb8(0xe8, 0xc3, 0x7a);
pub const CYAN: Color = Color::from_rgb8(0x6f, 0xc7, 0xd1);
pub const PURPLE: Color = Color::from_rgb8(0xcf, 0x97, 0xe6);
pub const ORANGE: Color = Color::from_rgb8(0xe0, 0xa8, 0x78);
pub const BRANCH: Color = ACCENT;
pub const CHANGED: Color = YELLOW;
/// A terminal that waits for the user, the one state that asks for a look.
pub const WAITING: Color = Color::from_rgb8(0xf2, 0xb0, 0x4c);
/// Behind the notice of a waiting terminal.
pub const WAITING_SOFT: Color = Color::from_rgb8(0x33, 0x29, 0x1a);
/// The sign inside the mark of a waiting terminal.
pub const ON_WAITING: Color = Color::from_rgb8(0x24, 0x18, 0x04);
/// The window's close button under the cursor.
const CLOSE_HOVER: Color = Color::from_rgb8(0xa0, 0x3a, 0x40);
/// A workspace in a sandbox.
pub const LEVEL_SANDBOX: Color = GREEN;
/// A workspace without the network.
pub const LEVEL_OFFLINE: Color = ERROR;
/// A workspace without a sandbox: nothing guards it, so its mark is quiet.
pub const LEVEL_FULL: Color = DIM;
pub const TEXT_SIZE: f32 = 13.0;
pub const SMALL_TEXT_SIZE: f32 = 12.0;

/// The round mark of a link group's color.
const DOT_SIZE: f32 = 8.0;
pub const CONTROL_RADIUS: f32 = 6.0;
pub const PANE_RADIUS: f32 = 10.0;
const DIALOG_RADIUS: f32 = 12.0;

/// The theme for what the widgets draw themselves, such as scrollbars and checkboxes.
pub fn theme() -> Theme {
    Theme::custom(
        "Graphite".to_owned(),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
        button::Status::Hovered | button::Status::Pressed => flat(CLOSE_HOVER, BRIGHT),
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

/// A button that shows its shape at rest, such as the level and the branch in the top bar.
pub fn raised(_: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Hovered | button::Status::Pressed => flat(SURFACE, BRIGHT),
        _ => flat(RAISED, TEXT),
    }
}

/// The one button of a panel that finishes the work there.
pub fn primary(_: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Hovered | button::Status::Pressed => flat(Color::from_rgb8(0x94, 0xc3, 0xf8), ON_ACCENT),
        _ => flat(ACCENT, ON_ACCENT),
    }
}

/// The notice of a terminal that waits for the user.
pub fn waiting(_: &Theme, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let style = flat(if hovered { Color::from_rgb8(0x40, 0x33, 0x1f) } else { WAITING_SOFT }, BRIGHT);
    button::Style { border: Border { radius: PANE_RADIUS.into(), ..Border::default() }, ..style }
}

/// One choice among a few, with the current one filled in.
pub fn choice(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| match (chosen, status) {
        (true, _) => flat(RAISED, BRIGHT),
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

/// Content that scrolls, with a bar thin enough to lie beside what it scrolls and not over it.
pub fn scroll<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> scrollable::Scrollable<'a, Message> {
    const WIDTH: f32 = 4.0;
    let bar = scrollable::Scrollbar::new().width(WIDTH).scroller_width(WIDTH);
    scrollable::Scrollable::with_direction(content, scrollable::Direction::Vertical(bar)).style(|theme, status| {
        let mut style = scrollable::default(theme, status);
        style.vertical_rail.background = None;
        style.vertical_rail.scroller.background = Background::Color(SURFACE);
        style
    })
}

/// A short upright line between groups of buttons.
pub fn separator<'a, Message: 'a>() -> Element<'a, Message> {
    container(space()).width(1).height(18).style(|_| container::background(LINE)).into()
}

/// A horizontal line of the given height and color.
pub fn stripe<'a, Message: 'a>(height: f32, color: Color) -> Element<'a, Message> {
    container(space())
        .width(Length::Fill)
        .height(height)
        .style(move |_| container::background(color))
        .into()
}

/// The outline of a panel, in the window's own color.
pub fn outline(_: &Theme) -> container::Style {
    container::Style { border: Border { color: LINE, width: 1.0, radius: PANE_RADIUS.into() }, ..container::Style::default() }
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
    use super::*;

    /// WCAG contrast between two colors, 1 to 21.
    fn contrast(a: Color, b: Color) -> f32 {
        let channel = |value: f32| if value <= 0.03928 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) };
        let luminance = |color: Color| 0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b);
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_on_every_surface() {
        for (name, color) in [("bright", BRIGHT), ("text", TEXT), ("muted", MUTED), ("faint", FAINT), ("accent", ACCENT), ("error", ERROR), ("yellow", YELLOW)] {
            for (under, surface) in [("window", WINDOW), ("base", BASE), ("hover", HOVER), ("selected", SELECTED)] {
                assert!(contrast(color, surface) >= 4.0, "{name} on {under}: {}", contrast(color, surface));
            }
        }
        for (name, color, surface) in [("muted on raised", MUTED, RAISED), ("waiting", MUTED, WAITING_SOFT), ("primary", ON_ACCENT, ACCENT), ("faint", FAINT, BASE), ("faint", FAINT, WINDOW)] {
            assert!(contrast(color, surface) >= 4.5, "{name}: {}", contrast(color, surface));
        }
    }

    #[test]
    fn dialogs_cast_no_shadow() {
        // A shadow piles up on every partial redraw of the CPU renderer and hides the dialog.
        let style = dialog(&theme());
        assert_eq!(style.shadow.color.a, 0.0);
    }
}
