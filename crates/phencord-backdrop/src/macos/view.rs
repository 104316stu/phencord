use std::{
   ffi::{
      c_char,
      c_void,
   },
   ptr,
   sync::Arc,
};

use phencord_common::BackdropFit;

use super::{
   objc::{
      AutoreleasePool,
      CGRect,
      CGSize,
      Id,
      OwnedId,
      cls,
      msg_send_rect,
      sel,
   },
   snow,
};
use crate::{
   Placement,
   host_window,
   wallpaper::Wallpaper,
};

pub(super) struct WindowProbe {
   pub(super) device:    Id,
   pub(super) enable:    bool,
   pub(super) wallpaper: Option<Arc<Wallpaper>>,
   pub(super) fit:       BackdropFit,
   /// Whether it snows in front of the wallpaper.
   pub(super) snow:      bool,
   /// Retained (+1) `CAMetalLayer` handed back to `render_worker`; caller MUST
   /// release.
   pub(super) layer:     Id,
   /// The window `layer` lies in, as [`host_window`] knows it.
   pub(super) window:    usize,
   /// How many pixels the window has. The picture of the layer may have less.
   pub(super) width_px:  u32,
   pub(super) height_px: u32,
   /// True when this probe put the `NSView` with the wallpaper into a window
   /// that did not have it, so that window has no frame yet.
   pub(super) created:   bool,
}

/// A window of Discord that could have the wallpaper behind its contents.
struct AppWindow {
   win:        Id,
   content:    Id,
   is_visible: bool,
   /// Our view, null when it is not in this window.
   view:       Id,
   /// What Discord draws into.
   gpui_layer: Id,
}

impl AppWindow {
   fn id(&self) -> usize {
      self.win as usize
   }
}

/// Every titled window of the app, hidden ones included.
///
/// # Safety
/// Main thread only, inside an autorelease pool that outlives the result.
unsafe fn app_windows() -> Vec<AppWindow> {
   let mut found = Vec::new();
   // SAFETY: AppKit calls on the main thread, every object is checked for null
   // before it is used.
   unsafe {
      let app: Id = msg_send!(cls(c"NSApplication"), sel(c"sharedApplication") => Id);
      if app.is_null() {
         return found;
      }
      let windows: Id = msg_send!(app, sel(c"windows") => Id);
      if windows.is_null() {
         return found;
      }
      let count: usize = msg_send!(windows, sel(c"count") => usize);
      let metal_layer_cls = cls(c"CAMetalLayer");
      let marker_id = marker();

      for i in 0..count {
         let win: Id = msg_send!(windows, sel(c"objectAtIndex:"); (i, usize) => Id);
         if win.is_null() {
            continue;
         }
         let style: usize = msg_send!(win, sel(c"styleMask") => usize);
         if (style & 1) == 0 {
            continue;
         }
         let content: Id = msg_send!(win, sel(c"contentView") => Id);
         if content.is_null() {
            continue;
         }
         let visible: i8 = msg_send!(win, sel(c"isVisible") => i8);

         let subviews: Id = msg_send!(content, sel(c"subviews") => Id);
         let sub_cnt: usize = if subviews.is_null() {
            0
         } else {
            msg_send!(subviews, sel(c"count") => usize)
         };

         let mut view: Id = ptr::null_mut();
         let mut gpui_layer: Id = ptr::null_mut();
         for j in 0..sub_cnt {
            let sv: Id = msg_send!(subviews, sel(c"objectAtIndex:"); (j, usize) => Id);
            let sv_id: Id = msg_send!(sv, sel(c"identifier") => Id);
            let is_ours: i8 = if !sv_id.is_null() {
               msg_send!(sv_id, sel(c"isEqualToString:"); (marker_id, Id) => i8)
            } else {
               0
            };
            if is_ours != 0 {
               view = sv;
               continue;
            }
            let layer: Id = msg_send!(sv, sel(c"layer") => Id);
            if !layer.is_null() && gpui_layer.is_null() {
               let is_metal: i8 =
                  msg_send!(layer, sel(c"isKindOfClass:"); (metal_layer_cls, Id) => i8);
               if is_metal != 0 {
                  gpui_layer = layer;
               }
            }
         }
         if gpui_layer.is_null() {
            let root_layer: Id = msg_send!(content, sel(c"layer") => Id);
            if !root_layer.is_null() {
               gpui_layer = root_layer;
            }
         }
         found.push(AppWindow {
            win,
            content,
            is_visible: visible != 0,
            view,
            gpui_layer,
         });
      }
   }
   found
}

/// The identifier of our view.
///
/// # Safety
/// Needs an autorelease pool.
unsafe fn marker() -> Id {
   // SAFETY: a class method with a NUL-terminated string.
   unsafe {
      msg_send!(
          cls(c"NSString"),
          sel(c"stringWithUTF8String:");
          (c"dev.phencord.backdrop".as_ptr(), *const c_char)
          => Id
      )
   }
}

