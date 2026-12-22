//! Tells real output from a program's idle redrawing. A waiting TUI agent keeps moving its
//! cursor, hiding and showing it and wrapping nothing in synchronized updates; none of that
//! changes a cell. Nor is a hint it takes away when its time is up, such as Claude Code's
//! `/effort` a few seconds after an answer, anything to look at. So output counts as work, and
//! as news to a hidden terminal, only when the screen shows text it did not show before.

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::vte::ansi::Color;

use super::Listener;
use super::jobs::{Command, Jobs};

/// Output arrives while the emulator holds its lock, so the screen is read a moment later.
const SETTLE: Duration = Duration::from_millis(50);
/// How often the terminals' background jobs are looked at; under [`crate::activity::QUIET`], so
/// steady work stays busy.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// A color as a number, as the emulator's colors cannot be hashed directly.
fn color_key(color: Color) -> u64 {
    let (kind, a, b, c) = match color {
        Color::Named(named) => (0, named as u8, 0, 0),
        Color::Indexed(index) => (1, index, 0, 0),
        Color::Spec(rgb) => (2, rgb.r, rgb.g, rgb.b),
    };
    u64::from(u32::from_be_bytes([kind, a, b, c]))
}

/// Mixes numbers into one. The screen is hashed after every burst of output with the emulator
/// locked, and only to tell a change, so the mixing is as cheap as it gets: a turn, an
/// exclusive or and a multiplication for each number.
struct Mix(u64);

impl Mix {
    fn add(&mut self, number: u64) {
        self.0 = (self.0.rotate_left(5) ^ number).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

/// The content of the screen, without the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    /// How many lines scrolled off the top, which tells output that scrolled.
    history: usize,
    /// Each line that shows any text, as a number, from the top. Blank lines are left out.
    lines: Vec<u64>,
}

impl Screen {
    pub fn of<T>(term: &Term<T>) -> Self {
        let grid = term.grid();
        let lines = (0..grid.screen_lines() as i32)
            .filter_map(|line| {
                let row = &grid[Line(line)];
                let cells = (0..grid.columns()).map(|column| &row[Column(column)]);
                if cells.clone().all(|cell| cell.c == ' ' || cell.c == '\0') {
                    return None;
                }
                let mut mix = Mix(0);
                for cell in cells {
                    mix.add((u64::from(u32::from(cell.c)) << 16) | u64::from(cell.flags.bits()));
                    mix.add((color_key(cell.fg) << 32) | color_key(cell.bg));
                }
                Some(mix.0)
            })
            .collect();
        Self { history: grid.history_size(), lines }
    }

