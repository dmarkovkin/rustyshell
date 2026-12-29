//! Small line icons, drawn so they stay sharp at any size.
//!
//! They are one set: outlines on the same grid, with round ends and corners and a line of the
//! same weight on screen, whatever their size. Those inside a row of text share one size.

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
    Colors,
    /// Claude Code.
    Spark,
    /// Asks whether to go on with what was pressed.
    Question,
    Previous,
    Next,
    /// An open branch of the tree, or a list that opens.
    Down,
    Up,
    Check,
    /// The isolation level.
    Shield,
    /// A program with the shield Windows marks an administrator's rights with.
    Admin,
    /// That shield alone.
    AdminShield,
    Gear,
    /// Joins terminals into a link channel.
    Link,
    /// Forwarded ports.
    Ports,
    /// Connects to a server.
    Plug,
    /// Ends the connection.
    Unplug,
    /// Keeps the computer awake.
    Cup,
    /// Opens a file in another program.
    External,
    /// Opens a folder in the file manager.
    Folder,
    File,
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

type Builder = canvas::path::Builder;

/// The radius of a corner, where a shape has one.
const CORNER: f32 = 1.6;

fn at((x, y): (f32, f32)) -> Point {
    Point::new(x, y)
}

fn line(builder: &mut Builder, points: &[(f32, f32)]) {
    builder.move_to(at(points[0]));
    for point in &points[1..] {
        builder.line_to(at(*point));
    }
}

/// A line whose corners are round. It ends where it begins when `closed`.
fn round(builder: &mut Builder, points: &[(f32, f32)], closed: bool) {
    let count = points.len();
    if closed {
        // From the middle of a side, so the first corner is round too.
        let ((ax, ay), (bx, by)) = (points[count - 1], points[0]);
        builder.move_to(Point::new((ax + bx) / 2.0, (ay + by) / 2.0));
        for index in 0..count {
            builder.arc_to(at(points[index]), at(points[(index + 1) % count]), CORNER);
        }
        builder.close();
    } else {
        builder.move_to(at(points[0]));
        for pair in points[1..].windows(2) {
            builder.arc_to(at(pair[0]), at(pair[1]), CORNER);
        }
        builder.line_to(at(points[count - 1]));
    }
}

fn circle(builder: &mut Builder, center: (f32, f32), radius: f32) {
    builder.circle(at(center), radius);
}

fn arc(builder: &mut Builder, center: (f32, f32), radius: f32, from: f32, to: f32) {
    builder.arc(canvas::path::Arc { center: at(center), radius, start_angle: Radians(from), end_angle: Radians(to) });
}

/// A wheel with six teeth, as one outline.
fn cog(builder: &mut Builder) {
    const TIP: (f32, f32) = (6.4, 0.23);
    const ROOT: (f32, f32) = (4.7, 0.36);
    let points: Vec<(f32, f32)> = (0..6)
        .flat_map(|tooth| {
            let middle = (tooth as f32 + 0.5) * std::f32::consts::FRAC_PI_3;
            [(ROOT.0, -ROOT.1), (TIP.0, -TIP.1), TIP, ROOT].map(|(radius, turn)| {
                let (sin, cos) = (middle + turn).sin_cos();
                (8.0 + radius * cos, 8.0 + radius * sin)
            })
        })
        .collect();
    line(builder, &points);
    builder.close();
}

