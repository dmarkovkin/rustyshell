//! The hosts in the user's `~/.ssh/config`, for the form that adds a bookmark.
//!
//! Only names are read: `ssh` itself applies what the file says about them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Files included by files included by files.
const MAX_DEPTH: usize = 8;
const MAX_FILES: usize = 200;
const MAX_SIZE: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConfigHost {
    /// The name `ssh` knows it by.
    pub alias: String,
    pub host_name: Option<String>,
    pub user: Option<String>,
    pub port: Option<String>,
}

impl ConfigHost {
    /// Where it leads, when the file says more than its name.
    pub fn detail(&self) -> Option<String> {
        if self.host_name.is_none() && self.user.is_none() && self.port.is_none() {
            return None;
        }
        let user = self.user.as_ref().map(|user| format!("{user}@")).unwrap_or_default();
        let port = self.port.as_ref().map(|port| format!(":{port}")).unwrap_or_default();
        Some(format!("{user}{}{port}", self.host_name.as_ref().unwrap_or(&self.alias)))
    }
}

/// What the file says, as far as this program cares.
#[derive(Debug, Default)]
pub struct SshConfig {
    pub hosts: Vec<ConfigHost>,
    /// Every setting it makes for any host, in lower case.
    settings: HashSet<String>,
}

impl SshConfig {
    /// Reads `config` in the user's `.ssh` folder. Without one, it says nothing.
    pub fn read(folder: &Path) -> Self {
        let mut reading = Reading { folder, config: Self::default(), files: 0 };
        reading.file(&folder.join("config"), 0);
        reading.config
    }

    /// Whether the user made up their mind about a setting that begins so.
    pub fn mentions(&self, start: &str) -> bool {
        self.settings.iter().any(|setting| setting.starts_with(start))
    }
}

struct Reading<'a> {
    folder: &'a Path,
    config: SshConfig,
    files: usize,
}

impl Reading<'_> {
    fn file(&mut self, path: &Path, depth: usize) {
        // Not a pipe, which would be waited for.
        let small = std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() <= MAX_SIZE);
        if !small || depth > MAX_DEPTH || self.files >= MAX_FILES {
            return;
        }
        self.files += 1;
        let Ok(bytes) = std::fs::read(path) else { return };
        // The hosts the lines are about, by their place in the list.
        let mut current: Vec<usize> = Vec::new();
        for line in String::from_utf8_lossy(&bytes).lines() {
            let mut words = words(line).into_iter();
            let Some(setting) = words.next().map(|word| word.to_ascii_lowercase()) else { continue };
            match setting.as_str() {
                "host" => current = words.filter(|name| is_name(name)).map(|name| self.host(name)).collect(),
                "match" => current.clear(),
                "include" => {
                    let files: Vec<PathBuf> = words.flat_map(|pattern| self.included(&pattern)).collect();
                    for path in files {
                        self.file(&path, depth + 1);
                    }
                }
                _ => {
                    let value = words.next();
                    for index in &current {
                        let host = &mut self.config.hosts[*index];
                        let place = match setting.as_str() {
                            "hostname" => &mut host.host_name,
                            "user" => &mut host.user,
                            "port" => &mut host.port,
                            _ => continue,
                        };
                        // The first value counts, as for `ssh`.
                        if place.is_none() {
                            place.clone_from(&value);
                        }
                    }
                    self.config.settings.insert(setting);
                }
            }
        }
    }

    /// The place of a host in the list, which it joins when it is new.
    fn host(&mut self, alias: String) -> usize {
        let hosts = &mut self.config.hosts;
        hosts.iter().position(|host| host.alias == alias).unwrap_or_else(|| {
            hosts.push(ConfigHost { alias, ..ConfigHost::default() });
            hosts.len() - 1
        })
    }

    /// The files an `Include` names. Its wildcards may stand in the last part of the path.
    fn included(&self, pattern: &str) -> Vec<PathBuf> {
        let path = match (pattern.strip_prefix("~/"), self.folder.parent()) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => self.folder.join(pattern),
        };
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if !name.contains(['*', '?']) {
            return vec![path];
        }
        let entries = path.parent().and_then(|folder| std::fs::read_dir(folder).ok());
        let mut found: Vec<PathBuf> = entries.into_iter().flatten().flatten().map(|entry| entry.path()).collect();
        found.retain(|path| path.file_name().is_some_and(|file| {
            let file = file.to_string_lossy();
            (!file.starts_with('.') || name.starts_with('.')) && fits(name.as_bytes(), file.as_bytes())
        }));
        found.sort();
        found
    }
}

