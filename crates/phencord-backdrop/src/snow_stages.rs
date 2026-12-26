//! A pile of snow at every stage of its growth, made from the one picture a
//! theme has of it. A thin layer comes first, it gets thicker everywhere, hills
//! a bit faster than the rest, and drips hang down. The last stage is the
//! picture itself.
//!
//! Discord puts every picture on whole pixels, one that moves would jump. So
//! nothing is moved or stretched here: a stage lies there, and the next one
//! over it, more and more opaque. No edge of the snow is farther than one pixel
//! from where it was a stage before, and then the eye sees it glide.
//!
//! What is half transparent and does not move would get darker while it lies
//! there twice. So the shadow of the snow has pictures of its own that take
//! turns, one fades away while the next one comes. And snow on a straight edge
//! is cut along it into what lies above and what hangs below. Both parts go on
//! behind the cut, however large they are shown, whoever draws them ends them
//! there without a soft border. Snow on a round corner has soft borders that
//! stay, there only what the next stage has more is laid over.
//!
//! Lengths are points and go down from the upper side of the picture.

#[path = "snow_stages/shadow.rs"] mod shadow;

use shadow::Shadow;

/// Texels for one point.
pub const TEXELS: f32 = 2.0;
/// Wider snow lies on a straight edge. It has long hills, there one texel for a
/// point is enough sideways.
const WIDE: f32 = 160.0;
/// How much faster a hill rises than the rest at most.
const UNEVEN: f32 = 0.3;
/// Drips begin to hang down at this depth.
const DRIPS: f32 = 0.2;
const MOST_STAGES: u32 = 48;
/// Above the snow is so much room.
const ROOM: f32 = 1.0;
/// Both parts of snow on a straight edge go on so far behind the cut.
const BEHIND: f32 = 1.0;
/// Where less snow lies than this, it throws less of a shadow.
const THIN: f32 = 3.0;
/// From one picture of the shadow to the next, it follows the drips so far.
const SHADOW_STEP: f32 = 1.5;
/// The snow hides a bit of a round corner it lies on.
const OVERLAP: f32 = 0.4;
/// A corner of a server or of a face goes so much farther to the side than
/// down, from the end of the snow on.
const ROUND: f32 = 2.1;
/// Every texel is looked at in so many places, one under the other.
const LOOKS: usize = 4;
/// A picture that is less opaque than this can be left out of a narrow piece of
/// snow, and when it is so nearly opaque nobody sees the one below it. An edge
/// is a tenth of a pixel away from its place then.
const HARDLY: f32 = 0.1;
/// Larger pictures are not worth the memory.
const LARGEST_SIDE: u32 = 8192;
const MOST_TEXELS: usize = 6 * 1024 * 1024;

/// Red, green and blue multiplied by alpha, and alpha.
type Color = [f32; 4];

/// Which pictures there are of a pile, all of the same size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Series {
   /// The first ones.
   pub stages:  u32,
   /// If the edge is straight, so many pictures of the shadow follow, for more
   /// and more snow. Without any, there follows for every stage but the last
   /// what it lacks to be the next one.
   pub shadows: u32,
}

/// A part of every picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
   /// Where it is shown, below the upper side of the picture of the theme, and
   /// how high.
   pub top:    f32,
   pub height: f32,
   /// The rows of texels it has. The first ones may be above `top`, and the
   /// last ones below its end.
   from:       f32,
   pub rows:   usize,
}

impl Part {
   fn new(top: f32, end: f32, behind: [f32; 2]) -> Self {
      let from = top - behind[0];
      Self {
         top,
         height: end - top,
         from,
         rows: ((end + behind[1] - from) * TEXELS).ceil() as usize,
      }
   }

   /// How far below its first row it begins.
   pub fn hidden(&self) -> f32 {
      self.top - self.from
   }
}

/// One of the pictures, and how opaque it is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
   pub number:  u32,
   pub opacity: f32,
}

impl Series {
   /// How many pictures there are.
   pub fn count(self) -> u32 {
      if self.is_straight() {
         self.stages + self.shadows
      } else {
         2 * self.stages - 1
      }
   }

   fn is_straight(self) -> bool {
      self.shadows > 0
   }

