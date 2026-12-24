//! What Phencord itself adds to Discord's main window, without a plugin that
//! draws it.

use std::ffi::c_void;

use super::super::{
   anchors,
   raw::{
      IdPath,
      insert_child,
   },
};
use crate::gpui;

/// Adds to the `Div` with the id `name` at `path`, which is about to be laid
/// out.
///
/// # Safety
/// `div` must be that live `Div`, `path` its live id path, and `window` the one
/// it is laid out in.
pub(super) unsafe fn add(name: &str, path: Option<IdPath>, div: *mut u8, window: *mut c_void) {
   match name {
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
         // SAFETY: `path` is live.
         let view = path.and_then(|p| unsafe { p.nearest_view_id() });
         if let Some(elem) = gpui::voice_timer::build(view) {
            // SAFETY: as above.
            unsafe { insert_child(div, usize::MAX, elem) };
         }
      },
      _ => {},
   }
}
