//! Ending everything a terminal runs when the user closes it, and confirming it ended.
//!
//! Linux: the shell leads a session. Its members are frozen, each held by
//! a pidfd so a recycled process number can never be hit, killed, and awaited. If any of that
//! cannot be confirmed, the survivors are resumed and the close is refused. Processes that left
//! the session on purpose, such as `setsid` daemons, live on, as in any terminal.
//!
//! Windows: closing the pseudoconsole ends the console programs attached to it; the shell itself
//! is ended explicitly and awaited. Windowed programs started from it live on.

#[cfg(target_os = "linux")]
pub use linux::Root;
#[cfg(windows)]
pub use windows::Root;

/// Neither kind of root on other systems; closing just drops the terminal.
#[cfg(not(any(target_os = "linux", windows)))]
pub struct Root;

#[cfg(not(any(target_os = "linux", windows)))]
impl Root {
    pub fn new(_pid: u32) -> Self {
        Self
    }

    pub fn close(&self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::{HashMap, HashSet};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::time::{Duration, Instant};

    /// More members than a terminal plausibly has; a tree past this is refused, not chased.
    const MAX_MEMBERS: usize = 512;
    const SETTLE_ROUNDS: usize = 40;
    /// A killed process waiting on a busy disk can take seconds to go.
    const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

    /// The shell a terminal started, with its start time, so a recycled number is not taken for it.
    pub struct Root {
        pid: i32,
        start: Option<u64>,
    }

    #[derive(Clone, Copy)]
    struct Row {
        state: char,
        session: i32,
        start: u64,
    }

    fn row(pid: i32) -> Option<Row> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        Some(Row {
            state: fields.first()?.chars().next()?,
            session: fields.get(3)?.parse().ok()?,
            start: fields.get(19)?.parse().ok()?,
        })
    }

    fn snapshot() -> HashMap<i32, Row> {
        let Ok(entries) = std::fs::read_dir("/proc") else { return HashMap::new() };
        entries
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
            .filter_map(|pid| Some((pid, row(pid)?)))
            .collect()
    }

    fn exited(row: &Row) -> bool {
        matches!(row.state, 'Z' | 'X')
    }

    /// A process held open, which a signal reaches even if its number is reused.
    struct Held {
        fd: OwnedFd,
        start: u64,
        stopped: bool,
    }

    impl Held {
        /// Opens `pid` and checks it is still the process that was listed.
        fn open(pid: i32, start: u64) -> Option<Self> {
            // SAFETY: pidfd_open takes a pid and flags and returns a new descriptor or -1.
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
            if fd < 0 {
                return None;
            }
            // SAFETY: the descriptor was just returned to us and is owned by nothing else.
            let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
            let current = row(pid)?;
            (current.start == start && !exited(&current)).then_some(Self { fd, start, stopped: false })
        }

        fn signal(&self, signal: i32) -> bool {
            // SAFETY: the descriptor is a live pidfd; no siginfo is passed.
            unsafe { libc::syscall(libc::SYS_pidfd_send_signal, self.fd.as_raw_fd(), signal, std::ptr::null::<u8>(), 0) == 0 }
        }

        /// Waits until the process has ended, up to `timeout`.
        fn wait(&self, timeout: Duration) -> bool {
            let mut poll = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            let millis = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
            // SAFETY: one valid pollfd for the duration of the call.
            unsafe { libc::poll(&mut poll, 1, millis) > 0 }
        }

        /// Ended, or a zombie whose parent has yet to collect it: either way it runs nothing.
        /// The pidfd alone can stay quiet for such a zombie.
        fn ended(&self, pid: i32) -> bool {
            self.wait(Duration::ZERO) || row(pid).is_none_or(|row| row.start != self.start || exited(&row))
        }

        /// Waits, in short steps, until the process has ended or the deadline passes.
        fn wait_ended(&self, pid: i32, deadline: Instant) -> bool {
            loop {
                if self.ended(pid) {
                    return true;
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return false;
                }
                self.wait(left.min(Duration::from_millis(50)));
            }
        }
    }

    /// The pids attached to the terminal: its session, which a terminal's hangup reaches too. A
    /// process that started a session of its own left on purpose, so it and its children stay.
    fn members(root: i32, rows: &HashMap<i32, Row>) -> HashSet<i32> {
        let me = std::process::id() as i32;
        rows.iter()
            .filter(|(pid, row)| (**pid == root || row.session == root) && **pid != me && !exited(row))
            .map(|(pid, _)| *pid)
            .collect()
    }

