//! All pictures of growing snow in one file, one below the other. A few of them
//! lie over each other in a frame that shows no more than them.
//!
//! Discord puts every picture on whole pixels, one that moves by less would
//! jump. So a stage lies there, and the next one over it, more and more opaque.
//! No edge of the snow is farther than one row from where it was a stage
//! before, and then the eye sees it glide. For that a row of texels has to be
//! as high as a pixel, or as some of them.
//!
//! What is half transparent and does not move would get darker while it lies
//! there twice. So the shadow of the snow has pictures of its own that take
//! turns, one fades away while the next one comes. And snow on a straight edge
//! is cut along it. What lies above has a picture for every stage. What hangs
//! below has a few, that come out from behind the edge row by row. Snow on a
//! round corner has soft borders that stay, there only what the next stage has
//! more is laid over.
//!
//! Every picture goes on for one row behind its frame, because a frame ends
//! where Discord has put it, and that may be inside of a pixel.

use super::{
   Color,
   DRIPS,
   LARGEST_SIDE,
   MOST_TEXELS,
   Part,
   ROOM,
   Side,
   Snow,
   UNEVEN,
   depth_of,
   drips_at,
   lacking,
   texels,
};

const MOST_STAGES: f32 = 48.0;
/// From one picture of the shadow to the next, it follows the drips so many
/// points.
const SHADOW_STEP: f32 = 1.5;
/// A picture that is less opaque than this can be left out of a narrow piece of
/// snow, and when it is so nearly opaque nobody sees the one below it. An edge
/// is a tenth of a pixel away from its place then.
const HARDLY: f32 = 0.1;
/// Nobody sees the rows if there are so many for a point.
const FINEST: f32 = 3.0;

/// How many texels a point has on a screen with so many `pixels` for it.
pub fn texels_for(pixels: f32) -> f32 {
   let pixels = if pixels.is_finite() {
      pixels.clamp(0.25, 16.0)
   } else {
      1.0
   };
   pixels / (pixels / FINEST).ceil()
}

/// Where the pictures of a pile lie in the file. The rows there are texels, the
/// rows of an element are counted from the upper side of the theme's picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
   pub width:  usize,
   pub rows:   usize,
   /// Rows for one point.
   pub texels: f32,
   /// The row right below a straight edge.
   edge:       usize,
   /// The snow at every stage. On a straight edge only what lies above it.
   stages:     Vec<Block>,
   /// What every stage lacks to be the next one, on a round corner.
   lacks:      Vec<Block>,
   /// The shadow of more and more snow, on a straight edge.
   shadows:    Vec<Block>,
   /// Longer and longer drips below a straight edge.
   drips:      Vec<Drip>,
}

/// A picture in the file.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Block {
   /// Its first row in the file,
   from: usize,
   /// and which row of an element that is.
   top:  usize,
   rows: usize,
}

/// A picture of drips. The longest one ends so many rows below the edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drip {
   block: Block,
   long:  usize,
}

/// Some rows of the element, and what is shown there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
   pub top:  usize,
   pub rows: usize,
   pictures: [Shown; 4],
}

/// One of the pictures.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shown {
   /// The row of the file that is the first one in the frame.
   pub from:    usize,
   pub opacity: f32,
}

impl Frame {
   /// One over the other.
   pub fn pictures(&self) -> impl Iterator<Item = &Shown> {
      self.pictures.iter().filter(|shown| shown.opacity > 0.0)
   }
}

impl Block {
   fn part(self, texels: f32, side: Side) -> Part {
      Part {
         top: self.top as f32 / texels,
         rows: self.rows,
         side,
      }
   }

   /// Shown so that `row` of the element is the first one in the frame.
   fn shown(self, row: usize, opacity: f32) -> Shown {
      Shown {
         from: self.from + row - self.top,
         opacity,
      }
   }
}

