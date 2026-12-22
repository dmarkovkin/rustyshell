//! The part of the settings where the user sets the background and the text to a color of their
//! own: a few to start from, sliders for the rest, and the color's code.

use iced::gradient::Linear;
use iced::widget::{button, column, container, row, slider, space, stack, text};
use iced::{Alignment, Background, Border, Color, Element, Font, Length, Radians, Theme};

use super::Message;
use super::icons::{Icon, icon};
use super::modal::{error, field, side};
use super::settings::SettingsMessage;
use super::style::{self, ACCENT, BASE, BRIGHT, FAINT, LINE, MUTED, PANEL, SMALL_TEXT_SIZE, SURFACE};
use crate::look::{OwnColor, OwnColors, Paint};

const SWATCH: f32 = 22.0;
const LABEL_WIDTH: f32 = 74.0;
const VALUE_WIDTH: f32 = 34.0;
const CODE_WIDTH: f32 = 110.0;
const RAIL: f32 = 6.0;
const HANDLE: f32 = 7.0;
const SLIDER_HEIGHT: f32 = 18.0;
pub const THEMES_OWN: &str = "Use the theme's";

const BACKGROUNDS: [u32; 10] = [0x000000, 0x0d1117, 0x1a1b26, 0x0f1c2e, 0x002b36, 0x2e3440, 0x2b2320, 0xffffff, 0xfdf6e3, 0xeef1f5];
const TEXTS: [u32; 10] = [0xffffff, 0xc6cbd4, 0xe8dcc4, 0xa8d8a0, 0xffbf66, 0x9fd0ff, 0x000000, 0x30363f, 0x4a3a28, 0x1f3f66];

/// Which of the colors is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Background,
    Text,
}

impl Part {
    pub fn of(self, own: &mut OwnColors) -> &mut Option<OwnColor> {
        match self {
            Self::Background => &mut own.background,
            Self::Text => &mut own.text,
        }
    }

    /// The color drawn now, the user's own or the theme's.
    pub fn drawn(self, paint: Paint) -> OwnColor {
        match self {
            Self::Background => paint.ground(),
            Self::Text => paint.ink(),
        }
    }
}

/// A slider of the picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Hue,
    Saturation,
    Lightness,
}

/// The open picker. It keeps the places of its sliders, as a gray color tells no hue and a black
/// one no saturation either.
#[derive(Debug, Clone, PartialEq)]
pub struct Picker {
    pub part: Part,
    /// In degrees.
    hue: f32,
    /// In percent, as the lightness.
    saturation: f32,
    lightness: f32,
    /// The code as it is typed.
    pub code: String,
}

impl Picker {
    pub fn new(part: Part, color: OwnColor) -> Self {
        let mut picker = Self { part, hue: 0.0, saturation: 0.0, lightness: 0.0, code: String::new() };
        picker.show(color);
        picker
    }

    /// Moves everything to `color`, as when it is chosen or typed.
    pub fn show(&mut self, color: OwnColor) {
        (self.hue, self.saturation, self.lightness) = to_hsl(color);
        self.code = color.to_string();
    }

    /// Moves one slider, and gives the color they make.
    pub fn slide(&mut self, channel: Channel, value: f32) -> OwnColor {
        match channel {
            Channel::Hue => self.hue = value,
            Channel::Saturation => self.saturation = value,
            Channel::Lightness => self.lightness = value,
        }
        let color = from_hsl(self.hue, self.saturation, self.lightness);
        self.code = color.to_string();
        color
    }
}

fn to_hsl(color: OwnColor) -> (f32, f32, f32) {
    let rgb = color.rgb();
    let [r, g, b] = [rgb.r, rgb.g, rgb.b].map(|channel| f32::from(channel) / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (lightness, spread) = ((most + least) / 2.0, most - least);
    if spread == 0.0 {
        return (0.0, 0.0, lightness * 100.0);
    }
    let sector = if most == r {
        ((g - b) / spread).rem_euclid(6.0)
    } else if most == g {
        (b - r) / spread + 2.0
    } else {
        (r - g) / spread + 4.0
    };
    (sector * 60.0, spread / (1.0 - (2.0 * lightness - 1.0).abs()) * 100.0, lightness * 100.0)
}

fn from_hsl(hue: f32, saturation: f32, lightness: f32) -> OwnColor {
    let (saturation, lightness) = (saturation / 100.0, lightness / 100.0);
    let reach = saturation * lightness.min(1.0 - lightness);
    let channel = |start: f32| {
        let at = (start + hue / 30.0).rem_euclid(12.0);
        ((lightness - reach * (at - 3.0).min(9.0 - at).clamp(-1.0, 1.0)) * 255.0).round() as u8
    };
    OwnColor::new(channel(0.0), channel(8.0), channel(4.0))
}

fn send(message: SettingsMessage) -> Message {
    Message::Settings(message)
}

fn square<'a>(color: OwnColor, size: f32, border: Color) -> Element<'a, Message> {
    container(space())
        .width(size)
        .height(size)
        .style(move |_| container::Style { border: Border { color: border, width: 1.0, radius: 4.0.into() }, ..container::background(color.color()) })
        .into()
}

/// The button that shows the color and opens the picker.
pub fn color_button<'a>(part: Part, paint: Paint, open: bool) -> Element<'a, Message> {
    let color = part.drawn(paint);
    let words = text(color.to_string()).size(SMALL_TEXT_SIZE).font(Font::MONOSPACE);
    let content = row![square(color, 16.0, SURFACE.color()), words, icon(Icon::Down, 10.0, MUTED)].spacing(8).align_y(Alignment::Center);
    let id = super::icons::tool_id(part_name(part));
    container(button(content).padding([5, 9]).style(style::raised).on_press(send(SettingsMessage::PickColor((!open).then_some(part))))).id(id).into()
}

pub fn part_name(part: Part) -> &'static str {
    match part {
        Part::Background => "Background",
        Part::Text => "Text color",
    }
}