   /// What has to be shown for snow of this `depth`, one over the other. Only
   /// where it `hangs` below a straight edge, it throws a shadow. Swept snow is
   /// in many `narrow` pieces, they do without what is hardly there.
   pub fn shown(self, depth: f32, hangs: bool, is_narrow: bool) -> impl Iterator<Item = Shown> {
      let depth = depth.clamp(0.0, 1.0);
      let hardly = if is_narrow { HARDLY } else { 0.0 };
      // How many pictures of that kind are behind, and how far the next one is.
      let reached = |pictures: u32| {
         let at = depth * pictures as f32;
         let behind = (at + hardly).floor();
         let next = at - behind;
         (behind as u32, if next <= hardly { 0.0 } else { next })
      };
      let shown = |number: u32, opacity: f32| Shown { number, opacity };
      let (stage, next) = reached(self.stages);
      let (dark, darker) = reached(if hangs { self.shadows } else { 0 });
      let first_shadow = self.stages;
      // In the first stages only the shadow is below the edge.
      let is_there = |stage: u32| !hangs || drips(stage as f32 / self.stages as f32) > 0.0;
      let after = if stage == 0 || self.is_straight() {
         stage
      } else {
         self.stages + stage - 1
      };
      let all = [
         (dark > 0).then(|| shown(first_shadow + dark - 1, 1.0 - darker)),
         Some(shown(first_shadow + dark, darker)),
         (stage > 0 && is_there(stage)).then(|| shown(stage - 1, 1.0)),
         is_there(stage + 1).then(|| shown(after, next)),
      ];
      let is_seen = |shown: &Shown| shown.opacity > 0.0;
      all.into_iter().flatten().filter(is_seen)
   }
}

/// How far the drips have come at `depth`, from 0 to 1.
fn drips(depth: f32) -> f32 {
   ((depth - DRIPS) / (1.0 - DRIPS)).max(0.0)
}

/// The snow on a picture, and how it is drawn at every stage.
pub struct Snow {
   pub series: Series,
   /// One, or if the edge is straight what lies above and what hangs below.
   pub parts:  Vec<Part>,
   columns:    Columns,
   lines:      Vec<Line>,
   /// `None` on a round corner that is drawn in stages, there it is one with
   /// the snow.
   shadow:     Option<Shadow>,
   tall:       f32,
   edge:       f32,
   /// The length of the longest drip.
   deep:       f32,
}

/// The picture by columns, so that a column lies in one piece.
struct Columns {
   colors: Vec<Color>,
   height: usize,
   /// Columns for one point.
   across: f32,
}

/// Where the snow of a column lies in the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Line {
   /// The upper and the lower end of the snow.
   crest:  f32,
   foot:   f32,
   /// The upper side of what it lies on, drips hang below that.
   ground: f32,
}

/// A column with less snow than on the picture.
struct Grown {
   /// How much of the snow above the ground there is, and how much of a drip.
   up:     f32,
   down:   f32,
   crest:  f32,
   foot:   f32,
   /// How much of its shadow it throws.
   shadow: f32,
}

impl Snow {
   /// A `picture` that is shown `tall` points high. The upper side of the panel
   /// it lies on is `edge` points below that of the picture. `None` when there
   /// is no snow on it, or when it is too large.
   pub fn of(picture: &[u8], size: [u32; 2], lies: [f32; 2]) -> Option<Self> {
      Self::cut(picture, size, lies, true)
   }

   /// The same for [`Snow::look`], also snow on a straight edge stays in one
   /// piece.
   pub fn in_one_piece(picture: &[u8], size: [u32; 2], lies: [f32; 2]) -> Option<Self> {
      Self::cut(picture, size, lies, false)
   }

