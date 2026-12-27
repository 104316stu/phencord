use std::path::Path;

use crate::snow_stages::*;

/// A picture of the New Year theme, and how it is shown there.
const SHOWN: [(&str, [f32; 2]); 6] = [
   ("snow-bar", [33.0, 18.0]),
   ("snow-card", [30.0, 16.0]),
   ("snow-bar-light", [33.0, 18.0]),
   ("snow-icon-a", [22.0, 10.0]),
   ("snow-icon-c-light", [22.0, 10.0]),
   ("snow-avatar", [21.0, 10.0]),
];

struct Painted {
   rgba: Vec<u8>,
   size: [u32; 2],
   /// Its height and its edge in points.
   lies: [f32; 2],
}

fn painted(name: &str, lies: [f32; 2]) -> Painted {
   let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes/decorations/new-year");
   let picture = crate::picture::load_picture(&folder.join(format!("{name}.webp"))).unwrap();
   Painted {
      rgba: picture.rgba,
      size: [picture.width, picture.height],
      lies,
   }
}

/// The left end of it, if it is long.
fn piece(name: &str, lies: [f32; 2]) -> Painted {
   let Painted { rgba, size, lies } = painted(name, lies);
   let [width, height] = size;
   let wide = width.min(600);
   let lines = rgba.chunks_exact(width as usize * 4);
   Painted {
      rgba: lines
         .flat_map(|line| &line[..wide as usize * 4])
         .copied()
         .collect(),
      size: [wide, height],
      lies,
   }
}

/// One texel over another.
fn over(below: [f32; 4], above: &[u8], opacity: f32) -> [f32; 4] {
   let alpha = f32::from(above[3]) / 255.0 * opacity;
   let part = |i: usize| f32::from(above[i]) / 255.0 * alpha + below[i] * (1.0 - alpha);
   [part(0), part(1), part(2), alpha + below[3] * (1.0 - alpha)]
}

/// Alpha of a texel, from 0 to 1.
fn alpha(picture: &[u8], wide: usize, x: usize, y: usize) -> f32 {
   f32::from(picture[(y * wide + x) * 4 + 3]) / 255.0
}

/// A sheet and its file.
struct Drawn {
   sheet: Sheet,
   file:  Vec<u8>,
   wide:  usize,
   /// Rows of the element.
   rows:  usize,
}

impl Drawn {
   fn of(name: &str, lies: [f32; 2], texels: f32) -> Self {
      Self::from(&piece(name, lies), texels)
   }

   fn from(painted: &Painted, texels: f32) -> Self {
      let snow = Snow::of(&painted.rgba, painted.size, painted.lies, texels);
      let snow = snow.expect("there is snow on it");
      let sheet = snow.sheet().expect("it is not too much");
      let file = snow.draw(&sheet);
      assert_eq!(file.len(), sheet.width * sheet.rows * 4);
      Self {
         wide: sheet.width,
         rows: (painted.lies[0] * texels).ceil() as usize,
         sheet,
         file,
      }
   }

   /// A row of the file, there is nothing beyond its ends.
   fn row(&self, number: usize) -> &[u8] {
      let line = self.wide * 4;
      self
         .file
         .get(number * line..(number + 1) * line)
         .unwrap_or(&[])
   }

   /// What is seen at a depth, multiplied by alpha.
   fn look(&self, depth: f32) -> Vec<[f32; 4]> {
      let mut seen = vec![[0.0; 4]; self.wide * self.rows];
      for frame in self.sheet.shown(depth, false) {
         for (row, y) in (frame.top..frame.top + frame.rows).enumerate() {
            for shown in frame.pictures() {
               let texels = self.row(shown.from + row).as_chunks::<4>().0;
               for (seen, above) in seen[y * self.wide..].iter_mut().zip(texels) {
                  *seen = over(*seen, above, shown.opacity);
               }
            }
         }
      }
      seen
   }

   /// The frames at a depth, and which rows of the file they show how opaque.
   fn frames(&self, depth: f32, is_narrow: bool) -> Vec<(Frame, Vec<Shown>)> {
      let frames = self.sheet.shown(depth, is_narrow);
      frames
         .map(|frame| (frame, frame.pictures().copied().collect()))
         .collect()
   }
}