/// A slider over a rail in the colors it leads through.
fn channel<'a>(name: &'a str, channel: Channel, value: f32, unit: &str, colors: impl IntoIterator<Item = OwnColor>) -> Element<'a, Message> {
    let colors: Vec<OwnColor> = colors.into_iter().collect();
    let last = (colors.len() - 1) as f32;
    let ways = colors.iter().enumerate().fold(Linear::new(Radians(std::f32::consts::FRAC_PI_2)), |ways, (index, color)| ways.add_stop(index as f32 / last, color.color()));
    let rail = container(space()).width(Length::Fill).height(RAIL).style(move |_| container::Style {
        border: Border { radius: (RAIL / 2.0).into(), ..Border::default() },
        ..container::background(Background::Gradient(ways.into()))
    });
    let most = if channel == Channel::Hue { 359.0 } else { 100.0 };
    let handle = slider(0.0..=most, value.round(), move |value| send(SettingsMessage::SlideColor(channel, value)))
        .on_release(send(SettingsMessage::ColorSlid))
        .height(SLIDER_HEIGHT)
        .style(slider_style);
    row![
        container(text(name).size(SMALL_TEXT_SIZE).color(MUTED)).width(LABEL_WIDTH),
        stack![container(rail).height(SLIDER_HEIGHT).align_y(Alignment::Center), handle].width(Length::Fill),
        container(text(format!("{value:.0}{unit}")).size(SMALL_TEXT_SIZE).color(FAINT)).width(VALUE_WIDTH).align_right(VALUE_WIDTH),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

/// Only the handle shows: the rail lies under it.
fn slider_style(_: &Theme, _: slider::Status) -> slider::Style {
    let none = Background::Color(Color::TRANSPARENT);
    slider::Style {
        rail: slider::Rail { backgrounds: (none, none), width: RAIL, border: Border::default() },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: HANDLE },
            background: BRIGHT.into(),
            border_width: 2.0,
            border_color: BASE.into(),
        },
    }
}

/// The colors to start from. Text that would not be read on the background is not offered.
fn swatches<'a>(part: Part, paint: Paint) -> Element<'a, Message> {
    let drawn = part.drawn(paint);
    let colors = match part {
        Part::Background => BACKGROUNDS,
        Part::Text => TEXTS,
    };
    let offered = colors.into_iter().map(OwnColor::from_code).filter(|color| part == Part::Background || paint.can_read(*color));
    let swatch = |color: OwnColor| -> Element<'a, Message> {
        let border = if color == drawn { ACCENT } else { SURFACE };
        button(square(color, SWATCH, border.color())).padding(0).style(|_, _| button::Style::default()).on_press(send(SettingsMessage::OwnColor(part, Some(color)))).into()
    };
    row(offered.map(swatch)).spacing(6).into()
}

pub fn picker_view<'a>(picker: &'a Picker, own: OwnColors, paint: Paint) -> Element<'a, Message> {
    let make = |hue: f32, saturation: f32, lightness: f32| from_hsl(hue, saturation, lightness);
    let (hue, saturation, lightness) = (picker.hue, picker.saturation, picker.lightness);
    let sliders = column![
        channel("Hue", Channel::Hue, hue, "°", (0..=6).map(|sector| make(sector as f32 * 60.0, 100.0, 50.0))),
        channel("Saturation", Channel::Saturation, saturation, "%", [make(hue, 0.0, 50.0), make(hue, 100.0, 50.0)]),
        channel("Lightness", Channel::Lightness, lightness, "%", [0.0, 50.0, 100.0].map(|lightness| make(hue, saturation, lightness))),
    ]
    .spacing(4);
    let code = field("#1d2025", &picker.code)
        .width(CODE_WIDTH)
        .font(Font::MONOSPACE)
        .on_input(|code| send(SettingsMessage::ColorCode(code)))
        .on_submit(send(SettingsMessage::UseColorCode));
    let mut own = own;
    let chosen = picker.part.of(&mut own).is_some();
    let back = chosen.then(|| side(THEMES_OWN, send(SettingsMessage::OwnColor(picker.part, None))));
    let last = row![code].push(back).spacing(6).align_y(Alignment::Center);
    let content = column![swatches(picker.part, paint), sliders, last].spacing(12);
    container(content).width(Length::Fill).padding(12).style(style::card(PANEL, LINE)).into()
}

/// Says why the text has another color than the one chosen.
pub fn unread<'a>(own: OwnColors, paint: Paint) -> Option<Element<'a, Message>> {
    own.text.filter(|text| !paint.can_read(*text)).map(|_| error("The chosen color cannot be read on this background, so another one is drawn."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_survives_the_sliders() {
        for code in BACKGROUNDS.into_iter().chain(TEXTS).chain([0xff0000, 0x00ff00, 0x0000ff, 0x123456, 0xfedcba]) {
            let color = OwnColor::from_code(code);
            let (hue, saturation, lightness) = to_hsl(color);
            assert_eq!(from_hsl(hue, saturation, lightness), color, "{color}");
        }
    }

    #[test]
    fn a_hue_stays_while_the_color_is_gray() {
        let mut picker = Picker::new(Part::Background, OwnColor::new(0, 0, 255));
        assert_eq!(picker.slide(Channel::Saturation, 0.0), OwnColor::new(128, 128, 128));
        assert_eq!(picker.slide(Channel::Saturation, 100.0), OwnColor::new(0, 0, 255));
        assert_eq!(picker.code, "#0000ff");
    }
}
