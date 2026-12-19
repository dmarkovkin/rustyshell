//! Translates keys and pasted text into the bytes a terminal program expects.

use alacritty_terminal::term::TermMode;
use iced::keyboard::key::{Named, Physical};
use iced::keyboard::{Key, Modifiers};

const ESC: u8 = 0x1b;

/// A key press as delivered by the window system.
pub struct KeyPress<'a> {
    pub key: &'a Key,
    pub physical: Physical,
    pub modifiers: Modifiers,
    pub text: Option<&'a str>,
}

/// Key combinations the application handles itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Copy,
    Paste,
    NewTab,
    CloseTab,
    NextTab,
    PreviousTab,
    NextWorkspace,
    PreviousWorkspace,
    ToggleFiles,
    Search,
    Commands,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

/// Whether a press copies a selection outside the terminal: the copy shortcut, or Ctrl+C, which
/// the terminal itself passes on as an interrupt.
pub fn copies_elsewhere(press: &KeyPress<'_>) -> bool {
    let modifiers = press.modifiers;
    let ctrl_c = modifiers.control()
        && !modifiers.shift()
        && !modifiers.alt()
        && press.key.to_latin(press.physical).is_some_and(|key| key.eq_ignore_ascii_case(&'c'));
    ctrl_c || shortcut(press) == Some(Shortcut::Copy)
}

/// Finds the shortcut for a key press. Each one needs a modifier, so plain typing never matches.
pub fn shortcut(press: &KeyPress<'_>) -> Option<Shortcut> {
    let modifiers = press.modifiers;
    if matches!(press.key, Key::Named(Named::Insert)) && !modifiers.alt() {
        match (modifiers.control(), modifiers.shift()) {
            (true, false) => return Some(Shortcut::Copy),
            (false, true) => return Some(Shortcut::Paste),
            _ => {}
        }
    }
    if !modifiers.control() || modifiers.alt() {
        return None;
    }
    if matches!(press.key, Key::Named(Named::Tab)) {
        return Some(if modifiers.shift() { Shortcut::PreviousTab } else { Shortcut::NextTab });
    }
    if !modifiers.shift() {
        // Ctrl+V pastes, so programs no longer receive it as a control character.
        let paste = press.key.to_latin(press.physical).is_some_and(|key| key.eq_ignore_ascii_case(&'v'));
        return paste.then_some(Shortcut::Paste);
    }
    match press.key {
        Key::Named(Named::PageDown) => return Some(Shortcut::NextWorkspace),
        Key::Named(Named::PageUp) => return Some(Shortcut::PreviousWorkspace),
        _ => {}
    }
    match press.key.to_latin(press.physical)?.to_ascii_lowercase() {
        'c' => Some(Shortcut::Copy),
        'v' => Some(Shortcut::Paste),
        't' => Some(Shortcut::NewTab),
        'w' => Some(Shortcut::CloseTab),
        'e' => Some(Shortcut::ToggleFiles),
        'f' => Some(Shortcut::Search),
        'p' => Some(Shortcut::Commands),
        '=' | '+' => Some(Shortcut::ZoomIn),
        '-' | '_' => Some(Shortcut::ZoomOut),
        '0' | ')' => Some(Shortcut::ZoomReset),
        _ => None,
    }
}

/// Bytes to send for a key press, or `None` when the key produces no input.
pub fn encode_key(press: &KeyPress<'_>, mode: TermMode) -> Option<Vec<u8>> {
    match press.key {
        Key::Named(named) => encode_named(*named, press.modifiers, mode),
        Key::Character(_) => encode_character(press),
        Key::Unidentified => None,
    }
}

fn encode_character(press: &KeyPress<'_>) -> Option<Vec<u8>> {
    let modifiers = press.modifiers;
    if modifiers.control() {
        // The Latin letter keeps Ctrl shortcuts working on Cyrillic layouts.
        let latin = press.key.to_latin(press.physical)?;
        let code = control_code(latin)?;
        return Some(with_alt(vec![code], modifiers));
    }
    let text = press.text?;
    Some(with_alt(text.as_bytes().to_vec(), modifiers))
}