/// Snow at the ends of a panel is a bit lower, and there the cut is seen.
const ENDS: usize = 12;

#[test]
fn it_looks_like_the_snow_that_is_painted_for_every_frame() {
   for (name, lies) in SHOWN {
      let painted = piece(name, lies);
      let drawn = Drawn::from(&painted, TEXELS);
      let (snow, rows) = in_one_piece(&painted);
      let edge = (lies[1] * TEXELS) as usize;
      let first = (snow.part.top * TEXELS) as usize;
      for depth in [0.03, 0.1, 0.21, 0.34, 0.5, 0.66, 0.81, 0.97, 1.0] {
         let seen = drawn.look(depth);
         let wanted = snow.look(|_| depth);
         let (mut wrong, mut sum) = (0, 0.0);
         for (at, texel) in wanted.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (at % drawn.wide, first + at / drawn.wide);
            // Right at the cut a straight edge has no soft border.
            let is_cut = y.abs_diff(edge) < 2 || x < ENDS || x + ENDS > drawn.wide;
            if is_cut {
               continue;
            }
            let wanted = over([0.0; 4], texel, 1.0);
            let far = (0..4)
               .map(|i| (wanted[i] - seen[y * drawn.wide + x][i]).abs())
               .fold(0.0, f32::max);
            sum += far;
            wrong += usize::from(far > 0.3);
         }
         let all = drawn.wide * rows;
         let mean = sum / all as f32;
         // There the edge is some of a point lower than a straight one.
         let limits = if lies[0] > 25.0 {
            (0.021, 40)
         } else {
            (0.008, 1000)
         };
         assert!(mean < limits.0, "{name} at {depth}: {mean} on average");
         assert!(
            wrong * limits.1 < all,
            "{name} at {depth}: {wrong} of {all}"
         );
      }
   }
}

#[test]
fn it_never_jumps_while_it_grows() {
   for (name, lies) in [SHOWN[0], SHOWN[1], SHOWN[3], SHOWN[5]] {
      for texels in [1.0, 1.25, 2.0] {
         let drawn = Drawn::of(name, lies, texels);
         let mut before = drawn.look(0.0);
         assert!(before.iter().all(|texel| texel[3] == 0.0), "{name}");
         for step in 1..=400 {
            let after = drawn.look(step as f32 / 400.0);
            let change = |(a, b): (&[f32; 4], &[f32; 4])| {
               (0..4).map(|i| (a[i] - b[i]).abs()).fold(0.0, f32::max)
            };
            let changes: Vec<f32> = std::iter::zip(&before, &after).map(change).collect();
            // A soft border is there twice until the next stage takes over.
            let most = changes.iter().copied().fold(0.0, f32::max);
            assert!(most < 0.3, "{name} {texels} at step {step}: {most}");
            let many = changes.iter().filter(|&&change| change > 0.12).count();
            let is_calm = many * 300 < after.len();
            assert!(is_calm, "{name} {texels} at step {step}: {many}");
            before = after;
         }
      }
   }
}

#[test]
fn a_full_pile_is_the_picture_of_the_theme() {
   for (name, lies) in SHOWN {
      let painted = painted(name, lies);
      let drawn = Drawn::from(&painted, TEXELS);
      let seen = drawn.look(1.0);
      let [width, height] = painted.size.map(|side| side as usize);
      let share = width.div_ceil(drawn.wide);
      let mut wrong = 0;
      for (at, here) in seen.iter().enumerate() {
         let (x, y) = (at % drawn.wide, at / drawn.wide);
         // As many columns of the theme as one of these stands for.
         let columns = x * share..((x + 1) * share).min(width);
         let count = columns.len() as f32;
         let there = columns.fold(0.0, |sum, x| {
            sum + alpha(&painted.rgba, width, x, y.min(height - 1)) / count
         });
         wrong += usize::from((there - here[3]).abs() > 0.06);
      }
      assert!(wrong * 60 < seen.len(), "{name}: {wrong} of {}", seen.len());
   }
}

