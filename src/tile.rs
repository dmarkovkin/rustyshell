//! What tells a workspace apart at a glance: a color, and two letters of its name.

use serde::{Deserialize, Serialize};

use crate::look::Shade;

/// The most letters a tile holds.
pub const LETTERS: usize = 2;

/// The color of a tile. None of them looks like the amber and the red that ask for attention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Hue {
    Blue,
    Brown,
    Violet,
    Green,
    Pink,
    Teal,
    Olive,
    Slate,
}

impl Hue {
    /// In the order they are given out, in which those next to each other differ the most.
    pub const ALL: [Self; 8] = [Self::Blue, Self::Brown, Self::Violet, Self::Green, Self::Pink, Self::Teal, Self::Olive, Self::Slate];

    /// The color of the tile itself.
    pub const fn ground(self) -> Shade {
        match self {
            Self::Blue => Shade::new(0x26405f, 0x2b4666, 0xcfe1fa),
            Self::Brown => Shade::new(0x4f3d2c, 0x554433, 0xecdac6),
            Self::Violet => Shade::new(0x43356a, 0x493b70, 0xdfd6f8),
            Self::Green => Shade::new(0x2c4a2e, 0x325034, 0xd0ebc8),
            Self::Pink => Shade::new(0x5a2f55, 0x60355b, 0xf5d4ee),
            Self::Teal => Shade::new(0x1d4a4c, 0x235052, 0xc6e8e8),
            Self::Olive => Shade::new(0x454a22, 0x4b5028, 0xe1e5b0),
            Self::Slate => Shade::new(0x344259, 0x3a4860, 0xcbd7e8),
        }
    }

    /// The color of its letters.
    pub const fn ink(self) -> Shade {
        match self {
            Self::Blue => Shade::new(0xa9cdf7, 0xa9cdf7, 0x1d4a86),
            Self::Brown => Shade::new(0xe0c3a0, 0xe0c3a0, 0x6b4420),
            Self::Violet => Shade::new(0xcdbdf7, 0xcdbdf7, 0x4b3394),
            Self::Green => Shade::new(0xa9dba4, 0xa9dba4, 0x245a26),
            Self::Pink => Shade::new(0xefb3e4, 0xefb3e4, 0x7a2a6c),
            Self::Teal => Shade::new(0x96dcdc, 0x96dcdc, 0x125557),
            Self::Olive => Shade::new(0xd3d98f, 0xd3d98f, 0x4f5410),
            Self::Slate => Shade::new(0xbfcee4, 0xbfcee4, 0x33455f),
        }
    }

    /// The color for a new tile between two others: unlike either, and the least used so far.
    pub fn pick(used: &[Self], beside: [Option<Self>; 2]) -> Self {
        let free = Self::ALL.into_iter().filter(|hue| !beside.contains(&Some(*hue)));
        free.min_by_key(|hue| used.iter().filter(|other| *other == hue).count()).unwrap_or(Self::Blue)
    }
}

/// The parts of a name: `billing-api` and `billingApi` both have two.
fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut before = None;
    for letter in name.chars() {
        let begins = letter.is_uppercase() && before.is_some_and(char::is_lowercase);
        if !letter.is_alphanumeric() || begins {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| letter.is_alphanumeric()) {
            word.push(letter);
        }
        before = Some(letter);
    }
    words.retain(|word| !word.is_empty());
    words
}

/// The letters a name gives: the first of its first two words, or the first two of its only
/// one. A bookmark goes by its server, and a bare address by its last number.
pub fn letters_of(name: &str) -> String {
    let words = words(name.rsplit('@').next().unwrap_or(name));
    let numbers = !words.is_empty() && words.iter().all(|word| word.chars().all(|letter| letter.is_ascii_digit()));
    let letters: String = match words.as_slice() {
        [.., last] if numbers => last.chars().skip(last.chars().count().saturating_sub(LETTERS)).collect(),
        [first, second, ..] => first.chars().take(1).chain(second.chars().take(1)).collect(),
        [only] => only.chars().take(LETTERS).collect(),
        [] => name.trim().chars().take(LETTERS).collect(),
    };
    capital(&letters)
}

/// What the user typed for a tile's letters, as it shows. Nothing typed leaves it to the name.
pub fn typed_letters(text: &str) -> Option<String> {
    let letters = capital(text.trim());
    (!letters.is_empty()).then_some(letters)
}

/// Capital letters, no more than a tile holds: some letters have a longer capital form.
fn capital(letters: &str) -> String {
    letters.to_uppercase().chars().take(LETTERS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::{LOOKS, contrast};

    #[test]
    fn a_name_gives_its_letters() {
        let cases = [
            ("billing-api", "BA"),
            ("infra", "IN"),
            ("designTokens", "DT"),
            ("my cool project", "MC"),
            ("x", "X"),
            ("API", "AP"),
            (".config", "CO"),
            ("блог", "БЛ"),
            ("me@build-server", "BS"),
            ("root@10.0.0.128", "28"),
            ("...", ".."),
            ("", ""),
        ];
        for (name, letters) in cases {
            assert_eq!(letters_of(name), letters, "{name}");
        }
    }

    #[test]
    fn typed_letters_are_capital_and_few() {
        assert_eq!(typed_letters(" abc "), Some("AB".to_owned()));
        assert_eq!(typed_letters("ß"), Some("SS".to_owned()));
        assert_eq!(typed_letters("  "), None);
    }

    #[test]
    fn every_color_is_given_out_before_one_repeats() {
        let mut given: Vec<Hue> = Vec::new();
        for _ in 0..20 {
            given.push(Hue::pick(&given, [given.last().copied(), None]));
        }
        assert_eq!(given[..8], Hue::ALL);
        assert!(given.windows(2).all(|pair| pair[0] != pair[1]), "{given:?}");
        assert_eq!(Hue::pick(&[], [Some(Hue::Blue), Some(Hue::Brown)]), Hue::Violet);
    }

    #[test]
    fn letters_are_readable_in_every_look_and_keep_their_color() {
        for look in LOOKS {
            for hue in Hue::ALL {
                let (ground, ink) = (hue.ground().rgb_in(look), hue.ink().rgb_in(look));
                assert!(contrast(ink, ground) >= 5.5, "{look:?}, {hue:?}: {}", contrast(ink, ground));
                // A gray would follow the background the user sets, away from its other half.
                assert!(!hue.ground().is_gray_in(look) && !hue.ink().is_gray_in(look), "{look:?}, {hue:?}");
            }
        }
    }
}
