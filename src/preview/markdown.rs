//! Renders Markdown as styled text.
//!
//! Links stay text with their address shown, and images become a label. Nothing is fetched,
//! and raw HTML is shown as written.

use alacritty_terminal::vte::ansi::Rgb;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use super::highlight::highlight;
use super::{Line, MUTED_COLOR, PLAIN, colored};
use crate::terminal::frame::Style;

const HEADING_COLOR: Rgb = Rgb { r: 0xd1, g: 0x9a, b: 0x66 };
const LINK_COLOR: Rgb = Rgb { r: 0x61, g: 0xaf, b: 0xef };
const CODE_COLOR: Rgb = Rgb { r: 0xe5, g: 0xc0, b: 0x7b };
const CODE_BACKGROUND: Rgb = Rgb { r: 0x15, g: 0x17, b: 0x1b };
const MUTED: Style = colored(MUTED_COLOR);
const RULE_WIDTH: usize = 40;

#[derive(Default)]
struct Renderer {
    lines: Vec<Line>,
    current: Line,
    bold: u32,
    italic: u32,
    strike: u32,
    quote: usize,
    lists: Vec<Option<u64>>,
    heading: bool,
    link: Option<String>,
    code: Option<(String, String)>,
}

impl Renderer {
    fn style(&self) -> Style {
        let color = match (self.heading, self.link.is_some()) {
            (true, _) => HEADING_COLOR,
            (false, true) => LINK_COLOR,
            (false, false) => PLAIN.color,
        };
        Style {
            color,
            bold: self.bold > 0 || self.heading,
            italic: self.italic > 0,
            dim: self.strike > 0,
        }
    }

    fn prefix(&mut self) {
        if self.current.pieces.is_empty() {
            for _ in 0..self.quote {
                self.current.push("│ ", MUTED);
            }
        }
    }

    fn text(&mut self, text: &str) {
        self.prefix();
        let style = self.style();
        self.current.push(text, style);
    }

    fn flush(&mut self) {
        if !self.current.pieces.is_empty() {
            self.lines.push(std::mem::take(&mut self.current));
        }
    }

    fn gap(&mut self) {
        self.flush();
        if self.lines.last().is_some_and(|line| !line.pieces.is_empty()) {
            self.lines.push(Line::default());
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { level, .. } => {
                self.gap();
                self.heading = true;
                let marks = match level {
                    HeadingLevel::H1 => "# ",
                    HeadingLevel::H2 => "## ",
                    _ => "### ",
                };
                self.text(marks);
            }
            Tag::Paragraph if self.lists.is_empty() => self.gap(),
            Tag::BlockQuote(_) => {
                self.gap();
                self.quote += 1;
            }
            Tag::CodeBlock(kind) => {
                self.gap();
                let language = match kind {
                    CodeBlockKind::Fenced(language) => language.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((language, String::new()));
            }
            Tag::List(first) => {
                self.flush();
                self.lists.push(first);
            }
            Tag::Item => {
                self.flush();
                let indent = "  ".repeat(self.lists.len().saturating_sub(1));
                let marker = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}. ", *number - 1)
                    }
                    _ => "• ".to_owned(),
                };
                self.current.push(indent + &marker, MUTED);
            }
            Tag::TableCell if !self.current.pieces.is_empty() => self.current.push("  │  ", MUTED),
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => self.link = Some(dest_url.to_string()),
            Tag::Image { dest_url, .. } => self.text(&format!("[image: {dest_url}] ")),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Heading(_) => {
                self.heading = false;
                self.flush();
            }
            TagEnd::Paragraph | TagEnd::Item | TagEnd::TableRow | TagEnd::TableHead => self.flush(),
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                if let Some((language, code)) = self.code.take() {
                    for mut line in highlight(&code, &language) {
                        line.background = Some(CODE_BACKGROUND);
                        self.lines.push(line);
                    }
                    self.lines.push(Line::default());
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                // The address stays visible, so a label cannot hide where a link leads.
                if let Some(address) = self.link.take() {
                    self.current.push(format!(" ({address})"), MUTED);
                }
            }
            _ => {}
        }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => match &mut self.code {
                Some((_, code)) => code.push_str(&text),
                None => self.text(&text),
            },
            Event::Code(text) => {
                self.prefix();
                self.current.push(text.to_string(), colored(CODE_COLOR));
            }
            Event::Html(text) | Event::InlineHtml(text) => {
                self.flush();
                for line in text.lines() {
                    self.lines.push(Line::plain(line, MUTED));
                }
            }
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.flush(),
            Event::Rule => {
                self.gap();
                self.lines.push(Line::plain(&"─".repeat(RULE_WIDTH), MUTED));
            }
            Event::TaskListMarker(done) => self.text(if done { "[x] " } else { "[ ] " }),
            _ => {}
        }
    }
}

pub fn render(source: &str) -> Vec<Line> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut renderer = Renderer::default();
    for event in Parser::new_ext(source, options) {
        renderer.event(event);
    }
    renderer.flush();
    while renderer.lines.last().is_some_and(|line| line.pieces.is_empty()) {
        renderer.lines.pop();
    }
    renderer.lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(line: &Line) -> String {
        line.pieces.iter().map(|piece| piece.text.as_str()).collect()
    }

    fn all(source: &str) -> Vec<String> {
        render(source).iter().map(text).collect()
    }

    #[test]
    fn headings_are_bold_and_colored() {
        let lines = render("# Title");
        assert_eq!(text(&lines[0]), "# Title");
        assert!(lines[0].pieces[0].style.bold);
        assert_eq!(lines[0].pieces[0].style.color, HEADING_COLOR);
    }

    #[test]
    fn paragraphs_are_separated_and_soft_breaks_joined() {
        assert_eq!(all("one\ntwo\n\nthree"), ["one two", "", "three"]);
    }

    #[test]
    fn lists_get_markers_and_numbers() {
        assert_eq!(all("- a\n- b"), ["• a", "• b"]);
        assert_eq!(all("3. a\n4. b"), ["3. a", "4. b"]);
    }

    #[test]
    fn nested_lists_are_indented() {
        assert_eq!(all("- a\n  - b"), ["• a", "  • b"]);
    }

    #[test]
    fn a_link_shows_its_address() {
        assert_eq!(all("[safe](https://evil.example)"), ["safe (https://evil.example)"]);
    }

    #[test]
    fn images_are_not_fetched() {
        assert_eq!(all("![x](https://evil.example/a.png)"), ["[image: https://evil.example/a.png] x"]);
    }

    #[test]
    fn raw_html_is_shown_not_interpreted() {
        assert_eq!(all("<script>alert(1)</script>"), ["<script>alert(1)</script>"]);
    }

    #[test]
    fn code_blocks_are_highlighted_on_their_own_background() {
        let lines = render("```rs\nlet x\n```");
        assert_eq!(text(&lines[0]), "let x");
        assert_eq!(lines[0].background, Some(CODE_BACKGROUND));
        assert!(lines[0].pieces.len() > 1);
    }

    #[test]
    fn tables_keep_their_cells_on_one_line() {
        let lines = all("|a|b|\n|-|-|\n|1|2|");
        assert_eq!(lines, ["a  │  b", "1  │  2"]);
    }

    #[test]
    fn control_characters_cannot_reach_the_screen() {
        assert!(!all("a\u{1b}[31mb").concat().contains('\u{1b}'));
    }
}
