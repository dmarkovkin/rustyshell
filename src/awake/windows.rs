//! The thread that holds the execution state and nudges the mouse.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput};

const NUDGE_EVERY: Duration = Duration::from_secs(30);
const STEP: Duration = Duration::from_millis(500);

pub struct Nudger {
    stop: Arc<AtomicBool>,
}

fn nudge(dx: i32) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy: 0, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE, time: 0, dwExtraInfo: 0 } },
    };
    // SAFETY: one well-formed input record of the size given.
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
}

impl Nudger {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let running = stop.clone();
        // The execution state belongs to the thread that set it, so this thread holds it.
        std::thread::spawn(move || {
            let mut waited = NUDGE_EVERY;
            while !running.load(Ordering::Acquire) {
                if waited >= NUDGE_EVERY {
                    // SAFETY: plain flags; the call only records them for this thread.
                    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) };
                    nudge(1);
                    nudge(-1);
                    waited = Duration::ZERO;
                }
                std::thread::sleep(STEP);
                waited += STEP;
            }
            // SAFETY: as above; ES_CONTINUOUS alone gives the requirements back.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        });
        Self { stop }
    }
}

impl Drop for Nudger {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
