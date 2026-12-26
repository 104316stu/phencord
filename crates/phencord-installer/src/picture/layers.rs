//! How the layers of the board are painted, and the buttons that lie on it.

use std::f64::consts::PI;

use tiny_skia::{
   LineCap,
   Transform,
};

#[cfg(phencord_festive)]
use super::outfit::{
   self,
   FestiveAssets,
};
use super::{
   bird::{
      Point,
      between,
      lerp,
      smooth,
   },
   board,
   canvas::{
      Canvas,
      Rgb,
      Trace,
      ink,
      lit,
      wash,
   },
   cord::{
      FreeCord,
      LINKS,
   },
   lines::{
      self,
      Coat,
      Dye,
      Line,
      Place,
   },
   logo,
   paint::{
      Chalk,
      Climb,
      Color,
      Pins,
      SHADOW,
      paint_chalk,
      paint_chalk_ring,
      paint_fallen_pin,
      paint_free_cord,
      paint_ring,
      paint_tangle,
   },
   paper::{
      self,
      Desk,
   },
   scene::{
      BOARD,
      CORDS,
      EVERYTHING,
      LIVE,
      LoosePin,
      SHADES,
      Scene,
      View,
   },
};

pub(super) const THICK: f64 = 1.3;
const OUTLINE_INK: Dye = Dye::Plain([5, 24, 30]);
/// The shadows of the bird are one layer, seen that much.
pub(super) const SHADE: u32 = 102;

/// A finished picture: blue, green, red and opacity of every pixel.
pub struct Image {
   pub width:  u32,
   pub height: u32,
   pub pixels: Vec<u8>,
}

/// What has been painted so far, each layer on its own.
pub struct Painted {
   pub(super) desk:    Desk,
   #[cfg(phencord_festive)]
   pub(super) festive: Option<FestiveAssets>,
   #[cfg(phencord_festive)]
   pub(super) worn:    Option<(Image, [f64; 2])>,
   pub(super) board:   Vec<u8>,
   /// How much of each pixel lies in a shadow.
   pub(super) shades:  Vec<u8>,
   pub(super) cords:   Canvas,
   pub(super) live:    Canvas,
   /// Colors by the height on the board, for the dyes that were needed.
   heights:            Vec<(Color, Vec<Rgb>)>,
}

impl Painted {
   pub fn new() -> Self {
      Self {
         desk:                             Desk {
            pins:   Pins::new(1.0),
            fibers: paper::make_fibers(),
         },
         #[cfg(phencord_festive)]
         festive:                          None,
         #[cfg(phencord_festive)]
         worn:                             None,
         board:                            Vec::new(),
         shades:                           Vec::new(),
         cords:                            Canvas::new(1.0, 1.0),
         live:                             Canvas::new(1.0, 1.0),
         heights:                          Vec::new(),
      }
   }
}

/// Fallen pins lie at the lower edge of the window: x, height, angle.
const FLOOR: [[f64; 3]; 3] = [[356.0, 9.5, -0.32], [398.0, 8.0, 0.16], [433.0, 9.0, 2.78]];

/// A pin on the floor or on its way there.
struct Fallen {
   at:    Point,
   angle: f64,
   size:  f64,
}

impl Scene {
   /// Makes sure that the colors for this dye are at hand.
   fn mix_dyes(&mut self) {
      for dye in [self.dye, self.below] {
         if dye != Color::Undyed && !self.painted.heights.iter().any(|(known, _)| *known == dye) {
            self.painted.heights.push((dye, dye.by_height()));
         }
      }
   }

