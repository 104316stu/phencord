//! Handle-based safe API shared by native unit tests and the `wasm32` C ABI
//! exports in `wasm.rs`.

use std::sync::{
   Mutex,
   MutexGuard,
};

use crate::{
   controller::{
      BirdController,
      decode_color,
      decode_work,
      preset_look,
   },
   picture::motion::Look,
};

static INSTANCES: Mutex<Vec<Option<BirdController>>> = Mutex::new(Vec::new());

fn lock_instances() -> MutexGuard<'static, Vec<Option<BirdController>>> {
   INSTANCES
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn with<R>(handle: u32, default: R, run: impl FnOnce(&mut BirdController) -> R) -> R {
   let Some(index) = handle.checked_sub(1).map(|i| i as usize) else {
      return default;
   };
   let mut slots = lock_instances();
   match slots.get_mut(index).and_then(Option::as_mut) {
      Some(bird) => run(bird),
      None => default,
   }
}

pub fn create(calm: u32) -> u32 {
   let mut slots = lock_instances();
   let bird = BirdController::new(calm != 0);
   if let Some(pos) = slots.iter().position(Option::is_none) {
      slots[pos] = Some(bird);
      (pos + 1) as u32
   } else {
      slots.push(Some(bird));
      slots.len() as u32
   }
}

pub fn destroy(handle: u32) {
   if let Some(index) = handle.checked_sub(1).map(|i| i as usize) {
      let mut slots = lock_instances();
      if let Some(slot) = slots.get_mut(index) {
         *slot = None;
      }
   }
}

pub fn set_calm(handle: u32, calm: u32) {
   with(handle, (), |bird| bird.set_calm(calm != 0));
}

pub fn resize(handle: u32, width: f64, height: f64, dpr: f64) {
   with(handle, (), |bird| bird.resize(width, height, dpr));
}

pub fn resize_stage(handle: u32, size: [f64; 3], corner: [f64; 2], scale: f64, thick: f64) {
   with(handle, (), |bird| {
      bird.resize_stage(size, corner, scale, thick)
   });
}

pub fn head(handle: u32, which: u32) -> f64 {
   with(handle, 0.0, |bird| bird.head()[which.min(2) as usize])
}

pub fn show_preset(handle: u32, preset: u32, instant: u32) -> u32 {
   with(handle, 0, |bird| {
      let Some((look, dyeable)) = preset_look(preset) else {
         return 0;
      };
      bird.show(look, dyeable, instant != 0);
      1
   })
}

#[allow(clippy::too_many_arguments)]
pub fn set_look(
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
   let look = Look {
      laid:      (laid.is_finite() && laid >= 0.0).then(|| laid.clamp(0.0, 1.0)),
      slack:     if slack.is_finite() {
         slack.clamp(0.0, 1.0)
      } else {
         0.0
      },
      dyed:      if dyed.is_finite() {
         dyed.clamp(0.0, 1.0)
      } else {
         0.0
      },
      color:     decode_color(color),
      brass:     brass != 0,
      card:      if card.is_finite() {
         card.clamp(0.0, 1.0)
      } else {
         0.0
      },
      lost:      (lost as usize).min(3),
      knot:      knot != 0,
      unplugged: unplugged != 0,
      flying:    flying != 0,
      work:      decode_work(work),
   };
   with(handle, (), |bird| {
      bird.show(look, dyeable != 0, instant != 0);
   });
}

pub fn start_laying(handle: u32, dyed: u32, slack: f64) {
   with(handle, (), |bird| bird.start_laying(dyed != 0, slack));
}

pub fn set_share(handle: u32, share: f64, slack: f64, dyed: f64) {
   with(handle, (), |bird| bird.set_share(share, slack, dyed));
}

pub fn fly(handle: u32) {
   with(handle, (), BirdController::fly);
}

pub fn land(handle: u32) {
   with(handle, (), BirdController::land);
}

pub fn next_dye(handle: u32) -> u32 {
   with(handle, 0, |bird| bird.next_dye() as u32)
}

pub fn set_palette(handle: u32, index: u32) -> u32 {
   with(handle, 0, |bird| bird.set_palette(index as usize) as u32)
}

pub fn set_lost_pins(handle: u32, count: u32) {
   with(handle, (), |bird| bird.set_lost_pins(count as usize));
}

pub fn set_unplugged(handle: u32, unplugged: u32, slack: f64) {
   with(handle, (), |bird| {
      bird.set_unplugged(unplugged != 0, slack);
   });
}

pub fn set_knot(handle: u32, knot: u32) {
   with(handle, (), |bird| bird.set_knot(knot != 0));
}

pub fn set_eager(handle: u32, eager: u32) {
   with(handle, (), |bird| bird.set_eager(eager != 0));
}

pub fn play_chord(handle: u32, strength: f64, seconds: f64, from_tail: u32) {
   with(handle, (), |bird| {
      bird.play_chord(strength, seconds, from_tail != 0);
   });
}

pub fn pointer_move(handle: u32, x: f64, y: f64) -> u32 {
   with(handle, 0, |bird| bird.pointer_move(x, y))
}

pub fn pluck_stage(handle: u32, x1: f64, y1: f64, x2: f64, y2: f64) -> u32 {
   with(handle, 0, |bird| {
      u32::from(bird.pluck_stage(x1, y1, x2, y2))
   })
}

pub fn pointer_leave(handle: u32) {
   with(handle, (), BirdController::pointer_leave);
}

pub fn click(handle: u32, x: f64, y: f64) -> u32 {
   with(handle, 0, |bird| u32::from(bird.click(x, y)))
}

pub fn advance(handle: u32, dt: f64) -> u32 {
   with(handle, 0, |bird| bird.advance(dt))
}

pub fn pixels_ptr(handle: u32) -> *const u8 {
   with(handle, std::ptr::null(), |bird| bird.rgba().as_ptr())
}

pub fn pixels_len(handle: u32) -> u32 {
   with(handle, 0, |bird| bird.rgba().len() as u32)
}

pub fn width(handle: u32) -> u32 {
   with(handle, 0, |bird| bird.width())
}

pub fn height(handle: u32) -> u32 {
   with(handle, 0, |bird| bird.height())
}

pub fn laid_share(handle: u32) -> f64 {
   with(handle, 0.0, |bird| bird.laid_share())
}

pub fn dyed_share(handle: u32) -> f64 {
   with(handle, 0.0, |bird| bird.dyed_share())
}

pub fn palette(handle: u32) -> u32 {
   with(handle, 0, |bird| bird.palette() as u32)
}

pub fn away_pins(handle: u32) -> u32 {
   with(handle, 0, |bird| bird.away_pins() as u32)
}

pub fn lift(handle: u32) -> f64 {
   with(handle, 0.0, |bird| bird.lift())
}

pub fn is_over_bird(handle: u32) -> u32 {
   with(handle, 0, |bird| u32::from(bird.is_over_bird()))
}

pub fn is_flown(handle: u32) -> u32 {
   with(handle, 0, |bird| u32::from(bird.is_flown()))
}

pub fn is_calm(handle: u32) -> u32 {
   with(handle, 0, |bird| u32::from(bird.is_calm()))
}
