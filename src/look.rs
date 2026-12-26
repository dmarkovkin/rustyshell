//! The window's looks, and the colors that differ between them.
//!
//! A [`Shade`] names a color once with its value in every look and turns into the current one
//! only when it is drawn. What is kept, such as a preview's lines, keeps shades, so a change of
//! the look needs nothing read or laid out again.

use std::cell::Cell;

use alacritty_terminal::vte::ansi::Rgb;
use iced::{Background, Color};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The background of terminals, panels and dialogs, which a color of the user's own replaces.
pub const GROUND: Shade = Shade::new(0x1d2025, 0x282c34, 0xfcfcfd);
/// Ordinary text, likewise.
pub const INK: Shade = Shade::new(0xc6cbd4, 0xc3c9d3, 0x30363f);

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

/// A color the user chose, as `0xRRGGBB`. It is typed and saved as `#rrggbb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OwnColor(u32);

impl OwnColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self((r as u32) << 16 | (g as u32) << 8 | b as u32)
    }

    pub const fn from_code(code: u32) -> Self {
        Self(code & 0xff_ff_ff)
    }

    /// Reads `#1d2025`, also without the sign, or the short `#fff`.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.trim().trim_start_matches('#');
        if !digits.chars().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        let code = u32::from_str_radix(digits, 16).ok()?;
        match digits.len() {
            6 => Some(Self(code)),
            3 => Some(Self(((code >> 8) * 0x11_00_00) | ((code >> 4 & 0xf) * 0x11_00) | ((code & 0xf) * 0x11))),
            _ => None,
        }
    }

    pub const fn rgb(self) -> Rgb {
        Rgb { r: (self.0 >> 16) as u8, g: (self.0 >> 8) as u8, b: self.0 as u8 }
    }

    pub fn color(self) -> Color {
        let Rgb { r, g, b } = self.rgb();
        Color::from_rgb8(r, g, b)
    }
}

impl From<Rgb> for OwnColor {
    fn from(color: Rgb) -> Self {
        Self::new(color.r, color.g, color.b)
    }
}

impl std::fmt::Display for OwnColor {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "#{:06x}", self.0)
    }
}

impl Serialize for OwnColor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// A color that cannot be read counts as none, so it does not cost the other settings.
fn readable_color<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<OwnColor>, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.as_deref().and_then(OwnColor::parse))
}

/// The colors the user set over a look's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnColors {
    #[serde(deserialize_with = "readable_color", skip_serializing_if = "Option::is_none")]
    pub background: Option<OwnColor>,
    #[serde(deserialize_with = "readable_color", skip_serializing_if = "Option::is_none")]
    pub text: Option<OwnColor>,
}

/// Every look has colors of its own, so a change of the theme still changes the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct LookColors {
    graphite: OwnColors,
    one_dark: OwnColors,
    light: OwnColors,
}

impl LookColors {
    pub fn of(&self, look: Look) -> OwnColors {
        match look {
            Look::Graphite => self.graphite,
            Look::OneDark => self.one_dark,
            Look::Light => self.light,
        }
    }

    pub fn of_mut(&mut self, look: Look) -> &mut OwnColors {
        match look {
            Look::Graphite => &mut self.graphite,
            Look::OneDark => &mut self.one_dark,
            Look::Light => &mut self.light,
        }
    }
}

/// Text with less contrast than this is not drawn in the color the user chose.
const LEAST_CONTRAST: f32 = 3.0;
/// With less than this, a background of the user's own gets black or white text.
const GOOD_CONTRAST: f32 = 4.5;
/// Colors whose channels lie no further apart are grays, which follow the background and the
/// text. The others, such as the accent, carry a meaning and stay.
const GRAY_SPREAD: u8 = 23;

/// What shades are drawn with: a look and the colors that replace its background and its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Paint {
    look: Look,
    /// The new background and text, unless both are the look's own.
    own: Option<(OwnColor, OwnColor)>,
}

fn brightness(color: Rgb) -> f32 {
    0.299 * f32::from(color.r) + 0.587 * f32::from(color.g) + 0.114 * f32::from(color.b)
}

impl Paint {
    pub const fn plain(look: Look) -> Self {
        Self { look, own: None }
    }

