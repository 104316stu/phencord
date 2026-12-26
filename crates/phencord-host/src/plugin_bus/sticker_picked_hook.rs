//! Detour on the function a picked sticker goes to (`stickerPaste`). Discord
//! puts a sticker above the message box when there is already text in it, and
//! sends it at once when the box is empty. A plugin that wants the sticker in
//! the message box gets the first way every time: the sticker is seen as a
//! picture and leaves together with the text.

use std::{
   ffi::c_void,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use phencord_sdk::types_v2_rest::{
   PickerSendEvent,
   PickerVerdict,
};

use super::{
   install_plugin_hooks::attach_once,
   retry::SyncOutcome,
};

/// Id of the picked sticker.
const STICKER_ID_OFF: usize = 0x18;
/// Ids carry their time above this bit, a smaller number is something else.
const MIN_SNOWFLAKE: u64 = 1 << 22;

static ORIG_STICKER_PICKED: AtomicUsize = AtomicUsize::new(0);

type StickerPickedFn =
   unsafe extern "C" fn(*mut c_void, *const u8, usize, usize, usize, usize, *mut c_void);

/// Attaches the detour while a plugin asks for picked stickers.
///
/// # Safety
/// `rva`, when present, must be the validated function in the image loaded at
/// `base_live`.
pub(super) unsafe fn sync_sticker_picked_hook(
   base_live: usize,
   rva: Option<u64>,
   outcome: &mut SyncOutcome,
) -> bool {
   // SAFETY: Upheld by the caller.
   unsafe {
      attach_once(
         base_live,
         rva,
         detour_sticker_picked as *const () as usize,
         &ORIG_STICKER_PICKED,
         false,
         outcome,
      )
   }
}

unsafe extern "C" fn detour_sticker_picked(
   pane: *mut c_void,
   sticker: *const u8,
   flag: usize,
   stage: usize,
   a4: usize,
   a5: usize,
   cx: *mut c_void,
) {
   let tramp = ORIG_STICKER_PICKED.load(Ordering::Acquire);
   if tramp == 0 {
      return;
   }
   // `stage` is a `bool`, the rest of its register means nothing.
   let is_staged = stage & 0xFF != 0;
   // SAFETY: Discord hands over the picked sticker.
   let stage = if !is_staged && unsafe { is_wanted_in_box(sticker) } {
      1
   } else {
      stage
   };
   // SAFETY: Published by `attach_into` for the function a picked sticker goes
   // to.
   let orig: StickerPickedFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments, `stage` is one of the two
   // values Discord itself passes.
   unsafe { orig(pane, sticker, flag, stage, a4, a5, cx) };
}

/// # Safety
/// `sticker` must be null or point to a live picked sticker.
unsafe fn is_wanted_in_box(sticker: *const u8) -> bool {
   if sticker.is_null() || !crate::wasm_v2_io::wants_sticker_picker() {
      return false;
   }
   // SAFETY: Upheld by the caller, the id lies inside the sticker.
   let id = unsafe { sticker.add(STICKER_ID_OFF).cast::<u64>().read_unaligned() };
   if id < MIN_SNOWFLAKE {
      return false;
   }
   let event = PickerSendEvent::StickerId(id.to_string());
   panic::catch_unwind(AssertUnwindSafe(|| {
      matches!(
         crate::wasm_v2_io::eval_picker_send(&event),
         PickerVerdict::InsertIntoComposer(_)
      )
   }))
   .unwrap_or_else(|_| {
      log::warn!("plugin_bus: a plugin panicked on a picked sticker");
      false
   })
}

#[cfg(test)]
pub(super) fn set_original_for_tests(addr: usize) {
   ORIG_STICKER_PICKED.store(addr, Ordering::Release);
}

#[cfg(test)]
pub(super) const DETOUR_FOR_TESTS: unsafe extern "C" fn(
   *mut c_void,
   *const u8,
   usize,
   usize,
   usize,
   usize,
   *mut c_void,
) = detour_sticker_picked;
