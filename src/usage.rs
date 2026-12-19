//! Claude Code's subscription limits and context, for the status bar.
//!
//! Claude Code tells these only to its status line command, as JSON on its input. With the
//! user's consent that command is `rustyshell-usage`, which keeps the few numbers wanted
//! in a file of the terminal it runs in. The application reads the files of its terminals now
//! and then. Claude Code runs the command again every few seconds, so a file that stopped
//! changing means no Claude Code runs there any more.
//!
//! A sandbox writes its file itself, so the application reads it as untrusted: without following
//! a link, only as a small regular file, and only for numbers.
//!
//! The same command, as `rustyshell-usage hook`, is Claude Code's hook for the moments it
//! starts and stops waiting for the user's answer: a permission to give or a question to answer.
//! It leaves the time of the asking in a second file next to the first, and the terminal's mark
//! shows it until the user types there or Claude Code goes on.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::terminal::TerminalId;

/// Names the file a terminal's Claude Code leaves its numbers in.
pub const VARIABLE: &str = "RUSTYSHELL_USAGE";
/// The folder of that file inside a terminal's own folder. A sandbox sees it writable.
pub const FOLDER: &str = "usage";
pub const FILE: &str = "usage.json";
/// The command that records the numbers: this program under another name, next to
/// `rustyshell-link` on every terminal's `PATH`. Claude Code's settings run it as the status line.
pub const COMMAND: &str = "rustyshell-usage";
/// The same as the program's first word, for where a second name needs a script: `rustyshell usage`.
pub const WORD: &str = "usage";
/// The file next to [`FILE`] with the time the terminal's Claude Code began to wait for an
/// answer, in milliseconds since 1970, or 0 when it does not wait.
pub const ASK_FILE: &str = "asks";
/// The command's first argument when Claude Code runs it as a hook.
const HOOK_WORD: &str = "hook";
/// The tools that are questions to the user by themselves.
const QUESTIONS: &str = "AskUserQuestion|ExitPlanMode";
/// The moments Claude Code runs the hook at, each with the tools it is limited to.
const HOOK_EVENTS: [(&str, Option<&str>); 6] = [
    ("Notification", None),
    ("PreToolUse", Some(QUESTIONS)),
    ("PostToolUse", Some(QUESTIONS)),
    ("UserPromptSubmit", None),
    ("Stop", None),
    ("SessionEnd", None),
];
/// How often Claude Code runs the command while nothing else happens, in seconds.
/// Claude Code also runs it whenever an answer arrives, so the numbers follow the work at once;
/// this only shows that it still runs.
const REFRESH_SECONDS: u64 = 30;
/// Numbers older than this belong to a Claude Code that has ended.
const FRESH: Duration = Duration::from_secs(75);
/// Often, as a Claude Code that waits for an answer should show soon.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// The status bar tells how long a limit has left, so it is drawn again this often at least.
const TELL_EVERY: Duration = Duration::from_secs(60);
/// Times of starting over this near, in seconds, are of the same window of a limit.
const SAME_WINDOW: i64 = 120;
const MAX_FILE_BYTES: u64 = 16 * 1024;
const MAX_ASK_BYTES: u64 = 32;
const MAX_INPUT_BYTES: u64 = 1024 * 1024;
const MAX_SETTINGS_BYTES: u64 = 4 * 1024 * 1024;

/// One of the subscription's limits.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    /// Percent of the limit used.
    pub used: f64,
    /// When the limit starts over, in seconds since 1970.
    #[serde(default)]
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub five_hour: Option<Limit>,
    #[serde(default)]
    pub seven_day: Option<Limit>,
    /// Percent of the context window in use.
    #[serde(default)]
    pub context: Option<f64>,
}

fn percent(value: Option<&Value>) -> Option<f64> {
    value?.as_f64().filter(|number| number.is_finite()).map(|number| number.clamp(0.0, 999.0))
}

fn limit(value: &Value, name: &str) -> Option<Limit> {
    let window = value.pointer(&format!("/rate_limits/{name}"))?;
    Some(Limit { used: percent(window.get("used_percentage"))?, resets_at: window.get("resets_at").and_then(Value::as_i64) })
}

