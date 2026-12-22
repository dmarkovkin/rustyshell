//! Turns frames into pixels on a whole-pixel grid.
//!
//! A terminal repaints most of its screen at once, so the work must not depend on color or
//! position. Glyphs are rasterized once into color-free masks, and each screen row becomes an
//! image keyed by its content: an unchanged or scrolled row costs nothing.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use alacritty_terminal::vte::ansi::{CursorShape, Rgb};
use iced::advanced::graphics::text::cosmic_text::{self, Buffer, CacheKeyFlags, FontSystem, Metrics, PhysicalGlyph, SwashCache, SwashContent, fontdb};
use iced::advanced::graphics::text::{font_system, to_attributes};
use iced::advanced::image::{self, FilterMethod, Handle, Image};
use iced::{Font, Point, Radians, Rectangle, Renderer, font};
use unicode_width::UnicodeWidthChar;

use super::frame::{Cursor, Frame, Span, Style, TextRun};
use super::palette::BACKGROUND;

const DIM_ALPHA: u32 = 178;
const UNDERLINE_AT: f32 = 0.92;
const STRIKEOUT_AT: f32 = 0.5;
const LAYOUT_WIDTH: f32 = 10_000.0;
/// Glyph bitmaps kept at once.
const MAX_GLYPHS: usize = 8192;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    character: char,
    bold: bool,
    italic: bool,
}

enum Coverage {
    Mask(Vec<u8>),
    /// RGBA, for color emoji.
    Color(Vec<u8>),
}

/// One bitmap of a glyph, placed relative to the top left corner of its cell.
struct Layer {
    x: i32,
    y: i32,
    width: usize,
    height: usize,
    coverage: Coverage,
}

/// A row of pixels being drawn.
struct Canvas {
    pixels: Vec<u8>,
    width: usize,
    height: usize,
}

fn blend(target: &mut [u8], color: [u8; 3], alpha: u32) {
    let inverse = 255 - alpha;
    for (channel, value) in target.iter_mut().zip(color) {
        *channel = ((u32::from(value) * alpha + u32::from(*channel) * inverse + 127) / 255) as u8;
    }
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        let Rgb { r, g, b } = BACKGROUND.rgb();
        let pixels = [r, g, b, 255].repeat(width * height);
        Self { pixels, width, height }
    }

    fn fill(&mut self, x: usize, y: usize, width: usize, height: usize, color: Rgb) {
        let right = (x + width).min(self.width);
        for line in y..(y + height).min(self.height) {
            for pixel in self.pixels[(line * self.width + x) * 4..(line * self.width + right) * 4]
                .as_chunks_mut::<4>()
                .0
            {
                pixel[..3].copy_from_slice(&[color.r, color.g, color.b]);
            }
        }
    }

    /// Blends a glyph's bitmap in. The part inside the row is found once, so the loop over
    /// its pixels tests no bounds of its own.
    fn draw(&mut self, layer: &Layer, left: i32, color: Rgb, opacity: u32) {
        let rgb = [color.r, color.g, color.b];
        let (x, y) = (left + layer.x, layer.y);
        let inside = |start: i32, length: usize, limit: usize| {
            let first = (-start).max(0) as usize;
            let last = (limit as i64 - i64::from(start)).clamp(0, length as i64) as usize;
            first..last.max(first)
        };
        let (columns, rows) = (inside(x, layer.width, self.width), inside(y, layer.height, self.height));
        if columns.is_empty() {
            return;
        }
        for row in rows {
            let line = (y + row as i32) as usize * self.width;
            let start = (line + (x + columns.start as i32) as usize) * 4;
            let targets = self.pixels[start..start + columns.len() * 4].as_chunks_mut::<4>().0.iter_mut();
            let source = row * layer.width + columns.start;
            match &layer.coverage {
                Coverage::Mask(mask) => {
                    for (target, &coverage) in targets.zip(&mask[source..source + columns.len()]) {
                        let alpha = u32::from(coverage) * opacity / 255;
                        if alpha > 0 {
                            blend(&mut target[..3], rgb, alpha);
                        }
                    }
                }
                Coverage::Color(pixels) => {
                    for (target, pixel) in targets.zip(pixels[source * 4..(source + columns.len()) * 4].as_chunks::<4>().0) {
                        blend(&mut target[..3], [pixel[0], pixel[1], pixel[2]], u32::from(pixel[3]) * opacity / 255);
                    }
                }
            }
        }
    }
}

