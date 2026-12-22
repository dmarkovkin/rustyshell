//! Linking terminals in pairs from the window.

use super::*;
use crate::app::links::LinkMessage;
use crate::link::client::request;
use crate::link::protocol::Request;
use crate::link::{Approval, LinkEvent, Rights};
use crate::terminal::TerminalId;

fn link(app: &mut App, message: LinkMessage) {
    let _ = app.update(Message::Link(message));
}

/// Two full-access tabs, linked from the first one's window.
fn linked_pair() -> (App, TerminalId, TerminalId) {
    let mut app = app("cat");
    app.open_terminal(Launch::default());
    let ids: Vec<TerminalId> = app.active_tabs().expect("tabs").iter().map(|tab| tab.id).collect();
    link(&mut app, LinkMessage::Open(ids[0]));
    link(&mut app, LinkMessage::Toggle(ids[1]));
    (app, ids[0], ids[1])
}

#[test]
fn the_chain_icon_links_and_unlinks_a_tab() {
    let (mut app, first, second) = linked_pair();
    assert!(app.link_dialog.is_some(), "the window stays open");
    assert!(ui(&app).find("Linked").is_ok(), "the other tab shows as linked");
    assert_eq!(app.hub.peers(first).len(), 1);
    let me = app.hub.member(first).expect("member");
    assert_eq!(me.rights, Rights::Ask, "outside a sandbox typing waits for approval");
    let reply = request(&app.hub.socket(first), &Request::List).expect("reply");
    assert!(reply.ok, "{reply:?}");
    // Unlinking from the other side's window works too.
    link(&mut app, LinkMessage::Open(second));
    link(&mut app, LinkMessage::Toggle(first));
    assert!(!app.hub.socket(second).exists() && !app.hub.socket(first).exists());
}

#[test]
fn a_request_to_type_shows_and_the_answer_goes_back() {
    let (mut app, _, second) = linked_pair();
    let approval = Approval { id: 7, from: "a".to_owned(), to: "b".to_owned(), text: "df -h".to_owned(), enter: true };
    link(&mut app, LinkMessage::Event(LinkEvent::Approval(approval)));
    assert!(!app.keyboard_is_free(), "the request holds the window until answered");
    assert!(ui(&app).find("a wants to type into b").is_ok());
    link(&mut app, LinkMessage::Decide { id: 7, allow: false });
    assert!(app.approvals.is_empty());
    let _ = second;
}

fn approval(id: u64) -> LinkMessage {
    let approval = Approval { id, from: "a".to_owned(), to: "b".to_owned(), text: "df -h".to_owned(), enter: true };
    LinkMessage::Event(LinkEvent::Approval(approval))
}

#[test]
fn a_request_cannot_be_allowed_before_it_was_read() {
    let (mut app, _, _) = linked_pair();
    link(&mut app, approval(7));
    link(&mut app, approval(8));
    link(&mut app, LinkMessage::Decide { id: 7, allow: true });
    assert_eq!(app.approvals.len(), 2, "too soon after it came on screen");
    app.approval_shown -= crate::app::links::APPROVAL_PAUSE;
    link(&mut app, LinkMessage::Decide { id: 8, allow: true });
    assert_eq!(app.approvals.len(), 2, "the answer names another request than the one shown");
    link(&mut app, LinkMessage::Decide { id: 7, allow: true });
    link(&mut app, LinkMessage::Decide { id: 8, allow: true });
    assert_eq!(app.approvals.len(), 1, "the second click of a double click allows nothing");
    link(&mut app, LinkMessage::Decide { id: 8, allow: false });
    assert!(app.approvals.is_empty(), "refusing is always possible");
}

#[test]
fn a_request_nobody_answered_leaves_the_window() {
    let (mut app, _, _) = linked_pair();
    link(&mut app, approval(7));
    link(&mut app, approval(8));
    link(&mut app, LinkMessage::Event(LinkEvent::Settled(7)));
    assert_eq!(app.approvals.iter().map(|approval| approval.id).collect::<Vec<_>>(), [8]);
    assert!(ui(&app).find("a wants to type into b").is_ok());
    link(&mut app, LinkMessage::Event(LinkEvent::Settled(8)));
    assert!(app.approvals.is_empty());
}

#[test]
fn closing_a_tab_takes_its_links() {
    let (mut app, first, second) = linked_pair();
    assert!(app.hub.socket(first).exists());
    run(&mut app, Message::CloseTab(first));
    assert!(!app.hub.socket(first).exists());
    assert!(app.hub.member(second).is_none(), "its only link went with it");
}

#[test]
fn a_terminal_whose_claude_asks_waits_until_the_user_types_there() {
    use super::super::style::Status;
    use crate::usage::Report;
    let mut app = app("cat");
    let id = app.active_tabs().expect("tabs").active().id;
    let asked = crate::usage::now_millis() + 1000;
    let asking = |time: u64| Message::Usage(Report { asking: std::collections::HashMap::from([(id, time)]), ..Report::default() });
    let _ = app.update(asking(asked));
    assert_eq!(app.workspaces[0].status(), Some(Status::Waiting));
    assert!(ui(&app).find("Waiting for your answer").is_err(), "the question itself is on screen");
    // Work beside the question does not hide it.
    app.handle_terminal_event(TerminalEvent::Activity { id, busy: true });
    assert_eq!(app.workspaces[0].status(), Some(Status::Waiting));
    app.handle_terminal_event(TerminalEvent::Activity { id, busy: false });
    // An answer typed there ends the waiting, though the file still tells of the question.
    app.active_tabs_mut().expect("tabs").active_mut().typed = asked + 1;
    let _ = app.update(asking(asked));
    assert_eq!(app.workspaces[0].status(), Some(Status::Idle));
    // The next question shows again, and Claude Code going on ends it.
    let _ = app.update(asking(asked + 5000));
    assert_eq!(app.workspaces[0].status(), Some(Status::Waiting));
    let _ = app.update(Message::Usage(Report::default()));
    assert_eq!(app.workspaces[0].status(), Some(Status::Idle));
}

