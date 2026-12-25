//! Mouse handling: selection, links, wheel, and reports to programs.

use alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::SelectionType;
use alacritty_terminal::term::TermMode;
use iced::advanced::clipboard::Kind as Clipboards;
use iced::advanced::{Clipboard, Shell};
use iced::advanced::mouse::{Click, click};
use iced::mouse::{self, Button, ScrollDelta};
use iced::{Point, Rectangle};

use super::{Action, State, grid_origin};
use crate::terminal::Terminal;
use crate::terminal::input::encode_paste;
use crate::terminal::links::link_at;
use crate::terminal::paths::path_at;
use crate::terminal::mouse::{self as report, Kind, Report, encode, wants_motion};

const WHEEL_LINES: f32 = 3.0;

/// A cell under the pointer, in viewport coordinates.
#[derive(Clone, Copy)]
struct Cell {
    column: usize,
    row: usize,
    side: Side,
}

fn button_code(button: Button) -> Option<u8> {
    match button {
        Button::Left => Some(report::LEFT),
        Button::Middle => Some(report::MIDDLE),
        Button::Right => Some(report::RIGHT),
        _ => None,
    }
}

fn grid_point(terminal: &Terminal, cell: Cell) -> GridPoint {
    let offset = terminal.with_term(|term| term.grid().display_offset()) as i32;
    GridPoint::new(Line(cell.row as i32 - offset), Column(cell.column))
}

impl State {
    fn cell_at(&self, terminal: &Terminal, origin: Point, position: Point) -> Cell {
        let size = terminal.size();
        let locate = |distance: f32, unit: f32, count: u16| {
            let index = (distance / unit).floor().max(0.0) as usize;
            index.min(usize::from(count) - 1)
        };
        let x = position.x - origin.x;
        let column = locate(x, self.cell.width, size.columns);
        let right_half = x - column as f32 * self.cell.width > self.cell.width / 2.0;
        Cell {
            column,
            row: locate(position.y - origin.y, self.cell.height, size.lines),
            side: if right_half { Side::Right } else { Side::Left },
        }
    }

    /// Programs get the mouse when they ask for it. Shift keeps it for selection.
    fn reporting(&self, mode: TermMode) -> bool {
        mode.intersects(TermMode::MOUSE_MODE) && !self.modifiers.shift()
    }

    fn report(&self, shell: &mut Shell<'_, Action>, mode: TermMode, button: u8, kind: Kind, cell: Cell) {
        let event = Report {
            button,
            kind,
            column: cell.column,
            row: cell.row,
            modifiers: self.modifiers,
        };
        if let Some(bytes) = encode(event, mode) {
            shell.publish(Action::Send(bytes));
        }
    }

    pub(super) fn handle_mouse(
        &mut self,
        terminal: &Terminal,
        event: &mouse::Event,
        cursor: mouse::Cursor,
        bounds: Rectangle,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Action>,
    ) {
        let origin = grid_origin(bounds);
        let over = cursor.position_over(bounds);
        match event {
            mouse::Event::ButtonPressed(button) => {
                if let Some(position) = over {
                    let cell = self.cell_at(terminal, origin, position);
                    self.press(terminal, *button, position, cell, clipboard, shell);
                }
            }
            mouse::Event::ButtonReleased(button) => {
                let cell = cursor.position().map(|at| self.cell_at(terminal, origin, at));
                self.release(terminal, *button, cell, clipboard, shell);
            }
            mouse::Event::CursorMoved { .. } => {
                if let Some(position) = cursor.position() {
                    let cell = self.cell_at(terminal, origin, position);
                    self.motion(terminal, cell, shell);
                }
                self.refresh_link(terminal, origin, over, shell);
            }
            mouse::Event::WheelScrolled { delta } => {
                if let Some(position) = over {
                    let cell = self.cell_at(terminal, origin, position);
                    self.wheel(terminal, *delta, cell, shell);
                }
            }
            _ => {}
        }
    }

