//! Mirrors the installer's `window.rs` + `screens/` + `picture/motion` glue so
//! every picture state and pointer interaction behaves identically on the web.

use crate::picture::{
   bird::{
      Point,
      STAGE_H,
      STAGE_W,
   },
   motion::{
      CARD_BUTTON,
      Look,
      Motion,
      Work,
   },
   paint::{
      BRIGHT_PALETTES,
      Color,
   },
   scene::{
      BOARD,
      CORDS,
      LABEL,
      LIVE,
      LoosePin,
      MAIN,
      SHADES,
      View,
   },
};

/// Maximum time step per frame, matching
/// `crates/phencord-installer/src/window.rs`.
pub const MAX_DT: f64 = 0.05;

// ---- Presets matching crates/phencord-installer/src/screens/ &
// tests/picture.rs ----

pub const PRESET_EMPTY: u32 = 0;
pub const PRESET_WITHOUT: u32 = 1;
pub const PRESET_PLUGGED: u32 = 2;
pub const PRESET_PARTLY: u32 = 3;
pub const PRESET_FADED: u32 = 4;
pub const PRESET_DAMAGED: u32 = 5;
pub const PRESET_REFUSED: u32 = 6;
pub const PRESET_UNPLUGGED: u32 = 7;
pub const PRESET_FLYING: u32 = 8;
pub const PRESET_DOWNLOADING: u32 = 9;
pub const PRESET_TIGHTENING: u32 = 10;
pub const PRESET_COLORING: u32 = 11;
pub const PRESET_BLEACHING: u32 = 12;

pub const PLUGGED: Look = Look {
   dyed: 1.0,
   brass: true,
   card: 0.0,
   ..Look::QUIET
};

pub const EMPTY: Look = Look {
   laid: Some(0.0),
   ..Look::QUIET
};

pub const PARTLY: Look = Look {
   dyed: 0.62,
   card: 0.38,
   ..PLUGGED
};

pub const FADED: Look = Look {
   color: Some(Color::Faded),
   card: 0.46,
   ..PLUGGED
};

pub const DAMAGED: Look = Look {
   card: 0.31,
   lost: 3,
   ..PLUGGED
};

pub const REFUSED: Look = Look {
   card: 0.31,
   knot: true,
   ..PLUGGED
};

pub const UNPLUGGED: Look = Look {
   slack: 0.45,
   brass: true,
   unplugged: true,
   ..Look::QUIET
};

pub const FLYING: Look = Look {
   flying: true,
   ..PLUGGED
};

pub const DOWNLOADING: Look = Look {
   laid: Some(0.7),
   slack: 1.0,
   ..Look::QUIET
};

pub const TIGHTENING: Look = Look {
   slack: 1.0,
   work: Work::Tighten,
   ..Look::QUIET
};

pub const COLORING: Look = Look {
   work: Work::Color,
   ..Look::QUIET
};

pub const BLEACHING: Look = Look {
   brass: true,
   work: Work::Bleach,
   ..Look::QUIET
};

/// Resolves an installer screen preset id to `(Look, dyeable)`.
pub fn preset_look(preset: u32) -> Option<(Look, bool)> {
   let pair = match preset {
      PRESET_EMPTY => (EMPTY, false),
      PRESET_WITHOUT => (Look::QUIET, false),
      PRESET_PLUGGED => (PLUGGED, true),
      PRESET_PARTLY => (PARTLY, false),
      PRESET_FADED => (FADED, false),
      PRESET_DAMAGED => (DAMAGED, false),
      PRESET_REFUSED => (REFUSED, false),
      PRESET_UNPLUGGED => (UNPLUGGED, false),
      PRESET_FLYING => (FLYING, false),
      PRESET_DOWNLOADING => (DOWNLOADING, false),
      PRESET_TIGHTENING => (TIGHTENING, false),
      PRESET_COLORING => (COLORING, false),
      PRESET_BLEACHING => (BLEACHING, false),
      _ => return None,
   };
   Some(pair)
}

pub fn decode_color(code: i32) -> Option<Color> {
   match code {
      0 => Some(Color::Undyed),
      1 => Some(Color::Faded),
      10..=13 => Some(Color::Bright((code - 10) as usize)),
      _ => None,
   }
}

pub fn decode_work(code: u32) -> Work {
   match code {
      1 => Work::Tighten,
      2 => Work::Color,
      3 => Work::Bleach,
      _ => Work::None,
   }
}

/// Result bits returned by [`BirdController::advance`].
pub const STEP_MOVING: u32 = 1;
pub const STEP_PAINTED: u32 = 2;
pub const STEP_FLOWN: u32 = 4;

