//! A small syntax highlighter: comments, strings, numbers and keywords.
//!
//! It knows no grammar, which is enough for reading code at a glance and needs no
//! syntax database in memory.

use alacritty_terminal::vte::ansi::Rgb;

use super::{Line, PLAIN, colored};
use crate::terminal::frame::Style;

const COMMENT: Style = colored(Rgb { r: 0x7f, g: 0x84, b: 0x8e });
const STRING: Style = colored(Rgb { r: 0x98, g: 0xc3, b: 0x79 });
const NUMBER: Style = colored(Rgb { r: 0xd1, g: 0x9a, b: 0x66 });
const KEYWORD: Style = colored(Rgb { r: 0xc6, g: 0x78, b: 0xdd });

struct Syntax {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    /// Quotes that may span lines.
    multiline_quotes: &'static [char],
    keywords: &'static [&'static str],
}

const C_LIKE: &[&str] = &[
    "break", "case", "class", "const", "continue", "default", "do", "else", "enum", "extern", "false",
    "for", "if", "inline", "namespace", "new", "null", "nullptr", "private", "protected", "public",
    "return", "sizeof", "static", "struct", "switch", "template", "this", "throw", "true", "try",
    "typedef", "union", "using", "virtual", "void", "volatile", "while",
];
const RUST: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe",
    "use", "where", "while",
];
const SCRIPT: &[&str] = &[
    "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "default",
    "delete", "do", "else", "enum", "export", "extends", "false", "finally", "for", "from", "function",
    "if", "implements", "import", "in", "instanceof", "interface", "let", "new", "null", "of", "return",
    "static", "super", "switch", "this", "throw", "true", "try", "type", "typeof", "undefined", "var",
    "void", "while", "yield",
];
const PYTHON: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else",
    "except", "False", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "None",
    "nonlocal", "not", "or", "pass", "raise", "return", "self", "True", "try", "while", "with", "yield",
];
const GO: &[&str] = &[
    "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "false",
    "for", "func", "go", "goto", "if", "import", "interface", "map", "nil", "package", "range", "return",
    "select", "struct", "switch", "true", "type", "var",
];
const SHELL: &[&str] = &[
    "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if", "in", "local",
    "return", "then", "until", "while",
];
const DATA: &[&str] = &["false", "null", "true"];

fn syntax_for(extension: &str) -> Option<Syntax> {
    let c = |keywords| Syntax {
        line_comments: &["//"],
        block_comment: Some(("/*", "*/")),
        quotes: &['"', '\''],
        multiline_quotes: &[],
        keywords,
    };
    Some(match extension {
        "rs" => Syntax { quotes: &['"'], multiline_quotes: &['"'], ..c(RUST) },
        "c" | "h" | "cc" | "cpp" | "hpp" | "cs" | "java" | "kt" | "swift" => c(C_LIKE),
        "go" => Syntax { quotes: &['"', '\'', '`'], multiline_quotes: &['`'], ..c(GO) },
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "css" => {
            Syntax { quotes: &['"', '\'', '`'], multiline_quotes: &['`'], ..c(SCRIPT) }
        }
        "py" => Syntax {
            line_comments: &["#"],
            block_comment: None,
            quotes: &['"', '\''],
            multiline_quotes: &[],
            keywords: PYTHON,
        },
        "sh" | "bash" | "zsh" | "fish" | "ps1" => Syntax {
            line_comments: &["#"],
            block_comment: None,
            quotes: &['"', '\''],
            multiline_quotes: &[],
            keywords: SHELL,
        },
        "toml" | "yaml" | "yml" | "ini" | "conf" => Syntax {
            line_comments: &["#"],
            block_comment: None,
            quotes: &['"', '\''],
            multiline_quotes: &[],
            keywords: DATA,
        },
        "json" | "jsonc" => Syntax { quotes: &['"'], ..c(DATA) },
        _ => return None,
    })
}

/// What an open construct carries over to the next line.
#[derive(Clone, Copy)]
enum Open {
    Nothing,
    BlockComment,
    Quote(char),
}

fn matches_at(characters: &[char], at: usize, text: &str) -> bool {
    let mut position = at;
    text.chars().all(|expected| {
        let found = characters.get(position) == Some(&expected);
        position += 1;
        found
    })
}

fn collect(characters: &[char], range: std::ops::Range<usize>) -> String {
    characters[range].iter().collect()
}

/// Finds the end of a string, returning where it stops and whether it closed.
fn string_end(characters: &[char], from: usize, quote: char) -> (usize, bool) {
    let mut at = from;
    while at < characters.len() {
        match characters[at] {
            '\\' => at += 2,
            character if character == quote => return (at + 1, true),
            _ => at += 1,
        }
    }
    (characters.len(), false)
}

