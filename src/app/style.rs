//! Colors and small building blocks shared by the panels: graphite, One Dark or light surfaces
//! with one blue accent.

use iced::theme::Palette;
use iced::overlay::menu;
use iced::widget::{button, container, pick_list, scrollable, space, text_input};
use iced::border::Radius;
use iced::{Background, Border, Color, Element, Length, Theme};

use crate::look::{self, Shade};
use crate::sandbox::Isolation;

/// Behind everything: the sidebar lies directly on it, and the card with the terminal stands out.
pub const WINDOW: Shade = Shade::new(0x15171b, 0x1b1e23, 0xe9ebef);
/// Inputs, hints and lists set into a card or a dialog.
pub const PANEL: Shade = WINDOW;
/// Terminals, the file panel and dialogs.
pub const BASE: Shade = look::GROUND;
/// Pressed controls and the outline of what floats.
pub const SURFACE: Shade = Shade::new(0x3c424d, 0x4a5160, 0xc6ccd5);
/// Buttons that show their shape at rest, such as the branch in the top bar.
pub const RAISED: Shade = Shade::new(0x2a2e35, 0x353b45, 0xe8ebf0);
/// The chosen one of a few, on [`PANEL`].
const CHOSEN: Shade = Shade::new(0x2a2e35, 0x353b45, 0xffffff);
pub const HOVER: Shade = Shade::new(0x22252b, 0x2d323b, 0xe1e4ea);
pub const SELECTED: Shade = Shade::new(0x2a2f38, 0x333a45, 0xd9dfe8);
/// Dividers and the outlines of controls.
pub const LINE: Shade = Shade::new(0x2c3038, 0x373d48, 0xd3d7de);
pub const BRIGHT: Shade = Shade::new(0xeceef2, 0xe6e9ef, 0x16191e);
pub const TEXT: Shade = look::INK;
pub const MUTED: Shade = Shade::new(0x9da4b0, 0xa3aab6, 0x535b67);
/// The quietest text that is still easy to read, for what is rarely looked at.
pub const FAINT: Shade = Shade::new(0x888f9c, 0x969dab, 0x5f6773);
/// Icons and marks that only need to be made out, and controls that cannot be used now.
pub const DIM: Shade = Shade::new(0x6d7480, 0x767e8c, 0x858d99);
pub const ACCENT: Shade = Shade::new(0x7ab4f5, 0x74b9f3, 0x1f5fbf);
/// Behind accent text.
pub const ACCENT_SOFT: Shade = Shade::new(0x22344a, 0x2b4056, 0xdbe7f8);
/// Text on the accent.
pub const ON_ACCENT: Shade = Shade::new(0x0e1a28, 0x10202f, 0xffffff);
pub const ERROR: Shade = Shade::new(0xf08a90, 0xef8189, 0xb3303a);
pub const GREEN: Shade = Shade::new(0x8fcf86, 0x9fcb80, 0x2b722e);
pub const YELLOW: Shade = Shade::new(0xe8c37a, 0xe9c884, 0x855800);
pub const CYAN: Shade = Shade::new(0x6fc7d1, 0x6bc6d2, 0x0b6d7a);
pub const PURPLE: Shade = Shade::new(0xcf97e6, 0xd08ee4, 0x8338a3);
pub const ORANGE: Shade = Shade::new(0xe0a878, 0xdba878, 0x9a5200);
pub const BRANCH: Shade = ACCENT;
pub const CHANGED: Shade = YELLOW;
/// A terminal that waits for the user, the one state that asks for a look.
pub const WAITING: Shade = Shade::new(0xf2b04c, 0xf2b04c, 0xc96f00);
/// Behind the notice of a waiting terminal.
pub const WAITING_SOFT: Shade = Shade::new(0x33291a, 0x3b3123, 0xfbe9cd);
/// The sign inside the mark of a waiting terminal.
pub const ON_WAITING: Shade = Shade::new(0x241804, 0x241804, 0xffffff);
/// The window's close button under the cursor.
const CLOSE_HOVER: Shade = Shade::new(0xa03a40, 0xa03a40, 0xc42b35);
/// The filled button that ends something, under the cursor.
const ERROR_HOVER: Shade = Shade::new(0xf5a4a8, 0xf4a0a7, 0xc43e46);
/// The filled button under the cursor.
const ACCENT_SOFT_HOVER: Shade = Shade::new(0x2c4460, 0x37516b, 0xc7daf4);
const ACCENT_HOVER: Shade = Shade::new(0x94c3f8, 0x8fc8f7, 0x2f6fd0);
/// The notice of a waiting terminal under the cursor.
const WAITING_HOVER: Shade = Shade::new(0x40331f, 0x483c2a, 0xf7ddb3);
/// A workspace in a sandbox.
pub const LEVEL_SANDBOX: Shade = GREEN;
/// A workspace without the network.
pub const LEVEL_OFFLINE: Shade = ERROR;
/// A workspace without a sandbox: nothing guards it, so its mark is quiet.
pub const LEVEL_FULL: Shade = DIM;
pub const TEXT_SIZE: f32 = 13.0;
pub const SMALL_TEXT_SIZE: f32 = 12.0;

