//! Widths the user sets by dragging the gaps between the sidebar, the terminal and the file panel.

use iced::widget::{container, mouse_area, space};
use iced::{Element, Length, mouse};

use super::view::GAP;
use super::{App, Message};

pub const DEFAULT_SIDEBAR: f32 = super::sidebar::SIDEBAR_WIDTH;
pub const DEFAULT_FILES: f32 = 440.0;
/// The default before the sidebar listed the terminals. It was saved like a chosen width, and
/// is too narrow for them.
pub const FORMER_SIDEBAR: f32 = 250.0;
const SIDEBAR_RANGE: (f32, f32) = (200.0, 600.0);
const FILES_RANGE: (f32, f32) = (300.0, 1600.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Divider {
    /// Between the sidebar and the terminal: dragging right widens the sidebar.
    Sidebar,
    /// Between the terminal and the file panel: dragging left widens the panel.
    Files,
}

#[derive(Debug, Clone, Copy)]
pub enum ResizeMessage {
    Start(Divider),
    /// The cursor's position across the window while dragging.
    Move(f32),
    End,
    Reset(Divider),
}

/// A drag in progress. The first move after the press marks where it began.
pub struct Drag {
    divider: Divider,
    origin: Option<f32>,
    start: f32,
}

/// The gap between two parts, which a drag moves and a double click resets.
pub fn handle<'a>(divider: Divider) -> Element<'a, Message> {
    let gap = container(space()).width(GAP).height(Length::Fill);
    mouse_area(gap)
        .interaction(mouse::Interaction::ResizingHorizontally)
        .on_press(Message::Resize(ResizeMessage::Start(divider)))
        .on_double_click(Message::Resize(ResizeMessage::Reset(divider)))
        .into()
}

impl App {
    fn width(&self, divider: Divider) -> f32 {
        match divider {
            Divider::Sidebar => self.sidebar_width,
            Divider::Files => self.files_width,
        }
    }

    fn set_width(&mut self, divider: Divider, width: f32) {
        match divider {
            Divider::Sidebar => self.sidebar_width = width.clamp(SIDEBAR_RANGE.0, SIDEBAR_RANGE.1),
            Divider::Files => self.files_width = width.clamp(FILES_RANGE.0, FILES_RANGE.1),
        }
    }

    pub(super) fn resize_message(&mut self, message: ResizeMessage) {
        match message {
            ResizeMessage::Start(divider) => self.drag = Some(Drag { divider, origin: None, start: self.width(divider) }),
            ResizeMessage::Move(x) => {
                let Some(drag) = &mut self.drag else { return };
                let origin = *drag.origin.get_or_insert(x);
                let (divider, start) = (drag.divider, drag.start);
                let moved = x - origin;
                let width = if divider == Divider::Sidebar { start + moved } else { start - moved };
                self.set_width(divider, width);
            }
            ResizeMessage::End => {
                if self.drag.take().is_some() {
                    self.save();
                }
            }
            ResizeMessage::Reset(divider) => {
                self.drag = None;
                self.set_width(divider, if divider == Divider::Sidebar { DEFAULT_SIDEBAR } else { DEFAULT_FILES });
                self.save();
            }
        }
    }

    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}
