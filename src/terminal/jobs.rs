//! Notices work the screen does not show. An agent that starts a command in the background
//! returns to its prompt and draws nothing more, while the command builds or tests for minutes.
//! Agents run their commands through a shell with `-c` (on Windows also `powershell -Command` or
//! `cmd /c`), so such shells below the terminal's own shell, together with everything they
//! started, are its jobs. Jobs that spend processor time
//! keep the terminal busy; a job that only waits, such as an idle server, does not.
//!
//! On Windows the parents alone do not show it all: a program of Git for Windows' shell that
//! starts another such program ends, and leaves the new one without a parent. Most commands an
//! agent runs there pass through one, such as a script's `sh`. So the terminal's shell is put in
//! a job object, which lists everything it started however the parents ended.

/// Processor time, in clock ticks, the jobs must spend between two looks to count as work.
/// At the usual 100 ticks a second this is 3% of one core.
#[cfg(target_os = "linux")]
const WORK_TICKS: u64 = 3;

const SHELLS: [&str; 10] = ["sh", "bash", "zsh", "fish", "dash", "ksh", "mksh", "ash", "tcsh", "nu"];

/// Whether `name`, as [`program_name`] gives it, is a shell of the kind that takes `-c`.
pub fn is_shell(name: &str) -> bool {
    SHELLS.contains(&name)
}

/// A command that a terminal's shell runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// The process and its start, which tell it from another one started alike.
    pub process: (u32, u64),
    pub name: String,
}

/// What a process below a terminal is to the look for work the screen does not show.
#[cfg(any(target_os = "linux", windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A shell that runs a command, which makes it and all it starts a job.
    Job,
    /// This program's own `rustyshell-usage`, which Claude Code runs as its status line every
    /// half minute and at its hooks. Neither it nor what it starts is the terminal's work, even
    /// through a shell whose start alone costs more than work does.
    Helper,
    /// Anything else, which counts as what started it does.
    Other,
}

#[cfg(any(target_os = "linux", windows, test))]
impl Kind {
    /// What a process of this kind makes of itself and all it starts, below one that is `above`.
    pub fn below(self, above: Self) -> Self {
        match (above, self) {
            (Self::Helper, _) | (_, Self::Helper) => Self::Helper,
            (Self::Job, _) | (_, Self::Job) => Self::Job,
            _ => Self::Other,
        }
    }

    /// The kind of the process started with `arguments`, a program and what it was given.
    pub fn of(arguments: &[String]) -> Self {
        if is_helper(arguments) {
            Self::Helper
        } else if is_command_shell(arguments) {
            Self::Job
        } else {
            Self::Other
        }
    }
}

/// Whether `arguments` run `rustyshell-usage`: itself, this program as `rustyshell usage`, or a
/// shell whose command or script it is. Agents never run it, so this hides no work of theirs.
#[cfg(any(target_os = "linux", windows, test))]
fn is_helper(arguments: &[String]) -> bool {
    let command = |word: &str| {
        let name = program_name(word.trim_matches(['"', '\'']));
        name.strip_suffix(".cmd").unwrap_or(&name) == crate::usage::COMMAND
    };
    let Some(program) = arguments.first() else { return false };
    if command(program) || (program_name(program) == "rustyshell" && arguments.get(1).is_some_and(|word| word == crate::usage::WORD)) {
        return true;
    }
    let name = program_name(program);
    let shell = SHELLS.contains(&name.trim_start_matches('-')) || ["cmd", "pwsh", "powershell"].contains(&name.as_str());
    shell && arguments[1..].iter().any(|argument| argument.split_whitespace().next().is_some_and(command))
}

/// Whether `arguments`, a program and what it was given, start a shell that runs a command.
pub fn is_command_shell(arguments: &[String]) -> bool {
    let Some(program) = arguments.first() else { return false };
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).trim_start_matches('-').to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    let rest = &arguments[1..];
    match name {
        // `-Command`, `-File` and `-EncodedCommand`, which PowerShell also takes shortened, as `-c`.
        "pwsh" | "powershell" => rest.iter().any(|argument| {
            let argument = argument.to_ascii_lowercase();
            argument.strip_prefix(['-', '/']).is_some_and(|option| {
                !option.is_empty() && ["command", "file", "encodedcommand", "ec"].iter().any(|full| full.starts_with(option))
            })
        }),
        // `/c`, also written straight before the command, as in `/cdir`.
        "cmd" => rest.iter().any(|argument| argument.get(..2).is_some_and(|start| start.eq_ignore_ascii_case("/c"))),
        // `-c`, `-lc`, `-ic` and the like; `--rcfile` and other long options are not it.
        _ if SHELLS.contains(&name) => rest.iter().any(|argument| {
            argument.strip_prefix('-').is_some_and(|flags| {
                !flags.starts_with('-') && flags.contains('c') && flags.chars().all(|flag| flag.is_ascii_alphabetic())
            })
        }),
        _ => false,
    }
}

/// A program's name as the processes show it: without its folder and `.exe`, in small letters.
pub fn program_name(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
    name.strip_suffix(".exe").map_or_else(|| name.clone(), str::to_owned)
}

#[cfg(target_os = "linux")]
pub use linux::{Jobs, Prompt};

#[cfg(windows)]
pub use windows::{Jobs, Prompt};

#[cfg(not(any(target_os = "linux", windows)))]
pub struct Jobs;

/// Tells whether a terminal's shell waits at its prompt. Elsewhere nothing tells, so it never does.
#[cfg(not(any(target_os = "linux", windows)))]
pub struct Prompt;

