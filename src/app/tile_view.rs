//! Draws a workspace's tile, the same wherever the workspace is named.

use iced::widget::{container, text};
use iced::{Border, Element, Font, font};

use super::Message;
use crate::store::WorkspaceRecord;
use crate::tile::{Hue, letters_of};

/// The size of a tile in a list, and on its own.
pub const SIZE: f32 = 20.0;
pub const LARGE: f32 = 24.0;
const BOLD: Font = Font { weight: font::Weight::Bold, ..Font::DEFAULT };

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    letters: String,
    hue: Hue,
}

impl Tile {
    pub fn of(record: &WorkspaceRecord) -> Self {
        let letters = record.letters.clone().unwrap_or_else(|| letters_of(&record.name));
        Self { letters, hue: record.hue.unwrap_or(Hue::Blue) }
    }

    /// The same letters in another color, to choose from.
    pub fn in_hue(self, hue: Hue) -> Self {
        Self { hue, ..self }
    }

    pub fn view<'a>(self, size: f32) -> Element<'a, Message> {
        self.draw(size, true)
    }

    /// Only its outline, for a workspace that stepped back.
    pub fn outline<'a>(self, size: f32) -> Element<'a, Message> {
        self.draw(size, false)
    }

    fn draw<'a>(self, size: f32, filled: bool) -> Element<'a, Message> {
        let hue = self.hue;
        let letters = text(self.letters).size(size * 0.5).font(BOLD).color(hue.ink()).wrapping(text::Wrapping::None);
        container(letters)
            .center(size)
            .clip(true)
            .style(move |_| container::Style {
                background: filled.then(|| hue.ground().into()),
                border: Border { color: hue.ground().into(), width: 1.0, radius: (size * 0.27).round().into() },
                ..container::Style::default()
            })
            .into()
    }
}
