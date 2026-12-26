//! Snow in front of the wallpaper. Every flake is a layer that Core Animation
//! moves outside of Discord's process, so there is nothing to do here for a
//! frame.

use std::{
   ffi::{
      CStr,
      c_char,
      c_void,
   },
   ptr,
};

use super::objc::{
   AutoreleasePool,
   CGPoint,
   CGRect,
   CGSize,
   Id,
   cls,
   msg_send_rect,
   sel,
};
use crate::snow::{
   COLOR,
   Fall,
   KINDS,
   Kind,
   snowfall,
};

/// Pixels of a point in the picture of a flake.
const PICTURE_SCALE: f32 = 2.0;
const PREMULTIPLIED_LAST: u32 = 1;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
   fn CFStringCreateWithCString(
      allocator: *const c_void,
      text: *const c_char,
      encoding: u32,
   ) -> *mut c_void;
   fn CFPreferencesGetAppBooleanValue(
      key: *const c_void,
      app: *const c_void,
      is_there: *mut u8,
   ) -> u8;
   fn CFRelease(object: *mut c_void);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
   fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
   fn CGColorSpaceRelease(space: *mut c_void);
   fn CGBitmapContextCreate(
      data: *mut c_void,
      width: usize,
      height: usize,
      bits_per_component: usize,
      bytes_per_row: usize,
      space: *mut c_void,
      info: u32,
   ) -> *mut c_void;
   fn CGBitmapContextCreateImage(context: *mut c_void) -> *mut c_void;
   fn CGContextRelease(context: *mut c_void);
   fn CGImageRelease(image: *mut c_void);
}

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
   fn CACurrentMediaTime() -> f64;
}

/// "Reduce motion" in the system's settings, from any thread.
pub(crate) fn prefers_less_motion() -> bool {
   const UTF_8: u32 = 0x0800_0100;
   let mut is_there = 0;
   // SAFETY: both strings are NUL-terminated and released once, and
   // CFPreferences has no thread of its own.
   unsafe {
      let key = CFStringCreateWithCString(ptr::null(), c"reduceMotion".as_ptr(), UTF_8);
      let app =
         CFStringCreateWithCString(ptr::null(), c"com.apple.universalaccess".as_ptr(), UTF_8);
      if key.is_null() || app.is_null() {
         if !key.is_null() {
            CFRelease(key);
         }
         if !app.is_null() {
            CFRelease(app);
         }
         return false;
      }
      let is_on = CFPreferencesGetAppBooleanValue(key, app, &mut is_there);
      CFRelease(key);
      CFRelease(app);
      is_there != 0 && is_on != 0
   }
}

/// Whether Discord is currently the active foreground application. Must run on
/// AppKit's main thread.
pub(crate) fn is_discord_in_front() -> bool {
   // SAFETY: `NSApplication.sharedApplication` and `isActive` are standard
   // main-thread AppKit queries that tolerate nil receivers safely.
   unsafe {
      let app_cls = cls(c"NSApplication");
      if app_cls.is_null() {
         return true;
      }
      let app: Id = msg_send!(app_cls, sel(c"sharedApplication") => Id);
      if app.is_null() {
         return true;
      }
      let in_front: i8 = msg_send!(app, sel(c"isActive") => i8);
      in_front != 0
   }
}

/// Makes the snow in front of `wallpaper` fit its `size`, or takes it away. It
/// stands still while another program is in front.
///
/// # Safety
/// Main thread only, inside an autorelease pool; `wallpaper` is a live layer.
pub(super) unsafe fn sync(wallpaper: Id, size: CGSize, is_wanted: bool) {
   // SAFETY: Core Animation on the main thread, every object is checked for
   // null before it is used. Drain temporary Core Animation objects inside each
   // sync so repeated resizes never retain old flake layers or CGImages in the
   // caller's autorelease pool.
   unsafe {
      let _pool = AutoreleasePool::new();
      let mut snow = find(wallpaper);
      let valid_size =
         size.width > 0.0 && size.height > 0.0 && size.width.is_finite() && size.height.is_finite();
      if !is_wanted || !valid_size {
         if !snow.is_null() {
            let transaction = cls(c"CATransaction");
            msg_send!(transaction, sel(c"begin") => ());
            msg_send!(transaction, sel(c"setDisableActions:"); (1i8, i8) => ());
            msg_send!(snow, sel(c"setSublayers:"); (ptr::null_mut(), Id) => ());
            msg_send!(snow, sel(c"removeFromSuperlayer") => ());
            msg_send!(transaction, sel(c"commit") => ());
         }
         return;
      }
      let transaction = cls(c"CATransaction");
      msg_send!(transaction, sel(c"begin") => ());
      msg_send!(transaction, sel(c"setDisableActions:"); (1i8, i8) => ());
      if snow.is_null() {
         snow = new_layer();
         if !snow.is_null() {
            msg_send!(wallpaper, sel(c"addSublayer:"); (snow, Id) => ());
         }
      }
      if !snow.is_null() {
         let now = msg_send_rect(snow, sel(c"bounds")).size;
         if now.width != size.width || now.height != size.height {
            fill(snow, size);
         }
         let app: Id = msg_send!(cls(c"NSApplication"), sel(c"sharedApplication") => Id);
         let in_front: i8 = msg_send!(app, sel(c"isActive") => i8);
         let_fall(snow, in_front != 0);
      }
      msg_send!(transaction, sel(c"commit") => ());
   }
}

