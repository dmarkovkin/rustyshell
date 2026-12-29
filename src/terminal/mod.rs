//! A terminal session: one shell, its PTY, and the emulator state.

pub mod frame;
pub mod handle;
pub mod input;
// Only there do the processes tell what runs; the titles are read everywhere.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub mod command_name;
mod jobs;
pub mod links;
pub mod mouse;
pub mod paths;
pub mod palette;
pub mod raster;
#[cfg(windows)]
mod steady_pty;
pub mod view;
mod tree;
mod watch;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Osc52, TermMode};
use alacritty_terminal::tty;
use iced::futures::channel::mpsc::UnboundedSender;

use crate::activity::{Activity, ECHO, QUIET};

const SCROLLBACK_LINES: usize = 3000;

pub type TerminalId = u64;

/// News from a terminal.
#[derive(Debug, Clone)]
pub enum TerminalEvent {
    Emulator { id: TerminalId, event: Event },
    Activity { id: TerminalId, busy: bool },
    /// The command its shell runs, once it ran for a moment, or none any more.
    Command { id: TerminalId, command: Option<String> },
}

pub type EventSender = UnboundedSender<TerminalEvent>;

/// Forwards emulator events, merging bursts of output into one wakeup.
#[derive(Clone)]
pub struct Listener {
    id: TerminalId,
    sender: EventSender,
    wakeup_pending: Arc<AtomicBool>,
    visible: Arc<AtomicBool>,
    /// Whether the screen changed while the terminal was hidden, since it was last shown.
    unseen: Arc<AtomicBool>,
    shown: Arc<Mutex<watch::Shown>>,
    activity: Arc<Activity>,
    screen_changed: watch::Wake,
}

impl Listener {
    fn send(&self, event: TerminalEvent) {
        // A closed channel means the window is gone and nobody needs the event.
        let _ = self.sender.unbounded_send(event);
    }

    /// Notes a change of the screen's content. Hidden, it is news when it shows text the user
    /// did not see when the terminal was last shown; the program drawing its screen again for
    /// what the user did is what they would have seen. `news` tells whether the screen shows
    /// text it did not show just before, which only work does.
    fn screen_changed(&self, screen: &watch::Screen, news: bool) {
        let mut shown = lock(&self.shown);
        if self.visible.load(Ordering::Acquire) || self.activity.answers_the_user() {
            shown.seen = Some(screen.clone());
        } else if !self.activity.rests() && shown.seen.as_ref().is_none_or(|seen| screen.adds_to(seen)) {
            self.unseen.store(true, Ordering::Release);
        }
        shown.latest = Some(screen.clone());
        drop(shown);
        if news {
            self.track_activity(true);
        }
    }

    /// Reports the start of a busy period and, from a short-lived thread, its end. Output is
    /// told from the echo of a key; the work of background jobs is not.
    fn track_activity(&self, output: bool) {
        let started = if output { self.activity.output() } else { self.activity.work() };
        if !started {
            return;
        }
        self.send(TerminalEvent::Activity { id: self.id, busy: true });
        let listener = self.clone();
        let ended = std::thread::Builder::new().spawn(move || {
            while let Some(wait) = listener.activity.remaining() {
                std::thread::sleep(wait);
            }
            listener.activity.finish();
            listener.send(TerminalEvent::Activity { id: listener.id, busy: false });
        });
        // Without a thread to end the busy period, it ends at once: the next output starts another.
        if ended.is_err() {
            self.activity.finish();
            self.send(TerminalEvent::Activity { id: self.id, busy: false });
        }
    }
}

/// Whether a title says that Claude Code waits for the user. It puts another mark before its
/// title while it works.
fn says_it_waits(title: &str) -> bool {
    title.starts_with("\u{2733} ")
}

impl Listener {
    fn tell_command(&self, command: Option<String>) {
        if command.is_none() {
            // Whatever said that it waits has ended, and may have left its title behind.
            self.activity.rest(false);
        }
        self.send(TerminalEvent::Command { id: self.id, command });
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        if matches!(event, Event::Wakeup) {
            // The watcher decides whether this output was work.
            if let Some(wake) = self.screen_changed.get() {
                let _ = wake.try_send(());
            }
            let hidden = !self.visible.load(Ordering::Acquire);
            if hidden || self.wakeup_pending.swap(true, Ordering::AcqRel) {
                return;
            }
        }
        match &event {
            Event::Title(title) => self.activity.rest(says_it_waits(title)),
            Event::ResetTitle => self.activity.rest(false),
            _ => {}
        }
        self.send(TerminalEvent::Emulator { id: self.id, event });
    }
}

/// Terminal dimensions in cells and pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridSize {
    pub columns: u16,
    pub lines: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.lines)
    }

    fn columns(&self) -> usize {
        usize::from(self.columns)
    }
}

impl From<GridSize> for WindowSize {
    fn from(size: GridSize) -> Self {
        Self {
            num_lines: size.lines,
            num_cols: size.columns,
            cell_width: size.cell_width,
            cell_height: size.cell_height,
        }
    }
}

