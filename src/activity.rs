//! Tells whether a terminal is producing output, without the UI having to watch it.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Output must stop for this long before a terminal counts as idle.
pub const QUIET: Duration = Duration::from_millis(2500);
/// Output this soon after a key press is the echo of that key, not work.
pub const ECHO: Duration = Duration::from_millis(250);
/// Output this soon after a resize is the program drawing its screen again, not work.
const REDRAW: Duration = Duration::from_millis(1000);

/// A program that says it waits may still be drawing what it did; after this long it is not.
const REST: Duration = Duration::from_millis(1000);

const NEVER: u64 = 0;

pub struct Activity {
    started: Instant,
    quiet: Duration,
    echo: Duration,
    busy: AtomicBool,
    last_output: AtomicU64,
    last_input: AtomicU64,
    last_resize: AtomicU64,
    /// Since when the program says that it waits.
    resting: AtomicU64,
}

impl Activity {
    pub fn new(quiet: Duration, echo: Duration) -> Self {
        Self {
            started: Instant::now(),
            quiet,
            echo,
            busy: AtomicBool::new(false),
            last_output: AtomicU64::new(NEVER),
            last_input: AtomicU64::new(NEVER),
            last_resize: AtomicU64::new(NEVER),
            resting: AtomicU64::new(NEVER),
        }
    }

    /// Milliseconds since creation, shifted so a stored value is never [`NEVER`].
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64 + 1
    }

    pub fn input(&self) {
        self.last_input.store(self.now(), Ordering::Release);
    }

    /// A new size makes programs draw their screen again.
    pub fn resized(&self) {
        self.last_resize.store(self.now(), Ordering::Release);
    }

    /// Notes whether the program says that it waits for the user.
    pub fn rest(&self, resting: bool) {
        if !resting {
            self.resting.store(NEVER, Ordering::Release);
        } else if self.resting.load(Ordering::Acquire) == NEVER {
            self.resting.store(self.now(), Ordering::Release);
        }
    }

    /// Whether the program has been waiting for a while, so what moves on its screen is only
    /// decoration, such as the snow Claude Code lets fall.
    pub fn rests(&self) -> bool {
        let since = self.resting.load(Ordering::Acquire);
        since != NEVER && self.now() - since >= REST.as_millis() as u64
    }

    /// Whether output now answers what the user did: the echo of a key, or the screen drawn
    /// again for a new size.
    pub fn answers_the_user(&self) -> bool {
        let now = self.now();
        let within = |at: &AtomicU64, window: Duration| {
            let at = at.load(Ordering::Acquire);
            at != NEVER && now - at < window.as_millis() as u64
        };
        within(&self.last_input, self.echo) || within(&self.last_resize, REDRAW)
    }

    /// Records output and returns true when it starts a busy period.
    pub fn output(&self) -> bool {
        if self.answers_the_user() || self.rests() {
            return false;
        }
        self.work_at(self.now())
    }

    /// Records work that is not output, such as a background job's, and returns true when it
    /// starts a busy period. Key presses do not explain it away.
    pub fn work(&self) -> bool {
        self.work_at(self.now())
    }

    fn work_at(&self, now: u64) -> bool {
        self.last_output.store(now, Ordering::Release);
        !self.busy.swap(true, Ordering::AcqRel)
    }

    /// How long until the terminal can count as idle, or `None` if it already can.
    pub fn remaining(&self) -> Option<Duration> {
        let silent = self.now().saturating_sub(self.last_output.load(Ordering::Acquire));
        let quiet = self.quiet.as_millis() as u64;
        (silent < quiet).then(|| Duration::from_millis(quiet - silent))
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }

    pub fn finish(&self) {
        self.busy.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn activity() -> Activity {
        Activity::new(Duration::from_millis(40), Duration::from_millis(20))
    }

    #[test]
    fn only_the_first_output_starts_a_busy_period() {
        let activity = activity();
        assert!(activity.output());
        assert!(!activity.output());
    }

    #[test]
    fn the_echo_of_a_key_is_not_work() {
        let activity = activity();
        activity.input();
        assert!(!activity.output());
        std::thread::sleep(Duration::from_millis(30));
        assert!(activity.output());
    }

    #[test]
    fn drawing_again_after_a_resize_is_not_work() {
        let activity = activity();
        activity.resized();
        assert!(activity.answers_the_user());
        assert!(!activity.output());
    }

    #[test]
    fn what_a_waiting_program_draws_is_not_work() {
        let activity = activity();
        activity.rest(true);
        assert!(activity.output(), "the end of its answer comes along with the news that it waits");
        activity.finish();
        std::thread::sleep(REST);
        activity.rest(true);
        assert!(!activity.output(), "saying it again changes nothing");
        assert!(activity.work(), "its background jobs still count");
        activity.finish();
        activity.rest(false);
        assert!(activity.output());
    }

    #[test]
    fn background_work_counts_right_after_a_key() {
        let activity = activity();
        activity.input();
        assert!(activity.work());
    }

    #[test]
    fn silence_ends_the_busy_period() {
        let activity = activity();
        activity.output();
        assert!(activity.remaining().is_some());
        std::thread::sleep(Duration::from_millis(60));
        assert!(activity.remaining().is_none());
        activity.finish();
        assert!(activity.output());
    }
}
