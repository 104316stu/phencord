//! The things made of paper: the card the cord is wound on, which is the main
//! button, the tag that hangs on it, and the sheet that is pinned to the board.

use std::f64::consts::TAU;

use tiny_skia::{
   FilterQuality,
   LineCap,
   Pattern,
   Pixmap,
   SpreadMode,
   Transform,
};

use super::{
   bird::{
      Point,
      Random,
   },
   canvas::{
      Canvas,
      Ink,
      Rgb,
      Trace,
      ink,
      lit,
      rgb,
      sheen,
      wash,
   },
   paint::{
      COTTON,
      Color,
      Pins,
      SHADOW,
      paint_hole,
      paint_twist,
   },
};

/// A place on the stage.
#[derive(Clone, Copy)]
pub struct Spot {
   pub x:      f64,
   pub y:      f64,
   pub width:  f64,
   pub height: f64,
}

pub const CARD: Spot = Spot {
   x:      486.0,
   y:      514.0,
   width:  284.0,
   height: 60.0,
};
pub const TAG: Spot = Spot {
   x:      782.0,
   y:      520.0,
   width:  62.0,
   height: 48.0,
};
/// Where the free cord comes to the card.
pub const HOOK: Point = [CARD.x + 22.0, CARD.y + 3.0];

/// The windings lie side by side in a waist of the card.
const WINDINGS: f64 = 26.0;
const WINDING_STEP: f64 = 2.14;
const WAIST_LEFT: f64 = 13.0;
const WAIST_RIGHT: f64 = WAIST_LEFT + WINDINGS * WINDING_STEP + 5.0;
const WAIST_DEEP: f64 = 4.6;

const IVORY: [u32; 2] = [0xFB_F4E4, 0xE9_DEC6];
const KRAFT: [u32; 2] = [0xE0_BF8C, 0xC3_9A62];
const SHEET: u32 = 0xF4_EBD8;

/// Short fibers and a few specks, a tile for every paper. It has two pixels for
/// each unit.
pub fn make_fibers() -> Pixmap {
   const SIZE: f64 = 180.0;
   let mut canvas = Canvas::new(SIZE * 2.0, SIZE * 2.0);
   canvas.at = Transform::from_scale(2.0, 2.0);
   let mut random = Random::new(23);
   for _ in 0..900 {
      let [x, y] = [random.next() * SIZE, random.next() * SIZE];
      let angle = random.next() * TAU;
      let length = 0.8 + random.next() * 1.9;
      let shade = if random.next() < 0.5 {
         wash(0x7A_5C30, 0.04 + random.next() * 0.09)
      } else {
         wash(0xFF_FFFF, 0.1 + random.next() * 0.22)
      };
      // Fibers that leave the tile come in again on the other side.
      canvas.stroke(0.28 + random.next() * 0.3, shade, |trace| {
         for [dx, dy] in [[0.0, 0.0], [SIZE, 0.0], [0.0, SIZE], [-SIZE, 0.0], [
            0.0, -SIZE,
         ]] {
            let [x, y] = [x + dx, y + dy];
            let end = [x + angle.cos() * length, y + angle.sin() * length];
            trace.start([x, y]).line(end);
         }
      });
   }
   for _ in 0..60 {
      let at = [random.next() * SIZE, random.next() * SIZE];
      let radius = 0.2 + random.next() * 0.45;
      canvas.disc(at, radius, wash(0x60_421C, 0.06 + random.next() * 0.14));
   }
   canvas.pixels
}

/// What all papers are made with.
pub struct Desk {
   pub pins:   Pins,
   pub fibers: Pixmap,
}

fn fill_paper(canvas: &mut Canvas, fibers: &Pixmap, ink: Ink, trace: impl Fn(&mut Trace)) {
   canvas.fill(ink, &trace);
   let fibers = Pattern::new(
      fibers.as_ref(),
      SpreadMode::Repeat,
      FilterQuality::Bilinear,
      1.0,
      Transform::from_scale(0.5, 0.5),
   );
   canvas.fill(fibers, &trace);
}

fn two_tones([light, dark]: [u32; 2], to: Point) -> Ink {
   sheen([0.0, 0.0], to, &[(0.0, rgb(light)), (1.0, rgb(dark))])
}