/// Result bits returned by [`BirdController::pointer_move`].
pub const PTR_PLUCKED: u32 = 1;
pub const PTR_OVER_BIRD: u32 = 2;

/// Full interactive controller around the installer's [`Motion`].
pub struct BirdController {
   pub motion:       Motion,
   pub look:         Look,
   pub dyeable:      bool,
   pointer:          Option<Point>,
   pub is_over_bird: bool,
   has_picture:      bool,
   rgba:             Vec<u8>,
   width:            u32,
   height:           u32,
}

impl BirdController {
   pub fn new(calm: bool) -> Self {
      let mut motion = Motion::new(calm);
      motion.resize(View {
         width:  STAGE_W,
         height: STAGE_H,
         dpr:    1.0,
      });
      Self {
         motion,
         look: EMPTY,
         dyeable: false,
         pointer: None,
         is_over_bird: false,
         has_picture: false,
         rgba: Vec::new(),
         width: 0,
         height: 0,
      }
   }

   pub fn set_calm(&mut self, calm: bool) {
      self.motion.calm = calm;
   }

   pub fn resize(&mut self, width: f64, height: f64, dpr: f64) {
      let width = if width.is_finite() {
         width.max(0.0)
      } else {
         STAGE_W
      };
      let height = if height.is_finite() {
         height.max(0.0)
      } else {
         STAGE_H
      };
      let dpr = if dpr.is_finite() {
         dpr.clamp(0.5, 4.0)
      } else {
         1.0
      };
      self.motion.resize(View { width, height, dpr });
   }

   /// The stage begins at `left`, `top` of the canvas and has this scale, so
   /// the bird can leave it. `thick` is the thickness of a cord on the stage.
   pub fn resize_stage(&mut self, size: [f64; 3], corner: [f64; 2], scale: f64, thick: f64) {
      let given = [
         size[0], size[1], size[2], corner[0], corner[1], scale, thick,
      ];
      if !given.iter().all(|number| number.is_finite()) || scale <= 0.0 {
         return;
      }
      let view = View {
         width:  size[0].max(0.0),
         height: size[1].max(0.0),
         dpr:    size[2].clamp(0.5, 4.0),
      };
      let scene = &mut self.motion.scene;
      scene.has_card = false;
      scene.thick = thick.clamp(0.5, 6.0);
      scene.resize_aside(view, Some((corner, scale)));
   }

   /// The eye now and how much larger the head is than on its pins, in units of
   /// the stage. What the bird wears is held by it.
   pub fn head(&self) -> [f64; 3] {
      let scene = &self.motion.scene;
      let [eye, beak] = [scene.bird.eye, scene.bird.beak];
      let [now, home] = [&scene.in_air, &scene.bird.pins];
      let size = (now[beak][0] - now[eye][0]) / (home[beak][0] - home[eye][0]);
      [now[eye][0], now[eye][1], size]
   }

   #[cfg(test)]
   pub fn motion_beak(&self) -> [f64; 2] {
      self.motion.scene.beak()
   }

   /// Sets the target look. When `instant` is true (or on the very first call),
   /// uses `Motion::show_first` like `Installer::show` in `window.rs`.
   pub fn show(&mut self, look: Look, dyeable: bool, instant: bool) {
      self.look = look;
      self.dyeable = dyeable;
      if instant || !self.has_picture {
         self.motion.show_first(look);
         self.has_picture = true;
      } else {
         self.motion.show(look);
      }
   }

   /// Starts stringing the bird from an empty board to full laid (and dyed if
   /// requested). If already laid or flown, resets to the empty board first so
   /// the chalk plan, pins and cord visibly lay out.
   pub fn start_laying(&mut self, dyed: bool, slack: f64) {
      let slack = if slack.is_finite() {
         slack.clamp(0.0, 1.0)
      } else {
         0.0
      };
      let is_empty = self.has_picture
         && self.motion.scene.laid <= 0.0
         && !self.motion.scene.flown
         && self.motion.scene.lift == 0.0;
      if !is_empty {
         self.show(EMPTY, false, true);
      }
      let target = if dyed {
         Look { slack, ..PLUGGED }
      } else {
         Look {
            slack,
            ..Look::QUIET
         }
      };
      self.show(target, dyed, false);
   }

