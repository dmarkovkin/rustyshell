use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering as Counter};

use super::*;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn file_with(content: &[u8]) -> PathBuf {
    let unique = NEXT.fetch_add(1, Counter::Relaxed);
    let path = std::env::temp_dir().join(format!("rustyshell-large-{}-{unique}.txt", std::process::id()));
    std::fs::File::create(&path).and_then(|mut file| file.write_all(content)).expect("file");
    path
}

fn numbered(count: usize) -> PathBuf {
    let text: String = (0..count).map(|line| format!("line {line}\n")).collect();
    file_with(text.as_bytes())
}

fn text(line: &Line) -> String {
    line.pieces.iter().map(|piece| piece.text.as_str()).collect()
}

#[test]
fn counts_lines_and_keeps_only_every_few_offsets() {
    let file = LargeFile::open(&numbered(10_000)).expect("open");
    assert_eq!(file.len(), 10_000);
    assert_eq!(file.checkpoints.len(), 10_000 / STEP + 1);
}

#[test]
fn reads_any_window_of_lines() {
    let file = LargeFile::open(&numbered(10_000)).expect("open");
    let lines = file.read(5_000, 3).expect("read");
    let texts: Vec<String> = lines.iter().map(text).collect();
    assert_eq!(texts, ["line 5000", "line 5001", "line 5002"]);
    assert_eq!(text(&file.read(0, 1).expect("read")[0]), "line 0");
    assert_eq!(file.read(9_999, 5).expect("read").len(), 1, "the window stops at the end");
    assert!(file.read(20_000, 5).expect("read").is_empty());
}

#[test]
fn a_last_line_without_a_break_counts() {
    let file = LargeFile::open(&file_with(b"one\ntwo")).expect("open");
    assert_eq!(file.len(), 2);
    assert_eq!(text(&file.read(1, 1).expect("read")[0]), "two");
    assert_eq!(LargeFile::open(&file_with(b"")).expect("open").len(), 0);
}

#[test]
fn a_huge_line_is_cut_and_the_next_line_still_found() {
    let mut content = vec![b'x'; 3 * MAX_LINE_BYTES];
    content.extend_from_slice(b"\nafter\n");
    let file = LargeFile::open(&file_with(&content)).expect("open");
    let lines = file.read(0, 2).expect("read");
    assert!(text(&lines[0]).ends_with('…'));
    assert!(text(&lines[0]).chars().count() <= MAX_LINE_CHARS + 1);
    assert_eq!(text(&lines[1]), "after");
}

#[test]
fn lines_after_enormous_ones_are_reached_without_reading_those() {
    let far = FAR as usize;
    let mut content = b"first\n".to_vec();
    content.extend(std::iter::repeat_n(b'x', 3 * far));
    content.extend_from_slice(b"\n");
    content.extend(std::iter::repeat_n(b'y', 2 * far));
    content.extend_from_slice(b"\nlast\n");
    let file = LargeFile::open(&file_with(&content)).expect("open");
    assert_eq!(file.len(), 4);
    let starts: Vec<usize> = file.checkpoints.iter().map(|(line, _)| *line).collect();
    assert_eq!(starts, [0, 2, 3], "the line after each enormous one is remembered");
    let texts: Vec<String> = file.read(0, 4).expect("read").iter().map(text).collect();
    assert_eq!(texts[0], "first");
    assert!(texts[1].starts_with('x') && texts[1].ends_with('…'));
    assert!(texts[2].starts_with('y') && texts[2].ends_with('…'));
    assert_eq!(texts[3], "last");
    assert_eq!(text(&file.read(3, 1).expect("read")[0]), "last");
    let generation = file.begin_search();
    let found = file.search("last", generation).expect("search").expect("not replaced");
    assert_eq!(found.iter().map(|item| item.line).collect::<Vec<_>>(), [3]);
}

#[test]
fn searches_the_whole_file_ignoring_case() {
    let file = LargeFile::open(&file_with("Привет\nnothing\n\tпривет мир\n".as_bytes())).expect("open");
    let generation = file.begin_search();
    let found = file.search("ПРИВЕТ", generation).expect("search").expect("not replaced");
    let places: Vec<(usize, usize)> = found.iter().map(|item| (item.line, item.start)).collect();
    // A tab shows as four spaces, and the match lands where it is drawn.
    assert_eq!(places, [(0, 0), (2, 4)]);
}

#[test]
fn a_newer_search_stops_an_older_one() {
    let file = LargeFile::open(&numbered(100)).expect("open");
    let older = file.begin_search();
    let _newer = file.begin_search();
    assert_eq!(file.search("line", older).expect("search"), None);
}
