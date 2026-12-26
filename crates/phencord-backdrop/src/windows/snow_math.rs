//! Pure pixel-space snow geometry, sprite rasterization, animation
//! coefficients, and pause/resume clock for DirectComposition snow layers.
#![forbid(unsafe_code)]

use std::{
   f64::consts::TAU,
   time::Instant,
};

use crate::snow::{
   COLOR,
   Fall,
   KINDS,
   Kind,
};

/// Pixel size and monitor DPI that define the built DirectComposition scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SceneKey {
   pub(super) width_px:  u32,
   pub(super) height_px: u32,
   pub(super) dpi:       u32,
}

impl SceneKey {
   pub(super) fn is_valid(self) -> bool {
      self.width_px > 0 && self.height_px > 0 && self.dpi > 0
   }

   pub(super) fn scale(self) -> f32 {
      self.dpi as f32 / 96.0
   }

   pub(super) fn size_pts(self) -> (f32, f32) {
      let scale = self.scale();
      (self.width_px as f32 / scale, self.height_px as f32 / scale)
   }
}

/// Normalizes `phase` into `[0.0, 1.0)`.
pub(super) fn wrap_unit(phase: f64) -> f64 {
   let frac = phase.rem_euclid(1.0);
   if frac >= 1.0 { 0.0 } else { frac }
}

/// Pixel side of the square sprite for `kind` at `scale` pixels per point.
/// Includes a 1 px transparent border around `kind.radius[1] * scale` so linear
/// sampling and rotation never clip or bleed edge texels.
pub(super) fn kind_side(kind: &Kind, scale: f32) -> u32 {
   let max_r_px = (kind.radius[1] * scale).max(0.5);
   (max_r_px * 2.0).ceil() as u32 + 2
}

/// Renders one premultiplied BGRA flake sprite for `kind` at `scale`.
pub(super) fn kind_bitmap(kind: &Kind, scale: f32) -> (u32, Vec<u8>) {
   let side = kind_side(kind, scale);
   let max_r_px = (kind.radius[1] * scale).max(0.5);
   let middle = side as f32 / 2.0;
   let pixel = 1.0 / max_r_px;
   let mut pixels = Vec::with_capacity(side as usize * side as usize * 4);
   for y in 0..side {
      let dy = (y as f32 + 0.5 - middle) / max_r_px;
      for x in 0..side {
         let dx = (x as f32 + 0.5 - middle) / max_r_px;
         let there = kind.cover(dx, dy, pixel);
         let a = (there * 255.0).round() as u8;
         let b = ((f32::from(COLOR[2]) * there).round() as u8).min(a);
         let g = ((f32::from(COLOR[1]) * there).round() as u8).min(a);
         let r = ((f32::from(COLOR[0]) * there).round() as u8).min(a);
         pixels.extend_from_slice(&[b, g, r, a]);
      }
   }
   (side, pixels)
}

/// One linear segment passed to `IDCompositionAnimation::AddCubic`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CubicSegment {
   pub(super) begin_offset: f64,
   pub(super) c0:           f32,
   pub(super) c1:           f32,
}

/// Repeating sawtooth linear animation expressed as exact DirectComposition
/// `AddCubic` + `AddRepeat` segments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RepeatLinear {
   pub(super) first:       CubicSegment,
   pub(super) cycle:       Option<CubicSegment>,
   pub(super) repeat_at:   f64,
   pub(super) repeat_span: f64,
}

impl RepeatLinear {
   pub(super) fn new(start_val: f32, delta: f32, period: f64, initial_phase: f64) -> Self {
      let phase = wrap_unit(initial_phase);
      let slope = (f64::from(delta) / period) as f32;
      let rem = (1.0 - phase) * period;
      if phase <= 1.0e-6 || rem <= 1.0e-6 {
         Self {
            first:       CubicSegment {
               begin_offset: 0.0,
               c0:           start_val,
               c1:           slope,
            },
            cycle:       None,
            repeat_at:   period,
            repeat_span: period,
         }
      } else {
         Self {
            first:       CubicSegment {
               begin_offset: 0.0,
               c0:           (f64::from(start_val) + f64::from(delta) * phase) as f32,
               c1:           slope,
            },
            cycle:       Some(CubicSegment {
               begin_offset: rem,
               c0:           start_val,
               c1:           slope,
            }),
            repeat_at:   rem + period,
            repeat_span: period,
         }
      }
   }

   /// Evaluates the exact DirectComposition piecewise function at `t >= 0`.
   pub(super) fn eval(&self, t: f64) -> f32 {
      let mut time = t.max(0.0);
      if time >= self.repeat_at {
         let loop_start = self.repeat_at - self.repeat_span;
         time = loop_start + (time - self.repeat_at).rem_euclid(self.repeat_span);
      }
      match self.cycle {
         Some(cycle) if time >= cycle.begin_offset => {
            cycle.c0 + cycle.c1 * ((time - cycle.begin_offset) as f32)
         },
         _ => self.first.c0 + self.first.c1 * ((time - self.first.begin_offset) as f32),
      }
   }
}

