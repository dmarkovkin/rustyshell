//! Puts the rasterized rows and the overlays on screen.

use alacritty_terminal::grid::Dimensions;
use iced::advanced::Renderer as _;
use iced::advanced::renderer::Quad;
use iced::advanced::text::{self, LineHeight, Shaping, Wrapping};
use iced::alignment::Vertical;
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size};

use super::{State, grid_origin};
use crate::terminal::{Terminal, palette};
use crate::terminal::frame::Frame;
use crate::terminal::palette::ColorScheme;
use crate::terminal::raster::{draw_rows, place_image, place_rows, plain_image};

const BACKGROUND: Color = Color::from_rgb8(palette::BACKGROUND.r, palette::BACKGROUND.g, palette::BACKGROUND.b);
const SCROLLBAR: Color = Color::from_rgb8(0x58, 0x5b, 0x70);
const LINK: Color = Color::from_rgb8(0x89, 0xb4, 0xfa);
const LINK_PANEL: Color = Color::from_rgb8(0x31, 0x32, 0x44);
const SCROLLBAR_WIDTH: f32 = 3.0;
const MIN_THUMB: f32 = 16.0;
const MAX_LINK_LABEL: usize = 120;
const LABEL_LAYOUT_WIDTH: f32 = 100_000.0;

fn fill(renderer: &mut Renderer, bounds: Rectangle, color: Color) {
    renderer.fill_quad(Quad { bounds, ..Quad::default() }, color);
}

/// How far the margin reaches under the rows, so no gap opens where the two are rounded to
/// whole pixels differently.
const UNDER: f32 = 2.0;

impl State {
    /// A strip of the background, drawn as an image. The renderer redraws a filled shape that
    /// touches a changed area in full and with smoothed edges, which for the margin around
    /// rows that change with every frame cost more than the rows; an image is just copied.
    fn fill_strip(&self, renderer: &mut Renderer, strip: Rectangle) {
        let pixels = |length: f32| (length * self.scale).ceil().max(0.0) as u32;
        let (width, height) = (pixels(strip.width), pixels(strip.height));
        if width == 0 || height == 0 {
            return;
        }
        let mut strips = self.strips.borrow_mut();
        // A few sizes while the window keeps its own; a resize brings new ones.
        if strips.len() > 16 {
            strips.clear();
        }
        let handle = strips.entry((width, height)).or_insert_with(|| plain_image(width, height, palette::BACKGROUND)).clone();
        let bounds = Rectangle { width: width as f32 / self.scale, height: height as f32 / self.scale, ..strip };
        place_image(renderer, handle, bounds);
    }

    /// Fills what the rows leave free: the padding, and what is left of a cell at the right and
    /// at the bottom. Nothing lies under the rows themselves, which cover their place.
    fn fill_margin(&self, renderer: &mut Renderer, bounds: Rectangle, origin: Point, columns: usize, lines: usize) {
        let (right, bottom) = (bounds.x + bounds.width, bounds.y + bounds.height);
        let grid_right = (origin.x + columns as f32 * self.cell.width - UNDER).min(right);
        let grid_bottom = (origin.y + lines as f32 * self.cell.height - UNDER).min(bottom);
        let strips = [
            Rectangle { x: bounds.x, y: bounds.y, width: bounds.width, height: origin.y - bounds.y + UNDER },
            Rectangle { x: bounds.x, y: bounds.y, width: origin.x - bounds.x + UNDER, height: bounds.height },
            Rectangle { x: grid_right, y: bounds.y, width: right - grid_right, height: bounds.height },
            Rectangle { x: bounds.x, y: grid_bottom, width: bounds.width, height: bottom - grid_bottom },
        ];
        for strip in strips {
            self.fill_strip(renderer, strip);
        }
    }

