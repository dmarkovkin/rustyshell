# Patched crates

## iced_tiny_skia 0.14.1

The CPU renderer draws every image through tiny-skia's raster pipeline, a few
nanoseconds per pixel. The terminal is a column of row images that all move when
it scrolls or prints a line, so each such frame redrew the whole terminal that
way: 25 ms at a scale of 2, 6 ms at 1.

Changes, in `src/raster.rs` and one argument in `src/engine.rs`:

- An opaque image drawn at its own size on whole pixels, at full opacity, is
  copied row by row into the frame, clipped to the clip bounds. Drawing it would
  give the same pixels.
- Loading an image remembers whether it is opaque, and leaves opaque pixels
  out of premultiplying, which does not change them.

Every other image is drawn as before. On an update of iced, apply the same
changes to the new version or drop the patch from `Cargo.toml` once upstream
has an equivalent.

The crate is MIT-licensed by its authors; `iced_tiny_skia/LICENSE` is its
license, copied from iced. The changes above are also under MIT.
