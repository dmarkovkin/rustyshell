//! The marks of a terminal's state. They differ in shape and not only in color, so they are told
//! apart at a glance and by those who see colors differently: an arc works, a question mark
//! waits for the user, a dot has something new, a ring rests and a dash does not run.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI};

use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::{Color, Element, Point, Radians, Rectangle, Renderer, Theme};

use super::Message;
use super::style::{ACCENT, DIM, GREEN, ON_WAITING, Status, WAITING};
use crate::look::{self, Look};

/// The grid marks are drawn on.
const GRID: f32 = 16.0;
const CENTER: Point = Point::new(8.0, 8.0);
/// The size of a mark in a row of text.
pub const SIZE: f32 = 14.0;
/// The size of the mark in a notice.
pub const LARGE: f32 = 18.0;

struct Drawing(Status);

thread_local! {
    /// Each mark's picture, drawn once, as the icons' are: the renderer takes a shape that was
    /// drawn anew for changed and redraws what lies around it.
    static DRAWN: RefCell<HashMap<(Status, u32, Look), canvas::Cache>> = RefCell::default();
}

fn stroke<'a>(color: impl Into<Color>, width: f32) -> Stroke<'a> {
    Stroke::default().with_color(color.into()).with_width(width).with_line_cap(LineCap::Round).with_line_join(LineJoin::Round)
}

fn arc(center: Point, radius: f32, from: f32, to: f32) -> canvas::path::Arc {
    canvas::path::Arc { center, radius, start_angle: Radians(from), end_angle: Radians(to) }
}

fn paint(status: Status, frame: &mut Frame) {
    match status {
        Status::Busy => {
            frame.stroke(&Path::circle(CENTER, 5.5), stroke(ACCENT.faded(0.28), 2.4));
            frame.stroke(&Path::new(|path| path.arc(arc(CENTER, 5.5, -FRAC_PI_2, 0.0))), stroke(ACCENT, 2.4));
        }
        Status::Waiting => {
            frame.fill(&Path::circle(CENTER, 7.8), WAITING.color());
            let sign = Path::new(|path| {
                path.arc(arc(Point::new(8.0, 6.3), 2.2, -PI, 0.9));
                path.line_to(Point::new(8.0, 9.3));
                path.move_to(Point::new(8.0, 12.0));
                path.line_to(Point::new(8.0, 12.1));
            });
            frame.stroke(&sign, stroke(ON_WAITING, 1.7));
        }
        Status::Unseen => frame.fill(&Path::circle(CENTER, 4.5), GREEN.color()),
        Status::Idle => frame.stroke(&Path::circle(CENTER, 3.8), stroke(DIM, 1.6)),
        Status::Stopped => frame.stroke(&Path::line(Point::new(5.0, 8.0), Point::new(11.0, 8.0)), stroke(DIM, 1.6)),
    }
}

impl canvas::Program<Message> for Drawing {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let geometry = DRAWN.with_borrow_mut(|drawn| {
            drawn.entry((self.0, bounds.width.to_bits(), look::current())).or_default().draw(renderer, bounds.size(), |frame: &mut Frame| {
                frame.scale(bounds.width / GRID);
                paint(self.0, frame);
            })
        });
        vec![geometry]
    }
}

/// The mark of a terminal's or a workspace's state.
pub fn mark<'a>(status: Status, size: f32) -> Element<'a, Message> {
    iced::widget::canvas(Drawing(status)).width(size).height(size).into()
}