fn control_code(key: char) -> Option<u8> {
    match key.to_ascii_uppercase() {
        ' ' | '2' | '@' => Some(0),
        key @ ('A'..='Z' | '[' | '\\' | ']' | '^' | '_') => Some(key as u8 - b'@'),
        '3' => Some(0x1b),
        '4' => Some(0x1c),
        '5' => Some(0x1d),
        '6' => Some(0x1e),
        '7' | '/' => Some(0x1f),
        '8' | '?' => Some(0x7f),
        _ => None,
    }
}

fn with_alt(mut bytes: Vec<u8>, modifiers: Modifiers) -> Vec<u8> {
    if modifiers.alt() {
        bytes.insert(0, ESC);
    }
    bytes
}

fn encode_named(key: Named, modifiers: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    let application = mode.contains(TermMode::APP_CURSOR);
    let bytes = match key {
        // Shift and Ctrl with Enter start a new line, as Alt does: agents such as Claude Code, zsh
        // and fish read ESC Enter that way, while a plain Enter would submit.
        Named::Enter if modifiers.shift() || modifiers.control() => vec![ESC, b'\r'],
        Named::Enter => with_alt(b"\r".to_vec(), modifiers),
        Named::Escape => with_alt(vec![ESC], modifiers),
        Named::Space if modifiers.control() => with_alt(vec![0], modifiers),
        Named::Space => with_alt(b" ".to_vec(), modifiers),
        Named::Backspace if modifiers.control() => with_alt(vec![0x08], modifiers),
        Named::Backspace => with_alt(vec![0x7f], modifiers),
        Named::Tab if modifiers.shift() => b"\x1b[Z".to_vec(),
        Named::Tab => with_alt(b"\t".to_vec(), modifiers),
        Named::ArrowUp => cursor_key(b'A', modifiers, application),
        Named::ArrowDown => cursor_key(b'B', modifiers, application),
        Named::ArrowRight => cursor_key(b'C', modifiers, application),
        Named::ArrowLeft => cursor_key(b'D', modifiers, application),
        Named::Home => cursor_key(b'H', modifiers, application),
        Named::End => cursor_key(b'F', modifiers, application),
        Named::Insert => tilde_key(2, modifiers),
        Named::Delete => tilde_key(3, modifiers),
        Named::PageUp => tilde_key(5, modifiers),
        Named::PageDown => tilde_key(6, modifiers),
        Named::F1 => function_key(b'P', modifiers),
        Named::F2 => function_key(b'Q', modifiers),
        Named::F3 => function_key(b'R', modifiers),
        Named::F4 => function_key(b'S', modifiers),
        Named::F5 => tilde_key(15, modifiers),
        Named::F6 => tilde_key(17, modifiers),
        Named::F7 => tilde_key(18, modifiers),
        Named::F8 => tilde_key(19, modifiers),
        Named::F9 => tilde_key(20, modifiers),
        Named::F10 => tilde_key(21, modifiers),
        Named::F11 => tilde_key(23, modifiers),
        Named::F12 => tilde_key(24, modifiers),
        _ => return None,
    };
    Some(bytes)
}

/// The xterm modifier parameter, or `None` without modifiers.
fn modifier_parameter(modifiers: Modifiers) -> Option<u8> {
    let bits = u8::from(modifiers.shift())
        + 2 * u8::from(modifiers.alt())
        + 4 * u8::from(modifiers.control());
    (bits != 0).then_some(bits + 1)
}

fn cursor_key(letter: u8, modifiers: Modifiers, application: bool) -> Vec<u8> {
    match modifier_parameter(modifiers) {
        Some(parameter) => format!("\x1b[1;{parameter}{}", letter as char).into_bytes(),
        None if application => vec![ESC, b'O', letter],
        None => vec![ESC, b'[', letter],
    }
}

