//! What hangs on the board itself in the days around New Year, a garland of
//! pompoms along its upper edge and small firs strung on pins like the bird.
//! It is painted once, together with the board.

use std::f64::consts::{
   PI,
   TAU,
};

use tiny_skia::Transform;

use super::{
   bird::{
      Point,
      Random,
      between,
      lerp,
   },
   canvas::{
      Canvas,
      Rgb,
      ink,
      mix,
      wash,
   },
   lines::{
      self,
      Coat,
      Dye,
      Line,
      Place,
   },
   outfit::Piece,
   paint::{
      COTTON,
      Pins,
      SHADOW,
      paint_twist,
   },
   scene::View,
};

/// From hook to hook, and from pompom to pompom.
const HOOKS: f64 = 150.0;
const FIRST_HOOK: f64 = 118.0;
const POMPOMS: f64 = 37.5;
/// The tip of the right wing is there, nothing thick hangs behind it.
const WING_TIP: f64 = 838.0;

const PINE: [Rgb; 2] = [[150.0, 222.0, 160.0], [58.0, 158.0, 112.0]];
const GOLD: Rgb = [255.0, 214.0, 116.0];
const BARK: Rgb = [196.0, 146.0, 92.0];

/// The firs stand where nothing hangs down: the free cord bows above them, and
/// the loops of the left wing end beside them. Those beside the stage are only
/// there in a wide window.
const FIRS: [(f64, f64); 6] = [
   (33.0, 74.0),
   (370.0, 55.0),
   (409.0, 40.0),
   (-31.0, 96.0),
   (-92.0, 66.0),
   (900.0, 88.0),
];

/// The edges of the window on the stage: left, top, right, bottom.
fn edges(view: View) -> [f64; 4] {
   let [left, top] = view.to_stage([0.0, 0.0]);
   let [right, bottom] = view.to_stage([view.width, view.height]);
   [left, top, right, bottom]
}

fn hook(i: i32, top: f64) -> Point {
   let at = FIRST_HOOK + f64::from(i) * HOOKS;
   [at, top + 3.4 + 0.8 * (f64::from(i) * 2.1).sin()]
}

fn sag(i: i32) -> f64 {
   6.4 + 1.3 * (f64::from(i) * 1.7 + 0.6).sin()
}

/// The string between hook `i` and the next one.
fn string_at(i: i32, share: f64, top: f64) -> Point {
   let [x, y] = between(hook(i, top), hook(i + 1, top), share);
   [x, y + sag(i) * 4.0 * share * (1.0 - share)]
}

/// The garland is not lower than that, the firs with their stars not higher.
const UPPER_STRIP: f64 = 34.0;
const LOWER_STRIP: f64 = 128.0;

pub(super) fn paint(board: &mut [u8], columns: usize, view: View, pins: &Pins, balls: &[Piece; 4]) {
   let rows = board.len() / 4 / columns.max(1);
   let place = view.place();
   let [left, top, right, bottom] = edges(view);
   // Nothing is painted between the garland and the firs, so two strips are
   // enough.
   let tall = |units: f64| ((units * place.scale).ceil() as usize).min(rows);
   let mut strip = |first: usize, rows: usize, paint: &dyn Fn(&mut Canvas)| {
      if rows == 0 {
         return;
      }
      let mut canvas = Canvas::new(columns as f64, rows as f64);
      canvas.at = Transform::from_row(
         place.scale as f32,
         0.0,
         0.0,
         place.scale as f32,
         place.left as f32,
         (place.top - first as f64) as f32,
      );
      paint(&mut canvas);
      lay(&mut board[first * columns * 4..], canvas.pixels.data());
   };
   let low = tall(LOWER_STRIP);
   let here = Place {
      top: place.top - (rows - low) as f64,
      ..place
   };
   strip(rows - low, low, &|canvas| {
      for (seed, (x, high)) in FIRS.into_iter().enumerate() {
         let half = high * 0.35;
         if x - half > left && x + half < right {
            strung_fir(
               canvas,
               [x, bottom - 15.0],
               high,
               seed as u64 + 1,
               pins,
               here,
            );
         }
      }
   });
   strip(0, tall(UPPER_STRIP), &|canvas| {
      garland(canvas, [left, top, right], pins, balls);
   });
}

fn lay(board: &mut [u8], strip: &[u8]) {
   let pixels = board.as_chunks_mut::<4>().0.iter_mut();
   for (under, over) in pixels.zip(strip.as_chunks::<4>().0) {
      if over[3] == 0 {
         continue;
      }
      let rest = 255 - u32::from(over[3]);
      for k in 0..3 {
         let below = (u32::from(under[k]) * rest + 127) / 255;
         under[k] = (below + u32::from(over[2 - k])).min(255) as u8;
      }
   }
}

