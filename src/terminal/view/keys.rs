//! Keyboard handling of the terminal widget.

use alacritty_terminal::term::TermMode;
use iced::advanced::clipboard::Kind;
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::key::Named;
use iced::keyboard::{self, Key};

use super::{Action, State};
use crate::terminal::Terminal;
use crate::terminal::input::{KeyPress, Shortcut, copies_elsewhere, encode_key, encode_paste, shortcut};

impl State {
    pub(super) fn handle_key(
        &mut self,
        terminal: &Terminal,
        event: &keyboard::Event,
        preview_selected: bool,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Action>,
    ) {
        let keyboard::Event::KeyPressed { key, physical_key, modifiers, text, .. } = event else {
            if let keyboard::Event::ModifiersChanged(modifiers) = event {
                self.modifiers = *modifiers;
            }
            return;
        };
        let press = KeyPress {
            key,
            physical: *physical_key,
            modifiers: *modifiers,
            text: text.as_deref(),
        };
        let mode = terminal.mode();

        // The preview's selection is the newest, as a press here would have ended it: the preview
        // copies it, and the program is not interrupted.
        if preview_selected && copies_elsewhere(&press) {
            shell.capture_event();
            return;
        }
        match shortcut(&press) {
            Some(Shortcut::Copy) => {
                if let Some(text) = terminal.selected_text() {
                    clipboard.write(Kind::Standard, text);
                }
            }
            Some(Shortcut::Paste) => {
                if let Some(text) = clipboard.read(Kind::Standard) {
                    shell.publish(Action::Input(encode_paste(&text, mode)));
                }
            }
            Some(other) => shell.publish(Action::Shortcut(other)),
            None => {
                if let Some(lines) = history_page(key, *modifiers, mode, terminal) {
                    shell.publish(Action::Scroll(lines));
                } else if let Some(bytes) = encode_key(&press, mode) {
                    shell.publish(Action::Input(bytes));
                } else {
                    return;
                }
            }
        }
        shell.capture_event();
    }
}

/// Shift+PageUp/PageDown browses history, except in full-screen programs.
fn history_page(key: &Key, modifiers: keyboard::Modifiers, mode: TermMode, terminal: &Terminal) -> Option<i32> {
    if !modifiers.shift() || mode.contains(TermMode::ALT_SCREEN) {
        return None;
    }
    let page = i32::from(terminal.size().lines);
    match key {
        Key::Named(Named::PageUp) => Some(page),
        Key::Named(Named::PageDown) => Some(-page),
        _ => None,
    }
}
