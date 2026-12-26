//! The box around the text of a message.

use std::ffi::c_void;

use super::{
   super::{
      TapSyms,
      raw::{
         self,
         IdPath,
      },
      text,
   },
   STACK,
};

/// The id Discord gives to elements that have a name only for screen readers.
pub(super) const UNNAMED: &str = "el";

/// Shows what a message said before, if `div` is the box of its text. That has
/// no id of its own, but is the first thing inside the component with the id
/// `message-content-<message>`.
///
/// # Safety
/// `div` must be a live `Div` that is not laid out yet, and `window` the one it
/// is laid out in.
pub(super) unsafe fn add_old_edits(div: *mut u8, window: *mut c_void, syms: &'static TapSyms) {
   let Some(off) = syms.window_id_stack_off else {
      return;
   };
   // SAFETY: `off` is verified for this Discord, and `window` is live.
   let Some(path) = (unsafe { IdPath::from_window_stack(window.cast(), off) }) else {
      return;
   };
   let depth = path.len();
   if STACK.with_borrow(|s| s.last().is_some_and(|f| f.stack_len == depth)) {
      return;
   }
   // SAFETY: the stack is not changed while it is read.
   let id = unsafe { path.get(depth - 1) };
   let Some(message) = id.and_then(text::message_of) else {
      return;
   };
   text::enter_message(message, depth);
   if let Some(elem) = crate::gpui::old_edits::build(message) {
      // SAFETY: `div` is live and not laid out yet; `elem` was built for this
      // frame.
      unsafe {
         crate::gpui::old_edits::wrap_children(div);
         raw::insert_child(div, 0, elem);
      }
   }
}