    impl Root {
        pub fn new(pid: u32) -> Self {
            let pid = pid as i32;
            Self { pid, start: row(pid).map(|row| row.start) }
        }

        /// Freezes, kills and awaits the attached tree. On failure the survivors run on.
        pub fn close(&self) -> Result<(), String> {
            let Some(start) = self.start else { return Ok(()) };
            let mut held: HashMap<i32, Held> = HashMap::new();
            let result = self.end_tree(start, &mut held);
            if result.is_err() {
                for (_, process) in held.iter().filter(|(pid, process)| process.stopped && !process.ended(**pid)) {
                    process.signal(libc::SIGCONT);
                }
            }
            result
        }

        fn end_tree(&self, start: u64, held: &mut HashMap<i32, Held>) -> Result<(), String> {
            // The shell is gone or was replaced: nothing of this terminal to end.
            if row(self.pid).is_none_or(|row| row.start != start || exited(&row)) {
                return Ok(());
            }
            // Freeze members as they are found, until a listing finds no new one twice in a row.
            let mut quiet = 0;
            for _ in 0..SETTLE_ROUNDS {
                let rows = snapshot();
                let found = members(self.pid, &rows);
                if found.len() > MAX_MEMBERS {
                    return Err("The terminal runs too many processes to end safely.".to_owned());
                }
                let mut added = false;
                for pid in found {
                    if held.contains_key(&pid) {
                        continue;
                    }
                    let Some(mut process) = Held::open(pid, rows[&pid].start) else { continue };
                    process.stopped = process.signal(libc::SIGSTOP);
                    held.insert(pid, process);
                    added = true;
                }
                quiet = if added { 0 } else { quiet + 1 };
                if quiet >= 2 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            if quiet < 2 {
                return Err("The terminal's processes kept starting new ones.".to_owned());
            }
            for process in held.values() {
                process.signal(libc::SIGKILL);
            }
            let deadline = Instant::now() + EXIT_TIMEOUT;
            for (pid, process) in held.iter() {
                if !process.wait_ended(*pid, deadline) {
                    return Err(format!("Process {pid} did not end."));
                }
            }
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_listing_takes_the_session_and_leaves_what_left_it() {
            // The parent is in the comments: membership follows the session alone.
            let row = |_parent: i32, session| Row { state: 'S', session, start: 1 };
            let rows = HashMap::from([
                (10, row(1, 10)),
                (11, row(10, 10)),
                // A grandchild still in the session.
                (14, row(11, 10)),
                // Left the session with setsid, with a child of its own.
                (12, row(11, 12)),
                (13, row(12, 12)),
                // A stranger, and a member that has already ended.
                (20, row(1, 20)),
                (21, Row { state: 'Z', ..row(10, 10) }),
            ]);
            let mut found: Vec<i32> = members(10, &rows).into_iter().collect();
            found.sort_unstable();
            assert_eq!(found, [10, 11, 14]);
        }
    }
}

#[cfg(windows)]
mod windows {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
    };

    const EXIT_TIMEOUT_MS: u32 = 2000;

    /// The shell, opened at once so its handle stays with this process even if the number is reused.
    pub struct Root {
        handle: HANDLE,
    }

    // SAFETY: a process handle may be used from any thread.
    unsafe impl Send for Root {}
    unsafe impl Sync for Root {}

    impl Root {
        pub fn new(pid: u32) -> Self {
            // SAFETY: opening a process by id; a null handle means it could not be opened.
            let handle = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid) };
            Self { handle }
        }

        /// Ends the shell and waits for it. The pseudoconsole's closing ends what is attached.
        pub fn close(&self) -> Result<(), String> {
            if self.handle.is_null() {
                return Ok(());
            }
            // SAFETY: the handle is a live process handle with the rights asked for.
            unsafe {
                if WaitForSingleObject(self.handle, 0) == WAIT_OBJECT_0 {
                    return Ok(());
                }
                TerminateProcess(self.handle, 1);
                if WaitForSingleObject(self.handle, EXIT_TIMEOUT_MS) == WAIT_OBJECT_0 {
                    Ok(())
                } else {
                    Err("The shell did not end.".to_owned())
                }
            }
        }

        #[cfg(test)]
        pub fn ended(&self) -> bool {
            // SAFETY: the handle is a live process handle with the rights asked for.
            unsafe { WaitForSingleObject(self.handle, 0) == WAIT_OBJECT_0 }
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: the handle is ours and closed once.
                unsafe { CloseHandle(self.handle) };
            }
        }
    }
}
