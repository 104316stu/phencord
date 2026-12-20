//! macOS AppKit borderless click-through child `NSWindow` backend for `oneko`.
//!
//! Runs strictly on the main run loop via a 100ms `NSTimer` only while enabled:
//! zero background threads and zero idle CPU when disabled.

use std::{
   ffi::c_void,
   panic::{
      self,
      AssertUnwindSafe,
   },
   ptr,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU64,
         AtomicUsize,
         Ordering,
      },
   },
};

use super::{
   DEFAULT_SPEED,
   OnekoConfig,
   fsm::{
      OnekoState,
      SPRITE_SIZE,
      TICK_INTERVAL_MS,
   },
   sprites::{
      FRAME_BYTES,
      SPRITE_DIM,
      SpriteId,
      render_frame,
   },
};
use crate::{
   macos::objc::{
      _dispatch_main_q,
      AutoreleasePool,
      CGPoint,
      CGRect,
      CGSize,
      Id,
      OwnedId,
      Sel,
      cls,
      msg_send,
      msg_send_rect,
      sel,
   },
   toast::{
      macos_objc::{
         class_addMethod,
         dispatch_async_f,
         objc_allocateClassPair,
         objc_registerClassPair,
      },
      macos_window::is_window_in_app,
   },
};

const NS_WINDOW_STYLE_BORDERLESS: usize = 0;
const NS_WINDOW_ABOVE: isize = 1;
const CG_BITMAP_INFO_RGBA_PREMUL: u32 = (4 << 12) | 1;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
   fn CGColorSpaceCreateDeviceRGB() -> Id;
   fn CGColorSpaceRelease(space: Id);
   fn CGBitmapContextCreate(
      data: *mut c_void,
      width: usize,
      height: usize,
      bits_per_component: usize,
      bytes_per_row: usize,
      space: Id,
      bitmap_info: u32,
   ) -> Id;
   fn CGBitmapContextGetData(ctx: Id) -> *mut u8;
   fn CGBitmapContextCreateImage(ctx: Id) -> Id;
   fn CGContextRelease(ctx: Id);
   fn CGImageRelease(image: Id);
   #[cfg(test)]
   fn CGImageGetWidth(image: Id) -> usize;
   #[cfg(test)]
   fn CGImageGetHeight(image: Id) -> usize;
}

struct OwnedColorSpace(Id);

impl Drop for OwnedColorSpace {
   fn drop(&mut self) {
      if !self.0.is_null() {
         // SAFETY: Paired with `CGColorSpaceCreateDeviceRGB`.
         unsafe { CGColorSpaceRelease(self.0) };
      }
   }
}

struct OwnedBitmapContext(Id);

impl Drop for OwnedBitmapContext {
   fn drop(&mut self) {
      if !self.0.is_null() {
         // SAFETY: Paired with `CGBitmapContextCreate`.
         unsafe { CGContextRelease(self.0) };
      }
   }
}

struct OwnedCgImage(Id);

impl OwnedCgImage {
   fn get(&self) -> Id {
      self.0
   }
}

impl Drop for OwnedCgImage {
   fn drop(&mut self) {
      if !self.0.is_null() {
         // SAFETY: Paired with `CGBitmapContextCreateImage`.
         unsafe { CGImageRelease(self.0) };
      }
   }
}

struct OnekoRuntime {
   enabled:     bool,
   speed:       f32,
   fsm:         Option<OnekoState>,
   last_sprite: Option<SpriteId>,
}

impl OnekoRuntime {
   const fn new() -> Self {
      Self {
         enabled:     false,
         speed:       DEFAULT_SPEED,
         fsm:         None,
         last_sprite: None,
      }
   }
}

static RUNTIME: Mutex<OnekoRuntime> = Mutex::new(OnekoRuntime::new());
static ACTIVE: AtomicBool = AtomicBool::new(false);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static ONEKO_WIN: AtomicUsize = AtomicUsize::new(0);
static ONEKO_LAYER: AtomicUsize = AtomicUsize::new(0);
static ONEKO_HOST: AtomicUsize = AtomicUsize::new(0);
static ONEKO_TIMER: AtomicUsize = AtomicUsize::new(0);
static ONEKO_VISIBLE: AtomicBool = AtomicBool::new(false);
static TIMER_TARGET: OnceLock<usize> = OnceLock::new();

