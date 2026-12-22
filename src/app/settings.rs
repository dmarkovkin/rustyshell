//! The settings window: how things look, the shell for new terminals, what every sandbox may
//! read, the programs that open folders, and Claude Code.

use std::path::PathBuf;

use iced::Task;
use iced::advanced::graphics::text::font_system;

use super::update::{MAX_FONT_SIZE, MIN_FONT_SIZE};
use super::color_picker::{Channel, Part, Picker};
use super::icons::Icon;
use super::settings_view::DEFAULT_FONT;
use super::{App, Message, terminal_font};
use crate::folder_dialog::pick_folder;
use crate::look::{OwnColor, Theme, desktop_is_light};
use crate::sandbox::{Isolation, check_read_only_path};
use crate::shells::{self, ShellCommand, ShellOption};
use crate::terminal::palette::ColorScheme;

/// A page of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Appearance,
    Shell,
    Sandboxes,
    Editors,
    ClaudeCode,
}

impl Section {
    /// The sections there are. Sandboxes have one only where they can run.
    pub fn shown() -> impl Iterator<Item = Self> {
        let sandboxes = Isolation::available().len() > 1;
        [Self::Appearance, Self::Shell, Self::Sandboxes, Self::Editors, Self::ClaudeCode].into_iter().filter(move |section| sandboxes || *section != Self::Sandboxes)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Shell => "Shell",
            Self::Sandboxes => "Sandboxes",
            Self::Editors => "Editors",
            Self::ClaudeCode => "Claude Code",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Appearance => Icon::Colors,
            Self::Shell => Icon::Prompt,
            Self::Sandboxes => Icon::Shield,
            Self::Editors => Icon::Code,
            Self::ClaudeCode => Icon::Spark,
        }
    }
}

