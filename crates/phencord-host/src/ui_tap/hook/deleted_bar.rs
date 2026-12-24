//! The bar over a deleted message.

use super::{
   super::{
      TapSyms,
      node::names_of,
   },
   Frame,
};
use crate::theme_paint::gray;

/// Keeps the buttons of Discord over a deleted message from being seen in the
/// frame in which they are found. From the next one on, `keepDeleted` takes
/// them out.
///
/// # Safety
/// The `Div`s of `frames` must be live.
pub(super) unsafe fn hide(frames: &[Frame], bar: Option<u64>, syms: &TapSyms) {
   if !gray::any() || !crate::plugin_bus::keeps_deleted() {
      return;
   }
   let Some(at) = frames.iter().rposition(|f| Some(f.key) == bar) else {
      return;
   };
   let message = frames[..at].iter().rev().find_map(|f| {
      // SAFETY: per the contract.
      let (id, ..) = unsafe { names_of(f.inter, syms) };
      id.filter(|id| id.name == "msg").and_then(|id| id.number)
   });
   if message.is_some_and(gray::is_marked) {
      // SAFETY: per the contract; the offset was verified by sigscan.
      unsafe { crate::gpui::live_div::make_unseen(frames[at].inter, syms.style_off) };
   }
}
