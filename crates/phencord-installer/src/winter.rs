//! The snow in the window. It falls between the board and the paper, and lies
//! on the upper edges of the paper until the mouse sweeps it away. The graphics
//! card draws all of it, nothing here is painted by the processor.

use std::{
   f32::consts::TAU,
   sync::Arc,
   time::Instant,
};

use gpui::{
   App,
   Bounds,
   Corners,
   Pixels,
   RenderImage,
   TransformationMatrix,
   Window,
   fill,
   point,
   px,
   radians,
   rgb,
   size,
};

use crate::picture::{
   bird::Point,
   paper::{
      CARD,
      Spot,
      TAG,
   },
   scene::View,
};

#[allow(dead_code)]
#[path = "../../phencord-host/src/lying_snow/pile.rs"]
pub mod pile;
#[allow(dead_code, unused_imports)]
#[path = "../../phencord-backdrop/src/snow.rs"]
pub mod snow;

use pile::Pile;

/// The window is open for a minute, not for an evening: snow that takes ten
/// minutes in Discord takes three here, and more of it lies there at first.
const FASTER: f32 = 3.3;
const LIES_AT_FIRST: f32 = 0.65;

pub const CARD_SNOW: usize = 0;
pub const TAG_SNOW: usize = 1;
pub const SHEET_SNOW: usize = 2;

/// Where a picture of snow lies on its paper, in units of the stage.
struct Edge {
   /// From the left end of the paper.
   from:  f64,
   width: f64,
}

/// The height of all snow above its edge, for the mouse.
const HIGH: [f64; 3] = [9.6, 7.4, 10.2];
/// The edge is that far below the upper border of a picture, and as far a
/// picture reaches beyond both ends.
const ABOVE: f64 = 14.0;
const BESIDE: f64 = 3.0;

pub struct Winter {
   pub piles:    [Pile; 3],
   pub pictures: [Arc<RenderImage>; 3],
   pub time:     f64,
   mouse:        Option<([f64; 2], Instant)>,
   pub calm:     bool,
}

fn picture(png: &[u8]) -> Arc<RenderImage> {
   let mut image = image::load_from_memory(png).expect("ours").to_rgba8();
   for pixel in image.pixels_mut() {
      pixel.0.swap(0, 2);
   }
   Arc::new(RenderImage::new([image::Frame::new(image)]))
}

/// Opacity of a falling flake after fading out in front of the `words` boxes
/// (left, top, right, bottom in pixels of the window).
pub(crate) fn flake_alpha(
   [x, y]: [f32; 2],
   radius: f32,
   base_alpha: f32,
   words: &[[f64; 4]],
) -> f32 {
   let near = words
      .iter()
      .map(|&[left, top, right, bottom]| {
         let [x, y] = [f64::from(x), f64::from(y)];
         let dx = (left - x).max(x - right).max(0.0);
         let dy = (top - y).max(y - bottom).max(0.0);
         dx.hypot(dy) as f32 - radius
      })
      .fold(f32::MAX, f32::min);
   let clear = (near / 30.0).clamp(0.0, 1.0);
   base_alpha * clear * clear * (3.0 - 2.0 * clear)
}

impl Winter {
   pub fn new(calm: bool) -> Self {
      let pile = |seed| {
         let mut pile = if calm {
            Pile::full(seed)
         } else {
            Pile::new(seed)
         };
         pile.grow((LIES_AT_FIRST - 0.25) * 600.0);
         pile
      };
      Self {
         piles: [pile(3), pile(11), pile(29)],
         pictures: [
            picture(include_bytes!("../assets/new-year/snow-card.png")),
            picture(include_bytes!("../assets/new-year/snow-tag.png")),
            picture(include_bytes!("../assets/new-year/snow-sheet.png")),
         ],
         time: 40.0,
         mouse: None,
         calm,
      }
   }

   pub fn forget_mouse(&mut self) {
      self.mouse = None;
   }