impl Sheet {
   /// What has to be shown for snow of this `depth`. Swept snow is in many
   /// `narrow` pieces, they do without what is hardly there.
   pub fn shown(&self, depth: f32, is_narrow: bool) -> impl Iterator<Item = Frame> {
      let depth = depth.clamp(0.0, 1.0);
      let hardly = if is_narrow { HARDLY } else { 0.0 };
      // How many steps are behind, and how far the next one is.
      let reached = |at: f32| {
         let behind = (at + hardly).floor();
         let next = at - behind;
         (behind, if next <= hardly { 0.0 } else { next })
      };
      let none = Shown::default();

      let (stage, next) = reached(depth * self.stages.len() as f32);
      let stage = stage as usize;
      let now = self.stages[stage.max(1) - 1];
      let after = if stage == 0 || self.lacks.is_empty() {
         self.stages.get(stage)
      } else {
         self.lacks.get(stage - 1)
      };
      let snow = Frame {
         top:      now.top,
         rows:     now.rows - 1,
         pictures: [
            now.shown(now.top, f32::from(stage > 0)),
            after.map_or(none, |after| after.shown(now.top, next)),
            none,
            none,
         ],
      };

      let below = (!self.shadows.is_empty()).then(|| {
         let (dark, darker) = reached(depth * self.shadows.len() as f32);
         let dark = dark as usize;
         let now = self.shadows[dark.max(1) - 1];
         let after = self.shadows.get(dark);
         let longest = self.drips.last().map_or(0, |drip| drip.long);
         let (out, farther) = reached(longest as f32 * drips_at(depth));
         // Pulled back behind the edge until only so many rows are out.
         let drip = |out: usize, opacity: f32| {
            let enough = |drip: &&Drip| out > 0 && drip.long >= out;
            self.drips.iter().find(enough).map_or(none, |drip| {
               drip.block.shown(self.edge + drip.long - out, opacity)
            })
         };
         Frame {
            top:      self.edge,
            rows:     now.top + now.rows - 1 - self.edge,
            pictures: [
               now.shown(self.edge, if dark > 0 { 1.0 - darker } else { 0.0 }),
               after.map_or(none, |after| after.shown(self.edge, darker)),
               drip(out as usize, 1.0),
               drip(out as usize + 1, farther),
            ],
         }
      });
      let frames = [Some(snow), below].into_iter().flatten();
      frames.filter(|frame| frame.rows > 0)
   }
}

