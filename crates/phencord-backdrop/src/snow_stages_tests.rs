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

fn snow_of(from: &Painted) -> Snow {
   Snow::of(&from.rgba, from.size, from.lies).expect("there is snow on it")
}

/// The rows of a part that are not behind the cut.
fn seen_rows(part: &Part) -> std::ops::Range<usize> {
   let hidden = (part.hidden() * TEXELS) as usize;
   hidden..hidden + (part.height * TEXELS) as usize
}

/// Alpha of a texel, from 0 to 1.
fn alpha(picture: &[u8], wide: usize, x: usize, y: usize) -> f32 {
   f32::from(picture[(y * wide + x) * 4 + 3]) / 255.0
}

/// One texel over another.
fn over(below: [f32; 4], above: &[u8], opacity: f32) -> [f32; 4] {
   let alpha = f32::from(above[3]) / 255.0 * opacity;
   let part = |i: usize| f32::from(above[i]) / 255.0 * alpha + below[i] * (1.0 - alpha);
   [part(0), part(1), part(2), alpha + below[3] * (1.0 - alpha)]
}

/// How one part looks at a depth, multiplied by alpha.
fn look(pictures: &[Vec<Vec<u8>>], series: Series, part: usize, depth: f32) -> Vec<[f32; 4]> {
   let mut all = vec![[0.0; 4]; pictures[0][part].len() / 4];
   for shown in series.shown(depth, part > 0, false) {
      let picture = &pictures[shown.number as usize][part];
      for (texel, above) in all.iter_mut().zip(picture.as_chunks::<4>().0) {
         *texel = over(*texel, above, shown.opacity);
      }
   }
   all
}

#[test]
fn it_says_which_pictures_lie_over_each_other() {
   let straight = Series {
      stages:  10,
      shadows: 4,
   };
   let of_a_piece = |series: Series, depth: f32, hangs: bool, is_narrow: bool| {
      let percent = |shown: Shown| (shown.number, (shown.opacity * 100.0).round() as u32);
      let shown = series.shown(depth, hangs, is_narrow);
      shown.map(percent).collect::<Vec<_>>()
   };
   let numbers = |series: Series, depth: f32, hangs: bool| of_a_piece(series, depth, hangs, false);
   assert_eq!(straight.count(), 14);
   assert_eq!(numbers(straight, 0.0, false), []);
   assert_eq!(numbers(straight, 0.05, false), [(0, 50)]);
   assert_eq!(numbers(straight, 0.13, false), [(0, 100), (1, 30)]);
   assert_eq!(numbers(straight, 0.65, false), [(5, 100), (6, 50)]);
   assert_eq!(numbers(straight, 1.0, false), [(9, 100)]);
   assert_eq!(numbers(straight, 7.0, false), numbers(straight, 1.0, false));
   // Below the edge the pictures of the shadow come first, one of them fades
   // away while the next one comes.
   assert_eq!(numbers(straight, 0.0, true), []);
   assert_eq!(numbers(straight, 0.05, true), [(10, 20)], "no drips yet");
   assert_eq!(numbers(straight, 0.25, true), [(10, 100), (2, 50)]);
   assert_eq!(numbers(straight, 0.65, true), [
      (11, 40),
      (12, 60),
      (5, 100),
      (6, 50)
   ]);
   assert_eq!(numbers(straight, 1.0, true), [(13, 100), (9, 100)]);
   // A narrow piece does without a picture that is hardly there, and without
   // the one below it when it is nearly there.
   assert_eq!(of_a_piece(straight, 0.65, false, true), [(5, 100), (6, 50)]);
   assert_eq!(of_a_piece(straight, 0.608, false, true), [(5, 100)]);
   assert_eq!(of_a_piece(straight, 0.695, false, true), [(6, 100)]);
   assert_eq!(of_a_piece(straight, 0.735, true, true), [
      (12, 100),
      (6, 100),
      (7, 35)
   ]);
   assert_eq!(of_a_piece(straight, 0.005, true, true), []);
   assert_eq!(of_a_piece(straight, 1.0, true, true), [(13, 100), (9, 100)]);
   // On a round corner the picture after the stages is what the first one lacks
   // to be the second one.
   let round = Series {
      stages:  10,
      shadows: 0,
   };
   assert_eq!(round.count(), 19);
   assert_eq!(numbers(round, 0.05, false), [(0, 50)]);
   assert_eq!(numbers(round, 0.13, false), [(0, 100), (10, 30)]);
   assert_eq!(numbers(round, 0.95, true), [(8, 100), (18, 50)]);
   assert_eq!(numbers(round, 1.0, false), [(9, 100)]);
}

