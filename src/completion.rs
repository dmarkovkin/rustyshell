//! Completes folder paths as they are typed.

use std::fs;
use std::path::{Path, PathBuf};

/// How many suggestions a form shows.
const MAX_SHOWN: usize = 8;
const MAX_READ: usize = 4096;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Completion {
    /// Folders to suggest, written as the user would type them.
    pub matches: Vec<String>,
    /// What Tab turns the input into.
    pub common: String,
}

/// Splits at the last separator, keeping it on the folder side.
fn split(input: &str) -> (&str, &str) {
    let at = input.rfind(['/', std::path::MAIN_SEPARATOR]).map_or(0, |index| index + 1);
    input.split_at(at)
}

fn expand(folder: &str, home: Option<&Path>) -> Option<PathBuf> {
    match (folder.strip_prefix('~'), home) {
        (Some(rest), Some(home)) => Some(home.join(rest.trim_start_matches(['/', '\\']))),
        (Some(_), None) => None,
        (None, _) if folder.is_empty() => Some(PathBuf::from(".")),
        (None, _) => Some(PathBuf::from(folder)),
    }
}

fn common_prefix(names: &[String]) -> String {
    let mut prefix: Vec<char> = names.first().map(|name| name.chars().collect()).unwrap_or_default();
    for name in names {
        let shared = prefix.iter().zip(name.chars()).take_while(|(a, b)| **a == *b).count();
        prefix.truncate(shared);
    }
    prefix.into_iter().collect()
}

pub fn complete(input: &str, home: Option<&Path>) -> Completion {
    // A bare `~` means the home folder itself.
    let input_owned;
    let input = if input == "~" {
        input_owned = format!("~{}", std::path::MAIN_SEPARATOR);
        input_owned.as_str()
    } else {
        input
    };
    let (folder, prefix) = split(input);
    let Some(directory) = expand(folder, home) else { return Completion::default() };
    let Ok(entries) = fs::read_dir(directory) else { return Completion::default() };

    let wanted = prefix.to_lowercase();
    let mut names: Vec<String> = entries
        .flatten()
        .take(MAX_READ)
        .filter(|entry| fs::metadata(entry.path()).is_ok_and(|metadata| metadata.is_dir()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.to_lowercase().starts_with(&wanted))
        .filter(|name| !name.starts_with('.') || prefix.starts_with('.'))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());

    // Continue with the separator already typed, so `~/pro` stays in slashes on Windows too.
    let separator = folder.chars().last().filter(|last| matches!(last, '/' | '\\')).unwrap_or(std::path::MAIN_SEPARATOR);
    let common = match names.as_slice() {
        [] => input.to_owned(),
        [only] => format!("{folder}{only}{separator}"),
        several => {
            let shared = common_prefix(several);
            // Names that differ only in case share nothing to extend with.
            if shared.len() < prefix.len() { input.to_owned() } else { format!("{folder}{shared}") }
        }
    };
    let matches = names.iter().take(MAX_SHOWN).map(|name| format!("{folder}{name}{separator}")).collect();
    Completion { matches, common }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn tree() -> PathBuf {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("rusty-complete-{}-{unique}", std::process::id()));
        for name in ["projects", "project-two", "Photos", ".hidden"] {
            fs::create_dir_all(root.join(name)).expect("folder");
        }
        fs::write(root.join("program.txt"), "").expect("file");
        root
    }

    fn at(root: &Path, rest: &str) -> String {
        format!("{}/{rest}", root.display())
    }

    #[test]
    fn suggests_folders_only() {
        let root = tree();
        let found = complete(&at(&root, "pro"), None);
        assert_eq!(found.matches, [at(&root, "project-two/"), at(&root, "projects/")]);
    }

    #[test]
    fn tab_extends_to_the_shared_part() {
        let root = tree();
        assert_eq!(complete(&at(&root, "pro"), None).common, at(&root, "project"));
    }

    #[test]
    fn a_single_match_gets_a_separator() {
        let root = tree();
        assert_eq!(complete(&at(&root, "projects"), None).common, at(&root, "projects/"));
    }

    #[test]
    fn matching_ignores_case() {
        let root = tree();
        assert_eq!(complete(&at(&root, "pho"), None).common, at(&root, "Photos/"));
    }

    #[test]
    fn hidden_folders_need_a_dot() {
        let root = tree();
        assert!(!complete(&at(&root, ""), None).matches.iter().any(|name| name.contains(".hidden")));
        assert_eq!(complete(&at(&root, ".h"), None).matches, [at(&root, ".hidden/")]);
    }

    #[cfg(windows)]
    #[test]
    fn backslashes_continue_with_backslashes() {
        let root = tree();
        let typed = format!("{}\\projects", root.display());
        assert_eq!(complete(&typed, None).common, format!("{typed}\\"));
    }

    #[test]
    fn the_home_shortcut_is_kept() {
        let root = tree();
        let found = complete("~/proj", Some(&root));
        assert_eq!(found.matches, ["~/project-two/", "~/projects/"]);
        assert_eq!(complete("~", Some(&root)).matches.len(), 3);
    }

    #[test]
    fn nothing_matches_a_missing_folder() {
        let found = complete("/no/such/folder/x", None);
        assert_eq!(found.matches, Vec::<String>::new());
        assert_eq!(found.common, "");
    }
}