impl Snow {
   /// Where all pictures lie. `None` when they are too large.
   pub fn sheet(&self) -> Option<Sheet> {
      let mut rows = 0;
      // One row more than what is seen of it.
      let mut add = |top: usize, end: usize| {
         let block = Block {
            from: rows,
            top,
            rows: end + 1 - top,
         };
         rows += block.rows;
         block
      };
      let row = |points: f32| points * self.texels;
      let end = row(self.tall).ceil() as usize;
      let edge = row(self.edge).round() as usize;

      // No column grows by more than a row until the next stage, and on a round
      // corner no drip does.
      let grows = self.high * (1.0 + UNEVEN);
      let falls = self.deep / (1.0 - DRIPS);
      let most = if self.is_straight {
         grows
      } else {
         grows.max(falls)
      };
      let count = row(most).ceil().clamp(1.0, MOST_STAGES) as usize;
      let foot = if self.is_straight { edge } else { end };
      let stages: Vec<Block> = (1..=count)
         .map(|stage| {
            // The next one is higher, and they are seen in the same frame.
            let next = (stage + 1).min(count) as f32 / count as f32;
            let top = row(self.crest(next) - ROOM).max(0.0) as usize;
            add(top.min(foot), foot)
         })
         .collect();
      let lacks: &[Block] = if self.is_straight {
         &[]
      } else {
         &stages[..count - 1]
      };
      let lacks = lacks.iter().map(|now| add(now.top, end)).collect();

      let mut shadows = Vec::new();
      let mut drips = Vec::new();
      if self.is_straight {
         let behind = edge.saturating_sub(1);
         let long = row(self.deep).ceil() as usize;
         let count = (falls / SHADOW_STEP).ceil().clamp(1.0, MOST_STAGES) as usize;
         // How many rows have to be seen while the picture with this number is
         // the last one that is there.
         let seen = |number: usize| {
            let next = (number + 1).min(count) as f32 / count as f32;
            let out = edge + (long as f32 * drips_at(next)).ceil() as usize;
            let dark = row(self.shadow_end(next)).ceil() as usize;
            dark.max(out).clamp(edge, end)
         };
         shadows.extend((1..=count).map(|number| add(behind, seen(number))));

         // Drips are white at the edge and darker at their ends. One that is
         // pulled back too far would show the wrong color at the edge, so there
         // is one more picture for every quarter of their length.
         let shorter = |&long: &usize| Some((long * 3 / 4).min(long.max(2) - 2));
         let lengths = std::iter::successors(Some(long), shorter);
         let mut lengths: Vec<usize> = lengths.take_while(|&long| long > 0).collect();
         lengths.reverse();
         let mut before = 0;
         for now in lengths {
            // It stays until one more row is out. Below it the frame has to be
            // empty, also when it is pulled back.
            let depth = depth_of((now + 1) as f32 / long as f32).min(1.0);
            let last = ((depth * count as f32 + HARDLY) as usize).max(1);
            let block = add(behind, seen(last) + now - before);
            drips.push(Drip { block, long: now });
            before = now;
         }
      }
      let sheet = Sheet {
         width: self.width(),
         rows,
         texels: self.texels,
         edge,
         stages,
         lacks,
         shadows,
         drips,
      };
      let fits = rows <= LARGEST_SIDE as usize && sheet.width * rows <= MOST_TEXELS;
      fits.then_some(sheet)
   }

   /// All rows of the file, from [`Snow::sheet`].
   pub fn draw(&self, sheet: &Sheet) -> Vec<u8> {
      let mut file = Vec::with_capacity(sheet.width * sheet.rows * 4);
      let mut put = |block: &Block, colors: &[Color]| file.extend(texels(colors, block.rows));
      let part = |block: &Block, side: Side| block.part(self.texels, side);
      let depth = |number: usize, of: &[Block]| number as f32 / of.len() as f32;

      let side = if self.is_straight {
         Side::Above
      } else {
         Side::Both
      };
      let stage = |number: usize, block: &Block| {
         self.at(|_| depth(number, &sheet.stages), part(block, side))
      };
      for (number, block) in (1..).zip(&sheet.stages) {
         put(block, &stage(number, block));
      }
      for (number, block) in (1..).zip(&sheet.lacks) {
         let both = std::iter::zip(stage(number, block), stage(number + 1, block));
         let lack: Vec<Color> = both.map(|(now, next)| lacking(now, next)).collect();
         put(block, &lack);
      }
      for (number, block) in (1..).zip(&sheet.shadows) {
         let mut dark = vec![[0.0; 4]; sheet.width * block.rows];
         let depth = depth(number, &sheet.shadows);
         self.throw_shadow(|_| depth, part(block, Side::Below), &mut dark);
         put(block, &dark);
      }
      let longest = sheet.drips.last().map_or(0, |drip| drip.long);
      for Drip { block, long } in &sheet.drips {
         let hidden = (longest - long) as f32 / self.texels;
         let depth = depth_of((1.0 - hidden / self.deep.max(0.01)).max(0.0));
         put(block, &self.at(|_| depth, part(block, Side::Below)));
      }
      file
   }

   /// How high the snow goes at this depth.
   fn crest(&self, depth: f32) -> f32 {
      let columns = 0..self.lines.len();
      let crests = columns.map(|x| self.grown(x, depth).crest);
      crests.fold(self.tall, f32::min)
   }
}