/// # Safety
/// Needs an autorelease pool.
unsafe fn string(text: &CStr) -> Id {
   // SAFETY: a class method with a NUL-terminated string.
   unsafe {
      msg_send!(
         cls(c"NSString"),
         sel(c"stringWithUTF8String:");
         (text.as_ptr(), *const c_char)
         => Id
      )
   }
}

/// Our layer in front of `wallpaper`, or null.
unsafe fn find(wallpaper: Id) -> Id {
   // SAFETY: the caller's promise about `wallpaper`; its layers live as long as
   // it does.
   unsafe {
      let layers: Id = msg_send!(wallpaper, sel(c"sublayers") => Id);
      if layers.is_null() {
         return ptr::null_mut();
      }
      // The wallpaper has no other layer.
      msg_send!(layers, sel(c"firstObject") => Id)
   }
}

/// A layer that lies with its lower left corner at the one of its parent.
unsafe fn new_layer() -> Id {
   // SAFETY: a class method, the layer is autoreleased. A message to null does
   // nothing.
   unsafe {
      let layer: Id = msg_send!(cls(c"CALayer"), sel(c"layer") => Id);
      msg_send!(layer, sel(c"setMasksToBounds:"); (1i8, i8) => ());
      msg_send!(layer, sel(c"setAnchorPoint:"); (CGPoint::default(), CGPoint) => ());
      layer
   }
}

/// Fills a window of `size` with new flakes, as if it had been snowing before.
unsafe fn fill(snow: Id, size: CGSize) {
   let bounds = CGRect {
      origin: CGPoint::default(),
      size,
   };
   // SAFETY: `snow` is our live layer; the array and the new layers live until
   // the pool of the caller goes, and a flake keeps the picture it gets.
   unsafe {
      msg_send!(snow, sel(c"setBounds:"); (bounds, CGRect) => ());
      let flakes: Id = msg_send!(cls(c"NSMutableArray"), sel(c"array") => Id);
      let pictures = KINDS.each_ref().map(picture_of);
      for fall in snowfall(size.width as f32, size.height as f32) {
         let flake = new_flake(&fall, pictures[fall.kind], size.height as f32);
         if !flake.is_null() {
            msg_send!(flakes, sel(c"addObject:"); (flake, Id) => ());
         }
      }
      msg_send!(snow, sel(c"setSublayers:"); (flakes, Id) => ());
      for picture in pictures {
         CGImageRelease(picture);
      }
   }
}

unsafe fn new_flake(fall: &Fall, picture: *mut c_void, height: f32) -> Id {
   let side = f64::from(fall.radius) * 2.0;
   let bounds = CGRect {
      origin: CGPoint::default(),
      size:   CGSize {
         width:  side,
         height: side,
      },
   };
   let from = fall.from(0);
   let top = height + fall.radius;
   // SAFETY: a new layer, autoreleased, that no other thread knows.
   unsafe {
      let flake: Id = msg_send!(cls(c"CALayer"), sel(c"layer") => Id);
      if flake.is_null() {
         return flake;
      }
      msg_send!(flake, sel(c"setBounds:"); (bounds, CGRect) => ());
      msg_send!(flake, sel(c"setContents:"); (picture, Id) => ());
      msg_send!(flake, sel(c"setOpacity:"); (fall.alpha, f32) => ());
      let moves = [
         (c"fall", Move {
            path:   c"position.y",
            from:   top,
            to:     top - fall.way,
            time:   fall.time,
            behind: fall.start,
            swings: false,
         }),
         (c"wind", Move {
            path: c"position.x",
            from,
            to: from + fall.lean,
            time: fall.time,
            behind: fall.start,
            swings: false,
         }),
         (c"swing", Move {
            path:   c"position.x",
            from:   -fall.swing,
            to:     fall.swing,
            time:   fall.turn_time,
            behind: fall.turn,
            swings: true,
         }),
         (c"spin", Move {
            path:   c"transform.rotation.z",
            from:   0.0,
            to:     std::f32::consts::TAU * fall.spin.signum(),
            time:   1.0 / fall.spin.abs(),
            behind: fall.turn,
            swings: false,
         }),
      ];
      let moves = moves
         .into_iter()
         .filter(|(_, motion)| motion.time.is_finite());
      for (name, motion) in moves {
         let animation = motion.animation();
         msg_send!(
            flake,
            sel(c"addAnimation:forKey:");
            (animation, Id),
            (string(name), Id)
            => ()
         );
      }
      flake
   }
}