   /// Sets the laid share from 0.0 to 1.0 (or keeps current share when NaN or
   /// negative), smoothly stringing forward or unwinding backward.
   pub fn set_share(&mut self, share: f64, slack: f64, dyed: f64) {
      let laid = if share.is_finite() && share >= 0.0 {
         Some(share.clamp(0.0, 1.0))
      } else {
         None
      };
      let slack = if slack.is_finite() {
         slack.clamp(0.0, 1.0)
      } else {
         0.0
      };
      let dyed = if dyed.is_finite() {
         dyed.clamp(0.0, 1.0)
      } else {
         0.0
      };
      let look = Look {
         laid,
         slack,
         dyed,
         color: None,
         brass: dyed > 0.0,
         card: (1.0 - dyed).clamp(0.0, 1.0),
         lost: 0,
         knot: false,
         unplugged: false,
         flying: false,
         work: Work::None,
      };
      let dyeable = laid.is_none_or(|v| v >= 1.0) && dyed >= 1.0 && slack == 0.0;
      self.show(look, dyeable, false);
   }

   /// Triggers takeoff and flight. Matches `Done::Started` in `screens/mod.rs`.
   pub fn fly(&mut self) {
      let look = Look {
         laid: Some(1.0),
         slack: 0.0,
         dyed: if self.look.dyed > 0.0 {
            self.look.dyed
         } else {
            1.0
         },
         brass: true,
         card: 0.0,
         knot: false,
         lost: 0,
         unplugged: false,
         flying: true,
         work: Work::None,
         ..self.look
      };
      self.show(look, false, false);
   }

   /// Returns from flight (or re-strings a fresh bird if already flown).
   pub fn land(&mut self) {
      self.show(PLUGGED, true, false);
   }

   /// Cycles to the next bright palette. Matches `Installer::dye_bird` when
   /// already dyed; if currently undyed or faded, dyes the bird with the newly
   /// chosen palette so the change is visible.
   pub fn next_dye(&mut self) -> usize {
      self.motion.take_next_palette();
      self.ensure_bright_dye();
      self.motion.scene.own
   }

   /// Selects an explicit bright palette `0..BRIGHT_PALETTES`.
   pub fn set_palette(&mut self, index: usize) -> usize {
      self.motion.scene.own = index % BRIGHT_PALETTES;
      self.ensure_bright_dye();
      self.motion.scene.own
   }

   fn ensure_bright_dye(&mut self) {
      let mut look = self.look;
      if look.color.is_some() {
         look.color = None;
      }
      if look.dyed <= 0.0 {
         look.dyed = 1.0;
         look.brass = true;
         look.card = 0.0;
         look.unplugged = false;
      }
      if !self.has_picture {
         self.show(look, true, true);
      } else {
         self.look = look;
         self.dyeable = !look.flying && look.lost == 0 && !look.knot && !look.unplugged;
         self.motion.show(look);
      }
   }

   /// Sets missing left-wing pins (0..=3). Pins pop out, bounce and leave
   /// hanging twisted loops and chalk rings; lowering the count returns them.
   pub fn set_lost_pins(&mut self, count: usize) {
      let lost = count.min(3);
      let look = Look {
         laid: Some(1.0),
         slack: 0.0,
         dyed: if self.look.dyed > 0.0 {
            self.look.dyed
         } else {
            1.0
         },
         brass: true,
         card: if lost > 0 { 0.31 } else { 0.0 },
         lost,
         knot: false,
         unplugged: false,
         flying: false,
         work: Work::None,
         color: self.look.color,
      };
      self.show(look, lost == 0 && look.color.is_none(), false);
   }

   /// Detaches or re-hooks the free cord from the card.
   pub fn set_unplugged(&mut self, unplugged: bool, slack: f64) {
      let slack = if slack.is_finite() {
         slack.clamp(0.0, 1.0)
      } else {
         0.45
      };
      let look = if unplugged {
         Look { slack, ..UNPLUGGED }
      } else {
         PLUGGED
      };
      self.show(look, !unplugged, false);
   }

   /// Ties or unties the tangled knot on the free cord.
   pub fn set_knot(&mut self, knot: bool) {
      let look = if knot { REFUSED } else { PLUGGED };
      self.show(look, !knot, false);
   }

   /// Mirrors hovering the installer's main card button (`point_at_card`).
   pub fn set_eager(&mut self, eager: bool) {
      self.pointer = None;
      self.motion.hover[CARD_BUTTON] = f64::from(eager);
      if eager && self.dyeable {
         self.motion.play_chord(3.0, 0.5, true);
      }
   }

   pub fn play_chord(&mut self, strength: f64, seconds: f64, from_tail: bool) {
      let strength = if strength.is_finite() {
         strength.clamp(0.1, 10.0)
      } else {
         3.0
      };
      let seconds = if seconds.is_finite() {
         seconds.clamp(0.05, 5.0)
      } else {
         0.8
      };
      self.motion.play_chord(strength, seconds, from_tail);
   }

