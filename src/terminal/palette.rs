//! Default colors and resolution of terminal colors into RGB.

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use serde::{Deserialize, Serialize};

/// The sixteen base colors that programs name, such as mc's blue background.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColorScheme {
    /// One Dark, matching the window. Its plain blue is dark, so light text on it stays
    /// readable, and bold text takes the bright colors.
    #[default]
    OneDark,
    /// The colors of GNOME Terminal.
    Tango,
}

impl ColorScheme {
    pub const ALL: [Self; 2] = [Self::OneDark, Self::Tango];

    pub fn label(self) -> &'static str {
        match self {
            Self::OneDark => "One Dark",
            Self::Tango => "Tango",
        }
    }

    fn ansi(self) -> &'static [Rgb; 16] {
        match self {
            Self::OneDark => &ONE_DARK,
            Self::Tango => &TANGO,
        }
    }
}

const ONE_DARK: [Rgb; 16] = [
    rgb(0x3f, 0x44, 0x51),
    rgb(0xe0, 0x6c, 0x75),
    rgb(0x98, 0xc3, 0x79),
    rgb(0xe5, 0xc0, 0x7b),
    rgb(0x28, 0x4e, 0x7a),
    rgb(0xc6, 0x78, 0xdd),
    rgb(0x56, 0xb6, 0xc2),
    rgb(0xab, 0xb2, 0xbf),
    rgb(0x5c, 0x63, 0x70),
    rgb(0xef, 0x81, 0x89),
    rgb(0xa9, 0xd1, 0x8e),
    rgb(0xf0, 0xcd, 0x8b),
    rgb(0x61, 0xaf, 0xef),
    rgb(0xd5, 0x8f, 0xe8),
    rgb(0x6b, 0xc6, 0xd2),
    rgb(0xe6, 0xe9, 0xef),
];

const TANGO: [Rgb; 16] = [
    rgb(0x2e, 0x34, 0x36),
    rgb(0xcc, 0x00, 0x00),
    rgb(0x4e, 0x9a, 0x06),
    rgb(0xc4, 0xa0, 0x00),
    rgb(0x34, 0x65, 0xa4),
    rgb(0x75, 0x50, 0x7b),
    rgb(0x06, 0x98, 0x9a),
    rgb(0xd3, 0xd7, 0xcf),
    rgb(0x55, 0x57, 0x53),
    rgb(0xef, 0x29, 0x29),
    rgb(0x8a, 0xe2, 0x34),
    rgb(0xfc, 0xe9, 0x4f),
    rgb(0x72, 0x9f, 0xcf),
    rgb(0xad, 0x7f, 0xa8),
    rgb(0x34, 0xe2, 0xe2),
    rgb(0xee, 0xee, 0xec),
];

const FOREGROUND: Rgb = rgb(0xab, 0xb2, 0xbf);
pub const BACKGROUND: Rgb = rgb(0x28, 0x2c, 0x34);
const CURSOR: Rgb = rgb(0x52, 0x8b, 0xff);

const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

fn dim(color: Rgb) -> Rgb {
    let scale = |channel: u8| (u16::from(channel) * 2 / 3) as u8;
    rgb(scale(color.r), scale(color.g), scale(color.b))
}

/// The color at `index` of the standard 256-color table plus the named extras.
pub fn default_color(index: usize, scheme: ColorScheme) -> Rgb {
    const FOREGROUND_INDEX: usize = NamedColor::Foreground as usize;
    const BACKGROUND_INDEX: usize = NamedColor::Background as usize;
    const CURSOR_INDEX: usize = NamedColor::Cursor as usize;
    const DIM_BLACK: usize = NamedColor::DimBlack as usize;
    const DIM_WHITE: usize = NamedColor::DimWhite as usize;
    const BRIGHT_FOREGROUND: usize = NamedColor::BrightForeground as usize;
    const DIM_FOREGROUND: usize = NamedColor::DimForeground as usize;

    let ansi = scheme.ansi();
    match index {
        0..16 => ansi[index],
        16..232 => {
            let level = |value: usize| if value == 0 { 0 } else { (55 + value * 40) as u8 };
            let cube = index - 16;
            rgb(level(cube / 36), level(cube / 6 % 6), level(cube % 6))
        }
        232..256 => {
            let gray = (8 + (index - 232) * 10) as u8;
            rgb(gray, gray, gray)
        }
        FOREGROUND_INDEX => FOREGROUND,
        BACKGROUND_INDEX => BACKGROUND,
        CURSOR_INDEX => CURSOR,
        DIM_BLACK..=DIM_WHITE => dim(ansi[index - DIM_BLACK]),
        BRIGHT_FOREGROUND => ansi[15],
        DIM_FOREGROUND => dim(FOREGROUND),
        _ => FOREGROUND,
    }
}