/// Continuous sinusoidal animation for `IDCompositionAnimation::AddSinusoidal`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sinusoidal {
   pub(super) bias:      f32,
   pub(super) amplitude: f32,
   pub(super) frequency: f32,
   pub(super) phase_deg: f32,
}

impl Sinusoidal {
   /// Evaluates DirectComposition's
   /// `bias + amplitude * sin(t * freq * 2π + phase_deg°)`.
   pub(super) fn eval(&self, t: f64) -> f32 {
      let angle =
         t.max(0.0) * f64::from(self.frequency) * TAU + f64::from(self.phase_deg).to_radians();
      self.bias + self.amplitude * (angle.sin() as f32)
   }
}

/// Static visual values for a flake frozen at one instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FlakePose {
   pub(super) offset_x:  f32,
   pub(super) offset_y:  f32,
   pub(super) swing_x:   f32,
   pub(super) angle_deg: Option<f32>,
}

/// Pure pixel-space motion specification for one flake layer.
#[derive(Clone, Copy, Debug)]
pub(super) struct FlakeSpec {
   pub(super) from_x_px:   f32,
   pub(super) lean_px:     f32,
   pub(super) start_y_px:  f32,
   pub(super) way_px:      f32,
   pub(super) time:        f64,
   pub(super) start:       f64,
   pub(super) swing_px:    f32,
   pub(super) turn_time:   f64,
   pub(super) turn:        f64,
   pub(super) spin:        f64,
   pub(super) scale_ratio: f32,
   pub(super) alpha:       f32,
   pub(super) half:        f32,
}

impl FlakeSpec {
   pub(super) fn from_fall(fall: &Fall, scale: f32, side: u32) -> Self {
      Self {
         from_x_px:   fall.from(0) * scale,
         lean_px:     fall.lean * scale,
         start_y_px:  -fall.radius * scale,
         way_px:      fall.way * scale,
         time:        f64::from(fall.time),
         start:       f64::from(fall.start),
         swing_px:    fall.swing * scale,
         turn_time:   f64::from(fall.turn_time),
         turn:        f64::from(fall.turn),
         spin:        f64::from(fall.spin),
         scale_ratio: fall.radius / KINDS[fall.kind].radius[1],
         alpha:       fall.alpha,
         half:        side as f32 / 2.0,
      }
   }

   pub(super) fn offset_x_anim(&self, elapsed: f64) -> RepeatLinear {
      let phase = self.start + elapsed / self.time;
      RepeatLinear::new(self.from_x_px, self.lean_px, self.time, phase)
   }

   pub(super) fn offset_y_anim(&self, elapsed: f64) -> RepeatLinear {
      let phase = self.start + elapsed / self.time;
      RepeatLinear::new(self.start_y_px, self.way_px, self.time, phase)
   }

   pub(super) fn swing_anim(&self, elapsed: f64) -> Sinusoidal {
      let phase = wrap_unit(self.turn + elapsed / self.turn_time);
      Sinusoidal {
         bias:      -self.half,
         amplitude: self.swing_px,
         frequency: (1.0 / self.turn_time) as f32,
         phase_deg: (phase * 360.0) as f32,
      }
   }

   pub(super) fn spin_anim(&self, elapsed: f64) -> Option<RepeatLinear> {
      let rate = self.spin.abs();
      if rate == 0.0 || !rate.is_finite() {
         return None;
      }
      let period = 1.0 / rate;
      let phase = self.turn + elapsed / period;
      let delta = 360.0 * self.spin.signum() as f32;
      Some(RepeatLinear::new(0.0, delta, period, phase))
   }

   pub(super) fn pose_at(&self, elapsed: f64) -> FlakePose {
      FlakePose {
         offset_x:  self.offset_x_anim(elapsed).eval(0.0),
         offset_y:  self.offset_y_anim(elapsed).eval(0.0),
         swing_x:   self.swing_anim(elapsed).eval(0.0),
         angle_deg: self.spin_anim(elapsed).map(|a| a.eval(0.0)),
      }
   }
}

/// Pause/resume snow timeline independent of OS composition calls.
#[derive(Debug, Default)]
pub(super) struct SnowClock {
   pub(super) elapsed: f64,
   running_since:      Option<Instant>,
}

impl SnowClock {
   pub(super) fn reset(&mut self, now: Instant, running: bool) {
      self.elapsed = 0.0;
      self.running_since = running.then_some(now);
   }

   pub(super) fn is_running(&self) -> bool {
      self.running_since.is_some()
   }

   pub(super) fn pause(&mut self, now: Instant) -> Option<f64> {
      let since = self.running_since.take()?;
      self.elapsed += now.saturating_duration_since(since).as_secs_f64();
      Some(self.elapsed)
   }

   pub(super) fn resume(&mut self, now: Instant) -> Option<f64> {
      if self.running_since.is_some() {
         return None;
      }
      self.running_since = Some(now);
      Some(self.elapsed)
   }
}