   /// Moves the snow on and says whether it goes on moving. While it does not
   /// snow, only what was swept off falls to its end.
   pub fn advance(&mut self, dt: f64, is_snowing: bool) -> bool {
      if self.calm {
         return false;
      }
      if is_snowing {
         self.time += dt;
      }
      for pile in &mut self.piles {
         if is_snowing {
            pile.grow(dt as f32 * FASTER);
         }
         pile.fall(dt as f32);
      }
      is_snowing || self.piles.iter().any(|pile| !pile.grains().is_empty())
   }

   fn edge(which: usize, paper_width: f64) -> Edge {
      match which {
         // Left of it the cord is wound.
         CARD_SNOW => {
            Edge {
               from:  76.0,
               width: 207.0,
            }
         },
         TAG_SNOW => {
            Edge {
               from:  11.5,
               width: 50.0,
            }
         },
         _ => {
            Edge {
               from:  2.0,
               width: paper_width - 4.0,
            }
         },
      }
   }

   /// The mouse is at `at` on the stage now.
   pub fn sweep(&mut self, at: Point, papers: [Option<Spot>; 3]) -> bool {
      self.sweep_at(at, Instant::now(), papers)
   }

   pub(crate) fn sweep_at(&mut self, at: Point, now: Instant, papers: [Option<Spot>; 3]) -> bool {
      let before = self.mouse.replace((at, now));
      let Some((from, then)) = before.filter(|_| !self.calm) else {
         return false;
      };
      let time = now.saturating_duration_since(then).as_secs_f32();
      let mut is_swept = false;
      for (which, paper) in papers.into_iter().enumerate() {
         let Some(paper) = paper else {
            continue;
         };
         let edge = Self::edge(which, paper.width);
         let on_edge = |[x, y]: Point| [(x - paper.x - edge.from) as f32, (y - paper.y) as f32];
         is_swept |= self.piles[which].sweep([on_edge(from), on_edge(at)], time, [
            edge.width as f32,
            HIGH[which] as f32,
         ]);
      }
      is_swept
   }

   /// `corner` is the upper left end of the paper in pixels of the window.
   pub fn paint_lying(
      &self,
      which: usize,
      corner: gpui::Point<Pixels>,
      paper_width: f64,
      scale: f64,
      window: &mut Window,
   ) {
      let edge = Self::edge(which, paper_width);
      let units = |length: f64| px((length * scale) as f32);
      let pile = &self.piles[which];
      let left = corner.x + units(edge.from);
      let picture = &self.pictures[which];
      let tall = f64::from(picture.size(0).height.0) / 4.0;
      let stretches = pile.stretches(edge.width as f32);
      let last = stretches.len();
      for (i, stretch) in stretches.into_iter().enumerate() {
         let depth = f64::from(stretch.depth);
         let whole = Bounds {
            origin: point(left - units(BESIDE), corner.y - units(ABOVE * depth)),
            size:   size(units(edge.width + 2.0 * BESIDE), units(tall * depth)),
         };
         // The ends of the picture reach beyond the edge.
         let from = if stretch.from <= 0.0 {
            -BESIDE
         } else {
            f64::from(stretch.from)
         };
         let to = if i + 1 == last && f64::from(stretch.to) >= edge.width - 0.01 {
            edge.width + BESIDE
         } else {
            f64::from(stretch.to)
         };
         let seen = Bounds {
            origin: point(left + units(from), whole.origin.y),
            size:   size(units(to - from), whole.size.height),
         };
         let _ = window.paint_image(seen, whole, Corners::default(), picture.clone(), 0, false);
      }
      for grain in pile.grains() {
         let radius = units(f64::from(grain.radius));
         let middle = point(
            left + units(f64::from(grain.x)),
            corner.y + units(f64::from(grain.y)),
         );
         let bounds = Bounds {
            origin: middle - point(radius, radius),
            size:   size(radius * 2.0, radius * 2.0),
         };
         let color = gpui::Hsla::from(rgb(0xF4F9FF)).opacity(grain.alpha);
         window.paint_quad(fill(bounds, color).corner_radii(radius));
      }
   }

