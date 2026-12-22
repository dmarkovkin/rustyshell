//! Small line icons, drawn so they stay sharp at any size.
//!
//! They are one set: each is drawn on the same grid with a line of the same weight on screen,
//! whatever its size, and those inside a row of text share one size.

use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::widget::{Id, button, canvas as draw, container, text, tooltip};
use iced::{Color, Element, Point, Radians, Rectangle, Renderer, Size, Theme};

use super::Message;
use super::style::{self, ACCENT, DIM, MUTED, PANEL, SMALL_TEXT_SIZE, SURFACE, TEXT};

/// The grid icons are drawn on, and the size of those in a toolbar.
const SIZE: f32 = 16.0;
/// The size of an icon in a row of text.
pub const SMALL: f32 = 13.0;
/// The weight of a line, on screen.
const LINE_WIDTH: f32 = 1.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Search,
    Refresh,
    Close,
    Pull,
    Push,
    Commit,
    Key,
    Branch,
    Plus,
    /// Shows or hides the side panel.
    Panel,
    /// Environment variables.
    Sliders,
    /// Removes an entry of a list.
    Minus,
    /// Changes an entry.
    Pencil,
    /// A shell or a command for it.
    Prompt,
    /// How the window looks.
    Contrast,
    /// Claude Code.
    Spark,
    /// Asks whether to go on with what was pressed.
    Question,
    Previous,
    Next,
    /// An open branch of the tree, or a list that opens.
    Down,
    Check,
    /// The isolation level.
    Shield,
    Gear,
    /// Joins terminals into a link channel.
    Link,
    /// Keeps the computer awake.
    Cup,
    /// Opens a file in another program.
    External,
    /// Opens a folder in the file manager.
    Folder,
    /// Opens a folder in an editor.
    Code,
    /// The window's buttons, drawn when the application draws its own frame.
    Minimize,
    Maximize,
    /// Brings a maximized window back to its size.
    Restore,
}

struct Drawing {
    icon: Icon,
    color: Color,
}

fn line(builder: &mut canvas::path::Builder, from: (f32, f32), to: (f32, f32)) {
    builder.move_to(Point::new(from.0, from.1));
    builder.line_to(Point::new(to.0, to.1));
}