    /// The colors of a look with the user's own over them. The other shades come from a look
    /// that is as dark as the background, whichever was asked for.
    pub fn new(look: Look, own: OwnColors) -> Self {
        if own == OwnColors::default() {
            return Self::plain(look);
        }
        let ground = own.background.map_or(GROUND.rgb_in(look), OwnColor::rgb);
        let reads = |text: Rgb| contrast(text, ground);
        let dark = if look == Look::Light { Look::Graphite } else { look };
        let chosen = own.text.map(OwnColor::rgb).filter(|text| reads(*text) >= LEAST_CONTRAST);
        let on_light = match chosen {
            Some(text) => brightness(text) < brightness(ground),
            None => reads(INK.rgb_in(Look::Light)) > reads(INK.rgb_in(dark)),
        };
        let look = if on_light { Look::Light } else { dark };
        let usual = INK.rgb_in(look);
        let extreme = if on_light { Rgb { r: 0, g: 0, b: 0 } } else { Rgb { r: 255, g: 255, b: 255 } };
        let text = chosen.unwrap_or(if reads(usual) >= GOOD_CONTRAST { usual } else { extreme });
        Self { look, own: Some((ground.into(), text.into())) }
    }

    pub fn ground(self) -> OwnColor {
        self.own.map_or_else(|| GROUND.rgb_in(self.look).into(), |(ground, _)| ground)
    }

    pub fn ink(self) -> OwnColor {
        self.own.map_or_else(|| INK.rgb_in(self.look).into(), |(_, ink)| ink)
    }

    /// Whether text in this color is drawn on the background.
    pub fn can_read(self, text: OwnColor) -> bool {
        contrast(text.rgb(), self.ground().rgb()) >= LEAST_CONTRAST
    }

    /// A shade as it is drawn. A gray keeps its distance from the background or from the text,
    /// whichever it is near, as those two change.
    pub fn rgb(self, shade: Shade) -> Rgb {
        let color = shade.rgb_in(self.look);
        let Some((ground, ink)) = self.own else { return color };
        if !shade.is_gray_in(self.look) {
            return color;
        }
        let (old_ground, old_ink) = (GROUND.rgb_in(self.look), INK.rgb_in(self.look));
        let near_ink = ((brightness(color) - brightness(old_ground)) / (brightness(old_ink) - brightness(old_ground))).clamp(0.0, 1.0);
        // Close to black the same step is harder to see.
        let room = brightness(old_ground);
        let step = if self.look == Look::Light { 1.0 } else { 2.0 - (brightness(ground.rgb()) / room).min(1.0) };
        let channel = |color: u8, old_ground: u8, ground: u8, old_ink: u8, ink: u8| {
            let [color, old_ground, ground, old_ink, ink] = [color, old_ground, ground, old_ink, ink].map(f32::from);
            let (surface, text) = (ground + (color - old_ground) * step, ink + color - old_ink);
            (surface + (text - surface) * near_ink).round().clamp(0.0, 255.0) as u8
        };
        let (ground, ink) = (ground.rgb(), ink.rgb());
        Rgb {
            r: channel(color.r, old_ground.r, ground.r, old_ink.r, ink.r),
            g: channel(color.g, old_ground.g, ground.g, old_ink.g, ink.g),
            b: channel(color.b, old_ground.b, ground.b, old_ink.b, ink.b),
        }
    }

    pub fn color(self, shade: Shade) -> Color {
        OwnColor::from(self.rgb(shade)).color()
    }
}

thread_local! {
    /// What is being drawn with. The window is drawn by one thread, and each test has its own.
    static CURRENT: Cell<Paint> = const { Cell::new(Paint::plain(Look::Graphite)) };
}

/// The look whose shades are drawn: with a background of the user's own, the one that suits it.
pub fn current() -> Look {
    paint().look
}

/// Everything that decides what a shade looks like, for what is kept once drawn.
pub fn paint() -> Paint {
    CURRENT.get()
}

pub fn set(paint: Paint) {
    CURRENT.set(paint);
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

    /// Whether it follows the background and the text color the user sets.
    pub fn is_gray_in(self, look: Look) -> bool {
        let color = self.rgb_in(look);
        color.r.max(color.g).max(color.b) - color.r.min(color.g).min(color.b) <= GRAY_SPREAD
    }

    pub fn rgb(self) -> Rgb {
        paint().rgb(self)
    }

    pub fn color(self) -> Color {
        paint().color(self)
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
    let personalize = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    registry_number(windows_sys::Win32::System::Registry::HKEY_CURRENT_USER, personalize, "AppsUseLightTheme").map(|value| value != 0)
}

/// A number from Windows' registry.
#[cfg(windows)]
pub fn registry_number(root: windows_sys::Win32::System::Registry::HKEY, key: &str, name: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RRF_RT_REG_DWORD, RegGetValueW};
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (wide(key), wide(name));
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: both names end with a zero, and `size` tells how much `value` can take.
    let status = unsafe {
        RegGetValueW(root, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&raw mut value).cast(), &raw mut size)
    };
    (status == 0).then_some(value)
}