impl Usage {
    /// Reads what Claude Code hands its status line command. Parts it leaves out stay out: the
    /// limits come only with a subscription, and only after the session's first answer.
    pub fn from_status_line(input: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(input).ok()?;
        Some(Self {
            five_hour: limit(&value, "five_hour"),
            seven_day: limit(&value, "seven_day"),
            context: percent(value.pointer("/context_window/used_percentage")),
        })
    }

    /// The numbers as read back from a file, which a sandbox may have written.
    fn checked(self) -> Self {
        let check = |limit: Limit| Some(Limit { used: percent(Some(&json!(limit.used)))?, ..limit });
        Self {
            five_hour: self.five_hour.and_then(check),
            seven_day: self.seven_day.and_then(check),
            context: self.context.and_then(|context| percent(Some(&json!(context)))),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.five_hour.is_none() && self.seven_day.is_none() && self.context.is_none()
    }
}

/// How long until `resets_at`, in its two largest units, such as `2h 10m`.
pub fn time_left(resets_at: i64, now: i64) -> Option<String> {
    let minutes = (resets_at - now).checked_div(60).filter(|minutes| *minutes > 0)?;
    let (days, hours, minutes) = (minutes / 1440, minutes % 1440 / 60, minutes % 60);
    Some(match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, _) => format!("{hours}h {minutes}m"),
        _ => format!("{days}d {hours}h"),
    })
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

/// Now in milliseconds since 1970, as the time of an asking and of the user's typing.
pub fn now_millis() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

/// `rustyshell-usage`, with what it was given: the status line command, or with `hook` the hook.
pub fn run(arguments: &[String]) -> ExitCode {
    if arguments.first().map(String::as_str) == Some(HOOK_WORD) { note_hook() } else { record() }
}

/// What a hook's input tells: `Some(true)` when Claude Code starts to wait for an answer,
/// `Some(false)` when it goes on or ends, `None` when it tells neither.
fn asks(input: &str) -> Option<bool> {
    let value: Value = serde_json::from_str(input).ok()?;
    let field = |name: &str| value.get(name).and_then(Value::as_str);
    match field("hook_event_name")? {
        "Notification" => match field("notification_type") {
            Some("permission_prompt" | "elicitation_dialog") => Some(true),
            // Such as the reminder that it has been idle, which is no question.
            Some(_) => None,
            // Older versions name no kind and say it in words.
            None => field("message").is_some_and(|message| message.to_ascii_lowercase().contains("permission")).then_some(true),
        },
        "PreToolUse" => Some(true),
        _ => Some(false),
    }
}

/// `rustyshell-usage hook`: takes a hook's input and leaves whether Claude Code waits for an
/// answer next to the terminal's numbers. Like [`record`] it prints nothing, which leaves Claude
/// Code to go on as it would, and never fails.
fn note_hook() -> ExitCode {
    let mut input = String::new();
    let read = io::stdin().take(MAX_INPUT_BYTES).read_to_string(&mut input).is_ok();
    if let (true, Some(path), Some(asks)) = (read, std::env::var_os(VARIABLE), asks(&input)) {
        let time = if asks { now_millis() } else { 0 };
        let _ = replace(&Path::new(&path).with_file_name(ASK_FILE), time.to_string().as_bytes());
    }
    ExitCode::SUCCESS
}

/// `rustyshell-usage`: takes Claude Code's status line input and leaves its numbers where
/// the terminal's variable says. It prints nothing, so Claude Code's own status line stays empty,
/// and never fails: outside rustyshell there is nowhere to write, which is fine.
pub fn record() -> ExitCode {
    let mut input = String::new();
    let read = io::stdin().take(MAX_INPUT_BYTES).read_to_string(&mut input).is_ok();
    if let (true, Some(path), Some(usage)) = (read, std::env::var_os(VARIABLE), Usage::from_status_line(&input)) {
        let _ = write(Path::new(&path), &usage);
    }
    ExitCode::SUCCESS
}

fn write(path: &Path, usage: &Usage) -> io::Result<()> {
    replace(path, &serde_json::to_vec(usage)?)
}

/// Replaces the file in one step, so a reader never sees half of it.
fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("new");
    fs::write(&temporary, content)?;
    fs::rename(temporary, path)
}

/// Opens a file without following a link at its end and without waiting on a pipe.
#[cfg(unix)]
fn open_untrusted(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
}

#[cfg(not(unix))]
fn open_untrusted(path: &Path) -> io::Result<File> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a link"));
    }
    File::open(path)
}