fn build_sprite_cgimage(sprite: SpriteId) -> Option<OwnedCgImage> {
   // SAFETY: Creates a temporary 32x32 RGB color space + bitmap context,
   // copies rendered pixels inside its bounds, and wraps every CoreGraphics
   // handle in an RAII drop guard.
   unsafe {
      let space = OwnedColorSpace(CGColorSpaceCreateDeviceRGB());
      if space.0.is_null() {
         return None;
      }
      let ctx = OwnedBitmapContext(CGBitmapContextCreate(
         ptr::null_mut(),
         SPRITE_DIM,
         SPRITE_DIM,
         8,
         SPRITE_DIM * 4,
         space.0,
         CG_BITMAP_INFO_RGBA_PREMUL,
      ));
      if ctx.0.is_null() {
         return None;
      }
      let data = CGBitmapContextGetData(ctx.0);
      if data.is_null() {
         return None;
      }
      let mut pixels = [0u8; FRAME_BYTES];
      render_frame(sprite, &mut pixels, false);
      ptr::copy_nonoverlapping(pixels.as_ptr(), data, FRAME_BYTES);
      let img = OwnedCgImage(CGBitmapContextCreateImage(ctx.0));
      (!img.0.is_null()).then_some(img)
   }
}

unsafe fn timer_target() -> Id {
   let raw = *TIMER_TARGET.get_or_init(|| {
      // SAFETY: Registers `PhencordOnekoAnimTarget : NSObject` once on the main
      // thread and retains a single permanent singleton instance.
      unsafe {
         let mut target_cls = cls(c"PhencordOnekoAnimTarget");
         if target_cls.is_null() {
            let super_cls = cls(c"NSObject");
            if super_cls.is_null() {
               return 0;
            }
            let pair = objc_allocateClassPair(super_cls, c"PhencordOnekoAnimTarget".as_ptr(), 0);
            if pair.is_null() {
               return 0;
            }
            let _ = class_addMethod(
               pair,
               sel(c"tick:"),
               on_timer_tick as *const c_void,
               c"v@:@".as_ptr(),
            );
            objc_registerClassPair(pair);
            target_cls = pair;
         }
         let alloc: Id = msg_send!(target_cls, sel(c"alloc") => Id);
         if alloc.is_null() {
            return 0;
         }
         msg_send!(alloc, sel(c"init") => Id) as usize
      }
   });
   raw as Id
}

unsafe fn stop_timer() {
   let raw = ONEKO_TIMER.swap(0, Ordering::AcqRel) as Id;
   if !raw.is_null() {
      // SAFETY: Main thread; invalidates and releases our +1 retained
      // `NSTimer`.
      unsafe {
         msg_send!(raw, sel(c"invalidate") => ());
         msg_send!(raw, sel(c"release") => ());
      }
   }
}

unsafe fn ensure_timer() {
   if ONEKO_TIMER.load(Ordering::Acquire) != 0 {
      return;
   }
   // SAFETY: Main thread; schedules a repeating 100ms `NSTimer` targeting our
   // singleton `PhencordOnekoAnimTarget`.
   unsafe {
      let target = timer_target();
      if target.is_null() {
         return;
      }
      let interval = TICK_INTERVAL_MS as f64 / 1000.0;
      let timer: Id = msg_send!(
         cls(c"NSTimer"),
         sel(c"scheduledTimerWithTimeInterval:target:selector:userInfo:repeats:");
         (interval, f64),
         (target, Id),
         (sel(c"tick:"), Sel),
         (ptr::null_mut(), Id),
         (1i8, i8)
         => Id
      );
      if !timer.is_null() {
         let retained: Id = msg_send!(timer, sel(c"retain") => Id);
         ONEKO_TIMER.store(retained as usize, Ordering::Release);
      }
   }
}

unsafe fn valid_host_rect(w: Id, own_win: Id) -> Option<CGRect> {
   if w.is_null() || w == own_win {
      return None;
   }
   // SAFETY: Main thread query of a live `NSWindow` candidate; titled check
   // `(style & 1) != 0` skips borderless overlay and toast windows.
   unsafe {
      let visible: i8 = msg_send!(w, sel(c"isVisible") => i8);
      let minimized: i8 = msg_send!(w, sel(c"isMiniaturized") => i8);
      let style: usize = msg_send!(w, sel(c"styleMask") => usize);
      if visible != 0 && minimized == 0 && (style & 1) != 0 {
         let rect = msg_send_rect(w, sel(c"frame"));
         if rect.size.width >= f64::from(SPRITE_SIZE)
            && rect.size.height >= f64::from(SPRITE_SIZE)
            && rect.size.width.is_finite()
            && rect.size.height.is_finite()
         {
            return Some(rect);
         }
      }
   }
   None
}