/// What to run in a terminal. Without a program the user's login shell starts.
#[derive(Debug, Clone, Default)]
pub struct Launch {
    pub program: Option<(String, Vec<String>)>,
    pub directory: Option<PathBuf>,
    /// Extra environment variables.
    pub env: Vec<(String, String)>,
}

pub struct Terminal {
    id: TerminalId,
    term: Arc<FairMutex<Term<Listener>>>,
    notifier: Notifier,
    size: GridSize,
    wakeup_pending: Arc<AtomicBool>,
    visible: Arc<AtomicBool>,
    unseen: Arc<AtomicBool>,
    shown: Arc<Mutex<watch::Shown>>,
    activity: Arc<Activity>,
    root: Arc<tree::Root>,
    prompt: jobs::Prompt,
    kept: Mutex<Option<Kept>>,
}

/// The user's selection, kept apart from the emulator's. The emulator drops a selection as soon
/// as a program erases a line it touches, and a TUI erases and rewrites its lines while idle,
/// so a selection would be gone before it could be copied, or end in the middle of a drag.
#[derive(Clone)]
struct Kept {
    selection: Selection,
    /// The selected text once the drag ended; a program that changes it ends the selection.
    text: Option<String>,
}

impl Kept {
    /// Gives the emulator back the selection it dropped while the text under it stayed the same.
    fn restore(kept: &mut Option<Self>, term: &mut Term<Listener>) {
        let Some(saved) = kept.as_mut() else { return };
        if let Some(selection) = &term.selection {
            // Output that scrolls the screen moves the selection along.
            saved.selection = selection.clone();
            return;
        }
        term.selection = Some(saved.selection.clone());
        if saved.text.is_some() && term.selection_to_string() != saved.text {
            term.selection = None;
            *kept = None;
        }
    }
}

/// Ends what a terminal runs, from any thread: it waits for the processes to go, which the
/// window must not.
#[derive(Clone)]
pub struct Closer(Arc<tree::Root>);

impl Closer {
    /// Ends what the terminal runs and confirms it, before the user's close takes the tab away.
    pub fn close(&self) -> Result<(), String> {
        self.0.close()
    }

    #[cfg(all(test, windows))]
    pub fn ended(&self) -> bool {
        self.0.ended()
    }
}

/// A lock that a thread which panicked while holding it does not spoil.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Windows also reads the program from the command line, where an unquoted path with spaces
/// is ambiguous: `C:\Program Files\x.exe` may start `C:\Program.exe`.
#[cfg(windows)]
fn command_line_program(program: String) -> String {
    if program.contains([' ', '\t']) && !program.starts_with('"') { format!("\"{program}\"") } else { program }
}

#[cfg(not(windows))]
fn command_line_program(program: String) -> String {
    program
}