fn function_key(letter: u8, modifiers: Modifiers) -> Vec<u8> {
    match modifier_parameter(modifiers) {
        Some(parameter) => format!("\x1b[1;{parameter}{}", letter as char).into_bytes(),
        None => vec![ESC, b'O', letter],
    }
}

fn tilde_key(code: u8, modifiers: Modifiers) -> Vec<u8> {
    match modifier_parameter(modifiers) {
        Some(parameter) => format!("\x1b[{code};{parameter}~").into_bytes(),
        None => format!("\x1b[{code}~").into_bytes(),
    }
}

/// Prepares clipboard text for the terminal.
///
/// Escape bytes are dropped so pasted text cannot end bracketed paste early and
/// run commands. Without bracketed paste, newlines become Enter presses.
pub fn encode_paste(text: &str, mode: TermMode) -> Vec<u8> {
    let clean = text.replace('\x1b', "");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        return [b"\x1b[200~", clean.as_bytes(), b"\x1b[201~"].concat();
    }
    clean.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::key::Code;

    fn press(key: &Key, physical: Code, modifiers: Modifiers, text: Option<&str>) -> Option<Vec<u8>> {
        let press = KeyPress { key, physical: Physical::Code(physical), modifiers, text };
        encode_key(&press, TermMode::empty())
    }

    fn character(value: &str) -> Key {
        Key::Character(value.into())
    }

    #[test]
    fn shortcuts_work_on_a_cyrillic_layout() {
        let key = character("е");
        let modifiers = Modifiers::CTRL | Modifiers::SHIFT;
        let press = KeyPress { key: &key, physical: Physical::Code(Code::KeyT), modifiers, text: None };
        assert_eq!(shortcut(&press), Some(Shortcut::NewTab));
    }

    fn shortcut_of(key: &Key, code: Code, modifiers: Modifiers) -> Option<Shortcut> {
        shortcut(&KeyPress { key, physical: Physical::Code(code), modifiers, text: None })
    }

    #[test]
    fn ctrl_c_copies_elsewhere_on_both_layouts() {
        let copies = |key: &Key, code: Code, modifiers: Modifiers| {
            copies_elsewhere(&KeyPress { key, physical: Physical::Code(code), modifiers, text: None })
        };
        assert!(copies(&character("c"), Code::KeyC, Modifiers::CTRL));
        assert!(copies(&character("с"), Code::KeyC, Modifiers::CTRL));
        assert!(copies(&character("C"), Code::KeyC, Modifiers::CTRL | Modifiers::SHIFT));
        assert!(copies(&Key::Named(Named::Insert), Code::Insert, Modifiers::CTRL));
        assert!(!copies(&character("c"), Code::KeyC, Modifiers::CTRL | Modifiers::ALT));
        assert!(!copies(&character("c"), Code::KeyC, Modifiers::empty()));
    }

    #[test]
    fn ctrl_v_pastes_on_both_layouts() {
        let paste = Some(Shortcut::Paste);
        assert_eq!(shortcut_of(&character("v"), Code::KeyV, Modifiers::CTRL), paste);
        assert_eq!(shortcut_of(&character("м"), Code::KeyV, Modifiers::CTRL), paste);
    }

    #[test]
    fn ctrl_insert_copies_and_shift_insert_pastes() {
        let insert = Key::Named(Named::Insert);
        assert_eq!(shortcut_of(&insert, Code::Insert, Modifiers::CTRL), Some(Shortcut::Copy));
        assert_eq!(shortcut_of(&insert, Code::Insert, Modifiers::SHIFT), Some(Shortcut::Paste));
    }

    #[test]
    fn plain_insert_stays_with_the_program() {
        let insert = Key::Named(Named::Insert);
        assert_eq!(shortcut_of(&insert, Code::Insert, Modifiers::empty()), None);
        let press = KeyPress {
            key: &insert,
            physical: Physical::Code(Code::Insert),
            modifiers: Modifiers::empty(),
            text: None,
        };
        assert_eq!(encode_key(&press, TermMode::empty()), Some(b"\x1b[2~".to_vec()));
    }

    #[test]
    fn plain_ctrl_letters_stay_with_the_program() {
        let key = character("c");
        let press = KeyPress {
            key: &key,
            physical: Physical::Code(Code::KeyC),
            modifiers: Modifiers::CTRL,
            text: None,
        };
        assert_eq!(shortcut(&press), None);
    }

    #[test]
    fn shift_and_ctrl_enter_start_a_new_line_instead_of_submitting() {
        let enter = Key::Named(Named::Enter);
        for modifiers in [Modifiers::SHIFT, Modifiers::CTRL, Modifiers::ALT] {
            assert_eq!(press(&enter, Code::Enter, modifiers, None), Some(b"\x1b\r".to_vec()), "{modifiers:?}");
        }
        assert_eq!(press(&enter, Code::Enter, Modifiers::empty(), None), Some(b"\r".to_vec()));
    }

    #[test]
    fn ctrl_tab_cycles_tabs() {
        let key = Key::Named(Named::Tab);
        let physical = Physical::Code(Code::Tab);
        let next = KeyPress { key: &key, physical, modifiers: Modifiers::CTRL, text: None };
        assert_eq!(shortcut(&next), Some(Shortcut::NextTab));
        let modifiers = Modifiers::CTRL | Modifiers::SHIFT;
        let previous = KeyPress { key: &key, physical, modifiers, text: None };
        assert_eq!(shortcut(&previous), Some(Shortcut::PreviousTab));
    }

    #[test]
    fn sends_cyrillic_text_as_utf8() {
        let bytes = press(&character("ф"), Code::KeyA, Modifiers::empty(), Some("ф"));
        assert_eq!(bytes, Some("ф".as_bytes().to_vec()));
    }

    #[test]
    fn ctrl_c_works_on_a_cyrillic_layout() {
        let bytes = press(&character("с"), Code::KeyC, Modifiers::CTRL, None);
        assert_eq!(bytes, Some(vec![3]));
    }

    #[test]
    fn alt_prefixes_escape() {
        let bytes = press(&character("b"), Code::KeyB, Modifiers::ALT, Some("b"));
        assert_eq!(bytes, Some(vec![ESC, b'b']));
    }

    #[test]
    fn arrows_follow_application_cursor_mode() {
        let up = |mode| encode_named(Named::ArrowUp, Modifiers::empty(), mode);
        assert_eq!(up(TermMode::empty()), Some(b"\x1b[A".to_vec()));
        assert_eq!(up(TermMode::APP_CURSOR), Some(b"\x1bOA".to_vec()));
    }

    #[test]
    fn modified_keys_use_xterm_parameters() {
        let right = encode_named(Named::ArrowRight, Modifiers::CTRL, TermMode::empty());
        assert_eq!(right, Some(b"\x1b[1;5C".to_vec()));
        let delete = encode_named(Named::Delete, Modifiers::SHIFT, TermMode::empty());
        assert_eq!(delete, Some(b"\x1b[3;2~".to_vec()));
    }

    #[test]
    fn bracketed_paste_cannot_be_escaped_by_the_clipboard() {
        let bytes = encode_paste("a\x1b[201~rm -rf /\n", TermMode::BRACKETED_PASTE);
        assert_eq!(bytes, b"\x1b[200~a[201~rm -rf /\n\x1b[201~".to_vec());
    }

    #[test]
    fn plain_paste_turns_newlines_into_enter() {
        assert_eq!(encode_paste("a\r\nb\nc", TermMode::empty()), b"a\rb\rc".to_vec());
    }
}