unsafe fn find_host_window(app: Id) -> Option<(Id, CGRect)> {
   let own_win = ONEKO_WIN.load(Ordering::Acquire) as Id;
   // SAFETY: Main thread query of `NSApplication` key/main/all windows.
   unsafe {
      let app_hidden: i8 = msg_send!(app, sel(c"isHidden") => i8);
      if app_hidden != 0 {
         return None;
      }
      for sel_name in [c"keyWindow", c"mainWindow"] {
         let candidate: Id = msg_send!(app, sel(sel_name) => Id);
         if let Some(rect) = valid_host_rect(candidate, own_win) {
            return Some((candidate, rect));
         }
      }
      let windows: Id = msg_send!(app, sel(c"windows") => Id);
      if windows.is_null() {
         return None;
      }
      let count: usize = msg_send!(windows, sel(c"count") => usize);
      for i in 0..count {
         let w: Id = msg_send!(windows, sel(c"objectAtIndex:"); (i, usize) => Id);
         if let Some(rect) = valid_host_rect(w, own_win) {
            return Some((w, rect));
         }
      }
   }
   None
}

unsafe fn teardown_on_main(app: Id) {
   // SAFETY: Main thread teardown balancing every +1 retained window, layer,
   // host, and timer reference; verifies `NSApp.windows` membership before
   // removing the child window.
   unsafe {
      stop_timer();
      ONEKO_VISIBLE.store(false, Ordering::Release);
      let win = ONEKO_WIN.swap(0, Ordering::AcqRel) as Id;
      let layer = ONEKO_LAYER.swap(0, Ordering::AcqRel) as Id;
      let host = ONEKO_HOST.swap(0, Ordering::AcqRel) as Id;
      if !win.is_null() {
         let win_guard = OwnedId(win);
         if !host.is_null() && !app.is_null() && is_window_in_app(app, host) {
            msg_send!(host, sel(c"removeChildWindow:"); (win_guard.get(), Id) => ());
         }
         msg_send!(win_guard.get(), sel(c"orderOut:"); (ptr::null_mut(), Id) => ());
         msg_send!(win_guard.get(), sel(c"close") => ());
         drop(win_guard);
      }
      if !layer.is_null() {
         drop(OwnedId(layer));
      }
      if !host.is_null() {
         drop(OwnedId(host));
      }
   }
}