   fn cut(
      picture: &[u8],
      [width, height]: [u32; 2],
      [tall, edge]: [f32; 2],
      may_cut: bool,
   ) -> Option<Self> {
      let is_usable = (1.0..=LARGEST_SIDE as f32 / TEXELS).contains(&tall)
         && (0.0..=tall).contains(&edge)
         && (1..=LARGEST_SIDE).contains(&width)
         && (1..=LARGEST_SIDE).contains(&height)
         && picture.len() == width as usize * height as usize * 4;
      if !is_usable {
         return None;
      }
      let mut columns = Columns::of(picture, [width as usize, height as usize], tall);
      let is_straight = may_cut && columns.across <= 1.5;
      // A straight edge is one between two texels, nothing of it is soft.
      let edge = if is_straight {
         let last = (tall * TEXELS).floor();
         (edge * TEXELS).round().min(last) / TEXELS
      } else {
         edge
      };
      let lines = lines_of(&columns, [tall, edge], is_straight)?;
      let most = |length: fn(&Line) -> f32| lines.iter().map(length).fold(0.0, f32::max);
      let (high, deep) = (
         most(|line| line.ground - line.crest),
         most(|line| line.foot - line.ground),
      );
      let way = (high * (1.0 + UNEVEN)).max(deep / (1.0 - DRIPS));
      let falls = deep / (1.0 - DRIPS) / SHADOW_STEP;
      let series = Series {
         stages:  ((way * TEXELS).ceil() as u32).clamp(1, MOST_STAGES),
         shadows: if is_straight {
            falls.ceil().max(1.0) as u32
         } else {
            0
         },
      };
      let crest = lines.iter().map(|line| line.crest).fold(f32::MAX, f32::min);
      let top = (crest - ROOM).floor().max(0.0);
      let parts = if is_straight {
         vec![
            Part::new(top, edge, [0.0, BEHIND]),
            Part::new(edge, tall, [BEHIND, 0.0]),
         ]
      } else {
         vec![Part::new(top, tall, [0.0; 2])]
      };
      let rows: usize = parts.iter().map(|part| part.rows).sum();
      if lines.len() * rows * series.count() as usize > MOST_TEXELS {
         return None;
      }
      let has_own_shadow = is_straight || !may_cut;
      let shadow = has_own_shadow.then(|| {
         let of_a_point = columns.height as f32 / tall;
         Shadow::take(&mut columns, &lines, of_a_point)
      });
      Some(Self {
         series,
         parts,
         columns,
         lines,
         shadow,
         tall,
         edge,
         deep,
      })
   }

   /// How many texels a picture is wide.
   pub fn width(&self) -> usize {
      self.lines.len()
   }

   /// All pictures of [`Snow::series`], one after the other, and of each one
   /// all [`Snow::parts`].
   pub fn draw(&self) -> Vec<Vec<Vec<u8>>> {
      let Series { stages, shadows } = self.series;
      let depths = |count: u32| (1..=count).map(move |number| number as f32 / count as f32);
      let each_part = |draw: &dyn Fn(Part) -> Vec<Color>| -> Vec<Vec<Color>> {
         self.parts.iter().map(|&part| draw(part)).collect()
      };
      let look = |parts: &Vec<Vec<Color>>| -> Vec<Vec<u8>> {
         std::iter::zip(parts, &self.parts)
            .map(|(colors, part)| texels(colors, part.rows))
            .collect()
      };
      let snow = depths(stages).map(|depth| each_part(&|part| self.at(|_| depth, part)));
      let snow: Vec<Vec<Vec<Color>>> = snow.collect();
      let mut pictures: Vec<_> = snow.iter().map(look).collect();
      if self.series.is_straight() {
         let shadow = depths(shadows).map(|depth| {
            let is_above = |part: Part| part.top < self.edge;
            look(&each_part(&|part| {
               let mut colors = vec![[0.0; 4]; self.lines.len() * part.rows];
               if !is_above(part) {
                  self.throw_shadow(|_| depth, part, &mut colors);
               }
               colors
            }))
         });
         pictures.extend(shadow);
      } else {
         pictures.extend(snow.windows(2).map(|two| {
            let lack = |(now, next): (&Vec<Color>, &Vec<Color>)| {
               let both = std::iter::zip(now, next);
               both.map(|(&now, &next)| lacking(now, next)).collect()
            };
            look(&std::iter::zip(&two[0], &two[1]).map(lack).collect())
         }));
      }
      pictures
   }

   /// Its only part right now, for whoever draws a new picture for every frame.
   /// `depth` says how deep the snow is in each of its columns.
   pub fn look(&self, depth: impl Fn(usize) -> f32) -> Vec<u8> {
      let part = self.parts[0];
      let mut colors = self.at(&depth, part);
      self.throw_shadow(depth, part, &mut colors);
      texels(&colors, part.rows)
   }

   /// The snow of a column when there is only so much of it.
   fn grown(&self, x: usize, depth: f32) -> Grown {
      let line = self.lines[x];
      let across = self.columns.across;
      let hill = (self.lines.len() as f32 / across / 7.0).clamp(9.0, 64.0);
      let at = x as f32 / across;
      let uneven = 0.78 * noise(at / hill, 0) + 0.4 * noise(at / (hill * 0.37), 1);
      let up = depth + uneven.clamp(-1.0, 1.0) * UNEVEN * depth * (1.0 - depth);
      let crest = line.ground - (line.ground - line.crest) * up;
      // Drips come out from behind the edge, the longest first.
      let drip = line.foot - line.ground;
      let foot = line.ground + (drip - self.deep * (1.0 - drips(depth))).max(0.0);
      Grown {
         up,
         down: if drip > 0.0 {
            (foot - line.ground) / drip
         } else {
            0.0
         },
         crest,
         foot,
         shadow: ((foot - crest) / (line.foot - line.crest).clamp(0.01, THIN)).min(1.0),
      }
   }