/// Reads a regular file of at most `limit` bytes. Anything else gives `None`.
fn read_small(path: &Path, limit: u64) -> Option<(String, fs::Metadata)> {
    let file = open_untrusted(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > limit {
        return None;
    }
    let mut text = String::new();
    file.take(limit).read_to_string(&mut text).ok()?;
    Some((text, metadata))
}

/// The numbers in a terminal's file and when they were written, while a Claude Code there
/// keeps them fresh.
pub fn read(path: &Path) -> Option<(Usage, std::time::SystemTime)> {
    let (text, metadata) = read_small(path, MAX_FILE_BYTES)?;
    let written = metadata.modified().ok()?;
    let fresh = written.elapsed().is_ok_and(|age| age < FRESH);
    let usage = serde_json::from_str::<Usage>(&text).ok()?.checked();
    (fresh && !usage.is_empty()).then_some((usage, written))
}

/// When the Claude Code of the terminal with this file began to wait for an answer, if it waits.
fn read_asking(path: &Path) -> Option<u64> {
    let (text, _) = read_small(path, MAX_ASK_BYTES)?;
    text.trim().parse::<u64>().ok().filter(|time| *time > 0)
}

/// What the status bar shows. The limits are the subscription's, the same for every Claude
/// Code that uses it, so there is one of each, whichever terminal is shown: see [`current`].
/// The context is each session's own.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Report {
    pub five_hour: Option<Limit>,
    pub seven_day: Option<Limit>,
    /// Percent of the context window in use, by terminal.
    pub context: HashMap<TerminalId, f64>,
    /// When a terminal's Claude Code began to wait for an answer, in milliseconds since 1970.
    pub asking: HashMap<TerminalId, u64>,
}

impl Report {
    /// Whether there are no numbers to show.
    pub fn is_empty(&self) -> bool {
        self.five_hour.is_none() && self.seven_day.is_none() && self.context.is_empty()
    }
}

/// The subscription's limit as it is now, from what the Claude Codes tell of it.
///
/// Each Claude Code learns the limit with its own answers and repeats what it learned for as
/// long as it idles, so which of them wrote last says nothing: an idle one tells an old share,
/// or a window that has since started over. The window that starts over last is the present
/// one, and within a window the share only grows, so the largest told of it is the nearest.
fn current(told: impl Iterator<Item = Limit>, now: i64) -> Option<Limit> {
    // A limit whose time has come has started over, and its old share is gone.
    let running: Vec<Limit> = told.filter(|limit| limit.resets_at.is_none_or(|at| at > now)).collect();
    let window = running.iter().filter_map(|limit| limit.resets_at).max();
    let present = |limit: &Limit| match (limit.resets_at, window) {
        (Some(at), Some(window)) => window.saturating_sub(at) < SAME_WINDOW,
        (None, Some(_)) => false,
        (_, None) => true,
    };
    running.into_iter().filter(present).max_by(|a, b| a.used.total_cmp(&b.used))
}

/// Every terminal's numbers under `folder`, where each terminal's folder is named by its number.
/// `known` is what was found the last time: while any Claude Code runs, a limit stays as known
/// after the one that told it has ended.
fn read_all(folder: &Path, now: i64, known: &Report) -> Report {
    let Ok(entries) = fs::read_dir(folder) else { return Report::default() };
    let terminals: Vec<(TerminalId, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| Some((entry.file_name().to_str()?.parse::<TerminalId>().ok()?, entry.path().join(FOLDER))))
        .collect();
    let asking = terminals.iter().filter_map(|(id, folder)| Some((*id, read_asking(&folder.join(ASK_FILE))?))).collect();
    let found: Vec<(TerminalId, Usage)> = terminals.iter().filter_map(|(id, folder)| Some((*id, read(&folder.join(FILE))?.0))).collect();
    let limit = |of: fn(&Usage) -> Option<Limit>, known: Option<Limit>| {
        let known = known.filter(|_| !found.is_empty());
        current(found.iter().filter_map(|(_, usage)| of(usage)).chain(known), now)
    };
    Report {
        five_hour: limit(|usage| usage.five_hour, known.five_hour),
        seven_day: limit(|usage| usage.seven_day, known.seven_day),
        context: found.iter().filter_map(|(id, usage)| Some((*id, usage.context?))).collect(),
        asking,
    }
}

