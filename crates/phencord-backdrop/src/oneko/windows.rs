//! Windows Win32 click-through layered popup backend for `oneko`.
//!
//! Spawns a lightweight message-loop thread only while enabled; disabling or
//! shutting down destroys the popup window, kills the timer, and exits the
//! thread cleanly so disabled mode has zero idle CPU and zero background
//! threads.

use std::{
   ffi::c_void,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   ptr,
   sync::{
      Mutex,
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
      render_frame,
   },
   z_order::{
      ZOrderInsert,
      choose_z_order_action,
      fallback_on_above_failure,
   },
};
use crate::windows::win32::{
   CreateCompatibleDC,
   CreateWindowExW,
   DefWindowProcW,
   DeleteDC,
   DeleteObject,
   DispatchMessageW,
   GetMessageW,
   GetModuleHandleW,
   GetWindowLongW,
   IsIconic,
   IsWindowVisible,
   KillTimer,
   Msg,
   PostMessageW,
   PostQuitMessage,
   RegisterClassExW,
   SW_HIDE,
   SWP_NOACTIVATE,
   SelectObject,
   SetTimer,
   SetWindowPos,
   ShowWindow,
   WM_DESTROY,
   WM_TIMER,
   WS_EX_NOACTIVATE,
   WS_EX_TOOLWINDOW,
   WS_EX_TRANSPARENT,
   WS_POPUP,
   WndClassExW,
   create_dib_from_bgra,
   find_discord_host_hwnd,
   visible_window_rect,
};