fn trace_card(trace: &mut Trace) {
   let [w, h] = [CARD.width, CARD.height];
   let [left, right, deep] = [9.0, WAIST_RIGHT, WAIST_DEEP];
   trace
      .start([2.4, 0.0])
      .line([left - 1.0, 0.0])
      .bend([left + 1.0, 0.0], [left + 1.4, 2.0])
      .bend([left + 2.0, deep], [left + 4.0, deep])
      .line([right - 4.0, deep])
      .bend([right - 2.0, deep], [right - 1.4, 2.0])
      .bend([right - 1.0, 0.0], [right + 1.0, 0.0])
      .line([w - 2.4, 0.0])
      .bend([w, 0.0], [w, 2.4])
      .line([w, h - 2.4])
      .bend([w, h], [w - 2.4, h])
      .line([right + 1.0, h])
      .bend([right - 1.0, h], [right - 1.4, h - 2.0])
      .bend([right - 2.0, h - deep], [right - 4.0, h - deep])
      .line([left + 4.0, h - deep])
      .bend([left + 2.0, h - deep], [left + 1.4, h - 2.0])
      .bend([left + 1.0, h], [left - 1.0, h])
      .line([2.4, h])
      .bend([0.0, h], [0.0, h - 2.4])
      .line([0.0, 2.4])
      .bend([0.0, 0.0], [2.4, 0.0])
      .close();
}

/// Where the label may begin, it makes room for the windings.
pub fn label_start(wound: f64) -> f64 {
   22.0 + wound * (WAIST_LEFT + WINDINGS * WINDING_STEP - 17.0)
}

/// How long a label may be.
pub fn label_room(wound: f64) -> f64 {
   CARD.width - label_start(wound) - 26.0
}

/// The same on the tag.
pub const TAG_ROOM: f64 = 45.0;

/// How the card looks right now.
pub struct Card {
   /// 1 under the pointer and below 0 while the button is pressed.
   pub raised: f64,
   pub dye:    Color,
   /// The shares of the windings, cotton lies on top.
   pub color:  f64,
   pub cotton: f64,
   /// The color of the cord that ends here.
   pub tied:   Option<Rgb>,
}

/// Paints the card with its corner at zero.
pub fn paint_card(canvas: &mut Canvas, desk: &Desk, card: &Card) {
   let [w, h] = [CARD.width, CARD.height];
   let raised = card.raised;
   canvas.moved([5.0 + raised * 2.4, 7.0 + raised * 3.4], |canvas| {
      canvas.fill(wash(SHADOW, 0.42), trace_card);
   });
   canvas.moved([-raised * 0.8, -raised * 1.2], |canvas| {
      let paper = two_tones(IVORY, [w * 0.6, h * 2.0]);
      fill_paper(canvas, &desk.fibers, paper, trace_card);
      let inside = canvas.mask(trace_card);
      canvas.moved([0.5, 0.5], |canvas| {
         let light = wash(0xFF_FFFF, 0.75);
         canvas.stroke_with(0.8, light, LineCap::Round, inside.as_ref(), trace_card);
      });
      canvas.stroke(0.7, wash(0x78_6038, 0.5), trace_card);
      paint_eye(canvas, [w - 9.0, h / 2.0], 2.3, wash(0x78_6038, 0.6));

      let wound = card.color.max(card.cotton) * WINDINGS;
      let eyelet = HOOK[0] - CARD.x;
      if WAIST_LEFT + wound * WINDING_STEP < eyelet + 7.0 {
         paint_eyelet(canvas, [eyelet, h / 2.0], card.tied);
      }
      if wound > 0.5 {
         paint_windings(canvas, card);
      }
   });
}

fn paint_eye(canvas: &mut Canvas, at: Point, radius: f64, rim: Ink) {
   paint_hole(canvas, at, radius);
   canvas.stroke(0.75, rim, |trace| {
      trace.circle(at, radius);
   });
}

/// Seen when nothing is wound on the card any more: the end of the cord.
fn paint_eyelet(canvas: &mut Canvas, [x, y]: Point, tied: Option<Rgb>) {
   paint_hole(canvas, [x, y], 3.4);
   canvas.stroke(2.2, wash(0x8A_6430, 1.0), |trace| {
      trace.circle([x, y], 4.2);
   });
   canvas.stroke(1.1, wash(0xF2_CF87, 1.0), |trace| {
      trace.circle([x - 0.2, y - 0.3], 4.2);
   });
   let Some(cord) = tied else {
      return;
   };
   let mut down = |width, ink, cap, dx: f64, from: f64, to: f64| {
      canvas.stroke_with(width, ink, cap, None, |trace| {
         trace.start([x + dx, from]).line([x + dx, to]);
      });
   };
   down(
      2.3,
      wash(0x32_220E, 0.22),
      LineCap::Round,
      1.8,
      5.0,
      y - 4.0,
   );
   down(3.5, wash(0x3C_2814, 0.55), LineCap::Butt, 0.0, 1.4, y - 1.0);
   down(2.3, ink(cord), LineCap::Butt, 0.0, 1.4, y - 1.0);
   down(2.3, ink(cord), LineCap::Round, 0.0, y - 2.0, y - 1.0);
   paint_twist(canvas, &[[x, 1.4], [x, y - 1.0]]);
}

