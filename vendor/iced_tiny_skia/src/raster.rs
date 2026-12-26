use crate::core::image as raster;
use crate::core::{Rectangle, Size};
use crate::graphics;

use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::collections::hash_map;

#[derive(Debug)]
pub struct Pipeline {
    cache: RefCell<Cache>,
}

impl Pipeline {
    pub fn new() -> Self {
        Self {
            cache: RefCell::new(Cache::default()),
        }
    }

    pub fn load(
        &self,
        handle: &raster::Handle,
    ) -> Result<raster::Allocation, raster::Error> {
        let mut cache = self.cache.borrow_mut();
        let image = cache.allocate(handle)?;

        #[allow(unsafe_code)]
        Ok(unsafe {
            raster::allocate(handle, Size::new(image.width(), image.height()))
        })
    }

    pub fn dimensions(&self, handle: &raster::Handle) -> Option<Size<u32>> {
        let mut cache = self.cache.borrow_mut();
        let image = cache.allocate(handle).ok()?;

        Some(Size::new(image.width(), image.height()))
    }

    pub fn draw(
        &mut self,
        handle: &raster::Handle,
        filter_method: raster::FilterMethod,
        bounds: Rectangle,
        opacity: f32,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        transform: tiny_skia::Transform,
        clip_mask: Option<&tiny_skia::Mask>,
        clip_bounds: Rectangle,
    ) {
        let mut cache = self.cache.borrow_mut();

        let opaque = opacity >= 1.0
            && cache.allocate(handle).is_ok()
            && cache.is_opaque(handle);

        let Ok(image) = cache.allocate(handle) else {
            return;
        };

        if opaque && copy(&image, bounds, pixels, transform, clip_bounds) {
            return;
        }

        let width_scale = bounds.width / image.width() as f32;
        let height_scale = bounds.height / image.height() as f32;

        let transform = transform.pre_scale(width_scale, height_scale);

        let quality = match filter_method {
            raster::FilterMethod::Linear => tiny_skia::FilterQuality::Bilinear,
            raster::FilterMethod::Nearest => tiny_skia::FilterQuality::Nearest,
        };

        pixels.draw_pixmap(
            (bounds.x / width_scale) as i32,
            (bounds.y / height_scale) as i32,
            image,
            &tiny_skia::PixmapPaint {
                quality,
                opacity,
                ..Default::default()
            },
            transform,
            clip_mask,
        );
    }

    pub fn trim_cache(&mut self) {
        self.cache.borrow_mut().trim();
    }
}

/// Copies an opaque image that lands on the pixel grid at its own size, which is what
/// drawing it would do, without the per-pixel work of the raster pipeline. Returns `false`
/// when the image is scaled, turned or off the grid, and must be drawn.
fn copy(
    image: &tiny_skia::PixmapRef<'_>,
    bounds: Rectangle,
    pixels: &mut tiny_skia::PixmapMut<'_>,
    transform: tiny_skia::Transform,
    clip_bounds: Rectangle,
) -> bool {
    const EPSILON: f32 = 0.01;

    if transform.kx != 0.0 || transform.ky != 0.0 {
        return false;
    }

    let (image_width, image_height) = (image.width() as f32, image.height() as f32);

    let scaled_width = bounds.width * transform.sx;
    let scaled_height = bounds.height * transform.sy;

    if (scaled_width - image_width).abs() > EPSILON
        || (scaled_height - image_height).abs() > EPSILON
    {
        return false;
    }

    let x = bounds.x * transform.sx + transform.tx;
    let y = bounds.y * transform.sy + transform.ty;

    if (x - x.round()).abs() > EPSILON || (y - y.round()).abs() > EPSILON {
        return false;
    }

    // The clip mask covers the pixels whose centers lie inside the clip bounds, without the one
    // whose center lies on the edge they start at.
    let first = |start: f32| (start + 0.5).floor() as i64;
    let left = (x.round() as i64).max(first(clip_bounds.x)).max(0);
    let top = (y.round() as i64).max(first(clip_bounds.y)).max(0);
    let right = (x.round() as i64 + image.width() as i64)
        .min(first(clip_bounds.x + clip_bounds.width))
        .min(pixels.width() as i64);
    let bottom = (y.round() as i64 + image.height() as i64)
        .min(first(clip_bounds.y + clip_bounds.height))
        .min(pixels.height() as i64);

    if left >= right || top >= bottom {
        return true;
    }

    let source_x = (left - x.round() as i64) as usize;
    let source_y = (top - y.round() as i64) as usize;
    let length = (right - left) as usize * 4;
    let source_stride = image.width() as usize * 4;
    let target_stride = pixels.width() as usize * 4;
    let source = image.data();
    let target = pixels.data_mut();

    for row in 0..(bottom - top) as usize {
        let from = (source_y + row) * source_stride + source_x * 4;
        let to = (top as usize + row) * target_stride + left as usize * 4;

        target[to..to + length].copy_from_slice(&source[from..from + length]);
    }

    true
}

#[derive(Debug, Default)]
struct Cache {
    entries: FxHashMap<raster::Id, Option<Entry>>,
    hits: FxHashSet<raster::Id>,
}

impl Cache {
    pub fn allocate(
        &mut self,
        handle: &raster::Handle,
    ) -> Result<tiny_skia::PixmapRef<'_>, raster::Error> {
        let id = handle.id();

        if let hash_map::Entry::Vacant(entry) = self.entries.entry(id) {
            let image = match graphics::image::load(handle) {
                Ok(image) => image,
                Err(error) => {
                    let _ = entry.insert(None);

                    return Err(error);
                }
            };

            if image.width() == 0 || image.height() == 0 {
                return Err(raster::Error::Empty);
            }

            let mut buffer =
                vec![0u32; image.width() as usize * image.height() as usize];
            let mut opaque = true;

            for (target, pixel) in
                buffer.iter_mut().zip(image.as_raw().chunks_exact(4))
            {
                let [r, g, b, a] = [pixel[0], pixel[1], pixel[2], pixel[3]];

                // Premultiplying leaves an opaque pixel as it is.
                *target = if a == u8::MAX {
                    u32::from_ne_bytes([b, g, r, a])
                } else {
                    opaque = false;

                    bytemuck::cast(
                        tiny_skia::ColorU8::from_rgba(b, g, r, a).premultiply(),
                    )
                };
            }

            let _ = entry.insert(Some(Entry {
                width: image.width(),
                height: image.height(),
                pixels: buffer,
                opaque,
            }));
        }

        let _ = self.hits.insert(id);

        Ok(self
            .entries
            .get(&id)
            .unwrap()
            .as_ref()
            .map(|entry| {
                tiny_skia::PixmapRef::from_bytes(
                    bytemuck::cast_slice(&entry.pixels),
                    entry.width,
                    entry.height,
                )
                .expect("Build pixmap from image bytes")
            })
            .expect("Image should be allocated"))
    }

    /// Whether an allocated image covers what lies under it everywhere.
    fn is_opaque(&self, handle: &raster::Handle) -> bool {
        self.entries
            .get(&handle.id())
            .and_then(Option::as_ref)
            .is_some_and(|entry| entry.opaque)
    }

    fn trim(&mut self) {
        self.entries.retain(|key, _| self.hits.contains(key));
        self.hits.clear();
    }
}

#[derive(Debug)]
struct Entry {
    width: u32,
    height: u32,
    pixels: Vec<u32>,
    opaque: bool,
}
