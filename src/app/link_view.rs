//! The link window of a terminal, and the request to type that waits for the user.

use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Color, Element, Font, Length};

use super::Message;
use super::links::{Candidate, LinkMessage};
use super::modal::modal;
use super::icons::{Icon, row_button};
use super::style::{self, ACCENT, BRIGHT, ERROR, FAINT, LINE, MUTED, PANEL, SMALL_TEXT_SIZE, TEXT, TEXT_SIZE, YELLOW};
use crate::look::Shade;
use crate::link::{Approval, MemberView, Reach, Rights};

const WIDTH: f32 = 600.0;
const JOURNAL_SHOWN: usize = 6;
const LIST_HEIGHT: f32 = 220.0;
const APPROVAL_HEIGHT: f32 = 260.0;

/// The colors linked terminals wear, in the order they are handed out.
const LINK_COLORS: [Shade; 6] = [ACCENT, style::ORANGE, style::GREEN, style::PURPLE, style::CYAN, YELLOW];

/// The color of a linked terminal; past six they repeat.
pub fn link_color(color: u8) -> Shade {
    LINK_COLORS[usize::from(color) % LINK_COLORS.len()]
}

fn send(message: LinkMessage) -> Message {
    Message::Link(message)
}

fn choice<'a>(label: String, chosen: bool, message: LinkMessage) -> Element<'a, Message> {
    let label = text(label).size(SMALL_TEXT_SIZE).color(if chosen { BRIGHT } else { MUTED });
    button(label).padding([4, 10]).style(style::choice(chosen)).on_press(send(message)).into()
}

/// What these links open up, in plain words: `me` with each of its peers.
fn warnings(me: &MemberView, peers: &[MemberView]) -> Vec<&'static str> {
    let mut warnings = Vec::new();
    let sandboxed = |member: &MemberView| member.reach != Reach::Outside;
    for peer in peers {
        let outside = match (sandboxed(me), sandboxed(peer)) {
            (true, false) => peer,
            (false, true) => me,
            _ => continue,
        };
        let warning = if outside.rights == Rights::Read {
            "An agent in a sandbox can read what a terminal outside it shows."
        } else {
            "An agent in a sandbox can type into a terminal outside it."
        };
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    let offline_link = |a: &MemberView, b: &MemberView| a.reach == Reach::Offline && b.reach != Reach::Offline;
    if peers.iter().any(|peer| offline_link(me, peer) || offline_link(peer, me)) {
        warnings.push("An offline terminal can pass data to one with network.");
    }
    warnings
}

fn candidate_line(candidate: &Candidate) -> Element<'static, Message> {
    let mark = if candidate.linked { "linked" } else { "link" };
    let color = candidate.color.map_or(Color::TRANSPARENT, |color| link_color(color).into());
    let label = row![
        style::dot(color),
        container(text(candidate.label.clone()).size(TEXT_SIZE).font(Font::MONOSPACE).color(if candidate.linked { BRIGHT } else { TEXT }))
            .width(Length::Fill),
        text(candidate.workspace.clone()).size(SMALL_TEXT_SIZE).color(FAINT),
        container(text(mark).size(SMALL_TEXT_SIZE).color(if candidate.linked { BRIGHT } else { MUTED })).width(60).align_right(60),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    button(label).padding([4, 8]).width(Length::Fill).style(style::item(candidate.linked)).on_press(send(LinkMessage::Toggle(candidate.id))).into()
}

/// What the link window shows besides the terminal's own name.
pub struct LinkState<'a> {
    pub name: String,
    /// The terminal as linked, with its rights; `None` while it has no links.
    pub me: Option<MemberView>,
    pub peers: Vec<MemberView>,
    pub candidates: Vec<Candidate>,
    pub journal: Vec<String>,
    pub error: Option<&'a str>,
}

