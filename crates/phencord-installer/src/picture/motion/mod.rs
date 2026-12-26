//! Moves the picture to what should be seen. Nobody knows how long a step of
//! the installation takes, in which order the answers come, or when the next
//! command is given. So there is no script here: the window says what should be
//! seen, and every part goes there by itself from wherever it is.

mod color;
mod pins;
mod strings;

#[cfg(phencord_festive)]
use super::scene::{
   OUTFIT,
   SHADES,
};
use super::{
   bird::{
      Point,
      Random,
      distance,
      smooth,
   },
   cord::{
      FreeCord,
      Hang,
   },
   flight::Flight,
   paint::{
      BRIGHT_PALETTES,
      Color,
   },
   scene::{
      self,
      CORDS,
      LABEL,
      LIVE,
      LoosePin,
      MAIN,
      Scene,
      View,
   },
};

/// What goes on by itself while the program works.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Work {
   #[default]
   None,
   Tighten,
   Color,
   Bleach,
}

/// What should be seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
   /// Share of the bird that is there, `None` leaves it as it is.
   pub laid:      Option<f64>,
   /// How loose the cords hang.
   pub slack:     f64,
   /// Share of the cords that have a color.
   pub dyed:      f64,
   /// `None` is the color the person has chosen.
   pub color:     Option<Color>,
   pub brass:     bool,
   /// Color that waits on the card.
   pub card:      f64,
   /// Pins that are missing, up to three.
   pub lost:      usize,
   /// Something went wrong.
   pub knot:      bool,
   /// The free cord has come off the card.
   pub unplugged: bool,
   pub flying:    bool,
   pub work:      Work,
}

impl Look {
   pub const QUIET: Self = Self {
      laid:      Some(1.0),
      slack:     0.0,
      dyed:      0.0,
      color:     None,
      brass:     false,
      card:      1.0,
      lost:      0,
      knot:      false,
      unplugged: false,
      flying:    false,
      work:      Work::None,
   };
}

/// Runs over all strings, from the beak to the tail or the other way round.
struct Chord {
   strength:  f64,
   seconds:   f64,
   from_tail: bool,
   at:        f64,
}

pub const CARD_BUTTON: usize = 0;
pub const TAG_BUTTON: usize = 1;

pub struct Motion {
   pub scene:         Scene,
   /// The person wants no movement: everything is where it should be at once.
   pub calm:          bool,
   /// 1 under the pointer, below 0 while pressed.
   pub hover:         [f64; 2],
   pub(super) goal:   Look,
   /// Where the string goes to.
   laid:              f64,
   /// The work was a success, play all strings when it is done.
   celebrate:         bool,
   chords:            Vec<Chord>,
   dyed_on_board:     f64,
   /// Seconds since the pointer came to "Repair".
   hopped_for:        f64,
   /// Without motion the cord hangs where it belongs at once.
   settled:           Option<(Point, Hang)>,
   pub(super) flight: Flight,
   random:            Random,
   #[cfg(phencord_festive)]
   is_first:          bool,
}

pub(super) fn approach(value: f64, to: f64, step: f64) -> f64 {
   if value < to {
      (value + step).min(to)
   } else {
      (value - step).max(to)
   }
}

impl Motion {
   #[cfg(phencord_festive)]
   pub fn with_festive(calm: bool, is_festive: bool) -> Self {
      let mut motion = Self::new(calm);
      motion.scene.is_festive = is_festive;
      motion
   }

   pub fn new(calm: bool) -> Self {
      let scene = Scene::new();
      Self {
         calm,
         hover: [0.0; 2],
         goal: Look {
            laid: Some(0.0),
            ..Look::QUIET
         },
         laid: 0.0,
         celebrate: false,
         chords: Vec::new(),
         dyed_on_board: 0.0,
         hopped_for: 0.0,
         settled: None,
         flight: Flight::of(&scene.bird),
         random: Random::new(3),
         #[cfg(phencord_festive)]
         is_first: false,
         scene,
      }
   }

   /// Without motion everything is where it should be at once.
   pub(super) fn pace(&self, speed: f64) -> f64 {
      if self.calm { 1.0e6 } else { speed }
   }

   /// Work whose end nobody knows: fast in the beginning, then slower and
   /// slower, and never done. Half of it after 8 seconds, three quarters after
   /// half a minute. Without motion the picture waits for the end.
   fn creep(&self, share: f64) -> f64 {
      if self.calm {
         return 0.0;
      }
      (0.96 - share).max(0.0).powi(2) / 7.7
   }

