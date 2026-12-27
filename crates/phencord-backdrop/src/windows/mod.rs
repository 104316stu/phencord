//! Native event-driven Windows wallpaper backdrop backend (`WS_POPUP` behind
//! Discord's DirectComposition `HWND`, synced via `SetWinEventHook`, ~0% idle
//! CPU).

mod snow;
mod snow_layers;
mod snow_math;
mod sync;
pub(crate) mod win32;
mod win32_helpers;

use std::{
   ffi::c_void,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   ptr,
   sync::{
      Arc,
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

use anyhow::Result;
use phencord_common::BackdropConfig;
pub(crate) use snow::{
   is_discord_in_front,
   prefers_less_motion,
};
use sync::sync_on_worker;
use win32::{
   BeginPaint,
   BitBlt,
   CHILDID_SELF,
   CreateCompatibleDC,
   CreateWindowExW,
   DefWindowProcW,
   DeleteDC,
   DeleteObject,
   DispatchMessageW,
   EVENT_OBJECT_LOCATIONCHANGE,
   EVENT_SYSTEM_FOREGROUND,
   EVENT_SYSTEM_MINIMIZEEND,
   EVENT_SYSTEM_MINIMIZESTART,
   EndPaint,
   GetClientRect,
   GetCurrentProcessId,
   GetMessageW,
   GetModuleHandleW,
   HALFTONE,
   Msg,
   OBJID_WINDOW,
   PaintStruct,
   PostMessageW,
   PostQuitMessage,
   Rect,
   RegisterClassExW,
   SRCCOPY,
   SelectObject,
   SetBrushOrgEx,
   SetStretchBltMode,
   SetWinEventHook,
   StretchBlt,
   UnhookWinEvent,
   WINEVENT_OUTOFCONTEXT,
   WINEVENT_SKIPOWNTHREAD,
   WM_APP_SYNC,
   WM_DESTROY,
   WM_ERASEBKGND,
   WM_PAINT,
   WM_TIMER,
   WS_CLIPSIBLINGS,
   WS_EX_NOACTIVATE,
   WS_EX_TOOLWINDOW,
   WS_EX_TRANSPARENT,
   WS_POPUP,
   WndClassExW,
   apply_rounded_corners,
   set_dwm_border_color,
};

use crate::{
   host_window,
   picture::DecodedImage,
   wallpaper::Wallpaper,
};

const TIMER_POLL_ID: usize = 1;
const TIMER_POLL_MS: u32 = 300;

struct SharedJob {
   wallpaper:  Option<Arc<Wallpaper>>,
   config:     BackdropConfig,
   generation: u64,
   enabled:    bool,
}

static SHARED: OnceLock<Mutex<SharedJob>> = OnceLock::new();
static BACKDROP_HWND: AtomicUsize = AtomicUsize::new(0);
static WORKER_STARTED: OnceLock<()> = OnceLock::new();

struct LocalState {
   bitmap:       *mut c_void,
   bmp_w:        u32,
   bmp_h:        u32,
   target_w:     u32,
   target_h:     u32,
   drawn_gen:    u64,
   timer_active: bool,
   visible:      bool,
   last_rect:    Option<Rect>,
}

impl LocalState {
   const fn new() -> Self {
      Self {
         bitmap:       ptr::null_mut(),
         bmp_w:        0,
         bmp_h:        0,
         target_w:     0,
         target_h:     0,
         drawn_gen:    0,
         timer_active: false,
         visible:      false,
         last_rect:    None,
      }
   }

   fn take_bitmap(&mut self) -> *mut c_void {
      let old = self.bitmap;
      self.bitmap = ptr::null_mut();
      self.bmp_w = 0;
      self.bmp_h = 0;
      self.target_w = 0;
      self.target_h = 0;
      old
   }

   /// How many pixels the window with the wallpaper has while it is shown. The
   /// bitmap may still be the one for its last size.
   fn window_size(&self) -> Option<(u32, u32)> {
      let is_shown = self.visible && !self.bitmap.is_null();
      let rect = self.last_rect.filter(|_| is_shown)?;
      Some((rect.width() as u32, rect.height() as u32))
   }
}

thread_local! {
    static LOCAL: std::cell::RefCell<LocalState> = const { std::cell::RefCell::new(LocalState::new()) };
}

fn shared_state() -> &'static Mutex<SharedJob> {
   SHARED.get_or_init(|| {
      Mutex::new(SharedJob {
         wallpaper:  None,
         config:     BackdropConfig::default(),
         generation: 0,
         enabled:    false,
      })
   })
}

fn ensure_worker_started() {
   WORKER_STARTED.get_or_init(|| {
      let _ = std::thread::Builder::new()
         .name("phencord-backdrop-win32".to_owned())
         .spawn(worker_main);
   });
}

fn post_sync() {
   let hwnd = BACKDROP_HWND.load(Ordering::Acquire) as *mut c_void;
   if !hwnd.is_null() {
      // SAFETY: `PostMessageW` safely rejects invalid/destroyed HWNDs;
      // `WM_APP_SYNC` has no ptr payload.
      unsafe {
         let _ = PostMessageW(hwnd, WM_APP_SYNC, 0, 0);
      }
   }
}

pub fn update(wallpaper: Wallpaper, config: BackdropConfig) -> Result<()> {
   if !config.dim.is_finite() || !config.blur.is_finite() || !config.surface_opacity.is_finite() {
      anyhow::bail!("backdrop config contains non-finite float value");
   }
   let st = shared_state();
   {
      let mut g = st.lock().unwrap_or_else(PoisonError::into_inner);
      g.wallpaper = Some(Arc::new(wallpaper));
      g.config = config;
      g.enabled = true;
      g.generation = g.generation.wrapping_add(1);
   }
   ensure_worker_started();
   post_sync();
   Ok(())
}

pub fn disable() {
   if let Some(st) = SHARED.get() {
      let mut g = st.lock().unwrap_or_else(PoisonError::into_inner);
      g.enabled = false;
      g.wallpaper = None;
      g.generation = g.generation.wrapping_add(1);
   }
   post_sync();
   crate::set_drawn(false);
}

pub(crate) fn shown_picture() -> Option<(Arc<DecodedImage>, BackdropConfig)> {
   let (wallpaper, config) = {
      let shared = SHARED.get()?.lock().unwrap_or_else(PoisonError::into_inner);
      let wallpaper = shared.wallpaper.clone().filter(|_| shared.enabled)?;
      (wallpaper, shared.config.clone())
   };
   Some((wallpaper.picture()?, config))
}

/// Names the account window. When the wallpaper does not lie behind it, the
/// worker brings it there.
pub(crate) fn is_behind(hwnd: *mut c_void) -> bool {
   let is_there = host_window::host().tell(hwnd as usize);
   if !is_there {
      post_sync();
   }
   is_there
}

unsafe extern "system" fn win_event_cb(
   _hook: *mut c_void,
   event: u32,
   hwnd: *mut c_void,
   id_obj: i32,
   id_child: i32,
   _tid: u32,
   _time: u32,
) {
   let wp = BACKDROP_HWND.load(Ordering::Acquire) as *mut c_void;
   if wp.is_null() || hwnd.is_null() || hwnd == wp {
      return;
   }
   if event == EVENT_OBJECT_LOCATIONCHANGE && (id_obj != OBJID_WINDOW || id_child != CHILDID_SELF) {
      return;
   }
   // SAFETY: `wp` is the worker thread's backdrop `HWND` and `WM_APP_SYNC`
   // carries no pointers.
   unsafe {
      let _ = PostMessageW(wp, WM_APP_SYNC, 0, 0);
   }
}

/// # Safety
/// Must be called from `WM_PAINT` on the backdrop worker thread with its live
/// `hwnd`.
unsafe fn paint_backdrop(hwnd: *mut c_void) {
   // SAFETY: `PAINTSTRUCT` is a plain C struct valid when zero-initialized
   // before `BeginPaint`.
   let mut ps: PaintStruct = unsafe { std::mem::zeroed() };
   // SAFETY: Paired with `EndPaint` below whenever `BeginPaint` returns a
   // non-null `HDC`.
   let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
   if hdc.is_null() {
      return;
   }
   // Snapshot bitmap handle and dimensions in a short borrow so no borrow spans
   // Win32 GDI calls.
   let (bitmap, bmp_w, bmp_h) = LOCAL.with(|cell| {
      let st = cell.borrow();
      (st.bitmap, st.bmp_w, st.bmp_h)
   });
   if !bitmap.is_null() && bmp_w > 0 && bmp_h > 0 {
      let mut client = Rect::default();
      // SAFETY: `hwnd` and `hdc` are valid during `WM_PAINT`; `mem_dc` restores
      // `old` and deletes cleanly.
      unsafe {
         let client_ok = GetClientRect(hwnd, &mut client) != 0;
         let dst_w = if client_ok && client.width() > 0 {
            client.width()
         } else {
            bmp_w as i32
         };
         let dst_h = if client_ok && client.height() > 0 {
            client.height()
         } else {
            bmp_h as i32
         };
         let mem_dc = CreateCompatibleDC(hdc);
         if !mem_dc.is_null() {
            let old = SelectObject(mem_dc, bitmap);
            if dst_w == bmp_w as i32 && dst_h == bmp_h as i32 {
               let _ = BitBlt(hdc, 0, 0, dst_w, dst_h, mem_dc, 0, 0, SRCCOPY);
            } else {
               SetStretchBltMode(hdc, HALFTONE);
               SetBrushOrgEx(hdc, 0, 0, ptr::null_mut());
               let _ = StretchBlt(
                  hdc,
                  0,
                  0,
                  dst_w,
                  dst_h,
                  mem_dc,
                  0,
                  0,
                  bmp_w as i32,
                  bmp_h as i32,
                  SRCCOPY,
               );
            }
            SelectObject(mem_dc, old);
            DeleteDC(mem_dc);
         }
      }
   }
   // SAFETY: Matches `BeginPaint` above for `hwnd`.
   unsafe { EndPaint(hwnd, &ps) };
}

unsafe extern "system" fn wnd_proc(
   hwnd: *mut c_void,
   msg: u32,
   wparam: usize,
   lparam: isize,
) -> isize {
   catch_unwind(AssertUnwindSafe(|| {
      match msg {
         WM_TIMER if wparam == snow::TIMER_ID => {
            // SAFETY: Dispatched on the backdrop worker thread for our owned
            // `hwnd`.
            unsafe { snow::step(hwnd) };
            0
         },
         WM_APP_SYNC | WM_TIMER => {
            // SAFETY: Dispatched on the backdrop worker thread for our owned
            // `hwnd`.
            unsafe { sync_on_worker(hwnd) };
            0
         },
         WM_ERASEBKGND => 1,
         WM_PAINT => {
            // SAFETY: Dispatched on the backdrop worker thread for our owned
            // `hwnd`.
            unsafe { paint_backdrop(hwnd) };
            0
         },
         WM_DESTROY => {
            BACKDROP_HWND.store(0, Ordering::Release);
            // SAFETY: Releases DirectComposition snow tree and kills any
            // fallback timer on the worker thread before tearing down `hwnd`.
            unsafe { snow::shutdown(hwnd) };
            let old_bmp = LOCAL.with(|cell| cell.borrow_mut().take_bitmap());
            // SAFETY: Releases owned `HBITMAP` outside any `LOCAL` borrow and
            // terminates message loop.
            unsafe {
               if !old_bmp.is_null() {
                  DeleteObject(old_bmp);
               }
               PostQuitMessage(0);
            }
            0
         },
         // SAFETY: Forwards unhandled messages to Win32's default window
         // procedure.
         _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
      }
   }))
   .unwrap_or(0)
}

fn worker_main() {
   let class_name: Vec<u16> = "PhencordBackdropWnd"
      .encode_utf16()
      .chain(Some(0))
      .collect();
   // SAFETY: Null module name returns the host executable's `HINSTANCE`.
   let hinst = unsafe { GetModuleHandleW(ptr::null()) };
   let wc = WndClassExW {
      cb_size:         std::mem::size_of::<WndClassExW>() as u32,
      style:           0,
      lpfn_wnd_proc:   wnd_proc,
      cb_cls_extra:    0,
      cb_wnd_extra:    0,
      h_instance:      hinst,
      h_icon:          ptr::null_mut(),
      h_cursor:        ptr::null_mut(),
      hbr_background:  ptr::null_mut(),
      lpsz_menu_name:  ptr::null(),
      lpsz_class_name: class_name.as_ptr(),
      h_icon_sm:       ptr::null_mut(),
   };
   // SAFETY: `wc` points to NUL-terminated `class_name` alive across
   // `RegisterClassExW`/`CreateWindowExW`.
   let hwnd = unsafe {
      RegisterClassExW(&wc);
      CreateWindowExW(
         WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
         class_name.as_ptr(),
         ptr::null(),
         WS_POPUP | WS_CLIPSIBLINGS,
         0,
         0,
         1,
         1,
         ptr::null_mut(),
         ptr::null_mut(),
         hinst,
         ptr::null_mut(),
      )
   };
   if hwnd.is_null() {
      log::warn!("backdrop(windows): CreateWindowExW failed");
      crate::set_drawn(false);
      return;
   }

   // Windows would draw its border around the wallpaper, and that line shows
   // through Discord's window.
   const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
   // SAFETY: `hwnd` was just created on this thread.
   unsafe {
      let _ = apply_rounded_corners(hwnd);
      set_dwm_border_color(hwnd, DWMWA_COLOR_NONE);
   }
   BACKDROP_HWND.store(hwnd as usize, Ordering::Release);

   // SAFETY: Installs out-of-context WinEvent hooks for the current process on
   // this message-loop thread.
   let hooks = unsafe {
      let pid = GetCurrentProcessId();
      let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNTHREAD;
      let h1 = SetWinEventHook(
         EVENT_SYSTEM_FOREGROUND,
         EVENT_SYSTEM_FOREGROUND,
         ptr::null_mut(),
         win_event_cb,
         pid,
         0,
         flags,
      );
      let h2 = SetWinEventHook(
         EVENT_SYSTEM_MINIMIZESTART,
         EVENT_SYSTEM_MINIMIZEEND,
         ptr::null_mut(),
         win_event_cb,
         pid,
         0,
         flags,
      );
      let h3 = SetWinEventHook(
         EVENT_OBJECT_LOCATIONCHANGE,
         EVENT_OBJECT_LOCATIONCHANGE,
         ptr::null_mut(),
         win_event_cb,
         pid,
         0,
         flags,
      );
      sync_on_worker(hwnd);
      [h1, h2, h3]
   };

   // SAFETY: Standard Win32 message loop for `hwnd`; unhooks all WinEvent hooks
   // on exit.
   unsafe {
      let mut msg: Msg = std::mem::zeroed();
      while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
         DispatchMessageW(&msg);
      }
      for hook in hooks {
         if !hook.is_null() {
            UnhookWinEvent(hook);
         }
      }
   }
   BACKDROP_HWND.store(0, Ordering::Release);
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn the_size_is_that_of_the_window_and_not_of_the_bitmap() {
      let mut local = LocalState::new();
      (local.bmp_w, local.bmp_h) = (1280, 800);
      (local.target_w, local.target_h) = (1280, 800);
      local.last_rect = Some(Rect {
         left:   100,
         top:    50,
         right:  1500,
         bottom: 950,
      });
      local.visible = true;
      assert_eq!(local.window_size(), None, "there is nothing to show");
      // Nobody looks into it.
      local.bitmap = ptr::dangling_mut();
      assert_eq!(local.window_size(), Some((1400, 900)));
      local.visible = false;
      assert_eq!(local.window_size(), None);
   }
}
