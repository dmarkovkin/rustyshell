//! Files too large to hold, shown and searched from disk.

use super::*;
use crate::preview::load::{Content, load};

const LINES: usize = 400_000;

/// A log past the size that is loaded whole, written once for every test.
fn big_log() -> std::path::PathBuf {
    static LOG: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    LOG.get_or_init(|| {
        let path = std::env::temp_dir().join(format!("rustyshell-big-{}.log", std::process::id()));
        let text: String = (0..LINES).map(|line| format!("entry {line:07} of a long log\n")).collect();
        std::fs::write(&path, text).expect("log");
        path
    })
    .clone()
}

fn showing_big_log() -> App {
    let mut app = super::workspaces::with_workspaces(&["one"]);
    let _ = app.update(Message::ToggleFiles);
    let content = load(&big_log());
    assert!(matches!(content, Content::Large(_)), "{content:?}");
    let _ = app.update(Message::FileLoaded { workspace: 1, request: 0, content });
    app
}

#[test]
fn a_big_file_shows_its_start() {
    let app = showing_big_log();
    // Rows are drawn as images, so the check reads what the view reads.
    let file = app.workspaces[0].files.as_ref().and_then(|panel| panel.large_file()).expect("large").clone();
    assert_eq!(file.len(), LINES);
    let _ = ui(&app);
    let first = file.read(0, 1).expect("read");
    assert_eq!(first[0].pieces[0].text, "entry 0000000 of a long log");
}

#[test]
fn a_big_file_is_searched_in_the_background_and_shows_the_match() {
    let mut app = showing_big_log();
    let _ = app.update(Message::ToggleSearch);
    let _ = app.update(Message::SearchChanged("entry 0300000".to_owned()));
    let panel = app.workspaces[0].files.as_ref().expect("panel");
    let search = panel.search.as_ref().expect("search");
    assert!(search.pending, "the search runs off the interface thread");
    // Runs what the task would.
    let file = panel.large_file().expect("large").clone();
    let step = search.step;
    let result = file.search("entry 0300000", file.begin_search()).map_err(|error| error.to_string());
    let _ = app.update(Message::LargeSearchDone { workspace: 1, step, result });
    let search = app.workspaces[0].files.as_ref().and_then(|panel| panel.search.as_ref()).expect("search");
    assert!(!search.pending);
    assert_eq!(search.matches.len(), 1);
    assert_eq!(search.matches[0].line, 300_000);
    let _ = ui(&app);
}

#[test]
fn a_late_result_does_not_replace_a_newer_query() {
    let mut app = showing_big_log();
    let _ = app.update(Message::ToggleSearch);
    let _ = app.update(Message::SearchChanged("entry 1".to_owned()));
    let old_step = app.workspaces[0].files.as_ref().and_then(|panel| panel.search.as_ref()).expect("search").step;
    let _ = app.update(Message::SearchChanged("entry 2".to_owned()));
    let stale = vec![crate::preview::search::Match { line: 1, start: 0, length: 7 }];
    let _ = app.update(Message::LargeSearchDone { workspace: 1, step: old_step, result: Ok(Some(stale)) });
    let search = app.workspaces[0].files.as_ref().and_then(|panel| panel.search.as_ref()).expect("search");
    assert!(search.pending && search.matches.is_empty());
}
