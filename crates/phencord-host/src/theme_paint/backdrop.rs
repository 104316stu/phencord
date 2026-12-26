#![forbid(unsafe_code)]
#![cfg_attr(
   all(target_os = "macos", target_arch = "x86_64"),
   allow(dead_code, unused_imports)
)]

//! Lets the wallpaper through Discord's main screen while it is painted.
//!
//! Discord paints the background of the main screen several times on top of
//! itself, and its settings page and menus use the same colors. One alpha per
//! color therefore ends up as an opaque window with the chat showing through
//! the settings. Here every background gets the alpha its place needs: the ids
//! of the elements around it tell the place, the mark in its color
//! ([`BACKDROP_MARKS`]) tells it from everything else. Discord often repaints
//! only a part of the window, so nothing is remembered between rectangles.

use std::sync::atomic::{
   AtomicU32,
   AtomicUsize,
   Ordering,
};

use phencord_themes::BACKDROP_MARKS;

use super::quad::{
   self,
   Fill,
   PAINT_QUAD_SIZE,
};

/// The `gpui::Window` that is see-through now, `0` for none.
static WINDOW: AtomicUsize = AtomicUsize::new(0);
/// How opaque the chat is over the wallpaper, as `f32` bits.
static OPACITY: AtomicU32 = AtomicU32::new(0x3F80_0000);
/// How high the panel with the user's name reaches from the lower edge of the
/// window, as `f32` bits, once the channel list ends above it. `0` before.
static PANEL_TOP: AtomicU32 = AtomicU32::new(0);
/// How wide the server rail is, as `f32` bits, once it ends above the panel.
/// `0` before.
static RAIL_WIDTH: AtomicU32 = AtomicU32::new(0);

/// Backgrounds cover each other, so what they let through multiplies. Each
/// layer takes a power of what the chat as a whole lets through, and the powers
/// along the way add up: 0.75 for the server rail and the channel list, 1 for
/// the chat, 1.3 for the message box. A card adds as much to what it lies on.
const WINDOW_LAYER: f32 = 0.375; // painted twice
const PANE_LAYER: f32 = 0.25;
const COMPOSER_LAYER: f32 = 0.15; // painted twice
const CARD_LAYER: f32 = 0.3;

/// Rectangles smaller than this in either direction are the rings around
/// status dots and badges, not backgrounds.
const MIN_SIDE: f32 = 24.0;

/// Makes `window` the see-through one, `0` for none.
pub(crate) fn show_in(window: usize) {
   if WINDOW.swap(window, Ordering::AcqRel) != window {
      PANEL_TOP.store(0, Ordering::Release);
      RAIL_WIDTH.store(0, Ordering::Release);
   }
}

pub(crate) fn shown_in() -> usize {
   WINDOW.load(Ordering::Acquire)
}

pub(crate) fn set_opacity(opacity: f32) {
   OPACITY.store(opacity.to_bits(), Ordering::Release);
}

pub(super) fn opacity() -> f32 {
   f32::from_bits(OPACITY.load(Ordering::Acquire))
}

/// The channel list of the see-through window ends `top` points above its
/// lower edge, where the panel with the user's name begins.
pub(crate) fn list_ends_above_panel(top: f32) {
   PANEL_TOP.store(top.to_bits(), Ordering::Release);
}

/// The server rail, `width` points wide, ends there as well.
pub(crate) fn rail_ends_above_panel(width: f32) {
   RAIL_WIDTH.store(width.to_bits(), Ordering::Release);
}

/// What is known about the panel with the user's name when the lists end above
/// it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Panel {
   /// Its upper edge, from the lower edge of the window.
   pub(super) top:  f32,
   /// The right edge of the server rail.
   pub(super) rail: f32,
}

/// `None` while the lists still run on under the panel.
pub(super) fn panel() -> Option<Panel> {
   let [top, rail] =
      [&PANEL_TOP, &RAIL_WIDTH].map(|bits| f32::from_bits(bits.load(Ordering::Acquire)));
   (top > 0.0 && rail > 0.0).then_some(Panel { top, rail })
}

#[cfg(test)]
pub(crate) fn panel_bounds() -> Option<(f32, f32)> {
   panel().map(|p| (p.top, p.rail))
}

#[inline]
pub(crate) fn is_shown_in(window: usize) -> bool {
   window != 0 && WINDOW.load(Ordering::Relaxed) == window
}

/// Tests that change the see-through window take turns.
#[cfg(test)]
pub(crate) static WINDOW_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Which background of the main screen a color belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
   Window,
   Pane,
   Composer,
   /// The panel with the user's name and the cards.
   Card,
}