impl Terminal {
    pub fn spawn(id: TerminalId, launch: Launch, sender: EventSender) -> io::Result<Self> {
        let size = GridSize { columns: 80, lines: 24, cell_width: 8, cell_height: 16 };
        let wakeup_pending = Arc::new(AtomicBool::new(false));
        let visible = Arc::new(AtomicBool::new(true));
        let unseen = Arc::new(AtomicBool::new(false));
        let shown = Arc::new(Mutex::new(watch::Shown::default()));
        let activity = Arc::new(Activity::new(QUIET, ECHO));
        let listener = Listener {
            id,
            sender,
            wakeup_pending: wakeup_pending.clone(),
            visible: visible.clone(),
            unseen: unseen.clone(),
            shown: shown.clone(),
            activity: activity.clone(),
            screen_changed: watch::Wake::default(),
        };

        let mut env = HashMap::from([
            ("TERM".to_owned(), "xterm-256color".to_owned()),
            ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ]);
        env.extend(launch.env);
        let options = tty::Options {
            shell: launch.program.map(|(program, args)| tty::Shell::new(command_line_program(program), args)),
            working_directory: launch.directory,
            drain_on_exit: true,
            env,
            // Windows passes one command line; without escaping, an argument splits at its spaces.
            #[cfg(windows)]
            escape_args: true,
        };
        let pty = tty::new(&options, size.into(), id)?;
        #[cfg(unix)]
        let pid = pty.child().id();
        #[cfg(windows)]
        let pid = pty.child_watcher().pid().map_or(0, std::num::NonZeroU32::get);
        #[cfg(windows)]
        let pty = steady_pty::SteadyPty::new(pty);
        let root = Arc::new(tree::Root::new(pid));

        // Programs may not touch the clipboard through OSC 52.
        let config = Config {
            scrolling_history: SCROLLBACK_LINES,
            osc52: Osc52::Disabled,
            ..Default::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        let jobs = jobs::Jobs::new(pid);
        let prompt = jobs.prompt();
        // The watcher's own listener cannot wake it, so the watcher ends with the terminal.
        let watching = Listener { screen_changed: watch::Wake::default(), ..listener.clone() };
        let _ = listener.screen_changed.set(watch::start(watching, Arc::downgrade(&term), jobs));
        let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();

        Ok(Self { id, term, notifier, size, wakeup_pending, visible, unseen, shown, activity, root, prompt, kept: Mutex::new(None) })
    }

    pub fn closer(&self) -> Closer {
        Closer(self.root.clone())
    }

    /// Whether the terminal runs nothing but `shell`, which then reads what is typed as a command.
    pub fn at_prompt(&self, shell: &str) -> bool {
        self.prompt.waits(shell)
    }

    /// The folders the terminal is in, the likeliest first. Only Linux tells: on Windows PowerShell
    /// does not let the system know where it went.
    pub fn folders(&self) -> Vec<PathBuf> {
        #[cfg(target_os = "linux")]
        return self.prompt.folders();
        #[cfg(not(target_os = "linux"))]
        Vec::new()
    }

    pub fn id(&self) -> TerminalId {
        self.id
    }

    /// A hidden terminal keeps working but does not wake the window.
    /// Showing it shows what it printed meanwhile.
    pub fn set_visible(&self, visible: bool) {
        self.visible.store(visible, Ordering::Release);
        if visible {
            // What the screen shows now is what the user sees.
            let mut shown = lock(&self.shown);
            shown.seen = shown.latest.clone();
            self.unseen.store(false, Ordering::Release);
        }
    }

    /// Sends what the user typed or pasted, returning the view to the prompt.
    pub fn input(&self, bytes: Vec<u8>) {
        self.activity.input();
        {
            let mut term = self.term.lock();
            term.selection = None;
            *self.kept() = None;
            term.scroll_display(Scroll::Bottom);
        }
        self.notifier.notify(bytes);
    }

    /// Sends protocol bytes, such as mouse reports, without touching the view.
    pub fn send(&self, bytes: Vec<u8>) {
        self.notifier.notify(bytes);
    }

    /// Whether its screen changed while it was hidden, and it has not been shown since.
    pub fn unseen(&self) -> bool {
        self.unseen.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub fn is_visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
    }

    pub fn size(&self) -> GridSize {
        self.size
    }

    pub fn resize(&mut self, size: GridSize) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.activity.resized();
        self.term.lock().resize(size);
        self.notifier.on_resize(size.into());
    }

    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Option<Kept>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The emulator, with the user's selection given back if a redraw dropped it.
    fn locked(&self) -> impl std::ops::DerefMut<Target = Term<Listener>> + '_ {
        let mut term = self.term.lock();
        Kept::restore(&mut self.kept(), &mut term);
        term
    }

    pub fn start_selection(&self, kind: SelectionType, point: Point, side: Side) {
        let selection = Selection::new(kind, point, side);
        *self.kept() = Some(Kept { selection: selection.clone(), text: None });
        self.term.lock().selection = Some(selection);
    }

    pub fn extend_selection(&self, point: Point, side: Side) {
        let mut term = self.locked();
        if let Some(selection) = term.selection.as_mut() {
            selection.update(point, side);
            if let Some(kept) = self.kept().as_mut() {
                kept.selection = selection.clone();
            }
        }
    }

    /// Ends a mouse selection. A click without a drag selects nothing.
    pub fn finish_selection(&self) -> Option<String> {
        let mut term = self.locked();
        if term.selection.as_ref().is_some_and(Selection::is_empty) {
            term.selection = None;
        }
        let text = term.selection_to_string();
        let mut kept = self.kept();
        match (term.selection.clone(), &text) {
            (Some(selection), Some(_)) => *kept = Some(Kept { selection, text: text.clone() }),
            _ => *kept = None,
        }
        text
    }

    pub fn selected_text(&self) -> Option<String> {
        self.locked().selection_to_string()
    }

    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    /// Runs `read` with exclusive access to the emulator state.
    pub fn with_term<T>(&self, read: impl FnOnce(&Term<Listener>) -> T) -> T {
        read(&self.locked())
    }

    /// Marks output as seen, so the next change sends a new wakeup.
    pub fn acknowledge_wakeup(&self) {
        self.wakeup_pending.store(false, Ordering::Release);
    }

    /// Answers the queries a program sends to the terminal.
    pub fn answer(&self, event: Event, scheme: palette::ColorScheme) {
        match event {
            Event::PtyWrite(text) => self.notifier.notify(text.into_bytes()),
            Event::ColorRequest(index, format) => {
                let color = self.term.lock().colors()[index]
                    .unwrap_or_else(|| palette::default_color(index, scheme));
                self.notifier.notify(format(color).into_bytes());
            }
            Event::TextAreaSizeRequest(format) => {
                self.notifier.notify(format(self.size.into()).into_bytes());
            }
            _ => {}
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // The application ends a terminal's programs before it lets the terminal go, while a test
        // just drops it. Closing the PTY is not enough for all of them, and they would run on.
        #[cfg(test)]
        let _ = self.root.close();
        // Closing the PTY hangs up the shell and stops the I/O thread.
        let _ = self.notifier.0.send(Msg::Shutdown);
    }
}

#[cfg(test)]
mod tests;