/// Whether a `Host` pattern is the name of one host, and one a bookmark can hold.
fn is_name(pattern: &str) -> bool {
    crate::ssh::valid_destination(pattern)
}

/// Whether `text` fits a pattern of `*` and `?`.
fn fits(pattern: &[u8], text: &[u8]) -> bool {
    let (mut at, mut from) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while from < text.len() {
        match pattern.get(at) {
            Some(b'*') => {
                star = Some((at, from));
                at += 1;
            }
            Some(letter) if *letter == b'?' || *letter == text[from] => {
                at += 1;
                from += 1;
            }
            _ => {
                let Some((place, taken)) = star else { return false };
                star = Some((place, taken + 1));
                at = place + 1;
                from = taken + 1;
            }
        }
    }
    pattern[at..].iter().all(|letter| *letter == b'*')
}

/// The words of a line: `Setting value`, `Setting=value`, with quotes around values with spaces.
fn words(line: &str) -> Vec<String> {
    let line = line.trim();
    if line.starts_with('#') {
        return Vec::new();
    }
    let end = line.find(|letter: char| letter.is_whitespace() || letter == '=').unwrap_or(line.len());
    let (setting, rest) = line.split_at(end);
    if setting.is_empty() {
        return Vec::new();
    }
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    let mut words = vec![setting.to_owned()];
    let mut word: Option<String> = None;
    let mut quoted = false;
    for letter in rest.chars() {
        match letter {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            letter if letter.is_whitespace() && !quoted => words.extend(word.take()),
            '#' if !quoted && word.is_none() => break,
            letter => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(files: &[(&str, &str)]) -> SshConfig {
        let folder = crate::test_folder::test_folder("ssh-config").join(".ssh");
        for (name, text) in files {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
            std::fs::write(path, text).expect("file");
        }
        SshConfig::read(&folder)
    }

    fn aliases(config: &SshConfig) -> Vec<&str> {
        config.hosts.iter().map(|host| host.alias.as_str()).collect()
    }

    #[test]
    fn hosts_are_read_with_where_they_lead() {
        let config = read(&[(
            "config",
            "# mine\nHost web db\n  HostName 10.0.0.5\n\tUser=deploy\n  Port = 2222\n  HostName ignored\n\nHost plain # note\nHost *\n  User other\n  ServerAliveInterval 30\n",
        )]);
        assert_eq!(aliases(&config), ["web", "db", "plain"]);
        assert_eq!(config.hosts[0].detail().as_deref(), Some("deploy@10.0.0.5:2222"));
        assert_eq!(config.hosts[1].detail(), config.hosts[0].detail());
        assert_eq!(config.hosts[2].detail(), None);
        assert!(config.mentions("serveralive"));
        assert!(!config.mentions("control"));
    }

    #[test]
    fn patterns_and_names_ssh_could_misread_are_no_hosts() {
        let config = read(&[("config", "Host *.example.com !secret web? -oProxyCommand=x \"with space\" ok\nMatch host ok\n  User x\n")]);
        assert_eq!(aliases(&config), ["ok"]);
        assert_eq!(config.hosts[0].user, None, "a Match is not about one host");
    }

    #[test]
    fn included_files_are_read_too_and_a_circle_ends() {
        let config = read(&[
            ("config", "Include conf.d/*.conf\nInclude ~/.ssh/more \"with space\"\nHost last\n"),
            ("conf.d/b.conf", "Host b\nInclude config\n"),
            ("conf.d/a.conf", "Host a\n"),
            ("conf.d/.hidden.conf", "Host hidden\n"),
            ("conf.d/c.txt", "Host c\n"),
            ("more", "Host more\n  ControlPath ~/x\n"),
            ("with space", "Host spaced\n"),
        ]);
        let mut found = aliases(&config);
        found.sort_unstable();
        assert_eq!(found, ["a", "b", "last", "more", "spaced"]);
        assert!(config.mentions("control"));
    }

    #[test]
    fn no_file_says_nothing() {
        assert!(read(&[]).hosts.is_empty());
    }

    #[test]
    fn wildcards_fit() {
        for (pattern, text, expected) in [("*", "", true), ("*.conf", "a.conf", true), ("a?c", "abc", true), ("a?c", "ac", false), ("*a*b", "xayab", true), ("*a*b", "xaya", false)] {
            assert_eq!(fits(pattern.as_bytes(), text.as_bytes()), expected, "{pattern} {text}");
        }
    }
}