   /// One part of the snow as it looks at the `depth` of every column, by
   /// columns, [`TEXELS`] for a point.
   fn at(&self, depth: impl Fn(usize) -> f32, part: Part) -> Vec<Color> {
      let is_straight = self.series.is_straight();
      let mut snow = vec![[0.0; 4]; self.lines.len() * part.rows];
      for (x, line) in self.lines.iter().enumerate() {
         let depth = depth(x);
         // The picture itself is shown as sharp as it is.
         let looks = if depth < 1.0 { LOOKS } else { 1 };
         let Grown {
            up,
            down,
            crest,
            foot,
            shadow,
         } = self.grown(x, depth);
         if foot - crest < 0.01 {
            continue;
         }
         for (row, color) in snow[x * part.rows..][..part.rows].iter_mut().enumerate() {
            for number in 0..looks {
               let y = row as f32 + (number as f32 + 0.5) / looks as f32;
               let mut y = part.from + y / TEXELS;
               if is_straight {
                  // Behind the cut it is as right at it.
                  let cut = 0.5 / TEXELS;
                  y = if part.top < self.edge {
                     y.min(self.edge - cut)
                  } else {
                     y.max(self.edge + cut)
                  };
               }
               // Outside of the snow its soft borders and the shadow keep their
               // size, only the snow itself is thinner.
               let (from, opacity) = if y < crest {
                  (line.crest - (crest - y), 1.0)
               } else if y < line.ground {
                  (line.ground - (line.ground - y) / up, 1.0)
               } else if y < foot {
                  (line.ground + (y - line.ground) / down, 1.0)
               } else if is_straight && down <= 0.0 {
                  // A straight edge ends without a border.
                  continue;
               } else {
                  (line.foot + (y - foot), shadow)
               };
               let seen = self.columns.look(x, from, self.tall);
               for (sum, seen) in std::iter::zip(&mut *color, seen) {
                  *sum += seen * opacity / looks as f32;
               }
            }
         }
      }
      snow
   }
}

impl Columns {
   fn of(picture: &[u8], [width, height]: [usize; 2], tall: f32) -> Self {
      let of_a_point = height as f32 / tall;
      let across = if width as f32 / of_a_point > WIDE {
         1.0
      } else {
         TEXELS
      };
      // Never more columns than there are, or as many as fit into a texel.
      let share = (of_a_point / across).round().max(1.0) as usize;
      let count = width.div_ceil(share);
      let mut colors = vec![[0.0; 4]; count * height];
      for (at, texel) in picture.as_chunks::<4>().0.iter().enumerate() {
         let (x, y) = (at % width, at / width);
         let first = x / share * share;
         let part = f32::from(texel[3]) / 255.0 / (width - first).min(share) as f32;
         let color = &mut colors[x / share * height + y];
         for (to, &from) in std::iter::zip(&mut color[..3], texel) {
            *to += f32::from(from) / 255.0 * part;
         }
         color[3] += part;
      }
      Self {
         colors,
         height,
         across,
      }
   }

   fn column(&self, x: usize) -> &[Color] {
      &self.colors[x * self.height..][..self.height]
   }

   /// What is on the picture at `y` points, between two texels both of them.
   fn look(&self, x: usize, y: f32, tall: f32) -> Color {
      let column = self.column(x);
      let at = y * self.height as f32 / tall - 0.5;
      let part = at - at.floor();
      let of = |y: f32| {
         let is_there = (0.0..column.len() as f32).contains(&y);
         if is_there {
            column[y as usize]
         } else {
            [0.0; 4]
         }
      };
      let [above, below] = [of(at.floor()), of(at.floor() + 1.0)];
      std::array::from_fn(|i| above[i] + (below[i] - above[i]) * part)
   }
}

/// How much of a texel is snow. A shadow is dark.
fn snow_in([r, g, b, alpha]: Color) -> f32 {
   if r + g + b > 1.4 * alpha { alpha } else { 0.0 }
}

