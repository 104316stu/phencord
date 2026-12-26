//! Which window is laid out on this thread now.
#![forbid(unsafe_code)]

use std::{
   cell::Cell,
   ffi::c_void,
   ptr,
};

thread_local! {
   static CURRENT_WINDOW: Cell<*mut c_void> = const { Cell::new(ptr::null_mut()) };
}

/// RAII guard restoring the thread-local active `Window` pointer set by
/// [`enter_window`].
pub(crate) struct WindowGuard {
   prev: *mut c_void,
}

impl Drop for WindowGuard {
   fn drop(&mut self) {
      CURRENT_WINDOW.with(|cell| cell.set(self.prev));
   }
}

/// Records `window` as the active `gpui::Window` for the current `Div` layout
/// frame so `taffy_request_layout_detour` never subtracts a fixed offset from
/// stack-copied `TaffyLayoutEngine`s.
pub(crate) fn enter_window(window: *mut c_void) -> WindowGuard {
   let prev = CURRENT_WINDOW.with(|cell| cell.replace(window));
   WindowGuard { prev }
}

/// The `gpui::Window` that is laid out on this thread now, or null. It lives at
/// least as long as the layout.
pub(crate) fn current_window() -> *mut c_void {
   CURRENT_WINDOW.with(Cell::get)
}