unsafe fn ensure_overlay_window(app: Id, host_win: Id, origin: CGPoint) -> Option<(Id, Id)> {
   let existing_win = ONEKO_WIN.load(Ordering::Acquire) as Id;
   let existing_layer = ONEKO_LAYER.load(Ordering::Acquire) as Id;
   // SAFETY: Main thread AppKit window creation & host attachment; +1 refs are
   // stored in `ONEKO_*` atomics and balanced in `teardown_on_main`.
   unsafe {
      if !existing_win.is_null() && !existing_layer.is_null() {
         let cur_host = ONEKO_HOST.load(Ordering::Acquire) as Id;
         if cur_host != host_win {
            if !cur_host.is_null() && is_window_in_app(app, cur_host) {
               msg_send!(cur_host, sel(c"removeChildWindow:"); (existing_win, Id) => ());
            }
            if !cur_host.is_null() {
               drop(OwnedId(cur_host));
            }
            let retained_host: Id = msg_send!(host_win, sel(c"retain") => Id);
            msg_send!(host_win, sel(c"addChildWindow:ordered:"); (existing_win, Id), (NS_WINDOW_ABOVE, isize) => ());
            ONEKO_HOST.store(retained_host as usize, Ordering::Release);
         }
         return Some((existing_win, existing_layer));
      }

      let win_cls = cls(c"NSWindow");
      let view_cls = cls(c"NSView");
      let layer_cls = cls(c"CALayer");
      let color_cls = cls(c"NSColor");
      if win_cls.is_null() || view_cls.is_null() || layer_cls.is_null() || color_cls.is_null() {
         return None;
      }
      let size = f64::from(SPRITE_SIZE);
      let frame = CGRect {
         origin,
         size: CGSize {
            width:  size,
            height: size,
         },
      };
      let win_alloc: Id = msg_send!(win_cls, sel(c"alloc") => Id);
      let win = OwnedId(msg_send!(
         win_alloc,
         sel(c"initWithContentRect:styleMask:backing:defer:");
         (frame, CGRect),
         (NS_WINDOW_STYLE_BORDERLESS, usize),
         (2usize, usize),
         (0i8, i8)
         => Id
      ));
      if win.is_null() {
         return None;
      }
      msg_send!(win.get(), sel(c"setReleasedWhenClosed:"); (0i8, i8) => ());
      msg_send!(win.get(), sel(c"setOpaque:"); (0i8, i8) => ());
      msg_send!(win.get(), sel(c"setHasShadow:"); (0i8, i8) => ());
      msg_send!(win.get(), sel(c"setIgnoresMouseEvents:"); (1i8, i8) => ());
      let clear: Id = msg_send!(color_cls, sel(c"clearColor") => Id);
      msg_send!(win.get(), sel(c"setBackgroundColor:"); (clear, Id) => ());

      let view_alloc: Id = msg_send!(view_cls, sel(c"alloc") => Id);
      let local_frame = CGRect {
         origin: CGPoint { x: 0.0, y: 0.0 },
         size:   CGSize {
            width:  size,
            height: size,
         },
      };
      let view =
         OwnedId(msg_send!(view_alloc, sel(c"initWithFrame:"); (local_frame, CGRect) => Id));
      if view.is_null() {
         msg_send!(win.get(), sel(c"close") => ());
         return None;
      }
      let layer: Id = msg_send!(layer_cls, sel(c"layer") => Id);
      if layer.is_null() {
         msg_send!(win.get(), sel(c"close") => ());
         return None;
      }
      let nearest: Id = msg_send!(
         cls(c"NSString"),
         sel(c"stringWithUTF8String:");
         (c"nearest".as_ptr(), *const std::ffi::c_char)
         => Id
      );
      if !nearest.is_null() {
         msg_send!(layer, sel(c"setMagnificationFilter:"); (nearest, Id) => ());
      }
      msg_send!(view.get(), sel(c"setLayer:"); (layer, Id) => ());
      msg_send!(view.get(), sel(c"setWantsLayer:"); (1i8, i8) => ());
      msg_send!(win.get(), sel(c"setContentView:"); (view.get(), Id) => ());
      drop(view);

      let retained_layer: Id = msg_send!(layer, sel(c"retain") => Id);
      let retained_host: Id = msg_send!(host_win, sel(c"retain") => Id);
      msg_send!(host_win, sel(c"addChildWindow:ordered:"); (win.get(), Id), (NS_WINDOW_ABOVE, isize) => ());

      let win_raw = win.into_raw();
      ONEKO_WIN.store(win_raw as usize, Ordering::Release);
      ONEKO_LAYER.store(retained_layer as usize, Ordering::Release);
      ONEKO_HOST.store(retained_host as usize, Ordering::Release);
      Some((win_raw, retained_layer))
   }
}

