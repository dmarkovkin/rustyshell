//! The settings window.

use super::*;
use crate::app::settings::{Section, SettingsMessage};
use crate::look::Theme;
use crate::app::sidebar::SETTINGS;
use crate::shells::ShellCommand;

fn send(app: &mut App, message: SettingsMessage) {
    let _ = app.update(Message::Settings(message));
}

#[test]
fn the_sidebar_opens_the_settings() {
    let mut app = app("cat");
    apply(&mut app, |ui| {
        ui.click(tool_id(SETTINGS)).expect("settings button");
    });
    assert!(app.settings.is_some());
    assert!(!app.keyboard_is_free());
    assert!(ui(&app).find(crate::app::settings_view::VERSION).is_ok());
    assert!(ui(&app).find("Match system").is_ok());
    apply(&mut app, |ui| {
        ui.click("Shell").expect("the section");
    });
    assert!(ui(&app).find("System default").is_ok());
}

#[test]
fn new_tabs_start_with_the_chosen_shell_and_it_is_saved() {
    let mut app = app("cat");
    send(&mut app, SettingsMessage::Open);
    let shell = ShellCommand { program: crate::git::script_shell(), args: vec!["-c".to_owned(), "echo chosen-shell; cat".to_owned()] };
    send(&mut app, SettingsMessage::Shell(Some(shell.clone())));
    assert_eq!(app.store.load().shell.as_ref(), Some(&shell));
    let _ = app.update(Message::Escape);
    let _ = app.update(Message::NewTab);
    wait_for(&app, "chosen-shell");
    send(&mut app, SettingsMessage::Open);
    send(&mut app, SettingsMessage::Shell(None));
    assert_eq!(app.store.load().shell, None);
}

#[test]
fn a_typed_shell_must_exist() {
    let mut app = app("cat");
    send(&mut app, SettingsMessage::Open);
    send(&mut app, SettingsMessage::Custom("no-such-shell-anywhere -l".to_owned()));
    send(&mut app, SettingsMessage::UseCustom);
    assert!(app.settings.as_ref().and_then(|dialog| dialog.error.as_ref()).is_some());
    assert_eq!(app.shell, None);
    send(&mut app, SettingsMessage::Custom(format!("\"{}\" -i", crate::git::script_shell())));
    send(&mut app, SettingsMessage::UseCustom);
    assert_eq!(app.shell.as_ref().map(|shell| shell.args.clone()), Some(vec!["-i".to_owned()]));
}

#[test]
fn the_font_and_its_size_are_saved() {
    let mut app = app("cat");
    send(&mut app, SettingsMessage::Open);
    send(&mut app, SettingsMessage::Font(Some("DejaVu Sans Mono".to_owned())));
    send(&mut app, SettingsMessage::FontSize(99.0));
    let saved = app.store.load();
    assert_eq!(saved.font_family.as_deref(), Some("DejaVu Sans Mono"));
    assert_eq!(saved.font_size, 32.0, "the size stays in range");
    let _ = ui(&app);
}

#[cfg(target_os = "linux")]
#[test]
fn sandboxes_get_listed_folders_but_never_the_home() {
    let mut app = app("cat");
    send(&mut app, SettingsMessage::Open);
    send(&mut app, SettingsMessage::Path("~/".to_owned()));
    send(&mut app, SettingsMessage::AddPath);
    assert!(app.sandbox_read_only.is_empty());
    send(&mut app, SettingsMessage::Path("/usr".to_owned()));
    send(&mut app, SettingsMessage::AddPath);
    assert_eq!(app.store.load().sandbox_read_only, [std::path::PathBuf::from("/usr")]);
    send(&mut app, SettingsMessage::Show(Section::Sandboxes));
    assert!(ui(&app).find("/usr").is_ok());
    send(&mut app, SettingsMessage::RemovePath(std::path::PathBuf::from("/usr")));
    assert!(app.store.load().sandbox_read_only.is_empty());
}

#[cfg(windows)]
#[test]
fn a_tab_can_start_in_cmd() {
    let mut app = app("cat");
    send(&mut app, SettingsMessage::Open);
    let cmd = ShellCommand { program: "cmd.exe".to_owned(), args: vec!["/k".to_owned(), "echo cmd-ready".to_owned()] };
    send(&mut app, SettingsMessage::Shell(Some(cmd)));
    let _ = app.update(Message::Escape);
    let _ = app.update(Message::NewTab);
    wait_for(&app, "cmd-ready");
    assert_eq!(app.active_tabs().expect("tabs").active().shell, "cmd");
}

#[test]
fn the_color_scheme_is_saved() {
    use crate::terminal::palette::ColorScheme;
    let mut app = app("cat");
    send(&mut app, SettingsMessage::Open);
    assert!(ui(&app).find("Tango").is_ok());
    send(&mut app, SettingsMessage::Colors(ColorScheme::Tango));
    assert_eq!(app.store.load().colors, ColorScheme::Tango);
}

#[test]
fn a_theme_is_chosen_by_its_picture_and_saved() {
    let mut app = app("cat");
    send(&mut app, SettingsMessage::Open);
    let dark = app.style(&app.theme()).background_color;
    apply(&mut app, |ui| {
        ui.click("Light").expect("the theme");
    });
    assert_eq!(app.store.load().theme, Theme::Light);
    assert_ne!(app.style(&app.theme()).background_color, dark);
}

#[test]
fn the_desktop_is_followed_only_when_asked_to() {
    let mut app = app("cat");
    app.theme = Theme::System;
    let _ = app.update(Message::DesktopLight(true));
    let light = app.style(&app.theme()).background_color;
    let _ = app.update(Message::DesktopLight(false));
    assert_ne!(app.style(&app.theme()).background_color, light);
}

#[test]
fn every_section_is_drawn_in_every_theme() {
    let mut app = app("cat");
    send(&mut app, SettingsMessage::Open);
    for theme in Theme::ALL {
        app.theme = theme;
        for section in Section::shown() {
            send(&mut app, SettingsMessage::Show(section));
            let _ = ui(&app);
        }
    }
}