/// A view with a layer to draw the wallpaper into.
///
/// # Safety
/// Main thread only, inside an autorelease pool; `device` is a live
/// `MTLDevice`.
unsafe fn new_view(device: Id) -> Option<OwnedId> {
   // SAFETY: AppKit calls on the main thread; the results are checked for null.
   unsafe {
      let alloc: Id = msg_send!(cls(c"NSView"), sel(c"alloc") => Id);
      let frame = CGRect::default();
      let view = OwnedId(msg_send!(alloc, sel(c"initWithFrame:"); (frame, CGRect) => Id));
      if view.is_null() {
         return None;
      }
      msg_send!(view.get(), sel(c"setIdentifier:"); (marker(), Id) => ());
      msg_send!(view.get(), sel(c"setAutoresizingMask:"); (18usize, usize) => ());
      let layer: Id = msg_send!(cls(c"CAMetalLayer"), sel(c"layer") => Id);
      if layer.is_null() {
         return None;
      }
      msg_send!(layer, sel(c"setDevice:"); (device, Id) => ());
      msg_send!(layer, sel(c"setPixelFormat:"); (80usize, usize) => ());
      msg_send!(layer, sel(c"setOpaque:"); (1i8, i8) => ());
      msg_send!(view.get(), sel(c"setLayer:"); (layer, Id) => ());
      msg_send!(view.get(), sel(c"setWantsLayer:"); (1i8, i8) => ());
      Some(view)
   }
}

/// Takes our view out of `window` and gives the window its own look back.
///
/// # Safety
/// Main thread only; `window` is fresh out of [`app_windows`] and has the view.
unsafe fn take_view(window: &AppWindow) -> OwnedId {
   // SAFETY: the view is retained before its superview lets go of it.
   unsafe {
      let view = OwnedId(msg_send!(window.view, sel(c"retain") => Id));
      msg_send!(view.get(), sel(c"removeFromSuperview") => ());
      if !window.gpui_layer.is_null() {
         msg_send!(window.gpui_layer, sel(c"setOpaque:"); (1i8, i8) => ());
      }
      view
   }
}

pub(super) extern "C" fn sync_backdrop_view_on_main(raw: *mut c_void) {
   // SAFETY: `dispatch_sync_f` passes `&mut WindowProbe` on the caller's stack,
   // which remains live and exclusively borrowed until this synchronous
   // main-queue callback returns.
   let probe = unsafe { &mut *(raw as *mut WindowProbe) };
   // SAFETY: Executed synchronously on macOS's main queue (`_dispatch_main_q`),
   // satisfying AppKit main-thread requirements; wrapped in an autorelease pool
   // and checking null before messaging.
   unsafe {
      let _pool = AutoreleasePool::new();
      let windows = app_windows();
      if !probe.enable {
         host_window::host().leave();
         for window in windows.iter().filter(|window| !window.view.is_null()) {
            drop(take_view(window));
         }
         return;
      }

      let by_id = |id: usize| windows.iter().find(|window| window.id() == id);
      let (chosen, _) = host_window::host().choose(
         |id| by_id(id).is_some(),
         |id| by_id(id).is_some_and(|window| window.is_visible),
         || {
            windows
               .iter()
               .find(|window| window.is_visible)
               .map_or(0, AppWindow::id)
         },
      );
      let Some(window) = chosen.and_then(by_id) else {
         return;
      };

      let bounds = msg_send_rect(window.content, sel(c"bounds"));
      let mut host_view = window.view;
      if host_view.is_null() {
         let other = windows.iter().find(|window| !window.view.is_null());
         let Some(view) = other
            .map(|other| take_view(other))
            .or_else(|| new_view(probe.device))
         else {
            return;
         };
         // The name may be the one of a closed window.
         host_window::host().arrived(0);
         msg_send!(
             window.content,
             sel(c"addSubview:positioned:relativeTo:");
             (view.get(), Id),
             (-1isize, isize),
             (ptr::null_mut(), Id)
             => ()
         );
         host_view = view.get();
         probe.created = true;
         // `content` now retains `view`; drop releases our own reference.
      }
      msg_send!(host_view, sel(c"setFrame:"); (bounds, CGRect) => ());

      let layer: Id = msg_send!(host_view, sel(c"layer") => Id);
      if layer.is_null() || !window.is_visible {
         return;
      }
      let scale: f64 = msg_send!(window.win, sel(c"backingScaleFactor") => f64);
      let scale = if scale.is_finite() && scale > 0.0 {
         scale
      } else {
         1.0
      };
      let w_px = (bounds.size.width * scale).round().max(1.0) as u32;
      let h_px = (bounds.size.height * scale).round().max(1.0) as u32;
      let window_size = [w_px, h_px];
      let [width, height] = probe.wallpaper.as_ref().map_or(window_size, |wallpaper| {
         wallpaper.pixels_for(window_size, probe.fit)
      });
      let drawable_size = CGSize {
         width:  width as f64,
         height: height as f64,
      };
      msg_send!(layer, sel(c"setDrawableSize:"); (drawable_size, CGSize) => ());
      msg_send!(layer, sel(c"setContentsScale:"); (scale, f64) => ());
      snow::sync(layer, bounds.size, probe.snow);
      if !window.gpui_layer.is_null() {
         msg_send!(window.gpui_layer, sel(c"setOpaque:"); (0i8, i8) => ());
      }
      // Retain the layer on the main thread so it stays alive even if
      // Discord closes the window.
      probe.layer = msg_send!(layer, sel(c"retain") => Id);
      probe.window = window.id();
      probe.width_px = w_px;
      probe.height_px = h_px;
   }
}

