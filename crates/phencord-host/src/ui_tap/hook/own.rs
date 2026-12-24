//! What Phencord itself adds to Discord's main window, without a plugin that
//! draws it.

use std::{
   ffi::c_void,
   sync::atomic::{
      AtomicU32,
      Ordering,
   },
};

use super::super::{
   anchors,
   raw::{
      ElementId,
      IdPath,
      children_len,
      insert_child,
   },
};
use crate::gpui;

/// The elements that were found, a bit each.
static FOUND: AtomicU32 = AtomicU32::new(0);

/// Tells once in the log that `name` is on screen and how many children it has.
///
/// # Safety
/// `div` must be a live `Div` that is not laid out yet.
unsafe fn found(bit: u32, name: &str, div: *mut u8) {
   if FOUND.fetch_or(1 << bit, Ordering::Relaxed) & (1 << bit) == 0 {
      // SAFETY: per the contract.
      let children = unsafe { children_len(div) };
      log::info!("ui_tap: found {name} with {children} children");
   }
}

/// Adds to the `Div` with the id `id` at `path`, which is about to be laid
/// out.
///
/// # Safety
/// `div` must be that live `Div`, `path` its live id path, and `window` the one
/// it is laid out in.
pub(super) unsafe fn add(
   id: ElementId<'_>,
   path: Option<IdPath>,
   div: *mut u8,
   window: *mut c_void,
) {
   // SAFETY: `path` is live.
   let view = || path.and_then(|p| unsafe { p.nearest_view_id() });
   match id.name {
      "workspace" => {
         #[cfg(target_os = "windows")]
         if crate::native_input::needs_ui_attach() {
            crate::native_input::ensure_ui_thread_hook();
         }
         super::super::refresh::saw_main_window(window as usize);
         if gpui::chat_window_is_open() {
            // Over all else, as the last child. Without it, the keys stay with
            // Discord.
            let drawn = gpui::build_chat_window()
               // SAFETY: `div` is live and not laid out yet; the window was
               // built for this frame.
               .is_some_and(|elem| unsafe { insert_child(div, usize::MAX, elem) });
            gpui::chat_window_drawn(drawn);
         }
         if gpui::popups::is_any() {
            if let Some(elem) = gpui::popups::build() {
               // SAFETY: as above.
               unsafe { insert_child(div, usize::MAX, elem) };
            }
         }
      },
      anchors::RTC_CHANNEL => {
         if let Some(elem) = gpui::voice_timer::build(view()) {
            // SAFETY: as above.
            unsafe { insert_child(div, usize::MAX, elem) };
         }
      },
      anchors::USER_PANELS => {
         // SAFETY: as above.
         unsafe { found(1, id.name, div) };
         if let Some(elem) = gpui::spotify_player::build(view()) {
            // The row of the account is the last one, below a call.
            // SAFETY: as above.
            unsafe { insert_child(div, children_len(div).saturating_sub(1), elem) };
         }
      },
      anchors::VOICE_CARD => {
         // SAFETY: as above.
         unsafe { found(2, id.name, div) };
         let around = path.into_iter().flat_map(|p| {
            (0..p.len())
               .rev()
               // SAFETY: `path` is live and `i < len`.
               .filter_map(move |i| unsafe { p.get(i) }.and_then(|id| id.number))
         });
         if let Some(elem) = gpui::voice_hover::build(view(), around) {
            // SAFETY: as above.
            unsafe { insert_child(div, 0, elem) };
         }
      },
      anchors::VOICE_CARD_AVATAR => {
         if let Some(number) = id.number {
            gpui::voice_hover::is_about(number);
         }
      },
      anchors::CHANNEL_LIST => gpui::member_count::opened(id.number),
      anchors::DM_LIST => gpui::member_count::opened(None),
      anchors::MEMBER_LIST => {
         // SAFETY: as above.
         unsafe { found(0, id.name, div) };
         if let Some(elem) = gpui::member_count::build(view()) {
            // SAFETY: as above.
            unsafe { insert_child(div, 0, elem) };
         }
      },
      _ => {},
   }
}