/// Discord may put the ends of a frame a part of a pixel beside its pictures.
#[test]
fn every_picture_goes_on_behind_its_frame() {
   for (name, lies) in SHOWN {
      let drawn = Drawn::of(name, lies, TEXELS);
      let edge = (lies[1] * TEXELS) as usize;
      for step in 1..=100 {
         let depth = step as f32 / 100.0;
         for (frame, shown) in drawn.frames(depth, false) {
            assert!(frame.top + frame.rows <= drawn.rows, "{name} at {depth}");
            for picture in shown {
               let row = |number: usize| drawn.row(picture.from + number);
               let differs = |[a, b]: [&[u8]; 2]| {
                  let texels = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
                  let far = texels.filter(|(a, b)| a[3].abs_diff(b[3]) > 130);
                  far.count()
               };
               // Behind a cut there is the same as right at it, and behind the
               // other ends there is nothing.
               let is_above = lies[0] > 25.0 && frame.top + frame.rows == edge;
               let last = [row(frame.rows - 1), row(frame.rows)];
               if is_above {
                  assert_eq!(differs(last), 0, "{name} at {depth}, {frame:?}");
               } else {
                  let is_empty = last[1].as_chunks::<4>().0.iter().all(|t| t[3] < 26);
                  assert!(is_empty, "{name} at {depth}, {frame:?}");
               }
               if frame.top == edge {
                  let before = drawn.row(picture.from - 1);
                  let far = differs([before, row(0)]);
                  assert!(far < drawn.wide / 4, "{name} at {depth}: {far}");
               }
            }
         }
      }
   }
}

#[test]
fn a_few_pictures_lie_over_each_other() {
   let opacities = |frames: Vec<(Frame, Vec<Shown>)>| -> Vec<Vec<u32>> {
      let percent = |shown: &Shown| (shown.opacity * 100.0).round() as u32;
      let of = |(_, shown): &(Frame, Vec<Shown>)| shown.iter().map(percent).collect();
      frames.iter().map(of).collect()
   };
   // A block of snow 10 points high with drips of 5 points: 13 stages, 5
   // pictures of the shadow, and drips that come out by 5 rows.
   let line = |alpha: u8, count: usize| [255, 255, 255, alpha].repeat(400 * count);
   let block = Painted {
      rgba: [line(0, 2), line(255, 15), line(0, 3)].concat(),
      size: [400, 20],
      lies: [20.0, 12.0],
   };
   let straight = Drawn::from(&block, 1.0);
   let shown = |depth: f32, is_narrow| opacities(straight.frames(depth, is_narrow));
   let none: [&[u32]; 2] = [&[], &[]];
   assert_eq!(shown(0.0, false), none);
   assert_eq!(shown(-1.0, false), none);
   assert_eq!(shown(0.5 / 13.0, false)[0], [50]);
   assert_eq!(shown(1.3 / 13.0, false)[0], [100, 30]);
   assert_eq!(shown(1.0, false), [vec![100], vec![100, 100]]);
   assert_eq!(shown(7.0, false), shown(1.0, false));
   // One shadow fades away while the next one comes, and of the drips one more
   // row comes out.
   assert_eq!(shown(0.1, false)[1], [50], "no drips yet");
   assert_eq!(shown(0.5, false)[1], [50, 50, 100, 88]);
   // A narrow piece does without a picture that is hardly there, and without
   // the one below it when it is nearly there.
   assert_eq!(shown(6.05 / 13.0, false)[0], [100, 5]);
   assert_eq!(shown(6.05 / 13.0, true)[0], [100]);
   assert_eq!(shown(6.95 / 13.0, true)[0], [100]);
   assert_eq!(shown(6.5 / 13.0, true)[0], [100, 50]);
   assert_eq!(shown(0.004, true), none);
   assert_eq!(shown(1.0, true), shown(1.0, false));

   // On a round corner there is one frame. The picture over a stage is what it
   // lacks to be the next one.
   let round = Drawn::of("snow-icon-a", [22.0, 10.0], TEXELS);
   assert_eq!(opacities(round.frames(0.5, false)).len(), 1);
   assert_eq!(opacities(round.frames(1.0, false)), [[100]]);
}

