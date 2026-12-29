//! Finds file paths in what programs print, as compilers, grep and agents write them:
//! `src/main.rs`, `./notes.md`, `~/log.txt`, `/etc/hosts`, with an optional `:line`,
//! `:line:column`, `:line-line`, `#Lline` or `(line,column)`. On Windows also `C:\src\main.rs`.

use std::ops::Range;

/// A path as printed, and the line it points at, counted from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintedPath {
    pub path: String,
    pub line: Option<usize>,
}

fn separates(character: char) -> bool {
    character.is_whitespace() || character.is_control() || "<>\"'`()[]{},;|│┃".contains(character)
}

fn is_slash(character: char) -> bool {
    character == '/' || (cfg!(windows) && character == '\\')
}

/// The number `text` begins with.
fn number(text: &str) -> Option<usize> {
    let digits = text.find(|character: char| !character.is_ascii_digit()).unwrap_or(text.len());
    text[..digits].parse().ok()
}

/// How long the `C:` of a path is, which is no end of it.
fn drive(path: &str) -> usize {
    let mut characters = path.chars();
    let found = cfg!(windows) && characters.next().is_some_and(|letter| letter.is_ascii_alphabetic()) && characters.next() == Some(':') && characters.next().is_some_and(is_slash);
    if found { 2 } else { 0 }
}

/// The path in `token`, with a line number after it if there is one.
fn parse(token: &str) -> Option<PrintedPath> {
    if token.contains("://") {
        return None;
    }
    let end = token[drive(token)..].find([':', '#']).map_or(token.len(), |at| drive(token) + at);
    let (path, rest) = token.split_at(end);
    let line = rest.strip_prefix(':').or_else(|| rest.strip_prefix("#L")).and_then(number);
    let name = &path[path.rfind(is_slash).map_or(0, |at| at + 1)..];
    // A word alone is not taken for a path: it needs a folder or an extension, which a version
    // such as `1.2.3` has not.
    let extends = |(_, extension): (&str, &str)| extension.chars().any(char::is_alphabetic);
    let named = name.len() < path.len() || path.rsplit_once('.').is_some_and(extends);
    let plain = path[drive(path)..].chars().all(|c| c.is_alphanumeric() || is_slash(c) || "._-~+@".contains(c));
    (named && plain && path.chars().any(char::is_alphanumeric)).then(|| PrintedPath { path: path.to_owned(), line })
}

/// The path around the character at `index` of a printed line, and where it stands.
pub fn find(text: &[char], index: usize) -> Option<(Range<usize>, PrintedPath)> {
    if separates(*text.get(index)?) {
        return None;
    }
    let start = text[..index].iter().rposition(|&c| separates(c)).map_or(0, |found| found + 1);
    let after = text[index..].iter().position(|&c| separates(c)).map_or(text.len(), |found| index + found);
    // The end of a sentence is not the path's.
    let end = start + text[start..after].iter().rposition(|c| !matches!(c, '.' | ':')).map_or(0, |last| last + 1);
    if index >= end {
        return None;
    }
    let mut path = parse(&text[start..end].iter().collect::<String>())?;
    if path.line.is_none() && text.get(end) == Some(&'(') {
        path.line = number(&text[end + 1..].iter().take_while(|c| c.is_ascii_digit()).collect::<String>());
    }
    Some((start..end, path))
}

/// The file on this computer that a `file://` address names.
pub fn from_uri(uri: &str) -> Option<PrintedPath> {
    let rest = uri.strip_prefix("file://")?;
    let (host, path) = rest.split_at(rest.find('/')?);
    if !matches!(host, "" | "localhost") && !host.eq_ignore_ascii_case(crate::environment::host_name()) {
        return None;
    }
    let (path, fragment) = path.split_once('#').unwrap_or((path, ""));
    let mut line = number(fragment.trim_start_matches('L'));
    let mut path = decoded(path)?;
    // `/C:/src` on Windows.
    if path.get(1..).is_some_and(|path| drive(path) > 0) {
        path.remove(0);
    }
    if let Some(at) = path[drive(&path)..].find(':').map(|at| at + drive(&path)).filter(|at| number(&path[at + 1..]).is_some()) {
        line = line.or_else(|| number(&path[at + 1..]));
        path.truncate(at);
    }
    Some(PrintedPath { path, line })
}