#[test]
fn no_edge_goes_farther_than_a_pixel_from_one_stage_to_the_next() {
   for (name, lies) in SHOWN {
      let snow = snow_of(&painted(name, lies));
      let (series, wide, parts) = (snow.series, snow.width(), snow.parts.clone());
      let pictures = snow.draw();
      assert_eq!(pictures.len(), series.count() as usize, "{name}");
      for stage in 1..series.stages as usize {
         for (part, place) in parts.iter().enumerate() {
            let [now, next] = [stage - 1, stage].map(|stage| &pictures[stage][part]);
            let seen = seen_rows(place);
            for x in 0..wide {
               // All of the column, so that a soft border counts as little as
               // it covers.
               let sum = |picture: &[u8]| -> f32 {
                  let column = seen.clone().map(|y| alpha(picture, wide, x, y));
                  column.sum()
               };
               let change = (sum(next) - sum(now)).abs();
               // Round snow has two edges in one picture.
               let most = if series.shadows > 0 { 1.15 } else { 2.0 };
               assert!(change < most, "{name} {stage} {part} {x}: {change}");
            }
         }
      }
   }
}

#[test]
fn it_never_flickers_between_two_stages() {
   for (name, lies) in SHOWN {
      let snow = snow_of(&painted(name, lies));
      let (series, parts) = (snow.series, snow.parts.len());
      let pictures = snow.draw();
      let stages = series.stages as f32;
      for part in 0..parts {
         for stage in [3.0, 9.0, stages - 2.0] {
            // Just before the next stage takes over, and then.
            let before = look(&pictures, series, part, (stage - 0.001) / stages);
            let after = look(&pictures, series, part, (stage + 0.001) / stages);
            let change = before
               .iter()
               .zip(&after)
               .map(|(a, b)| (0..4).map(|i| (a[i] - b[i]).abs()).fold(0.0, f32::max));
            // Only the soft border of what hardly moves right now, and that by
            // no more than what it covers twice.
            let changes: Vec<f32> = change.collect();
            let far = |much: f32| changes.iter().filter(|&&change| change > much).count();
            assert_eq!(far(0.26), 0, "{name} {part} {stage}");
            let is_calm = far(0.12) * 60 < before.len();
            assert!(is_calm, "{name} {part} {stage}: {}", far(0.12));
         }
      }
   }
}

#[test]
fn the_last_stage_is_the_picture_of_the_theme() {
   for (name, lies) in SHOWN {
      let painted = painted(name, lies);
      let snow = snow_of(&painted);
      let (series, wide, parts) = (snow.series, snow.width(), snow.parts.clone());
      let pictures = snow.draw();
      let [width, height] = painted.size.map(|side| side as usize);
      let share = width.div_ceil(wide);
      let (mut wrong, mut all) = (0, 0);
      for (number, part) in parts.iter().enumerate() {
         let look = look(&pictures, series, number, 1.0);
         let first = (part.top * TEXELS) as usize;
         for (row, seen) in seen_rows(part).enumerate() {
            for x in 0..wide {
               // As many columns of the theme as one of these stands for.
               let columns = x * share..((x + 1) * share).min(width);
               let count = columns.len() as f32;
               let there = columns.fold(0.0, |sum, x| {
                  sum + alpha(&painted.rgba, width, x, (first + row).min(height - 1)) / count
               });
               let here = look[seen * wide + x][3];
               all += 1;
               wrong += usize::from((there - here).abs() > 0.06);
            }
         }
      }
      assert!(wrong * 60 < all, "{name}: {wrong} of {all}");
   }
}

