//! Pure 2D geometry, cursor-segment tracking, and stretch classification
//! helpers for lying snow.
#![forbid(unsafe_code)]

use std::{
   collections::HashMap,
   time::Instant,
};

use super::pile::{
   Pile,
   Stretch,
};

/// Bound on tracked window cursor slots.
const MAX_WINDOWS: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SnowStretches {
   Empty,
   FullWidth {
      depth: f32,
   },
   Clipped {
      total_width: f32,
      stretches:   Vec<Stretch>,
   },
}

struct WindowMouse {
   prev_pos:  Option<[f32; 2]>,
   cur_pos:   Option<[f32; 2]>,
   prev_time: Option<Instant>,
   cur_time:  Option<Instant>,
   in_bubble: bool,
   last_seen: Instant,
}

/// Tracks the previous and current cursor position per GPUI window across the
/// Capture and Bubble phases so every snow listener in the window receives the
/// same `[from, to]` segment per `MouseMoveEvent`.
#[derive(Default)]
pub(super) struct MouseTracker {
   windows: HashMap<usize, WindowMouse>,
}

impl MouseTracker {
   pub(super) fn clear(&mut self) {
      self.windows.clear();
   }

   pub(super) fn on_exit(&mut self, window: usize) {
      if let Some(w) = self.windows.get_mut(&window) {
         w.prev_pos = None;
         w.cur_pos = None;
         w.prev_time = None;
         w.cur_time = None;
         w.in_bubble = true;
      }
   }

   pub(super) fn record_capture(&mut self, window: usize, pos: [f32; 2], now: Instant) {
      self.ensure_slot(window, now);
      let w = self.windows.get_mut(&window).expect("just ensured");
      if w.in_bubble || w.cur_pos != Some(pos) {
         w.prev_pos = w.cur_pos;
         w.prev_time = w.cur_time;
         w.cur_pos = Some(pos);
         w.cur_time = Some(now);
         w.in_bubble = false;
      }
      w.last_seen = now;
   }

   pub(super) fn read_bubble(
      &mut self,
      window: usize,
      pos: [f32; 2],
      now: Instant,
   ) -> (Option<[f32; 2]>, f32) {
      self.ensure_slot(window, now);
      let w = self.windows.get_mut(&window).expect("just ensured");
      if w.cur_pos != Some(pos) {
         w.prev_pos = w.cur_pos;
         w.prev_time = w.cur_time;
         w.cur_pos = Some(pos);
         w.cur_time = Some(now);
      }
      w.in_bubble = true;
      w.last_seen = now;
      let dt = match (w.prev_time, w.cur_time) {
         (Some(p), Some(c)) => c.saturating_duration_since(p).as_secs_f32(),
         _ => 1.0 / 60.0,
      };
      (w.prev_pos, dt)
   }

   fn ensure_slot(&mut self, window: usize, now: Instant) {
      if self.windows.contains_key(&window) {
         return;
      }
      while self.windows.len() >= MAX_WINDOWS {
         let Some((&oldest, _)) = self.windows.iter().min_by_key(|(_, w)| w.last_seen) else {
            break;
         };
         self.windows.remove(&oldest);
      }
      self.windows.insert(window, WindowMouse {
         prev_pos:  None,
         cur_pos:   None,
         prev_time: None,
         cur_time:  None,
         in_bubble: true,
         last_seen: now,
      });
   }
}

pub(super) fn seed_from_key(key: u64) -> u32 {
   ((key ^ (key >> 32)) as u32) | 1
}

pub(super) fn is_pile_full(pile: &Pile, width: f32) -> bool {
   let w = width.max(1.0);
   let s = pile.stretches(w);
   s.len() == 1
      && s[0].from <= 1.0e-3
      && (w - s[0].to).abs() <= 1.0e-3
      && s[0].depth >= 1.0 - 1.0e-4
}

pub(super) fn classify_stretches(
   raw: Vec<Stretch>,
   known_width: f32,
   query_w: f32,
) -> SnowStretches {
   if raw.is_empty() {
      return SnowStretches::Empty;
   }
   if raw.len() == 1 && raw[0].from <= 0.5 && (query_w - raw[0].to) <= 0.5 {
      return SnowStretches::FullWidth {
         depth: raw[0].depth,
      };
   }
   let total_width = if known_width > 0.0 {
      known_width
   } else {
      query_w
   };
   SnowStretches::Clipped {
      total_width,
      stretches: raw,
   }
}

pub(super) fn point_in_rect(p: [f32; 2], rect: [f32; 4]) -> bool {
   let [x, y, w, h] = rect;
   p[0] >= x && p[0] <= x + w && p[1] >= y && p[1] <= y + h
}

pub(super) fn in_host_square(p: [f32; 2], width: f32) -> bool {
   (0.0..=width).contains(&p[0]) && (0.0..=width).contains(&p[1])
}

pub(super) fn segment_overlaps_rect(a: [f32; 2], b: [f32; 2], rect: [f32; 4]) -> bool {
   let [rx, ry, rw, rh] = rect;
   let min_x = a[0].min(b[0]);
   let max_x = a[0].max(b[0]);
   let min_y = a[1].min(b[1]);
   let max_y = a[1].max(b[1]);
   max_x >= rx && min_x <= rx + rw && max_y >= ry && min_y <= ry + rh
}

/// Liang-Barsky segment clip to `[rx, rx + rw] x [ry, ry + rh]`.
pub(super) fn clip_segment_to_rect(
   a: [f32; 2],
   b: [f32; 2],
   rect: [f32; 4],
) -> Option<([f32; 2], [f32; 2])> {
   let [rx, ry, rw, rh] = rect;
   if rw <= 0.0 || rh <= 0.0 {
      return None;
   }
   let dx = b[0] - a[0];
   let dy = b[1] - a[1];
   let mut t0 = 0.0f32;
   let mut t1 = 1.0f32;
   for (p, q) in [
      (-dx, a[0] - rx),
      (dx, rx + rw - a[0]),
      (-dy, a[1] - ry),
      (dy, ry + rh - a[1]),
   ] {
      if p == 0.0 {
         if q < 0.0 {
            return None;
         }
      } else {
         let r = q / p;
         if p < 0.0 {
            if r > t1 {
               return None;
            }
            if r > t0 {
               t0 = r;
            }
         } else {
            if r < t0 {
               return None;
            }
            if r < t1 {
               t1 = r;
            }
         }
      }
   }
   Some(([a[0] + t0 * dx, a[1] + t0 * dy], [
      a[0] + t1 * dx,
      a[1] + t1 * dy,
   ]))
}

/// Returns the entry point where `[a, b]` enters the host square `[0..width,
/// 0..width]`, or `None` if it never intersects it.
pub(super) fn segment_enters_host_square(a: [f32; 2], b: [f32; 2], width: f32) -> Option<[f32; 2]> {
   clip_segment_to_rect(a, b, [0.0, 0.0, width, width]).map(|(entry, _)| entry)
}