/// The shapes of an icon on a 16 by 16 grid.
fn shape(icon: Icon) -> Path {
    Path::new(|builder| match icon {
        Icon::Search => {
            builder.circle(Point::new(6.8, 6.8), 4.6);
            line(builder, (10.3, 10.3), (14.2, 14.2));
        }
        Icon::Refresh => {
            builder.arc(canvas::path::Arc {
                center: Point::new(8.0, 8.0),
                radius: 5.4,
                start_angle: Radians(-1.2),
                end_angle: Radians(4.4),
            });
            line(builder, (10.3, 1.4), (10.6, 3.2));
            line(builder, (10.6, 3.2), (8.7, 3.9));
        }
        Icon::Close => {
            line(builder, (4.0, 4.0), (12.0, 12.0));
            line(builder, (12.0, 4.0), (4.0, 12.0));
        }
        Icon::Pull => {
            line(builder, (8.0, 2.0), (8.0, 11.0));
            line(builder, (4.5, 7.5), (8.0, 11.0));
            line(builder, (8.0, 11.0), (11.5, 7.5));
            line(builder, (3.0, 14.0), (13.0, 14.0));
        }
        Icon::Push => {
            line(builder, (8.0, 12.0), (8.0, 3.0));
            line(builder, (4.5, 6.5), (8.0, 3.0));
            line(builder, (8.0, 3.0), (11.5, 6.5));
            line(builder, (3.0, 14.0), (13.0, 14.0));
        }
        Icon::Commit => {
            builder.circle(Point::new(8.0, 8.0), 3.0);
            line(builder, (1.0, 8.0), (5.0, 8.0));
            line(builder, (11.0, 8.0), (15.0, 8.0));
        }
        Icon::Key => {
            builder.circle(Point::new(5.0, 8.0), 3.0);
            line(builder, (8.0, 8.0), (15.0, 8.0));
            line(builder, (12.5, 8.0), (12.5, 11.0));
            line(builder, (14.5, 8.0), (14.5, 10.0));
        }
        Icon::Branch => {
            builder.circle(Point::new(4.5, 3.5), 1.7);
            builder.circle(Point::new(4.5, 12.5), 1.7);
            builder.circle(Point::new(11.5, 5.0), 1.7);
            line(builder, (4.5, 5.2), (4.5, 10.8));
            line(builder, (11.5, 6.7), (5.6, 11.2));
        }
        Icon::Plus => {
            line(builder, (8.0, 3.0), (8.0, 13.0));
            line(builder, (3.0, 8.0), (13.0, 8.0));
        }
        Icon::Panel => {
            builder.rectangle(Point::new(2.0, 3.0), iced::Size::new(12.0, 10.0));
            line(builder, (9.5, 3.0), (9.5, 13.0));
        }
        Icon::Sliders => {
            line(builder, (2.5, 5.0), (13.5, 5.0));
            line(builder, (2.5, 11.0), (13.5, 11.0));
            builder.circle(Point::new(10.0, 5.0), 1.8);
            builder.circle(Point::new(6.0, 11.0), 1.8);
        }
        Icon::Pencil => {
            builder.move_to(Point::new(3.0, 13.0));
            builder.line_to(Point::new(3.6, 10.2));
            builder.line_to(Point::new(10.9, 2.9));
            builder.line_to(Point::new(13.1, 5.1));
            builder.line_to(Point::new(5.8, 12.4));
            builder.close();
            line(builder, (9.2, 4.6), (11.4, 6.8));
        }
        Icon::Prompt => {
            line(builder, (3.0, 4.5), (6.5, 8.0));
            line(builder, (6.5, 8.0), (3.0, 11.5));
            line(builder, (8.5, 12.0), (13.0, 12.0));
        }
        Icon::Contrast => {
            builder.circle(Point::new(8.0, 8.0), 5.6);
            line(builder, (8.0, 2.4), (8.0, 13.6));
            for (y, x) in [(4.6, 12.4), (7.0, 13.5), (9.4, 13.4), (11.8, 12.0)] {
                line(builder, (8.0, y), (x, y));
            }
        }
        Icon::Spark => {
            for step in 0..4 {
                let (sin, cos) = (step as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                line(builder, (8.0 - 5.6 * cos, 8.0 - 5.6 * sin), (8.0 + 5.6 * cos, 8.0 + 5.6 * sin));
            }
        }
        Icon::Minus => line(builder, (4.0, 8.0), (12.0, 8.0)),
        Icon::Question => {
            builder.arc(canvas::path::Arc {
                center: Point::new(8.0, 6.0),
                radius: 2.7,
                start_angle: Radians(-std::f32::consts::PI),
                end_angle: Radians(0.9),
            });
            builder.line_to(Point::new(8.0, 9.8));
            builder.line_to(Point::new(8.0, 10.6));
            line(builder, (8.0, 13.2), (8.0, 13.3));
        }
        Icon::Previous => {
            line(builder, (10.0, 4.0), (6.0, 8.0));
            line(builder, (6.0, 8.0), (10.0, 12.0));
        }
        Icon::Next => {
            line(builder, (6.0, 4.0), (10.0, 8.0));
            line(builder, (10.0, 8.0), (6.0, 12.0));
        }
        Icon::Down => {
            line(builder, (4.0, 6.0), (8.0, 10.0));
            line(builder, (8.0, 10.0), (12.0, 6.0));
        }
        Icon::Check => {
            line(builder, (3.0, 8.5), (6.5, 12.0));
            line(builder, (6.5, 12.0), (13.0, 4.5));
        }
        Icon::External => {
            line(builder, (13.0, 9.0), (13.0, 13.5));
            line(builder, (13.0, 13.5), (2.5, 13.5));
            line(builder, (2.5, 13.5), (2.5, 3.0));
            line(builder, (2.5, 3.0), (7.0, 3.0));
            line(builder, (7.5, 8.5), (13.5, 2.5));
            line(builder, (9.5, 2.5), (13.5, 2.5));
            line(builder, (13.5, 2.5), (13.5, 6.5));
        }
        Icon::Folder => {
            line(builder, (2.0, 4.0), (6.0, 4.0));
            line(builder, (6.0, 4.0), (7.5, 5.5));
            line(builder, (7.5, 5.5), (14.0, 5.5));
            line(builder, (14.0, 5.5), (14.0, 13.0));
            line(builder, (14.0, 13.0), (2.0, 13.0));
            line(builder, (2.0, 13.0), (2.0, 4.0));
            line(builder, (2.0, 7.5), (14.0, 7.5));
        }
        Icon::Code => {
            line(builder, (5.5, 4.5), (2.0, 8.0));
            line(builder, (2.0, 8.0), (5.5, 11.5));
            line(builder, (10.5, 4.5), (14.0, 8.0));
            line(builder, (14.0, 8.0), (10.5, 11.5));
            line(builder, (9.0, 3.0), (7.0, 13.0));
        }
        Icon::Cup => {
            builder.rounded_rectangle(Point::new(2.5, 6.0), iced::Size::new(8.5, 7.5), 2.0.into());
            builder.arc(canvas::path::Arc { center: Point::new(11.5, 9.5), radius: 2.0, start_angle: Radians(-1.6), end_angle: Radians(1.6) });
            line(builder, (5.0, 2.0), (5.0, 4.0));
            line(builder, (8.5, 2.0), (8.5, 4.0));
        }
        Icon::Link => {
            builder.rounded_rectangle(Point::new(1.5, 5.5), iced::Size::new(7.5, 5.0), 2.5.into());
            builder.rounded_rectangle(Point::new(7.0, 5.5), iced::Size::new(7.5, 5.0), 2.5.into());
        }
        Icon::Gear => {
            builder.circle(Point::new(8.0, 8.0), 2.3);
            for step in 0..8 {
                let angle = step as f32 * std::f32::consts::FRAC_PI_4;
                let (sin, cos) = angle.sin_cos();
                line(builder, (8.0 + 4.6 * cos, 8.0 + 4.6 * sin), (8.0 + 6.4 * cos, 8.0 + 6.4 * sin));
            }
            builder.circle(Point::new(8.0, 8.0), 4.6);
        }
        Icon::Minimize => line(builder, (3.5, 8.5), (12.5, 8.5)),
        Icon::Maximize => builder.rectangle(Point::new(3.5, 3.5), iced::Size::new(9.0, 9.0)),
        Icon::Restore => {
            builder.rectangle(Point::new(3.0, 5.5), iced::Size::new(7.5, 7.5));
            line(builder, (5.5, 5.5), (5.5, 3.0));
            line(builder, (5.5, 3.0), (13.0, 3.0));
            line(builder, (13.0, 3.0), (13.0, 10.5));
            line(builder, (13.0, 10.5), (10.5, 10.5));
        }
        Icon::Shield => {
            builder.move_to(Point::new(8.0, 1.8));
            builder.line_to(Point::new(13.0, 3.8));
            builder.line_to(Point::new(13.0, 8.0));
            builder.quadratic_curve_to(Point::new(12.5, 12.5), Point::new(8.0, 14.4));
            builder.quadratic_curve_to(Point::new(3.5, 12.5), Point::new(3.0, 8.0));
            builder.line_to(Point::new(3.0, 3.8));
            builder.close();
        }
    })
}

/// What an icon's picture depends on: the icon, its color and its size in bits.
type Drawn = (Icon, [u8; 4], u32, u32);

thread_local! {
    /// Each icon's picture, drawn once. The renderer takes a shape that was drawn anew for
    /// changed, even when it looks the same, and redraws all that lies around it: with icons
    /// drawn for every frame, the sidebar and the bars were filled again whenever a terminal
    /// printed a line.
    static DRAWN: std::cell::RefCell<std::collections::HashMap<Drawn, canvas::Cache>> = std::cell::RefCell::default();
}

impl canvas::Program<Message> for Drawing {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        vec![picture(self.icon, bounds.size(), self.color, renderer)]
    }
}

