//! Pure-Rust classic `oneko` finite-state machine with strict bounds and
//! non-finite coordinate guards.
#![forbid(unsafe_code)]

use super::{
   clamp_speed,
   sprites::SpriteId,
};

/// Sprite width and height in logical pixels.
pub const SPRITE_SIZE: f32 = 32.0;
/// Distance (logical pixels) beyond which the cat wakes up and chases the
/// cursor.
pub const WAKE_DISTANCE: f32 = 48.0;
/// Tick cadence in milliseconds (~10 FPS, matching classic `oneko`).
pub const TICK_INTERVAL_MS: u64 = 100;

/// Number of `Alert` ticks shown when waking up before chasing.
pub const ALERT_DURATION: u32 = 3;
/// Idle ticks before starting wall-scratch animation near a window edge.
pub const IDLE_BEFORE_SCRATCH: u32 = 6;
/// Number of ticks spent scratching a wall.
pub const SCRATCH_DURATION: u32 = 8;
/// Idle ticks before transitioning into the `Tired` pose.
pub const IDLE_BEFORE_TIRED: u32 = 16;
/// Idle ticks before falling asleep (`Sleep1` / `Sleep2`).
pub const IDLE_BEFORE_SLEEP: u32 = 24;

/// Distance from a window edge considered "touching the wall" for scratching.
const WALL_MARGIN: f32 = 2.0;
/// `tan(22.5 deg)`, separating cardinal and diagonal 45-degree sectors.
const SECTOR_RATIO: f32 = 0.414_213_57;

/// Eight classic movement directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
   N,
   NE,
   E,
   SE,
   S,
   SW,
   W,
   NW,
}

/// Complete state of a single `oneko` cat instance in window-local top-left
/// coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct OnekoState {
   /// Top-left X coordinate of the 32x32 sprite inside `[0, bounds_w - 32]`.
   pub x:             f32,
   /// Top-left Y coordinate of the 32x32 sprite inside `[0, bounds_h - 32]`.
   pub y:             f32,
   /// Target cursor X coordinate in window-local pixels.
   pub mouse_x:       f32,
   /// Target cursor Y coordinate in window-local pixels.
   pub mouse_y:       f32,
   /// Current host window width in logical pixels.
   pub bounds_w:      f32,
   /// Current host window height in logical pixels.
   pub bounds_h:      f32,
   /// Consecutive ticks spent within `WAKE_DISTANCE` of the cursor.
   pub idle_ticks:    u32,
   /// Remaining alert ticks before starting a chase after waking up.
   pub alert_ticks:   u32,
   /// Ticks spent scratching a wall during the current idle cycle.
   pub scratch_ticks: u32,
   /// Ticks spent in the tired pose during the current idle cycle.
   pub tired_ticks:   u32,
   /// Whether the cat is currently asleep.
   pub sleeping:      bool,
   /// Alternating 2-frame animation bit (`0` or `1`).
   pub frame:         u8,
   /// Current chase direction while running, or `None` when stationary.
   pub direction:     Option<Direction>,
   /// Active sprite pose selected by the most recent tick.
   pub sprite:        SpriteId,
}