#[cfg(unix)]
#[test]
fn a_full_access_terminal_finds_the_command_and_its_socket() {
    let app = app("echo \"socket=$RUSTYSHELL_LINK\"; command -v rustyshell-link; command -v rustyshell-usage; cat");
    let id = app.active_tabs().expect("tabs").active().id;
    wait_for(&app, "bin/rustyshell-link");
    wait_for(&app, "bin/rustyshell-usage");
    let expected = format!("socket={}", app.hub.socket(id).display());
    assert!(screen(&app).contains(&expected), "{}", screen(&app));
}

#[test]
fn any_two_terminals_of_any_workspaces_can_be_linked() {
    let mut app = super::workspaces::with_workspaces(&["one", "two", "three"]);
    let mut ids = Vec::new();
    for workspace in [1, 3] {
        let _ = app.update(Message::SelectWorkspace(workspace));
        ids.push(app.active_tabs().expect("tabs").active().id);
    }
    link(&mut app, LinkMessage::Open(ids[0]));
    let candidates = app.link_candidates(ids[0]);
    assert!(candidates.iter().any(|candidate| candidate.id == ids[1] && candidate.workspace == "three"));
    link(&mut app, LinkMessage::Toggle(ids[1]));
    let _ = app.update(Message::Escape);
    let linked = app.linked_tabs();
    assert!(linked.len() == 2 && linked.get(&ids[0]) == linked.get(&ids[1]), "{linked:?}");
}

#[test]
fn a_chain_of_links_shares_one_color() {
    let mut app = app("cat");
    for _ in 0..4 {
        app.open_terminal(Launch::default());
    }
    let ids: Vec<TerminalId> = app.active_tabs().expect("tabs").iter().map(|tab| tab.id).collect();
    // A chain 0–1–2, and a separate pair 3–4.
    for (first, second) in [(ids[0], ids[1]), (ids[1], ids[2]), (ids[3], ids[4])] {
        link(&mut app, LinkMessage::Open(first));
        link(&mut app, LinkMessage::Toggle(second));
    }
    let color = |app: &App, index: usize| app.link_color(ids[index]).expect("linked");
    assert_eq!((color(&app, 0), color(&app, 1)), (color(&app, 2), color(&app, 2)), "0 and 2 are not linked, yet share the chain's color");
    assert_ne!(color(&app, 0), color(&app, 3), "a separate group has its own color");
    assert_eq!(color(&app, 3), color(&app, 4));
    // Breaking the chain makes two groups again.
    link(&mut app, LinkMessage::Open(ids[1]));
    link(&mut app, LinkMessage::Toggle(ids[2]));
    assert_eq!(app.link_color(ids[2]), None, "2 has no link left");
    assert_eq!(color(&app, 0), color(&app, 1));
}

#[test]
fn a_waiting_terminal_out_of_sight_is_pointed_out_and_opened() {
    use crate::usage::Report;
    let mut app = super::workspaces::with_workspaces(&["one", "two"]);
    let _ = app.update(Message::SelectWorkspace(2));
    let id = app.active_tabs().expect("tabs").active().id;
    let _ = app.update(Message::SelectWorkspace(1));
    let asked = crate::usage::now_millis() + 1000;
    let _ = app.update(Message::Usage(Report { asking: std::collections::HashMap::from([(id, asked)]), ..Report::default() }));
    apply(&mut app, |ui| {
        ui.click("Waiting for your answer").expect("the notice on top");
    });
    assert_eq!(app.active, Some(1));
    assert_eq!(app.active_tabs().expect("tabs").active().id, id);
}

#[test]
fn the_sidebar_shows_the_subscriptions_limits_whichever_terminal_is_shown() {
    use crate::app::usage_view::USAGE;
    use crate::usage::{Limit, Report};
    let mut app = app("cat");
    let id = app.active_tabs().expect("tabs").active().id;
    assert!(ui(&app).find(tool_id(USAGE)).is_err(), "no Claude Code, nothing shown");
    let limits = Report { five_hour: Some(Limit { used: 41.6, resets_at: None }), seven_day: Some(Limit { used: 93.0, resets_at: None }), ..Report::default() };
    for shown in [id, id + 1] {
        let _ = app.update(Message::Usage(Report { context: std::collections::HashMap::from([(shown, 61.0)]), ..limits.clone() }));
        assert!(ui(&app).find("5h 42%").is_ok() && ui(&app).find("week 93%").is_ok());
    }
    let _ = app.update(Message::Usage(Report::default()));
    assert!(ui(&app).find(tool_id(USAGE)).is_err());
}

#[cfg(unix)]
#[test]
fn a_terminal_knows_where_its_usage_goes() {
    let app = app("echo \"usage=$RUSTYSHELL_USAGE\"; cat");
    let id = app.active_tabs().expect("tabs").active().id;
    let expected = format!("usage={}", app.hub.terminal_folder(id).join("usage").join("usage.json").display());
    wait_for(&app, "usage.json");
    assert!(screen(&app).replace('\n', "").contains(&expected), "{}", screen(&app));
}