   /// Moves pointer in CSS coordinates relative to the canvas.
   pub fn pointer_move(&mut self, x: f64, y: f64) -> u32 {
      if !x.is_finite() || !y.is_finite() {
         return 0;
      }
      let to = self.motion.scene.to_stage([x, y]);
      let from = self.pointer.replace(to);
      let plucked = from.is_some_and(|from| self.motion.pluck(from, to));
      self.is_over_bird = self.dyeable && self.motion.scene.is_over_bird(to);
      let mut flags = 0;
      if plucked {
         flags |= PTR_PLUCKED;
      }
      if self.is_over_bird {
         flags |= PTR_OVER_BIRD;
      }
      flags
   }

   /// Plucks directly in stage coordinates (`860 x 620`).
   pub fn pluck_stage(&mut self, x1: f64, y1: f64, x2: f64, y2: f64) -> bool {
      if ![x1, y1, x2, y2].iter().all(|v| v.is_finite()) {
         return false;
      }
      self.motion.pluck([x1, y1], [x2, y2])
   }

   /// Clears pointer tracking when cursor leaves canvas or touch lifts.
   pub fn pointer_leave(&mut self) {
      self.pointer = None;
      self.is_over_bird = false;
   }

   /// Handles a click/tap in CSS coordinates relative to the canvas.
   /// Matches `Installer::click_board` in `window.rs`.
   pub fn click(&mut self, x: f64, y: f64) -> bool {
      if !x.is_finite() || !y.is_finite() || !self.dyeable {
         return false;
      }
      let at = self.motion.scene.to_stage([x, y]);
      if !self.motion.scene.is_over_bird(at) {
         return false;
      }
      self.motion.take_next_palette();
      self.motion.show(self.look);
      true
   }

   /// Advances physics and repaints the RGBA buffer if any board layer is
   /// dirty. Matches `Installer::go_on` in `window.rs`.
   pub fn advance(&mut self, dt: f64) -> u32 {
      let dt = if dt.is_finite() && dt > 0.0 {
         dt.min(MAX_DT)
      } else {
         0.0
      };
      let moving = if self.has_picture && dt > 0.0 {
         self.motion.advance(dt)
      } else {
         false
      };
      let painted = self.paint_if_dirty();
      let mut flags = 0;
      if moving {
         flags |= STEP_MOVING;
      }
      if painted {
         flags |= STEP_PAINTED;
      }
      if self.motion.scene.flown {
         flags |= STEP_FLOWN;
      }
      flags
   }

   /// Repaints the board only if any board layer is dirty, converting BGRA to
   /// RGBA in place for HTML `<canvas>` `ImageData`.
   pub fn paint_if_dirty(&mut self) -> bool {
      let scene = &mut self.motion.scene;
      let board_dirty = scene.dirty & (BOARD | SHADES | CORDS | LIVE) != 0;
      scene.dirty &= !(MAIN | LABEL);
      if !board_dirty {
         return false;
      }
      // A page that gives the bird a stage has a ground of its own.
      let mut image = if scene.aside.is_some() {
         scene.paint_bird()
      } else {
         scene.paint_board()
      };
      // Installer stores BGRA for native GPUI windows; Canvas 2D wants RGBA.
      for pixel in image.pixels.as_chunks_mut::<4>().0 {
         pixel.swap(0, 2);
      }
      self.width = image.width;
      self.height = image.height;
      self.rgba = image.pixels;
      true
   }

   pub fn rgba(&self) -> &[u8] {
      &self.rgba
   }

   pub fn width(&self) -> u32 {
      self.width
   }

   pub fn height(&self) -> u32 {
      self.height
   }

   pub fn laid_share(&self) -> f64 {
      self.motion.scene.laid / self.motion.scene.count()
   }

   pub fn dyed_share(&self) -> f64 {
      self.motion.scene.dyed / self.motion.scene.count()
   }

   pub fn palette(&self) -> usize {
      self.motion.scene.own
   }

   pub fn away_pins(&self) -> usize {
      self
         .motion
         .scene
         .loose
         .iter()
         .filter(|pin| LoosePin::is_away(pin))
         .count()
   }

   pub fn lift(&self) -> f64 {
      self.motion.scene.lift
   }

   pub fn is_over_bird(&self) -> bool {
      self.is_over_bird
   }

   pub fn is_flown(&self) -> bool {
      self.motion.scene.flown
   }

   pub fn is_calm(&self) -> bool {
      self.motion.calm
   }
}