/// Looks at the terminals' files on a thread of its own and tells what changed, until `stop`
/// is set or `tell` returns false.
pub fn watch(folder: PathBuf, stop: Arc<AtomicBool>, tell: impl Fn(Report) -> bool + Send + 'static) {
    let look = move || {
        let mut last = Report::default();
        let mut told = Instant::now();
        loop {
            std::thread::sleep(LOOK_EVERY);
            if stop.load(Ordering::Acquire) {
                return;
            }
            let found = read_all(&folder, now(), &last);
            let due = !found.is_empty() && told.elapsed() >= TELL_EVERY;
            if found != last || due {
                if !tell(found.clone()) {
                    return;
                }
                last = found;
                told = Instant::now();
            }
        }
    };
    // Without the thread the status bar shows no numbers, and nothing else is lost.
    let _ = std::thread::Builder::new().spawn(look);
}

fn status_line() -> Value {
    json!({ "type": "command", "command": COMMAND, "refreshInterval": REFRESH_SECONDS })
}

/// Where Claude Code keeps its settings under `home`, or `None` when it was never used there.
///
/// The real home is the user's, and a link there is theirs to follow, as those who keep their
/// settings in a repository have them. A sandbox's home belongs to its programs: a link in it
/// could lead a write from outside the sandbox anywhere, so there only plain folders and files
/// count.
fn settings_file(home: &Path, trusted: bool) -> Result<Option<PathBuf>, String> {
    let folder = home.join(".claude");
    let file = folder.join("settings.json");
    if trusted {
        return Ok(match fs::canonicalize(&file) {
            Ok(real) => Some(real),
            Err(_) if folder.is_dir() => Some(file),
            Err(_) => None,
        });
    }
    let plain = |path: &Path, wanted: fn(&fs::Metadata) -> bool| match fs::symlink_metadata(path) {
        Ok(metadata) if wanted(&metadata) => Ok(true),
        Ok(_) => Err(format!("{} is not a plain file or folder, so it is left alone.", path.display())),
        Err(_) => Ok(false),
    };
    if !plain(&folder, fs::Metadata::is_dir)? {
        return Ok(None);
    }
    plain(&file, fs::Metadata::is_file)?;
    Ok(Some(file))
}

fn read_settings(file: &Path) -> Result<Map<String, Value>, String> {
    if fs::symlink_metadata(file).is_err() {
        return Ok(Map::new());
    }
    let unreadable = || format!("Cannot read {}.", file.display());
    let (text, _) = read_small(file, MAX_SETTINGS_BYTES).ok_or_else(unreadable)?;
    match serde_json::from_str(&text) {
        Ok(Value::Object(settings)) => Ok(settings),
        _ => Err(format!("{} is not what Claude Code's settings look like, so it is left alone.", file.display())),
    }
}

/// Replaces the settings in one step, keeping who may read them.
fn write_settings(file: &Path, settings: Map<String, Value>) -> Result<(), String> {
    let describe = |error: io::Error| format!("Cannot change {}: {error}", file.display());
    let temporary = file.with_extension("json.rustyshell");
    let _ = fs::remove_file(&temporary);
    let mut text = serde_json::to_string_pretty(&Value::Object(settings)).map_err(|error| error.to_string())?;
    text.push('\n');
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(fs::symlink_metadata(file).map_or(0o600, |metadata| metadata.permissions().mode() & 0o777));
    }
    let written = options.open(&temporary).and_then(|mut new| new.write_all(text.as_bytes()).and_then(|()| new.sync_all()));
    written.and_then(|()| fs::rename(&temporary, file)).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        describe(error)
    })
}

fn is_ours(settings: &Map<String, Value>) -> bool {
    settings.get("statusLine").and_then(|line| line.get("command")).and_then(Value::as_str) == Some(COMMAND)
}

fn hook_command() -> String {
    format!("{COMMAND} {HOOK_WORD}")
}

/// What runs the hook at one of Claude Code's moments, for all tools or those of `matcher`.
fn hook_entry(matcher: Option<&str>) -> Value {
    let mut entry = Map::new();
    if let Some(matcher) = matcher {
        entry.insert("matcher".to_owned(), json!(matcher));
    }
    entry.insert("hooks".to_owned(), json!([{ "type": "command", "command": hook_command() }]));
    Value::Object(entry)
}