fn garland(canvas: &mut Canvas, [left, top, right]: [f64; 3], pins: &Pins, balls: &[Piece; 4]) {
   let first = ((left - FIRST_HOOK) / HOOKS).floor() as i32 - 1;
   let last = ((right - FIRST_HOOK) / HOOKS).ceil() as i32;
   let points: Vec<Point> = (first..=last)
      .flat_map(|i| (0..24).map(move |k| string_at(i, f64::from(k) / 24.0, top)))
      .collect();
   canvas.moved([3.0, 4.4], |canvas| {
      canvas.stroke(1.5, wash(SHADOW, 0.34), |trace| {
         trace.through(&points);
      });
   });
   canvas.stroke(2.4, wash(0x05_181E, 0.55), |trace| {
      trace.through(&points);
   });
   canvas.stroke(1.5, ink(COTTON), |trace| {
      trace.through(&points);
   });
   paint_twist(canvas, &points);
   let per_hook = (HOOKS / POMPOMS).round() as i32;
   let mut random = Random::new(41);
   for i in first..=last {
      let [x, y] = hook(i, top);
      canvas.stamp(&pins.brass, [x, y], 1.0, 1.0);
      for k in 0..per_hook {
         let share = (f64::from(k) + 0.5) / f64::from(per_hook) + (random.next() - 0.5) * 0.02;
         let size = 0.92 + random.next() * 0.16;
         let [x, y] = string_at(i, share, top);
         if (x - WING_TIP).abs() < 17.0 && top > -14.0 {
            continue;
         }
         let color = [0, 1, 2, 1, 3, 1][(i * per_hook + k).rem_euclid(6) as usize];
         balls[color].paint(canvas, [x, y + 3.4], f64::from(k) * 1.3, size, 1.0);
      }
   }
}

/// A fir of three fans, each of them one cord that runs from the top pin to
/// the lower ones and back, like the wings of the bird.
fn strung_fir(canvas: &mut Canvas, [x, y]: Point, high: f64, seed: u64, pins: &Pins, place: Place) {
   let mut random = Random::new(seed * 97 + 5);
   let mut set = |[px, py]: Point| {
      [
         px + (random.next() - 0.5) * 1.1,
         py + (random.next() - 0.5) * 1.1,
      ]
   };
   let up = |share: f64| y - high * share;
   let wide = high * 0.33;
   // From the lowest tier to the highest: its top, its lower edge, half of it.
   let tiers = [
      (0.60, 0.09, 1.0, 9),
      (0.79, 0.35, 0.75, 7),
      (0.945, 0.61, 0.50, 5),
   ];
   // A small one has less room for pins.
   let fewer = if high < 48.0 { 2 } else { 0 };
   let size = 0.36 + high * 0.0036;
   let mut heads = Vec::new();
   let mut cords: Vec<([Point; 2], Rgb)> = Vec::new();
   let trunk = [set([x - 2.6, up(0.0)]), set([x + 2.6, up(0.0)])];
   for (i, foot) in trunk.iter().enumerate() {
      for k in [-1.4, 1.4] {
         let above = [x + k + i as f64 * 0.8 - 0.4, up(0.16)];
         cords.push(([*foot, above], BARK));
      }
   }
   cords.push((trunk, BARK));
   heads.extend(trunk);
   for (tier, &(from, to, half, count)) in tiers.iter().enumerate() {
      let count = count - fewer;
      let apex = set([x, up(from)]);
      let edge: Vec<Point> = (0..count)
         .map(|i| {
            let share = f64::from(i) / f64::from(count - 1) * 2.0 - 1.0;
            // The branches bow, their ends come up again.
            let bow = (share * PI / 2.0).cos() * high * 0.035;
            let tooth = if i % 2 == 1 { -high * 0.022 } else { 0.0 };
            set([x + share * wide * half, up(to) + bow + tooth])
         })
         .collect();
      let color = |at: Point| {
         let share = ((at[1] - up(1.0)) / high).clamp(0.0, 1.0);
         mix(PINE[0], PINE[1], share)
      };
      for (i, &pin) in edge.iter().enumerate() {
         // There and back, so that two cords lie side by side.
         for aside in [-0.9, 0.9] {
            cords.push(([[apex[0] + aside, apex[1]], pin], color(pin)));
         }
         if i > 0 {
            cords.push(([edge[i - 1], pin], color(pin)));
         }
         if i > 1 {
            cords.push(([edge[i - 2], pin], color([pin[0], pin[1] - high * 0.2])));
         }
      }
      heads.extend(edge);
      if tier < 2 {
         heads.push(apex);
      }
   }
   // The star is one cord around five pins.
   let middle = [x, up(1.0)];
   let radius = high * 0.075;
   let tip = |i: usize| {
      let angle = -PI / 2.0 + i as f64 * TAU * 2.0 / 5.0;
      [
         middle[0] + angle.cos() * radius,
         middle[1] + angle.sin() * radius,
      ]
   };
   let star: Vec<Point> = (0..5).map(|i| set(tip(i))).collect();
   for i in 0..5 {
      cords.push(([star[i], star[(i + 1) % 5]], GOLD));
   }
   heads.extend(&star);

   // Hundreds of cords, so they are painted the fast way, like the bird.
   let line = |[a, b]: [Point; 2], [dx, dy]: Point, coats| {
      let way = ([a[0] + dx, a[1] + dy], None, [b[0] + dx, b[1] + dy]);
      Line::new(place, way, [0.0; 2], coats)
   };
   let coat = |width, alpha, color| {
      Coat {
         width,
         alpha,
         dye: Dye::Plain(color),
      }
   };
   let shadows = cords
      .iter()
      .map(|&(ends, _)| line(ends, [5.0, 7.0], vec![coat(1.5, 0.2, [3, 22, 28])]));
   let strings = cords.iter().map(|&(ends, color)| {
      let light = lerp(0.88, 1.06, (ends[0][0] + ends[1][0]).sin().abs());
      let color = color.map(|part| (part * light).min(255.0) as u8);
      line(ends, [0.0; 2], vec![
         coat(2.0, 0.42, [5, 24, 30]),
         coat(1.15, 1.0, color),
      ])
   });
   let all: Vec<Line> = shadows.chain(strings).collect();
   lines::paint(canvas, place, &all);
   for head in heads {
      canvas.stamp(&pins.brass, head, 1.0, size);
   }
}
