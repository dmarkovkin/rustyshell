//! What crosses a link socket: one JSON request per line, one JSON reply per line.

use serde::{Deserialize, Serialize};

/// The longest request a server reads; a pasted text larger than this is refused.
pub const MAX_REQUEST: u64 = 1024 * 1024;
pub const DEFAULT_LINES: usize = 50;
pub const MAX_LINES: usize = 5000;
pub const DEFAULT_WAIT: u64 = 120;
pub const MAX_WAIT: u64 = 3600;
/// The longest text typed or left as a message at once.
pub const MAX_TEXT: usize = 64 * 1024;
/// The longest text a person is asked to approve: more than that nobody reads.
pub const MAX_APPROVAL_TEXT: usize = 4 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    List,
    Read { name: String, lines: usize },
    Send { name: String, text: String, enter: bool },
    Wait { name: String, seconds: u64 },
    Msg { name: String, text: String },
    Inbox,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    pub text: String,
}

impl Reply {
    pub fn ok(text: impl Into<String>) -> Self {
        Self { ok: true, text: text.into() }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self { ok: false, text: text.into() }
    }
}

pub const USAGE: &str = "\
Usage: rustyshell-link COMMAND
  list                     the terminals linked with this one and what they allow
  read NAME [-n LINES]     the screen of NAME with LINES of history (50)
  send NAME TEXT [--enter] type TEXT into NAME, then Enter if asked
  wait NAME [-t SECONDS]   wait until NAME stops working (120)
  msg NAME TEXT            leave a message for NAME
  inbox                    read and clear the messages left for you
Words after NAME are the text as written; after `--` even `--enter` is text.";

/// Reads `NAME` and an optional `FLAG NUMBER`, in either order.
fn name_and_number<T: std::str::FromStr>(words: &[String], flag: &str, default: T) -> Result<(String, T), String> {
    let (mut name, mut number) = (None, None);
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if word == flag {
            let value = words.next().and_then(|value| value.parse().ok());
            number = Some(value.ok_or_else(|| format!("{flag} needs a number."))?);
        } else if name.is_none() && !word.starts_with('-') {
            name = Some(word.clone());
        } else {
            return Err(USAGE.to_owned());
        }
    }
    Ok((name.ok_or_else(|| USAGE.to_owned())?, number.unwrap_or(default)))
}

/// Reads `NAME TEXT...`: every word after the name belongs to the text, whatever it looks like.
/// With `flag`, that word alone is taken out and reported, unless it comes after `--`.
fn name_and_text(words: &[String], flag: Option<&str>) -> Result<(String, String, bool), String> {
    let (name, rest) = words.split_first().filter(|(name, _)| !name.starts_with('-')).ok_or_else(|| USAGE.to_owned())?;
    let (mut parts, mut flagged, mut literal) = (Vec::new(), false, false);
    for word in rest {
        if !literal && word == "--" {
            literal = true;
        } else if !literal && flag == Some(word.as_str()) {
            flagged = true;
        } else {
            parts.push(word.as_str());
        }
    }
    if parts.is_empty() {
        return Err(USAGE.to_owned());
    }
    Ok((name.clone(), parts.join(" "), flagged))
}

/// Reads the command line of `rustyshell-link`.
pub fn parse(arguments: &[String]) -> Result<Request, String> {
    let (command, words) = arguments.split_first().ok_or_else(|| USAGE.to_owned())?;
    match command.as_str() {
        "list" => Ok(Request::List),
        "inbox" => Ok(Request::Inbox),
        "read" => {
            let (name, lines) = name_and_number(words, "-n", DEFAULT_LINES)?;
            Ok(Request::Read { name, lines: lines.min(MAX_LINES) })
        }
        "send" => {
            let (name, text, enter) = name_and_text(words, Some("--enter"))?;
            Ok(Request::Send { name, text, enter })
        }
        "wait" => {
            let (name, seconds) = name_and_number(words, "-t", DEFAULT_WAIT)?;
            Ok(Request::Wait { name, seconds: seconds.min(MAX_WAIT) })
        }
        "msg" => {
            let (name, text, _) = name_and_text(words, None)?;
            Ok(Request::Msg { name, text })
        }
        _ => Err(USAGE.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn reads_every_command() {
        assert_eq!(parse(&words("list")), Ok(Request::List));
        assert_eq!(parse(&words("read ssh-prod -n 200")), Ok(Request::Read { name: "ssh-prod".into(), lines: 200 }));
        assert_eq!(parse(&words("read ssh-prod")), Ok(Request::Read { name: "ssh-prod".into(), lines: DEFAULT_LINES }));
        assert_eq!(
            parse(&words("send ssh-prod df -h --enter")),
            Ok(Request::Send { name: "ssh-prod".into(), text: "df -h".into(), enter: true })
        );
        assert_eq!(parse(&words("wait build -t 30")), Ok(Request::Wait { name: "build".into(), seconds: 30 }));
        assert_eq!(parse(&words("msg agent-2 logs are in /tmp/x")), Ok(Request::Msg { name: "agent-2".into(), text: "logs are in /tmp/x".into() }));
        assert_eq!(parse(&words("inbox")), Ok(Request::Inbox));
    }

    #[test]
    fn limits_and_mistakes() {
        assert_eq!(parse(&words("read a -n 999999")), Ok(Request::Read { name: "a".into(), lines: MAX_LINES }));
        assert!(parse(&words("read")).is_err());
        assert!(parse(&words("send a")).is_err());
        assert!(parse(&words("read a -n many")).is_err());
        assert!(parse(&words("delete a")).is_err());
    }

    #[test]
    fn options_and_text_are_told_apart_by_their_place() {
        assert_eq!(parse(&words("read -n 5 build")), Ok(Request::Read { name: "build".into(), lines: 5 }));
        assert_eq!(parse(&words("wait -t 9 build")), Ok(Request::Wait { name: "build".into(), seconds: 9 }));
        assert!(parse(&words("read build extra")).is_err());
        // What follows the name is typed as written, options of other programs included.
        assert_eq!(parse(&words("send prod ls -n 5")), Ok(Request::Send { name: "prod".into(), text: "ls -n 5".into(), enter: false }));
        assert_eq!(
            parse(&words("send prod git log --oneline -t --enter")),
            Ok(Request::Send { name: "prod".into(), text: "git log --oneline -t".into(), enter: true })
        );
        assert_eq!(
            parse(&words("send prod -- foo --enter")),
            Ok(Request::Send { name: "prod".into(), text: "foo --enter".into(), enter: false })
        );
        assert_eq!(parse(&words("msg two use --enter")), Ok(Request::Msg { name: "two".into(), text: "use --enter".into() }));
        assert!(parse(&words("send --enter")).is_err());
    }
}
