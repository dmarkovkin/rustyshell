//! Environment variables a workspace passes to its terminals.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Where a variable's value comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Saved as written.
    Value(String),
    /// Read from the environment when a terminal starts, and never saved.
    From(String),
    /// Text with references, such as `$PATH:/opt/tool/bin`. The text is saved as typed and the
    /// references are read when a terminal starts, as for [`Source::From`].
    Template(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variable {
    pub name: String,
    #[serde(flatten)]
    pub source: Source,
}

fn valid_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters.next().is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// Whether two names are the same variable, which on Windows ignores case.
pub fn same_name(first: &str, second: &str) -> bool {
    if cfg!(windows) { first.eq_ignore_ascii_case(second) } else { first == second }
}

#[derive(Debug, PartialEq, Eq)]
enum Part {
    Text(String),
    Reference(String),
}

const AFTER_DOLLAR: &str = "After $ comes a variable name, as $NAME or ${NAME}. Write $$ for a dollar.";

/// Splits a value into text and references: `$NAME`, `${NAME}`, and `$$` for a dollar.
fn parts(value: &str) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut rest = value;
    while let Some(at) = rest.find('$') {
        text.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (name, next) = if let Some(after) = after.strip_prefix('$') {
            text.push('$');
            rest = after;
            continue;
        } else if let Some(braced) = after.strip_prefix('{') {
            let end = braced.find('}').ok_or(AFTER_DOLLAR)?;
            (&braced[..end], &braced[end + 1..])
        } else {
            let end = after.find(|character: char| !(character.is_ascii_alphanumeric() || character == '_')).unwrap_or(after.len());
            (&after[..end], &after[end..])
        };
        if !valid_name(name) {
            return Err(AFTER_DOLLAR.to_owned());
        }
        if !text.is_empty() {
            parts.push(Part::Text(std::mem::take(&mut text)));
        }
        parts.push(Part::Reference(name.to_owned()));
        rest = next;
    }
    text.push_str(rest);
    if !text.is_empty() {
        parts.push(Part::Text(text));
    }
    Ok(parts)
}

impl Variable {
    /// Reads `NAME=value`, `NAME=$OTHER`, or text with references such as `NAME=$OTHER:more`.
    /// `$$` is a literal dollar.
    pub fn parse(input: &str) -> Result<Self, String> {
        let input = input.trim();
        let (name, value) = input.split_once('=').ok_or("Use NAME=value or NAME=$VARIABLE.")?;
        if !valid_name(name) {
            return Err("Names use letters, digits and _.".to_owned());
        }
        let parts = parts(value)?;
        let source = match parts.as_slice() {
            [Part::Reference(other)] => Source::From(other.clone()),
            parts if parts.iter().any(|part| matches!(part, Part::Reference(_))) => Source::Template(value.to_owned()),
            [Part::Text(text)] => Source::Value(text.clone()),
            _ => Source::Value(String::new()),
        };
        Ok(Self { name: name.to_owned(), source })
    }

    /// The names this variable reads when a terminal starts.
    pub fn references(&self) -> Vec<String> {
        match &self.source {
            Source::Value(_) => Vec::new(),
            Source::From(name) => vec![name.clone()],
            Source::Template(template) => parts(template)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|part| match part {
                    Part::Reference(name) => Some(name),
                    Part::Text(_) => None,
                })
                .collect(),
        }
    }

    /// The entries of a list such as `PATH` that the variable writes out in full, leaving out
    /// those a reference is part of, as `$HOME/bin`.
    pub fn written_entries(&self, separator: char) -> Vec<String> {
        let parts = match &self.source {
            Source::Value(value) => vec![Part::Text(value.clone())],
            Source::From(_) => return Vec::new(),
            Source::Template(template) => parts(template).unwrap_or_default(),
        };
        let (mut entries, mut entry, mut referred) = (Vec::new(), String::new(), false);
        for part in parts {
            match part {
                Part::Reference(_) => referred = true,
                Part::Text(text) => {
                    let mut pieces = text.split(separator);
                    entry.push_str(pieces.next().unwrap_or_default());
                    for piece in pieces {
                        if !referred && !entry.is_empty() {
                            entries.push(std::mem::take(&mut entry));
                        }
                        (entry, referred) = (piece.to_owned(), false);
                    }
                }
            }
        }
        if !referred && !entry.is_empty() {
            entries.push(entry);
        }
        entries
    }

    /// The value for a terminal, or `None` when a variable it reads is not set: half a value,
    /// such as `:/opt/bin` for `$PATH:/opt/bin`, could mean something else entirely.
    pub fn resolve(&self, lookup: impl Fn(&str) -> Option<String>) -> Option<String> {
        match &self.source {
            Source::Value(value) => Some(value.clone()),
            Source::From(name) => lookup(name),
            Source::Template(template) => parts(template).ok()?.into_iter().try_fold(String::new(), |mut value, part| {
                match part {
                    Part::Text(text) => value.push_str(&text),
                    Part::Reference(name) => value.push_str(&lookup(&name)?),
                }
                Some(value)
            }),
        }
    }
}

