//! The strings of the bird: they are laid, tremble, hang loose and are pulled
//! tight.

use super::{
   Color,
   FreeCord,
   Motion,
   Work,
   approach,
   scene::{
      CORDS,
      LIVE,
      MAIN,
      SHADES,
   },
};

impl Motion {
   pub(super) fn swing_strings(&mut self, dt: f64) -> bool {
      let scene = &mut self.scene;
      let count = scene.bird.stretches();
      for chord in &mut self.chords {
         let from = chord.at as usize;
         chord.at = (chord.at + count as f64 * dt / chord.seconds).min(count as f64);
         for k in from..chord.at as usize {
            let i = if chord.from_tail { k } else { count - 1 - k };
            if i < scene.resting {
               let strength = chord.strength * (scene.bird.length[i] / 170.0).clamp(0.15, 1.0);
               scene.swing[i] = scene.swing[i].max(strength);
            }
         }
      }
      self.chords.retain(|chord| chord.at < count as f64);

      let mut moving = !self.chords.is_empty();
      let fade = (-dt * 4.6).exp();
      for (i, swing) in scene.swing.iter_mut().enumerate() {
         if *swing == 0.0 || i as f64 >= scene.laid {
            continue;
         }
         *swing *= fade;
         if *swing < 0.12 {
            *swing = 0.0;
         }
         scene.dirty |= if i < scene.resting { CORDS } else { LIVE };
         moving = true;
      }
      moving
   }

   pub(super) fn prepare_board(&mut self, dt: f64) -> bool {
      if self.scene.flown {
         return false;
      }
      // Somebody waits for the cord already, so the pins hurry.
      let hurry = self.laid > 0.0;
      let step = self.pace(if hurry { 2.0 } else { 0.67 }) * dt;
      let drawing = self.travel(|scene| &mut scene.drawn, 1.0, step, SHADES | CORDS);
      let chalk = f64::from(self.laid < 1.0);
      let step = self.pace(3.0) * dt;
      let fading = self.travel(|scene| &mut scene.chalk, chalk, step, CORDS);
      let scene = &mut self.scene;
      if scene.cord.is_none() && (scene.drawn > 0.66 || hurry) {
         scene.cord = Some(FreeCord::hang(scene.hand_at(), scene.beak()));
         scene.dirty |= LIVE | MAIN;
         self.settled = None;
         return true;
      }
      drawing || fading
   }

   /// Colors as they should be, for a bird that is not seen at the moment.
   pub(super) fn dress(&mut self) {
      self.scene.dye = self.color_goal();
      self.scene.below = Color::Undyed;
      self.scene.dyed = self.dyed_goal();
      self.scene.climbed = f64::from(self.goal.dyed > 0.0);
   }

   pub(super) fn string(&mut self, dt: f64) -> bool {
      if self.scene.flown {
         if self.goal.flying {
            return false;
         }
         // It is needed again, a new one is strung on the same pins.
         self.scene.flown = false;
         self.dress();
      }
      let to = self.laid * self.scene.count();
      let left = to - self.scene.laid;
      if left < 0.0 {
         let step = self.pace(620.0) * dt;
         let scene = &mut self.scene;
         scene.laid = (scene.laid - step).max(to);
         scene.resting = scene.resting.min(scene.laid as usize);
         scene.dirty |= SHADES | CORDS | LIVE | MAIN;
         if scene.laid == 0.0 {
            self.dress();
         }
         return true;
      }
      if left > 0.0 && self.scene.drawn > 0.7 {
         let slowest = if self.laid < 1.0 { 0.6 } else { 14.0 };
         let step = self.pace((left * 5.0).max(slowest)) * dt;
         let scene = &mut self.scene;
         let before = scene.laid as usize;
         scene.laid = (scene.laid + step).min(to);
         for i in before..scene.laid as usize {
            scene.laid_at[i] = scene.clock;
            scene.slack[i] = self.goal.slack;
            scene.swing[i] = if self.calm {
               0.0
            } else {
               (scene.bird.length[i] / 50.0).min(5.0)
            };
         }
         scene.dirty |= LIVE | MAIN;
         return true;
      }
      left != 0.0
   }

   /// Stretches that were just laid tremble on a layer of their own.
   pub(super) fn bring_to_rest(&mut self) -> bool {
      let scene = &mut self.scene;
      let laid = scene.laid as usize;
      let from = scene.resting;
      while scene.resting < laid && (self.calm || scene.clock - scene.laid_at[scene.resting] > 0.45)
      {
         scene.swing[scene.resting] = 0.0;
         scene.resting += 1;
      }
      if scene.resting > from {
         scene.dirty |= SHADES | CORDS | LIVE;
      }
      scene.resting < laid
   }

   pub(super) fn pull_tight(&mut self, dt: f64) -> bool {
      let working = self.goal.work == Work::Tighten;
      let is_pulling = |motion: &Self| {
         let wanted = if working {
            !motion.calm
         } else {
            motion.goal.slack == 0.0
         };
         wanted && motion.scene.all_laid() && !motion.all_tight()
      };
      let count = self.scene.count();
      let before = self.scene.tight as usize;
      if is_pulling(self) {
         let speed = if working {
            self.creep(self.scene.tight / count)
         } else {
            self.pace(3.0)
         };
         self.scene.tight = (self.scene.tight + speed * count * dt).min(count);
      }
      let [tighter, looser] = [self.pace(7.0) * dt, self.pace(1.6) * dt];
      let scene = &mut self.scene;
      for i in before..scene.tight as usize {
         if scene.slack[i] > 0.3 && !self.calm {
            scene.swing[i] = (scene.bird.length[i] / 70.0).min(3.4) * scene.slack[i];
         }
      }
      let mut moving = false;
      for (i, slack) in scene.slack.iter_mut().enumerate() {
         if i as f64 >= scene.laid {
            break;
         }
         // Behind the hand that pulls all is tight, before it cords only get
         // looser.
         let [to, step] = if (i as f64) < scene.tight {
            [0.0, tighter]
         } else {
            [slack.max(self.goal.slack), looser]
         };
         if *slack != to {
            *slack = approach(*slack, to, step);
            moving = true;
         }
      }
      if moving {
         scene.dirty |= SHADES | CORDS;
      }
      moving || is_pulling(self)
   }
}