#[cfg(not(any(target_os = "linux", windows)))]
impl Prompt {
    pub fn waits(&self, _shell: &str) -> bool {
        false
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
impl Jobs {
    pub fn new(_root: u32) -> Self {
        Self
    }

    pub fn prompt(&self) -> Prompt {
        Prompt
    }

    pub fn working(&mut self) -> bool {
        false
    }

    pub fn command(&mut self) -> Option<Command> {
        None
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::{HashMap, HashSet};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use super::{Command, Kind, WORK_TICKS, is_command_shell, program_name};
    use crate::terminal::command_name::command_name;

    /// How old a listing of the processes may be and still serve a terminal's look.
    const SNAPSHOT_AGE: Duration = Duration::from_millis(400);

    /// One process as `/proc/<pid>/stat` shows it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) struct Process {
        pub parent: i32,
        pub start: u64,
        /// Its own processor time and that of the children it has collected.
        pub ticks: u64,
        /// Its group, and the group its terminal gives the keyboard to.
        pub group: i32,
        pub front: i32,
    }

    pub(super) fn parse_stat(stat: &str) -> Option<Process> {
        let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        if matches!(fields.first()?.chars().next()?, 'Z' | 'X') {
            return None;
        }
        let number = |index: usize| fields.get(index)?.parse::<u64>().ok();
        let ticks = number(11)? + number(12)? + number(13)? + number(14)?;
        let signed = |index: usize| fields.get(index)?.parse::<i32>().ok();
        Some(Process { parent: signed(1)?, start: number(19)?, ticks, group: signed(2)?, front: signed(5)? })
    }

    fn arguments(pid: i32) -> Vec<String> {
        let Ok(raw) = std::fs::read(format!("/proc/{pid}/cmdline")) else { return Vec::new() };
        raw.split(|byte| *byte == 0).filter(|part| !part.is_empty()).map(|part| String::from_utf8_lossy(part).into_owned()).collect()
    }

    type Processes = Arc<HashMap<i32, Process>>;

    fn read_processes() -> HashMap<i32, Process> {
        let Ok(entries) = std::fs::read_dir("/proc") else { return HashMap::new() };
        entries
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
            .filter_map(|pid| Some((pid, parse_stat(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)?)))
            .collect()
    }

    /// Every process, read at most once in [`SNAPSHOT_AGE`] however many terminals look: each
    /// terminal looks once a second, and reading all of `/proc` for each would grow with both
    /// the terminals and the processes.
    fn snapshot() -> Processes {
        static LAST: Mutex<Option<(Instant, Processes)>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*last {
            Some((read, processes)) if read.elapsed() < SNAPSHOT_AGE => processes.clone(),
            _ => {
                let processes = Arc::new(read_processes());
                *last = Some((Instant::now(), processes.clone()));
                processes
            }
        }
    }

    /// The jobs below `root`: every command shell among its descendants, and theirs in turn,
    /// but for helpers and what they start. `kind` is asked only about descendants, never about
    /// `root`.
    pub(super) fn jobs(root: i32, processes: &HashMap<i32, Process>, mut kind: impl FnMut(i32) -> Kind) -> HashSet<i32> {
        let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
        for (pid, process) in processes {
            children.entry(process.parent).or_default().push(*pid);
        }
        let mut found = HashSet::new();
        // Each entry carries what its ancestors make of it.
        let mut stack: Vec<(i32, Kind)> = children.get(&root).into_iter().flatten().map(|pid| (*pid, Kind::Other)).collect();
        while let Some((pid, above)) = stack.pop() {
            let under = kind(pid).below(above);
            match under {
                Kind::Helper => continue,
                Kind::Job => {
                    found.insert(pid);
                }
                Kind::Other => {}
            }
            stack.extend(children.get(&pid).into_iter().flatten().map(|child| (*child, under)));
        }
        found
    }

    /// The last of the processes that started one another from `root` on, when each started
    /// only the next: with a sandbox its launchers and then the shell, and whatever the shell
    /// runs. `None` when `root` is gone or any of them runs several.
    pub(super) fn last_in_line(root: i32, processes: &HashMap<i32, Process>) -> Option<i32> {
        processes.get(&root)?;
        let mut last = root;
        loop {
            let mut children = processes.iter().filter(|(_, process)| process.parent == last).map(|(pid, _)| *pid);
            match (children.next(), children.next()) {
                (None, _) => return Some(last),
                (Some(child), None) => last = child,
                _ => return None,
            }
        }
    }

    /// The longest name `/proc/<pid>/comm` shows.
    const COMM_LENGTH: usize = 15;

    /// Tells whether a terminal's shell waits at its prompt, so a command can be typed into it.
    #[derive(Clone, Copy)]
    pub struct Prompt {
        root: i32,
    }

    impl Prompt {
        /// The folders the terminal is in: that of the program in front, and of the first one.
        pub fn folders(&self) -> Vec<std::path::PathBuf> {
            let front = std::fs::read_to_string(format!("/proc/{}/stat", self.root)).ok().and_then(|stat| parse_stat(&stat)).map(|process| process.front);
            front.into_iter().filter(|pid| *pid > 0).chain([self.root]).filter_map(|pid| std::fs::read_link(format!("/proc/{pid}/cwd")).ok()).collect()
        }

        /// Whether the terminal runs nothing but `shell`, the program its tabs start with. A
        /// shell that runs a command has a child; an agent or `ssh` in its place has another
        /// name; a shell started with `-c` reads no commands.
        pub fn waits(&self, shell: &str) -> bool {
            let Some(last) = last_in_line(self.root, &read_processes()) else { return false };
            let name = std::fs::read_to_string(format!("/proc/{last}/comm")).unwrap_or_default();
            let shell = program_name(shell);
            let shown = shell.char_indices().nth(COMM_LENGTH).map_or(shell.as_str(), |(end, _)| &shell[..end]);
            !shown.is_empty() && name.trim_end().eq_ignore_ascii_case(shown) && !is_command_shell(&arguments(last))
        }
    }

    /// Looks at the jobs of one terminal now and then and tells whether they worked between looks.
    pub struct Jobs {
        root: i32,
        /// Processor time seen last, by process and its start, so a reused number starts afresh.
        seen: HashMap<(i32, u64), u64>,
        /// What a process is, which its arguments tell once and for all.
        shells: HashMap<(i32, u64), Kind>,
    }

    impl Jobs {
        pub fn new(root: u32) -> Self {
            Self { root: root as i32, seen: HashMap::new(), shells: HashMap::new() }
        }

        pub fn prompt(&self) -> Prompt {
            Prompt { root: self.root }
        }

        pub fn working(&mut self) -> bool {
            let processes = snapshot();
            let shells = &mut self.shells;
            shells.retain(|(pid, start), _| processes.get(pid).is_some_and(|process| process.start == *start));
            let found = jobs(self.root, &processes, |pid| {
                let key = (pid, processes[&pid].start);
                *shells.entry(key).or_insert_with(|| Kind::of(&arguments(pid)))
            });
            let now: HashMap<(i32, u64), u64> = found.iter().map(|pid| ((*pid, processes[pid].start), processes[pid].ticks)).collect();
            // A job that appeared since the last look counts with all it has spent.
            let spent: u64 = now.iter().map(|(key, ticks)| ticks.saturating_sub(self.seen.get(key).copied().unwrap_or(0))).sum();
            self.seen = now;
            spent >= WORK_TICKS
        }

        /// The command in front: the first of the group that has the terminal's keyboard. The
        /// shell itself is that group while it waits at its prompt.
        pub fn command(&mut self) -> Option<Command> {
            let processes = snapshot();
            let front = processes.get(&self.root)?.front;
            if front <= 0 || front == self.root {
                return None;
            }
            // The first may have ended before the others of its pipe.
            let of_group = || processes.iter().filter(|(_, process)| process.group == front).map(|(pid, _)| *pid).min();
            let pid = if processes.contains_key(&front) { front } else { of_group()? };
            Some(Command { process: (pid as u32, processes[&pid].start), name: command_name(&arguments(pid))? })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn process(parent: i32) -> Process {
            Process { parent, start: 1, ticks: 0, group: 1, front: 1 }
        }

        #[test]
        fn reads_the_parent_start_and_time() {
            let stat = "42 (my (odd) name) S 7 42 42 0 -1 4194560 100 0 0 0 5 6 7 8 20 0 1 0 999 0 0";
            assert_eq!(parse_stat(stat), Some(Process { parent: 7, start: 999, ticks: 26, group: 42, front: -1 }));
            assert_eq!(parse_stat("42 (gone) Z 7 42 42 0 -1 0 0 0 0 0 5 6 7 8 20 0 1 0 999"), None);
        }

        #[test]
        fn jobs_are_command_shells_below_the_root_and_what_they_run() {
            // root 1 → agent 2 → shell 3 → build 4; agent 2 → server 5; root → plain shell 6.
            let processes = HashMap::from([(2, process(1)), (3, process(2)), (4, process(3)), (5, process(2)), (6, process(1)), (9, process(8))]);
            let mut found: Vec<i32> = jobs(1, &processes, |pid| if pid == 3 { Kind::Job } else { Kind::Other }).into_iter().collect();
            found.sort_unstable();
            assert_eq!(found, [3, 4]);
            // Claude Code's status line through a shell: agent 2 → helper 5 → its shell 6 → 7.
            let processes = HashMap::from([(2, process(1)), (5, process(2)), (6, process(5)), (7, process(6))]);
            let kind = |pid| match pid {
                5 => Kind::Helper,
                6 => Kind::Job,
                _ => Kind::Other,
            };
            assert!(jobs(1, &processes, kind).is_empty());
        }

        #[test]
        fn the_line_ends_where_nothing_more_runs() {
            // launcher 1 → launcher 2 → shell 3; shell 5 → two commands.
            let processes = HashMap::from([(1, process(0)), (2, process(1)), (3, process(2)), (5, process(0)), (6, process(5)), (7, process(5))]);
            assert_eq!(last_in_line(1, &processes), Some(3));
            assert_eq!(last_in_line(3, &processes), Some(3));
            assert_eq!(last_in_line(5, &processes), None);
            assert_eq!(last_in_line(9, &processes), None);
        }

        #[test]
        fn a_shell_waits_only_while_it_runs_nothing() {
            use std::process::{Command, Stdio};
            let wait = |prompt: Prompt, shell: &str, expected: bool| {
                let started = Instant::now();
                while prompt.waits(shell) != expected {
                    assert!(started.elapsed() < Duration::from_secs(5), "{shell} waits: {}", !expected);
                    std::thread::sleep(Duration::from_millis(20));
                }
            };
            // `cat` stands for a shell that reads its commands.
            let mut idle = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().expect("cat");
            let prompt = Jobs::new(idle.id()).prompt();
            wait(prompt, "/usr/bin/cat", true);
            assert!(!prompt.waits("zsh"), "another program is there");
            drop(idle.stdin.take());
            let _ = idle.wait();
            assert!(!prompt.waits("cat"), "it ended");
            let mut busy = Command::new("sh").args(["-c", "sleep 5; true"]).spawn().expect("sh");
            let prompt = Jobs::new(busy.id()).prompt();
            wait(prompt, "sleep", true);
            assert!(!prompt.waits("sh"), "it runs a command");
            let _ = busy.kill();
            let _ = busy.wait();
        }

        /// A terminal's shell stand-in that runs `script` as a job, in a group of its own.
        fn root(script: &str) -> std::process::Child {
            use std::os::unix::process::CommandExt;
            // The trailing `true` keeps the outer shell from replacing itself with the inner one.
            let outer = format!("sh -c '{script}; true'; true");
            std::process::Command::new("sh").args(["-c", &outer]).process_group(0).spawn().expect("sh")
        }

        fn end(mut child: std::process::Child) {
            // SAFETY: signals the group this test started.
            unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
            let _ = child.wait();
        }

        #[test]
        fn a_running_background_command_is_work() {
            let child = root("while :; do :; done");
            let mut jobs = Jobs::new(child.id());
            jobs.working();
            let mut working = false;
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if jobs.working() {
                    working = true;
                    break;
                }
            }
            end(child);
            assert!(working);
        }

        #[test]
        fn a_waiting_background_command_is_not() {
            let child = root("sleep 5");
            let mut jobs = Jobs::new(child.id());
            std::thread::sleep(std::time::Duration::from_millis(200));
            jobs.working();
            std::thread::sleep(std::time::Duration::from_millis(300));
            let working = jobs.working();
            end(child);
            assert!(!working);
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::collections::{HashMap, HashSet};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, LocalFree, UNICODE_STRING};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList, QueryInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

    use super::{Command, Kind, is_command_shell, program_name};
    use crate::terminal::command_name::{command_name, is_idle_shell};

    /// Processor time, in units of 100 nanoseconds, the jobs must spend between two looks to
    /// count as work: 30 milliseconds, as on Linux.
    const WORK_TIME: u64 = 300_000;

    /// How old a listing of the processes may be and still serve a terminal's look.
    const SNAPSHOT_AGE: Duration = Duration::from_millis(400);

    type Parents = Arc<HashMap<u32, u32>>;

    /// Every process and its parent, listed at most once in [`SNAPSHOT_AGE`] however many
    /// terminals look: they look one after another, and a listing for each would grow with both
    /// the terminals and the processes.
    fn parents() -> Parents {
        static LAST: Mutex<Option<(Instant, Parents)>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*last {
            Some((read, parents)) if read.elapsed() < SNAPSHOT_AGE => parents.clone(),
            _ => {
                let parents = Arc::new(read_parents());
                *last = Some((Instant::now(), parents.clone()));
                parents
            }
        }
    }

    /// Each process and its parent. Windows keeps a parent's number after the parent ends, so a
    /// number may name a newer process; [`Jobs::working`] tells them apart by their start.
    fn read_parents() -> HashMap<u32, u32> {
        let mut parents = HashMap::new();
        // SAFETY: a snapshot of the processes, closed below; the entry's size is set as required.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return parents;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot, &mut entry) != 0;
            while more {
                parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
                more = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
        }
        parents
    }

    struct Process(HANDLE);

    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: the handle was opened by `open` and is closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn open(pid: u32) -> Option<Process> {
        open_with(pid, PROCESS_QUERY_LIMITED_INFORMATION)
    }

    fn open_with(pid: u32, rights: u32) -> Option<Process> {
        // SAFETY: plain call; a null handle means the process is gone or not ours.
        let handle = unsafe { OpenProcess(rights, 0, pid) };
        (!handle.is_null()).then_some(Process(handle))
    }

    /// A job object holding a terminal's shell and all it starts. It limits nothing and ends
    /// nothing; it only lists its members.
    struct Job(HANDLE);

    // SAFETY: a job handle may be used from any thread, and by several at once.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle was made by `Job::of` and is closed once. The job itself lives
            // on while it has members, and does nothing to them.
            unsafe { CloseHandle(self.0) };
        }
    }

    impl Job {
        /// Puts the process `root` in a new job, or tells that it cannot be done.
        fn of(root: u32) -> Option<Self> {
            let process = open_with(root, PROCESS_SET_QUOTA | PROCESS_TERMINATE)?;
            // SAFETY: a nameless job with default security; both handles are live.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let job = Self(handle);
                // No leave to break away: Git for Windows' programs start others outside the
                // job wherever that is allowed, and those are the very ones looked for.
                (AssignProcessToJobObject(job.0, process.0) != 0).then_some(job)
            }
        }

        /// The numbers of the processes in the job.
        fn members(&self) -> HashSet<u32> {
            let mut capacity = 256usize;
            loop {
                let bytes = size_of::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() + capacity * size_of::<usize>();
                // Whole u64s, so the list at its start is aligned.
                let mut buffer = vec![0u64; bytes.div_ceil(8)];
                let list = buffer.as_mut_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
                // SAFETY: the buffer holds `bytes` bytes; the list read back lies within it, as
                // the count of numbers in it never exceeds what the buffer could take.
                unsafe {
                    let ok = QueryInformationJobObject(self.0, JobObjectBasicProcessIdList, list.cast(), bytes as u32, std::ptr::null_mut()) != 0;
                    let assigned = (*list).NumberOfAssignedProcesses as usize;
                    let listed = ((*list).NumberOfProcessIdsInList as usize).min(capacity);
                    if !ok && assigned > capacity && capacity < 1 << 16 {
                        capacity = assigned * 2;
                        continue;
                    }
                    let first = (&raw const (*list).ProcessIdList).cast::<usize>();
                    return std::slice::from_raw_parts(first, listed).iter().map(|pid| *pid as u32).collect();
                }
            }
        }

        #[cfg(test)]
        fn end(&self) {
            // SAFETY: ends the members of a job this test made.
            unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.0, 1) };
        }
    }

    fn ticks(time: FILETIME) -> u64 {
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
    }

    impl Process {
        /// When it started, and the processor time it has spent.
        fn times(&self) -> Option<(u64, u64)> {
            let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
            // SAFETY: four FILETIMEs to fill for an open handle.
            let ok = unsafe { GetProcessTimes(self.0, &mut created, &mut exited, &mut kernel, &mut user) } != 0;
            ok.then(|| (ticks(created), ticks(kernel) + ticks(user)))
        }

        /// The file of its program.
        fn file(&self) -> Option<std::path::PathBuf> {
            let mut buffer = vec![0u16; 1024];
            let mut length = buffer.len() as u32;
            // SAFETY: the buffer holds `length` letters, which the call sets to those it wrote.
            let ok = unsafe { QueryFullProcessImageNameW(self.0, 0, buffer.as_mut_ptr(), &mut length) } != 0;
            ok.then(|| String::from_utf16_lossy(&buffer[..length as usize]).into())
        }

        fn arguments(&self) -> Vec<String> {
            self.command_line().map(|line| split(&line)).unwrap_or_default()
        }

        fn command_line(&self) -> Option<String> {
            let mut size = 0u32;
            // SAFETY: the first call only reports the size the second one needs.
            unsafe { NtQueryInformationProcess(self.0, ProcessCommandLineInformation, std::ptr::null_mut(), 0, &mut size) };
            if size == 0 {
                return None;
            }
            // Whole u64s, so the UNICODE_STRING at its start is aligned.
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            // SAFETY: the buffer holds `size` bytes; on success it starts with a UNICODE_STRING
            // whose text lies inside the buffer.
            unsafe {
                let status = NtQueryInformationProcess(self.0, ProcessCommandLineInformation, buffer.as_mut_ptr().cast(), size, &mut size);
                if status < 0 {
                    return None;
                }
                let text = &*buffer.as_ptr().cast::<UNICODE_STRING>();
                if text.Buffer.is_null() {
                    return None;
                }
                let units = std::slice::from_raw_parts(text.Buffer, usize::from(text.Length) / 2);
                Some(String::from_utf16_lossy(units))
            }
        }
    }

    /// Whether the program in `file` opens windows of its own rather than writing to a console.
    /// Its header tells; what cannot be read counts as one for the console.
    fn has_windows(file: &std::path::Path) -> bool {
        use std::io::Read;
        const WINDOWS_PROGRAM: u8 = 2;
        let mut head = Vec::new();
        let read = std::fs::File::open(file).and_then(|file| file.take(4096).read_to_end(&mut head));
        // Where the header begins stands at 0x3c, and the kind of program 92 bytes into it.
        let at = head.get(0x3c..0x40).and_then(|bytes| bytes.try_into().ok()).map(u32::from_le_bytes);
        read.is_ok() && at.and_then(|at| head.get(at as usize + 92)) == Some(&WINDOWS_PROGRAM)
    }

    /// Splits a command line as programs themselves do.
    fn split(line: &str) -> Vec<String> {
        if line.trim().is_empty() {
            return Vec::new();
        }
        let wide: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let mut count = 0;
        // SAFETY: a terminated string in; the returned array is read within its count and freed.
        unsafe {
            let list = CommandLineToArgvW(wide.as_ptr(), &mut count);
            if list.is_null() {
                return Vec::new();
            }
            let arguments = (0..count as usize)
                .map(|index| {
                    let argument = *list.add(index);
                    let length = (0..).take_while(|offset| *argument.add(*offset) != 0).count();
                    String::from_utf16_lossy(std::slice::from_raw_parts(argument, length))
                })
                .collect();
            LocalFree(list.cast());
            arguments
        }
    }

    /// Looks at the jobs of one terminal now and then and tells whether they worked between looks.
    pub struct Jobs {
        root: u32,
        /// Processor time seen last, by process and its start, so a reused number starts afresh.
        seen: HashMap<(u32, u64), u64>,
        /// What a process is: a command shell starts a job, and so does a process left without
        /// a parent while a job ran; a helper's time is no work. Its command line tells once and
        /// for all.
        shells: HashMap<(u32, u64), Kind>,
        /// The root's command line, read once.
        root_arguments: Option<Vec<String>>,
        /// Lists what the root started; `None` if the root could not be put in a job.
        job: Option<Arc<Job>>,
        /// Which of the processes the shell started have windows of their own.
        windowed: HashMap<(u32, u64), bool>,
    }

    /// Tells whether a terminal's shell waits at its prompt, so a command can be typed into it.
    #[derive(Clone)]
    pub struct Prompt {
        root: u32,
        job: Option<Arc<Job>>,
    }

    impl Prompt {
        /// Whether the terminal runs nothing but `shell`, the program its tabs start with. The
        /// processes from the root on must each have started only the next, which Git for
        /// Windows' launchers do before the shell, and the last must be the shell. One that
        /// runs a command has a child; an agent in its place has another name; a shell started
        /// to run a command reads none. A process the parents do not lead to may be anything,
        /// so without the job's list nothing is told.
        pub fn waits(&self, shell: &str) -> bool {
            let Some(job) = &self.job else { return false };
            let Some((mut last_start, _)) = open(self.root).and_then(|process| process.times()) else { return false };
            let parents = read_parents();
            let mut last = self.root;
            let mut line = HashSet::from([last]);
            loop {
                let children: Vec<(u32, u64)> = parents
                    .iter()
                    .filter(|(pid, parent)| **parent == last && **pid != last)
                    .filter_map(|(pid, _)| Some((*pid, open(*pid)?.times()?.0)))
                    // Started before its parent: the parent's number was reused, so it is no child.
                    .filter(|(_, start)| *start >= last_start)
                    .collect();
                match children[..] {
                    [] => break,
                    [(pid, start)] if line.insert(pid) => (last, last_start) = (pid, start),
                    _ => return false,
                }
            }
            if !job.members().iter().all(|pid| line.contains(pid)) {
                return false;
            }
            let arguments = open(last).and_then(|process| process.command_line()).map(|line| split(&line)).unwrap_or_default();
            let shell = program_name(shell);
            !shell.is_empty() && arguments.first().is_some_and(|program| program_name(program) == shell) && !is_command_shell(&arguments)
        }
    }

    /// Whether `child` is `root` started again: Git for Windows' `bin\bash.exe` and `bin\sh.exe`
    /// are launchers that run `usr\bin\bash.exe` with the same arguments.
    fn relaunched(root: &[String], child: &[String]) -> bool {
        !root.is_empty() && root.len() == child.len() && root[1..] == child[1..]
    }

    impl Jobs {
        pub fn new(root: u32) -> Self {
            Self { root, seen: HashMap::new(), shells: HashMap::new(), root_arguments: None, job: Job::of(root).map(Arc::new), windowed: HashMap::new() }
        }

        pub fn prompt(&self) -> Prompt {
            Prompt { root: self.root, job: self.job.clone() }
        }

        pub fn working(&mut self) -> bool {
            let Some(root) = open(self.root) else { return false };
            let Some((root_start, _)) = root.times() else { return false };
            if self.root_arguments.is_none() {
                self.root_arguments = Some(root.command_line().map(|line| split(&line)).unwrap_or_default());
            }
            let root_arguments = self.root_arguments.as_deref().unwrap_or_default();
            let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
            for (&pid, &parent) in parents().iter() {
                if pid != parent {
                    children.entry(parent).or_default().push(pid);
                }
            }
            let mut now = HashMap::new();
            let mut alive = HashSet::new();
            let mut reached = HashSet::from([self.root]);
            // Each entry carries its parent's start and what its ancestors make of it.
            let mut stack: Vec<(u32, u64, Kind)> =
                children.get(&self.root).into_iter().flatten().map(|pid| (*pid, root_start, Kind::Other)).collect();
            while let Some((pid, parent_start, above)) = stack.pop() {
                let Some(process) = open(pid) else { continue };
                let Some((start, spent)) = process.times() else { continue };
                // Started before its parent: the parent's number was reused, so it is no child.
                if start < parent_start {
                    continue;
                }
                let key = (pid, start);
                alive.insert(key);
                reached.insert(pid);
                let own = *self.shells.entry(key).or_insert_with(|| {
                    let arguments = process.command_line().map(|line| split(&line)).unwrap_or_default();
                    // The root's own launcher child stands for the root, which is never a job.
                    let root_again = parent_start == root_start && relaunched(root_arguments, &arguments);
                    if root_again { Kind::Other } else { Kind::of(&arguments) }
                });
                let under = own.below(above);
                if under == Kind::Job {
                    now.insert(key, spent);
                }
                stack.extend(children.get(&pid).into_iter().flatten().map(|child| (*child, start, under)));
            }

            // What the root started but its parents no longer lead to.
            let members = self.job.as_deref().map(Job::members).unwrap_or_default();
            let lost: HashMap<u32, (Process, u64, u64)> = members
                .iter()
                .filter(|pid| !reached.contains(pid))
                .filter_map(|pid| {
                    let process = open(*pid)?;
                    let (start, spent) = process.times()?;
                    Some((*pid, (process, start, spent)))
                })
                .collect();
            let parent_of: HashMap<u32, u32> = children.iter().flat_map(|(parent, pids)| pids.iter().map(|pid| (*pid, *parent))).collect();
            // The parent of a lost process, if it is lost as well and no later process under
            // the parent's number.
            let lost_parent = |pid: u32, start: u64| {
                let parent = *parent_of.get(&pid)?;
                lost.get(&parent).is_some_and(|(_, parent_start, _)| *parent_start <= start).then_some(parent)
            };
            // The oldest first, so that one left by another finds the other already a job.
            let mut tops: Vec<(u64, u32)> =
                lost.iter().filter(|(pid, (_, start, _))| lost_parent(**pid, *start).is_none()).map(|(pid, (_, start, _))| (*start, *pid)).collect();
            tops.sort_unstable();
            for (top_start, top) in tops {
                let key = (top, top_start);
                let job = match self.shells.get(&key) {
                    Some(job) => *job,
                    None => {
                        // A job running when it started is what left it: the terminal's shell
                        // keeps what it starts itself, unless it is Git for Windows' own, and
                        // then it runs one thing at a time. A helper left by its shell is still one.
                        let during_a_job = self.seen.keys().chain(now.keys()).any(|(_, start)| *start <= top_start);
                        let own = lost[&top].0.command_line().map_or(Kind::Other, |line| Kind::of(&split(&line)));
                        let job = if own == Kind::Other && during_a_job { Kind::Job } else { own };
                        self.shells.insert(key, job);
                        job
                    }
                };
                let mut stack = vec![(top, job)];
                while let Some((pid, above)) = stack.pop() {
                    let (process, start, spent) = &lost[&pid];
                    let key = (pid, *start);
                    alive.insert(key);
                    let own = if pid == top {
                        Kind::Other
                    } else {
                        *self.shells.entry(key).or_insert_with(|| process.command_line().map_or(Kind::Other, |line| Kind::of(&split(&line))))
                    };
                    let under = own.below(above);
                    if under == Kind::Job {
                        now.insert(key, *spent);
                    }
                    let below = children.get(&pid).into_iter().flatten().filter(|child| lost_parent(**child, lost.get(child).map_or(0, |process| process.1)) == Some(pid));
                    stack.extend(below.map(|child| (*child, under)));
                }
            }
            self.shells.retain(|key, _| alive.contains(key));
            // A job that appeared since the last look counts with all it has spent.
            let spent: u64 = now.iter().map(|(key, time)| time.saturating_sub(self.seen.get(key).copied().unwrap_or(0))).sum();
            self.seen = now;
            spent >= WORK_TIME
        }

        /// The command the terminal's shell runs. The shell is the last one that reads what is
        /// typed among the processes that started one another from the root on; what it started
        /// last is the command, unless that has windows of its own, for which no shell waits.
        pub fn command(&mut self) -> Option<Command> {
            let parents = parents();
            // Started before its parent: the parent's number was reused, so it is no child.
            let below = |parent: u32, parent_start: u64| -> Vec<(u32, u64, Process)> {
                let children = parents.iter().filter(|(pid, of)| **of == parent && **pid != parent);
                let opened = children.filter_map(|(pid, _)| {
                    let process = open(*pid)?;
                    Some((*pid, process.times()?.0, process))
                });
                opened.filter(|(_, start, _)| *start >= parent_start).collect()
            };
            let root = open(self.root)?;
            let start = root.times()?.0;
            let mut line = HashSet::from([self.root]);
            let (mut last, mut children) = (root, below(self.root, start));
            let mut started = Vec::new();
            loop {
                let shell = is_idle_shell(&last.arguments());
                let only = if children.len() == 1 { children.pop() } else { None };
                let Some((pid, start, process)) = only.filter(|(pid, ..)| line.insert(*pid)) else {
                    if shell {
                        started = children;
                    }
                    break;
                };
                children = below(pid, start);
                if shell {
                    started = vec![(pid, start, open(pid)?)];
                }
                last = process;
            }
            started.sort_by_key(|(_, start, _)| std::cmp::Reverse(*start));
            self.windowed.retain(|(pid, start), _| started.iter().any(|(other, at, _)| (other, at) == (pid, start)));
            started.into_iter().find_map(|(pid, start, process)| {
                let windowed = *self.windowed.entry((pid, start)).or_insert_with(|| process.file().is_some_and(|file| has_windows(&file)));
                let name = if windowed { None } else { command_name(&process.arguments()) };
                name.map(|name| Command { process: (pid, start), name })
            })
        }
    }

    #[cfg(test)]
    mod tests {
        use std::os::windows::process::CommandExt;
        use std::process::{Child, Command, Stdio};
        use std::time::Duration;

        use super::*;

        #[test]
        fn a_launcher_s_shell_is_the_root_again() {
            let words = |line: &str| line.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
            let root = words(r"C:\Git\bin\sh.exe -c x");
            assert!(relaunched(&root, &words(r"C:\Git\usr\bin\sh.exe -c x")));
            assert!(!relaunched(&root, &words(r"C:\Git\usr\bin\sh.exe -c y")));
            assert!(relaunched(&root, &words(r"C:\Git\usr\bin\bash.exe -c x")));
        }

        #[test]
        fn splits_command_lines_as_programs_do() {
            let line = r#""C:\Program Files\Git\bin\bash.exe" -c "echo a b""#;
            assert_eq!(split(line), [r"C:\Program Files\Git\bin\bash.exe", "-c", "echo a b"]);
            assert!(split("").is_empty());
        }

        /// A terminal's shell stand-in that runs `command` as a job through `cmd /c`.
        fn root(command: &str) -> Child {
            Command::new("cmd")
                .raw_arg(format!("/c cmd /c {command}"))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("cmd")
        }

        fn end(mut child: Child) {
            let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).output();
            let _ = child.wait();
        }

        /// Looks until the jobs work. A busy computer takes seconds to start the programs alone.
        fn comes_to_work(jobs: &mut Jobs) -> bool {
            let end = Instant::now() + Duration::from_secs(30);
            while Instant::now() < end {
                std::thread::sleep(Duration::from_millis(100));
                if jobs.working() {
                    return true;
                }
            }
            false
        }

        #[test]
        fn reads_its_own_command_line() {
            let me = open(std::process::id()).expect("open");
            let line = me.command_line().expect("line");
            assert!(line.contains("rustyshell"), "{line}");
            assert!(me.times().is_some_and(|(start, _)| start > 0));
        }

        #[test]
        fn programs_with_windows_are_told_from_those_for_a_console() {
            let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").expect("the system's folder")).join("System32");
            assert!(has_windows(&system.join("mspaint.exe")) || has_windows(&system.join("write.exe")) || has_windows(&system.join("taskmgr.exe")));
            assert!(!has_windows(&system.join("ping.exe")) && !has_windows(&system.join("missing.exe")));
        }

        #[test]
        fn a_running_background_command_is_work() {
            let child = root("for /l %i in (0,0,1) do @rem");
            let mut jobs = Jobs::new(child.id());
            jobs.working();
            let working = comes_to_work(&mut jobs);
            end(child);
            assert!(working);
        }

        /// Agents on Windows mostly run their commands through Git for Windows' bash.
        #[test]
        fn a_command_in_git_bash_is_work() {
            let shell = crate::git::script_shell();
            let child = Command::new("cmd")
                .raw_arg(format!("/c \"\"{shell}\" -c \"while :; do :; done\"\""))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("cmd");
            let mut jobs = Jobs::new(child.id());
            jobs.working();
            let working = comes_to_work(&mut jobs);
            end(child);
            assert!(working);
        }

        /// A program of Git for Windows that starts another ends, and the other has no parent.
        #[test]
        fn a_command_left_without_a_parent_is_work() {
            let shell = crate::git::script_shell();
            // It stops by itself too, should ending the job fail.
            let script = "sh -c 'while [ $SECONDS -lt 20 ]; do :; done; true'; true";
            let child = Command::new("cmd")
                .raw_arg(format!("/c \"\"{shell}\" -c \"{script}\"\""))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("cmd");
            let mut jobs = Jobs::new(child.id());
            assert!(jobs.job.is_some(), "the root is in a job");
            // The first looks see the shells start; the loop then runs in a process they left.
            std::thread::sleep(Duration::from_millis(3000));
            jobs.working();
            let working = comes_to_work(&mut jobs);
            if let Some(job) = &jobs.job {
                job.end();
            }
            end(child);
            assert!(working);
        }

        #[test]
        fn a_waiting_background_command_is_not() {
            let child = root("ping -n 8 127.0.0.1");
            let mut jobs = Jobs::new(child.id());
            std::thread::sleep(Duration::from_millis(1000));
            jobs.working();
            std::thread::sleep(Duration::from_millis(500));
            let working = jobs.working();
            end(child);
            assert!(!working);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, is_command_shell};

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn tells_command_shells_from_interactive_ones() {
        assert!(is_command_shell(&words("/bin/bash -c ls")));
        assert!(is_command_shell(&words("bash -lc ls")));
        assert!(is_command_shell(&words("/usr/bin/zsh -c -l source x")));
        assert!(is_command_shell(&words("pwsh.exe -Command ls")));
        assert!(is_command_shell(&words("powershell.exe -NoProfile -c ls")));
        assert!(is_command_shell(&words("C:\\Windows\\PowerShell.EXE -EncodedCommand AAA")));
        assert!(is_command_shell(&words("pwsh -File build.ps1")));
        assert!(!is_command_shell(&words("powershell -ExecutionPolicy Bypass -NoExit")));
        assert!(!is_command_shell(&words("pwsh -NoLogo")));
        assert!(is_command_shell(&words("cmd.exe /c dir")));
        assert!(is_command_shell(&words("C:\\Windows\\system32\\cmd.exe /S /C dir")));
        assert!(!is_command_shell(&words("cmd.exe /k")));
        assert!(!is_command_shell(&words("cmd.exe")));
        assert!(is_command_shell(&words("C:\\Program\\Git\\usr\\bin\\bash.exe -c -l ls")));
        assert!(!is_command_shell(&words("-zsh")));
        assert!(!is_command_shell(&words("bash --rcfile x")));
        assert!(!is_command_shell(&words("node -c x")));
        assert!(!is_command_shell(&words("bash -i")));
    }

    #[test]
    fn claude_codes_status_line_is_no_job() {
        let kind = |arguments: &[&str]| Kind::of(&arguments.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>());
        assert_eq!(kind(&["/bin/sh", "-c", "rustyshell-usage"]), Kind::Helper);
        assert_eq!(kind(&["bash", "-c", "rustyshell-usage hook"]), Kind::Helper);
        assert_eq!(kind(&["C:\\Git\\usr\\bin\\bash.exe", "-c", "-l", "\"rustyshell-usage\""]), Kind::Helper);
        assert_eq!(kind(&["/bin/sh", "/run/rustyshell/bin/rustyshell-usage"]), Kind::Helper);
        assert_eq!(kind(&["cmd.exe", "/d", "/s", "/c", "rustyshell-usage.cmd hook"]), Kind::Helper);
        assert_eq!(kind(&["/home/me/.local/bin/rustyshell-usage", "hook"]), Kind::Helper);
        assert_eq!(kind(&["C:\\Users\\me\\rustyshell.exe", "usage"]), Kind::Helper);
        assert_eq!(kind(&["bash", "-c", "cargo build"]), Kind::Job);
        assert_eq!(kind(&["bash", "-c", "grep rustyshell-usage src"]), Kind::Job);
        assert_eq!(kind(&["vim", "rustyshell-usage"]), Kind::Other);
        assert_eq!(kind(&["rustyshell", "link"]), Kind::Other);
        assert_eq!(Kind::Job.below(Kind::Helper), Kind::Helper);
        assert_eq!(Kind::Other.below(Kind::Job), Kind::Job);
        assert_eq!(Kind::Other.below(Kind::Other), Kind::Other);
    }
}