fn highlight_line(text: &str, syntax: &Syntax, open: &mut Open) -> Line {
    let characters: Vec<char> = text.chars().collect();
    let mut line = Line::default();
    let mut at = 0;

    match *open {
        Open::BlockComment => {
            let (_, close) = syntax.block_comment.unwrap_or(("", "\0"));
            let Some(end) = (at..characters.len()).find(|&index| matches_at(&characters, index, close))
            else {
                line.push(text, COMMENT);
                return line;
            };
            at = end + close.chars().count();
            line.push(collect(&characters, 0..at), COMMENT);
            *open = Open::Nothing;
        }
        Open::Quote(quote) => {
            let (end, closed) = string_end(&characters, 0, quote);
            line.push(collect(&characters, 0..end), STRING);
            at = end;
            if !closed {
                return line;
            }
            *open = Open::Nothing;
        }
        Open::Nothing => {}
    }

    while at < characters.len() {
        let character = characters[at];
        if syntax.line_comments.iter().any(|marker| matches_at(&characters, at, marker)) {
            line.push(collect(&characters, at..characters.len()), COMMENT);
            break;
        }
        if let Some((start, close)) = syntax.block_comment
            && matches_at(&characters, at, start)
        {
            let body = at + start.chars().count();
            let Some(end) = (body..characters.len()).find(|&index| matches_at(&characters, index, close))
            else {
                line.push(collect(&characters, at..characters.len()), COMMENT);
                *open = Open::BlockComment;
                break;
            };
            let after = end + close.chars().count();
            line.push(collect(&characters, at..after), COMMENT);
            at = after;
            continue;
        }
        if syntax.quotes.contains(&character) {
            let (end, closed) = string_end(&characters, at + 1, character);
            line.push(collect(&characters, at..end), STRING);
            at = end;
            if !closed && syntax.multiline_quotes.contains(&character) {
                *open = Open::Quote(character);
            }
            continue;
        }
        if character.is_ascii_digit() {
            let end = (at..characters.len())
                .find(|&index| !(characters[index].is_alphanumeric() || matches!(characters[index], '.' | '_')))
                .unwrap_or(characters.len());
            line.push(collect(&characters, at..end), NUMBER);
            at = end;
            continue;
        }
        if character.is_alphabetic() || character == '_' {
            let end = (at..characters.len())
                .find(|&index| !(characters[index].is_alphanumeric() || characters[index] == '_'))
                .unwrap_or(characters.len());
            let word = collect(&characters, at..end);
            let style = if syntax.keywords.contains(&word.as_str()) { KEYWORD } else { PLAIN };
            line.push(word, style);
            at = end;
            continue;
        }
        line.push(character.to_string(), PLAIN);
        at += 1;
    }
    line
}

/// Splits text into highlighted lines. Unknown languages stay plain.
pub fn highlight(text: &str, extension: &str) -> Vec<Line> {
    let Some(syntax) = syntax_for(extension) else {
        return text.lines().map(|line| Line::plain(line, PLAIN)).collect();
    };
    let mut open = Open::Nothing;
    text.lines().map(|line| highlight_line(line, &syntax, &mut open)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style_of(line: &Line, text: &str) -> Style {
        line.pieces.iter().find(|piece| piece.text.contains(text)).expect("piece").style
    }

    #[test]
    fn colors_keywords_strings_numbers_and_comments() {
        let lines = highlight("let x = \"s\" + 42; // note", "rs");
        assert_eq!(style_of(&lines[0], "let"), KEYWORD);
        assert_eq!(style_of(&lines[0], "\"s\""), STRING);
        assert_eq!(style_of(&lines[0], "42"), NUMBER);
        assert_eq!(style_of(&lines[0], "// note"), COMMENT);
    }

    #[test]
    fn a_keyword_inside_a_word_is_plain() {
        let lines = highlight("letter", "rs");
        assert_eq!(style_of(&lines[0], "letter"), PLAIN);
    }

    #[test]
    fn block_comments_span_lines() {
        let lines = highlight("/* a\nlet b\nc */ let", "rs");
        assert_eq!(style_of(&lines[1], "let b"), COMMENT);
        assert_eq!(style_of(&lines[2], "c */"), COMMENT);
        assert_eq!(lines[2].pieces.last().map(|piece| piece.style), Some(KEYWORD));
    }

    #[test]
    fn code_after_a_closed_comment_is_highlighted() {
        let lines = highlight("/* a */ let", "rs");
        assert_eq!(style_of(&lines[0], "let"), KEYWORD);
    }

    #[test]
    fn multiline_strings_continue() {
        let lines = highlight("x = `one\nlet two`", "js");
        assert_eq!(style_of(&lines[1], "two"), STRING);
    }

    #[test]
    fn escaped_quotes_do_not_end_a_string() {
        let lines = highlight(r#""a\"b" let"#, "rs");
        assert_eq!(style_of(&lines[0], "let"), KEYWORD);
    }

    #[test]
    fn an_unknown_language_stays_plain() {
        assert_eq!(highlight("let x", "xyz")[0].pieces.len(), 1);
    }
}