/// The shapes of an icon on a 16 by 16 grid. All are outlines, with round ends and corners, and
/// keep two units clear at the edges.
fn shape(icon: Icon) -> Path {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};
    Path::new(|b| match icon {
        Icon::Search => {
            circle(b, (7.0, 7.0), 4.6);
            line(b, &[(10.4, 10.4), (13.7, 13.7)]);
        }
        Icon::Refresh => {
            arc(b, (8.0, 8.0), 5.6, 0.0, TAU - FRAC_PI_4);
            b.line_to(Point::new(13.6, 5.7));
            line(b, &[(13.6, 2.4), (13.6, 5.7), (10.3, 5.7)]);
        }
        Icon::Close => {
            line(b, &[(4.0, 4.0), (12.0, 12.0)]);
            line(b, &[(12.0, 4.0), (4.0, 12.0)]);
        }
        Icon::Pull => {
            line(b, &[(8.0, 2.4), (8.0, 10.4)]);
            line(b, &[(4.6, 7.0), (8.0, 10.4), (11.4, 7.0)]);
            line(b, &[(2.9, 13.6), (13.1, 13.6)]);
        }
        Icon::Push => {
            line(b, &[(8.0, 10.4), (8.0, 2.4)]);
            line(b, &[(4.6, 5.8), (8.0, 2.4), (11.4, 5.8)]);
            line(b, &[(2.9, 13.6), (13.1, 13.6)]);
        }
        Icon::Commit => {
            circle(b, (8.0, 8.0), 2.7);
            line(b, &[(1.9, 8.0), (5.3, 8.0)]);
            line(b, &[(10.7, 8.0), (14.1, 8.0)]);
        }
        Icon::Key => {
            circle(b, (5.2, 10.8), 2.9);
            line(b, &[(7.3, 8.7), (13.4, 2.6)]);
            line(b, &[(10.7, 5.3), (12.9, 7.5)]);
        }
        Icon::Branch => {
            line(b, &[(4.2, 2.3), (4.2, 10.0)]);
            circle(b, (4.2, 11.9), 1.9);
            circle(b, (11.8, 4.2), 1.9);
            b.move_to(Point::new(11.8, 6.1));
            b.bezier_curve_to(Point::new(11.8, 9.3), Point::new(9.3, 11.9), Point::new(6.1, 11.9));
        }
        Icon::Plus => {
            line(b, &[(8.0, 3.2), (8.0, 12.8)]);
            line(b, &[(3.2, 8.0), (12.8, 8.0)]);
        }
        Icon::Minus => line(b, &[(3.2, 8.0), (12.8, 8.0)]),
        Icon::Panel => {
            round(b, &[(2.2, 2.8), (13.8, 2.8), (13.8, 13.2), (2.2, 13.2)], true);
            line(b, &[(9.8, 2.8), (9.8, 13.2)]);
        }
        Icon::Sliders => {
            circle(b, (10.2, 4.9), 1.9);
            line(b, &[(2.4, 4.9), (8.3, 4.9)]);
            line(b, &[(12.1, 4.9), (13.6, 4.9)]);
            circle(b, (5.8, 11.1), 1.9);
            line(b, &[(2.4, 11.1), (3.9, 11.1)]);
            line(b, &[(7.7, 11.1), (13.6, 11.1)]);
        }
        Icon::Pencil => {
            line(b, &[(2.6, 13.4), (3.4, 10.2), (10.9, 2.7), (13.3, 5.1), (5.8, 12.6)]);
            b.close();
            line(b, &[(9.0, 4.6), (11.4, 7.0)]);
        }
        Icon::Prompt => {
            line(b, &[(3.0, 4.2), (6.8, 8.0), (3.0, 11.8)]);
            line(b, &[(8.6, 12.2), (13.2, 12.2)]);
        }
        Icon::Colors => {
            // A palette: round, with the bite for the thumb at the lower right.
            b.move_to(Point::new(8.0, 2.2));
            b.bezier_curve_to(Point::new(4.8, 2.2), Point::new(2.2, 4.8), Point::new(2.2, 8.0));
            b.bezier_curve_to(Point::new(2.2, 11.2), Point::new(4.8, 13.8), Point::new(8.0, 13.8));
            b.bezier_curve_to(Point::new(9.3, 13.8), Point::new(9.7, 12.7), Point::new(9.3, 11.9));
            b.bezier_curve_to(Point::new(8.8, 10.8), Point::new(9.5, 9.8), Point::new(10.7, 9.8));
            b.line_to(Point::new(11.8, 9.8));
            b.bezier_curve_to(Point::new(13.0, 9.8), Point::new(13.8, 8.9), Point::new(13.8, 7.7));
            b.bezier_curve_to(Point::new(13.8, 4.6), Point::new(11.2, 2.2), Point::new(8.0, 2.2));
            b.close();
            for (x, y) in [(5.1, 8.3), (6.5, 5.3), (9.8, 5.3)] {
                line(b, &[(x, y), (x + 0.05, y)]);
            }
        }
        Icon::Spark => {
            for step in 0..4 {
                let (sin, cos) = (step as f32 * FRAC_PI_4).sin_cos();
                line(b, &[(8.0 - 5.6 * cos, 8.0 - 5.6 * sin), (8.0 + 5.6 * cos, 8.0 + 5.6 * sin)]);
            }
        }
        Icon::Question => {
            arc(b, (8.0, 5.9), 2.9, -PI, 0.9);
            b.line_to(Point::new(8.0, 9.9));
            line(b, &[(8.0, 13.2), (8.05, 13.2)]);
        }
        Icon::Previous => line(b, &[(10.0, 4.0), (6.0, 8.0), (10.0, 12.0)]),
        Icon::Next => line(b, &[(6.0, 4.0), (10.0, 8.0), (6.0, 12.0)]),
        Icon::Down => line(b, &[(4.0, 6.0), (8.0, 10.0), (12.0, 6.0)]),
        Icon::Up => line(b, &[(4.0, 10.0), (8.0, 6.0), (12.0, 10.0)]),
        Icon::Check => line(b, &[(3.0, 8.6), (6.4, 12.0), (13.0, 4.6)]),
        Icon::External => {
            round(b, &[(7.0, 3.6), (2.6, 3.6), (2.6, 13.4), (12.4, 13.4), (12.4, 9.0)], false);
            line(b, &[(7.4, 8.6), (13.5, 2.5)]);
            line(b, &[(9.6, 2.5), (13.5, 2.5), (13.5, 6.4)]);
        }
        Icon::Folder => {
            round(b, &[(2.2, 3.2), (6.3, 3.2), (7.8, 5.0), (13.8, 5.0), (13.8, 13.0), (2.2, 13.0)], true);
        }
        Icon::File => {
            round(b, &[(3.4, 2.2), (9.2, 2.2), (12.6, 5.6), (12.6, 13.8), (3.4, 13.8)], true);
            line(b, &[(8.9, 2.4), (8.9, 5.9), (12.4, 5.9)]);
        }
        Icon::Code => {
            line(b, &[(5.4, 4.4), (1.9, 8.0), (5.4, 11.6)]);
            line(b, &[(10.6, 4.4), (14.1, 8.0), (10.6, 11.6)]);
            line(b, &[(9.1, 3.2), (6.9, 12.8)]);
        }
        Icon::Cup => {
            round(b, &[(2.6, 6.2), (11.0, 6.2), (11.0, 13.6), (2.6, 13.6)], true);
            arc(b, (11.0, 9.4), 2.3, -FRAC_PI_2, FRAC_PI_2);
            line(b, &[(5.2, 2.3), (5.2, 3.9)]);
            line(b, &[(8.4, 2.3), (8.4, 3.9)]);
        }
        Icon::Link => {
            arc(b, (5.1, 8.0), 3.1, FRAC_PI_2, PI + FRAC_PI_2);
            b.line_to(Point::new(6.3, 4.9));
            line(b, &[(5.1, 11.1), (6.3, 11.1)]);
            arc(b, (10.9, 8.0), 3.1, -FRAC_PI_2, FRAC_PI_2);
            b.line_to(Point::new(9.7, 11.1));
            line(b, &[(10.9, 4.9), (9.7, 4.9)]);
            line(b, &[(5.8, 8.0), (10.2, 8.0)]);
        }
        Icon::Plug | Icon::Unplug => {
            line(b, &[(5.8, 1.8), (5.8, 4.6)]);
            line(b, &[(10.2, 1.8), (10.2, 4.6)]);
            round(b, &[(3.6, 4.8), (12.4, 4.8), (12.4, 8.8), (9.9, 11.3), (6.1, 11.3), (3.6, 8.8)], true);
            line(b, &[(8.0, 11.3), (8.0, 14.4)]);
            if icon == Icon::Unplug {
                line(b, &[(1.8, 2.4), (14.2, 14.0)]);
            }
        }
        Icon::Ports => {
            line(b, &[(2.6, 5.4), (13.4, 5.4)]);
            line(b, &[(10.8, 2.8), (13.4, 5.4), (10.8, 8.0)]);
            line(b, &[(13.4, 10.8), (2.6, 10.8)]);
            line(b, &[(5.2, 8.2), (2.6, 10.8), (5.2, 13.4)]);
        }
        Icon::Gear => {
            cog(b);
            circle(b, (8.0, 8.0), 2.0);
        }
        Icon::Minimize => line(b, &[(3.2, 8.0), (12.8, 8.0)]),
        Icon::Maximize => round(b, &[(3.4, 3.4), (12.6, 3.4), (12.6, 12.6), (3.4, 12.6)], true),
        Icon::Restore => {
            round(b, &[(2.8, 5.6), (10.4, 5.6), (10.4, 13.2), (2.8, 13.2)], true);
            round(b, &[(5.8, 2.8), (13.2, 2.8), (13.2, 10.2)], false);
        }
        // The window leaves room for the shield, which has colors of its own.
        Icon::Admin => {
            line(b, &[(5.6, 12.4), (3.2, 12.4), (1.8, 11.0), (1.8, 4.0), (3.2, 2.6), (12.0, 2.6), (13.4, 4.0), (13.4, 5.2)]);
            line(b, &[(1.8, 5.6), (7.0, 5.6)]);
        }
        Icon::AdminShield => {}
        Icon::Shield => {
            b.move_to(Point::new(8.0, 1.9));
            b.line_to(Point::new(13.0, 3.8));
            b.line_to(Point::new(13.0, 7.8));
            b.bezier_curve_to(Point::new(13.0, 10.9), Point::new(11.0, 13.1), Point::new(8.0, 14.1));
            b.bezier_curve_to(Point::new(5.0, 13.1), Point::new(3.0, 10.9), Point::new(3.0, 7.8));
            b.line_to(Point::new(3.0, 3.8));
            b.close();
        }
    })
}