/// Snow is white and gets darker towards the ends of its drips. Pulled out too
/// far they would look like something that hangs behind it.
#[test]
fn drips_have_the_color_of_the_snow_at_the_edge() {
   for (name, lies) in [SHOWN[0], SHOWN[1], SHOWN[2]] {
      let painted = piece(name, lies);
      let drawn = Drawn::from(&painted, TEXELS);
      let (snow, _) = in_one_piece(&painted);
      let edge = (lies[1] * TEXELS) as usize;
      let first = (snow.part.top * TEXELS) as usize;
      // There the shades are stronger.
      let most = if name.ends_with("light") { 0.14 } else { 0.085 };
      for step in 20..=100 {
         let depth = step as f32 / 100.0;
         let seen = drawn.look(depth);
         let wanted = snow.look(|_| depth);
         let below = |row: usize| row * drawn.wide..(row + 1) * drawn.wide;
         let wanted = &wanted.as_chunks::<4>().0[below(edge - first)];
         let wanted = wanted.iter().map(|texel| over([0.0; 4], texel, 1.0));
         let solid = std::iter::zip(&seen[below(edge)], wanted)
            .filter(|(seen, wanted)| seen[3].min(wanted[3]) > 0.98);
         let darker: Vec<f32> = solid.map(|(seen, wanted)| wanted[0] - seen[0]).collect();
         // A few thin ones do not count as much.
         let mean = darker.iter().sum::<f32>() / darker.len().max(20) as f32;
         assert!(mean < most, "{name} at {step}: {mean}");
      }
   }
}

/// In a theme of somebody else they may be shorter than a step of the shadow.
#[test]
fn drips_are_no_longer_than_they_should_be() {
   for (deep, texels) in [
      (0.5, 2.0),
      (1.5, 1.0),
      (2.2, 3.0),
      (2.2, 8.0 / 3.0),
      (5.0, 1.5),
   ] {
      // A block of snow 8 points high with drips, 10 texels for a point.
      let alpha = |x: usize, y: usize| {
         let foot = if (x / 40).is_multiple_of(2) {
            deep * 10.0
         } else {
            0.0
         };
         (80..160 + foot as usize).contains(&y)
      };
      let texel = |at: usize| [255, 255, 255, u8::from(alpha(at % 2000, at / 2000)) * 255];
      let block = Painted {
         rgba: (0..2000 * 300).flat_map(texel).collect(),
         size: [2000, 300],
         lies: [30.0, 16.0],
      };
      let drawn = Drawn::from(&block, texels);
      let edge = (16.0 * texels).round();
      for step in 1..=200 {
         let depth = step as f32 / 200.0;
         let out = deep * texels * ((depth - 0.2) / 0.8).max(0.0);
         let below = (edge + out).ceil() as usize + 1;
         let seen = &drawn.look(depth)[below * drawn.wide..];
         let most = seen.iter().map(|texel| texel[3]).fold(0.0, f32::max);
         assert!(
            most < 0.1,
            "{deep} points, {texels} texels, at {depth}: {most}"
         );
      }
   }
}

#[test]
fn too_much_snow_has_no_sheet() {
   let white = vec![255; 2000 * 200 * 4];
   let sheet = |texels: f32| {
      let snow = Snow::of(&white, [2000, 200], [100.0, 50.0], texels);
      snow.expect("there is snow on it").sheet()
   };
   assert!(sheet(0.5).is_some());
   assert!(sheet(2.0).is_none());
   assert!(Snow::of(&white, [2000, 200], [100.0, 50.0], 0.0).is_none());
}

/// The file is in the memory of Discord and in that of the graphics card.
#[test]
fn all_snow_of_the_theme_is_small() {
   for (texels, most) in [(1.0, 2.1), (1.5, 3.8), (2.0, 5.9)] {
      let size = [SHOWN[0], SHOWN[1], SHOWN[3], SHOWN[5]].map(|(name, lies)| {
         let sheet = Drawn::from(&painted(name, lies), texels).sheet;
         (sheet.width * sheet.rows * 4) as f32 / 1024.0 / 1024.0
      });
      let all: f32 = size.iter().sum();
      assert!(all < most, "{all} MiB with {texels} texels: {size:?}");
   }
}

#[test]
fn a_row_is_as_high_as_a_pixel_or_some_of_them() {
   for (pixels, texels) in [
      (0.5, 0.5),
      (1.0, 1.0),
      (1.1, 1.1),
      (1.25, 1.25),
      (2.0, 2.0),
      (3.0, 3.0),
      (4.0, 2.0),
      (5.0, 2.5),
      (0.0, 0.25),
      (f32::NAN, 1.0),
   ] {
      assert_eq!(texels_for(pixels), texels, "{pixels}");
   }
   assert!((1.0..=3.0).contains(&texels_for(f32::MAX)));
}

