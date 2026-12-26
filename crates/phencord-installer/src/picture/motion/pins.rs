//! Pins that are missing: they spring out, lie on the floor and come back.

use super::{
   Motion,
   Work,
   approach,
   distance,
   scene::{
      CORDS,
      SHADES,
   },
   smooth,
};

impl Motion {
   fn shake_around(&mut self, pin: usize) {
      let scene = &mut self.scene;
      let place = scene.bird.pins[pin];
      for i in 0..scene.bird.stretches() {
         let end = scene.bird.pins[scene.bird.to[i]];
         if distance(end, place) < 60.0 && scene.bird.loop_of[i].is_none() {
            scene.swing[i] = scene.swing[i].max(3.0);
         }
      }
   }

   pub(super) fn move_loose_pins(&mut self, dt: f64) -> bool {
      let mut moving = false;
      for i in 0..self.scene.loose.len() {
         moving |= self.move_loose_pin(i, dt);
      }
      if moving {
         self.scene.dirty |= SHADES | CORDS;
      }
      self.hopped_for = if self.goal.lost > 0 && self.is_eager() {
         self.hopped_for + dt
      } else {
         0.0
      };
      let hopping = self.hopped_for > 0.0 && self.hopped_for < 3.0;
      if hopping {
         self.scene.dirty |= CORDS;
      }
      let step = self.pace(6.0) * dt;
      self.travel(|scene| &mut scene.hop, f64::from(hopping), step, CORDS) || hopping || moving
   }

   fn is_missing(&self, i: usize) -> bool {
      let scene = &self.scene;
      let pin = scene.loose[i].pin;
      // The repair comes to each of them at another time.
      let first = scene.bird.to.iter().position(|&to| to == pin);
      let mended =
         self.goal.work == Work::Tighten && first.is_some_and(|first| scene.tight > first as f64);
      i < self.goal.lost && !mended && scene.all_laid() && scene.lift == 0.0
   }

   fn move_loose_pin(&mut self, i: usize, dt: f64) -> bool {
      let [back_home, grip] = [self.pace(1.0 / 0.55) * dt, self.pace(2.5) * dt];
      let missing = self.is_missing(i);
      // They come back one after the other, but none of them waits for one that
      // stays away.
      let is_next = i == 0
         || self.is_missing(i - 1)
         || !self.scene.loose[i - 1].is_away()
         || self.scene.loose[i - 1].back > 0.5;
      let scene = &mut self.scene;
      let mut loose = scene.loose[i];
      let place = scene.bird.pins[loose.pin];
      let (mut moving, mut sprang) = (false, false);
      if missing {
         if loose.back > 0.0 {
            let wait = if self.calm {
               9.0
            } else {
               -0.5 - i as f64 * 0.25
            };
            (loose.out, loose.back, moving) = (wait, 0.0, true);
         }
         if loose.out < 2.4 {
            sprang = loose.out <= 0.0 && loose.out + dt > 0.0;
            loose.out += dt;
            moving = true;
         }
      } else if loose.back < 1.0 && is_next {
         // One that has not sprung yet just stays where it is.
         loose.back = if loose.out > 0.0 {
            approach(loose.back, 1.0, back_home)
         } else {
            1.0
         };
         moving = true;
      }
      scene.loose[i] = loose;

      for looped in &mut scene.loops {
         if looped.place.which != i {
            continue;
         }
         if sprang {
            looped.drop_from(place);
         }
         if missing {
            looped.grip = 1.0 - (loose.out / 0.16).clamp(0.0, 1.0);
         } else if loose.back > 0.9 && looped.grip < 1.0 {
            looped.grip = approach(looped.grip, 1.0, grip);
            moving = true;
         }
         looped.held = smooth(looped.grip);
         if self.calm {
            looped.stand_still();
         } else if looped.held < 1.0 {
            moving |= looped.swing(dt);
         }
      }
      if sprang {
         self.shake_around(loose.pin);
         #[cfg(phencord_festive)]
         if self.scene.is_festive {
            self.scene.outfit.hop(60.0, -1.9);
         }
      }
      moving
   }
}