/// Whether an entry of the settings' hooks runs our command, in this version's form or another.
fn is_our_hook(entry: &Value) -> bool {
    let commands = entry.get("hooks").and_then(Value::as_array);
    commands.is_some_and(|commands| commands.iter().any(|hook| hook.get("command").and_then(Value::as_str) == Some(&hook_command())))
}

/// Puts the hook among the settings' own, which stay as they are. Returns whether anything
/// changed.
fn add_hooks(settings: &mut Map<String, Value>, file: &Path) -> Result<bool, String> {
    let odd = || format!("The hooks in {} are not what Claude Code's look like, so they are left alone.", file.display());
    let hooks = settings.entry("hooks").or_insert_with(|| json!({})).as_object_mut().ok_or_else(odd)?;
    if HOOK_EVENTS.iter().any(|(event, _)| hooks.get(*event).is_some_and(|entries| !entries.is_array())) {
        return Err(odd());
    }
    let mut changed = false;
    for (event, matcher) in HOOK_EVENTS {
        let wanted = hook_entry(matcher);
        let Some(entries) = hooks.entry(event).or_insert_with(|| json!([])).as_array_mut() else { continue };
        if !entries.contains(&wanted) {
            entries.retain(|entry| !is_our_hook(entry));
            entries.push(wanted);
            changed = true;
        }
    }
    Ok(changed)
}

/// Takes the hook out wherever it is, and with it what only held it. Returns whether anything
/// changed.
fn remove_hooks(settings: &mut Map<String, Value>) -> bool {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else { return false };
    let mut changed = false;
    hooks.retain(|_, entries| {
        let Some(entries) = entries.as_array_mut() else { return true };
        let before = entries.len();
        entries.retain(|entry| !is_our_hook(entry));
        changed |= entries.len() != before;
        entries.len() == before || !entries.is_empty()
    });
    if changed && hooks.is_empty() {
        settings.remove("hooks");
    }
    changed
}

/// Makes the Claude Code that uses `home` report its numbers and when it waits for an answer.
/// A status line the user set themselves is theirs and stays; the error says so. Hooks of
/// their own stay too, with ours beside them. What an earlier version put there is brought up
/// to date.
pub fn install(home: &Path, trusted: bool) -> Result<(), String> {
    let Some(file) = settings_file(home, trusted)? else { return Ok(()) };
    let mut settings = read_settings(&file)?;
    let mut problems = Vec::new();
    let mut changed = false;
    // On a copy, so that hooks which cannot be added to stay as they were.
    let mut with_hooks = settings.clone();
    match add_hooks(&mut with_hooks, &file) {
        Ok(true) => {
            settings = with_hooks;
            changed = true;
        }
        Ok(false) => {}
        Err(problem) => problems.push(problem),
    }
    if settings.get("statusLine") != Some(&status_line()) {
        if settings.contains_key("statusLine") && !is_ours(&settings) {
            problems.push(format!("{} has a status line of its own, which stays. Its usage is not shown.", file.display()));
        } else {
            settings.insert("statusLine".to_owned(), status_line());
            changed = true;
        }
    }
    if changed {
        write_settings(&file, settings)?;
    }
    if problems.is_empty() { Ok(()) } else { Err(problems.join(" ")) }
}

