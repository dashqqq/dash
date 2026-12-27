# What dash changed here

This is `gpui_renderer_d3d11` 0.3.0 from crates.io (Apache-2.0), with one change.

The original paints the whole window for every picture, also when only one tab changes its color.
A graphics card that saves power (210 MHz here) needs about 8 ms for a maximized window, and a
239 Hz screen shows a picture every 4 ms. So this copy paints only what has changed:

- `src/damage.rs` (new): keeps what the last picture was made of and compares. The surfaces take
  turns, so each one also gets what it missed since it was used last. If a comparison says
  nothing, everything is painted: after another size, a lost graphics card, a change between a
  clear and an opaque window, or when an image was taken out of the atlas.
- `src/directx_renderer.rs`: clears and paints only that part (`ClearView`, a scissor), and tells
  Windows which part is new (`Present1`).
- `src/directx_atlas.rs` (`removed`): counts the images that were taken out.
- `paint_everything`: for `bench repaint`, which compares the window with one that was painted at
  once.

Before an upgrade: run `bench repaint` and `bench pictures`.