fn paint_windings(canvas: &mut Canvas, card: &Card) {
   let h = CARD.height;
   let [color, cotton] = [card.color * WINDINGS, card.cotton * WINDINGS];
   let count = color.max(cotton);
   canvas.rect(
      wash(0x46_3014, 0.28),
      [WAIST_LEFT + 1.0, 5.0],
      count * WINDING_STEP + 2.6,
      h - 9.4,
   );
   for i in 0..count.ceil() as usize {
      let i = i as f64;
      let plain = i < cotton - 0.5;
      if !plain && i >= color - 0.5 {
         continue;
      }
      let dye = if plain {
         COTTON
      } else {
         card.dye.at_share(1.0 - (i + 0.5) / WINDINGS)
      };
      let x = WAIST_LEFT + i * WINDING_STEP + 1.0;
      // Round, because the cord turns around the edges of the card.
      let lights = [
         (0.0, 0.5),
         (0.1, 0.86),
         (0.3, 1.06),
         (0.72, 0.93),
         (0.92, 0.74),
         (1.0, 0.42),
      ];
      let round = lights.map(|(at, light)| (at, lit(dye, light)));
      let mut wind = |width, ink, end: f64| {
         canvas.stroke(width, ink, |trace| {
            trace.start([x - 0.5, end]).line([x + 0.5, h - end]);
         });
      };
      wind(2.5, wash(0x28_180A, 0.4), 2.6);
      wind(1.85, sheen([0.0, 1.0], [0.0, h - 1.0], &round), 2.4);
   }
}

fn trace_tag(trace: &mut Trace) {
   let [w, h] = [TAG.width, TAG.height];
   trace
      .start([11.0, 0.0])
      .line([w - 2.0, 0.0])
      .bend([w, 0.0], [w, 2.0])
      .line([w, h - 2.0])
      .bend([w, h], [w - 2.0, h])
      .line([11.0, h])
      .line([0.0, h - 13.0])
      .line([0.0, 13.0])
      .close();
}

/// Paints the tag with its corner at zero.
pub fn paint_tag(canvas: &mut Canvas, desk: &Desk, raised: f64) {
   let [w, h] = [TAG.width, TAG.height];
   canvas.moved([4.0 + raised * 2.0, 6.0 + raised * 3.0], |canvas| {
      canvas.fill(wash(SHADOW, 0.4), trace_tag);
   });
   canvas.moved([-raised * 0.7, -raised], |canvas| {
      let paper = two_tones(KRAFT, [w, h * 1.6]);
      fill_paper(canvas, &desk.fibers, paper, trace_tag);
      canvas.stroke(0.7, wash(0x5C_3E18, 0.55), trace_tag);
      paint_eye(canvas, [9.0, h / 2.0], 2.6, wash(0x5C_3E18, 0.8));
      // A loop of cord goes through this hole and through the one in the card.
      let [x, y] = [
         CARD.x + CARD.width - 9.0 - TAG.x + raised * 0.7,
         h / 2.0 + raised,
      ];
      let middle = h / 2.0;
      for (width, ink, d) in [
         (1.6, wash(SHADOW, 0.3), 2.4),
         (2.7, wash(0x32_220E, 0.6), 0.0),
         (1.6, ink(COTTON), 0.0),
      ] {
         let end = [9.0 + d, middle + d];
         canvas.stroke(width, ink, |trace| {
            trace
               .start([x + d, y + d])
               .curve([x + 8.0 + d, y + 9.0 + d], [1.0 + d, middle + 8.0 + d], end)
               .start([x + d, y + d])
               .curve([x + 9.0 + d, y - 7.0 + d], [d, middle - 6.0 + d], end);
         });
      }
   });
}

/// A sheet with a pin in each of its upper corners, its corner is at zero.
pub fn paint_sheet(canvas: &mut Canvas, desk: &Desk, width: f64, height: f64) {
   canvas.rect(wash(0x04_1A20, 0.4), [8.0, 11.0], width, height);
   fill_paper(canvas, &desk.fibers, wash(SHEET, 1.0), |trace| {
      trace
         .start([0.0, 0.0])
         .line([width, 0.0])
         .line([width, height])
         .line([0.0, height])
         .close();
   });
   for x in [12.0, width - 16.0] {
      let y = 12.0;
      let shade = || wash(0x14_252B, 0.34);
      canvas.stroke(1.5, shade(), |trace| {
         trace.start([x + 1.0, y + 1.4]).line([x + 4.4, y + 6.0]);
      });
      canvas.disc([x + 5.0, y + 6.8], 2.4, shade());
      canvas.stamp(&desk.pins.brass, [x, y], 1.0, 1.0);
   }
}
