use std::time::{Duration, Instant};

use alacritty_terminal::event::Event;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::SelectionType;
use alacritty_terminal::vte::ansi::Rgb;
use iced::futures::channel::mpsc::{UnboundedReceiver, unbounded};

use super::frame::Frame;
use super::links::link_at;
use super::{GridSize, Launch, Terminal, TerminalEvent};

fn shell(script: &str) -> (Terminal, UnboundedReceiver<TerminalEvent>) {
    let program = (crate::git::script_shell(), vec!["-c".to_owned(), script.to_owned()]);
    let (sender, receiver) = unbounded();
    let launch = Launch { program: Some(program), directory: None, env: Vec::new() };
    (Terminal::spawn(1, launch, sender).expect("spawn shell"), receiver)
}

fn screen_text(terminal: &Terminal) -> String {
    terminal.with_term(|term| {
        let grid = term.grid();
        let mut text = String::new();
        for line in 0..grid.screen_lines() as i32 {
            for column in 0..grid.columns() {
                text.push(grid[Line(line)][Column(column)].c);
            }
            text.push('\n');
        }
        text
    })
}

fn wait_for(terminal: &Terminal, expected: &str) -> String {
    let started = Instant::now();
    loop {
        let text = screen_text(terminal);
        if text.contains(expected) {
            return text;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "missing {expected:?} in:\n{text}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn frame(terminal: &Terminal) -> Frame {
    terminal.with_term(|term| Frame::build(term.renderable_content(), super::palette::ColorScheme::OneDark))
}

#[test]
fn shows_program_output_including_cyrillic() {
    let (terminal, _events) = shell("printf 'привет мир\\n'; sleep 5");
    wait_for(&terminal, "привет мир");
}

#[test]
fn input_reaches_the_program() {
    let (terminal, _events) = shell("read line; printf 'got:%s\\n' \"$line\"; sleep 5");
    terminal.input("ввод\r".as_bytes().to_vec());
    wait_for(&terminal, "got:ввод");
}

#[test]
fn resize_reaches_the_program() {
    let (mut terminal, _events) = shell("sleep 0.3; stty size; sleep 5");
    terminal.resize(GridSize { columns: 100, lines: 30, cell_width: 8, cell_height: 16 });
    wait_for(&terminal, "30 100");
}

#[test]
fn groups_equal_styles_into_one_run() {
    let (terminal, _events) = shell("printf 'one two\\033[31mred\\033[0m\\n'; sleep 5");
    wait_for(&terminal, "red");
    let frame = frame(&terminal);
    let texts: Vec<&str> = frame.runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(texts, ["one two", "red"]);
    assert_eq!(frame.runs[1].column, 7);
    assert_ne!(frame.runs[0].style.color, frame.runs[1].style.color);
}

#[test]
fn dim_text_is_not_bold() {
    let (terminal, _events) = shell("printf '\\033[2mdim\\033[0m \\033[1mbold\\033[0m\\n'; sleep 5");
    wait_for(&terminal, "bold");
    let frame = frame(&terminal);
    assert!(frame.runs[0].style.dim && !frame.runs[0].style.bold);
    assert!(frame.runs[1].style.bold && !frame.runs[1].style.dim);
}

#[test]
fn tabs_are_drawn_as_blank_cells() {
    let (terminal, _events) = shell("printf 'a\\tb\\n'; sleep 5");
    wait_for(&terminal, "b");
    let frame = frame(&terminal);
    assert_eq!(frame.runs.len(), 1);
    assert!(!frame.runs[0].text.contains('\t'));
    assert_eq!(frame.runs[0].text.chars().last(), Some('b'));
    assert_eq!(frame.runs[0].cells, 9);
}

#[test]
fn true_color_backgrounds_become_one_span() {
    let (terminal, _events) = shell("printf '\\033[48;2;1;2;3mabc\\033[0m\\n'; sleep 5");
    wait_for(&terminal, "abc");
    let span = &frame(&terminal).backgrounds[0];
    assert_eq!((span.column, span.cells), (0, 3));
    assert_eq!(span.color, Rgb { r: 1, g: 2, b: 3 });
}

#[test]
fn wide_characters_keep_their_column() {
    let (terminal, _events) = shell("printf '漢字ab\\n'; sleep 5");
    wait_for(&terminal, "a");
    let frame = frame(&terminal);
    let columns: Vec<(usize, &str)> =
        frame.runs.iter().map(|run| (run.column, run.text.as_str())).collect();
    assert_eq!(columns, [(0, "漢"), (2, "字"), (4, "ab")]);
}

#[test]
fn scrollback_is_bounded() {
    let (terminal, _events) = shell("seq 1 5000; sleep 5");
    wait_for(&terminal, "5000");
    let lines = terminal.with_term(|term| term.grid().total_lines());
    assert!(lines <= super::SCROLLBACK_LINES + 24, "{lines} lines retained");
}

#[test]
fn osc52_cannot_reach_the_clipboard() {
    let (terminal, mut events) = shell("printf '\\033]52;c;c2VjcmV0\\007done\\n'; sleep 5");
    wait_for(&terminal, "done");
    while let Ok(event) = events.try_recv() {
        let TerminalEvent::Emulator { event, .. } = event else { continue };
        assert!(!matches!(event, Event::ClipboardStore(..) | Event::ClipboardLoad(..)));
    }
}

fn wakeups(events: &mut UnboundedReceiver<TerminalEvent>) -> usize {
    let mut count = 0;
    while let Ok(event) = events.try_recv() {
        if matches!(event, TerminalEvent::Emulator { event: Event::Wakeup, .. }) {
            count += 1;
        }
    }
    count
}

#[test]
fn a_hidden_terminal_does_not_wake_the_window_but_keeps_working() {
    let (terminal, mut events) = shell("read line; printf 'hidden-output\\n'; sleep 5");
    terminal.set_visible(false);
    wakeups(&mut events);
    terminal.acknowledge_wakeup();
    terminal.input(b"go\r".to_vec());
    wait_for(&terminal, "hidden-output");
    assert_eq!(wakeups(&mut events), 0);
}

#[test]
fn output_marks_the_terminal_busy() {
    let (terminal, mut events) = shell("printf 'working\\n'; sleep 5");
    wait_for(&terminal, "working");
    // The screen is compared a moment after output arrives.
    let started = Instant::now();
    let mut busy = false;
    while !busy {
        assert!(started.elapsed() < Duration::from_secs(5), "never busy");
        while let Ok(event) = events.try_recv() {
            busy |= matches!(event, TerminalEvent::Activity { busy: true, .. });
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn point(line: i32, column: usize) -> Point {
    Point::new(Line(line), Column(column))
}

#[test]
fn selects_a_dragged_range() {
    let (terminal, _events) = shell("printf 'hello world\\n'; sleep 5");
    wait_for(&terminal, "world");
    terminal.start_selection(SelectionType::Simple, point(0, 0), Side::Left);
    terminal.extend_selection(point(0, 4), Side::Right);
    assert_eq!(terminal.finish_selection().as_deref(), Some("hello"));
}

#[test]
fn double_click_selects_a_word() {
    let (terminal, _events) = shell("printf 'hello world\\n'; sleep 5");
    wait_for(&terminal, "world");
    terminal.start_selection(SelectionType::Semantic, point(0, 8), Side::Left);
    assert_eq!(terminal.finish_selection().as_deref(), Some("world"));
}

#[test]
fn a_click_without_a_drag_clears_the_selection() {
    let (terminal, _events) = shell("printf 'hello\\n'; sleep 5");
    wait_for(&terminal, "hello");
    terminal.start_selection(SelectionType::Simple, point(0, 1), Side::Left);
    assert_eq!(terminal.finish_selection(), None);
    assert_eq!(terminal.selected_text(), None);
}

#[test]
fn selected_cells_swap_colors() {
    let (terminal, _events) = shell("printf 'hello\\n'; sleep 5");
    wait_for(&terminal, "hello");
    terminal.start_selection(SelectionType::Simple, point(0, 0), Side::Left);
    terminal.extend_selection(point(0, 1), Side::Right);
    let frame = frame(&terminal);
    assert_eq!((frame.backgrounds[0].column, frame.backgrounds[0].cells), (0, 2));
    assert_ne!(frame.runs[0].style.color, frame.runs[1].style.color);
}

#[test]
fn typing_clears_the_selection() {
    let (terminal, _events) = shell("printf 'hello\\n'; cat");
    wait_for(&terminal, "hello");
    terminal.start_selection(SelectionType::Lines, point(0, 0), Side::Left);
    terminal.input(b"x".to_vec());
    assert_eq!(terminal.selected_text(), None);
}

#[test]
fn finds_a_plain_url_under_the_pointer() {
    let (terminal, _events) = shell("printf 'see https://example.com/a. now\\n'; sleep 5");
    wait_for(&terminal, "now");
    let link = terminal.with_term(|term| link_at(term, point(0, 10), true));
    assert_eq!(link.map(|link| link.target.to_string()).as_deref(), Some("https://example.com/a"));
    assert!(terminal.with_term(|term| link_at(term, point(0, 1), true)).is_none());
}

#[test]
fn finds_a_url_wrapped_across_rows() {
    let url = format!("https://example.com/{}", "x".repeat(100));
    let (terminal, _events) = shell(&format!("printf '{url}\\n'; sleep 5"));
    wait_for(&terminal, "xxxxx");
    std::thread::sleep(Duration::from_millis(100));
    let link = terminal.with_term(|term| link_at(term, point(1, 5), true)).expect("wrapped link");
    assert_eq!(link.target.to_string(), url);
    assert_eq!(link.segments.len(), 2);
}

#[test]
fn osc8_links_report_their_target() {
    let script = "printf '\\033]8;;https://example.com/x\\033\\\\label\\033]8;;\\033\\\\ tail\\n'; sleep 5";
    let (terminal, _events) = shell(script);
    wait_for(&terminal, "tail");
    let link = terminal.with_term(|term| link_at(term, point(0, 2), true)).expect("osc8 link");
    assert_eq!(link.target.to_string(), "https://example.com/x");
    assert_eq!((link.segments[0].start, link.segments[0].end), (0, 5));
}

#[cfg(unix)]
#[test]
fn dropping_a_terminal_ends_its_shell() {
    let (terminal, _events) = shell("echo pid=$$; sleep 100");
    let screen = wait_for(&terminal, "pid=");
    let digits = screen.split("pid=").nth(1).expect("pid line");
    let pid: String = digits.chars().take_while(char::is_ascii_digit).collect();
    let process = format!("/proc/{pid}");
    assert!(std::path::Path::new(&process).exists());
    drop(terminal);
    let started = Instant::now();
    while std::path::Path::new(&process).exists() {
        assert!(started.elapsed() < Duration::from_secs(5), "shell {pid} survived");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(windows)]
#[test]
fn a_native_console_program_shows_its_output() {
    let program = ("cmd.exe".to_owned(), vec!["/c".to_owned(), "echo native-output& ping -n 4 127.0.0.1 >nul".to_owned()]);
    let (sender, _events) = unbounded();
    let launch = Launch { program: Some(program), directory: None, env: Vec::new() };
    let terminal = Terminal::spawn(1, launch, sender).expect("spawn cmd");
    wait_for(&terminal, "native-output");
}

#[cfg(target_os = "linux")]
fn pid_after(screen: &str, label: &str) -> i32 {
    let digits = screen.split(label).nth(1).expect("label");
    digits.chars().take_while(char::is_ascii_digit).collect::<String>().parse().expect("pid")
}

#[cfg(target_os = "linux")]
fn alive(pid: i32) -> bool {
    // A killed child of a killed shell is reaped by init a moment later.
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.rsplit_once(')').is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')))
}

#[cfg(target_os = "linux")]
#[test]
fn closing_ends_a_job_that_ignores_hangup_but_not_a_detached_process() {
    let script = "trap '' HUP; (trap '' HUP; exec sleep 1000) & echo job=$!; setsid sleep 1000 & echo detached=$!; echo shell=$$; sleep 1000";
    let (terminal, _events) = shell(script);
    let screen = wait_for(&terminal, "shell=");
    let (job, detached, shell_pid) = (pid_after(&screen, "job="), pid_after(&screen, "detached="), pid_after(&screen, "shell="));
    assert!(alive(job) && alive(detached) && alive(shell_pid));
    terminal.closer().close().expect("closed");
    let started = Instant::now();
    while alive(job) || alive(shell_pid) {
        assert!(started.elapsed() < Duration::from_secs(5), "the job or the shell survived");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(alive(detached), "a process that left the session lives on");
    // SAFETY: ends the test's own detached process.
    unsafe { libc::kill(detached, libc::SIGKILL) };
}

#[test]
fn closing_a_finished_terminal_is_fine() {
    let (terminal, _events) = shell("echo done");
    std::thread::sleep(Duration::from_millis(300));
    assert!(terminal.closer().close().is_ok());
}

/// Prints the same lines again and again, erasing each first, as a TUI's idle redraw does.
const REDRAWN: &str = "while true; do printf '\\033[H\\033[2Khello world\\n\\033[2Ksecond\\n\\033[J'; sleep 0.02; done";

#[test]
fn a_selection_survives_a_redraw_of_the_same_text() {
    let (terminal, _events) = shell(REDRAWN);
    wait_for(&terminal, "second");
    terminal.start_selection(SelectionType::Simple, point(0, 0), Side::Left);
    terminal.extend_selection(point(0, 4), Side::Right);
    assert_eq!(terminal.finish_selection().as_deref(), Some("hello"));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(terminal.selected_text().as_deref(), Some("hello"));
}

#[test]
fn a_selection_ends_when_its_text_changes() {
    let (terminal, _events) = shell("printf 'hello world\\n'; read line; printf '\\033[H\\033[2Kchanged\\n'; sleep 5");
    wait_for(&terminal, "world");
    terminal.start_selection(SelectionType::Simple, point(0, 0), Side::Left);
    terminal.extend_selection(point(0, 4), Side::Right);
    assert_eq!(terminal.finish_selection().as_deref(), Some("hello"));
    terminal.send(b"\r".to_vec());
    wait_for(&terminal, "changed");
    assert_eq!(terminal.selected_text(), None);
}

#[test]
fn a_redraw_does_not_end_a_drag() {
    let (terminal, _events) = shell(REDRAWN);
    wait_for(&terminal, "second");
    terminal.start_selection(SelectionType::Simple, point(0, 0), Side::Left);
    std::thread::sleep(Duration::from_millis(100));
    terminal.extend_selection(point(1, 5), Side::Right);
    assert_eq!(terminal.finish_selection().as_deref(), Some("hello world\nsecond"));
}

/// Whether nothing becomes news: the watcher looks at the screen 50 ms after output.
fn stays_seen(terminal: &Terminal) -> bool {
    std::thread::sleep(Duration::from_millis(300));
    !terminal.unseen()
}

fn becomes_unseen(terminal: &Terminal) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(2) {
        if terminal.unseen() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn output_while_hidden_stays_unseen_until_shown() {
    let (terminal, _events) = shell("read line; printf 'later\\n'; sleep 5");
    terminal.set_visible(false);
    terminal.send(b"\r".to_vec());
    wait_for(&terminal, "later");
    assert!(becomes_unseen(&terminal));
    terminal.set_visible(true);
    assert!(!terminal.unseen());
}

#[test]
fn output_in_view_is_seen() {
    let (terminal, _events) = shell("read line; printf 'shown\\n'; sleep 5");
    terminal.send(b"\r".to_vec());
    wait_for(&terminal, "shown");
    assert!(stays_seen(&terminal));
}

#[test]
fn a_hidden_terminal_that_only_redraws_is_not_unseen() {
    let (terminal, _events) = shell(REDRAWN);
    wait_for(&terminal, "second");
    std::thread::sleep(Duration::from_millis(200));
    terminal.set_visible(false);
    assert!(stays_seen(&terminal));
}

// Windows sends no SIGWINCH, so the shell there never learns of the resize.
#[cfg(unix)]
#[test]
fn a_hidden_terminal_drawing_again_after_a_resize_is_not_unseen() {
    let (mut terminal, _events) = shell("trap 'echo resized' WINCH; echo ready; while :; do sleep 0.05; done");
    wait_for(&terminal, "ready");
    std::thread::sleep(Duration::from_millis(200));
    terminal.set_visible(false);
    terminal.resize(GridSize { columns: 60, lines: 20, cell_width: 8, cell_height: 16 });
    wait_for(&terminal, "resized");
    assert!(stays_seen(&terminal));
}

/// Claude Code takes its `/effort` hint away a few seconds after an answer: nothing to look at.
#[test]
fn a_hint_taken_away_from_a_hidden_terminal_is_no_news() {
    let (terminal, _events) = shell("printf 'answer\\nhint'; read line; printf '\\033[2;1H\\033[2K'; sleep 5");
    wait_for(&terminal, "hint");
    // The watcher sees the hint before it goes.
    std::thread::sleep(Duration::from_millis(200));
    terminal.set_visible(false);
    terminal.send(b"\r".to_vec());
    let started = Instant::now();
    while screen_text(&terminal).contains("hint") {
        assert!(started.elapsed() < Duration::from_secs(5), "the hint stays");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(stays_seen(&terminal));
}

#[test]
fn only_a_screen_with_new_text_counts_as_work() {
    let (terminal, _events) = shell("printf 'text\\n'; sleep 5");
    wait_for(&terminal, "text");
    let screen = terminal.with_term(super::watch::Screen::of);
    let (sender, mut events) = unbounded();
    let listener = super::Listener {
        id: 1,
        sender,
        wakeup_pending: Default::default(),
        visible: Default::default(),
        unseen: Default::default(),
        shown: Default::default(),
        activity: std::sync::Arc::new(crate::activity::Activity::new(Duration::from_millis(50), Duration::ZERO)),
        screen_changed: Default::default(),
    };
    listener.screen_changed(&screen, false);
    assert!(events.try_recv().is_err(), "a redraw or a hint taken away is no work");
    listener.screen_changed(&screen, true);
    assert!(matches!(events.try_recv(), Ok(TerminalEvent::Activity { busy: true, .. })));
}

/// Types a command that ends by itself into a real shell, and waits until both are told.
fn a_command_is_told(program: &str, args: &[&str], typed: &str, name: &str) {
    let (sender, mut events) = unbounded();
    let launch = Launch { program: Some((program.to_owned(), args.iter().map(|arg| (*arg).to_owned()).collect())), directory: None, env: Vec::new() };
    let terminal = Terminal::spawn(1, launch, sender).expect("spawn shell");
    let mut told = |wanted: Option<&str>| {
        let started = Instant::now();
        loop {
            match events.try_recv() {
                Ok(TerminalEvent::Command { command, .. }) if command.as_deref() == wanted => return,
                Ok(TerminalEvent::Command { command, .. }) => panic!("{program} runs {command:?}, not {wanted:?}"),
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
            assert!(started.elapsed() < Duration::from_secs(40), "{program}: nothing told of {wanted:?} in:\n{}", screen_text(&terminal));
        }
    };
    terminal.input(format!("{typed}\r").into_bytes());
    told(Some(name));
    told(None);
}

#[cfg(target_os = "linux")]
#[test]
fn a_shell_tells_the_command_it_runs() {
    a_command_is_told("bash", &["--norc", "--noprofile", "-i"], "sleep 4 | cat", "sleep 4");
}

#[cfg(windows)]
#[test]
fn a_command_prompt_tells_the_command_it_runs() {
    a_command_is_told("cmd.exe", &[], "ping -n 8 localhost", "ping -n 8 localhost");
}

#[cfg(windows)]
#[test]
fn powershell_tells_the_command_it_runs() {
    a_command_is_told("powershell.exe", &["-NoLogo", "-NoProfile"], "ping -n 8 localhost", "PING -n 8 localhost");
}

#[test]
fn what_moves_while_claude_code_waits_is_not_work() {
    let snow = "for i in 1 2 3 4 5 6 7 8 9 10; do printf 'flake %s\\n' $i; sleep 0.3; done";
    let busy_after = |title: &str| {
        let (_terminal, mut events) = shell(&format!("printf '\\033]0;{title}\\007'; sleep 4; {snow}; sleep 5"));
        let started = Instant::now();
        // The start of the shell counts on Windows, where the console draws its screen, and takes
        // its time on a busy computer. So the time runs from the title, which comes before the snow.
        let mut titled: Option<Instant> = None;
        let mut busy = false;
        while titled.is_none_or(|titled| titled.elapsed() < Duration::from_secs(8)) {
            assert!(titled.is_some() || started.elapsed() < Duration::from_secs(20), "the title never came");
            while let Ok(event) = events.try_recv() {
                match event {
                    TerminalEvent::Emulator { event: Event::Title(told), .. } if told == title => titled = Some(Instant::now()),
                    TerminalEvent::Activity { busy: true, .. } => busy |= titled.is_some_and(|titled| titled.elapsed() > Duration::from_secs(3)),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        busy
    };
    std::thread::scope(|scope| {
        let working = scope.spawn(|| busy_after("\u{25d0} answer"));
        assert!(!busy_after("\u{2733} answer"));
        assert!(working.join().expect("the other terminal"));
    });
}