   /// Flakes fade away in front of `words`, boxes in pixels of the window.
   pub fn paint_falling(&self, view: View, words: &[[f64; 4]], window: &mut Window, cx: &App) {
      // Flakes that stand still in the air would look like dirt.
      if self.calm {
         return;
      }
      let [width, height] = [view.width as f32, view.height as f32];
      let dpr = view.dpr as f32;
      for fall in snow::snowfall(width, height) {
         let ways = f64::from(fall.start) + self.time / f64::from(fall.time);
         let part = ways.fract() as f32;
         let turned = (f64::from(fall.turn) + self.time / f64::from(fall.turn_time)).fract() as f32;
         let spin = (self.time * f64::from(fall.spin)).fract() as f32 * TAU;
         let x = fall.from(ways as u32) + fall.lean * part + fall.swing * (turned * TAU).sin();
         let y = part * fall.way - fall.radius;
         let alpha = flake_alpha([x, y], fall.radius, fall.alpha, words);
         if alpha < 0.02 || !(-fall.radius..width + fall.radius).contains(&x) {
            continue;
         }
         // In whole pixels, so that all flakes of about one size share one
         // picture. The rest of the place is in the matrix.
         let side = (fall.radius * 2.6 * dpr).ceil().max(3.0);
         let middle = [x * dpr, y * dpr];
         let origin = middle.map(|at| (at - side / 2.0).round());
         let real = origin.map(|at| at + side / 2.0);
         let place =
            |[x, y]: [f32; 2]| point(gpui::ScaledPixels::from(x), gpui::ScaledPixels::from(y));
         let turn = TransformationMatrix::unit()
            .translate(place(middle))
            .rotate(radians(spin))
            .translate(place(real.map(|at| -at)));
         let bounds = Bounds {
            origin: point(px(origin[0] / dpr), px(origin[1] / dpr)),
            size:   size(px(side / dpr), px(side / dpr)),
         };
         let (name, drawing) = FLAKES[fall.kind];
         let color = gpui::Hsla::from(rgb(0xF0F6FF)).opacity(alpha);
         let _ = window.paint_svg(
            bounds,
            name.into(),
            Some(drawing.as_bytes()),
            turn,
            color,
            cx,
         );
      }
   }
}

/// A flake has the radius 1, its picture reaches to 1.3.
const FLAKES: [(&str, &str); 4] = [
   ("flake-far", FAR),
   ("flake-near", NEAR),
   ("flake-star", STAR),
   ("flake-close", CLOSE),
];
const FAR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-1.3 -1.3 2.6 2.6"><defs><radialGradient id="a" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1"><stop offset=".5"/><stop offset=".62" stop-opacity=".84"/><stop offset=".75" stop-opacity=".5"/><stop offset=".88" stop-opacity=".16"/><stop offset="1" stop-opacity="0"/></radialGradient></defs><circle r="1" fill="url(#a)"/></svg>"##;
const NEAR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-1.3 -1.3 2.6 2.6"><defs><radialGradient id="a" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1"><stop offset=".65"/><stop offset=".74" stop-opacity=".84"/><stop offset=".825" stop-opacity=".5"/><stop offset=".91" stop-opacity=".16"/><stop offset="1" stop-opacity="0"/></radialGradient></defs><circle r="1" fill="url(#a)"/></svg>"##;
const STAR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-1.3 -1.3 2.6 2.6"><path d="M-.83 0H.83M-.415 -.719L.415 .719M.415 -.719L-.415 .719" stroke="#000" stroke-width=".34" stroke-linecap="round"/></svg>"##;
const CLOSE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-1.3 -1.3 2.6 2.6"><defs><filter id="b" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation=".09"/></filter></defs><path filter="url(#b)" d="M-.65 0H.65M-.325 -.563L.325 .563M.325 -.563L-.325 .563" stroke="#000" stroke-width=".34" stroke-linecap="round"/></svg>"##;

/// The papers that can carry snow now, as they lie on the stage.
pub fn papers(has_card: bool, has_tag: bool, sheet: Option<Spot>) -> [Option<Spot>; 3] {
   [has_card.then_some(CARD), has_tag.then_some(TAG), sheet]
}
