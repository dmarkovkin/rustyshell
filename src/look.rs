//! The window's looks, and the colors that differ between them.
//!
//! A [`Shade`] names a color once with its value in every look and turns into the current one
//! only when it is drawn. What is kept, such as a preview's lines, keeps shades, so a change of
//! the look needs nothing read or laid out again.

use std::cell::Cell;

use alacritty_terminal::vte::ansi::Rgb;
use iced::{Background, Color};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Look {
    #[default]
    Graphite,
    OneDark,
    Light,
}

/// The look the user chose, or to follow the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    Graphite,
    OneDark,
    Light,
    System,
}

impl Theme {
    pub const ALL: [Self; 4] = [Self::Graphite, Self::OneDark, Self::Light, Self::System];

    pub fn label(self) -> &'static str {
        match self {
            Self::Graphite => "Graphite",
            Self::OneDark => "One Dark",
            Self::Light => "Light",
            Self::System => "Match system",
        }
    }

    /// The look to draw, where `light` is what the desktop prefers.
    pub fn look(self, light: bool) -> Look {
        match self {
            Self::Graphite => Look::Graphite,
            Self::OneDark => Look::OneDark,
            Self::Light => Look::Light,
            Self::System if light => Look::Light,
            Self::System => Look::Graphite,
        }
    }
}

thread_local! {
    /// The look being drawn. The window is drawn by one thread, and each test has its own.
    static CURRENT: Cell<Look> = const { Cell::new(Look::Graphite) };
}

pub fn current() -> Look {
    CURRENT.get()
}

pub fn set(look: Look) {
    CURRENT.set(look);
}

/// A color with its value in every look, as `0xRRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shade {
    graphite: u32,
    one_dark: u32,
    light: u32,
}

impl Shade {
    pub const fn new(graphite: u32, one_dark: u32, light: u32) -> Self {
        Self { graphite, one_dark, light }
    }

    pub const fn rgb_in(self, look: Look) -> Rgb {
        let value = match look {
            Look::Graphite => self.graphite,
            Look::OneDark => self.one_dark,
            Look::Light => self.light,
        };
        Rgb { r: (value >> 16) as u8, g: (value >> 8) as u8, b: value as u8 }
    }

    pub fn color_in(self, look: Look) -> Color {
        let Rgb { r, g, b } = self.rgb_in(look);
        Color::from_rgb8(r, g, b)
    }

    pub fn rgb(self) -> Rgb {
        self.rgb_in(current())
    }

    pub fn color(self) -> Color {
        self.color_in(current())
    }

    pub fn faded(self, alpha: f32) -> Color {
        Color { a: alpha, ..self.color() }
    }
}

impl From<Shade> for Color {
    fn from(shade: Shade) -> Self {
        shade.color()
    }
}

impl From<Shade> for Background {
    fn from(shade: Shade) -> Self {
        Self::Color(shade.color())
    }
}

/// Whether the desktop prefers a light look. Without a word from it, a dark one is drawn.
pub fn desktop_is_light() -> bool {
    #[cfg(windows)]
    return windows_uses_light().unwrap_or(false);
    #[cfg(not(windows))]
    return portal_scheme().is_some_and(|scheme| scheme == PREFERS_LIGHT);
}

#[cfg(not(windows))]
const PREFERS_LIGHT: u32 = 2;

/// Asks the desktop portal, which KDE, GNOME and others answer, through the programs that come
/// with the message bus. They give up on their own when nobody answers.
#[cfg(not(windows))]
fn portal_scheme() -> Option<u32> {
    const NAME: &str = "org.freedesktop.portal.Desktop";
    const OBJECT: &str = "/org/freedesktop/portal/desktop";
    const SETTING: [&str; 2] = ["org.freedesktop.appearance", "color-scheme"];
    let mut busctl = crate::background::command("busctl");
    busctl.args(["--user", "--timeout=1", "call", NAME, OBJECT, "org.freedesktop.portal.Settings", "Read", "ss"]).args(SETTING);
    let mut gdbus = crate::background::command("gdbus");
    gdbus.args(["call", "--session", "--timeout", "1", "--dest", NAME, "--object-path", OBJECT]);
    gdbus.args(["--method", "org.freedesktop.portal.Settings.Read"]).args(SETTING);
    [busctl, gdbus].iter_mut().find_map(|command| {
        let output = command.output().ok().filter(|output| output.status.success())?;
        scheme_in(&String::from_utf8_lossy(&output.stdout))
    })
}

/// The number at the end of `v v u 1` or `(<<uint32 1>>,)`.
#[cfg(not(windows))]
fn scheme_in(answer: &str) -> Option<u32> {
    answer.split(|character: char| !character.is_ascii_alphanumeric()).rfind(|word| !word.is_empty())?.parse().ok()
}

/// What the user chose for applications in Windows' settings.
#[cfg(windows)]
fn windows_uses_light() -> Option<bool> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("AppsUseLightTheme");
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: both names end with a zero, and `size` tells how much `value` can take.
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&raw mut value).cast(), &raw mut size)
    };
    (status == 0).then_some(value != 0)
}

/// WCAG contrast between two colors, 1 to 21.
#[cfg(test)]
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let channel = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.039_28 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    };
    let luminance = |color: Rgb| 0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b);
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
pub const LOOKS: [Look; 3] = [Look::Graphite, Look::OneDark, Look::Light];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shade_follows_the_look() {
        let shade = Shade::new(0x01_02_03, 0x04_05_06, 0xff_fe_fd);
        set(Look::Graphite);
        assert_eq!(shade.rgb(), Rgb { r: 1, g: 2, b: 3 });
        set(Look::Light);
        assert_eq!(shade.rgb(), Rgb { r: 255, g: 254, b: 253 });
        assert_eq!(Color::from(shade), Color::from_rgb8(255, 254, 253));
        set(Look::Graphite);
    }

    #[test]
    fn only_the_system_theme_asks_the_desktop() {
        assert_eq!(Theme::System.look(true), Look::Light);
        assert_eq!(Theme::System.look(false), Look::Graphite);
        assert_eq!(Theme::OneDark.look(true), Look::OneDark);
        assert_eq!(Theme::Light.look(false), Look::Light);
    }

    #[cfg(not(windows))]
    #[test]
    fn the_answers_of_the_portal_are_read() {
        assert_eq!(scheme_in("v v u 1\n"), Some(1));
        assert_eq!(scheme_in("(<<uint32 2>>,)\n"), Some(2));
        assert_eq!(scheme_in("(<uint32 0>,)\n"), Some(0));
        assert_eq!(scheme_in(""), None);
        assert_eq!(scheme_in("no such setting"), None);
    }
}