impl Mark {
   fn from_alpha(alpha: f32) -> Option<Self> {
      let at = BACKDROP_MARKS
         .iter()
         .position(|(_, mark)| (alpha * 255.0 - f32::from(*mark)).abs() < 0.25)?;
      Some([Self::Window, Self::Pane, Self::Composer, Self::Card][at])
   }
}

/// Where on the screen a rectangle is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
   /// The window itself, around everything else.
   Window,
   /// The main screen and the body that holds its panes.
   Screen,
   Body,
   /// The frame around the open pane, a chat for example.
   Pane,
   /// Anything inside a pane, the server rail or the channel list.
   Inside,
   /// The panel with the user's name, on top of the rail and the list.
   Panel,
   /// Settings, menus, cards and tooltips on top of the main screen.
   Above,
}

impl Place {
   /// Tells the place by the ids of the elements around it, from the window
   /// inwards; elements without a name are `None`.
   pub(super) fn from_ids<'a>(ids: impl Iterator<Item = Option<&'a str>>) -> Self {
      let mut place = Self::Window;
      for id in ids {
         if id.is_some_and(floats) {
            return Self::Above;
         }
         place = match (place, id) {
            (Self::Window, Some("workspace")) => Self::Screen,
            (Self::Window, _) => Self::Window,
            (Self::Screen, Some("app-body")) => Self::Body,
            (Self::Screen | Self::Above, _) => return Self::Above,
            (Self::Body | Self::Pane | Self::Inside, Some("user-panels-host")) => Self::Panel,
            (Self::Panel, _) => Self::Panel,
            (Self::Body, _) => Self::Pane,
            (Self::Pane | Self::Inside, _) => Self::Inside,
         };
      }
      place
   }
}

/// Whether Discord names an element like something that lies on top of others.
fn floats(id: &str) -> bool {
   [
      "layer", "Layer", "popover", "popup", "overlay", "floating", "tooltip", "dialog",
   ]
   .iter()
   .any(|part| id.contains(part))
}

fn alpha(mark: Mark, place: Place, [width, height]: [f32; 2], opacity: f32) -> f32 {
   let layer = match (place, mark) {
      (Place::Above, _) | (Place::Window, Mark::Pane | Mark::Composer | Mark::Card) => return 1.0,
      _ if width < MIN_SIDE || height < MIN_SIDE => return 1.0,
      (Place::Window, Mark::Window) => WINDOW_LAYER,
      (Place::Pane, Mark::Pane) => PANE_LAYER,
      (_, Mark::Composer) => COMPOSER_LAYER,
      (_, Mark::Card) => CARD_LAYER,
      // The window and the pane behind it are painted already.
      _ => return 0.0,
   };
   1.0 - (1.0 - opacity.clamp(0.0, 1.0)).powf(layer)
}

/// The rectangle with the alpha its place needs for a chat of `opacity`, `None`
/// when it is no background of the main screen. `panel` is what [`panel`] says.
/// `place` is asked for rectangles that may change only.
pub(super) fn let_through(
   quad: &[u8; PAINT_QUAD_SIZE],
   opacity: f32,
   panel: Option<Panel>,
   place: impl FnOnce() -> Place,
) -> Option<[u8; PAINT_QUAD_SIZE]> {
   let mut out = *quad;
   match quad::fill(quad) {
      Fill::Solid(old) => {
         let Some(mark) = Mark::from_alpha(old) else {
            // The line between the rail and the channel list goes down to the
            // edge of the window. It ends at the panel, too.
            let panel = panel.filter(|panel| quad::is_line_at(quad, panel.rail))?;
            if !matches!(place(), Place::Body | Place::Pane) {
               return None;
            }
            quad::cut_bottom(&mut out, panel.top);
            return Some(out);
         };
         let place = place();
         let alpha = match (place, mark) {
            // The lists would show through it.
            (Place::Panel, Mark::Card) if panel.is_none() => 1.0,
            _ => alpha(mark, place, quad::size(quad), opacity),
         };
         quad::set_solid_alpha(&mut out, alpha);
      },
      // Discord hides the edge of a list under a strip that fades into the
      // background. Over a wallpaper there is no color to fade into.
      Fill::Gradient(stops) => {
         let marked = stops.map(|stop| Mark::from_alpha(stop).is_some());
         let is_fade = marked.contains(&true) && (0..2).all(|i| marked[i] || stops[i] == 0.0);
         if !is_fade {
            return None;
         }
         let solid = place() == Place::Above;
         quad::set_gradient_alphas(&mut out, marked.map(|m| f32::from(u8::from(m && solid))));
      },
      Fill::Other => return None,
   }
   Some(out)
}