pub struct SettingsDialog {
    pub section: Section,
    pub shells: Vec<ShellOption>,
    pub custom: String,
    /// The fonts to choose from: the system's own first.
    pub fonts: Vec<String>,
    pub path: String,
    /// A program to open folders in, as `name = command`.
    pub program: String,
    /// Sets the background or the text to a color of the user's own.
    pub picker: Option<Picker>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum SettingsMessage {
    Open,
    Show(Section),
    Theme(Theme),
    /// `None` is the system's default shell.
    Shell(Option<ShellCommand>),
    Custom(String),
    UseCustom,
    /// `None` is the system's monospace font.
    Font(Option<String>),
    FontSize(f32),
    Colors(ColorScheme),
    /// Opens the picker of a color, or closes it.
    PickColor(Option<Part>),
    /// Sets a color, or takes the theme's again.
    OwnColor(Part, Option<OwnColor>),
    SlideColor(Channel, f32),
    /// The slider was let go.
    ColorSlid,
    ColorCode(String),
    UseColorCode,
    Path(String),
    AddPath,
    BrowsePath,
    PathPicked(Result<Option<PathBuf>, String>),
    RemovePath(PathBuf),
    /// Has Claude Code report its usage for the sidebar, or no longer.
    ClaudeUsage(bool),
    Program(String),
    AddProgram,
    /// Takes a program off the list of those that open folders, by its place there.
    RemoveProgram(usize),
    /// Has the application draw the window's frame and buttons, or the system.
    OwnFrame(bool),
}

/// The monospace families installed, which suit a terminal.
fn monospace_families() -> Vec<String> {
    let Ok(mut system) = font_system().write() else { return Vec::new() };
    let mut names: Vec<String> = system
        .raw()
        .db()
        .faces()
        .filter(|face| face.monospaced)
        .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names
}

fn font_choices() -> Vec<String> {
    std::iter::once(DEFAULT_FONT.to_owned()).chain(monospace_families()).collect()
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Checks a folder or file for sandboxes to read. The home, the settings and credentials stay
/// out, see [`check_read_only_path`].
fn readable_path(typed: &str, existing: &[PathBuf], settings: &[PathBuf]) -> Result<PathBuf, String> {
    let typed = typed.trim();
    let expanded = match (typed.strip_prefix("~/"), home()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(typed),
    };
    if typed.is_empty() || !expanded.is_absolute() {
        return Err("Type a full path.".to_owned());
    }
    let path = std::fs::canonicalize(&expanded).map_err(|_| "Not found.".to_owned())?;
    if let Some(home) = home() {
        check_read_only_path(&path, &home, settings)?;
    }
    if existing.contains(&path) {
        return Err("Already listed.".to_owned());
    }
    Ok(path)
}

impl App {
    /// Puts the status line command and the hooks into Claude Code's settings, or takes them out: the user's
    /// own Claude Code, and the one of every sandbox's home there is. A home made later gets
    /// its turn when its first terminal starts. Returns what could not be changed, and why.
    pub(super) fn install_usage(&self, on: bool) -> Vec<String> {
        let homes = home().map(|home| (home, true)).into_iter().chain(self.store.private_homes().into_iter().map(|home| (home, false)));
        let change = if on { crate::usage::install } else { crate::usage::remove };
        homes.filter_map(|(home, trusted)| change(&home, trusted).err()).collect()
    }

    /// Reads what the terminals' Claude Codes report, or no longer. Nothing reports while the
    /// user has not asked for it, so nothing is read then either.
    pub(super) fn watch_usage(&mut self, on: bool) {
        use std::sync::atomic::{AtomicBool, Ordering};
        if let Some(stop) = self.usage_watch.take() {
            stop.store(true, Ordering::Release);
        }
        if on {
            let stop = std::sync::Arc::new(AtomicBool::new(false));
            let (sender, stopped) = (self.usage_sender.clone(), stop.clone());
            // A report read just before the stop is not told any more.
            let tell = move |usage| !stopped.load(Ordering::Acquire) && sender.unbounded_send(usage).is_ok();
            crate::usage::watch(self.hub.folder().to_path_buf(), stop.clone(), tell);
            self.usage_watch = Some(stop);
        } else {
            self.usage = crate::usage::Report::default();
            for tab in self.workspaces.iter_mut().filter_map(|workspace| workspace.tabs.as_mut()).flat_map(|tabs| tabs.iter_mut()) {
                tab.asked = 0;
            }
        }
    }

    /// Sets a color of the look that is drawn.
    fn set_own_color(&mut self, part: Part, color: Option<OwnColor>) {
        let look = self.theme.look(self.desktop_light);
        *part.of(self.own_colors.of_mut(look)) = color;
    }

    /// Follows the desktop to its other look, whose colors the open picker does not show.
    pub(super) fn desktop_is_light(&mut self, light: bool) {
        if self.desktop_light != light && let Some(dialog) = &mut self.settings {
            dialog.picker = None;
        }
        self.desktop_light = light;
    }

    pub(super) fn settings_message(&mut self, message: SettingsMessage) -> Task<Message> {
        if let SettingsMessage::Open = message {
            self.close_forms();
            let custom = self.shell.as_ref().map(ShellCommand::to_line).unwrap_or_default();
            self.settings = Some(SettingsDialog { section: Section::default(), shells: shells::available(), custom, fonts: font_choices(), path: String::new(), program: String::new(), picker: None, error: None });
            return Task::none();
        }
        let Some(dialog) = &mut self.settings else { return Task::none() };
        dialog.error = None;
        match message {
            SettingsMessage::Open => {}
            SettingsMessage::Show(section) => dialog.section = section,
            SettingsMessage::Theme(theme) => {
                self.theme = theme;
                self.desktop_light = theme == Theme::System && desktop_is_light();
                // Each look has its own colors.
                dialog.picker = None;
                self.save();
            }
            SettingsMessage::Shell(shell) => {
                dialog.custom = shell.as_ref().map(ShellCommand::to_line).unwrap_or_default();
                self.shell = shell;
                self.save();
            }
            SettingsMessage::Custom(text) => dialog.custom = text,
            SettingsMessage::UseCustom => match ShellCommand::parse(&dialog.custom) {
                Ok(command) if shells::exists(&command) => {
                    self.shell = Some(command);
                    self.save();
                }
                Ok(command) => dialog.error = Some(format!("{} is not found.", command.program)),
                Err(error) => dialog.error = Some(error),
            },
            SettingsMessage::Font(family) => {
                self.font = terminal_font(family.as_deref());
                self.font_family = family;
                self.save();
            }
            SettingsMessage::Colors(scheme) => {
                self.colors = scheme;
                self.save();
            }
            SettingsMessage::PickColor(part) => {
                let paint = self.paint();
                if let Some(dialog) = &mut self.settings {
                    dialog.picker = part.map(|part| Picker::new(part, part.drawn(paint)));
                }
            }
            SettingsMessage::OwnColor(part, color) => {
                self.set_own_color(part, color);
                let drawn = part.drawn(self.paint());
                if let Some(picker) = self.settings.as_mut().and_then(|dialog| dialog.picker.as_mut()) {
                    picker.show(color.unwrap_or(drawn));
                }
                self.save();
            }
            SettingsMessage::SlideColor(channel, value) => {
                if let Some(picker) = &mut dialog.picker {
                    let (part, color) = (picker.part, picker.slide(channel, value));
                    self.set_own_color(part, Some(color));
                }
            }
            SettingsMessage::ColorSlid => self.save(),
            SettingsMessage::ColorCode(code) => {
                let Some(picker) = &mut dialog.picker else { return Task::none() };
                // The short form is also how the long one begins, so it waits for Enter.
                let whole = code.trim().trim_start_matches('#').len() == 6;
                let color = OwnColor::parse(&code).filter(|_| whole);
                let part = picker.part;
                if let Some(color) = color {
                    picker.show(color);
                }
                picker.code = code;
                if color.is_some() {
                    self.set_own_color(part, color);
                    self.save();
                }
            }
            SettingsMessage::UseColorCode => {
                let Some(picker) = &dialog.picker else { return Task::none() };
                match OwnColor::parse(&picker.code) {
                    Some(color) => {
                        let part = picker.part;
                        return self.settings_message(SettingsMessage::OwnColor(part, Some(color)));
                    }
                    None => dialog.error = Some("Type a color as #1d2025.".to_owned()),
                }
            }
            SettingsMessage::FontSize(size) => {
                self.font_size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
                self.save();
            }
            SettingsMessage::Path(text) => dialog.path = text,
            SettingsMessage::AddPath => match readable_path(&dialog.path, &self.sandbox_read_only, &self.store.protected()) {
                Ok(path) => {
                    dialog.path.clear();
                    self.sandbox_read_only.push(path);
                    self.save();
                }
                Err(error) => dialog.error = Some(error),
            },
            SettingsMessage::BrowsePath => {
                let start = home().unwrap_or_else(|| PathBuf::from("/"));
                return crate::background::task(move || pick_folder(&start), |picked| Message::Settings(SettingsMessage::PathPicked(picked)));
            }
            SettingsMessage::PathPicked(Ok(Some(path))) => {
                dialog.path = path.display().to_string();
                return self.settings_message(SettingsMessage::AddPath);
            }
            SettingsMessage::PathPicked(Ok(None)) => {}
            SettingsMessage::PathPicked(Err(error)) => dialog.error = Some(error),
            SettingsMessage::RemovePath(path) => {
                self.sandbox_read_only.retain(|item| *item != path);
                self.save();
            }
            SettingsMessage::Program(text) => dialog.program = text,
            SettingsMessage::AddProgram => match crate::opener::FolderProgram::parse(&dialog.program) {
                Ok(program) if !program.installed() => dialog.error = Some(format!("{} is not found.", program.command.program)),
                Ok(program) => {
                    dialog.program.clear();
                    // A program of the same name is replaced, so its command can be changed.
                    match self.folder_programs.iter_mut().find(|item| item.name == program.name) {
                        Some(item) => *item = program,
                        None => self.folder_programs.push(program),
                    }
                    self.save();
                }
                Err(error) => dialog.error = Some(error),
            },
            SettingsMessage::RemoveProgram(index) => {
                if index < self.folder_programs.len() {
                    self.folder_programs.remove(index);
                    self.save();
                }
            }
            SettingsMessage::OwnFrame(on) => {
                let changed = on != self.own_frame();
                self.own_frame = Some(on);
                self.window.pressed = false;
                self.save();
                if changed {
                    let toggle = iced::window::latest().and_then(iced::window::toggle_decorations);
                    return Task::batch([toggle, Self::check_maximized()]);
                }
            }
            SettingsMessage::ClaudeUsage(on) => {
                let failures = self.install_usage(on);
                if let Some(dialog) = &mut self.settings {
                    dialog.error = (!failures.is_empty()).then(|| failures.join(" "));
                }
                self.claude_usage = on;
                self.watch_usage(on);
                self.save();
            }
        }
        Task::none()
    }
}

#[cfg(test)]
#[cfg(not(windows))]
mod tests {
    use super::*;

    fn settings() -> [PathBuf; 1] {
        [home().expect("home").join(".config").join("rustyshell")]
    }

    #[test]
    fn the_home_and_relative_paths_are_refused() {
        let home = home().expect("home");
        assert!(readable_path(&home.display().to_string(), &[], &settings()).is_err());
        assert!(readable_path("/", &[], &settings()).is_err(), "the root holds the home");
        assert!(readable_path("usr", &[], &settings()).is_err());
        assert!(readable_path("/no/such/folder", &[], &settings()).is_err());
    }

    #[test]
    fn a_system_folder_is_accepted_once() {
        let path = readable_path("/usr", &[], &settings()).expect("folder");
        assert!(readable_path("/usr", &[path], &settings()).is_err());
    }

    #[test]
    fn the_settings_folder_is_refused() {
        let settings = std::env::temp_dir();
        assert!(readable_path(&settings.display().to_string(), &[], std::slice::from_ref(&settings)).is_err());
    }
}