   /// Moves one part of the picture, returns true as long as it is on the way.
   fn travel(
      &mut self,
      part: fn(&mut Scene) -> &mut f64,
      to: f64,
      step: f64,
      layers: scene::Layers,
   ) -> bool {
      let value = part(&mut self.scene);
      if *value == to {
         return false;
      }
      *value = approach(*value, to, step);
      self.scene.dirty |= layers;
      true
   }

   pub(super) fn all_tight(&self) -> bool {
      self.scene.tight >= self.scene.count()
   }

   pub(super) fn dyed_goal(&self) -> f64 {
      self.goal.dyed * self.scene.count()
   }

   fn color_goal(&self) -> Color {
      self.goal.color.unwrap_or(Color::Bright(self.scene.own))
   }

   /// The main button is under the pointer: the picture shows what it is going
   /// to do.
   fn is_eager(&self) -> bool {
      self.hover[CARD_BUTTON] > 0.0 && self.goal.work == Work::None && !self.calm
   }

   // ---- What the window asks for ----

   pub fn show(&mut self, look: Look) {
      let before = std::mem::replace(&mut self.goal, look);
      self.laid = look.laid.unwrap_or(self.scene.laid / self.scene.count());
      if look.slack > 0.0 && before.slack == 0.0 {
         self.scene.tight = 0.0;
      }
      if before.work != Work::None && look.work == Work::None {
         self.celebrate = true;
      }
   }

   /// The first picture is there at once, only an empty board is prepared
   /// before the eyes of the person.
   pub fn show_first(&mut self, look: Look) {
      self.show(look);
      self.dress();
      let is_there = self.laid > 0.0;
      #[cfg(phencord_festive)]
      {
         self.is_first = is_there || self.calm;
      }
      let scene = &mut self.scene;
      scene.seen = f64::from(self.calm);
      scene.drawn = f64::from(is_there || self.calm);
      scene.chalk = f64::from(self.laid < 1.0);
      scene.laid = self.laid * scene.count();
      scene.resting = scene.laid as usize;
      scene.tight = scene.count();
      scene.brass = f64::from(look.brass);
      scene.wound = look.card;
      scene.dirty = scene::EVERYTHING;
      if is_there {
         scene.cord = Some(FreeCord::settled(
            scene.hand_at(),
            scene.beak(),
            Hang::HOOKED,
         ));
         self.play_chord(3.0, 0.8, false);
      }
   }

   pub fn play_chord(&mut self, strength: f64, seconds: f64, from_tail: bool) {
      if !self.calm {
         self.chords.push(Chord {
            strength,
            seconds,
            from_tail,
            at: 0.0,
         });
      }
   }

   pub fn take_next_palette(&mut self) {
      #[cfg(phencord_festive)]
      if !self.calm && self.scene.is_festive {
         self.scene.outfit.hop(150.0, 1.3);
      }
      self.scene.own = (self.scene.own + 1) % BRIGHT_PALETTES;
   }

   pub fn resize(&mut self, view: View) {
      if view != self.scene.view {
         self.scene.resize(view);
      }
   }

   /// Moves everything on by `dt` seconds, returns false when all is still.
   pub fn advance(&mut self, dt: f64) -> bool {
      self.scene.clock += dt;
      let brass = f64::from(self.goal.brass);
      let seen = self.pace(1.0 / 0.3) * dt;
      let steps = [
         self.travel(|scene| &mut scene.seen, 1.0, seen, LIVE),
         self.prepare_board(dt),
         self.fly(dt),
         self.string(dt),
         self.bring_to_rest(),
         self.pull_tight(dt),
         self.dye(dt),
         self.tie_knot(dt),
         self.move_loose_pins(dt),
         self.travel(
            |scene| &mut scene.brass,
            brass,
            self.pace(3.0) * dt,
            CORDS | LIVE,
         ),
         self.swing_strings(dt),
         self.move_free_cord(dt),
         self.wind_card(dt),
         self.raise_buttons(dt),
         #[cfg(phencord_festive)]
         self.dress_bird(dt),
         self.end_work(),
      ];
      steps.contains(&true)
   }

   // ---- The free cord and the card ----