const GWL_EXSTYLE: i32 = -20;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_LAYERED: u32 = 0x0008_0000;
const GW_HWNDPREV: u32 = 3;
const HWND_TOP: *mut c_void = ptr::null_mut();
const HWND_TOPMOST: *mut c_void = -1isize as *mut c_void;
const HWND_NOTOPMOST: *mut c_void = -2isize as *mut c_void;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SW_SHOWNA: i32 = 8;
const ULW_ALPHA: u32 = 0x0000_0002;
const AC_SRC_OVER: u8 = 0;
const AC_SRC_ALPHA: u8 = 1;
const TIMER_TICK_ID: usize = 1;
const WM_APP_STOP: u32 = 0x8000 + 0x0130;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
   x: i32,
   y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Size {
   cx: i32,
   cy: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BlendFunction {
   blend_op:              u8,
   blend_flags:           u8,
   source_constant_alpha: u8,
   alpha_format:          u8,
}

// SAFETY: Standard Windows SDK `user32.dll` symbol declarations matching Win32
// ABI.
#[link(name = "user32")]
unsafe extern "system" {
   fn GetCursorPos(point: *mut Point) -> i32;
   fn GetWindow(hwnd: *mut c_void, cmd: u32) -> *mut c_void;
   fn DestroyWindow(hwnd: *mut c_void) -> i32;
   fn GetDC(hwnd: *mut c_void) -> *mut c_void;
   fn ReleaseDC(hwnd: *mut c_void, hdc: *mut c_void) -> i32;
   fn UpdateLayeredWindow(
      hwnd: *mut c_void,
      hdc_dst: *mut c_void,
      ppt_dst: *const Point,
      psize: *const Size,
      hdc_src: *mut c_void,
      ppt_src: *const Point,
      cr_key: u32,
      pblend: *const BlendFunction,
      flags: u32,
   ) -> i32;
}

struct SharedCfg {
   enabled: bool,
   speed:   f32,
}

static SHARED: Mutex<SharedCfg> = Mutex::new(SharedCfg {
   enabled: false,
   speed:   DEFAULT_SPEED,
});
static ACTIVE: AtomicBool = AtomicBool::new(false);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static ONEKO_HWND: AtomicUsize = AtomicUsize::new(0);

thread_local! {
   static LOCAL_FSM: std::cell::RefCell<Option<OnekoState>> = const { std::cell::RefCell::new(None) };
   static LOCAL_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn clear_oneko_hwnd(hwnd: *mut c_void) {
   let _ = ONEKO_HWND.compare_exchange(hwnd as usize, 0, Ordering::AcqRel, Ordering::Acquire);
}

unsafe fn present_sprite(hwnd: *mut c_void, x: i32, y: i32, bgra: &[u8; FRAME_BYTES]) -> bool {
   // SAFETY: Creates a temporary top-down DIB and memory DC, calls
   // `UpdateLayeredWindow`, restores the prior object, and releases all GDI/DC
   // handles before returning.
   unsafe {
      let screen_dc = GetDC(ptr::null_mut());
      if screen_dc.is_null() {
         return false;
      }
      let mem_dc = CreateCompatibleDC(screen_dc);
      if mem_dc.is_null() {
         ReleaseDC(ptr::null_mut(), screen_dc);
         return false;
      }
      let mut updated = false;
      let hbm = create_dib_from_bgra(bgra, SPRITE_DIM as u32, SPRITE_DIM as u32);
      if !hbm.is_null() {
         let old = SelectObject(mem_dc, hbm);
         let dst = Point { x, y };
         let src = Point { x: 0, y: 0 };
         let size = Size {
            cx: SPRITE_DIM as i32,
            cy: SPRITE_DIM as i32,
         };
         let blend = BlendFunction {
            blend_op:              AC_SRC_OVER,
            blend_flags:           0,
            source_constant_alpha: 255,
            alpha_format:          AC_SRC_ALPHA,
         };
         updated = UpdateLayeredWindow(
            hwnd, screen_dc, &dst, &size, mem_dc, &src, 0, &blend, ULW_ALPHA,
         ) != 0;
         SelectObject(mem_dc, old);
         DeleteObject(hbm);
      }
      DeleteDC(mem_dc);
      ReleaseDC(ptr::null_mut(), screen_dc);
      updated
   }
}

unsafe fn is_topmost(hwnd: *mut c_void) -> bool {
   // SAFETY: Caller guarantees `hwnd` is null or a live window handle.
   !hwnd.is_null() && ((unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32) & WS_EX_TOPMOST) != 0
}

unsafe fn sync_z_order_above_host(hwnd: *mut c_void, host: *mut c_void) {
   // SAFETY: Both `hwnd` and `host` are live top-level windows verified by the
   // caller. In Win32, `GW_HWNDPREV` crosses from the top of the non-topmost
   // band into the lowest `WS_EX_TOPMOST` window (which may belong to a higher
   // UIPI level or promote `hwnd` to topmost). Never pass a topmost `above`
   // when `host` is normal, and demote `hwnd` via `HWND_NOTOPMOST` if it ever
   // acquired `WS_EX_TOPMOST`.
   unsafe {
      let host_topmost = is_topmost(host);
      let self_topmost = is_topmost(hwnd);
      let above = GetWindow(host, GW_HWNDPREV);
      let above_is_topmost = if above == hwnd {
         self_topmost
      } else {
         is_topmost(above)
      };
      let action = choose_z_order_action(
         host_topmost,
         !above.is_null(),
         above_is_topmost,
         self_topmost,
      );
      if above == hwnd && !action.demote_notopmost {
         return;
      }
      let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
      if action.demote_notopmost {
         let _ = SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
         if action.insert == ZOrderInsert::Top {
            return;
         }
      }
      let insert_after = match action.insert {
         ZOrderInsert::Top => HWND_TOP,
         ZOrderInsert::Topmost => HWND_TOPMOST,
         ZOrderInsert::AboveHost => above,
      };
      if SetWindowPos(hwnd, insert_after, 0, 0, 0, 0, flags) == 0
         && action.insert == ZOrderInsert::AboveHost
      {
         let fallback = match fallback_on_above_failure(host_topmost) {
            ZOrderInsert::Topmost => HWND_TOPMOST,
            ZOrderInsert::Top | ZOrderInsert::AboveHost => HWND_TOP,
         };
         let _ = SetWindowPos(hwnd, fallback, 0, 0, 0, 0, flags);
      }
   }
}

unsafe fn step_on_worker(hwnd: *mut c_void, local_gen: u64) -> bool {
   // SAFETY: Runs strictly on the worker thread owning `hwnd`.
   unsafe {
      let (stale, speed) = {
         let g = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
         (
            !g.enabled || GENERATION.load(Ordering::Acquire) != local_gen,
            g.speed,
         )
      };
      if stale {
         let _ = KillTimer(hwnd, TIMER_TICK_ID);
         let _ = DestroyWindow(hwnd);
         return false;
      }
      let host = find_discord_host_hwnd(hwnd);
      if host.is_null() || IsWindowVisible(host) == 0 || IsIconic(host) != 0 {
         ShowWindow(hwnd, SW_HIDE);
         return true;
      }
      let Some(rc) = visible_window_rect(host) else {
         ShowWindow(hwnd, SW_HIDE);
         return true;
      };
      let mut cursor = Point::default();
      if GetCursorPos(&mut cursor) == 0 {
         return true;
      }
      let bw = rc.width() as f32;
      let bh = rc.height() as f32;
      let mx = (cursor.x - rc.left) as f32;
      let my = (cursor.y - rc.top) as f32;
      let (x, y, sprite) = LOCAL_FSM.with(|cell| {
         let mut slot = cell.borrow_mut();
         let fsm = slot.get_or_insert_with(|| {
            let sx = (bw - SPRITE_SIZE).max(0.0) * 0.5;
            let sy = (bh - SPRITE_SIZE).max(0.0) * 0.5;
            OnekoState::new(sx, sy, bw, bh)
         });
         fsm.set_bounds(bw, bh);
         fsm.set_cursor(mx, my);
         let sprite = fsm.tick(speed);
         (fsm.x, fsm.y, sprite)
      });
      let mut bgra = [0u8; FRAME_BYTES];
      render_frame(sprite, &mut bgra, true);
      if present_sprite(
         hwnd,
         rc.left + x.round() as i32,
         rc.top + y.round() as i32,
         &bgra,
      ) {
         sync_z_order_above_host(hwnd, host);
         if IsWindowVisible(hwnd) == 0 {
            ShowWindow(hwnd, SW_SHOWNA);
         }
      } else if IsWindowVisible(hwnd) != 0 {
         sync_z_order_above_host(hwnd, host);
      }
      true
   }
}

unsafe extern "system" fn wnd_proc(
   hwnd: *mut c_void,
   msg: u32,
   wparam: usize,
   lparam: isize,
) -> isize {
   catch_unwind(AssertUnwindSafe(|| {
      match msg {
         WM_TIMER => {
            let local_gen = LOCAL_GEN.with(std::cell::Cell::get);
            // SAFETY: Dispatched on the worker thread for our owned `hwnd`.
            unsafe {
               let _ = step_on_worker(hwnd, local_gen);
            }
            0
         },
         WM_APP_STOP => {
            // SAFETY: Tears down timer and window on its owning thread.
            unsafe {
               let _ = KillTimer(hwnd, TIMER_TICK_ID);
               let _ = DestroyWindow(hwnd);
            }
            0
         },
         WM_DESTROY => {
            clear_oneko_hwnd(hwnd);
            LOCAL_FSM.with(|cell| {
               *cell.borrow_mut() = None;
            });
            // SAFETY: Terminates the worker thread's message loop cleanly.
            unsafe { PostQuitMessage(0) };
            0
         },
         // SAFETY: Forwards unhandled messages to Win32 default handler.
         _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
      }
   }))
   .unwrap_or(0)
}

fn worker_main(local_gen: u64) {
   if GENERATION.load(Ordering::Acquire) != local_gen {
      return;
   }
   LOCAL_GEN.with(|cell| cell.set(local_gen));
   let class_name: Vec<u16> = "PhencordOnekoWnd".encode_utf16().chain(Some(0)).collect();
   // SAFETY: Null returns host process `HINSTANCE`; class registration is
   // harmlessly idempotent across restarts.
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
   // SAFETY: Creates a click-through, non-activating, layered 32x32 popup
   // window ordered relative to Discord's host window rather than globally
   // topmost.
   let hwnd = unsafe {
      RegisterClassExW(&wc);
      CreateWindowExW(
         WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
         class_name.as_ptr(),
         ptr::null(),
         WS_POPUP,
         0,
         0,
         SPRITE_DIM as i32,
         SPRITE_DIM as i32,
         ptr::null_mut(),
         ptr::null_mut(),
         hinst,
         ptr::null_mut(),
      )
   };
   if hwnd.is_null() {
      log::warn!("oneko(windows): CreateWindowExW failed");
      return;
   }
   let registered = {
      let _g = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
      if GENERATION.load(Ordering::Acquire) == local_gen {
         ONEKO_HWND.store(hwnd as usize, Ordering::Release);
         true
      } else {
         false
      }
   };
   if !registered {
      // SAFETY: Superseded before registration; destroy immediately without
      // touching `ONEKO_HWND` or starting a timer.
      unsafe {
         let _ = DestroyWindow(hwnd);
      }
      return;
   }
   // SAFETY: Starts the 100ms tick timer and runs the message loop until
   // `WM_APP_STOP` or a generation mismatch triggers `DestroyWindow` +
   // `PostQuitMessage`.
   unsafe {
      if !step_on_worker(hwnd, local_gen) {
         clear_oneko_hwnd(hwnd);
         return;
      }
      let _ = SetTimer(hwnd, TIMER_TICK_ID, TICK_INTERVAL_MS as u32, ptr::null());
      if GENERATION.load(Ordering::Acquire) != local_gen {
         let _ = KillTimer(hwnd, TIMER_TICK_ID);
         let _ = DestroyWindow(hwnd);
         clear_oneko_hwnd(hwnd);
         return;
      }
      let mut msg: Msg = std::mem::zeroed();
      while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
         DispatchMessageW(&msg);
      }
   }
   clear_oneko_hwnd(hwnd);
}

pub(super) fn set_config(cfg: OnekoConfig) {
   let (spawn_gen, stop_hwnd) = {
      let mut g = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
      if g.enabled == cfg.enabled && (!cfg.enabled || (g.speed - cfg.speed).abs() < f32::EPSILON) {
         return;
      }
      let was_enabled = g.enabled;
      g.enabled = cfg.enabled;
      g.speed = cfg.speed;
      ACTIVE.store(cfg.enabled, Ordering::Release);
      if cfg.enabled && !was_enabled {
         (
            Some(GENERATION.fetch_add(1, Ordering::AcqRel) + 1),
            ptr::null_mut(),
         )
      } else if !cfg.enabled && was_enabled {
         GENERATION.fetch_add(1, Ordering::AcqRel);
         (None, ONEKO_HWND.swap(0, Ordering::AcqRel) as *mut c_void)
      } else {
         (None, ptr::null_mut())
      }
   };
   if !stop_hwnd.is_null() {
      // SAFETY: `PostMessageW` safely rejects invalid handles; `WM_APP_STOP`
      // carries no pointers.
      unsafe {
         let _ = PostMessageW(stop_hwnd, WM_APP_STOP, 0, 0);
      }
   } else if let Some(local_gen) = spawn_gen {
      let _ = std::thread::Builder::new()
         .name("phencord-oneko-win32".to_owned())
         .spawn(move || worker_main(local_gen));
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
