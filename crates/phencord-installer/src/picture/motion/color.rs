//! The color that runs through the bird, and the knot that holds it up.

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
   },
};

impl Motion {
   /// The work can take a minute, then the color creeps. Less than half a
   /// stretch is not worth painting the whole bird again.
   fn run_color(&mut self, step: f64, to: f64) -> bool {
      if step == 0.0 {
         return false;
      }
      let count = self.scene.count();
      self.scene.dyed = approach(self.scene.dyed, to, step * count);
      let dyed = self.scene.dyed;
      let is_done = dyed == 0.0 || dyed == count;
      if is_done || (dyed - self.dyed_on_board).abs() >= 0.5 {
         self.dyed_on_board = dyed;
         self.scene.dirty |= CORDS | MAIN;
      }
      true
   }

   /// A color never fades in. It comes up the free cord to the beak and runs
   /// from there through the whole bird, and it leaves on the same way.
   pub(super) fn dye(&mut self, dt: f64) -> bool {
      if !self.scene.all_laid() || self.laid < 1.0 {
         return false;
      }
      let count = self.scene.count();
      let color = self.color_goal();
      let mut to = match self.goal.work {
         Work::Color => count,
         Work::Bleach => 0.0,
         _ => self.dyed_goal(),
      };
      let scene = &mut self.scene;
      if color != scene.dye && to > 0.0 {
         if scene.below != color {
            // Another color: it runs over the one that is seen now.
            if scene.dyed > count / 2.0 {
               scene.below = scene.dye;
            }
            (scene.dye, scene.dyed, scene.climbed) = (color, 0.0, 0.0);
         } else if scene.dyed > 0.0 {
            to = 0.0; // back to the color from before
         } else {
            (scene.dye, scene.below) = (color, Color::Undyed);
            (scene.dyed, scene.climbed) = (count, 1.0);
         }
         scene.dirty |= CORDS | LIVE | MAIN;
      }

      let share = self.scene.dyed / count;
      if self.scene.dyed > to {
         let speed = if self.goal.work == Work::Bleach {
            self.creep(1.0 - share)
         } else {
            self.pace(0.9)
         };
         return self.run_color(speed * dt, to);
      }
      let up = if to > 0.0 || self.scene.dyed > 0.0 {
         1.0
      } else if self.goal.knot {
         0.25
      } else if self.is_eager() && !self.goal.unplugged {
         0.34
      } else {
         0.0
      };
      let is_plugged = |cord: &FreeCord| cord.hooked && cord.reach >= 1.0;
      let ready = self.all_tight()
         && self.scene.knot == 0.0
         && self.scene.cord.as_ref().is_none_or(is_plugged);
      if up > self.scene.climbed && !ready && !self.goal.knot {
         return true;
      }
      let step = self.pace(3.2) * dt;
      let climbing = self.travel(|scene| &mut scene.climbed, up, step, LIVE | MAIN);
      if self.scene.dyed < to && self.scene.climbed == 1.0 {
         let speed = if self.goal.work == Work::Color {
            self.creep(share)
         } else {
            self.pace(1.6)
         };
         return self.run_color(speed * dt, to);
      }
      climbing
   }

   pub(super) fn tie_knot(&mut self, dt: f64) -> bool {
      let caught = self.goal.knot && (self.scene.climbed >= 0.25 || !self.scene.all_laid());
      let to = match caught {
         false => 0.0,
         true if self.is_eager() => 0.82,
         true => 1.0,
      };
      if to > 0.0 && self.scene.knot == 0.0 && !self.calm {
         if let Some(cord) = &mut self.scene.cord {
            cord.jolt(|| (self.random.next() - 0.5) * 16.0);
         }
      }
      let speed = if to > self.scene.knot { 4.5 } else { 2.6 };
      let step = self.pace(speed) * dt;
      self.travel(|scene| &mut scene.knot, to, step, LIVE)
   }
}
