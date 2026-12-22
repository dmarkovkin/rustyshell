//! The line at the bottom of the sidebar: what of Claude Code's limits is used, in quiet text
//! until one runs low, and the switch that keeps the computer awake.

use iced::widget::{button, column, container, row, text, tooltip};
use iced::{Alignment, Element, Length};

use super::Message;
use super::icons::{Icon, SMALL, icon, tip, tool_id};
use super::style::{self, FAINT, SMALL_TEXT_SIZE, TEXT};
use crate::look::Shade;
use crate::awake::KeepAwake;
use crate::usage::{Limit, Report, time_left};

pub const KEEP_AWAKE: &str = "Keep awake: no sleep or screen lock";
/// Percent of a limit from which it is pointed out, with the time until it starts over.
const NEAR: f64 = 70.0;
const NEARLY_OUT: f64 = 90.0;
/// Finds the line of usage, whose words change.
pub const USAGE: &str = "Claude Code usage";

fn color(used: f64) -> Shade {
    match used {
        used if used >= NEARLY_OUT => style::ERROR,
        used if used >= NEAR => style::YELLOW,
        _ => FAINT,
    }
}

fn left(limit: Limit, now: i64) -> Option<String> {
    limit.resets_at.and_then(|at| time_left(at, now))
}

/// What the line shows, each part with its color: the limits, or, where there are none, how
/// full the shown terminal's context is.
fn parts(usage: &Report, context: Option<f64>, now: i64) -> Vec<(String, Shade)> {
    let limits = [("5h", usage.five_hour), ("week", usage.seven_day)];
    let mut parts: Vec<_> = limits
        .into_iter()
        .filter_map(|(label, limit)| {
            let limit = limit?;
            let near = left(limit, now).filter(|_| limit.used >= NEAR);
            let words = near.map_or_else(|| format!("{label} {:.0}%", limit.used), |left| format!("{label} {:.0}%, {left} left", limit.used));
            Some((words, color(limit.used)))
        })
        .collect();
    if let Some(context) = context.filter(|_| parts.is_empty()) {
        parts.push((format!("context {context:.0}%"), color(context)));
    }
    parts
}

/// All that is known, for the hint: each limit with the time until it starts over, and the
/// context of the Claude Code in the shown terminal.
fn details(usage: &Report, context: Option<f64>, now: i64) -> Vec<String> {
    let limits = [("5 hours", usage.five_hour), ("Week", usage.seven_day)];
    let limits = limits.into_iter().filter_map(|(label, limit)| {
        let limit = limit?;
        Some(left(limit, now).map_or_else(|| format!("{label}: {:.0}%", limit.used), |left| format!("{label}: {:.0}%, {left} left", limit.used)))
    });
    limits.chain(context.map(|context| format!("Context, this terminal: {context:.0}%"))).collect()
}

/// The usage in one line, with the rest of it on hover. Nothing while no Claude Code reports.
pub fn usage_line<'a>(usage: &Report, context: Option<f64>) -> Element<'a, Message> {
    let now = crate::usage::now();
    let parts = parts(usage, context, now);
    if parts.is_empty() {
        return iced::widget::space().width(Length::Fill).into();
    }
    let words = parts.into_iter().map(|(words, color)| text(words).size(SMALL_TEXT_SIZE).color(color).wrapping(text::Wrapping::None).into());
    let line = container(row(words).spacing(12)).clip(true);
    let mut hint = column![text(USAGE).size(SMALL_TEXT_SIZE).color(FAINT)].spacing(4);
    for detail in details(usage, context, now) {
        hint = hint.push(text(detail).size(SMALL_TEXT_SIZE).color(TEXT));
    }
    let hint = container(hint).padding([8, 11]).style(style::card(style::PANEL, style::SURFACE));
    container(tooltip(line, hint, tooltip::Position::Top).gap(8)).id(tool_id(USAGE)).width(Length::Fill).into()
}

/// Holds the computer awake while on, where the system lets a program do so.
pub fn keep_awake<'a>(awake: bool) -> Option<Element<'a, Message>> {
    if !KeepAwake::AVAILABLE {
        return None;
    }
    let label = row![icon(Icon::Cup, SMALL, if awake { style::ACCENT } else { FAINT })].align_y(Alignment::Center);
    let switch = button(label).padding(7).style(style::toggle(awake)).on_press(Message::ToggleKeepAwake);
    Some(container(tooltip(switch, tip(text(KEEP_AWAKE)), tooltip::Position::Top).gap(4)).id(tool_id(KEEP_AWAKE)).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(five_hour: f64, seven_day: f64) -> Report {
        let limit = |used, resets_at| Some(Limit { used, resets_at });
        Report { five_hour: limit(five_hour, Some(130 * 60)), seven_day: limit(seven_day, None), ..Report::default() }
    }

    fn words(usage: &Report, context: Option<f64>) -> Vec<String> {
        parts(usage, context, 0).into_iter().map(|(words, _)| words).collect()
    }

    #[test]
    fn a_limit_tells_its_time_only_when_it_runs_low() {
        assert_eq!(words(&report(41.6, 31.0), Some(61.0)), ["5h 42%", "week 31%"]);
        assert_eq!(words(&report(86.0, 93.0), None), ["5h 86%, 2h 10m left", "week 93%"]);
        let colors: Vec<_> = parts(&report(86.0, 93.0), None, 0).into_iter().map(|(_, color)| color).collect();
        assert_eq!(colors, [style::YELLOW, style::ERROR]);
    }

    #[test]
    fn the_context_shows_by_itself_only_without_limits() {
        assert_eq!(words(&Report::default(), Some(61.0)), ["context 61%"]);
        assert!(words(&Report::default(), None).is_empty());
    }

    #[test]
    fn the_hint_tells_everything() {
        assert_eq!(details(&report(41.6, 31.0), Some(61.0), 0), ["5 hours: 42%, 2h 10m left", "Week: 31%", "Context, this terminal: 61%"]);
    }
}