/// The text with its `%20` and the like as the characters they stand for.
fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut parts = text.split('%');
    bytes.extend(parts.next()?.as_bytes());
    for part in parts {
        bytes.push(u8::from_str_radix(part.get(..2)?, 16).ok()?);
        bytes.extend(&part.as_bytes()[2..]);
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a click on the `^` below `text` finds.
    fn at(text: &str, needle: &str) -> Option<(String, Option<usize>)> {
        let index = text[..text.find(needle).expect("needle")].chars().count();
        find(&text.chars().collect::<Vec<_>>(), index).map(|(_, found)| (found.path, found.line))
    }

    fn path(text: &str) -> Option<(String, Option<usize>)> {
        at(text, &text[..1])
    }

    #[test]
    fn reads_paths_as_tools_print_them() {
        for (text, expected, line) in [
            ("src/main.rs:42:7", "src/main.rs", Some(42)),
            ("src/main.rs:42-50", "src/main.rs", Some(42)),
            ("src/main.rs#L42", "src/main.rs", Some(42)),
            ("src/main.ts(42,7): error", "src/main.ts", Some(42)),
            ("src/main.rs:fn main", "src/main.rs", None),
            ("./notes.md", "./notes.md", None),
            ("~/log.txt:3:", "~/log.txt", Some(3)),
            ("/etc/hosts.", "/etc/hosts", None),
            ("Cargo.toml", "Cargo.toml", None),
            (".gitignore", ".gitignore", None),
        ] {
            assert_eq!(path(text), Some((expected.to_owned(), line)), "{text}");
        }
        assert_eq!(at("Update(src/a.rs)", "src"), Some(("src/a.rs".to_owned(), None)));
        assert_eq!(at("see src/a.rs.", "rs."), Some(("src/a.rs".to_owned(), None)));
    }

    #[test]
    fn leaves_words_and_links_alone() {
        for text in ["hello", "https://example.com/a.html", "a$(b)/c", "1.2.3", "/", "...", "done."] {
            assert_eq!(path(text), None, "{text}");
        }
        let text: Vec<char> = "a.rs.".chars().collect();
        assert!(find(&text, 4).is_none(), "the end of the sentence");
    }

    #[cfg(windows)]
    #[test]
    fn reads_paths_of_windows() {
        assert_eq!(path(r"C:\src\main.rs:42:7"), Some((r"C:\src\main.rs".to_owned(), Some(42))));
        assert_eq!(path(r"src\main.rs"), Some((r"src\main.rs".to_owned(), None)));
        let found = from_uri("file:///C:/src/main.rs:42").expect("file");
        assert_eq!((found.path.as_str(), found.line), ("C:/src/main.rs", Some(42)));
    }

    #[test]
    fn a_file_address_names_a_file_here() {
        let file = |uri: &str| from_uri(uri).map(|found| (found.path, found.line));
        assert_eq!(file("file:///a/my%20file.rs"), Some(("/a/my file.rs".to_owned(), None)));
        assert_eq!(file("file://localhost/a/b.rs#L7"), Some(("/a/b.rs".to_owned(), Some(7))));
        assert_eq!(file(&format!("file://{}/a/b.rs:7:1", crate::environment::host_name())), Some(("/a/b.rs".to_owned(), Some(7))));
        assert_eq!(file("file://another.example/a/b.rs"), None);
        assert_eq!(file("https://a.b/c"), None);
        assert_eq!(file("file:///a%zz"), None);
        assert_eq!(file("file:///a%é"), None);
    }
}
