//! Encodes mouse events for programs that asked to receive them.

use alacritty_terminal::term::TermMode;
use iced::keyboard::Modifiers;

/// Button codes of the xterm mouse protocol.
pub const LEFT: u8 = 0;
pub const MIDDLE: u8 = 1;
pub const RIGHT: u8 = 2;
pub const NO_BUTTON: u8 = 3;
pub const WHEEL_UP: u8 = 64;
pub const WHEEL_DOWN: u8 = 65;

const MOTION: u8 = 32;
/// The legacy encoding stores a coordinate in one byte, offset by 32.
const LEGACY_LIMIT: usize = 222;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Press,
    Release,
    Motion,
}

#[derive(Debug, Clone, Copy)]
pub struct Report {
    pub button: u8,
    pub kind: Kind,
    pub column: usize,
    pub row: usize,
    pub modifiers: Modifiers,
}

/// Whether a program wants this motion: drags with `MOUSE_DRAG`, all of it with `MOUSE_MOTION`.
pub fn wants_motion(mode: TermMode, button: Option<u8>) -> bool {
    mode.contains(TermMode::MOUSE_MOTION)
        || (button.is_some() && mode.contains(TermMode::MOUSE_DRAG))
}

pub fn encode(report: Report, mode: TermMode) -> Option<Vec<u8>> {
    let modifiers = u8::from(report.modifiers.shift()) * 4
        + u8::from(report.modifiers.alt()) * 8
        + u8::from(report.modifiers.control()) * 16;
    let motion = if report.kind == Kind::Motion { MOTION } else { 0 };
    let code = report.button + modifiers + motion;

    if mode.contains(TermMode::SGR_MOUSE) {
        let suffix = if report.kind == Kind::Release { 'm' } else { 'M' };
        let (column, row) = (report.column + 1, report.row + 1);
        return Some(format!("\x1b[<{code};{column};{row}{suffix}").into_bytes());
    }
    if report.column > LEGACY_LIMIT || report.row > LEGACY_LIMIT {
        return None;
    }
    // The legacy encoding cannot say which button was released.
    let code = if report.kind == Kind::Release { NO_BUTTON + modifiers } else { code };
    let position = |value: usize| value as u8 + 33;
    Some(vec![0x1b, b'[', b'M', code + 32, position(report.column), position(report.row)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(button: u8, kind: Kind) -> Report {
        Report { button, kind, column: 4, row: 9, modifiers: Modifiers::empty() }
    }

    #[test]
    fn sgr_reports_press_and_release() {
        let press = encode(report(LEFT, Kind::Press), TermMode::SGR_MOUSE);
        assert_eq!(press, Some(b"\x1b[<0;5;10M".to_vec()));
        let release = encode(report(RIGHT, Kind::Release), TermMode::SGR_MOUSE);
        assert_eq!(release, Some(b"\x1b[<2;5;10m".to_vec()));
    }

    #[test]
    fn motion_and_modifiers_add_to_the_code() {
        let mut drag = report(LEFT, Kind::Motion);
        drag.modifiers = Modifiers::CTRL;
        assert_eq!(encode(drag, TermMode::SGR_MOUSE), Some(b"\x1b[<48;5;10M".to_vec()));
    }

    #[test]
    fn legacy_encoding_offsets_every_byte() {
        let bytes = encode(report(LEFT, Kind::Press), TermMode::empty());
        assert_eq!(bytes, Some(vec![0x1b, b'[', b'M', 32, 37, 42]));
        let release = encode(report(LEFT, Kind::Release), TermMode::empty());
        assert_eq!(release, Some(vec![0x1b, b'[', b'M', 35, 37, 42]));
    }

    #[test]
    fn legacy_encoding_skips_positions_it_cannot_express() {
        let mut far = report(LEFT, Kind::Press);
        far.column = 300;
        assert_eq!(encode(far, TermMode::empty()), None);
        assert!(encode(far, TermMode::SGR_MOUSE).is_some());
    }

    #[test]
    fn motion_is_sent_only_when_requested() {
        assert!(!wants_motion(TermMode::MOUSE_REPORT_CLICK, Some(LEFT)));
        assert!(wants_motion(TermMode::MOUSE_DRAG, Some(LEFT)));
        assert!(!wants_motion(TermMode::MOUSE_DRAG, None));
        assert!(wants_motion(TermMode::MOUSE_MOTION, None));
    }
}