/// The pictures of the shadow and of the drips below the edge at a depth where
/// one of them has just come.
fn below(drawn: &Drawn, depth: f32) -> (Frame, [Vec<u8>; 2]) {
   let (frame, shown) = drawn.frames(depth, false).pop().unwrap();
   let rows = |shown: &Shown| -> Vec<u8> {
      let rows = shown.from..shown.from + frame.rows;
      rows.flat_map(|row| drawn.row(row)).copied().collect()
   };
   let nothing = vec![0; frame.rows * drawn.wide * 4];
   let dark = shown.iter().find(|shown| shown.opacity > 0.99).map(rows);
   let drips = shown.iter().skip(1).find(|shown| shown.opacity > 0.99);
   let drips = drips.map(rows).unwrap_or(nothing);
   (frame, [dark.expect("a shadow is there"), drips])
}

#[test]
fn the_shadow_goes_down_with_the_drips() {
   for (name, lies) in [SHOWN[0], SHOWN[1], SHOWN[2]] {
      let drawn = Drawn::of(name, lies, TEXELS);
      let wide = drawn.wide;
      let mut before = 0;
      for number in 1..=8 {
         let depth = number as f32 / 8.0;
         let (frame, pictures) = below(&drawn, depth);
         assert_eq!(frame.top, (lies[1] * TEXELS) as usize);
         // How far below the edge there is some of it, and some of the snow.
         let [dark, drips] = pictures.each_ref().map(|picture| {
            let is_dark = |row: &usize| (0..wide).any(|x| alpha(picture, wide, x, *row) > 0.04);
            (0..frame.rows).rfind(is_dark).map_or(0, |row| row + 1)
         });
         assert!(dark >= before, "{name} {number}: {dark} after {before}");
         assert!(dark < drips + 13, "{name} {number}: {dark} below {drips}");
         assert!(dark <= frame.rows, "{name} {number}");
         before = dark;
         if number == 1 {
            // Nobody sees where drips will be before they come out.
            let dark = |x: usize, row: usize| alpha(&pictures[0], wide, x, row);
            let far = 8.min(frame.rows - 1);
            let ahead = (24..wide - 24).find(|&x| dark(x, far) > 0.13 * dark(x, 0));
            assert_eq!(ahead, None, "{name}");
         }
      }
      assert!(before > 12, "{name}: {before}");
   }
}

#[test]
fn there_are_no_upright_lines_in_the_shadow() {
   for (name, lies) in [SHOWN[0], SHOWN[1], SHOWN[2]] {
      let drawn = Drawn::of(name, lies, TEXELS);
      let wide = drawn.wide;
      for number in 1..=8 {
         let (frame, [shadow, snow]) = below(&drawn, number as f32 / 8.0);
         // How much darker or lighter a texel is than both of its neighbors,
         // where no snow hides it.
         let line = |at: usize| {
            let near = [at - 1, at, at + 1];
            let is_seen = near.iter().all(|at| snow[at * 4 + 3] == 0);
            let [left, here, right] = near.map(|at| i32::from(shadow[at * 4 + 3]));
            let is_line = is_seen && (here > left) == (here > right);
            if is_line {
               (here - left).abs().min((here - right).abs())
            } else {
               0
            }
         };
         let inner = (0..frame.rows).flat_map(|y| (1..wide - 1).map(move |x| y * wide + x));
         let strongest = inner.map(line).max();
         assert!(
            strongest < Some(5),
            "{name}: {strongest:?} on shadow {number}"
         );
      }
   }
}

#[test]
fn a_thin_layer_follows_a_round_corner() {
   let drawn = Drawn::of("snow-icon-a", [22.0, 10.0], TEXELS);
   let (wide, seen) = (drawn.wide, drawn.look(0.18));
   // Where the first snow lies in the middle, and at both ends of it.
   let seen = &seen;
   let column = |x: usize| (0..drawn.rows).map(move |y| (y, seen[y * wide + x][3]));
   let height = |x: usize| {
      let sum: f32 = column(x).map(|(_, alpha)| alpha).sum();
      let at: f32 = column(x).map(|(y, alpha)| y as f32 * alpha).sum();
      at / sum / TEXELS
   };
   let filled = |x: usize| column(x).any(|(_, alpha)| alpha > 0.5);
   let first = (0..wide).position(filled).unwrap();
   let last = (0..wide).rposition(filled).unwrap();
   let middle = height((first + last) / 2);
   for end in [height(first + 2), height(last - 2)] {
      assert!(end > middle + 1.5, "{end} is no lower than {middle}");
   }
}

