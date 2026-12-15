//! Core Discord Phoenix actions layer: UI-thread job queue, App update wrapper, native toasts,
//! confirm dialogs, Discord clipboard, external URLs, guarded deep-link navigation, visible
//! composer access, and one-view cached repaints.

mod abi;
mod addrs;
mod app;
mod clipboard;
mod composer;
mod jobs;
mod nav;
mod notice;
mod notify;
mod workspace;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_ffi;
#[cfg(test)]
mod tests_ffi_heap;
#[cfg(test)]
mod tests_ffi_workspace;

use std::ffi::c_void;

use phencord_sigscan::ActionSigs;

pub(crate) use addrs::{
    has_keep_current_channel_sigs, has_view_raw_sigs, ACTIONS_ENABLED_ON_MACOS,
};
pub(crate) use clipboard::copy_text;
pub(crate) use composer::{
    composer_insert, composer_mention, composer_replace, composer_text, visible_channel,
};
#[cfg(target_os = "windows")]
pub(crate) use jobs::on_host_window_changed;
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(unused_imports))]
pub(crate) use jobs::on_ui_thread;
pub(crate) use jobs::{drop_plugin_jobs, with_plugin_scope};
pub(crate) use nav::{navigate, open_url};
pub(crate) use notice::{confirm, toast};
pub(crate) use notify::notify_view;

/// Initializes live action addresses from the verified `ScanReport` at loader bootstrap.
///
/// # Safety
/// `sigs` must come from a `ScanReport` of the current process image mapped at `base_live`.
pub(crate) unsafe fn init(base_live: usize, sigs: &ActionSigs) {
    // SAFETY: forwarded from bootstrap.
    unsafe { app::init(base_live, sigs) };
}

/// Records the live `&App` pointer from `theme_hook::active_theme_detour`.
pub(crate) fn record_app_ptr(app_ptr: *const c_void) {
    app::record_app_ptr(app_ptr);
}
