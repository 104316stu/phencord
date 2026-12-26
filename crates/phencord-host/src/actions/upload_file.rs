//! Safe wrapper around Discord Phoenix's zero-sized `nav::UploadFile` global
//! GPUI action dispatched through `Window::dispatch_action_on_node`. On Windows
//! the shortcut of that action is pressed instead, which needs no addresses.
//!
//! Never calls `upload_file_action_rva` (`0x3de23dc`, a one-shot `FnMut` that
//! panics on reuse) and never invokes `nav_upload_file_handler_rva` directly
//! (it is a closure requiring Discord's captured `self` pointer). Fails closed
//! (`false`) whenever sigscan addresses, the platform ABI, or the active window
//! are unavailable.

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::sync::atomic::AtomicU64;
use std::sync::{
   PoisonError,
   RwLock,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

use super::app;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use super::{
   jobs,
   workspace,
};

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
struct UploadFileAddrs {
   dispatch_action: usize,
   handler_va:      usize,
   typeid:          [u8; 16],
}

static UPLOAD_ADDRS: RwLock<Option<UploadFileAddrs>> = RwLock::new(None);
static WARNED_MISSING: AtomicBool = AtomicBool::new(false);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[repr(C, align(16))]
struct AlignedTypeId([AtomicU64; 2]);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[no_mangle]
static PHENCORD_UPLOAD_TYPEID: AlignedTypeId =
   AlignedTypeId([AtomicU64::new(0), AtomicU64::new(0)]);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
std::arch::global_asm!(
   ".globl _phencord_nav_upload_file_type_id",
   ".p2align 2",
   "_phencord_nav_upload_file_type_id:",
   "adrp x9, _PHENCORD_UPLOAD_TYPEID@PAGE",
   "add  x9, x9, _PHENCORD_UPLOAD_TYPEID@PAGEOFF",
   "ldr  q0, [x9]",
   "str  q0, [x8]",
   "ret",
);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
extern "C" {
   fn phencord_nav_upload_file_type_id();
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[repr(C)]
#[derive(Clone, Copy)]
struct Pair(usize, usize);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[repr(C)]
struct ActionVtbl {
   drop_in_place: usize,
   size:          usize,
   align:         usize,
   type_id:       unsafe extern "C" fn(),
   boxed_clone:   unsafe extern "C" fn(*const u8) -> Pair,
   partial_eq:    unsafe extern "C" fn(*const u8, *const u8, *const ActionVtbl) -> u8,
   name:          unsafe extern "C" fn(*const u8) -> Pair,
}

// SAFETY: `ActionVtbl` contains only immutable function pointers and layout
// constants for the zero-sized `nav::UploadFile` action.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
unsafe impl Sync for ActionVtbl {}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const NAV_UPLOAD_FILE_NAME: &[u8] = b"nav::UploadFile";

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static NAV_UPLOAD_FILE_VTBL: ActionVtbl = ActionVtbl {
   drop_in_place: 0,
   size:          0,
   align:         1,
   type_id:       phencord_nav_upload_file_type_id,
   boxed_clone:   upload_boxed_clone,
   partial_eq:    upload_partial_eq,
   name:          upload_name,
};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
unsafe extern "C" fn upload_boxed_clone(_self: *const u8) -> Pair {
   Pair(
      std::ptr::NonNull::<u8>::dangling().as_ptr() as usize,
      (&raw const NAV_UPLOAD_FILE_VTBL) as usize,
   )
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
unsafe extern "C" fn upload_name(_self: *const u8) -> Pair {
   Pair(
      NAV_UPLOAD_FILE_NAME.as_ptr() as usize,
      NAV_UPLOAD_FILE_NAME.len(),
   )
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
unsafe extern "C" fn upload_partial_eq(
   _self: *const u8,
   other_data: *const u8,
   other_vtbl: *const ActionVtbl,
) -> u8 {
   let vt_addr = other_vtbl as usize;
   if vt_addr < 0x10000 || !vt_addr.is_multiple_of(8) {
      return 0;
   }
   // SAFETY: Validated aligned vtable; read raw `+0x18` word as `usize` so a
   // zero slot never constructs an invalid non-null `fn()` value.
   let type_id_fn = unsafe { *((vt_addr + 0x18) as *const usize) };
   if type_id_fn < 0x10000 || !type_id_fn.is_multiple_of(4) {
      return 0;
   }
   let mut out = [0u64; 2];
   // SAFETY: `type_id_fn` writes a 16-byte `TypeId` to `[x8]`, borrowing
   // `other_data` in `x0`.
   unsafe {
      std::arch::asm!(
         "blr {f}",
         f = in(reg) type_id_fn,
         in("x8") out.as_mut_ptr(),
         in("x0") other_data,
         clobber_abi("C"),
      );
   }
   let lo = PHENCORD_UPLOAD_TYPEID.0[0].load(Ordering::Acquire);
   let hi = PHENCORD_UPLOAD_TYPEID.0[1].load(Ordering::Acquire);
   u8::from(out[0] == lo && out[1] == hi)
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn warn_missing_once(msg: &str) {
   if !WARNED_MISSING.swap(true, Ordering::AcqRel) {
      log::warn!("{msg}");
   }
}

fn upload_addrs() -> Option<UploadFileAddrs> {
   *UPLOAD_ADDRS.read().unwrap_or_else(PoisonError::into_inner)
}

/// Initializes live `nav::UploadFile` dispatch addresses from `Wave3HookSigs`.
///
/// # Safety
/// `sigs` must come from a verified `ScanReport` of the current process image
/// mapped at `base_live`.
pub(super) unsafe fn init(base_live: usize, sigs: &Wave3HookSigs) {
   let (Some(dispatch_rva), Some(typeid_rva), Some(handler_rva)) = (
      sigs.window_dispatch_action_rva,
      sigs.nav_upload_file_typeid_rva,
      sigs.nav_upload_file_handler_rva,
   ) else {
      *UPLOAD_ADDRS.write().unwrap_or_else(PoisonError::into_inner) = None;
      return;
   };
   let dispatch_action = base_live.wrapping_add(dispatch_rva as usize);
   let typeid_va = base_live.wrapping_add(typeid_rva as usize);
   let handler_va = base_live.wrapping_add(handler_rva as usize);
   if dispatch_action < 0x10000 || typeid_va < 0x10000 || handler_va < 0x10000 {
      *UPLOAD_ADDRS.write().unwrap_or_else(PoisonError::into_inner) = None;
      return;
   }
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   {
      // SAFETY: `typeid_va` points to the verified 16-byte `TypeId` constant in
      // rodata of the live image mapped at `base_live`.
      let typeid = unsafe { (typeid_va as *const [u8; 16]).read_unaligned() };
      let lo = u64::from_le_bytes(typeid[0..8].try_into().unwrap());
      let hi = u64::from_le_bytes(typeid[8..16].try_into().unwrap());
      if lo == 0 && hi == 0 {
         *UPLOAD_ADDRS.write().unwrap_or_else(PoisonError::into_inner) = None;
         return;
      }
      PHENCORD_UPLOAD_TYPEID.0[0].store(lo, Ordering::Release);
      PHENCORD_UPLOAD_TYPEID.0[1].store(hi, Ordering::Release);
      *UPLOAD_ADDRS.write().unwrap_or_else(PoisonError::into_inner) = Some(UploadFileAddrs {
         dispatch_action,
         handler_va,
         typeid,
      });
      log::info!(
         "actions::upload_file: ready (dispatch={dispatch_rva:#x}, typeid={typeid_rva:#x}, handler={handler_rva:#x})"
      );
   }
   #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
   {
      let _ = (dispatch_action, typeid_va, handler_va);
      *UPLOAD_ADDRS.write().unwrap_or_else(PoisonError::into_inner) = None;
      log::info!("actions::upload_file: ActionVtbl dispatch ABI not yet enabled on this target");
   }
}

/// Returns `true` when `nav::UploadFile` dispatch is fully initialized on a
/// supported target ABI.
#[allow(dead_code)]
pub(crate) fn is_available() -> bool {
   cfg!(all(target_os = "macos", target_arch = "aarch64"))
      && app::addrs_if_ready().is_some_and(|core| {
         core.has_update_wrapper()
            && core.platform_state.is_some()
            && core.platform_state_layout().is_some()
            && core.windows_slot_layout().is_some()
      })
      && upload_addrs().is_some()
}

/// Queues a zero-sized `nav::UploadFile` action dispatch on the active window.
/// Returns `true` iff queued onto Discord's UI thread; fails closed (`false`)
/// when sigscan addresses, target ABI, or active-window resolution are absent.
pub(crate) fn trigger_upload_file() -> bool {
   #[cfg(test)]
   if let Some(res) = test_hook::try_trigger() {
      return res;
   }
   #[cfg(target_os = "windows")]
   return crate::native_input::press_upload_shortcut();
   #[cfg(not(target_os = "windows"))]
   dispatch_upload_file()
}

#[cfg(not(target_os = "windows"))]
fn dispatch_upload_file() -> bool {
   let Some(core) = app::addrs_if_ready() else {
      return false;
   };
   if !core.has_update_wrapper()
      || core.platform_state.is_none()
      || core.platform_state_layout().is_none()
      || core.windows_slot_layout().is_none()
   {
      warn_missing_once("actions::upload_file skipped (missing core window/app addresses)");
      return false;
   }
   let Some(uf) = upload_addrs() else {
      warn_missing_once("actions::upload_file skipped (missing nav::UploadFile sigs or ABI)");
      return false;
   };
   #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
   {
      let _ = uf;
      false
   }
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   {
      let dispatch_fn = uf.dispatch_action;
      jobs::enqueue(Box::new(move || {
         app::with_app_update(|app_ptr, a| {
            #[cfg(test)]
            if super::tests::record_action_call("upload_file", "nav::UploadFile") {
               return;
            }
            if PHENCORD_UPLOAD_TYPEID.0[0].load(Ordering::Acquire) == 0
               && PHENCORD_UPLOAD_TYPEID.0[1].load(Ordering::Acquire) == 0
            {
               return;
            }
            // SAFETY: Running on Discord's UI thread inside `with_app_update`;
            // `resolve_active_window_ptr` validates the window against
            // `App::windows` SlotMap. `NAV_UPLOAD_FILE_VTBL` matches GPUI's
            // zero-sized action vtable layout verified on macOS `arm64`.
            unsafe {
               let Some(window_ptr) = workspace::resolve_active_window_ptr(app_ptr, a) else {
                  return;
               };
               if window_ptr < 0x10000 {
                  return;
               }
               let dispatch: unsafe extern "C" fn(
                  usize,
                  usize,
                  *const u8,
                  *const ActionVtbl,
                  usize,
               ) = std::mem::transmute(dispatch_fn);
               dispatch(
                  window_ptr,
                  0,
                  std::ptr::NonNull::<u8>::dangling().as_ptr(),
                  &raw const NAV_UPLOAD_FILE_VTBL,
                  app_ptr,
               );
            }
         });
      }))
   }
}

#[cfg(test)]
pub(crate) mod test_hook {
   use std::sync::{
      Mutex,
      PoisonError,
   };

   #[derive(Default)]
   struct State {
      override_result: Option<bool>,
      calls:           usize,
      last_owner:      Option<&'static str>,
   }

   static STATE: Mutex<State> = Mutex::new(State {
      override_result: None,
      calls:           0,
      last_owner:      None,
   });

   pub(crate) fn set_override(result: Option<bool>) {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      st.override_result = result;
      st.calls = 0;
      st.last_owner = None;
   }

   pub(crate) fn calls() -> usize {
      STATE.lock().unwrap_or_else(PoisonError::into_inner).calls
   }

   pub(crate) fn last_owner() -> Option<&'static str> {
      STATE
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .last_owner
   }

   pub(super) fn try_trigger() -> Option<bool> {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      let res = st.override_result?;
      st.calls += 1;
      st.last_owner = super::super::jobs::current_plugin_id();
      Some(res)
   }
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   *UPLOAD_ADDRS.write().unwrap_or_else(PoisonError::into_inner) = None;
   WARNED_MISSING.store(false, Ordering::Release);
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   {
      PHENCORD_UPLOAD_TYPEID.0[0].store(0, Ordering::Release);
      PHENCORD_UPLOAD_TYPEID.0[1].store(0, Ordering::Release);
   }
   test_hook::set_override(None);
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn trigger_upload_file_fails_closed_without_sigs_or_app() {
      let _g = super::super::tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      super::super::tests::reset_hooks_to_real();
      app::reset_runtime_for_tests();
      reset_for_tests();

      assert!(!is_available());
      assert!(!trigger_upload_file());

      // Even with empty Wave3HookSigs, init clears state and stays fail-closed.
      // SAFETY: All RVAs are `None`.
      unsafe { init(0, &Wave3HookSigs::default()) };
      assert!(!is_available());
      assert!(!trigger_upload_file());

      // Partial sigs (missing handler) stay fail-closed.
      let partial = Wave3HookSigs {
         window_dispatch_action_rva: Some(0x20000),
         nav_upload_file_typeid_rva: Some(0x30000),
         nav_upload_file_handler_rva: None,
         ..Wave3HookSigs::default()
      };
      // SAFETY: Missing handler causes `init` to return before reading memory.
      unsafe { init(0, &partial) };
      assert!(!is_available());
      assert!(!trigger_upload_file());
      reset_for_tests();
   }

   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   #[test]
   fn upload_vtbl_reports_expected_typeid_name_and_equality() {
      let _g = super::super::tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      reset_for_tests();
      let tid: [u8; 16] = [
         0x59, 0x86, 0x0D, 0x12, 0xD6, 0xEF, 0xBF, 0xB1, 0xB7, 0xB5, 0x36, 0x13, 0xA7, 0x2D, 0x66,
         0x06,
      ];
      let lo = u64::from_le_bytes(tid[0..8].try_into().unwrap());
      let hi = u64::from_le_bytes(tid[8..16].try_into().unwrap());
      PHENCORD_UPLOAD_TYPEID.0[0].store(lo, Ordering::Release);
      PHENCORD_UPLOAD_TYPEID.0[1].store(hi, Ordering::Release);

      // SAFETY: Exercising our own static vtable with null/dangling ZST ptr.
      unsafe {
         let cloned = (NAV_UPLOAD_FILE_VTBL.boxed_clone)(std::ptr::null());
         assert_eq!(cloned.0, 1);
         assert_eq!(cloned.1, (&raw const NAV_UPLOAD_FILE_VTBL) as usize);

         let name_pair = (NAV_UPLOAD_FILE_VTBL.name)(std::ptr::null());
         let name = std::slice::from_raw_parts(name_pair.0 as *const u8, name_pair.1);
         assert_eq!(name, b"nav::UploadFile");

         assert_eq!(
            (NAV_UPLOAD_FILE_VTBL.partial_eq)(
               std::ptr::null(),
               std::ptr::null(),
               &raw const NAV_UPLOAD_FILE_VTBL
            ),
            1
         );
         assert_eq!(
            (NAV_UPLOAD_FILE_VTBL.partial_eq)(std::ptr::null(), std::ptr::null(), std::ptr::null()),
            0
         );
         let zeroed_vtbl = [0usize; 8];
         assert_eq!(
            (NAV_UPLOAD_FILE_VTBL.partial_eq)(
               std::ptr::null(),
               std::ptr::null(),
               zeroed_vtbl.as_ptr().cast()
            ),
            0
         );
         assert_eq!(
            (NAV_UPLOAD_FILE_VTBL.partial_eq)(
               std::ptr::null(),
               std::ptr::null(),
               (zeroed_vtbl.as_ptr() as usize + 1) as *const ActionVtbl
            ),
            0
         );
      }
      reset_for_tests();
   }
}
