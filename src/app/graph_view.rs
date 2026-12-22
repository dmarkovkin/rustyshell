//! Draws the commit graph: lanes and dots, branch and tag labels, subjects and ages.

use std::sync::Arc;

use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{canvas as draw, checkbox, column, container, lazy, row, text, tooltip};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Theme};

use super::Message;
use super::icons::{Icon, icon};
use super::style::{self, ACCENT, ACCENT_SOFT, BASE, BRIGHT, FAINT, LINE, MUTED, PANEL, SMALL_TEXT_SIZE, TEXT, YELLOW};
use crate::look::{self, Look, Shade};
use crate::graph::{Commit, Graph, Label, Row, Scope, age};

const ROW_HEIGHT: f32 = 24.0;
const LANE_WIDTH: f32 = 12.0;
const MAX_LANES: usize = 8;
const DOT_RADIUS: f32 = 3.5;
const LABEL_SIZE: f32 = 11.0;
const DATE_WIDTH: f32 = 34.0;
const LANE_COLORS: [Shade; 6] = [ACCENT, style::PURPLE, style::GREEN, style::ORANGE, style::CYAN, style::ERROR];

fn lane_color(lane: usize) -> Shade {
    LANE_COLORS[lane % LANE_COLORS.len()]
}

fn lane_x(lane: usize) -> f32 {
    (lane.min(MAX_LANES - 1) as f32 + 0.5) * LANE_WIDTH + 4.0
}

/// The lanes of one row.
struct Lanes {
    row: Row,
    head: bool,
}

/// A row's picture and what it shows. The renderer takes a shape that was drawn anew for
/// changed and redraws all that lies around it, so the picture is kept while the row stays the
/// same, or the panel would be redrawn with every frame of the terminal beside it.
#[derive(Default)]
struct Drawn {
    picture: canvas::Cache,
    of: std::cell::RefCell<Option<(Row, bool, Look)>>,
}

impl canvas::Program<Message> for Lanes {
    type State = Drawn;

    fn draw(&self, drawn: &Drawn, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let same = drawn.of.borrow().as_ref().is_some_and(|(row, head, look)| *row == self.row && *head == self.head && *look == look::current());
        if !same {
            drawn.picture.clear();
            *drawn.of.borrow_mut() = Some((self.row.clone(), self.head, look::current()));
        }
        let geometry = drawn.picture.draw(renderer, bounds.size(), |frame: &mut Frame| {
            let (middle, bottom) = (bounds.height / 2.0, bounds.height);
            for segment in &self.row.segments {
                let (top, end) = if segment.upper { (0.0, middle) } else { (middle, bottom) };
                let (from, to) = (Point::new(lane_x(segment.from), top), Point::new(lane_x(segment.to), end));
                // A line that changes lanes bends toward the lane it continues in.
                let color = lane_color(if segment.upper { segment.from } else { segment.to });
                let path = Path::new(|builder| {
                    builder.move_to(from);
                    if from.x == to.x {
                        builder.line_to(to);
                    } else {
                        let corner = if segment.upper { Point::new(from.x, to.y) } else { Point::new(to.x, from.y) };
                        builder.quadratic_curve_to(corner, to);
                    }
                });
                frame.stroke(&path, Stroke::default().with_color(color.color()).with_width(1.6));
            }
            let center = Point::new(lane_x(self.row.lane), middle);
            let color = lane_color(self.row.lane);
            frame.fill(&Path::circle(center, DOT_RADIUS + 0.5), color.color());
            // The checked-out commit is hollow.
            if self.head {
                frame.fill(&Path::circle(center, DOT_RADIUS - 1.2), BASE.color());
            }
        });
        vec![geometry]
    }
}

fn pill<'a>(content: Element<'a, Message>, background: impl Into<Color>, border: impl Into<Color>) -> Element<'a, Message> {
    let (background, border): (Color, Color) = (background.into(), border.into());
    container(content).padding([1, 6]).style(style::card(background, border)).into()
}