/// WCAG contrast between two colors, 1 to 21.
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
        set(Paint::plain(Look::Graphite));
        assert_eq!(shade.rgb(), Rgb { r: 1, g: 2, b: 3 });
        set(Paint::plain(Look::Light));
        assert_eq!(shade.rgb(), Rgb { r: 255, g: 254, b: 253 });
        assert_eq!(Color::from(shade), Color::from_rgb8(255, 254, 253));
        set(Paint::plain(Look::Graphite));
    }

    fn own(background: Option<u32>, text: Option<u32>) -> OwnColors {
        OwnColors { background: background.map(OwnColor), text: text.map(OwnColor) }
    }

    #[test]
    fn the_code_of_a_color_is_read_and_written() {
        assert_eq!(OwnColor::parse("#1d2025"), Some(OwnColor(0x1d2025)));
        assert_eq!(OwnColor::parse(" FFaa00 "), Some(OwnColor(0xffaa00)));
        assert_eq!(OwnColor::parse("#fa0"), Some(OwnColor(0xffaa00)));
        for wrong in ["", "#", "#12", "#12345", "blue", "#+12345", "#1d20250"] {
            assert_eq!(OwnColor::parse(wrong), None, "{wrong}");
        }
        assert_eq!(OwnColor(0x00_01_02).to_string(), "#000102");
    }

    #[test]
    fn a_wrong_color_in_the_settings_costs_nothing_else() {
        let read: LookColors = serde_json::from_str(r##"{"one-dark":{"background":"nonsense","text":"#ffffff"}}"##).expect("settings");
        assert_eq!(read.of(Look::OneDark), own(None, Some(0xffffff)));
        assert_eq!(read.of(Look::Light), OwnColors::default());
    }

    #[test]
    fn without_own_colors_a_shade_is_the_look_s() {
        for look in LOOKS {
            let same = Paint::new(look, own(Some(OwnColor::from(GROUND.rgb_in(look)).0), Some(OwnColor::from(INK.rgb_in(look)).0)));
            for shade in [GROUND, INK, Shade::new(0x9da4b0, 0xa3aab6, 0x535b67), Shade::new(0x3c424d, 0x4a5160, 0xc6ccd5)] {
                assert_eq!(same.rgb(shade), shade.rgb_in(look), "{look:?}");
            }
        }
    }

    #[test]
    fn text_reads_on_any_background() {
        let muted = Shade::new(0x9da4b0, 0xa3aab6, 0x535b67);
        let backgrounds = [0x000000, 0x002b36, 0x2e3440, 0x0f1c2e, 0x7f7f7f, 0xfdf6e3, 0xffffff, 0xff0000, 0x0000ff, 0x00ff00];
        for look in LOOKS {
            for background in backgrounds {
                let paint = Paint::new(look, own(Some(background), None));
                assert_eq!(paint.rgb(GROUND), OwnColor(background).rgb());
                let found = contrast(paint.rgb(INK), paint.rgb(GROUND));
                assert!(found >= 3.9, "{look:?} {background:06x}: {found}");
                let found = contrast(paint.rgb(muted), paint.rgb(GROUND));
                assert!(found >= 2.8, "{look:?} {background:06x}, muted: {found}");
            }
        }
    }

    #[test]
    fn text_that_cannot_be_read_is_not_drawn() {
        let paint = Paint::new(Look::Graphite, own(Some(0x000000), Some(0x111111)));
        assert_ne!(paint.ink(), OwnColor(0x111111));
        assert!(!paint.can_read(OwnColor(0x111111)));
        let paint = Paint::new(Look::Graphite, own(None, Some(0xa8d8a0)));
        assert_eq!((paint.ink(), paint.look), (OwnColor(0xa8d8a0), Look::Graphite));
    }

    #[test]
    fn the_other_shades_suit_the_background() {
        assert_eq!(Paint::new(Look::Graphite, own(Some(0xfdf6e3), None)).look, Look::Light);
        assert_eq!(Paint::new(Look::Light, own(Some(0x101010), None)).look, Look::Graphite);
        assert_eq!(Paint::new(Look::OneDark, own(Some(0x101010), None)).look, Look::OneDark);
        // The accent has a meaning, and stays.
        let accent = Shade::new(0x7ab4f5, 0x74b9f3, 0x1f5fbf);
        assert_eq!(Paint::new(Look::Graphite, own(Some(0x000000), None)).rgb(accent), accent.rgb_in(Look::Graphite));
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