   fn ink_of(&self, i: usize, dye: Color) -> Dye<'_> {
      match self.painted.heights.iter().find(|(known, _)| *known == dye) {
         Some((_, colors)) => Dye::ByHeight(colors, self.tint[i]),
         None => Dye::Plain(lit(dye.at_height(0.0), self.tint[i]).map(|part| part as u8)),
      }
   }

   /// How much of a stretch has its color, 0 to 1.
   fn dyed_share(&self, i: usize) -> f64 {
      (self.dyed - (self.count() - 1.0 - i as f64)).clamp(0.0, 1.0)
   }

   fn lines_of<'a>(&'a self, i: usize, place: Place, lines: &mut Vec<Line<'a>>) {
      let coat = |width, alpha, dye| Coat { width, alpha, dye };
      let [a, b] = self.bird.ends(i);
      let mut line = |way, coats| lines.push(Line::new(place, way, [a[1], b[1]], coats));
      let still = self.way_of(i, self.bend_of(i), [0.0, 0.0]);
      let dyed = self.dyed_share(i);
      let ink = self.ink_of(i, if dyed >= 1.0 { self.dye } else { self.below });
      // The dark outline lets it lie on the stretches below.
      let outline = coat(self.thick + 0.95, 0.42, OUTLINE_INK);
      let swing = self.swing[i];
      if swing > 0.5 {
         // A string that moves is a blur between its two ends.
         line(still, vec![outline]);
         for aside in [swing, -swing] {
            line(self.way_of(i, aside, [0.0, 0.0]), vec![coat(
               self.thick, 0.3, ink,
            )]);
         }
         line(still, vec![coat(self.thick, 1.0, ink)]);
      } else {
         line(still, vec![outline, coat(self.thick, 1.0, ink)]);
      }
      if dyed > 0.0 && dyed < 1.0 {
         // The color is just running through this one.
         let end = between(b, a, dyed);
         let new = coat(self.thick, 1.0, self.ink_of(i, self.dye));
         lines.push(Line::new(place, (b, None, end), [b[1], end[1]], vec![new]));
      }
   }

   fn paint_loop(&self, canvas: &mut Canvas, which: usize) {
      let looped = &self.loops[which];
      let place = looped.place;
      let strands = looped.strands(&self.bird, self.unevenness[place.stretch]);
      let height = between(self.bird.pins[place.a], self.bird.pins[place.pin], 0.5)[1];
      let dye = if self.dyed > 0.0 {
         self.dye
      } else {
         self.below
      };
      let color = lit(dye.at_height(height), self.tint[place.stretch]);
      let half_turn = |i: usize| (strands.phase[i] / PI).floor();
      let [mut from, mut turn] = [0, 0];
      while from < 60 {
         let mut to = from + 1;
         while to < 60 && half_turn(to) == half_turn(from) {
            to += 1;
         }
         let order = if turn % 2 == 1 {
            [&strands.left, &strands.right]
         } else {
            [&strands.right, &strands.left]
         };
         for strand in order {
            let way = |trace: &mut Trace| {
               trace.through(&strand[from..=to]);
            };
            let dark = wash(0x05_181E, 0.5);
            canvas.stroke_with(self.thick + 1.1, dark, LineCap::Butt, None, way);
            canvas.stroke(self.thick, ink(color), way);
         }
         from = to;
         turn += 1;
      }
   }

   // ---- Pins ----

   /// While the board is being prepared the pins come one after the other, in
   /// the order in which the cord will meet them.
   fn pin_is_in(&self, pin: usize) -> f64 {
      if self.drawn >= 1.0 {
         return 1.0;
      }
      let order = self.bird.pin_order[pin] * 0.96;
      ((self.drawn * 1.5 - 0.42 - order) / 0.1).clamp(0.0, 1.0)
   }

   fn is_out(&self, pin: usize) -> bool {
      self
         .loose
         .iter()
         .any(|loose| loose.pin == pin && loose.is_away())
   }

   fn paint_pins(&self, canvas: &mut Canvas) {
      let pins = &self.painted.desk.pins;
      for (pin, &[x, y]) in self.bird.pins.iter().enumerate() {
         let is_eye = pin == self.bird.eye;
         if self.is_out(pin) || (is_eye && self.lift > 0.0) {
            continue;
         }
         let metal = if is_eye { &pins.eye } else { &pins.steel };
         let there = self.pin_is_in(pin);
         if there < 1.0 {
            let at = [x, y - 5.0 * (1.0 - there)];
            canvas.stamp(metal, at, there, 2.4 - 1.4 * there);
            continue;
         }
         // A pin turns to brass when the color reaches it.
         let reached = ((self.dyed - self.bird.color_reaches[pin]) / 3.0).clamp(0.0, 1.0);
         let brass = if is_eye { 0.0 } else { self.brass.max(reached) };
         if brass < 1.0 {
            canvas.stamp(metal, [x, y], 1.0, 1.0);
         }
         canvas.stamp(&pins.brass, [x, y], brass, 1.0);
      }
   }

   /// Where a pin is some seconds after it sprang out: a jump, a fall, two
   /// bounces.
   fn fallen(&self, loose: &LoosePin, index: usize) -> Fallen {
      let [x0, y0] = self.bird.pins[loose.pin];
      let [x1, above, lies] = FLOOR[index];
      let [_, top] = self.corner();
      let ground = (self.view.height - top) / self.scale() - above;
      let [jump, gravity] = [300.0f64, 1500.0];
      let deep = 2.0 * gravity * (ground - y0).max(0.0);
      let landing = (jump + (jump * jump + deep).sqrt()) / gravity;
      let after = loose.out - landing;
      let mut y = ground;
      if after < 0.0 {
         y = y0 - jump * loose.out + gravity * loose.out * loose.out / 2.0;
      } else if after < 0.26 {
         y -= 17.0 * (PI * after / 0.26).sin();
      } else if after < 0.42 {
         y -= 5.0 * (PI * (after - 0.26) / 0.16).sin();
      }
      y -= (self.clock * 9.0 + index as f64 * 1.3).sin().abs() * self.hop * 7.0;
      let roll = if after < 0.0 {
         0.88 * loose.out / landing
      } else {
         0.88 + 0.12 * smooth((after / 0.42).clamp(0.0, 1.0))
      };
      Fallen {
         at:    [lerp(x0, x1, roll), y],
         angle: lies - 11.0 * (1.0 - (loose.out / (landing + 0.42)).clamp(0.0, 1.0)),
         size:  lerp(0.55, 1.0, (loose.out / 0.3).clamp(0.0, 1.0)),
      }
   }

   fn paint_loose_pins(&self, canvas: &mut Canvas) {
      for (i, loose) in self.loose.iter().enumerate() {
         if !loose.is_away() {
            continue;
         }
         let home = self.bird.pins[loose.pin];
         canvas.disc(home, 1.5, wash(SHADOW, 1.0));
         let drawn = ((loose.out - 0.75) / 0.45).clamp(0.0, 1.0);
         paint_chalk_ring(canvas, home, i, 1.0 - loose.back, drawn);
         let fallen = self.fallen(loose, i);
         let way = smooth(loose.back);
         let arc = (way * PI).sin();
         let [x, y] = between(fallen.at, home, way);
         paint_fallen_pin(
            canvas,
            [x - arc * 60.0, y - arc * 40.0],
            fallen.angle + way * 5.0,
            fallen.size * (1.0 - way * 0.5),
         );
      }
   }

   // ---- Whole layers ----

   /// The higher the bird is, the further away is its shadow.
   fn shadow_offset(&self) -> Point {
      let up = smooth(self.lift);
      [8.0 + up * 30.0, 11.0 + up * 42.0]
   }

   fn paint_shades(&mut self) {
      let mut shades = std::mem::take(&mut self.painted.shades);
      shades.fill(0);
      let place = self.place();
      let offset = self.shadow_offset();
      let line = |a, b| Line::plain(place, (a, None, b));
      let mut lines = Vec::with_capacity(self.resting);
      for i in (0..self.resting).filter(|&i| !self.hangs(i)) {
         let way = self.way_of(i, self.bend_of(i), offset);
         lines.push(Line::plain(place, way));
      }
      for looped in &self.loops {
         if looped.held >= 1.0 || !self.all_laid() {
            continue;
         }
         let unevenness = self.unevenness[looped.place.stretch];
         let strands = looped.strands(&self.bird, unevenness);
         for strand in [strands.left, strands.right] {
            for pair in strand.windows(2) {
               let [a, b] = [pair[0], pair[1]].map(|[x, y]| [x + offset[0], y + offset[1]]);
               lines.push(line(a, b));
            }
         }
      }
      let columns = self.painted.cords.width();
      lines::cover_with(&mut shades, columns, place, self.thick + 0.25, &lines);

      // Every pin is a small post.
      let mut posts = Vec::new();
      let mut heads = Vec::new();
      for (pin, &[x, y]) in self.bird.pins.iter().enumerate() {
         if self.is_out(pin) || self.pin_is_in(pin) < 1.0 {
            continue;
         }
         let [right, down] = self.lean[pin];
         let is_eye = pin == self.bird.eye;
         if !is_eye {
            let foot = [x + 7.4 + right, y + 10.2 + down];
            posts.push(line([x + 1.0, y + 1.4], foot));
         }
         // A dot is a very short and thick line.
         let head = [x + 8.4 + right, y + 11.6 + down];
         heads.push((head, if is_eye { 4.8 } else { 2.4 }));
      }
      lines::cover_with(&mut shades, columns, place, 1.5, &posts);
      for (head, radius) in heads {
         lines::cover_disc(&mut shades, columns, place, head, radius);
      }
      #[cfg(phencord_festive)]
      if let Some((worn, corner)) = &self.painted.worn {
         outfit::paint_shadow(&mut shades, columns, place, offset, worn, *corner);
      }
      self.painted.shades = shades;
   }

   fn paint_plan(&self, canvas: &mut Canvas) {
      for (i, line) in self.bird.plan.iter().enumerate() {
         let covered = ((self.laid - line.from) / 24.0).clamp(0.0, 1.0);
         let begins = i as f64 / self.bird.plan.len() as f64 * 0.75;
         paint_chalk(canvas, &line.points, Chalk {
            alpha: 0.5 * self.chalk * (1.0 - covered),
            width: 0.8,
            seed:  i,
            firm:  0.0,
            share: ((self.drawn * 1.5 - begins) / 0.4).clamp(0.0, 1.0),
         });
      }
   }

   fn paint_cords(&mut self) {
      let mut canvas = std::mem::replace(&mut self.painted.cords, Canvas::new(1.0, 1.0));
      let place = self.place();
      canvas.clear();
      if !self.all_laid() && self.chalk > 0.0 {
         self.paint_plan(&mut canvas);
      }
      let mut lines = Vec::with_capacity(self.resting);
      if self.lift > 0.0 {
         self.paint_pins(&mut canvas);
         for i in 0..self.bird.stretches() {
            self.lines_of(i, place, &mut lines);
         }
         lines::paint(&mut canvas, place, &lines);
         let eye = self.in_air[self.bird.eye];
         canvas.stamp(&self.painted.desk.pins.eye, eye, 1.0, 1.0);
      } else {
         for i in (0..self.resting).filter(|&i| !self.hangs(i)) {
            self.lines_of(i, place, &mut lines);
         }
         lines::paint(&mut canvas, place, &lines);
         if self.all_laid() {
            for which in 0..self.loops.len() {
               if self.loops[which].held < 1.0 {
                  self.paint_loop(&mut canvas, which);
               }
            }
         }
         self.paint_pins(&mut canvas);
         self.paint_loose_pins(&mut canvas);
      }
      drop(lines);
      self.painted.cords = canvas;
   }

   /// The free cord and everything that still moves while the bird is being
   /// strung.
   fn paint_live(&mut self) {
      let mut canvas = std::mem::replace(&mut self.painted.live, Canvas::new(1.0, 1.0));
      let place = self.place();
      canvas.clear();
      let mut lines = Vec::new();
      for i in self.resting..self.laid as usize {
         self.lines_of(i, place, &mut lines);
      }
      let hand = self.hand_at();
      let stringing = self.lift <= 0.0 && self.laid > 0.0 && !self.all_laid();
      let start = stringing.then(|| {
         let i = self.laid as usize;
         let is_dyed = self.dyed > self.count() - 1.0 - i as f64;
         let start = self.bird.ends(i)[0];
         let coats = vec![
            Coat {
               width: self.thick + 0.95,
               alpha: 0.42,
               dye:   OUTLINE_INK,
            },
            Coat {
               width: self.thick,
               alpha: 1.0,
               dye:   self.ink_of(i, if is_dyed { self.dye } else { self.below }),
            },
         ];
         let heights = [start[1], hand[1]];
         lines.push(Line::new(place, (start, None, hand), heights, coats));
         start
      });
      lines::paint(&mut canvas, place, &lines);
      drop(lines);
      let pins = &self.painted.desk.pins;
      if let Some(start) = start {
         canvas.stamp(&pins.steel, start, 1.0, 1.0);
      }
      if let Some(cord) = &self.cord {
         self.paint_cord(&mut canvas, cord, hand, stringing);
      }
      self.painted.live = canvas;
   }

   fn paint_cord(&self, canvas: &mut Canvas, cord: &FreeCord, hand: Point, stringing: bool) {
      let points = cord.points();
      let color = self.dye.of_cord();
      if self.has_card || self.lift > 0.0 {
         paint_free_cord(canvas, &points, &Climb {
            color,
            below: self.below.of_cord(),
            climbed: self.climbed,
            frayed: !cord.hooked,
         });
      }
      if self.knot > 0.0 {
         // Beside the words where the cord hangs plumb, else in its middle.
         let away = |point: &&Point| ((point[1] - 424.0).abs() * 1000.0) as i64;
         let beside = points.iter().min_by_key(away);
         let plumb = cord.is_guided() || self.all_laid();
         let [x, y] = match beside {
            Some(&point) if plumb => point,
            _ => points[LINKS / 2],
         };
         let size = smooth(self.knot);
         paint_tangle(canvas, [x - 11.0 * size, y], size, color);
      }
      let pins = &self.painted.desk.pins;
      if stringing {
         paint_ring(canvas, hand);
      } else if self.lift <= 0.0 && self.laid > 0.0 {
         let is_brass = self.brass > 0.0 || self.dyed > 1.0;
         let pin = if is_brass { &pins.brass } else { &pins.steel };
         canvas.stamp(pin, hand, 1.0, 1.0);
      } else if self.lift <= 0.0 {
         for pin in [self.bird.root, self.bird.belly] {
            canvas.stamp(&pins.steel, self.bird.pins[pin], 1.0, 1.0);
         }
      }
   }

   // ---- All layers ----

   pub fn resize(&mut self, view: View) {
      self.resize_aside(view, None);
   }

   /// `aside` is where the stage begins in the view and its scale.
   pub fn resize_aside(&mut self, view: View, aside: Option<(Point, f64)>) {
      let before = self.scale() * self.view.dpr;
      let is_new = self.painted.shades.is_empty();
      (self.view, self.aside) = (view, aside);
      let sharpness = self.scale() * view.dpr;
      if sharpness != before || is_new {
         self.painted.desk.pins = Pins::new(sharpness);
         #[cfg(phencord_festive)]
         self.ensure_festive(sharpness);
      }
      self.dirty = EVERYTHING;
   }

   /// Paints the layers that are dirty and puts them on the board.
   pub fn paint_board(&mut self) -> Image {
      self.paint_layers(true);
      self.stack()
   }

   pub(super) fn paint_layers(&mut self, has_board: bool) {
      self.mix_dyes();
      let [width, height] = [self.view.width, self.view.height].map(|side| side * self.view.dpr);
      if self.dirty & BOARD != 0 {
         for layer in [&mut self.painted.cords, &mut self.painted.live] {
            *layer = Canvas::new(width, height);
         }
         let place = self.place();
         let at = Transform::from_row(
            place.scale as f32,
            0.0,
            0.0,
            place.scale as f32,
            place.left as f32,
            place.top as f32,
         );
         [self.painted.cords.at, self.painted.live.at] = [at, at];
         self.painted.shades = vec![0; self.painted.cords.width() * self.painted.cords.height()];
         let columns = self.painted.cords.width();
         if has_board {
            self.painted.board = board::paint(columns, self.painted.cords.height());
            logo::paint(&mut self.painted.board, columns, place);
            #[cfg(phencord_festive)]
            self.paint_garland(columns);
         }
      }
      if self.dirty & SHADES != 0 {
         #[cfg(phencord_festive)]
         self.dress();
         self.paint_shades();
      }
      if self.dirty & CORDS != 0 {
         self.paint_cords();
      }
      if self.dirty & LIVE != 0 {
         self.paint_live();
      }
      self.dirty &= !(BOARD | SHADES | CORDS | LIVE);
   }

   /// All layers on each other.
   fn stack(&self) -> Image {
      let mut pixels = self.painted.board.clone();
      let shadow = [0x1C, 0x16, 0x03];
      let seen = (self.seen * 255.0) as u32;
      let columns = self.painted.cords.width();
      let layers = [
         self.painted.cords.pixels.data(),
         self.painted.live.pixels.data(),
      ];
      let stack_rows = |first: usize, pixels: &mut [u8]| {
         let shades = &self.painted.shades[first * columns..];
         let layers = layers.map(|layer| &layer[first * columns * 4..]);
         for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let shade = u32::from(shades[i]) * SHADE / 255 * seen / 255;
            if shade > 0 {
               for (under, over) in pixel.iter_mut().zip(shadow) {
                  let sum = u32::from(*under) * (255 - shade) + over * shade;
                  *under = ((sum * 257 + 32_768) >> 16) as u8;
               }
            }
            for layer in layers {
               let over = &layer[i * 4..i * 4 + 4];
               if over[3] == 0 {
                  continue;
               }
               let rest = 255 - u32::from(over[3]) * seen / 255;
               for k in 0..3 {
                  let under = (u32::from(pixel[k]) * rest * 257 + 32_768) >> 16;
                  let over = u32::from(over[2 - k]) * seen / 255;
                  pixel[k] = (under + over).min(255) as u8;
               }
            }
         }
      };
      lines::in_bands(&mut pixels, columns * 4, stack_rows);
      Image {
         width: columns as u32,
         height: self.painted.cords.height() as u32,
         pixels,
      }
   }
}
