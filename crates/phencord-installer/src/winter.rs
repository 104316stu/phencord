//! The snow in the window. It falls between the board and the paper, and piles
//! up on the upper edges of the paper until the mouse sweeps it away. The
//! graphics card draws all of it, the processor only paints a new picture of a
//! pile while it grows.

use std::{
   sync::{
      Arc,
      LazyLock,
   },
   time::Instant,
};

use gpui::{
   App,
   Bounds,
   Corners,
   Pixels,
   RenderImage,
   SharedString,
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
#[allow(dead_code, unused_imports)]
#[path = "../../phencord-backdrop/src/snow_stages.rs"]
pub mod snow_stages;

use pile::Pile;
use snow_stages::{
   Snow,
   TEXELS,
};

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
/// So many texels of a picture are a unit of the stage.
const SHARP: f64 = 4.0;

/// How the snow on one paper looks.
pub struct Look {
   pub full: Arc<RenderImage>,
   /// Paints it while there is less.
   snow:     Option<Snow>,
   /// The last picture it has painted.
   pub now:  Option<Now>,
}

pub struct Now {
   pub picture: Arc<RenderImage>,
   paper_width: f64,
   /// The pile has grown since then, or somebody swept it.
   is_old:      bool,
}

pub struct Winter {
   pub piles: [Pile; 3],
   pub looks: [Look; 3],
   pub time:  f64,
   mouse:     Option<([f64; 2], Instant)>,
   pub calm:  bool,
}

/// The graphics card keeps small pictures side by side, and a larger one shows
/// the first pixels of its neighbor at its ends. So an empty border comes along
/// that is not shown.
const BORDER: u32 = 1;

fn picture(image: &image::RgbaImage) -> Arc<RenderImage> {
   let (width, height) = image.dimensions();
   let empty = image::Rgba([255, 255, 255, 0]);
   let sides = [width, height].map(|side| side + 2 * BORDER);
   let mut framed = image::RgbaImage::from_pixel(sides[0], sides[1], empty);
   for (x, y, pixel) in image.enumerate_pixels() {
      let [red, green, blue, alpha] = pixel.0;
      framed.put_pixel(
         x + BORDER,
         y + BORDER,
         image::Rgba([blue, green, red, alpha]),
      );
   }
   Arc::new(RenderImage::new([image::Frame::new(framed)]))
}

impl Look {
   fn new(png: &[u8]) -> Self {
      let full = image::load_from_memory(png).expect("ours").to_rgba8();
      let tall = f64::from(full.height()) / SHARP;
      let lies = [tall as f32, ABOVE as f32];
      Self {
         snow: Snow::in_one_piece(&full, full.dimensions().into(), lies),
         full: picture(&full),
         now:  None,
      }
   }

   /// The picture of a pile on an `edge`. Where it begins below the upper side
   /// of the full one, and how high it is.
   fn of(&mut self, pile: &Pile, edge: &Edge, window: &mut Window) -> (Arc<RenderImage>, [f64; 2]) {
      let Some(snow) = self.snow.as_ref().filter(|_| !pile.is_full()) else {
         self.forget(window);
         let rows = self.full.size(0).height.0 - 2 * BORDER as i32;
         return (self.full.clone(), [0.0, f64::from(rows) / SHARP]);
      };
      let part = snow.part;
      let place = [f64::from(part.top), part.rows as f64 / f64::from(TEXELS)];
      let is_right = |now: &&Now| !now.is_old && now.paper_width == edge.width;
      if let Some(now) = self.now.as_ref().filter(is_right) {
         return (now.picture.clone(), place);
      }
      // The ends of the picture reach beyond the edge.
      let wide = (edge.width + 2.0 * BESIDE) / snow.width() as f64;
      let rgba = snow.look(|column| {
         let x = (column as f64 + 0.5) * wide - BESIDE;
         pile.depth_at(x.clamp(0.0, edge.width - 0.1) as f32, edge.width as f32)
      });
      let [columns, rows] = [snow.width() as u32, part.rows as u32];
      let image = image::RgbaImage::from_raw(columns, rows, rgba);
      let picture = picture(&image.expect("four bytes for a texel"));
      self.forget(window);
      self.now = Some(Now {
         picture:     picture.clone(),
         paper_width: edge.width,
         is_old:      false,
      });
      (picture, place)
   }

   fn change(&mut self) {
      if let Some(now) = &mut self.now {
         now.is_old = true;
      }
   }

   fn forget(&mut self, window: &mut Window) {
      if let Some(old) = self.now.take() {
         let _ = window.drop_image(old.picture);
      }
   }
}

/// Opacity of a falling flake after fading out in front of the `words` boxes
/// (left, top, right, bottom in pixels of the window).
pub(crate) fn flake_alpha([x, y]: [f32; 2], half: f32, words: &[[f64; 4]]) -> f32 {
   let near = words
      .iter()
      .map(|&[left, top, right, bottom]| {
         let [x, y] = [f64::from(x), f64::from(y)];
         let dx = (left - x).max(x - right).max(0.0);
         let dy = (top - y).max(y - bottom).max(0.0);
         dx.hypot(dy) as f32 - half
      })
      .fold(f32::MAX, f32::min);
   let clear = (near / 30.0).clamp(0.0, 1.0);
   clear * clear * (3.0 - 2.0 * clear)
}

impl Winter {
   pub fn new(calm: bool) -> Self {
      let pile = if calm { Pile::full } else { Pile::new };
      Self {
         piles: [3, 11, 29].map(pile),
         looks: [
            Look::new(include_bytes!("../assets/new-year/snow-card.png")),
            Look::new(include_bytes!("../assets/new-year/snow-tag.png")),
            Look::new(include_bytes!("../assets/new-year/snow-sheet.png")),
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
      for (pile, look) in std::iter::zip(&mut self.piles, &mut self.looks) {
         if is_snowing && !pile.is_full() {
            pile.grow(dt as f32);
            look.change();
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
         let size = [edge.width as f32, HIGH[which] as f32];
         if self.piles[which].sweep([on_edge(from), on_edge(at)], time, size, None) {
            self.looks[which].change();
            is_swept = true;
         }
      }
      is_swept
   }

   /// `corner` is the upper left end of the paper in pixels of the window.
   pub fn paint_lying(
      &mut self,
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
      let (picture, [from, tall]) = self.looks[which].of(pile, &edge, window);
      let seen = Bounds {
         origin: point(left - units(BESIDE), corner.y - units(ABOVE - from)),
         size:   size(units(edge.width + 2.0 * BESIDE), units(tall)),
      };
      let texels = picture
         .size(0)
         .map(|side| (side.0 - 2 * BORDER as i32) as f32);
      let border = size(
         seen.size.width / texels.width * BORDER as f32,
         seen.size.height / texels.height * BORDER as f32,
      );
      let whole = Bounds {
         origin: seen.origin - point(border.width, border.height),
         size:   seen.size + size(border.width * 2.0, border.height * 2.0),
      };
      let _ = window.paint_image(seen, whole, Corners::default(), picture, 0, false);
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
         let flake = fall.after(self.time);
         let half = snow::KINDS[flake.kind].half;
         // It snows over a little more than the window.
         let is_seen = |at: f32, side: f32| (-half..side + half).contains(&at);
         if !is_seen(flake.x, width) || !is_seen(flake.y, height) {
            continue;
         }
         let alpha = flake_alpha([flake.x, flake.y], half, words);
         if alpha < 0.02 {
            continue;
         }
         // In whole pixels, so that all flakes of one size share one picture.
         // The rest of the place is in the matrix.
         let side = (half * 2.6 * dpr).ceil();
         let middle = [flake.x * dpr, flake.y * dpr];
         let origin = middle.map(|at| (at - side / 2.0).round());
         let real = origin.map(|at| at + side / 2.0);
         let place =
            |[x, y]: [f32; 2]| point(gpui::ScaledPixels::from(x), gpui::ScaledPixels::from(y));
         let turn = TransformationMatrix::unit()
            .translate(place(middle))
            .rotate(radians(flake.turned.0.atan2(flake.turned.1)))
            .translate(place(real.map(|at| -at)));
         let bounds = Bounds {
            origin: point(px(origin[0] / dpr), px(origin[1] / dpr)),
            size:   size(px(side / dpr), px(side / dpr)),
         };
         let (name, drawing) = &FLAKES[flake.kind];
         let color = gpui::Hsla::from(rgb(0xF0F6FF)).opacity(alpha);
         let _ = window.paint_svg(
            bounds,
            name.clone(),
            Some(drawing.as_bytes()),
            turn,
            color,
            cx,
         );
      }
   }
}

/// A name and a drawing for every kind. No corner of a flake is farther than 1
/// from its middle, and the picture reaches to 1.3.
static FLAKES: LazyLock<Vec<(SharedString, String)>> = LazyLock::new(|| {
   let draw = |(place, kind): (usize, &snow::Kind)| {
      let corners: Vec<_> = kind
         .outline()
         .map(|[x, y]| format!("{x:.3} {y:.3}"))
         .collect();
      let drawing = format!(
         r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-1.3 -1.3 2.6 2.6"><path d="M{}Z"/></svg>"#,
         corners.join("L")
      );
      (format!("flake-{place}").into(), drawing)
   };
   snow::KINDS.iter().enumerate().map(draw).collect()
});

/// The papers that can carry snow now, as they lie on the stage.
pub fn papers(has_card: bool, has_tag: bool, sheet: Option<Spot>) -> [Option<Spot>; 3] {
   [has_card.then_some(CARD), has_tag.then_some(TAG), sheet]
}
