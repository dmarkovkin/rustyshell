//! The monospace font on Windows.

use iced::advanced::graphics::text::font_system;

/// The first of these that is installed is used; the last ones come with every Windows.
const MONOSPACE: [&str; 4] = ["Cascadia Mono", "Cascadia Code", "Consolas", "Courier New"];

/// Names the font for terminals and file contents. The text library asks for one that Windows
/// does not have, and then looks for a font for every word anew.
pub fn choose_monospace() {
    let Ok(mut system) = font_system().write() else { return };
    let fonts = system.raw().db_mut();
    let installed = |name: &str| fonts.faces().any(|face| face.families.iter().any(|(family, _)| family == name));
    if let Some(name) = MONOSPACE.into_iter().find(|name| installed(name)) {
        fonts.set_monospace_family(name);
    }
}