/// The round mark of a link group's color.
const DOT_SIZE: f32 = 8.0;
pub const CONTROL_RADIUS: f32 = 6.0;
pub const PANE_RADIUS: f32 = 10.0;
pub const DIALOG_RADIUS: f32 = 12.0;

/// The theme for what the widgets draw themselves, such as scrollbars and checkboxes.
pub fn theme() -> Theme {
    let palette = Palette {
        background: BASE.color(),
        text: TEXT.color(),
        primary: ACCENT.color(),
        success: GREEN.color(),
        warning: YELLOW.color(),
        danger: ERROR.color(),
    };
    Theme::custom("rustyshell".to_owned(), palette)
}

/// Marks what a terminal can reach: only a sandbox shows a color, so a full-access one has none.
pub fn isolation_color(level: Isolation) -> Shade {
    match level {
        Isolation::Full => LEVEL_FULL,
        Isolation::Sandbox => LEVEL_SANDBOX,
        Isolation::Offline => LEVEL_OFFLINE,
    }
}

/// The color of a workspace's level. A remote shell is a kind of its own.
pub fn level_color(level: Isolation, remote: bool) -> Shade {
    if remote { CYAN } else { isolation_color(level) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Idle,
    /// Done, with output the user has not looked at: it came while the terminal was hidden.
    Unseen,
    Busy,
    /// A program there waits for the user's answer.
    Waiting,
}

pub fn flat(background: impl Into<Color>, color: impl Into<Color>) -> button::Style {
    button::Style {
        background: Some(Background::Color(background.into())),
        text_color: color.into(),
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
        button::Status::Hovered | button::Status::Pressed => flat(CLOSE_HOVER, Color::WHITE),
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

/// One of two such buttons that touch, rounded only where they do not.
pub fn raised_part(radius: Radius) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let style = raised(theme, status);
        button::Style { border: Border { radius, ..style.border }, ..style }
    }
}

/// One of two such buttons that stand out a little from the others beside them.
pub fn soft_part(radius: Radius) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let style = flat(if hovered { ACCENT_SOFT_HOVER } else { ACCENT_SOFT }, BRIGHT);
        button::Style { border: Border { radius, ..style.border }, ..style }
    }
}

/// The one button of a panel that finishes the work there.
pub fn primary(_: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Hovered | button::Status::Pressed => flat(ACCENT_HOVER, ON_ACCENT),
        _ => flat(ACCENT, ON_ACCENT),
    }
}

/// The same where it ends or opens up something.
pub fn danger(_: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Hovered | button::Status::Pressed => flat(ERROR_HOVER, ON_ACCENT),
        _ => flat(ERROR, ON_ACCENT),
    }
}

/// The notice of a terminal that waits for the user.
pub fn waiting(_: &Theme, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let style = flat(if hovered { WAITING_HOVER } else { WAITING_SOFT }, BRIGHT);
    button::Style { border: Border { radius: PANE_RADIUS.into(), ..Border::default() }, ..style }
}

/// One choice among a few, with the current one filled in.
pub fn choice(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| match (chosen, status) {
        (true, _) => flat(CHOSEN, BRIGHT),
        (false, button::Status::Hovered) => flat(HOVER, BRIGHT),
        (false, _) => flat(Color::TRANSPARENT, MUTED),
    }
}

/// The ground a few choices lie on, which the chosen one stands out from.
pub fn segments<'a, Message: 'a>(choices: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(choices).padding(2).style(card(PANEL, LINE)).into()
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
pub fn card(background: impl Into<Color>, border: impl Into<Color>) -> impl Fn(&Theme) -> container::Style {
    let (background, border) = (background.into(), border.into());
    move |_| container::Style {
        background: Some(Background::Color(background)),
        border: Border { color: border, width: 1.0, radius: CONTROL_RADIUS.into() },
        ..container::Style::default()
    }
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: PANEL.into(),
        border: Border { color: if focused { ACCENT } else { LINE }.into(), width: 1.0, radius: CONTROL_RADIUS.into() },
        icon: MUTED.into(),
        placeholder: FAINT.into(),
        value: BRIGHT.into(),
        selection: ACCENT_SOFT.into(),
    }
}

