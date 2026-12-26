//! Thin `extern "C"` exports for `wasm32-unknown-unknown` without wasm-bindgen.
//!
//! SAFETY: Every `#[no_mangle]` symbol has a unique `bird_*` prefix in this
//! standalone `cdylib` module and delegates directly to safe Rust in `api`.

#![allow(unsafe_code)]

use crate::api;

#[no_mangle]
pub extern "C" fn bird_new(calm: u32) -> u32 {
   api::create(calm)
}

#[no_mangle]
pub extern "C" fn bird_free(handle: u32) {
   api::destroy(handle);
}

#[no_mangle]
pub extern "C" fn bird_set_calm(handle: u32, calm: u32) {
   api::set_calm(handle, calm);
}

#[no_mangle]
pub extern "C" fn bird_resize(handle: u32, width: f64, height: f64, dpr: f64) {
   api::resize(handle, width, height, dpr);
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn bird_resize_stage(
   handle: u32,
   width: f64,
   height: f64,
   dpr: f64,
   left: f64,
   top: f64,
   scale: f64,
   thick: f64,
) {
   api::resize_stage(handle, [width, height, dpr], [left, top], scale, thick);
}

/// 0 and 1 are the place of the eye, 2 is the size of the head.
#[no_mangle]
pub extern "C" fn bird_head(handle: u32, which: u32) -> f64 {
   api::head(handle, which)
}

#[no_mangle]
pub extern "C" fn bird_show_preset(handle: u32, preset: u32, instant: u32) -> u32 {
   api::show_preset(handle, preset, instant)
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn bird_set_look(
   handle: u32,
   laid: f64,
   slack: f64,
   dyed: f64,
   color: i32,
   brass: u32,
   card: f64,
   lost: u32,
   knot: u32,
   unplugged: u32,
   flying: u32,
   work: u32,
   dyeable: u32,
   instant: u32,
) {
   api::set_look(
      handle, laid, slack, dyed, color, brass, card, lost, knot, unplugged, flying, work, dyeable,
      instant,
   );
}

#[no_mangle]
pub extern "C" fn bird_start_laying(handle: u32, dyed: u32, slack: f64) {
   api::start_laying(handle, dyed, slack);
}

#[no_mangle]
pub extern "C" fn bird_set_share(handle: u32, share: f64, slack: f64, dyed: f64) {
   api::set_share(handle, share, slack, dyed);
}

#[no_mangle]
pub extern "C" fn bird_fly(handle: u32) {
   api::fly(handle);
}

#[no_mangle]
pub extern "C" fn bird_land(handle: u32) {
   api::land(handle);
}

#[no_mangle]
pub extern "C" fn bird_next_dye(handle: u32) -> u32 {
   api::next_dye(handle)
}

#[no_mangle]
pub extern "C" fn bird_set_palette(handle: u32, index: u32) -> u32 {
   api::set_palette(handle, index)
}

#[no_mangle]
pub extern "C" fn bird_set_lost_pins(handle: u32, count: u32) {
   api::set_lost_pins(handle, count);
}

#[no_mangle]
pub extern "C" fn bird_set_unplugged(handle: u32, unplugged: u32, slack: f64) {
   api::set_unplugged(handle, unplugged, slack);
}

#[no_mangle]
pub extern "C" fn bird_set_knot(handle: u32, knot: u32) {
   api::set_knot(handle, knot);
}

#[no_mangle]
pub extern "C" fn bird_set_eager(handle: u32, eager: u32) {
   api::set_eager(handle, eager);
}

#[no_mangle]
pub extern "C" fn bird_play_chord(handle: u32, strength: f64, seconds: f64, from_tail: u32) {
   api::play_chord(handle, strength, seconds, from_tail);
}

#[no_mangle]
pub extern "C" fn bird_pointer_move(handle: u32, x: f64, y: f64) -> u32 {
   api::pointer_move(handle, x, y)
}

#[no_mangle]
pub extern "C" fn bird_pluck_stage(handle: u32, x1: f64, y1: f64, x2: f64, y2: f64) -> u32 {
   api::pluck_stage(handle, x1, y1, x2, y2)
}

#[no_mangle]
pub extern "C" fn bird_pointer_leave(handle: u32) {
   api::pointer_leave(handle);
}

#[no_mangle]
pub extern "C" fn bird_click(handle: u32, x: f64, y: f64) -> u32 {
   api::click(handle, x, y)
}

#[no_mangle]
pub extern "C" fn bird_advance(handle: u32, dt: f64) -> u32 {
   api::advance(handle, dt)
}

#[no_mangle]
pub extern "C" fn bird_pixels_ptr(handle: u32) -> *const u8 {
   api::pixels_ptr(handle)
}

#[no_mangle]
pub extern "C" fn bird_pixels_len(handle: u32) -> u32 {
   api::pixels_len(handle)
}

#[no_mangle]
pub extern "C" fn bird_width(handle: u32) -> u32 {
   api::width(handle)
}

#[no_mangle]
pub extern "C" fn bird_height(handle: u32) -> u32 {
   api::height(handle)
}

#[no_mangle]
pub extern "C" fn bird_laid_share(handle: u32) -> f64 {
   api::laid_share(handle)
}

#[no_mangle]
pub extern "C" fn bird_dyed_share(handle: u32) -> f64 {
   api::dyed_share(handle)
}

#[no_mangle]
pub extern "C" fn bird_palette(handle: u32) -> u32 {
   api::palette(handle)
}

#[no_mangle]
pub extern "C" fn bird_away_pins(handle: u32) -> u32 {
   api::away_pins(handle)
}

#[no_mangle]
pub extern "C" fn bird_lift(handle: u32) -> f64 {
   api::lift(handle)
}

#[no_mangle]
pub extern "C" fn bird_is_over_bird(handle: u32) -> u32 {
   api::is_over_bird(handle)
}

#[no_mangle]
pub extern "C" fn bird_is_flown(handle: u32) -> u32 {
   api::is_flown(handle)
}

#[no_mangle]
pub extern "C" fn bird_is_calm(handle: u32) -> u32 {
   api::is_calm(handle)
}