unsafe fn step_on_main(app: Id) {
   // SAFETY: Main thread tick updating cursor target, sprite frame, and child
   // window origin.
   unsafe {
      let Some((host_win, host_rect)) = find_host_window(app) else {
         let win = ONEKO_WIN.load(Ordering::Acquire) as Id;
         if !win.is_null() && ONEKO_VISIBLE.swap(false, Ordering::AcqRel) {
            msg_send!(win, sel(c"orderOut:"); (ptr::null_mut(), Id) => ());
         }
         return;
      };
      let mouse: CGPoint = msg_send!(cls(c"NSEvent"), sel(c"mouseLocation") => CGPoint);
      let local_mx = (mouse.x - host_rect.origin.x) as f32;
      let local_my = (host_rect.origin.y + host_rect.size.height - mouse.y) as f32;
      let bw = host_rect.size.width as f32;
      let bh = host_rect.size.height as f32;

      let (x, y, sprite, need_image) = {
         let mut g = RUNTIME.lock().unwrap_or_else(PoisonError::into_inner);
         if !g.enabled {
            return;
         }
         let speed = g.speed;
         let (x, y, sprite) = {
            let fsm = g.fsm.get_or_insert_with(|| {
               let start_x = (bw - SPRITE_SIZE).max(0.0) * 0.5;
               let start_y = (bh - SPRITE_SIZE).max(0.0) * 0.5;
               OnekoState::new(start_x, start_y, bw, bh)
            });
            fsm.set_bounds(bw, bh);
            fsm.set_cursor(local_mx, local_my);
            let sprite = fsm.tick(speed);
            (fsm.x, fsm.y, sprite)
         };
         let need_image = g.last_sprite != Some(sprite);
         (x, y, sprite, need_image)
      };

      let origin = CGPoint {
         x: host_rect.origin.x + f64::from(x),
         y: host_rect.origin.y + host_rect.size.height - f64::from(y) - f64::from(SPRITE_SIZE),
      };
      let Some((win, layer)) = ensure_overlay_window(app, host_win, origin) else {
         return;
      };
      if need_image {
         if let Some(img) = build_sprite_cgimage(sprite) {
            msg_send!(layer, sel(c"setContents:"); (img.get(), Id) => ());
            let mut g = RUNTIME.lock().unwrap_or_else(PoisonError::into_inner);
            if g.enabled {
               g.last_sprite = Some(sprite);
            }
         }
      }
      msg_send!(win, sel(c"setFrameOrigin:"); (origin, CGPoint) => ());
      if !ONEKO_VISIBLE.swap(true, Ordering::AcqRel) {
         msg_send!(win, sel(c"orderFront:"); (ptr::null_mut(), Id) => ());
      }
   }
}

extern "C" fn on_timer_tick(_this: Id, _cmd: Sel, _timer: Id) {
   let _ = panic::catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: Main thread timer callback wrapped in an autorelease pool.
      unsafe {
         let _pool = AutoreleasePool::new();
         let app: Id = msg_send!(cls(c"NSApplication"), sel(c"sharedApplication") => Id);
         if !ACTIVE.load(Ordering::Acquire) {
            teardown_on_main(app);
            return;
         }
         if !app.is_null() {
            step_on_main(app);
         }
      }
   }));
}

extern "C" fn apply_on_main(raw_gen: *mut c_void) {
   let _ = panic::catch_unwind(AssertUnwindSafe(|| {
      let req_gen = raw_gen as usize as u64;
      if GENERATION.load(Ordering::Acquire) != req_gen {
         return;
      }
      let enabled = RUNTIME
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .enabled;
      // SAFETY: Main thread apply/teardown wrapped in an autorelease pool.
      unsafe {
         let _pool = AutoreleasePool::new();
         let app: Id = msg_send!(cls(c"NSApplication"), sel(c"sharedApplication") => Id);
         if !enabled {
            teardown_on_main(app);
            return;
         }
         if !app.is_null() {
            step_on_main(app);
         }
         ensure_timer();
      }
   }));
}

pub(super) fn set_config(cfg: OnekoConfig) {
   let gen = {
      let mut g = RUNTIME.lock().unwrap_or_else(PoisonError::into_inner);
      if g.enabled == cfg.enabled && (!cfg.enabled || (g.speed - cfg.speed).abs() < f32::EPSILON) {
         return;
      }
      let state_changed = g.enabled != cfg.enabled;
      g.enabled = cfg.enabled;
      g.speed = cfg.speed;
      if !cfg.enabled {
         g.fsm = None;
         g.last_sprite = None;
      }
      ACTIVE.store(cfg.enabled, Ordering::Release);
      if !state_changed {
         return;
      }
      GENERATION.fetch_add(1, Ordering::AcqRel) + 1
   };
   // SAFETY: Dispatches integer generation to `apply_on_main` on the main
   // queue.
   unsafe {
      dispatch_async_f(
         &_dispatch_main_q as *const c_void,
         gen as usize as *mut c_void,
         apply_on_main,
      );
   }
}

pub(super) fn shutdown() {
   set_config(OnekoConfig {
      enabled: false,
      speed:   DEFAULT_SPEED,
   });
}

pub(super) fn is_active() -> bool {
   ACTIVE.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn coregraphics_builds_32x32_cgimage_for_all_sprites() {
      for sprite in SpriteId::ALL {
         let img = build_sprite_cgimage(sprite).expect("CGImage creation must succeed");
         // SAFETY: `img` is a valid owned 32x32 `CGImageRef`.
         unsafe {
            assert_eq!(CGImageGetWidth(img.get()), SPRITE_DIM);
            assert_eq!(CGImageGetHeight(img.get()), SPRITE_DIM);
         }
      }
   }
}