fn label_view<'a>(label: &Label) -> Element<'a, Message> {
    let word = |value: String, color: Shade| text(value).size(LABEL_SIZE).color(color);
    match label {
        Label::Branch { name, head, remotes } => {
            let mut content = row![].spacing(5).align_y(Alignment::Center);
            if *head {
                content = content.push(icon(Icon::Check, 10.0, ACCENT));
            }
            content = content.push(word(name.clone(), ACCENT));
            if !remotes.is_empty() {
                content = content.push(text("│").size(LABEL_SIZE).color(LINE)).push(word(remotes.join(" "), MUTED));
            }
            pill(content.into(), ACCENT_SOFT, ACCENT_SOFT)
        }
        Label::Remote(name) => pill(word(name.clone(), MUTED).into(), Color::TRANSPARENT, LINE),
        Label::Tag(name) => pill(word(name.clone(), YELLOW).into(), Color::TRANSPARENT, YELLOW.faded(0.5)),
    }
}

fn commit_row<'a>(commit: &Commit, lanes: &Row, width: usize, read_at: i64) -> Element<'a, Message> {
    let head = commit.labels.iter().any(|label| matches!(label, Label::Branch { head: true, .. }));
    let graph = draw(Lanes { row: lanes.clone(), head }).width(width as f32 * LANE_WIDTH + 8.0).height(ROW_HEIGHT);
    let mut line = row![graph].spacing(6).align_y(Alignment::Center);
    for label in &commit.labels {
        line = line.push(label_view(label));
    }
    let subject = text(commit.subject.clone()).size(SMALL_TEXT_SIZE).wrapping(text::Wrapping::None).color(if head { BRIGHT } else { TEXT });
    let who = container(text(format!("{} · {}", commit.short_hash(), commit.author)).size(SMALL_TEXT_SIZE).color(TEXT))
        .padding([4, 8])
        .style(style::card(PANEL, LINE));
    let subject = tooltip(container(subject).clip(true).width(Length::Fill), who, tooltip::Position::Bottom);
    let date = container(text(age(read_at - commit.time)).size(SMALL_TEXT_SIZE).color(FAINT)).width(DATE_WIDTH).align_right(DATE_WIDTH);
    line.push(subject).push(date).padding([0, 6]).into()
}

/// The graph's rows. They are rebuilt only when the history or the look changes, not on every
/// terminal frame.
fn rows<'a>(graph: &Arc<Graph>) -> Element<'a, Message> {
    let key = (Arc::as_ptr(graph) as usize, look::current());
    let graph = Arc::clone(graph);
    lazy(key, move |_| {
        let width = graph.rows.iter().map(|row| row.width).max().unwrap_or(1).min(MAX_LANES);
        let items = graph.commits.iter().zip(&graph.rows).map(|(commit, lanes)| commit_row(commit, lanes, width, graph.read_at));
        style::scroll(column(items)).height(Length::Fill)
    })
    .into()
}

pub fn scope_controls<'a>(scope: Scope) -> Element<'a, Message> {
    let choice = |label: &'static str, all: bool| {
        iced::widget::button(text(label).size(SMALL_TEXT_SIZE))
            .padding([3, 10])
            .style(style::choice(scope.all == all))
            .on_press(Message::SetGraphScope(Scope { all, ..scope }))
    };
    let segments = style::segments(row![choice("All branches", true), choice("Current", false)].spacing(2));
    let remotes = checkbox(scope.remotes)
        .label("Remotes")
        .text_size(SMALL_TEXT_SIZE)
        .on_toggle(move |remotes| Message::SetGraphScope(Scope { remotes, ..scope }));
    row![segments, remotes].spacing(12).align_y(Alignment::Center).into()
}

fn columns<'a>() -> Element<'a, Message> {
    let title = |value: &'static str| text(value).size(11).color(FAINT);
    row![container(title("Graph")).width(52), container(title("Description")).width(Length::Fill), title("Date")].padding([2, 12]).into()
}

/// The history below the git view's controls.
pub fn graph_view<'a>(history: Option<&Result<Arc<Graph>, String>>) -> Element<'a, Message> {
    let body: Element<'_, Message> = match history {
        None => container(text("Reading history…").size(SMALL_TEXT_SIZE).color(MUTED)).padding(12).into(),
        Some(Err(error)) => container(text(error.clone()).size(SMALL_TEXT_SIZE).color(MUTED)).padding(12).into(),
        Some(Ok(graph)) => rows(graph),
    };
    column![columns(), body].into()
}