/// A field that opens a list to choose from.
pub fn dropdown(_: &Theme, status: pick_list::Status) -> pick_list::Style {
    let resting = matches!(status, pick_list::Status::Active);
    pick_list::Style {
        text_color: TEXT.into(),
        placeholder_color: FAINT.into(),
        handle_color: MUTED.into(),
        background: PANEL.into(),
        border: Border { color: if resting { LINE } else { SURFACE }.into(), width: 1.0, radius: CONTROL_RADIUS.into() },
    }
}

pub fn dropdown_menu(_: &Theme) -> menu::Style {
    menu::Style {
        background: BASE.into(),
        border: Border { color: SURFACE.into(), width: 1.0, radius: CONTROL_RADIUS.into() },
        text_color: TEXT.into(),
        selected_text_color: BRIGHT.into(),
        selected_background: SELECTED.into(),
        shadow: iced::Shadow::default(),
    }
}

/// A picture with its name below, of which only the name changes.
pub fn tile(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let quiet = !chosen && matches!(status, button::Status::Active);
        flat(Color::TRANSPARENT, if quiet { MUTED } else { BRIGHT })
    }
}

/// A round mark in `color`, such as a linked terminal's.
pub fn dot<'a, Message: 'a>(color: impl Into<Color>) -> Element<'a, Message> {
    let color = color.into();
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
        style.vertical_rail.scroller.background = SURFACE.into();
        style
    })
}

/// A short upright line between groups of buttons.
pub fn separator<'a, Message: 'a>() -> Element<'a, Message> {
    container(space()).width(1).height(18).style(|_| container::background(LINE.color())).into()
}

/// A horizontal line of the given height and color.
pub fn stripe<'a, Message: 'a>(height: f32, color: impl Into<Color>) -> Element<'a, Message> {
    let color = color.into();
    container(space())
        .width(Length::Fill)
        .height(height)
        .style(move |_| container::background(color))
        .into()
}

/// The outline of a panel, in the window's own color.
pub fn outline(_: &Theme) -> container::Style {
    container::Style { border: Border { color: LINE.into(), width: 1.0, radius: PANE_RADIUS.into() }, ..container::Style::default() }
}

/// A floating window.
pub fn dialog(_: &Theme) -> container::Style {
    container::Style {
        background: Some(BASE.into()),
        border: Border { color: SURFACE.into(), width: 1.0, radius: DIALOG_RADIUS.into() },
        // No shadow: the CPU renderer draws shadows without clipping to the damaged area, so
        // every partial redraw darkens it further until it hides the window.
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::{LOOKS, contrast};

    #[test]
    fn text_is_readable_on_every_surface() {
        for look in LOOKS {
            let check = |name: &str, color: Shade, surface: Shade, least: f32| {
                let found = contrast(color.rgb_in(look), surface.rgb_in(look));
                assert!(found >= least, "{look:?}, {name}: {found}");
            };
            let texts = [("bright", BRIGHT), ("text", TEXT), ("muted", MUTED), ("faint", FAINT), ("accent", ACCENT), ("error", ERROR), ("yellow", YELLOW)];
            for (name, color) in texts {
                for (under, surface) in [("window", WINDOW), ("base", BASE), ("hover", HOVER), ("selected", SELECTED)] {
                    check(&format!("{name} on {under}"), color, surface, 4.0);
                }
            }
            check("muted on raised", MUTED, RAISED, 4.5);
            check("muted on the notice", MUTED, WAITING_SOFT, 4.5);
            check("the filled button", ON_ACCENT, ACCENT, 4.5);
            check("the filled button that ends something", ON_ACCENT, ERROR, 4.5);
            check("accent on its soft twin", ACCENT, ACCENT_SOFT, 4.5);
            check("faint on base", FAINT, BASE, 4.5);
            check("faint on window", FAINT, WINDOW, 4.5);
        }
    }

    #[test]
    fn dialogs_cast_no_shadow() {
        // A shadow piles up on every partial redraw of the CPU renderer and hides the dialog.
        let style = dialog(&theme());
        assert_eq!(style.shadow.color.a, 0.0);
    }
}
