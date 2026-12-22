use alacritty_terminal::vte::ansi::{CursorShape, Rgb};
use iced::Font;
use iced::advanced::image::Handle;

use super::{BACKGROUND, Canvas, Rasterizer, Row, blend};
use crate::terminal::frame::{Cursor, Frame, Style, TextRun};

const WHITE: Rgb = Rgb { r: 255, g: 255, b: 255 };
const RED: Rgb = Rgb { r: 255, g: 0, b: 0 };
const COLUMNS: usize = 10;

fn style(color: Rgb) -> Style {
    Style { color, bold: false, italic: false, dim: false }
}

fn frame(text: &str, color: Rgb) -> Frame {
    let run = TextRun {
        row: 0,
        column: 0,
        cells: text.chars().count(),
        wide: false,
        text: text.to_owned(),
        style: style(color),
    };
    Frame { runs: vec![run], ..Frame::default() }
}

fn rasterizer() -> Rasterizer {
    Rasterizer::new(Font::MONOSPACE, 14.0, 8, 18)
}

fn pixels(frame: &Frame) -> Vec<u8> {
    rasterizer().render(&Row::of(frame, 0), COLUMNS)
}

fn differs_from_background(pixels: &[u8]) -> bool {
    pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[..3] != [BACKGROUND.rgb().r, BACKGROUND.rgb().g, BACKGROUND.rgb().b])
}

fn id(handle: &Handle) -> iced::advanced::image::Id {
    handle.id()
}

#[test]
fn blending_mixes_by_alpha() {
    let mut target = [0, 100, 200];
    blend(&mut target, [255, 255, 255], 255);
    assert_eq!(target, [255, 255, 255]);
    let mut target = [100, 100, 100];
    blend(&mut target, [200, 200, 200], 0);
    assert_eq!(target, [100, 100, 100]);
}

#[test]
fn fills_stay_inside_the_canvas() {
    let mut canvas = Canvas::new(4, 2);
    canvas.fill(2, 1, 100, 100, WHITE);
    assert_eq!(canvas.pixels[(4 + 3) * 4], 255);
    assert_eq!(canvas.pixels[0], BACKGROUND.rgb().r);
}

#[test]
fn text_reaches_the_pixels() {
    assert!(differs_from_background(&pixels(&frame("Я", WHITE))));
    assert!(!differs_from_background(&pixels(&Frame::default())));
}

#[test]
fn glyphs_are_rasterized_once_for_all_colors() {
    let mut raster = rasterizer();
    raster.row(&frame("aaa", WHITE), 0, COLUMNS);
    raster.row(&frame("aaa", RED), 0, COLUMNS);
    assert_eq!(raster.glyphs.len(), 1);
}

#[test]
fn the_same_content_reuses_its_image() {
    let mut raster = rasterizer();
    let first = raster.row(&frame("abc", WHITE), 0, COLUMNS);
    raster.finish_frame();
    let second = raster.row(&frame("abc", WHITE), 0, COLUMNS);
    assert_eq!(id(&first), id(&second));
}

#[test]
fn identical_rows_share_one_image_within_a_frame() {
    let mut raster = rasterizer();
    let shown = frame("abc", WHITE);
    let moved = Frame { runs: vec![TextRun { row: 1, ..shown.runs[0].clone() }], ..Frame::default() };
    let first = raster.row(&shown, 0, COLUMNS);
    let second = raster.row(&moved, 1, COLUMNS);
    assert_eq!(id(&first), id(&second));
}

#[test]
fn a_color_change_makes_a_new_image() {
    let mut raster = rasterizer();
    let first = raster.row(&frame("abc", WHITE), 0, COLUMNS);
    let second = raster.row(&frame("abc", RED), 0, COLUMNS);
    assert_ne!(id(&first), id(&second));
}

#[test]
fn a_moved_cursor_makes_a_new_image() {
    let mut raster = rasterizer();
    let mut shown = frame("abc", WHITE);
    let first = raster.row(&shown, 0, COLUMNS);
    shown.cursor = Some(Cursor { row: 0, column: 1, shape: CursorShape::Beam, color: WHITE });
    let second = raster.row(&shown, 0, COLUMNS);
    assert_ne!(id(&first), id(&second));
}

#[test]
fn rows_not_shown_are_forgotten() {
    let mut raster = rasterizer();
    raster.row(&frame("old", WHITE), 0, COLUMNS);
    raster.finish_frame();
    raster.row(&frame("new", WHITE), 0, COLUMNS);
    raster.finish_frame();
    assert_eq!(raster.rows.len(), 1);
}

#[test]
fn a_combining_mark_stays_in_its_cell() {
    let mut raster = rasterizer();
    raster.draw_run(
        &mut Canvas::new(COLUMNS * 8, 18),
        &TextRun {
            row: 0,
            column: 0,
            cells: 2,
            wide: false,
            text: "e\u{301}x".to_owned(),
            style: style(WHITE),
        },
    );
    assert_eq!(raster.glyphs.len(), 3);
}

/// The rows of pixels a text reaches, from the top one to the bottom one.
fn reach(text: &str, bold: bool, italic: bool) -> (usize, usize) {
    let mut shown = frame(text, WHITE);
    shown.runs[0].style = Style { bold, italic, ..shown.runs[0].style };
    let pixels = pixels(&shown);
    let inked: Vec<usize> = pixels.chunks(COLUMNS * 8 * 4).enumerate().filter(|(_, line)| differs_from_background(line)).map(|(row, _)| row).collect();
    (inked[0], inked[inked.len() - 1])
}

#[test]
fn bold_and_italic_words_stand_on_the_line_of_the_others() {
    #[cfg(windows)]
    crate::fonts::choose_monospace();
    for text in ["ннн", "nnn", "НHН"] {
        let (_, plain) = reach(text, false, false);
        for (bold, italic) in [(true, false), (false, true), (true, true)] {
            assert_eq!(reach(text, bold, italic).1, plain, "{text}, bold: {bold}, italic: {italic}");
        }
    }
}

#[test]
fn bold_and_italic_look_different() {
    let plain = pixels(&frame("нN", WHITE));
    for (bold, italic) in [(true, false), (false, true)] {
        let mut shown = frame("нN", WHITE);
        shown.runs[0].style = Style { bold, italic, ..shown.runs[0].style };
        assert_ne!(pixels(&shown), plain, "bold: {bold}, italic: {italic}");
    }
}