/// Takes the status line and the hook out again, where they are the ones [`install`] put there.
pub fn remove(home: &Path, trusted: bool) -> Result<(), String> {
    let Some(file) = settings_file(home, trusted)? else { return Ok(()) };
    let mut settings = read_settings(&file)?;
    let mut changed = remove_hooks(&mut settings);
    if is_ours(&settings) {
        settings.remove("statusLine");
        changed = true;
    }
    if changed { write_settings(&file, settings) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn scratch() -> PathBuf {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("rusty-usage-{}-{unique}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("folder");
        root
    }

    const INPUT: &str = r#"{"session_id":"x","context_window":{"used_percentage":61,"current_usage":null},
        "rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1738425600},"seven_day":{"used_percentage":41.2,"resets_at":1738857600}}}"#;

    #[test]
    fn reads_the_limits_and_the_context() {
        let usage = Usage::from_status_line(INPUT).expect("usage");
        assert_eq!(usage.five_hour, Some(Limit { used: 23.5, resets_at: Some(1_738_425_600) }));
        assert_eq!(usage.seven_day.map(|limit| limit.used), Some(41.2));
        assert_eq!(usage.context, Some(61.0));
    }

    #[test]
    fn what_claude_leaves_out_stays_out() {
        let early = Usage::from_status_line(r#"{"context_window":{"used_percentage":null}}"#).expect("usage");
        assert!(early.is_empty());
        let one = Usage::from_status_line(r#"{"rate_limits":{"seven_day":{"used_percentage":7}}}"#).expect("usage");
        assert_eq!((one.five_hour, one.seven_day), (None, Some(Limit { used: 7.0, resets_at: None })));
        assert_eq!(Usage::from_status_line("not json"), None);
    }

    #[test]
    fn a_terminals_file_is_read_while_fresh_and_never_through_a_link() {
        let folder = scratch();
        let file = folder.join(FILE);
        let usage = Usage::from_status_line(INPUT).expect("usage");
        write(&file, &usage).expect("write");
        assert_eq!(read(&file).map(|(usage, _)| usage), Some(usage));
        fs::write(&file, r#"{"context": 5000, "five_hour": {"used": -5}}"#).expect("write");
        assert_eq!(read(&file).and_then(|(usage, _)| usage.five_hour).map(|limit| limit.used), Some(0.0), "numbers are kept in range");
        fs::write(&file, "{}").expect("write");
        assert_eq!(read(&file), None, "nothing to show");
        #[cfg(unix)]
        {
            let real = folder.join("real.json");
            write(&real, &usage).expect("write");
            fs::remove_file(&file).expect("remove");
            std::os::unix::fs::symlink(&real, &file).expect("link");
            assert_eq!(read(&file), None);
        }
    }

    #[test]
    fn the_limits_are_the_subscriptions_and_each_terminal_keeps_its_context() {
        let folder = scratch();
        let report = |name: &str, text: &str| {
            fs::create_dir_all(folder.join(name).join(FOLDER)).expect("folder");
            fs::write(folder.join(name).join(FOLDER).join(FILE), text).expect("write");
            // File times can be as coarse as the clock's tick.
            std::thread::sleep(Duration::from_millis(30));
        };
        report("3", r#"{"five_hour":{"used":10,"resets_at":5000},"seven_day":{"used":40,"resets_at":9000},"context":11}"#);
        report("bin", r#"{"five_hour":{"used":99},"context":99}"#);
        report("4", r#"{"five_hour":{"used":12,"resets_at":5000},"context":61}"#);
        report("5", r#"{"context":7}"#);
        fs::create_dir_all(folder.join("6").join(FOLDER)).expect("folder");
        let none = Report::default();
        let found = read_all(&folder, 1000, &none);
        assert_eq!(found.five_hour, Some(Limit { used: 12.0, resets_at: Some(5000) }), "the largest share of the window");
        assert_eq!(found.seven_day.map(|limit| limit.used), Some(40.0), "one tells what the others leave out");
        assert_eq!(found.context, HashMap::from([(3, 11.0), (4, 61.0), (5, 7.0)]));
        assert!(found.asking.is_empty());
        // A terminal waits for an answer whether or not it has numbers.
        fs::write(folder.join("6").join(FOLDER).join(ASK_FILE), "1700000000123").expect("write");
        fs::write(folder.join("5").join(FOLDER).join(ASK_FILE), "0").expect("write");
        fs::write(folder.join("4").join(FOLDER).join(ASK_FILE), "soon").expect("write");
        assert_eq!(read_all(&folder, 1000, &none).asking, HashMap::from([(6, 1_700_000_000_123)]));
        // A limit past its time has started over.
        let later = read_all(&folder, 6000, &none);
        assert_eq!((later.five_hour, later.seven_day.map(|limit| limit.used)), (None, Some(40.0)));
        assert!(read_all(&scratch(), 0, &none).is_empty());
    }

    #[test]
    fn an_idle_claude_that_writes_last_does_not_bring_an_old_limit_back() {
        let folder = scratch();
        let report = |name: &str, text: &str| {
            fs::create_dir_all(folder.join(name).join(FOLDER)).expect("folder");
            fs::write(folder.join(name).join(FOLDER).join(FILE), text).expect("write");
            std::thread::sleep(Duration::from_millis(30));
        };
        let none = Report::default();
        let five = |report: &Report| report.five_hour.map(|limit| (limit.used, limit.resets_at));
        // One works, the other idles and repeats what it knew, after the first.
        report("1", r#"{"five_hour":{"used":30,"resets_at":5000},"context":1}"#);
        report("2", r#"{"five_hour":{"used":12,"resets_at":5001},"context":2}"#);
        assert_eq!(five(&read_all(&folder, 1000, &none)), Some((30.0, Some(5000))));
        // The limit started over before its time, and only the one that works knows.
        report("1", r#"{"five_hour":{"used":1,"resets_at":23000},"context":1}"#);
        report("2", r#"{"five_hour":{"used":99,"resets_at":5001},"context":2}"#);
        let found = read_all(&folder, 1000, &none);
        assert_eq!(five(&found), Some((1.0, Some(23000))), "the window that starts over last is the present one");
        // The one that knew ends: the other's old share does not come back.
        fs::remove_file(folder.join("1").join(FOLDER).join(FILE)).expect("remove");
        let kept = read_all(&folder, 1000, &found);
        assert_eq!(five(&kept), Some((1.0, Some(23000))));
        assert_eq!(five(&read_all(&folder, 24000, &kept)), None, "until its time comes");
        // With no Claude Code left there is nothing to show.
        fs::remove_file(folder.join("2").join(FOLDER).join(FILE)).expect("remove");
        assert!(read_all(&folder, 1000, &found).is_empty());
        // One that tells no time gives way to one that does.
        let limit = |used: f64, resets_at: Option<i64>| Limit { used, resets_at };
        assert_eq!(current([limit(80.0, None), limit(5.0, Some(9000))].into_iter(), 1000), Some(limit(5.0, Some(9000))));
        assert_eq!(current([limit(80.0, None), limit(5.0, None)].into_iter(), 1000), Some(limit(80.0, None)));
    }

    #[test]
    fn tells_how_long_a_limit_has_left() {
        assert_eq!(time_left(1000 + 59 * 60, 1000).as_deref(), Some("59m"));
        assert_eq!(time_left(1000 + 130 * 60, 1000).as_deref(), Some("2h 10m"));
        assert_eq!(time_left(1000 + 100 * 3600, 1000).as_deref(), Some("4d 4h"));
        assert_eq!(time_left(1000, 2000), None);
    }

    #[test]
    fn the_status_line_goes_in_and_out_and_the_rest_stays_as_it_was() {
        let home = scratch();
        assert_eq!(install(&home, true), Ok(()), "no Claude Code here, nothing to do");
        assert!(!home.join(".claude").exists());
        fs::create_dir_all(home.join(".claude")).expect("folder");
        let file = home.join(".claude").join("settings.json");
        let original = "{\n  \"theme\": \"dark\",\n  \"model\": \"m\",\n  \"hooks\": {\n    \"b\": 1,\n    \"a\": 2\n  }\n}\n";
        fs::write(&file, original).expect("settings");
        for trusted in [true, false] {
            install(&home, trusted).expect("install");
            install(&home, trusted).expect("twice is once");
            // One from an earlier version, which asked to be run more often.
            let mut older: Value = serde_json::from_str(&fs::read_to_string(&file).expect("read")).expect("json");
            older["statusLine"]["refreshInterval"] = json!(10);
            fs::write(&file, serde_json::to_string_pretty(&older).expect("json")).expect("write");
            install(&home, trusted).expect("update");
            let settings: Value = serde_json::from_str(&fs::read_to_string(&file).expect("read")).expect("json");
            assert_eq!(settings["statusLine"], status_line());
            assert_eq!(settings["theme"], "dark");
            assert_eq!(settings["hooks"]["Stop"], json!([hook_entry(None)]));
            assert_eq!(settings["hooks"]["PreToolUse"][0]["matcher"], QUESTIONS);
            assert_eq!(settings["hooks"]["b"], 1);
            remove(&home, trusted).expect("remove");
            assert_eq!(fs::read_to_string(&file).expect("read"), original, "keys keep their order");
        }
    }

    #[test]
    fn a_status_line_of_the_users_own_stays() {
        let home = scratch();
        fs::create_dir_all(home.join(".claude")).expect("folder");
        let file = home.join(".claude").join("settings.json");
        let own = r#"{"statusLine":{"type":"command","command":"~/.claude/statusline.sh"}}"#;
        fs::write(&file, own).expect("settings");
        assert!(install(&home, true).is_err_and(|error| error.contains("of its own")));
        let settings = |file: &Path| serde_json::from_str::<Value>(&fs::read_to_string(file).expect("read")).expect("json");
        assert_eq!(settings(&file)["hooks"]["Notification"], json!([hook_entry(None)]), "the hook needs no status line");
        remove(&home, true).expect("remove");
        assert_eq!(settings(&file), serde_json::from_str::<Value>(own).expect("json"));
        fs::write(&file, "[1]").expect("settings");
        assert!(install(&home, true).is_err());
    }

    #[test]
    fn a_hook_tells_when_claude_waits_for_an_answer() {
        assert_eq!(asks(r#"{"hook_event_name":"Notification","notification_type":"permission_prompt"}"#), Some(true));
        assert_eq!(asks(r#"{"hook_event_name":"Notification","notification_type":"idle_prompt"}"#), None);
        assert_eq!(asks(r#"{"hook_event_name":"Notification","message":"Claude needs your permission to use Bash"}"#), Some(true));
        assert_eq!(asks(r#"{"hook_event_name":"Notification","message":"Claude is waiting for your input"}"#), None);
        assert_eq!(asks(r#"{"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion"}"#), Some(true));
        assert_eq!(asks(r#"{"hook_event_name":"PostToolUse","tool_name":"AskUserQuestion"}"#), Some(false));
        assert_eq!(asks(r#"{"hook_event_name":"UserPromptSubmit","prompt":"go"}"#), Some(false));
        assert_eq!(asks(r#"{"hook_event_name":"Stop"}"#), Some(false));
        assert_eq!(asks("{}"), None);
        assert_eq!(asks("not json"), None);
    }

    #[test]
    fn the_users_own_hooks_stay_beside_ours() {
        let home = scratch();
        fs::create_dir_all(home.join(".claude")).expect("folder");
        let file = home.join(".claude").join("settings.json");
        let own = json!({ "hooks": {
            "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }],
            // One of ours from another version, which asked for other tools.
            "PreToolUse": [{ "matcher": "Bash", "hooks": [{ "type": "command", "command": hook_command() }] }],
        } });
        fs::write(&file, own.to_string()).expect("settings");
        install(&home, true).expect("install");
        let settings: Value = serde_json::from_str(&fs::read_to_string(&file).expect("read")).expect("json");
        assert_eq!(settings["hooks"]["Stop"], json!([own["hooks"]["Stop"][0], hook_entry(None)]));
        assert_eq!(settings["hooks"]["PreToolUse"], json!([hook_entry(Some(QUESTIONS))]));
        remove(&home, true).expect("remove");
        let settings: Value = serde_json::from_str(&fs::read_to_string(&file).expect("read")).expect("json");
        assert_eq!(settings, json!({ "hooks": { "Stop": own["hooks"]["Stop"] } }));
        // Hooks that are no list of entries are not ours to mend.
        fs::write(&file, r#"{"hooks":{"Stop":"say done"}}"#).expect("settings");
        assert!(install(&home, true).is_err_and(|error| error.contains("left alone")));
        assert!(fs::read_to_string(&file).expect("read").contains(COMMAND), "the status line still goes in");
    }

    #[test]
    fn settings_are_made_where_claude_has_none_yet() {
        let home = scratch();
        fs::create_dir_all(home.join(".claude")).expect("folder");
        install(&home, false).expect("install");
        let text = fs::read_to_string(home.join(".claude").join("settings.json")).expect("read");
        assert!(text.contains(COMMAND) && text.contains("refreshInterval"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn links_in_a_sandboxs_home_lead_no_write_outside() {
        use std::os::unix::fs::symlink;
        let outside = scratch();
        fs::create_dir_all(outside.join(".claude")).expect("folder");
        let real = outside.join(".claude").join("settings.json");
        fs::write(&real, "{}").expect("settings");

        // The whole folder is a link.
        let home = scratch();
        symlink(outside.join(".claude"), home.join(".claude")).expect("link");
        assert!(install(&home, false).is_err());
        // Only the file is.
        let home = scratch();
        fs::create_dir_all(home.join(".claude")).expect("folder");
        symlink(&real, home.join(".claude").join("settings.json")).expect("link");
        assert!(install(&home, false).is_err());
        assert_eq!(fs::read_to_string(&real).expect("read"), "{}");
        // In the user's own home such a link is followed, and stays a link.
        install(&home, true).expect("install");
        assert!(fs::read_to_string(&real).expect("read").contains(COMMAND));
        assert!(fs::symlink_metadata(home.join(".claude").join("settings.json")).expect("metadata").file_type().is_symlink());
    }
}
