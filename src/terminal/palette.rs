//! Default colors and resolution of terminal colors into RGB.

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use serde::{Deserialize, Serialize};

use crate::look::{self, Look, Shade};

/// The sixteen base colors that programs name, such as mc's blue background.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColorScheme {
    /// One Dark. Its plain blue is dark, so light text on it stays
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
            Self::OneDark if look::current() == Look::Light => "One Light",
            Self::OneDark => "One Dark",
            Self::Tango => "Tango",
        }
    }

    fn ansi(self) -> &'static [Rgb; 16] {
        match self {
            Self::OneDark if look::current() == Look::Light => &ONE_LIGHT,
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

/// One Dark's colors for a light background, dark enough to read there. White is left for what
/// lies on a color; on the background itself it gives way, see [`resolve_cell`].
const ONE_LIGHT: [Rgb; 16] = [
    rgb(0x16, 0x19, 0x1e),
    rgb(0xc2, 0x35, 0x3e),
    rgb(0x2b, 0x7a, 0x30),
    rgb(0x8f, 0x5e, 0x00),
    rgb(0x24, 0x59, 0xb5),
    rgb(0x93, 0x36, 0xa6),
    rgb(0x0d, 0x7a, 0x8c),
    rgb(0xc3, 0xc8, 0xd0),
    rgb(0x68, 0x70, 0x7c),
    rgb(0xd0, 0x42, 0x4b),
    rgb(0x35, 0x8a, 0x3b),
    rgb(0xa1, 0x6b, 0x00),
    rgb(0x2f, 0x6f, 0xd8),
    rgb(0xa8, 0x49, 0xbb),
    rgb(0x0f, 0x86, 0x9a),
    rgb(0xff, 0xff, 0xff),
];

const FOREGROUND: Shade = look::INK;
/// Bright text on the terminal's own background.
const BRIGHT_FOREGROUND: Shade = Shade::new(0xe6e9ef, 0xe6e9ef, 0x16191e);
pub const BACKGROUND: Shade = look::GROUND;
const CURSOR: Shade = Shade::new(0x7ab4f5, 0x74b9f3, 0x1f5fbf);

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
    const BRIGHT_FOREGROUND_INDEX: usize = NamedColor::BrightForeground as usize;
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
        FOREGROUND_INDEX => FOREGROUND.rgb(),
        BACKGROUND_INDEX => BACKGROUND.rgb(),
        CURSOR_INDEX => CURSOR.rgb(),
        DIM_BLACK..=DIM_WHITE => dim(ansi[index - DIM_BLACK]),
        BRIGHT_FOREGROUND_INDEX => BRIGHT_FOREGROUND.rgb(),
        DIM_FOREGROUND => dim(FOREGROUND.rgb()),
        _ => FOREGROUND.rgb(),
    }
}