/// The color for text. Bold text in one of the eight plain colors takes its bright twin, as
/// xterm does: `ls` shows folders in bold blue, which stays light while plain blue is dark
/// enough to carry light text.
pub fn resolve_text(color: Color, bold: bool, overrides: &Colors, scheme: ColorScheme) -> Rgb {
    let brightened = match color {
        Color::Named(named) if bold && (named as usize) < 8 => Color::Indexed(named as u8 + 8),
        Color::Indexed(index) if bold && index < 8 => Color::Indexed(index + 8),
        other => other,
    };
    resolve(brightened, overrides, scheme)
}

/// Applies colors a program changed through OSC sequences over the defaults.
pub fn resolve(color: Color, overrides: &Colors, scheme: ColorScheme) -> Rgb {
    let index = match color {
        Color::Spec(rgb) => return rgb,
        Color::Named(named) => named as usize,
        Color::Indexed(index) => usize::from(index),
    };
    overrides[index].unwrap_or_else(|| default_color(index, scheme))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_the_color_cube_and_gray_ramp() {
        assert_eq!(default_color(16, ColorScheme::OneDark), rgb(0, 0, 0));
        assert_eq!(default_color(231, ColorScheme::OneDark), rgb(255, 255, 255));
        assert_eq!(default_color(196, ColorScheme::OneDark), rgb(255, 0, 0));
        assert_eq!(default_color(232, ColorScheme::OneDark), rgb(8, 8, 8));
        assert_eq!(default_color(255, ColorScheme::OneDark), rgb(238, 238, 238));
    }

    /// WCAG contrast between two colors, 1 to 21.
    fn contrast(a: Rgb, b: Rgb) -> f32 {
        let channel = |value: u8| {
            let value = f32::from(value) / 255.0;
            if value <= 0.039_28 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        let luminance = |color: Rgb| 0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b);
        let (light, dark) = (luminance(a).max(luminance(b)), luminance(a).min(luminance(b)));
        (light + 0.05) / (dark + 0.05)
    }

    #[test]
    fn light_text_reads_on_blue_as_mc_draws_it() {
        for scheme in ColorScheme::ALL {
            let (gray, blue) = (default_color(7, scheme), default_color(4, scheme));
            assert!(contrast(gray, blue) >= 3.5, "{scheme:?}: {}", contrast(gray, blue));
        }
    }

    #[test]
    fn bold_base_colors_turn_bright() {
        let colors = Colors::default();
        let scheme = ColorScheme::OneDark;
        let blue = Color::Named(NamedColor::Blue);
        assert_eq!(resolve_text(blue, true, &colors, scheme), default_color(12, scheme));
        assert_eq!(resolve_text(blue, false, &colors, scheme), default_color(4, scheme));
        assert_eq!(resolve_text(Color::Indexed(1), true, &colors, scheme), default_color(9, scheme));
        // Colors past the base eight, and exact ones, stay as they are.
        assert_eq!(resolve_text(Color::Indexed(196), true, &colors, scheme), default_color(196, scheme));
        let exact = Color::Spec(rgb(1, 2, 3));
        assert_eq!(resolve_text(exact, true, &colors, scheme), rgb(1, 2, 3));
    }

    #[test]
    fn bright_blue_reads_on_the_background() {
        let bright_blue = default_color(12, ColorScheme::OneDark);
        assert!(contrast(bright_blue, BACKGROUND) >= 4.5);
    }

    #[test]
    fn program_overrides_win_over_defaults() {
        let mut colors = Colors::default();
        colors[NamedColor::Foreground] = Some(rgb(1, 2, 3));
        let resolved = resolve(Color::Named(NamedColor::Foreground), &colors, ColorScheme::OneDark);
        assert_eq!(resolved, rgb(1, 2, 3));
    }
}