    /// Whether this screen shows text that `before` did not: a line it lacked, wherever it
    /// stands, or lines that scrolled away. Taking text away adds nothing.
    pub fn adds_to(&self, before: &Self) -> bool {
        self.history > before.history || self.lines.iter().any(|line| !before.lines.contains(line))
    }
}

/// The screen as the user last saw it, and as it is now.
#[derive(Default)]
pub struct Shown {
    pub seen: Option<Screen>,
    pub latest: Option<Screen>,
}

/// Tells which command a terminal runs, once two looks in a row found it: most take a moment,
/// and each would flash in the list of terminals.
#[derive(Default)]
struct Naming {
    candidate: Option<Command>,
    told: Option<Command>,
}

impl Naming {
    /// What to tell after a look, if anything changed.
    fn look(&mut self, found: Option<Command>) -> Option<Option<String>> {
        if found.is_none() {
            self.candidate = None;
            return self.told.take().map(|_| None);
        }
        if found == self.told {
            self.candidate = None;
            return None;
        }
        if found != self.candidate {
            self.candidate = found;
            return None;
        }
        self.told = self.candidate.take();
        Some(self.told.as_ref().map(|command| command.name.clone()))
    }
}

/// A terminal whose background jobs are looked at.
struct Looked {
    listener: Listener,
    term: Weak<FairMutex<Term<Listener>>>,
    jobs: Jobs,
    naming: Naming,
}

/// The terminals one thread looks at, and whether that thread runs.
struct Looking {
    terminals: Vec<Looked>,
    running: bool,
}

static LOOKING: Mutex<Looking> = Mutex::new(Looking { terminals: Vec::new(), running: false });

fn looking() -> std::sync::MutexGuard<'static, Looking> {
    LOOKING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Looks at the jobs of every terminal on one thread, which ends with the last terminal: all
/// of them then share one listing of the processes, and no terminal wakes a thread of its own
/// every second.
fn look() {
    loop {
        std::thread::sleep(LOOK_EVERY);
        // Taken out for the look, so a terminal that starts meanwhile does not wait for it.
        let mut terminals = std::mem::take(&mut looking().terminals);
        terminals.retain(|looked| looked.term.strong_count() > 0);
        for looked in &mut terminals {
            if looked.jobs.working() {
                looked.listener.track_activity(false);
            }
            let found = looked.jobs.command();
            if let Some(command) = looked.naming.look(found) {
                looked.listener.tell_command(command);
            }
        }
        let mut looking = looking();
        terminals.append(&mut looking.terminals);
        looking.terminals = terminals;
        if looking.terminals.is_empty() {
            looking.running = false;
            return;
        }
    }
}

fn look_at(looked: Looked) {
    let mut looking = looking();
    looking.terminals.push(looked);
    if !looking.running {
        // Without the thread no background job shows, and nothing else is lost; the next
        // terminal tries again.
        looking.running = std::thread::Builder::new().name("jobs".to_owned()).spawn(look).is_ok();
        if !looking.running {
            looking.terminals.clear();
        }
    }
}

/// Starts the watcher of a terminal and returns what wakes it. It ends with the terminal: the
/// terminal holds the only way to wake it, so `listener` must be one that does not.
pub fn start(listener: Listener, term: Weak<FairMutex<Term<Listener>>>, jobs: Jobs) -> SyncSender<()> {
    let (wake, woken) = sync_channel(1);
    let (screen, screen_term) = (listener.clone(), term.clone());
    std::thread::spawn(move || watch(&screen, &screen_term, &woken));
    look_at(Looked { listener, term, jobs, naming: Naming::default() });
    wake
}

fn watch(listener: &Listener, term: &Weak<FairMutex<Term<Listener>>>, woken: &Receiver<()>) {
    let mut last = None;
    // Waits for output without a clock; the wait ends for good when the terminal is gone.
    while woken.recv().is_ok() {
        std::thread::sleep(SETTLE);
        while woken.try_recv().is_ok() {}
        let Some(term) = term.upgrade() else { return };
        let screen = Screen::of(&term.lock());
        drop(term);
        if last.as_ref() == Some(&screen) {
            continue;
        }
        let news = last.as_ref().is_none_or(|last| screen.adds_to(last));
        listener.screen_changed(&screen, news);
        last = Some(screen);
    }
}

/// Lets the listener, made before the terminal, reach the watcher made after.
pub type Wake = Arc<std::sync::OnceLock<SyncSender<()>>>;

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::vte::ansi::Processor;

    use super::*;

    #[test]
    fn only_a_change_of_content_changes_the_screen() {
        let mut term = Term::new(Config::default(), &TermSize::new(40, 10), VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"hello");
        let before = Screen::of(&term);
        parser.advance(&mut term, b"\x1b[?2026h\x1b[5;1H\x1b[?25l\x1b[?2026l\x1b[?25h\x1b7\x1b8\x1b[A");
        assert_eq!(Screen::of(&term), before, "cursor moves and sync toggles");
        parser.advance(&mut term, b"\x1b[1;1Hhello");
        assert_eq!(Screen::of(&term), before, "the same text drawn again");
        parser.advance(&mut term, b"!");
        assert_ne!(Screen::of(&term), before);
        assert!(Screen::of(&term).adds_to(&before));
    }

    #[test]
    fn a_command_is_told_after_a_moment_and_its_end_at_once() {
        let command = |pid: u32| Some(Command { process: (pid, 1), name: format!("command {pid}") });
        let mut naming = Naming::default();
        assert_eq!(naming.look(None), None);
        assert_eq!(naming.look(command(1)), None);
        assert_eq!(naming.look(command(2)), None, "the first was quick");
        assert_eq!(naming.look(command(2)), Some(Some("command 2".to_owned())));
        assert_eq!(naming.look(command(2)), None);
        assert_eq!(naming.look(command(3)), None);
        assert_eq!(naming.look(command(3)), Some(Some("command 3".to_owned())));
        assert_eq!(naming.look(None), Some(None));
        assert_eq!(naming.look(None), None);
    }

    #[test]
    fn a_hint_taken_away_adds_nothing() {
        let mut term = Term::new(Config::default(), &TermSize::new(40, 10), VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"answer\r\n\r\n> \x1b[9;30H/effort");
        let with_hint = Screen::of(&term);
        parser.advance(&mut term, b"\x1b[9;30H\x1b[K");
        let without = Screen::of(&term);
        assert_ne!(without, with_hint);
        assert!(!without.adds_to(&with_hint), "the hint went");
        assert!(with_hint.adds_to(&without), "it came back");
        // The same text moved to another line is nothing new either.
        parser.advance(&mut term, b"\x1b[1;1H\x1b[2K\x1b[5;1Hanswer");
        assert!(!Screen::of(&term).adds_to(&without));
        parser.advance(&mut term, b"\r\nmore");
        assert!(Screen::of(&term).adds_to(&without));
    }
}