impl fmt::Display for Variable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.source {
            Source::Value(value) => write!(formatter, "{}={}", self.name, value.replace('$', "$$")),
            Source::From(other) => write!(formatter, "{}=${other}", self.name),
            Source::Template(template) => write!(formatter, "{}={template}", self.name),
        }
    }
}

/// The name of this computer, as shells put it in titles.
pub fn host_name() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        #[cfg(unix)]
        {
            let mut name = [0_u8; 256];
            // SAFETY: the buffer is as long as the call is told, and stays alive during it.
            let read = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) };
            let end = name.iter().position(|byte| *byte == 0).unwrap_or(name.len());
            if read == 0 { String::from_utf8_lossy(&name[..end]).into_owned() } else { String::new() }
        }
        #[cfg(not(unix))]
        std::env::var("COMPUTERNAME").unwrap_or_default()
    })
}

/// Reads a variable from the application's own environment.
pub fn host_variable(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Sets a workspace's variables in a terminal's environment, in order, each replacing one of
/// the same name.
///
/// A reference reads the environment as it is so far: what the terminal gets anyway, such as the
/// `PATH` a sandbox makes, and the variables before it. A name not there is read from `outside`,
/// the application's environment. A variable whose reference is set nowhere is left out.
pub fn apply(variables: &[Variable], env: &mut Vec<(String, String)>, outside: impl Fn(&str) -> Option<String>, ignore_case: bool) {
    let same = |first: &str, second: &str| if ignore_case { first.eq_ignore_ascii_case(second) } else { first == second };
    for variable in variables {
        let lookup = |name: &str| env.iter().rev().find(|(other, _)| same(other, name)).map(|(_, value)| value.clone()).or_else(|| outside(name));
        if let Some(value) = variable.resolve(lookup) {
            env.retain(|(other, _)| !same(other, &variable.name));
            env.push((variable.name.clone(), value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(input: &str) -> Source {
        Variable::parse(input).expect("variable").source
    }

    #[test]
    fn reads_plain_values() {
        assert_eq!(parsed("A=1"), Source::Value("1".to_owned()));
        assert_eq!(parsed("A="), Source::Value(String::new()));
        assert_eq!(parsed("A=b=c d"), Source::Value("b=c d".to_owned()));
    }

    #[test]
    fn reads_references() {
        assert_eq!(parsed("A=$TOKEN"), Source::From("TOKEN".to_owned()));
    }

    #[test]
    fn a_double_dollar_is_literal() {
        assert_eq!(parsed("A=$$HOME"), Source::Value("$HOME".to_owned()));
    }

    #[test]
    fn refuses_bad_input() {
        for input in ["", "NOEQUALS", "=x", "1A=x", "A B=x", "A-B=x", "A=$", "A=$1x", "A=x$", "A=${B", "A=${}", "A=${1}", "A=$-"] {
            assert!(Variable::parse(input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn a_reference_uses_the_lookup() {
        let variable = Variable::parse("A=$B").expect("variable");
        assert_eq!(variable.resolve(|_| Some("v".to_owned())).as_deref(), Some("v"));
        assert_eq!(variable.resolve(|_| None), None);
    }

    #[test]
    fn a_reference_saves_no_value() {
        let variable = Variable::parse("A=$SECRET_NAME").expect("variable");
        let saved = serde_json::to_string(&variable).expect("json");
        assert_eq!(saved, r#"{"name":"A","from":"SECRET_NAME"}"#);
        assert_eq!(serde_json::from_str::<Variable>(&saved).expect("json"), variable);
    }

    #[test]
    fn shows_what_was_typed() {
        assert_eq!(Variable::parse("A=1").expect("variable").to_string(), "A=1");
        assert_eq!(Variable::parse("A=$B").expect("variable").to_string(), "A=$B");
    }

    #[test]
    fn reads_text_with_references() {
        assert_eq!(parsed("PATH=$PATH:/opt/bin"), Source::Template("$PATH:/opt/bin".to_owned()));
        assert_eq!(parsed("A=${B}"), Source::From("B".to_owned()));
        assert_eq!(parsed("A=x$$y"), Source::Value("x$y".to_owned()));
        let variable = Variable::parse("A=${B}_x $C $$D").expect("variable");
        let value = variable.resolve(|name| Some(name.to_lowercase()));
        assert_eq!(value.as_deref(), Some("b_x c $D"));
        assert_eq!(variable.references(), ["B", "C"]);
    }

    #[test]
    fn a_name_runs_as_far_as_letters_digits_and_underscores() {
        let variable = Variable::parse(r"PATH=$PATH;C:\tools").expect("variable");
        assert_eq!(variable.resolve(|_| Some("a;b".to_owned())).as_deref(), Some(r"a;b;C:\tools"));
        let variable = Variable::parse("A=$HOME_dir").expect("variable");
        assert_eq!(variable.references(), ["HOME_dir"]);
    }

    #[test]
    fn a_reference_set_nowhere_leaves_the_variable_out() {
        let variable = Variable::parse("PATH=$PATH:/opt/bin").expect("variable");
        assert_eq!(variable.resolve(|_| None), None, "not :/opt/bin, which would run the current folder");
    }

    #[test]
    fn text_with_references_saves_only_what_was_typed() {
        let variable = Variable::parse("A=Bearer $TOKEN").expect("variable");
        let saved = serde_json::to_string(&variable).expect("json");
        assert_eq!(saved, r#"{"name":"A","template":"Bearer $TOKEN"}"#);
        assert_eq!(serde_json::from_str::<Variable>(&saved).expect("json"), variable);
    }

    #[test]
    fn a_shown_variable_reads_back_the_same() {
        for input in ["A=1", "A=$B", "A=$$B", "A=x$$y", "A=$B:/x", "A=${B}c"] {
            let variable = Variable::parse(input).expect("variable");
            assert_eq!(Variable::parse(&variable.to_string()).expect("again"), variable, "{input}");
        }
        // Saved by an earlier version, which took a dollar inside a value as it was.
        let old = Variable { name: "A".to_owned(), source: Source::Value("x$y".to_owned()) };
        assert_eq!(Variable::parse(&old.to_string()).expect("again"), old);
    }

    #[test]
    fn variables_build_on_the_environment_before_them() {
        let variables: Vec<Variable> =
            ["PATH=$PATH:/opt/bin", "A=$OUTSIDE", "B=$A-b", "C=$MISSING", "TERM=dumb"].iter().map(|input| Variable::parse(input).expect("variable")).collect();
        let mut env = vec![("PATH".to_owned(), "/usr/bin".to_owned()), ("TERM".to_owned(), "xterm".to_owned())];
        let outside = |name: &str| match name {
            "OUTSIDE" => Some("o".to_owned()),
            "PATH" => Some("/host/bin".to_owned()),
            _ => None,
        };
        apply(&variables, &mut env, outside, false);
        let expected = [("PATH", "/usr/bin:/opt/bin"), ("A", "o"), ("B", "o-b"), ("TERM", "dumb")];
        assert_eq!(env, expected.map(|(name, value)| (name.to_owned(), value.to_owned())));
    }

    #[test]
    fn windows_names_ignore_case() {
        let variables = [Variable::parse(r"Path=$path;C:\x").expect("variable")];
        let mut env = vec![("PATH".to_owned(), r"C:\Windows".to_owned())];
        apply(&variables, &mut env, |_| None, true);
        assert_eq!(env, [("Path".to_owned(), r"C:\Windows;C:\x".to_owned())]);
    }

    #[test]
    fn only_entries_written_out_in_full_are_listed() {
        let entries = |input: &str| Variable::parse(input).expect("variable").written_entries(':');
        assert_eq!(entries("PATH=$PATH:/opt/a/bin:/opt/b"), ["/opt/a/bin", "/opt/b"]);
        assert_eq!(entries("PATH=/x:$HOME/bin:$PATH"), ["/x"]);
        assert_eq!(entries("PATH=$PATH"), Vec::<String>::new());
        assert_eq!(entries("A=/plain"), ["/plain"]);
    }
}
