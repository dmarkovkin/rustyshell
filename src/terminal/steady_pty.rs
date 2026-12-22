//! A Windows pseudoconsole that is read to the end.
//!
//! The emulator's loop leaves a long burst of output after 64 KiB, to let others at the screen,
//! and counts on hearing again of what is left. Its pipe on Windows tells of new output only
//! after it was found empty, so the rest stayed there until a key was pressed: a resumed Claude
//! Code session stopped in the middle, without its input. Here the loop is told of the rest.

use std::io::{self, Read};
use std::sync::Arc;

use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::tty::{ChildEvent, EventedPty, EventedReadWrite, PTY_READ_WRITE_TOKEN, Pty};
use polling::os::iocp::{CompletionPacket, PollerIocpExt};
use polling::{Event, PollMode, Poller};

/// Less than the loop reads before it leaves, so each time it leaves it was told to come back.
const TELL_EVERY: usize = 32 * 1024;

pub struct SteadyPty {
    pty: Pty,
    poller: Option<Arc<Poller>>,
    /// Bytes read since the loop was last told to come back.
    read: usize,
}

impl SteadyPty {
    pub fn new(pty: Pty) -> Self {
        Self { pty, poller: None, read: 0 }
    }
}

impl Read for SteadyPty {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.pty.reader().read(buffer)?;
        self.read += count;
        if self.read >= TELL_EVERY
            && let Some(poller) = &self.poller
        {
            self.read = 0;
            poller.post(CompletionPacket::new(Event::readable(PTY_READ_WRITE_TOKEN)))?;
        }
        Ok(count)
    }
}

impl EventedReadWrite for SteadyPty {
    type Reader = Self;
    type Writer = <Pty as EventedReadWrite>::Writer;

    unsafe fn register(&mut self, poller: &Arc<Poller>, interest: Event, mode: PollMode) -> io::Result<()> {
        self.poller = Some(poller.clone());
        // SAFETY: the caller keeps the promises asked of it for this very call.
        unsafe { self.pty.register(poller, interest, mode) }
    }

    fn reregister(&mut self, poller: &Arc<Poller>, interest: Event, mode: PollMode) -> io::Result<()> {
        self.pty.reregister(poller, interest, mode)
    }

    fn deregister(&mut self, poller: &Arc<Poller>) -> io::Result<()> {
        self.poller = None;
        self.pty.deregister(poller)
    }

    fn reader(&mut self) -> &mut Self::Reader {
        self
    }

    fn writer(&mut self) -> &mut Self::Writer {
        self.pty.writer()
    }
}

impl EventedPty for SteadyPty {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.pty.next_child_event()
    }
}

impl OnResize for SteadyPty {
    fn on_resize(&mut self, size: WindowSize) {
        self.pty.on_resize(size);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use alacritty_terminal::tty::{self, Options, Shell};
    use polling::Events;

    use super::*;

    /// How long until the poller tells of output, if it does.
    fn told(poller: &Poller, patience: Duration) -> bool {
        let mut events = Events::new();
        poller.wait(&mut events, Some(patience)).expect("wait");
        events.iter().any(|event| event.key == PTY_READ_WRITE_TOKEN && event.readable)
    }

    #[test]
    fn the_loop_is_told_of_output_it_left_unread() {
        let script = "seq 1 40000 | dd bs=1M iflag=fullblock 2>/dev/null; sleep 5".to_owned();
        let options = Options { shell: Some(Shell::new(format!("\"{}\"", crate::git::script_shell()), vec!["-c".to_owned(), script])), escape_args: true, ..Options::default() };
        let size = WindowSize { num_lines: 24, num_cols: 80, cell_width: 8, cell_height: 16 };
        let mut pty = SteadyPty::new(tty::new(&options, size, 0).expect("pseudoconsole"));
        let poller = Arc::new(Poller::new().expect("poller"));
        // SAFETY: the poller is dropped after the pseudoconsole was taken off it.
        unsafe { pty.register(&poller, Event::readable(0), PollMode::Level) }.expect("register");
        assert!(told(&poller, Duration::from_secs(1)), "the first look");
        std::thread::sleep(Duration::from_secs(2));

        // As the emulator's loop does: read one part, and wait to hear of the next.
        let mut part = vec![0; 64 * 1024];
        let (started, mut all) = (Instant::now(), 0);
        while started.elapsed() < Duration::from_secs(10) {
            let mut count = 0;
            while count < part.len() {
                match pty.reader().read(&mut part[count..]).expect("read") {
                    0 => break,
                    more => count += more,
                }
            }
            all += count;
            if count < part.len() {
                break;
            }
            assert!(told(&poller, Duration::from_secs(1)), "nothing told of what is left after {all} bytes");
        }
        assert!(all > 2 * part.len(), "only {all} bytes came");
        pty.deregister(&poller).expect("deregister");
    }
}
