//! A terminal reached from another thread, as the link channel does: its text can be read and
//! input sent, without the window's involvement.

use std::sync::Arc;

use alacritty_terminal::Term;
use alacritty_terminal::event_loop::{EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;

use super::input::encode_paste;
use super::{Listener, Terminal};
use crate::activity::Activity;

#[derive(Clone)]
pub struct TerminalHandle {
    term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    activity: Arc<Activity>,
}

impl Terminal {
    pub fn handle(&self) -> TerminalHandle {
        TerminalHandle { term: self.term.clone(), sender: self.notifier.0.clone(), activity: self.activity.clone() }
    }
}

impl TerminalHandle {
    /// The screen with up to `history` lines above it, as plain text without trailing blanks.
    pub fn text(&self, history: usize) -> String {
        let term = self.term.lock();
        let grid = term.grid();
        let top = -(grid.history_size().min(history) as i32);
        let mut lines: Vec<String> = (top..grid.screen_lines() as i32)
            .map(|line| {
                let row = &grid[Line(line)];
                let text: String = (0..grid.columns())
                    .map(|column| &row[Column(column)])
                    .filter(|cell| !cell.flags.contains(Flags::WIDE_CHAR_SPACER))
                    .map(|cell| cell.c)
                    .collect();
                text.trim_end().to_owned()
            })
            .collect();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines.join("\n")
    }

    /// Types `text` as a paste would arrive, then Enter when asked. Pasting keeps a shell from
    /// running a multi-line text line by line.
    pub fn type_text(&self, text: &str, enter: bool) {
        let mode = *self.term.lock().mode();
        let mut bytes = encode_paste(text, mode);
        if enter {
            bytes.push(b'\r');
        }
        self.activity.input();
        self.term.lock().scroll_display(Scroll::Bottom);
        // A closed terminal has nobody to type into, and that is fine.
        let _ = self.sender.send(Msg::Input(bytes.into()));
    }

    pub fn is_busy(&self) -> bool {
        self.activity.is_busy()
    }
}