#[test]
fn snow_has_no_cracks_when_it_is_enlarged() {
   for (name, lies) in [SHOWN[3], SHOWN[4], SHOWN[5]] {
      let drawn = Drawn::of(name, lies, TEXELS);
      let wide = drawn.wide;
      for step in 1..100 {
         let depth = step as f32 / 100.0;
         let (frame, shown) = drawn.frames(depth, false).pop().unwrap();
         let [now, lack] = shown[..] else { continue };
         let texel = |shown: Shown, [x, y]: [usize; 2]| -> [u8; 4] {
            drawn.row(shown.from + y)[x * 4..][..4].try_into().unwrap()
         };
         // Both of them, the upper one all there: that is the next stage.
         let next =
            |at: [usize; 2]| over(over([0.0; 4], &texel(now, at), 1.0), &texel(lack, at), 1.0);
         // In the middle between two texels the graphics card shows the mean of
         // both, of the colors and of alpha.
         let between = |shown: Shown, [a, b]: [[usize; 2]; 2]| {
            let (a, b) = (texel(shown, a), texel(shown, b));
            std::array::from_fn::<u8, 4, _>(|i| a[i].midpoint(b[i]))
         };
         let bright = |[r, g, b, _]: [f32; 4]| (r + g + b) / 3.0;
         let inner = (0..frame.rows - 1).flat_map(|y| (0..wide - 1).map(move |x| [x, y]));
         let pairs = inner.flat_map(|[x, y]| [[[x, y], [x + 1, y]], [[x, y], [x, y + 1]]]);
         for pair in pairs {
            let both = pair.map(next);
            if both.iter().any(|texel| texel[3] < 0.98) {
               continue;
            }
            let seen = over([0.0; 4], &between(now, pair), 1.0);
            let seen = bright(over(seen, &between(lack, pair), 1.0));
            let least = both.map(bright).into_iter().fold(1.0, f32::min);
            assert!(
               seen > least - 0.06,
               "{name} {depth}: {seen} between {least} at {pair:?}"
            );
         }
      }
   }
}

#[test]
fn the_edge_may_be_anywhere_on_the_picture() {
   let (name, _) = SHOWN[0];
   // Nothing hangs below the edge, nothing lies above it, or only drips are on
   // the picture, far below the edge.
   let drips = [vec![0; 400 * 24 * 4], vec![255; 400 * 38 * 4]].concat();
   let drips = Painted {
      rgba: drips,
      size: [400, 62],
      lies: [31.0, 2.0],
   };
   let bars = [[20.32, 20.32], [33.0, 0.0], [33.0, 1.2]].map(|lies| piece(name, lies));
   for painted in bars.iter().chain([&drips]) {
      for texels in [0.25, 0.5, 1.0, 1.3, 2.0, 3.0] {
         let drawn = Drawn::from(painted, texels);
         for step in 0..=60 {
            for is_narrow in [false, true] {
               for (frame, shown) in drawn.frames(step as f32 / 60.0, is_narrow) {
                  let is_there = frame.top + frame.rows <= drawn.rows;
                  assert!(is_there, "{:?} {frame:?}", painted.lies);
                  let ends = shown.iter().all(|shown| shown.from < drawn.sheet.rows);
                  assert!(ends, "{:?} {shown:?}", painted.lies);
               }
            }
         }
      }
   }
}