/// The parts of a frame that belong to one screen row.
struct Row<'a> {
    backgrounds: &'a [Span],
    underlines: &'a [Span],
    strikeouts: &'a [Span],
    runs: &'a [TextRun],
    cursor: Option<&'a Cursor>,
}

fn in_row<T>(items: &[T], row: usize, row_of: impl Fn(&T) -> usize) -> &[T] {
    let start = items.partition_point(|item| row_of(item) < row);
    let end = items.partition_point(|item| row_of(item) <= row);
    &items[start..end]
}

fn hash_color(color: Rgb, hasher: &mut DefaultHasher) {
    (color.r, color.g, color.b).hash(hasher);
}

fn hash_spans(spans: &[Span], hasher: &mut DefaultHasher) {
    spans.len().hash(hasher);
    for span in spans {
        (span.column, span.cells).hash(hasher);
        hash_color(span.color, hasher);
    }
}

fn hash_style(style: Style, hasher: &mut DefaultHasher) {
    hash_color(style.color, hasher);
    (style.bold, style.italic, style.dim).hash(hasher);
}

impl<'a> Row<'a> {
    fn of(frame: &'a Frame, row: usize) -> Self {
        Self {
            backgrounds: in_row(&frame.backgrounds, row, |span| span.row),
            underlines: in_row(&frame.underlines, row, |span| span.row),
            strikeouts: in_row(&frame.strikeouts, row, |span| span.row),
            runs: in_row(&frame.runs, row, |run| run.row),
            cursor: frame.cursor.as_ref().filter(|cursor| cursor.row == row),
        }
    }

    fn content_hash(&self, columns: usize) -> u64 {
        let mut hasher = DefaultHasher::new();
        columns.hash(&mut hasher);
        hash_color(BACKGROUND.rgb(), &mut hasher);
        hash_spans(self.backgrounds, &mut hasher);
        hash_spans(self.underlines, &mut hasher);
        hash_spans(self.strikeouts, &mut hasher);
        for run in self.runs {
            (run.column, run.wide, &run.text).hash(&mut hasher);
            hash_style(run.style, &mut hasher);
        }
        if let Some(cursor) = self.cursor {
            (cursor.column, cursor.shape as u8).hash(&mut hasher);
            hash_color(cursor.color, &mut hasher);
        }
        hasher.finish()
    }
}

/// The face the terminal's font has for plain text, and where its text stands in a row. All
/// text stands there, also when another font has to help out with a character.
#[derive(Clone, Copy)]
struct OwnFace {
    id: fontdb::ID,
    baseline: i32,
}

fn same_family(system: &FontSystem, one: fontdb::ID, other: fontdb::ID) -> bool {
    let (Some(one), Some(other)) = (system.db().face(one), system.db().face(other)) else { return one == other };
    one.families.iter().any(|(name, _)| other.families.iter().any(|(family, _)| family == name))
}

/// Whether the font draws any weight itself, so its bold needs no face of its own.
fn has_every_weight(system: &mut FontSystem, id: fontdb::ID) -> bool {
    let font = system.get_font(id, fontdb::Weight::NORMAL);
    font.is_some_and(|font| font.as_swash().variations().find_by_tag(u32::from_be_bytes(*b"wght")).is_some())
}

pub struct Rasterizer {
    font: Font,
    /// Font size in physical pixels.
    size: f32,
    cell_width: usize,
    cell_height: usize,
    swash: SwashCache,
    own: Option<OwnFace>,
    glyphs: HashMap<GlyphKey, Vec<Layer>>,
    rows: HashMap<u64, Handle>,
    used: HashMap<u64, Handle>,
}

impl Rasterizer {
    pub fn new(font: Font, size: f32, cell_width: usize, cell_height: usize) -> Self {
        Self {
            font,
            size,
            cell_width,
            cell_height,
            swash: SwashCache::new(),
            own: None,
            glyphs: HashMap::new(),
            rows: HashMap::new(),
            used: HashMap::new(),
        }
    }

    /// The glyphs of a text in the terminal's font, and the height of its baseline.
    fn lay_out(&self, system: &mut FontSystem, text: &str, bold: bool, italic: bool) -> (f32, Vec<PhysicalGlyph>) {
        let weight = if bold { font::Weight::Bold } else { font::Weight::Normal };
        let style = if italic { font::Style::Italic } else { font::Style::Normal };
        let attributes = to_attributes(Font { weight, style, ..self.font });
        let mut buffer = Buffer::new(system, Metrics::new(self.size, self.cell_height as f32));
        buffer.set_size(system, Some(LAYOUT_WIDTH), Some(self.cell_height as f32 * 2.0));
        buffer.set_text(system, text, &attributes, cosmic_text::Shaping::Advanced, None);
        let line = buffer.layout_runs().next();
        line.map_or((0.0, Vec::new()), |run| (run.line_y, run.glyphs.iter().map(|glyph| glyph.physical((0.0, 0.0), 1.0)).collect()))
    }