fn lines_of(columns: &Columns, [tall, edge]: [f32; 2], is_straight: bool) -> Option<Vec<Line>> {
   let of_a_point = columns.height as f32 / tall;
   let count = columns.colors.len() / columns.height;
   let ends = |x: usize| {
      let column = columns.column(x);
      let snow = |y: usize| column.get(y).map_or(0.0, |&color| snow_in(color));
      let first = (0..column.len()).find(|&y| snow(y) > 0.5)?;
      let last = (0..column.len()).rfind(|&y| snow(y) > 0.5)?;
      // To a part of a texel, from how much of the outer ones is covered.
      let above = if first > 0 { snow(first - 1) } else { 0.0 };
      let crest = first as f32 - above + (1.0 - snow(first));
      let foot = last as f32 + snow(last) + snow(last + 1);
      (foot > crest).then_some([crest / of_a_point, foot / of_a_point])
   };
   let ends: Vec<Option<[f32; 2]>> = (0..count).map(ends).collect();
   let from = ends.iter().position(Option::is_some)?;
   let to = ends.iter().rposition(Option::is_some)?;
   // The ends of the snow lie on the corners of the panel.
   let deep = [from, to].map(|x| ends[x].map_or(0.0, |[_, foot]| (foot - edge).max(0.0)));
   let ground = |x: usize| {
      let ways = [x - from, to - x].map(|way| way as f32 / columns.across);
      edge + OVERLAP + corner(ways[0], deep[0]).max(corner(ways[1], deep[1]))
   };
   let line = |x: usize| {
      // The shadow reaches a bit beyond the snow, it goes with the end of it.
      let near = x.clamp(from, to);
      let ends = ends[from..=near].iter().rev().find_map(|&ends| ends);
      let [crest, foot] = ends.unwrap_or_default();
      if is_straight {
         return Line {
            crest:  crest.min(edge),
            foot:   foot.max(edge),
            ground: edge,
         };
      }
      Line {
         crest,
         foot,
         ground: ground(near).clamp(crest, foot),
      }
   };
   Some((0..count).map(line).collect())
}

/// How far a round corner is below the upper side of its panel, at some `way`
/// from the end of the snow, which lies on the corner too, `deep` below.
fn corner(way: f32, deep: f32) -> f32 {
   let wide = ROUND * deep;
   if way >= wide {
      return 0.0;
   }
   let radius = (deep * deep + wide * wide) / (2.0 * deep);
   radius - (radius * radius - (wide - way) * (wide - way)).sqrt()
}

/// What has to lie on `before` so that both look like `after`.
fn lacking(before: Color, after: Color) -> Color {
   // Solid snow hides what was there. With less than all of it, one would see
   // cracks between it and new snow when the picture is enlarged.
   if before[3] >= 0.98 {
      return after;
   }
   let alpha = (1.0 - (1.0 - after[3]) / (1.0 - before[3])).clamp(0.0, 1.0);
   if alpha < 1.0 / 512.0 {
      return [0.0; 4];
   }
   let color = |i: usize| (after[i] - before[i] * (1.0 - alpha)).clamp(0.0, alpha);
   [color(0), color(1), color(2), alpha]
}

/// Turns columns into a picture, `height` high.
fn texels(snow: &[Color], height: usize) -> Vec<u8> {
   let wide = snow.len() / height;
   let mut rgba = [255, 255, 255, 0].repeat(snow.len());
   for (at, &[r, g, b, alpha]) in snow.iter().enumerate() {
      let byte = |part: f32| (part * 255.0).round() as u8;
      if byte(alpha) > 0 {
         let (x, y) = (at / height, at % height);
         let texel = [
            byte(r / alpha),
            byte(g / alpha),
            byte(b / alpha),
            byte(alpha),
         ];
         rgba[(y * wide + x) * 4..][..4].copy_from_slice(&texel);
      }
   }
   rgba
}

/// From -1 to 1, with a hill about every length of 1. Always the same, and
/// another one for every `kind`.
fn noise(x: f32, kind: u32) -> f32 {
   let first = x.floor();
   let part = x - first;
   let height = |number: f32| {
      let mut dice = (number as i32 as u32).wrapping_add(kind.wrapping_mul(7919)) ^ 0x9E37_79B9;
      dice = dice.wrapping_mul(0x85EB_CA6B);
      dice = (dice ^ (dice >> 13)).wrapping_mul(0xC2B2_AE35);
      ((dice ^ (dice >> 16)) >> 8) as f32 / (1 << 24) as f32
   };
   let [here, next] = [height(first), height(first + 1.0)];
   let part = part * part * (3.0 - 2.0 * part);
   (here + (next - here) * part) * 2.0 - 1.0
}