/// Something that goes on for ever.
struct Move {
   path:   &'static CStr,
   from:   f32,
   to:     f32,
   time:   f32,
   /// The part of `time` that is over in the beginning.
   behind: f32,
   /// Goes there and back, on top of the other moves.
   swings: bool,
}

impl Move {
   unsafe fn animation(&self) -> Id {
      // SAFETY: new objects, autoreleased.
      unsafe {
         let number =
            |value: f32| msg_send!(cls(c"NSNumber"), sel(c"numberWithFloat:"); (value, f32) => Id);
         let animation: Id = msg_send!(
            cls(c"CABasicAnimation"),
            sel(c"animationWithKeyPath:");
            (string(self.path), Id)
            => Id
         );
         // There and back are two times the duration.
         let duration = f64::from(self.time) / if self.swings { 2.0 } else { 1.0 };
         let offset = f64::from(self.time * self.behind);
         msg_send!(animation, sel(c"setFromValue:"); (number(self.from), Id) => ());
         msg_send!(animation, sel(c"setToValue:"); (number(self.to), Id) => ());
         msg_send!(animation, sel(c"setDuration:"); (duration, f64) => ());
         msg_send!(animation, sel(c"setTimeOffset:"); (offset, f64) => ());
         msg_send!(animation, sel(c"setRepeatCount:"); (f32::INFINITY, f32) => ());
         // A layer that is in no window for a moment loses all others.
         msg_send!(animation, sel(c"setRemovedOnCompletion:"); (0i8, i8) => ());
         if self.swings {
            let soft: Id = msg_send!(
               cls(c"CAMediaTimingFunction"),
               sel(c"functionWithName:");
               (string(c"easeInEaseOut"), Id)
               => Id
            );
            msg_send!(animation, sel(c"setTimingFunction:"); (soft, Id) => ());
            msg_send!(animation, sel(c"setAutoreverses:"); (1i8, i8) => ());
            msg_send!(animation, sel(c"setAdditive:"); (1i8, i8) => ());
         }
         animation
      }
   }
}

/// A `CGImage` of the largest flake, the caller releases it.
fn picture_of(kind: &Kind) -> *mut c_void {
   let radius = kind.radius[1] * PICTURE_SCALE;
   let side = (radius * 2.0).ceil() as usize;
   let middle = side as f32 / 2.0;
   let mut pixels = Vec::with_capacity(side * side * 4);
   for y in 0..side {
      for x in 0..side {
         let from_middle = |at: usize| (at as f32 + 0.5 - middle) / middle;
         let there = kind.cover(from_middle(x), from_middle(y), 1.0 / middle);
         pixels.extend(COLOR.map(|part| (f32::from(part) * there).round() as u8));
         pixels.push((there * 255.0).round() as u8);
      }
   }
   image_of(&mut pixels, side)
}

/// A `CGImage` of premultiplied RGBA `pixels`, the caller releases it.
fn image_of(pixels: &mut [u8], width: usize) -> *mut c_void {
   let row = width * 4;
   // SAFETY: `pixels` has that many rows of `row` bytes and outlives the
   // context, the image has a copy of them. Every call accepts null.
   unsafe {
      let space = CGColorSpaceCreateDeviceRGB();
      let context = CGBitmapContextCreate(
         pixels.as_mut_ptr().cast(),
         width,
         pixels.len() / row,
         8,
         row,
         space,
         PREMULTIPLIED_LAST,
      );
      let picture = if context.is_null() {
         ptr::null_mut()
      } else {
         CGBitmapContextCreateImage(context)
      };
      CGContextRelease(context);
      CGColorSpaceRelease(space);
      picture
   }
}

/// Stops the flakes in the air, or lets them go on from there.
unsafe fn let_fall(snow: Id, falls: bool) {
   // SAFETY: `snow` is our live layer.
   unsafe {
      let speed: f32 = msg_send!(snow, sel(c"speed") => f32);
      if (speed != 0.0) == falls {
         return;
      }
      let time = || {
         msg_send!(
            snow,
            sel(c"convertTime:fromLayer:");
            (CACurrentMediaTime(), f64),
            (ptr::null_mut(), Id)
            => f64
         )
      };
      if falls {
         let stopped_at: f64 = msg_send!(snow, sel(c"timeOffset") => f64);
         msg_send!(snow, sel(c"setSpeed:"); (1.0f32, f32) => ());
         msg_send!(snow, sel(c"setTimeOffset:"); (0.0f64, f64) => ());
         msg_send!(snow, sel(c"setBeginTime:"); (0.0f64, f64) => ());
         let pause = time() - stopped_at;
         msg_send!(snow, sel(c"setBeginTime:"); (pause, f64) => ());
      } else {
         let now = time();
         msg_send!(snow, sel(c"setSpeed:"); (0.0f32, f32) => ());
         msg_send!(snow, sel(c"setTimeOffset:"); (now, f64) => ());
      }
   }
}

#[cfg(test)]
#[path = "snow_tests.rs"]
mod tests;