/// The shield of Windows' own questions about an administrator: blue and yellow by quarters.
fn admin_shield(frame: &mut Frame, (x, y): (f32, f32), scale: f32) {
    const BLUE: Color = Color::from_rgb(0.20, 0.52, 0.90);
    const YELLOW: Color = Color::from_rgb(0.96, 0.77, 0.24);
    let at = |dx: f32, dy: f32| Point::new(x + dx * scale, y + dy * scale);
    for (side, above, below) in [(-1.0, BLUE, YELLOW), (1.0, YELLOW, BLUE)] {
        let upper = Path::new(|b| {
            b.move_to(at(0.0, -5.2));
            b.line_to(at(side * 4.6, -3.6));
            b.line_to(at(side * 4.6, 0.0));
            b.line_to(at(0.0, 0.0));
            b.close();
        });
        let lower = Path::new(|b| {
            b.move_to(at(0.0, 0.0));
            b.line_to(at(side * 4.6, 0.0));
            b.bezier_curve_to(at(side * 4.4, 2.8), at(side * 2.6, 4.5), at(0.0, 5.6));
            b.close();
        });
        frame.fill(&upper, above);
        frame.fill(&lower, below);
    }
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

/// Every color slid through while the user sets one leaves its pictures behind.
pub fn keep_few<Key>(drawn: &mut std::collections::HashMap<Key, canvas::Cache>) {
    const MOST: usize = 1000;
    if drawn.len() > MOST {
        drawn.clear();
    }
}

/// An icon's picture, for a widget that draws itself.
pub fn picture(icon: Icon, size: Size, color: Color, renderer: &Renderer) -> Geometry {
    let key = (icon, color.into_rgba8(), size.width.to_bits(), size.height.to_bits());
    DRAWN.with_borrow_mut(|drawn| {
        keep_few(drawn);
        drawn.entry(key).or_default().draw(renderer, size, |frame: &mut Frame| {
            let scale = size.width.min(size.height) / SIZE;
            frame.scale(scale);
            let stroke = Stroke::default()
                .with_color(color)
                .with_width(LINE_WIDTH / scale)
                .with_line_cap(LineCap::Round)
                .with_line_join(LineJoin::Round);
            frame.stroke(&shape(icon), stroke);
            match icon {
                Icon::Admin => admin_shield(frame, (11.0, 10.6), 0.8),
                Icon::AdminShield => admin_shield(frame, (8.0, 8.0), 1.2),
                _ => {}
            }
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
    named_tool(icon(kind, SIZE, if on { ACCENT } else { MUTED }), hint, id, message, on)
}

fn named_tool<'a>(content: Element<'a, Message>, hint: iced::widget::Text<'a>, id: Id, message: Message, on: bool) -> Element<'a, Message> {
    let control = button(content).padding(6).style(style::toggle(on)).on_press(message);
    container(tooltip(control, tip(hint), tooltip::Position::Bottom).gap(4)).id(id).into()
}
