//! Hides the channel list of the main screen for a plugin.
//!
//! The list shares a column with the server rail, and `ui_tap` cannot reach
//! the column: with the list hidden there an empty strip stays. Discord keeps
//! the width of the column in `SidebarResize`, and everybody who needs it asks
//! the function `width`. While a plugin wants the list hidden, that function
//! answers with what the rail and its border take, so nothing is left for the
//! list. Only `end_drag`, which saves the width after somebody has dragged the
//! edge, has to hear the real one.
//!
//! Both functions are hooked when the first plugin asks, never at the start,
//! and stay hooked until Discord ends: a thread may be on its way through a
//! trampoline at any time.

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod hooks;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
#[forbid(unsafe_code)]
mod state;
#[cfg(test)] mod tests;

#[cfg(all(not(test), any(target_os = "macos", target_os = "windows")))]
pub(crate) use hooks::flush;
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) use hooks::{
   clear_plugin,
   init,
   set_collapsed,
};

/// Discord for Linux has no function for the width, it is a part of others.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod nowhere {
   use phencord_sigscan::SidebarCollapseSigs;

   pub(crate) fn init(_base: usize, _sigs: &SidebarCollapseSigs) {}

   pub(crate) fn set_collapsed(_plugin: &str, _collapsed: bool) -> bool {
      false
   }

   pub(crate) fn clear_plugin(_plugin: &str) {}
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) use nowhere::{
   clear_plugin,
   init,
   set_collapsed,
};