/// An icon's picture, for a widget that draws itself.
pub fn picture(icon: Icon, size: Size, color: Color, renderer: &Renderer) -> Geometry {
    let key = (icon, color.into_rgba8(), size.width.to_bits(), size.height.to_bits());
    DRAWN.with_borrow_mut(|drawn| {
        drawn.entry(key).or_default().draw(renderer, size, |frame: &mut Frame| {
            let scale = size.width.min(size.height) / SIZE;
            frame.scale(scale);
            let stroke = Stroke::default()
                .with_color(color)
                .with_width(LINE_WIDTH / scale)
                .with_line_cap(LineCap::Round)
                .with_line_join(LineJoin::Round);
            frame.stroke(&shape(icon), stroke);
        })
    })
}

/// An icon at the given size and color.
pub fn icon<'a>(icon: Icon, size: f32, color: impl Into<Color>) -> Element<'a, Message> {
    draw(Drawing { icon, color: color.into() }).width(size).height(size).into()
}

/// A square button with an icon. Without a message it is shown dimmed.
pub fn icon_button<'a>(kind: Icon, message: Option<Message>) -> Element<'a, Message> {
    let color = if message.is_some() { MUTED } else { DIM };
    button(icon(kind, SIZE, color)).padding(6).style(style::plain).on_press_maybe(message).into()
}