/// See [`crate::show_through`].
pub(super) fn show_through(switch: &mut dyn FnMut(bool)) -> Placement {
   // SAFETY: a class method without arguments, callable from any thread.
   let on_main: i8 = unsafe { msg_send!(cls(c"NSThread"), sel(c"isMainThread") => i8) };
   if on_main == 0 {
      return Placement::UnknownWindow;
   }
   // SAFETY: main thread; the pool outlives every object used below.
   let _pool = unsafe { AutoreleasePool::new() };
   let see_through = || {
      // SAFETY: main thread, inside the pool above.
      let windows = unsafe { app_windows() };
      windows
         .iter()
         // SAFETY: as above; the window comes fresh out of `NSApp.windows`.
         .filter(|window| unsafe { msg_send!(window.win, sel(c"isOpaque") => i8) } == 0)
         .map(AppWindow::id)
         .collect()
   };
   let told = host_window::host().told();
   let Some(account) = find_switched(told, see_through, switch) else {
      switch(false);
      return Placement::UnknownWindow;
   };
   // SAFETY: main thread, inside the pool above.
   let has_view = unsafe { app_windows() }
      .iter()
      .any(|window| window.id() == account && !window.view.is_null());
   if host_window::host().tell(account) && has_view {
      return Placement::Behind;
   }
   switch(false);
   Placement::OnItsWay
}

/// Makes a window see-through with `switch` and tells which one of the app's
/// windows that was.
///
/// Another window may be see-through too, so only a change tells. When there is
/// none, the window had been switched before: it is the one `told` then, or
/// another round has to show it.
fn find_switched(
   told: usize,
   see_through: impl Fn() -> Vec<usize>,
   switch: &mut dyn FnMut(bool),
) -> Option<usize> {
   let switched = |switch: &mut dyn FnMut(bool)| {
      let before = see_through();
      switch(true);
      let after = see_through();
      let changed = after
         .iter()
         .copied()
         .find(|window| !before.contains(window));
      (changed, before)
   };
   let (changed, before) = switched(switch);
   changed
      .or_else(|| before.contains(&told).then_some(told))
      .or_else(|| {
         switch(false);
         switched(switch).0
      })
}

#[cfg(test)]
mod tests {
   use std::cell::RefCell;

   use super::*;

   const ACCOUNT: usize = 0xA0;
   const OVERLAY: usize = 0xC0;

   /// Runs `find_switched` for the account window while `before` are the
   /// see-through ones. Returns the answer, the calls and what is see-through
   /// in the end.
   fn find(told: usize, before: &[usize]) -> (Option<usize>, Vec<bool>, Vec<usize>) {
      let see_through = RefCell::new(before.to_vec());
      let mut calls = Vec::new();
      let found = find_switched(told, || see_through.borrow().clone(), &mut |on| {
         calls.push(on);
         see_through.borrow_mut().retain(|&window| window != ACCOUNT);
         if on {
            see_through.borrow_mut().push(ACCOUNT);
         }
      });
      (found, calls, see_through.into_inner())
   }

   #[test]
   fn the_account_window_is_the_one_that_changed() {
      let result = find(0, &[OVERLAY]);
      assert_eq!(result, (Some(ACCOUNT), vec![true], vec![OVERLAY, ACCOUNT]));
      // A new account window, the last one is still there.
      assert_eq!(find(OVERLAY, &[OVERLAY]).0, Some(ACCOUNT));
   }

   #[test]
   fn an_account_window_that_was_see_through_before_is_found_too() {
      // Told already: it is not switched back and forth.
      let result = find(ACCOUNT, &[OVERLAY, ACCOUNT]);
      assert_eq!(result, (Some(ACCOUNT), vec![true], vec![OVERLAY, ACCOUNT]));
      // The name got lost, or belongs to an opaque window.
      for told in [0, 0xD0] {
         let result = find(told, &[OVERLAY, ACCOUNT]);
         let calls = vec![true, false, true];
         assert_eq!(result, (Some(ACCOUNT), calls, vec![OVERLAY, ACCOUNT]));
      }
   }

   #[test]
   fn a_window_the_system_does_not_show_a_change_for_stays_unknown() {
      let found = find_switched(0, || vec![OVERLAY], &mut |_| {});
      assert_eq!(found, None);
   }
}
