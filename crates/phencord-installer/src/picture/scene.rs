//! What the board shows right now. `motion` changes the scene, `layers` paints
//! it.

use std::f64::consts::{
   FRAC_PI_2,
   PI,
   TAU,
};

#[cfg(phencord_festive)]
use super::outfit::{
   Head,
   Outfit,
};
use super::{
   bird::{
      Bird,
      Point,
      Random,
      STAGE_H,
      STAGE_W,
      between,
      distance,
      smooth,
   },
   cord::{
      FreeCord,
      Loop,
   },
   layers::{
      Painted,
      THICK,
   },
   lines::{
      Place,
      Way,
   },
   paint::Color,
};

/// Layers that have to be painted again.
pub type Layers = u8;
pub const BOARD: Layers = 1;
pub const SHADES: Layers = 2;
pub const CORDS: Layers = 4;
pub const LIVE: Layers = 8;
pub const MAIN: Layers = 16;
pub const LABEL: Layers = 32;
#[cfg(phencord_festive)]
pub const OUTFIT: Layers = 64;
#[cfg(phencord_festive)]
pub const EVERYTHING: Layers = 127;
#[cfg(not(phencord_festive))]
pub const EVERYTHING: Layers = 63;

/// A pin that falls out: `out` seconds after it sprang, or `back` from 0 to 1
/// on its way home.
#[derive(Clone, Copy)]
pub struct LoosePin {
   pub pin:  usize,
   pub out:  f64,
   pub back: f64,
}

impl LoosePin {
   pub fn is_away(&self) -> bool {
      self.out > 0.0 && self.back < 1.0
   }
}

/// The stage keeps its shape in the middle of the window, the board fills the
/// rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
   pub width:  f64,
   pub height: f64,
   /// Pixels of the screen for each one of the window.
   pub dpr:    f64,
}

impl View {
   pub fn scale(&self) -> f64 {
      let scale = (self.width / STAGE_W).min(self.height / STAGE_H);
      scale.clamp(0.45, 1.7)
   }

   /// Where the stage begins in the window.
   pub fn corner(&self) -> Point {
      let scale = self.scale();
      [
         (self.width - STAGE_W * scale) / 2.0,
         (self.height - STAGE_H * scale) / 2.0,
      ]
   }

   pub fn to_stage(self, [x, y]: Point) -> Point {
      let [left, top] = self.corner();
      [(x - left) / self.scale(), (y - top) / self.scale()]
   }

   pub(crate) fn place(&self) -> Place {
      let [left, top] = self.corner();
      Place {
         scale: self.scale() * self.dpr,
         left:  left * self.dpr,
         top:   top * self.dpr,
      }
   }
}

pub struct Scene {
   pub bird:    Bird,
   // ---- What is on the board ----
   /// How much of everything on the board is seen, 0 to 1.
   pub seen:    f64,
   /// The plan in chalk and the pins, 0 to 1.
   pub drawn:   f64,
   /// How well the chalk is seen.
   pub chalk:   f64,
   /// Stretches that lie on their pins, counted from the tail.
   pub laid:    f64,
   /// The ones among them that have been painted into the layer of the cords.
   pub resting: usize,
   /// Stretches that have been pulled tight, counted from the tail.
   pub tight:   f64,
   /// Stretches that have their color, counted from the beak.
   pub dyed:    f64,
   pub dye:     Color,
   /// The color under the new one.
   pub below:   Color,
   /// How far the color is up the free cord, 0 to 1.
   pub climbed: f64,
   pub knot:    f64,
   /// Pins are steel until Phencord has been here.
   pub brass:   f64,
   /// Color that is on the card, 0 to 1.
   pub wound:   f64,
   /// The bird is in the air, 0 to 1.
   pub lift:    f64,
   /// It has left the window, only its pins are here.
   pub flown:   bool,
   /// Pins on the floor jump when the pointer is on "Repair".
   pub hop:     f64,