    fn own_face(&mut self, system: &mut FontSystem) -> Option<OwnFace> {
        if self.own.is_none() {
            let (baseline, glyphs) = self.lay_out(system, "M", false, false);
            self.own = glyphs.first().map(|glyph| OwnFace { id: glyph.cache_key.font_id, baseline: baseline.round() as i32 });
        }
        self.own
    }

    fn rasterize(&mut self, key: GlyphKey) -> Vec<Layer> {
        let mut system = font_system().write().expect("font system lock");
        let system = system.raw();
        let Some(own) = self.own_face(system) else { return Vec::new() };
        let text = key.character.to_string();
        let (_, mut glyphs) = self.lay_out(system, &text, key.bold, key.italic);

        // A family without a bold or an italic face would have those words in another font, or
        // plain. Its plain glyphs are made bold or slanted instead.
        let foreign = |system: &FontSystem, glyphs: &[PhysicalGlyph]| glyphs.iter().any(|glyph| !same_family(system, glyph.cache_key.font_id, own.id));
        if foreign(system, &glyphs) {
            let (_, plain) = self.lay_out(system, &text, false, false);
            if !foreign(system, &plain) {
                glyphs = plain;
            }
        }
        let mut twice = false;
        if !foreign(system, &glyphs) {
            for glyph in &mut glyphs {
                let id = glyph.cache_key.font_id;
                let Some((weight, style)) = system.db().face(id).map(|face| (face.weight, face.style)) else { continue };
                if key.bold && weight < fontdb::Weight::SEMIBOLD {
                    glyph.cache_key.font_weight = fontdb::Weight::BOLD;
                    twice |= !has_every_weight(system, id);
                }
                if key.italic && style == fontdb::Style::Normal {
                    glyph.cache_key.flags |= CacheKeyFlags::FAKE_ITALIC;
                }
            }
        }

        let mut layers = Vec::new();
        for glyph in glyphs {
            let Some(image) = self.swash.get_image_uncached(system, glyph.cache_key) else { continue };
            let coverage = match image.content {
                SwashContent::Mask => Coverage::Mask(image.data),
                SwashContent::Color => Coverage::Color(image.data),
                SwashContent::SubpixelMask => continue,
            };
            let layer = Layer {
                x: glyph.x + image.placement.left,
                y: glyph.y + own.baseline - image.placement.top,
                width: image.placement.width as usize,
                height: image.placement.height as usize,
                coverage,
            };
            if twice && let Coverage::Mask(mask) = &layer.coverage {
                layers.push(Layer { x: layer.x + 1, coverage: Coverage::Mask(mask.clone()), ..layer });
            }
            layers.push(layer);
        }
        layers
    }

    fn draw_character(&mut self, canvas: &mut Canvas, character: char, column: usize, style: Style) {
        let key = GlyphKey { character, bold: style.bold, italic: style.italic };
        if !self.glyphs.contains_key(&key) {
            // Output can name every character there is; past any real text's variety the
            // bitmaps start over rather than grow without end.
            if self.glyphs.len() >= MAX_GLYPHS {
                self.glyphs.clear();
            }
            let layers = self.rasterize(key);
            self.glyphs.insert(key, layers);
        }
        let opacity = if style.dim { DIM_ALPHA } else { 255 };
        let left = (column * self.cell_width) as i32;
        for layer in &self.glyphs[&key] {
            canvas.draw(layer, left, style.color, opacity);
        }
    }

    fn draw_run(&mut self, canvas: &mut Canvas, run: &TextRun) {
        let mut column = run.column;
        let mut previous = column;
        for character in run.text.chars() {
            // Combining marks share the cell of the character before them.
            if character.width() == Some(0) {
                self.draw_character(canvas, character, previous, run.style);
                continue;
            }
            if character != ' ' {
                self.draw_character(canvas, character, column, run.style);
            }
            previous = column;
            column += if run.wide { 2 } else { 1 };
        }
    }

    fn draw_lines(&self, canvas: &mut Canvas, spans: &[Span], at: f32) {
        let y = (self.cell_height as f32 * at) as usize;
        for span in spans {
            let x = span.column * self.cell_width;
            canvas.fill(x, y, span.cells * self.cell_width, 1, span.color);
        }
    }