#[test]
fn what_is_no_snow_is_refused() {
   let size = [40, 20];
   let empty = vec![0; 40 * 20 * 4];
   assert!(
      Snow::of(&empty, size, [10.0, 5.0], 2.0).is_none(),
      "nothing on it"
   );
   let dark = [3, 14, 24, 200].repeat(40 * 20);
   assert!(
      Snow::of(&dark, size, [10.0, 5.0], 2.0).is_none(),
      "only shadow"
   );
   let white = vec![255; 40 * 20 * 4];
   assert!(Snow::of(&white, size, [10.0, 5.0], 2.0).is_some());
   assert!(Snow::of(&white[4..], size, [10.0, 5.0], 2.0).is_none());
   for lies in [
      [0.0, 0.0],
      [f32::NAN, 5.0],
      [f32::INFINITY, 5.0],
      [10.0, f32::NAN],
      [10.0, -1.0],
      [10.0, 11.0],
      [1.0e10, 5.0e9],
      [2.0_f32.powi(61), 2.0_f32.powi(60)],
      [f32::MAX, 0.0],
   ] {
      assert!(Snow::of(&white, size, lies, 2.0).is_none(), "{lies:?}");
      assert!(Snow::in_one_piece(&white, size, lies).is_none(), "{lies:?}");
   }
   assert!(Snow::of(&[], [0, 0], [10.0, 5.0], 2.0).is_none());
   assert!(Snow::of(&[], [u32::MAX, u32::MAX], [10.0, 5.0], 2.0).is_none());
}

/// In one piece, the rows of texels and all of it at one depth.
fn in_one_piece(from: &Painted) -> (Snow, usize) {
   let snow = Snow::in_one_piece(&from.rgba, from.size, from.lies).expect("there is snow on it");
   let rows = snow.part.rows;
   (snow, rows)
}

#[test]
fn one_piece_is_empty_at_first_and_the_picture_at_last() {
   for (name, lies) in SHOWN {
      let painted = painted(name, lies);
      let (snow, rows) = in_one_piece(&painted);
      let wide = snow.width();
      assert!(
         snow
            .look(|_| 0.0)
            .as_chunks::<4>()
            .0
            .iter()
            .all(|texel| texel[3] == 0),
         "{name}"
      );
      let full = snow.look(|_| 1.0);
      assert_eq!(full.len(), wide * rows * 4, "{name}");
      let [width, height] = painted.size.map(|side| side as usize);
      let share = width.div_ceil(wide);
      let first = (snow.part.top * TEXELS) as usize;
      let mut wrong = 0;
      for (at, texel) in full.as_chunks::<4>().0.iter().enumerate() {
         let (x, y) = (at % wide, first + at / wide);
         let columns = x * share..((x + 1) * share).min(width);
         let count = columns.len() as f32;
         let there = columns.fold(0.0, |sum, x| {
            sum + alpha(&painted.rgba, width, x, y.min(height - 1)) / count
         });
         wrong += usize::from((there - f32::from(texel[3]) / 255.0).abs() > 0.06);
      }
      assert!(
         wrong * 60 < wide * rows,
         "{name}: {wrong} of {}",
         wide * rows
      );
   }
}

#[test]
fn one_piece_never_jumps_while_it_grows() {
   const STEP: f32 = 1.0 / 2000.0;
   for (name, lies) in SHOWN {
      let (snow, _) = in_one_piece(&painted(name, lies));
      for depth in [0.01, 0.1, 0.1999, 0.2, 0.35, 0.6, 0.93] {
         let [before, after] = [depth, depth + STEP].map(|depth| snow.look(|_| depth));
         let change = std::iter::zip(before.as_chunks::<4>().0, after.as_chunks::<4>().0)
            .map(|(before, after)| before[3].abs_diff(after[3]))
            .max();
         // The first layer is thinner than a texel, and there in no time.
         let most = if depth < 0.05 { 40 } else { 16 };
         assert!(change < Some(most), "{name} at {depth}: {change:?}");
      }
   }
}

#[test]
fn every_column_of_one_piece_has_a_depth_of_its_own() {
   let (snow, rows) = in_one_piece(&painted("snow-bar", [33.0, 18.0]));
   let wide = snow.width();
   let [low, high] = [0.3, 0.8].map(|depth| snow.look(|_| depth));
   let half = snow.look(|x| if x < wide / 2 { 0.3 } else { 0.8 });
   for at in 0..wide * rows {
      let same = if at % wide < wide / 2 { &low } else { &high };
      assert_eq!(
         half[at * 4..][..4],
         same[at * 4..][..4],
         "{} {}",
         at % wide,
         at / wide
      );
   }
   assert!(low != high);
}
