//! A global library of frequent commands, each found by a short alias.

use serde::{Deserialize, Serialize};

const MAX_ALIAS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCommand {
    pub alias: String,
    pub command: String,
}

impl SavedCommand {
    /// Checks what the user typed. Trailing line breaks are dropped, as running is a separate choice.
    pub fn new(alias: &str, command: &str) -> Result<Self, String> {
        let alias = alias.trim();
        let command = command.trim_end_matches(['\r', '\n']).trim_start();
        if alias.is_empty() {
            return Err("Give the command an alias.".to_owned());
        }
        if alias.chars().any(char::is_whitespace) || alias.chars().count() > MAX_ALIAS {
            return Err(format!("An alias is one word of up to {MAX_ALIAS} characters."));
        }
        if command.trim().is_empty() {
            return Err("The command is empty.".to_owned());
        }
        Ok(Self { alias: alias.to_owned(), command: command.to_owned() })
    }
}

/// Adds a command, replacing the one with the same alias.
pub fn upsert(library: &mut Vec<SavedCommand>, command: SavedCommand) {
    match library.iter_mut().find(|item| item.alias.eq_ignore_ascii_case(&command.alias)) {
        Some(existing) => *existing = command,
        None => library.push(command),
    }
}

/// The positions of the commands matching `query`, best first: the exact alias, then aliases
/// starting with it, then aliases and commands containing it.
pub fn filter(library: &[SavedCommand], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let mut ranked: Vec<(u8, usize)> = library
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let alias = item.alias.to_lowercase();
            let rank = if alias == query {
                0
            } else if alias.starts_with(&query) {
                1
            } else if alias.contains(&query) {
                2
            } else if item.command.to_lowercase().contains(&query) {
                3
            } else {
                return None;
            };
            Some((rank, index))
        })
        .collect();
    ranked.sort();
    ranked.into_iter().map(|(_, index)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(alias: &str, text: &str) -> SavedCommand {
        SavedCommand::new(alias, text).expect("valid")
    }

    #[test]
    fn an_alias_is_one_word() {
        assert!(SavedCommand::new("", "ls").is_err());
        assert!(SavedCommand::new("git log", "ls").is_err());
        assert!(SavedCommand::new("gl", "  ").is_err());
        assert_eq!(command(" gl ", "git log\n"), SavedCommand { alias: "gl".into(), command: "git log".into() });
    }

    #[test]
    fn a_command_keeps_its_inner_lines() {
        assert_eq!(command("two", "echo a\necho b\n").command, "echo a\necho b");
    }

    #[test]
    fn the_same_alias_replaces_a_command() {
        let mut library = vec![command("gs", "git status")];
        upsert(&mut library, command("GS", "git status -sb"));
        upsert(&mut library, command("gl", "git log"));
        assert_eq!(library.len(), 2);
        assert_eq!(library[0].command, "git status -sb");
    }

    #[test]
    fn the_exact_alias_comes_first() {
        let library = vec![
            command("logs", "journalctl -f"),
            command("grep-log", "grep error app.log"),
            command("lo", "ls -lo"),
            command("x", "tail -f build.LOG"),
        ];
        assert_eq!(filter(&library, "lo"), vec![2, 0, 1, 3]);
        assert_eq!(filter(&library, "log"), vec![0, 1, 3]);
        assert_eq!(filter(&library, ""), vec![0, 1, 2, 3]);
        assert!(filter(&library, "zzz").is_empty());
    }
}
