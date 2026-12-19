//! The bar at the bottom: the active workspace's level and branch, Claude Code's limits, and
//! where the commands are. How the terminals are doing shows on their own marks.

use iced::widget::{button, container, row, space, text, tooltip};
use iced::{Alignment, Element, Length};

use super::file_panel::branch_line;
use super::icons::{Icon, SMALL, icon, tool_id};
use crate::awake::KeepAwake;
use crate::usage::Report;

pub const KEEP_AWAKE: &str = "Keep awake: no sleep or screen lock";
use super::style::{self, FAINT, MUTED, SMALL_TEXT_SIZE, level_color};
use super::{Message, Workspace};

pub const STATUS_HEIGHT: f32 = 26.0;

/// A share of a limit in the color of how near it is.
fn share<'a>(label: &str, used: f64) -> Element<'a, Message> {
    let color = match used {
        used if used >= 90.0 => style::ERROR,
        used if used >= 70.0 => style::YELLOW,
        _ => MUTED,
    };
    text(format!("{label} {used:.0}%")).size(SMALL_TEXT_SIZE).color(color).into()
}

/// What the Claude Codes report: each limit of the subscription with the time until it starts
/// over, whichever terminal is shown, and how full the context of the shown one's is.
fn claude_usage<'a>(usage: &Report, context: Option<f64>) -> Element<'a, Message> {
    let now = crate::usage::now();
    let mut parts = row![text("claude").size(SMALL_TEXT_SIZE).color(FAINT)].spacing(8).align_y(Alignment::Center);
    for (label, limit) in [("5h", usage.five_hour), ("week", usage.seven_day)] {
        let Some(limit) = limit else { continue };
        parts = parts.push(share(label, limit.used));
        if let Some(left) = limit.resets_at.and_then(|at| crate::usage::time_left(at, now)) {
            parts = parts.push(text(format!("{left} left")).size(SMALL_TEXT_SIZE).color(FAINT));
        }
    }
    if let Some(context) = context {
        parts = parts.push(share("context", context));
    }
    parts.into()
}

pub fn status_bar<'a>(workspace: Option<&'a Workspace>, notice: Option<&'a str>, awake: bool, usage: &Report, shown: Option<crate::terminal::TerminalId>) -> Element<'a, Message> {
    let mut left = row![].spacing(14).align_y(Alignment::Center);
    if let Some(workspace) = workspace {
        let record = &workspace.record;
        let color = level_color(record.isolation, record.ssh.is_some());
        let level = if record.ssh.is_some() { "remote" } else { record.isolation.label() };
        let level = row![icon(Icon::Shield, SMALL, color), text(level).size(SMALL_TEXT_SIZE).color(MUTED)].spacing(5).align_y(Alignment::Center);
        // A local workspace's level opens the menu that changes it, in the sidebar.
        let menu = record.ssh.is_none().then_some(Message::ToggleLevelMenu(record.id));
        left = left.push(button(level).padding([2, 6]).style(style::plain).on_press_maybe(menu));
        if let Some(status) = &workspace.git {
            left = left.push(branch_line(status, SMALL_TEXT_SIZE));
        }
    }
    let hint: Element<'_, Message> = match notice {
        // A failed close says why, where the hint usually is.
        Some(notice) => text(notice).size(SMALL_TEXT_SIZE).color(style::ERROR).into(),
        None => row![text("Ctrl+Shift+P").size(SMALL_TEXT_SIZE).color(FAINT), text("commands").size(SMALL_TEXT_SIZE).color(MUTED)].spacing(6).into(),
    };
    let mut right = row![hint].spacing(12).align_y(Alignment::Center);
    if KeepAwake::AVAILABLE {
        let label = row![icon(Icon::Cup, SMALL, if awake { style::ACCENT } else { MUTED }), text(if awake { "awake" } else { "" }).size(SMALL_TEXT_SIZE)]
            .spacing(5)
            .align_y(Alignment::Center);
        let switch = button(label).padding([2, 6]).style(style::toggle(awake)).on_press(Message::ToggleKeepAwake);
        let tip = container(text(KEEP_AWAKE).size(SMALL_TEXT_SIZE)).padding([4, 8]).style(style::card(style::PANEL, style::SURFACE));
        right = right.push(container(tooltip(switch, tip, tooltip::Position::Top).gap(4)).id(tool_id(KEEP_AWAKE)));
    }
    let context = shown.and_then(|id| usage.context.get(&id).copied());
    if usage.five_hour.is_some() || usage.seven_day.is_some() || context.is_some() {
        left = left.push(claude_usage(usage, context));
    }
    container(row![left, space().width(Length::Fill), right].align_y(Alignment::Center))
        .padding([0, 6])
        .height(STATUS_HEIGHT)
        .align_y(iced::alignment::Vertical::Center)
        .width(Length::Fill)
        .style(style::chrome)
        .into()
}
