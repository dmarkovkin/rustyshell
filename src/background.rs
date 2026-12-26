//! Starts helper programs, such as git, without windows of their own, and runs work that
//! waits on them or on the disk away from the window.

use std::ffi::OsStr;
use std::process::Command;
use std::sync::{Arc, Mutex};

use iced::Task;
use iced::futures::channel::oneshot;

/// How OpenSSH for Windows tells its own children what their input and output are. Everything
/// started from an SSH session inherits it, and an `ssh` that believes it never reads our pipes.
#[cfg(windows)]
const INHERITED_STATE: &str = "c28fc6f98a2c44abbbd89d6a3037d0d9_POSIX_FD_STATE";

/// The application has no console on Windows, so each console helper would open one.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW).env_remove(INHERITED_STATE);
    }
    command
}

/// Runs `work` on a thread of its own and makes a message of what it returns.
///
/// The window's tasks share a few threads with what it listens to, such as the terminals'
/// output. Work that waits, on `git`, on a dialog or on a slow disk, would hold one of them for
/// as long, and with all of them held the terminals stand still.
pub fn task<T, M>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) -> M + Send + 'static) -> Task<M>
where
    T: Send + 'static,
    M: Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    // Shared, so the work is still here to run if no thread can start.
    let work = Arc::new(Mutex::new(Some(work)));
    let take = |work: &Mutex<Option<_>>| work.lock().ok().and_then(|mut work| work.take());
    let theirs = work.clone();
    let run = move || {
        if let Some(work) = take(&theirs) {
            let _ = sender.send(work());
        }
    };
    let late = match std::thread::Builder::new().name("work".to_owned()).spawn(run) {
        Ok(_) => None,
        Err(_) => take(&work).map(|work| work()),
    };
    let result = async move {
        match late {
            Some(value) => Some(done(value)),
            // Work that panicked sends nothing, and nothing follows it.
            None => receiver.await.ok().map(done),
        }
    };
    Task::future(result).and_then(Task::done)
}