   // ---- For every stretch ----
   /// 0 is tight, 1 hangs.
   pub slack:      Vec<f64>,
   /// How far a plucked stretch moves to each side.
   pub swing:      Vec<f64>,
   pub pitch:      Vec<f64>,
   pub beat:       Vec<f64>,
   pub laid_at:    Vec<f64>,
   /// No two stretches are alike, else a wing would look like a hatched
   /// surface.
   pub tint:       Vec<f64>,
   pub unevenness: Vec<f64>,
   /// Where the shadow of each pin leans to.
   pub lean:       Vec<Point>,

   pub clock:      f64,
   /// The bird is on its pins except in the air.
   pub in_air:     Vec<Point>,
   pub loose:      Vec<LoosePin>,
   pub loops:      Vec<Loop>,
   pub cord:       Option<FreeCord>,
   /// What the bird wears around New Year.
   #[cfg(phencord_festive)]
   pub outfit:     Outfit,
   #[cfg(phencord_festive)]
   pub is_festive: bool,
   /// 1 under the pointer, below 0 while pressed.
   pub raised:     [f64; 2],
   /// The palette the person has chosen.
   pub own:        usize,

   // ---- Pixels ----
   pub view:           View,
   /// Where the stage begins and its scale, when it is not in the middle of the
   /// view.
   pub aside:          Option<(Point, f64)>,
   /// The free cord goes to a card. Without one it is seen in the air only.
   pub has_card:       bool,
   /// How thick a cord is, in units of the stage.
   pub thick:          f64,
   pub dirty:          Layers,
   pub(super) painted: Painted,
}

impl Scene {
   pub fn new() -> Self {
      let bird = Bird::new();
      let count = bird.stretches();
      let random = &mut Random::new(7);
      let mut each =
         |make: fn(f64) -> f64| -> Vec<f64> { (0..count).map(|_| make(random.next())).collect() };
      let tint = each(|r| 0.9 + r * 0.13);
      let unevenness = each(|r| 0.55 + r * 0.9);
      let beat = each(|r| r * TAU);
      let lean = (0..bird.pins.len())
         .map(|_| [(random.next() - 0.5) * 1.7, (random.next() - 0.5) * 2.0])
         .collect();
      let loose_pin = |pin| {
         LoosePin {
            pin,
            out: 0.0,
            back: 1.0,
         }
      };
      Self {
         seen: 1.0,
         drawn: 0.0,
         chalk: 1.0,
         laid: 0.0,
         resting: 0,
         tight: 0.0,
         dyed: 0.0,
         dye: Color::Bright(0),
         below: Color::Undyed,
         climbed: 0.0,
         knot: 0.0,
         brass: 0.0,
         wound: 1.0,
         lift: 0.0,
         flown: false,
         hop: 0.0,
         slack: vec![0.0; count],
         swing: vec![0.0; count],
         pitch: bird
            .length
            .iter()
            .map(|length| (2300.0 / length.max(1.0)).clamp(7.0, 15.0) * TAU)
            .collect(),
         beat,
         laid_at: vec![0.0; count],
         tint,
         unevenness,
         lean,
         clock: 0.0,
         in_air: bird.pins.clone(),
         loose: bird.loose.map(loose_pin).to_vec(),
         loops: Loop::all_of(&bird),
         cord: None,
         #[cfg(phencord_festive)]
         outfit: Outfit::new(),
         #[cfg(phencord_festive)]
         is_festive: false,
         raised: [0.0; 2],
         own: 0,
         view: View {
            width:  STAGE_W,
            height: STAGE_H,
            dpr:    1.0,
         },
         aside: None,
         has_card: true,
         thick: THICK,
         dirty: EVERYTHING,
         painted: Painted::new(),
         bird,
      }
   }

   pub fn corner(&self) -> Point {
      self
         .aside
         .map_or_else(|| self.view.corner(), |(corner, _)| corner)
   }

   pub fn scale(&self) -> f64 {
      self
         .aside
         .map_or_else(|| self.view.scale(), |(_, scale)| scale)
   }

   pub(super) fn place(&self) -> Place {
      let [left, top] = self.corner();
      let dpr = self.view.dpr;
      Place {
         scale: self.scale() * dpr,
         left:  left * dpr,
         top:   top * dpr,
      }
   }