    fn draw_cursor(&self, canvas: &mut Canvas, cursor: &Cursor) {
        let (x, width, height) = (cursor.column * self.cell_width, self.cell_width, self.cell_height);
        match cursor.shape {
            CursorShape::Beam => canvas.fill(x, 0, 2, height, cursor.color),
            CursorShape::Underline => canvas.fill(x, height - 2, width, 2, cursor.color),
            CursorShape::HollowBlock => {
                canvas.fill(x, 0, width, 1, cursor.color);
                canvas.fill(x, height - 1, width, 1, cursor.color);
                canvas.fill(x, 0, 1, height, cursor.color);
                canvas.fill(x + width - 1, 0, 1, height, cursor.color);
            }
            // The frame paints a block cursor as the cell's background.
            CursorShape::Block | CursorShape::Hidden => {}
        }
    }

    fn render(&mut self, row: &Row<'_>, columns: usize) -> Vec<u8> {
        let mut canvas = Canvas::new(columns * self.cell_width, self.cell_height);
        for span in row.backgrounds {
            let (x, width) = (span.column * self.cell_width, span.cells * self.cell_width);
            canvas.fill(x, 0, width, self.cell_height, span.color);
        }
        if let Some(cursor) = row.cursor {
            self.draw_cursor(&mut canvas, cursor);
        }
        self.draw_lines(&mut canvas, row.underlines, UNDERLINE_AT);
        self.draw_lines(&mut canvas, row.strikeouts, STRIKEOUT_AT);
        for run in row.runs {
            self.draw_run(&mut canvas, run);
        }
        canvas.pixels
    }

    /// The image of a screen row, reusing it when the same content was shown before.
    pub fn row(&mut self, frame: &Frame, row: usize, columns: usize) -> Handle {
        let content = Row::of(frame, row);
        let hash = content.content_hash(columns);
        if let Some(handle) = self.used.get(&hash) {
            return handle.clone();
        }
        let handle = self.rows.remove(&hash).unwrap_or_else(|| {
            let pixels = self.render(&content, columns);
            Handle::from_rgba((columns * self.cell_width) as u32, self.cell_height as u32, pixels)
        });
        self.used.insert(hash, handle.clone());
        handle
    }

    /// Forgets rows the finished frame did not show.
    pub fn finish_frame(&mut self) {
        self.rows = std::mem::take(&mut self.used);
    }
}

/// Puts `lines` rows of a frame on screen, cut to `clip`. Until the grid follows a resize, its
/// rows may be wider than the widget and must not cover the pane beside it. The renderer ignores
/// an image's own clip, so a layer does the cutting.
#[allow(clippy::too_many_arguments)]
pub fn draw_rows(
    renderer: &mut Renderer,
    raster: &mut Rasterizer,
    frame: &Frame,
    origin: Point,
    columns: usize,
    lines: usize,
    scale: f32,
    clip: Rectangle,
) {
    iced::advanced::Renderer::with_layer(renderer, clip, |renderer| place_rows(renderer, raster, frame, origin, columns, lines, scale));
}

/// Draws an image pixel for pixel.
pub fn place_image(renderer: &mut Renderer, handle: Handle, bounds: Rectangle) {
    let image = Image { handle, filter_method: FilterMethod::Nearest, rotation: Radians(0.0), border_radius: 0.0.into(), opacity: 1.0, snap: true };
    image::Renderer::draw_image(renderer, image, bounds, bounds);
}

/// Puts `lines` rows of a frame on screen, uncut. Each layer costs the renderer a pass over
/// the window, so a caller whose rows fit where they are drawn needs none.
pub fn place_rows(renderer: &mut Renderer, raster: &mut Rasterizer, frame: &Frame, origin: Point, columns: usize, lines: usize, scale: f32) {
    let width = (columns * raster.cell_width) as f32 / scale;
    let height = raster.cell_height as f32 / scale;
    for row in 0..lines {
        let bounds = Rectangle { x: origin.x, y: origin.y + row as f32 * height, width, height };
        place_image(renderer, raster.row(frame, row, columns), bounds);
    }
    raster.finish_frame();
}

/// An image of one color, such as the margin around the rows.
pub fn plain_image(width: u32, height: u32, color: Rgb) -> Handle {
    let pixels = [color.r, color.g, color.b, 255].repeat(width as usize * height as usize);
    Handle::from_rgba(width, height, pixels)
}

#[cfg(test)]
#[path = "raster_tests.rs"]
mod tests;