   fn move_free_cord(&mut self, dt: f64) -> bool {
      let is_eager = self.is_eager();
      let scene = &mut self.scene;
      let Some(cord) = &scene.cord else {
         return false;
      };
      let flying = scene.lift > 0.0;
      // All color goes back to the card before the cord comes off.
      let is_plain = scene.dyed == 0.0 && scene.climbed == 0.0;
      let unplugged = self.goal.unplugged && is_plain && scene.all_laid();
      let guided = !flying && scene.laid >= scene.bird.guided_from && !scene.all_laid();
      let how = Hang {
         hooked: !unplugged && !(flying && self.flight.airborne > 0.25),
         guided,
         length: if flying { 372.0 } else { 322.0 },
         pulled: if self.laid == 0.0 && is_eager {
            0.955
         } else {
            1.0
         },
      };
      let hand = scene.hand_at();
      if self.calm {
         if self.settled != Some((hand, how)) {
            self.settled = Some((hand, how));
            scene.cord = Some(FreeCord::settled(hand, scene.beak(), how));
            scene.dirty |= LIVE | MAIN;
         }
         return false;
      }
      let was_on_its_way = cord.reach < 1.0;
      let Some(cord) = &mut scene.cord else {
         return false;
      };
      if !cord.advance(dt, hand, how) {
         return false;
      }
      scene.dirty |= LIVE;
      if was_on_its_way || cord.reach < 1.0 {
         scene.dirty |= MAIN;
      }
      true
   }

   fn wind_card(&mut self, dt: f64) -> bool {
      let goal = &self.goal;
      let count = self.scene.count();
      let to = match goal.work {
         _ if goal.flying || self.scene.flown => 0.0,
         Work::Color => goal.card * (1.0 - self.scene.dyed / count),
         Work::Tighten if goal.dyed > 0.0 => goal.card * (1.0 - self.scene.tight / count),
         Work::Bleach => 1.0 - self.scene.dyed / count,
         _ => goal.card,
      };
      let step = self.pace(2.0) * dt;
      self.travel(|scene| &mut scene.wound, to, step, MAIN)
   }

   /// The hat falls onto the head as soon as there are pins to carry it.
   #[cfg(phencord_festive)]
   fn dress_bird(&mut self, dt: f64) -> bool {
      let scene = &mut self.scene;
      if !scene.is_festive {
         return false;
      }
      let is_there = !scene.flown && scene.drawn >= 1.0;
      if is_there != scene.outfit.worn {
         if is_there {
            scene.outfit.put_on(!self.is_first);
         } else {
            scene.outfit.take_off();
         }
         scene.dirty |= OUTFIT | SHADES;
      }
      self.is_first = false;
      let head = scene.head();
      let lift = smooth(scene.lift);
      let moving = scene
         .outfit
         .advance(dt, head, lift, self.flight.airborne, self.calm);
      if moving {
         // Its shadow lies on the board and goes with it.
         scene.dirty |= OUTFIT | SHADES;
      }
      moving
   }

   fn raise_buttons(&mut self, dt: f64) -> bool {
      let share = (self.pace(20.0) * dt).min(1.0);
      let mut moving = false;
      for (button, layer) in [(CARD_BUTTON, MAIN), (TAG_BUTTON, LABEL)] {
         let to = self.hover[button];
         let raised = &mut self.scene.raised[button];
         let gap = to - *raised;
         if gap == 0.0 {
            continue;
         }
         *raised = if gap.abs() < 0.004 {
            to
         } else {
            *raised + gap * share
         };
         self.scene.dirty |= layer;
         moving = true;
      }
      moving
   }

   fn end_work(&mut self) -> bool {
      if !self.celebrate || self.goal.work != Work::None {
         return false;
      }
      // Something else has happened in the meantime, there is nothing to
      // celebrate.
      if self.goal.knot || self.goal.lost > 0 || self.goal.dyed == 0.0 {
         self.celebrate = false;
         return false;
      }
      let is_done = self.all_tight()
         && self.scene.dyed >= self.dyed_goal()
         && !self.scene.loose.iter().any(LoosePin::is_away);
      if is_done {
         self.celebrate = false;
         if !self.goal.flying {
            self.play_chord(4.0, 0.9, false);
         }
      }
      true
   }

   // ---- The pointer ----

   /// Every stretch between two points is plucked, like the strings of a harp.
   /// Says whether anything moves now.
   pub fn pluck(&mut self, from: Point, to: Point) -> bool {
      let way = distance(from, to);
      if self.calm || self.scene.lift > 0.0 || !(0.4..=260.0).contains(&way) {
         return false;
      }
      let cord = self.scene.cord.as_mut();
      let mut met = cord.is_some_and(|cord| cord.brush(from, to));
      met |= self.scene.pluck(from, to, way);
      #[cfg(phencord_festive)]
      if self.scene.is_festive {
         met |= self.scene.outfit.brush(from, to);
      }
      for looped in &mut self.scene.loops {
         met |= looped.brush(from, to);
      }
      met
   }
}