   pub fn count(&self) -> f64 {
      self.bird.stretches() as f64
   }

   #[cfg(phencord_festive)]
   pub fn head(&self) -> Head {
      Head::of(&self.bird, &self.in_air)
   }

   pub fn all_laid(&self) -> bool {
      self.laid >= self.count()
   }

   // ---- Stretches ----

   pub(super) fn bend_of(&self, i: usize) -> f64 {
      if self.swing[i] > 0.0 {
         self.swing[i] * (self.beat[i] + self.clock * self.pitch[i]).sin()
      } else {
         0.0
      }
   }

   /// `aside` is the distance of the middle from the straight line.
   pub(super) fn way_of(&self, i: usize, aside: f64, [dx, dy]: Point) -> Way {
      let end = |pin: usize| [self.in_air[pin][0] + dx, self.in_air[pin][1] + dy];
      let [a, b] = [end(self.bird.from[i]), end(self.bird.to[i])];
      let length = self.bird.length[i];
      let sag = self.slack[i] * (length * 0.02 + 1.0) * self.unevenness[i];
      if sag < 0.05 && aside.abs() < 0.05 {
         return (a, None, b);
      }
      let out = aside * 2.0 / length.max(1.0e-6);
      let middle = between(a, b, 0.5);
      let bend = [
         middle[0] - (b[1] - a[1]) * out,
         middle[1] + (b[0] - a[0]) * out + sag * 2.0,
      ];
      (a, Some(bend), b)
   }

   pub(super) fn hangs(&self, i: usize) -> bool {
      self.bird.loop_of[i].is_some_and(|which| self.loops[which].held < 1.0)
   }

   /// Where the free cord begins: at the ring that leads it, later in the beak.
   pub fn hand_at(&self) -> Point {
      let pins = &self.bird.pins;
      if self.lift > 0.0 {
         return self.in_air[self.bird.beak];
      }
      if self.laid <= 0.0 {
         return pins[self.bird.root];
      }
      if self.all_laid() {
         return pins[self.bird.beak];
      }
      let [a, b] = self.bird.ends(self.laid as usize);
      between(a, b, smooth(self.laid.fract()))
   }

   pub fn beak(&self) -> Point {
      self.bird.pins[self.bird.beak]
   }

   pub fn is_over_bird(&self, [x, y]: Point) -> bool {
      self.lift == 0.0
         && (0..self.resting).any(|i| {
            let [a, b] = self.bird.ends(i);
            let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
            let t = ((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy);
            distance([x, y], between(a, b, t.clamp(0.0, 1.0))) < 9.0
         })
   }

   /// Plucks every stretch between two points, `way` is the distance between
   /// them.
   /// Says whether a stretch was met.
   pub(super) fn pluck(&mut self, from: Point, to: Point, way: f64) -> bool {
      let mut met = false;
      let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
      for i in (0..self.resting)
         .filter(|&i| !self.hangs(i))
         .collect::<Vec<_>>()
      {
         let [a, b] = self.bird.ends(i);
         let [ex, ey] = [b[0] - a[0], b[1] - a[1]];
         let cross = dx * ey - dy * ex;
         if cross == 0.0 {
            continue;
         }
         let [x, y] = [a[0] - from[0], a[1] - from[1]];
         let on_way = (x * ey - y * ex) / cross;
         let on_stretch = (x * dy - y * dx) / cross;
         if !(0.0..=1.0).contains(&on_way) || !(0.02..=0.98).contains(&on_stretch) {
            continue;
         }
         let strength = (1.2 + way * 0.16).min(6.5)
            * (PI * on_stretch).sin()
            * (self.bird.length[i] / 150.0).clamp(0.12, 1.0);
         if strength > self.swing[i] {
            self.swing[i] = strength;
            // It starts to the side to which the pointer goes.
            let side = if cross < 0.0 { FRAC_PI_2 } else { -FRAC_PI_2 };
            self.beat[i] = side - self.clock * self.pitch[i];
            met = true;
         }
      }
      met
   }
}