    pub(super) fn paint(&self, terminal: &Terminal, renderer: &mut Renderer, bounds: Rectangle, palette: ColorScheme) {
        let origin = grid_origin(bounds);
        let size = terminal.size();
        let (columns, lines) = (usize::from(size.columns), usize::from(size.lines));

        // Copy the visible cells out so output is not blocked while drawing.
        let (frame, offset, history) = terminal.with_term(|term| {
            let grid = term.grid();
            let scroll = (grid.display_offset(), grid.history_size());
            (Frame::build(term.renderable_content(), palette), scroll.0, scroll.1)
        });

        let mut raster = self.raster.borrow_mut();
        let Some(raster) = raster.as_mut() else { return fill(renderer, bounds, BACKGROUND) };
        // Until the grid follows a resize, its rows may reach past the widget and must not cover
        // the pane beside it. The renderer ignores an image's own clip, so a layer does the
        // cutting then, and only then.
        let fits = origin.x + columns as f32 * self.cell.width <= bounds.x + bounds.width + 0.5
            && origin.y + lines as f32 * self.cell.height <= bounds.y + bounds.height + 0.5;
        if fits {
            self.fill_margin(renderer, bounds, origin, columns, lines);
            place_rows(renderer, raster, &frame, origin, columns, lines, self.scale);
        } else {
            fill(renderer, bounds, BACKGROUND);
            draw_rows(renderer, raster, &frame, origin, columns, lines, self.scale, bounds);
        }

        // A layer of its own keeps the overlays above the row images, when there are any.
        if self.link.is_some() || offset > 0 {
            renderer.with_layer(bounds, |renderer| {
                self.draw_link(renderer, origin, offset, bounds);
                if offset > 0 {
                    draw_scrollbar(renderer, bounds, offset, history, lines);
                }
            });
        }
    }

    /// Underlines the hovered link and shows where it really leads.
    fn draw_link(&self, renderer: &mut Renderer, origin: Point, offset: usize, bounds: Rectangle) {
        let Some(link) = &self.link else { return };
        for segment in &link.segments {
            let Ok(row) = usize::try_from(segment.line.0 + offset as i32) else { continue };
            let cells = segment.end - segment.start;
            let mut area = self.cell_bounds(origin, row, segment.start, cells);
            area.y += self.cell.height * 0.92;
            area.height = 1.0;
            fill(renderer, area, LINK);
        }

        let label: String =
            link.uri.chars().filter(|c| !c.is_control()).take(MAX_LINK_LABEL).collect();
        let width = (label.chars().count() as f32 + 1.0) * self.cell.width;
        let panel = Rectangle {
            x: bounds.x,
            y: bounds.y + bounds.height - self.cell.height,
            width: width.min(bounds.width),
            height: self.cell.height,
        };
        fill(renderer, panel, LINK_PANEL);
        let area = Rectangle { x: panel.x + self.cell.width / 2.0, ..panel };
        text::Renderer::fill_text(
            renderer,
            text::Text {
                content: label,
                // Cached text always wraps, and this width keeps the label on one line.
                bounds: Size::new(LABEL_LAYOUT_WIDTH, self.cell.height),
                size: Pixels(self.font_size),
                line_height: LineHeight::Absolute(Pixels(self.cell.height)),
                font: self.font,
                align_x: text::Alignment::Left,
                align_y: Vertical::Top,
                shaping: Shaping::Auto,
                wrapping: Wrapping::None,
            },
            area.position(),
            LINK,
            area,
        );
    }
}

/// A thin thumb, shown only while looking at history.
fn draw_scrollbar(renderer: &mut Renderer, bounds: Rectangle, offset: usize, history: usize, lines: usize) {
    let total = (history + lines) as f32;
    let height = (bounds.height * lines as f32 / total).max(MIN_THUMB);
    let position = 1.0 - offset as f32 / history.max(1) as f32;
    let thumb = Rectangle {
        x: bounds.x + bounds.width - SCROLLBAR_WIDTH,
        y: bounds.y + (bounds.height - height) * position,
        width: SCROLLBAR_WIDTH,
        height,
    };
    fill(renderer, thumb, SCROLLBAR);
}