/// A small button in a row, such as the one that closes a tab.
pub fn row_button<'a>(kind: Icon, color: impl Into<Color>, message: Message) -> Element<'a, Message> {
    button(icon(kind, SMALL, color)).padding(5).style(style::plain).on_press(message).into()
}

/// A small button in a row that names itself on hover, as those of a toolbar do.
pub fn row_tool<'a>(kind: Icon, hint: &'a str, color: impl Into<Color>, message: Message) -> Element<'a, Message> {
    let control = row_button(kind, color, message);
    container(tooltip(control, tip(text(hint)), tooltip::Position::Bottom).gap(4)).id(tool_id(hint)).into()
}

/// An icon button with a word, for actions that a picture alone would not explain.
pub fn labeled_button<'a>(kind: Icon, label: &'a str, message: Option<Message>) -> Element<'a, Message> {
    let color = if message.is_some() { MUTED } else { DIM };
    let content = iced::widget::row![icon(kind, SMALL, color), iced::widget::text(label).size(12).color(color)]
        .spacing(6)
        .align_y(iced::Alignment::Center);
    button(content).padding([5, 8]).style(style::plain).on_press_maybe(message).into()
}

/// Finds a toolbar button, which has no text to find it by, through its hint.
pub fn tool_id(hint: &str) -> Id {
    Id::from(format!("tool:{hint}"))
}

/// A toolbar button: an icon that names itself on hover. `on` marks a panel that is open.
pub fn tool<'a>(kind: Icon, hint: &'a str, message: Message, on: bool) -> Element<'a, Message> {
    let id = tool_id(hint);
    tool_with(kind, text(hint), id, message, on)
}

/// A toolbar button whose hint is made as the panel is drawn.
pub fn tool_owned<'a>(kind: Icon, hint: String, message: Message, on: bool) -> Element<'a, Message> {
    let id = tool_id(&hint);
    tool_with(kind, text(hint), id, message, on)
}

/// The box a hint shows in.
pub fn tip<'a>(hint: iced::widget::Text<'a>) -> Element<'a, Message> {
    container(hint.size(SMALL_TEXT_SIZE).color(TEXT)).padding([4, 8]).style(style::card(PANEL, SURFACE)).into()
}

fn tool_with<'a>(kind: Icon, hint: iced::widget::Text<'a>, id: Id, message: Message, on: bool) -> Element<'a, Message> {
    let control = button(icon(kind, SIZE, if on { ACCENT } else { MUTED })).padding(6).style(style::toggle(on)).on_press(message);
    container(tooltip(control, tip(hint), tooltip::Position::Bottom).gap(4)).id(id).into()
}