/// The colors of a cell's text and of what lies behind it.
///
/// On a dark look, bold text in one of the eight plain colors takes its bright twin, as xterm
/// does: `ls` shows folders in bold blue, which stays light while plain blue is dark enough to
/// carry light text. On a light one the plain colors are the ones that read well, and white
/// text, which programs print for a dark terminal, takes the color of ordinary text.
pub fn resolve_cell(text: Color, background: Color, bold: bool, overrides: &Colors, scheme: ColorScheme) -> (Rgb, Rgb) {
    const WHITE: u8 = NamedColor::White as u8;
    const BRIGHT_WHITE: u8 = NamedColor::BrightWhite as u8;
    let behind = resolve(background, overrides, scheme);
    let base = match text {
        Color::Named(named) if (named as usize) < 16 => Some(named as u8),
        Color::Indexed(index) if index < 16 => Some(index),
        _ => None,
    };
    let text = if look::current() == Look::Light {
        let on_background = behind == resolve(Color::Named(NamedColor::Background), overrides, scheme);
        match base {
            Some(WHITE) if on_background => Color::Named(NamedColor::Foreground),
            Some(BRIGHT_WHITE) if on_background => Color::Named(NamedColor::BrightForeground),
            _ => text,
        }
    } else {
        match base {
            Some(index @ 0..8) if bold => Color::Indexed(index + 8),
            _ => text,
        }
    };
    (resolve(text, overrides, scheme), behind)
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
    use crate::look::{LOOKS, Paint, contrast};

    #[test]
    fn maps_the_color_cube_and_gray_ramp() {
        assert_eq!(default_color(16, ColorScheme::OneDark), rgb(0, 0, 0));
        assert_eq!(default_color(231, ColorScheme::OneDark), rgb(255, 255, 255));
        assert_eq!(default_color(196, ColorScheme::OneDark), rgb(255, 0, 0));
        assert_eq!(default_color(232, ColorScheme::OneDark), rgb(8, 8, 8));
        assert_eq!(default_color(255, ColorScheme::OneDark), rgb(238, 238, 238));
    }

    /// The color of text on the terminal's own background.
    fn text(color: Color, bold: bool) -> Rgb {
        resolve_cell(color, Color::Named(NamedColor::Background), bold, &Colors::default(), ColorScheme::OneDark).0
    }

    #[test]
    fn light_text_reads_on_blue_as_mc_draws_it() {
        for look in LOOKS {
            look::set(Paint::plain(look));
            for scheme in ColorScheme::ALL {
                let (gray, blue) = (default_color(7, scheme), default_color(4, scheme));
                assert!(contrast(gray, blue) >= 3.5, "{look:?} {scheme:?}: {}", contrast(gray, blue));
            }
        }
        look::set(Paint::plain(Look::Graphite));
    }

    #[test]
    fn bold_base_colors_turn_bright() {
        let scheme = ColorScheme::OneDark;
        let blue = Color::Named(NamedColor::Blue);
        assert_eq!(text(blue, true), default_color(12, scheme));
        assert_eq!(text(blue, false), default_color(4, scheme));
        assert_eq!(text(Color::Indexed(1), true), default_color(9, scheme));
        // Colors past the base eight, and exact ones, stay as they are.
        assert_eq!(text(Color::Indexed(196), true), default_color(196, scheme));
        assert_eq!(text(Color::Spec(rgb(1, 2, 3)), true), rgb(1, 2, 3));
    }

    #[test]
    fn bright_blue_reads_on_every_dark_background() {
        for look in [Look::Graphite, Look::OneDark] {
            look::set(Paint::plain(look));
            let found = contrast(default_color(12, ColorScheme::OneDark), BACKGROUND.rgb());
            assert!(found >= 4.5, "{look:?}: {found}");
        }
        look::set(Paint::plain(Look::Graphite));
    }

    #[test]
    fn every_base_color_reads_on_a_light_background() {
        look::set(Paint::plain(Look::Light));
        for index in 0..16 {
            for bold in [false, true] {
                let found = contrast(text(Color::Indexed(index), bold), BACKGROUND.rgb());
                let least = if index < 8 { 4.5 } else { 4.0 };
                assert!(found >= least, "{index}: {found}");
            }
        }
        // On a color of its own, white stays white, as in mc's panels.
        let blue = Color::Named(NamedColor::Blue);
        let (white, _) = resolve_cell(Color::Named(NamedColor::BrightWhite), blue, false, &Colors::default(), ColorScheme::OneDark);
        assert_eq!(white, rgb(255, 255, 255));
        look::set(Paint::plain(Look::Graphite));
    }

    #[test]
    fn program_overrides_win_over_defaults() {
        let mut colors = Colors::default();
        colors[NamedColor::Foreground] = Some(rgb(1, 2, 3));
        let resolved = resolve(Color::Named(NamedColor::Foreground), &colors, ColorScheme::OneDark);
        assert_eq!(resolved, rgb(1, 2, 3));
    }
}