#[inline]
fn sanitize_bound(v: f32) -> f32 {
   if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
fn max_origin(bounds: f32) -> f32 {
   (sanitize_bound(bounds) - SPRITE_SIZE).max(0.0)
}

#[inline]
fn clamp_coord(v: f32, max_v: f32) -> f32 {
   if !v.is_finite() {
      0.0
   } else {
      v.clamp(0.0, max_v)
   }
}

/// Classifies a non-zero `(dx, dy)` vector into one of eight 45-degree sectors
/// in top-left screen coordinates (`+x` East, `+y` South).
pub fn classify_direction(dx: f32, dy: f32) -> Direction {
   let ax = dx.abs();
   let ay = dy.abs();
   if ay < ax * SECTOR_RATIO {
      if dx >= 0.0 {
         Direction::E
      } else {
         Direction::W
      }
   } else if ax < ay * SECTOR_RATIO {
      if dy >= 0.0 {
         Direction::S
      } else {
         Direction::N
      }
   } else if dx >= 0.0 {
      if dy >= 0.0 {
         Direction::SE
      } else {
         Direction::NE
      }
   } else if dy >= 0.0 {
      Direction::SW
   } else {
      Direction::NW
   }
}

fn run_sprite(dir: Direction, frame: u8) -> SpriteId {
   let second = frame & 1 != 0;
   match (dir, second) {
      (Direction::N, false) => SpriteId::RunN1,
      (Direction::N, true) => SpriteId::RunN2,
      (Direction::NE, false) => SpriteId::RunNE1,
      (Direction::NE, true) => SpriteId::RunNE2,
      (Direction::E, false) => SpriteId::RunE1,
      (Direction::E, true) => SpriteId::RunE2,
      (Direction::SE, false) => SpriteId::RunSE1,
      (Direction::SE, true) => SpriteId::RunSE2,
      (Direction::S, false) => SpriteId::RunS1,
      (Direction::S, true) => SpriteId::RunS2,
      (Direction::SW, false) => SpriteId::RunSW1,
      (Direction::SW, true) => SpriteId::RunSW2,
      (Direction::W, false) => SpriteId::RunW1,
      (Direction::W, true) => SpriteId::RunW2,
      (Direction::NW, false) => SpriteId::RunNW1,
      (Direction::NW, true) => SpriteId::RunNW2,
   }
}

impl OnekoState {
   /// Creates a new cat positioned at `(x, y)` clamped inside
   /// `(bounds_w, bounds_h)`, initially idle with the cursor at its center.
   pub fn new(x: f32, y: f32, bounds_w: f32, bounds_h: f32) -> Self {
      let bw = sanitize_bound(bounds_w);
      let bh = sanitize_bound(bounds_h);
      let cx = clamp_coord(x, max_origin(bw));
      let cy = clamp_coord(y, max_origin(bh));
      Self {
         x:             cx,
         y:             cy,
         mouse_x:       cx + SPRITE_SIZE * 0.5,
         mouse_y:       cy + SPRITE_SIZE * 0.5,
         bounds_w:      bw,
         bounds_h:      bh,
         idle_ticks:    0,
         alert_ticks:   0,
         scratch_ticks: 0,
         tired_ticks:   0,
         sleeping:      false,
         frame:         0,
         direction:     None,
         sprite:        SpriteId::Idle,
      }
   }

   /// Updates the host window bounds and clamps the cat strictly inside them.
   pub fn set_bounds(&mut self, bounds_w: f32, bounds_h: f32) {
      self.bounds_w = sanitize_bound(bounds_w);
      self.bounds_h = sanitize_bound(bounds_h);
      self.x = clamp_coord(self.x, max_origin(self.bounds_w));
      self.y = clamp_coord(self.y, max_origin(self.bounds_h));
   }

   /// Updates the target cursor position. Non-finite inputs keep the cat calm
   /// by falling back to its current center.
   pub fn set_cursor(&mut self, mouse_x: f32, mouse_y: f32) {
      self.mouse_x = if mouse_x.is_finite() {
         mouse_x
      } else {
         self.x + SPRITE_SIZE * 0.5
      };
      self.mouse_y = if mouse_y.is_finite() {
         mouse_y
      } else {
         self.y + SPRITE_SIZE * 0.5
      };
   }

   /// Returns `true` when the sprite touches or sits within `WALL_MARGIN` of
   /// any window edge.
   pub fn is_near_wall(&self) -> bool {
      let max_x = max_origin(self.bounds_w);
      let max_y = max_origin(self.bounds_h);
      self.x <= WALL_MARGIN
         || self.x >= (max_x - WALL_MARGIN).max(0.0)
         || self.y <= WALL_MARGIN
         || self.y >= (max_y - WALL_MARGIN).max(0.0)
   }

   /// Advances the FSM by one ~100ms tick at `speed` pixels/tick and returns
   /// the sprite pose to display.
   pub fn tick(&mut self, speed: f32) -> SpriteId {
      let speed = clamp_speed(speed);
      self.set_bounds(self.bounds_w, self.bounds_h);
      let max_x = max_origin(self.bounds_w);
      let max_y = max_origin(self.bounds_h);

      let center_x = self.x + SPRITE_SIZE * 0.5;
      let center_y = self.y + SPRITE_SIZE * 0.5;
      let mx = if self.mouse_x.is_finite() {
         self.mouse_x
      } else {
         center_x
      };
      let my = if self.mouse_y.is_finite() {
         self.mouse_y
      } else {
         center_y
      };
      self.mouse_x = mx;
      self.mouse_y = my;

      self.frame ^= 1;

      let dx = mx - center_x;
      let dy = my - center_y;
      let raw_dist = f32::hypot(dx, dy);
      let dist = if raw_dist.is_finite() { raw_dist } else { 0.0 };

      let sprite = if dist > WAKE_DISTANCE {
         self.step_chase(dx, dy, dist, speed, max_x, max_y)
      } else {
         self.step_idle()
      };

      self.x = clamp_coord(self.x, max_x);
      self.y = clamp_coord(self.y, max_y);
      self.sprite = sprite;
      sprite
   }

   fn step_chase(
      &mut self,
      dx: f32,
      dy: f32,
      dist: f32,
      speed: f32,
      max_x: f32,
      max_y: f32,
   ) -> SpriteId {
      let resting =
         self.sleeping || self.idle_ticks > 0 || self.scratch_ticks > 0 || self.tired_ticks > 0;
      if resting && self.alert_ticks == 0 {
         self.sleeping = false;
         self.idle_ticks = 0;
         self.scratch_ticks = 0;
         self.tired_ticks = 0;
         self.direction = None;
         self.alert_ticks = ALERT_DURATION.saturating_sub(1);
         return SpriteId::Alert;
      }
      if self.alert_ticks > 0 {
         self.alert_ticks -= 1;
         self.sleeping = false;
         self.direction = None;
         return SpriteId::Alert;
      }

      let dir = classify_direction(dx, dy);
      let step = speed.min(dist);
      let nx = self.x + (dx / dist) * step;
      let ny = self.y + (dy / dist) * step;
      self.x = clamp_coord(nx, max_x);
      self.y = clamp_coord(ny, max_y);
      self.direction = Some(dir);
      run_sprite(dir, self.frame)
   }

   fn step_idle(&mut self) -> SpriteId {
      self.direction = None;
      self.alert_ticks = 0;

      if self.sleeping {
         return if self.frame == 0 {
            SpriteId::Sleep1
         } else {
            SpriteId::Sleep2
         };
      }

      self.idle_ticks = self.idle_ticks.saturating_add(1);
      if self.idle_ticks >= IDLE_BEFORE_SLEEP {
         self.sleeping = true;
         self.scratch_ticks = 0;
         self.tired_ticks = 0;
         return if self.frame == 0 {
            SpriteId::Sleep1
         } else {
            SpriteId::Sleep2
         };
      }

      if self.idle_ticks >= IDLE_BEFORE_TIRED {
         self.tired_ticks = self.tired_ticks.saturating_add(1);
         self.scratch_ticks = 0;
         return SpriteId::Tired;
      }

      if self.is_near_wall()
         && self.idle_ticks >= IDLE_BEFORE_SCRATCH
         && self.scratch_ticks < SCRATCH_DURATION
      {
         self.scratch_ticks = self.scratch_ticks.saturating_add(1);
         return if self.frame == 0 {
            SpriteId::Scratch1
         } else {
            SpriteId::Scratch2
         };
      }

      SpriteId::Idle
   }
}