#[test]
fn a_straight_edge_ends_behind_the_cut() {
   let snow = snow_of(&painted("snow-bar", [33.0, 18.0]));
   let (series, wide, parts) = (snow.series, snow.width(), snow.parts.clone());
   let [above, below] = parts[..] else {
      panic!("{parts:?}");
   };
   assert_eq!((above.top + above.height, below.top), (18.0, 18.0));
   assert_eq!(below.top + below.height, 33.0);
   let pictures = snow.draw();
   for stage in [5, series.stages as usize / 2, series.stages as usize - 1] {
      let [above_cut, below_cut] = [&pictures[stage][0], &pictures[stage][1]];
      let cut = (above.height * TEXELS) as usize;
      let hidden = (below.hidden() * TEXELS) as usize;
      assert!(
         cut < above.rows && hidden > 0,
         "there is something behind it"
      );
      let (mut full, mut drips) = (0, 0);
      for x in 20..wide - 20 {
         let at_cut = alpha(above_cut, wide, x, cut - 1);
         let behind = alpha(above_cut, wide, x, cut);
         assert!(
            (behind - at_cut).abs() < 0.3,
            "{stage} {x}: {at_cut} {behind}"
         );
         full += usize::from(behind > 0.99);
         let drip = alpha(below_cut, wide, x, hidden);
         let behind = alpha(below_cut, wide, x, hidden - 1);
         assert!((behind - drip).abs() < 0.51, "{stage} {x}: {behind} {drip}");
         drips += usize::from(behind > 0.99);
      }
      assert!(full > wide * 9 / 10, "{stage}: {full} of {wide}");
      assert!(drips < wide, "{stage}");
   }
}

#[test]
fn the_cut_is_on_the_picture() {
   let (name, _) = SHOWN[0];
   // Nothing hangs below the edge, nothing lies above it, or only drips are on
   // the picture, far below the edge.
   let drips = [vec![0; 400 * 24 * 4], vec![255; 400 * 38 * 4]].concat();
   let drips = Painted {
      rgba: drips,
      size: [400, 62],
      lies: [31.0, 2.0],
   };
   let bars = [[20.32, 20.32], [33.0, 0.0], [33.0, 1.2]].map(|lies| painted(name, lies));
   for painted in bars.iter().chain([&drips]) {
      let (snow, lies) = (snow_of(painted), painted.lies);
      let [above, below] = snow.parts[..] else {
         panic!("{:?}", snow.parts);
      };
      assert!(above.height >= 0.0 && below.height >= 0.0, "{lies:?}");
      assert_eq!(above.top + above.height, below.top, "{lies:?}");
      assert_eq!(below.top + below.height, lies[0], "{lies:?}");
      let pictures = snow.draw();
      for (part, place) in snow.parts.iter().enumerate() {
         let all = place.rows * snow.width() * 4;
         assert!(pictures.iter().all(|picture| picture[part].len() == all));
      }
   }
}

#[test]
fn the_shadow_goes_down_with_the_drips() {
   for (name, lies) in [SHOWN[0], SHOWN[1], SHOWN[2]] {
      let snow = snow_of(&painted(name, lies));
      let (series, wide) = (snow.series, snow.width());
      let (rows, hidden) = (
         snow.parts[1].rows,
         (snow.parts[1].hidden() * TEXELS) as usize,
      );
      let pictures = snow.draw();
      let mut before = 0;
      for number in 0..series.shadows {
         let depth = (number + 1) as f32 / series.shadows as f32;
         let shadow = &pictures[(series.stages + number) as usize];
         assert!(
            shadow[0]
               .as_chunks::<4>()
               .0
               .iter()
               .all(|texel| texel[3] == 0),
            "none above the edge"
         );
         // How far below the edge there is some of it, and some of the snow.
         let end = |picture: &[u8]| {
            let is_dark = |row: &usize| (0..wide).any(|x| alpha(picture, wide, x, *row) > 0.04);
            (hidden..rows)
               .rfind(is_dark)
               .map_or(0, |row| row + 1 - hidden)
         };
         let stage = (depth * series.stages as f32) as usize - 1;
         let (dark, drips) = (end(&shadow[1]), end(&pictures[stage][1]));
         assert!(dark >= before, "{name} {number}: {dark} after {before}");
         assert!(dark < drips + 13, "{name} {number}: {dark} below {drips}");
         before = dark;
      }
      assert!(before > 12, "{name}: {before}");
      // Nobody sees where drips will be before they come out.
      let first = &pictures[series.stages as usize][1];
      let dark = |x: usize, below: usize| alpha(first, wide, x, hidden + below);
      let ahead = (24..wide - 24).find(|&x| dark(x, 8) > 0.13 * dark(x, 0));
      assert_eq!(ahead, None, "{name}");
   }
}