pub fn link_dialog(state: LinkState<'_>) -> Element<'_, Message> {
    let close = row_button(Icon::Close, MUTED, Message::Escape);
    let own = state.me.as_ref().map_or(Color::TRANSPARENT, |me| link_color(me.color).into());
    let title = row![
        style::dot(own),
        text("Link").size(TEXT_SIZE).color(TEXT),
        container(text(state.name).size(TEXT_SIZE).color(FAINT)).width(Length::Fill),
        close,
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    let mut items = column![title].spacing(12);
    if state.candidates.is_empty() {
        items = items.push(text("No other terminal is open.").size(SMALL_TEXT_SIZE).color(FAINT));
    } else {
        let list = column(state.candidates.iter().map(candidate_line)).spacing(2);
        items = items.push(column![
            text("Linked terminals can read and type into each other. A link is not passed on.").size(SMALL_TEXT_SIZE).color(FAINT),
            container(style::scroll(list)).max_height(LIST_HEIGHT).padding(4).style(style::card(PANEL, LINE)),
        ].spacing(6));
    }
    if let Some(error) = state.error {
        items = items.push(text(error).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    if let Some(me) = &state.me {
        let rights = row(Rights::ALL.iter().map(|rights| choice(rights.label().to_owned(), me.rights == *rights, LinkMessage::Rights(*rights)))).spacing(2);
        items = items.push(column![text("Linked terminals may").size(SMALL_TEXT_SIZE).color(FAINT), style::segments(rights)].spacing(6));
        for warning in warnings(me, &state.peers) {
            items = items.push(text(warning).size(SMALL_TEXT_SIZE).color(YELLOW));
        }
        let journal = state.journal.iter().rev().take(JOURNAL_SHOWN).rev().map(|line| text(line.clone()).size(SMALL_TEXT_SIZE).color(MUTED).into());
        items = items.push(column(journal).spacing(2));
    }
    let hint = "Programs here reach linked terminals with `rustyshell-link`: list, read NAME, send NAME TEXT --enter, \
                wait NAME, msg NAME TEXT, inbox.";
    modal(items.push(text(hint).size(SMALL_TEXT_SIZE).color(FAINT)).into(), WIDTH)
}

/// What approving does with the text's line breaks and the Enter after it.
fn approval_note(text: &str, enter: bool) -> &'static str {
    match (text.contains(['\r', '\n']), enter) {
        (true, true) => "Each ⏎ may run the line before it, and Enter is pressed at the end.",
        (true, false) => "No Enter is pressed at the end, but each ⏎ may run the line before it.",
        (false, true) => "and then press Enter, which runs it.",
        (false, false) => "without pressing Enter.",
    }
}

pub fn approval_dialog(approval: &Approval, waiting: usize) -> Element<'_, Message> {
    let title = text(format!("{} wants to type into {}", approval.from, approval.to)).size(TEXT_SIZE).color(BRIGHT);
    // The text scrolls inside the window, so its length never moves the buttons out of reach.
    let typed = text(crate::link::visible(&approval.text)).size(TEXT_SIZE).font(Font::MONOSPACE).color(TEXT).width(Length::Fill);
    let typed = container(style::scroll(typed)).max_height(APPROVAL_HEIGHT).padding(8).width(Length::Fill).style(style::card(PANEL, LINE));
    let note = text(approval_note(&approval.text, approval.enter)).size(SMALL_TEXT_SIZE).color(MUTED);
    let mut items = column![title, typed, note].spacing(10);
    if waiting > 1 {
        items = items.push(text(format!("{} more requests wait.", waiting - 1)).size(SMALL_TEXT_SIZE).color(FAINT));
    }
    let decide = |allow| send(LinkMessage::Decide { id: approval.id, allow });
    let actions = row![
        container(text("")).width(Length::Fill),
        button(text("refuse").size(TEXT_SIZE)).padding([6, 14]).style(style::plain).on_press(decide(false)),
        button(text("allow").size(TEXT_SIZE).color(ERROR)).padding([6, 14]).style(style::plain).on_press(decide(true)),
    ]
    .spacing(6);
    modal(items.push(actions).into(), WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, reach: Reach, rights: Rights) -> MemberView {
        MemberView { id: 0, name: name.to_owned(), rights, reach, color: 0 }
    }

    #[test]
    fn a_link_from_a_sandbox_to_the_outside_is_named() {
        let agent = member("agent", Reach::Sandbox, Rights::Type);
        let typed = warnings(&agent, &[member("ssh", Reach::Outside, Rights::Ask)]);
        assert!(typed[0].contains("type into a terminal outside"));
        let read = warnings(&agent, &[member("ssh", Reach::Outside, Rights::Read)]);
        assert!(read[0].contains("read what a terminal outside"));
        let from_outside = warnings(&member("ssh", Reach::Outside, Rights::Ask), std::slice::from_ref(&agent));
        assert!(from_outside[0].contains("type into a terminal outside"));
        let offline = warnings(&member("a", Reach::Offline, Rights::Type), &[member("b", Reach::Sandbox, Rights::Type)]);
        assert!(offline.iter().any(|warning| warning.contains("offline")));
        assert!(warnings(&agent, &[member("b", Reach::Sandbox, Rights::Type)]).is_empty());
    }

    #[test]
    fn a_request_says_what_its_line_breaks_do() {
        assert!(approval_note("ls", false).contains("without pressing Enter"));
        assert!(approval_note("ls\nrm x", false).contains("may run"));
        assert!(approval_note("ls\rrm x", true).contains("may run"));
    }
}