    fn press(
        &mut self,
        terminal: &Terminal,
        button: Button,
        position: Point,
        cell: Cell,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Action>,
    ) {
        shell.publish(Action::Focus);
        let mode = terminal.mode();
        if button == Button::Left && self.modifiers.control() {
            let point = grid_point(terminal, cell);
            if let Some(link) = terminal.with_term(|term| link_at(term, point)) {
                shell.publish(Action::OpenLink(link.uri));
                shell.capture_event();
                return;
            }
            if let Some(path) = terminal.with_term(|term| path_at(term, point)) {
                shell.publish(Action::OpenPath(path));
                shell.capture_event();
                return;
            }
        }
        if self.reporting(mode) {
            if let Some(code) = button_code(button) {
                self.reported_button = Some(code);
                self.reported_cell = Some((cell.column, cell.row));
                self.report(shell, mode, code, Kind::Press, cell);
            }
        } else if button == Button::Left {
            let click = Click::new(position, button, self.click);
            self.click = Some(click);
            let kind = match click.kind() {
                click::Kind::Single => SelectionType::Simple,
                click::Kind::Double => SelectionType::Semantic,
                click::Kind::Triple => SelectionType::Lines,
            };
            terminal.start_selection(kind, grid_point(terminal, cell), cell.side);
            self.selecting = true;
            shell.request_redraw();
        } else if button == Button::Middle
            && let Some(text) = clipboard.read(Clipboards::Primary)
        {
            shell.publish(Action::Input(encode_paste(&text, mode)));
        }
        shell.capture_event();
    }

    fn release(
        &mut self,
        terminal: &Terminal,
        button: Button,
        cell: Option<Cell>,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Action>,
    ) {
        if let Some(code) = self.reported_button.filter(|&code| button_code(button) == Some(code)) {
            self.reported_button = None;
            if let Some(cell) = cell {
                self.report(shell, terminal.mode(), code, Kind::Release, cell);
            }
        } else if button == Button::Left && self.selecting {
            self.selecting = false;
            if let Some(text) = terminal.finish_selection() {
                clipboard.write(Clipboards::Primary, text);
            }
            shell.request_redraw();
        }
    }

    fn motion(&mut self, terminal: &Terminal, cell: Cell, shell: &mut Shell<'_, Action>) {
        if self.selecting {
            terminal.extend_selection(grid_point(terminal, cell), cell.side);
            shell.request_redraw();
            return;
        }
        let mode = terminal.mode();
        let moved = self.reported_cell != Some((cell.column, cell.row));
        if self.reporting(mode) && moved && wants_motion(mode, self.reported_button) {
            self.reported_cell = Some((cell.column, cell.row));
            let button = self.reported_button.unwrap_or(report::NO_BUTTON);
            self.report(shell, mode, button, Kind::Motion, cell);
        }
    }

    fn wheel(&mut self, terminal: &Terminal, delta: ScrollDelta, cell: Cell, shell: &mut Shell<'_, Action>) {
        let lines = match delta {
            ScrollDelta::Lines { y, .. } => y * WHEEL_LINES,
            ScrollDelta::Pixels { y, .. } => y / self.cell.height,
        };
        self.wheel += lines;
        let whole = self.wheel.trunc() as i32;
        if whole == 0 {
            return;
        }
        self.wheel -= whole as f32;

        let mode = terminal.mode();
        if self.reporting(mode) {
            let button = if whole > 0 { report::WHEEL_UP } else { report::WHEEL_DOWN };
            for _ in 0..whole.unsigned_abs() {
                self.report(shell, mode, button, Kind::Press, cell);
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) && !mode.intersects(TermMode::MOUSE_MODE) {
            // Full-screen programs without mouse support expect arrow keys. One that asked for the
            // mouse does not, and Shift only keeps the wheel from it: an agent would take the
            // arrows for a walk through what was typed before.
            let arrow: &[u8] = if whole > 0 { b"\x1bOA" } else { b"\x1bOB" };
            shell.publish(Action::Send(arrow.repeat(whole.unsigned_abs() as usize)));
        } else {
            shell.publish(Action::Scroll(whole));
        }
    }

    /// Tracks the link under the pointer while Ctrl is held.
    pub(super) fn refresh_link(
        &mut self,
        terminal: &Terminal,
        origin: Point,
        over: Option<Point>,
        shell: &mut Shell<'_, Action>,
    ) {
        let link = over.filter(|_| self.modifiers.control()).and_then(|position| {
            let point = grid_point(terminal, self.cell_at(terminal, origin, position));
            terminal.with_term(|term| link_at(term, point))
        });
        if link != self.link {
            self.link = link;
            shell.request_redraw();
        }
    }
}