#[test]
fn there_are_no_upright_lines_in_the_shadow() {
   for (name, lies) in [SHOWN[0], SHOWN[1], SHOWN[2]] {
      let snow = snow_of(&painted(name, lies));
      let (series, wide) = (snow.series, snow.width());
      let rows = seen_rows(&snow.parts[1]);
      let pictures = snow.draw();
      for number in 0..series.shadows {
         let depth = (number + 1) as f32 / series.shadows as f32;
         let stage = (depth * series.stages as f32).ceil() as usize - 1;
         let snow = &pictures[stage][1];
         let shadow = &pictures[(series.stages + number) as usize][1];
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
         let inner = rows
            .clone()
            .flat_map(|y| (1..wide - 1).map(move |x| y * wide + x));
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
   let snow = snow_of(&painted("snow-icon-a", [22.0, 10.0]));
   assert_eq!(snow.series.shadows, 0);
   assert_eq!(snow.parts.len(), 1);
   let (wide, rows, top) = (snow.width(), snow.parts[0].rows, snow.parts[0].top);
   let pictures = snow.draw();
   // Where the first snow lies in the middle, and at both ends of it.
   let height = |x: usize| {
      let column: Vec<f32> = (0..rows)
         .map(|y| alpha(&pictures[2][0], wide, x, y))
         .collect();
      let sum: f32 = column.iter().sum();
      let at: f32 = column.iter().enumerate().map(|(y, a)| y as f32 * a).sum();
      top + at / sum / TEXELS
   };
   let filled = |x: usize| (0..rows).any(|y| alpha(&pictures[2][0], wide, x, y) > 0.5);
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
      let snow = snow_of(&painted(name, lies));
      let (count, wide) = (snow.series.stages as usize, snow.width());
      let pictures = snow.draw();
      for stage in 1..count {
         let [before, lack, after] =
            [stage - 1, count + stage - 1, stage].map(|number| &pictures[number][0]);
         let texel =
            |picture: &[u8], at: usize| -> [u8; 4] { picture[at * 4..][..4].try_into().unwrap() };
         // In the middle between two texels the graphics card shows the mean of
         // both, of the colors and of alpha.
         let between = |picture: &[u8], [a, b]: [usize; 2]| {
            let (a, b) = (texel(picture, a), texel(picture, b));
            std::array::from_fn::<u8, 4, _>(|i| a[i].midpoint(b[i]))
         };
         let bright = |[r, g, b, _]: [f32; 4]| (r + g + b) / 3.0;
         let of_a_texel = |at: usize| bright(over([0.0; 4], &texel(after, at), 1.0));
         let inner = (0..after.len() / 4 - wide).filter(|at| at % wide + 1 < wide);
         let pairs = inner.flat_map(|at| [[at, at + 1], [at, at + wide]]);
         let solid = pairs.filter(|pair| pair.iter().all(|&at| after[at * 4 + 3] > 250));
         for pair in solid {
            let seen = over([0.0; 4], &between(before, pair), 1.0);
            let seen = bright(over(seen, &between(lack, pair), 1.0));
            let least = pair.map(of_a_texel).into_iter().fold(1.0, f32::min);
            assert!(
               seen > least - 0.06,
               "{name} {stage}: {seen} between {least} at {pair:?}"
            );
         }
      }
   }
}

#[test]
fn what_is_no_snow_is_refused() {
   let size = [40, 20];
   let empty = vec![0; 40 * 20 * 4];
   assert!(
      Snow::of(&empty, size, [10.0, 5.0]).is_none(),
      "nothing on it"
   );
   let dark = [3, 14, 24, 200].repeat(40 * 20);
   assert!(Snow::of(&dark, size, [10.0, 5.0]).is_none(), "only shadow");
   let white = vec![255; 40 * 20 * 4];
   assert!(Snow::of(&white, size, [10.0, 5.0]).is_some());
   assert!(Snow::of(&white[4..], size, [10.0, 5.0]).is_none());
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
      assert!(Snow::of(&white, size, lies).is_none(), "{lies:?}");
      assert!(Snow::in_one_piece(&white, size, lies).is_none(), "{lies:?}");
   }
   assert!(Snow::of(&[], [0, 0], [10.0, 5.0]).is_none());
   assert!(Snow::of(&[], [u32::MAX, u32::MAX], [10.0, 5.0]).is_none());
}

/// In one piece, the rows of texels and all of it at one depth.
fn in_one_piece(from: &Painted) -> (Snow, usize) {
   let snow = Snow::in_one_piece(&from.rgba, from.size, from.lies).expect("there is snow on it");
   assert_eq!(snow.parts.len(), 1);
   let rows = snow.parts[0].rows;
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
      let first = (snow.parts[0].top * TEXELS) as usize;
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
