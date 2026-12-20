//! Folders for tests, removed when the test that made them ends, also when it fails.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// The folders of the test that runs on this thread: every test has a thread of its own.
#[derive(Default)]
struct Made(RefCell<Vec<PathBuf>>);

/// Folders that could not go with their test: on Windows a program that is still ending holds
/// the folder it runs in. They go when a later test ends.
static LEFT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

impl Drop for Made {
    fn drop(&mut self) {
        let mut left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
        left.append(self.0.get_mut());
        for _ in 0..5 {
            left.retain(|folder| {
                let _ = std::fs::remove_dir_all(folder);
                folder.exists()
            });
            if left.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

thread_local! {
    static MADE: Made = Made::default();
}

/// A new empty folder in the system's temporary one.
pub fn test_folder(label: &str) -> PathBuf {
    test_folder_in(&std::env::temp_dir(), label)
}

/// A new empty folder in `parent`.
pub fn test_folder_in(parent: &Path, label: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let unique = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = parent.join(format!("rusty-{label}-{}-{unique}", std::process::id()));
    MADE.with(|made| made.0.borrow_mut().push(folder.clone()));
    // Windows soon reuses process numbers, so a folder of a run that was cut off may remain.
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("test folder");
    folder
}

#[test]
fn a_test_s_folders_go_with_its_thread() {
    let folder = std::thread::spawn(|| {
        let folder = test_folder("gone");
        std::fs::write(folder.join("file"), "x").expect("file");
        folder
    });
    assert!(!folder.join().expect("thread").exists());
}
