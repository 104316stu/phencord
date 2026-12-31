//! Phencord host runtime (`rlib`) for Discord Phoenix (`macos`, `linux`,
//! `windows` on `aarch64` and `x86_64`).
//!
//! Owns sigscan caching, inline hooks, GPUI Settings UI, live themes,
//! hot-reload watching, native plugins, and the lazy WASM plugin bridge.
//! Loaded by the thin `phencord-loader` `cdylib` entrypoint via [`boot`].

// The history page, old versions of messages and what they need are for Windows
// only so far, so elsewhere much of it is not used.
#![cfg_attr(
   not(all(target_os = "windows", target_arch = "x86_64")),
   allow(dead_code, unused_imports)
)]

pub(crate) mod actions;
#[forbid(unsafe_code)] mod boot_gate;
mod bootstrap;
#[forbid(unsafe_code)] pub(crate) mod diagnostics;
#[forbid(unsafe_code)] mod gallery;
mod gpui;
mod holiday;
mod lying_snow;
pub(crate) mod menus;
pub(crate) mod narrator;
mod native_input;
pub(crate) mod open_in_app;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod own_page;
#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
#[forbid(unsafe_code)]
#[path = "own_page/absent.rs"]
mod own_page;
pub(crate) mod plugin_bus;
pub(crate) mod plugins;
pub(crate) mod rest_intercept;
#[forbid(unsafe_code)] pub(crate) mod rpc_ipc;
pub(crate) mod self_update;
mod settings;
#[cfg_attr(
   not(any(target_os = "macos", target_os = "windows")),
   forbid(unsafe_code)
)]
pub(crate) mod sidebar_collapse;
#[cfg_attr(not(target_os = "windows"), forbid(unsafe_code))]
pub(crate) mod spotify;
#[forbid(unsafe_code)] pub(crate) mod spotify_session;
#[forbid(unsafe_code)] pub(crate) mod startup_timings;
pub(crate) mod system_badge;
#[cfg(test)]
#[forbid(unsafe_code)]
mod test_hooks;
pub(crate) mod theme_fonts;
mod theme_hook;
pub(crate) mod theme_node;
pub(crate) mod theme_paint;
pub(crate) mod ui_tap;
mod wallpaper;
#[forbid(unsafe_code)] pub(crate) mod wasm_bridge;
#[forbid(unsafe_code)] pub(crate) mod wasm_v2_io;
#[forbid(unsafe_code)] mod watcher;
#[cfg(test)]
#[forbid(unsafe_code)]
mod watcher_fs_tests;
#[cfg(test)]
#[forbid(unsafe_code)]
mod watcher_own_tests;
#[cfg(test)]
#[forbid(unsafe_code)]
mod watcher_tests;
#[cfg(windows)] pub(crate) mod win_pipe;
#[cfg(all(test, windows))] pub(crate) mod win_pipe_test;
mod window_backdrop;

pub(crate) use bootstrap::{
   apply_all_user_config,
   apply_all_user_config_scoped,
};
pub(crate) use plugins::fakenitro;
pub(crate) use watcher::{
   mark_self_config_write,
   restore_self_config_write,
};

/// Boots the Phencord host runtime inside the current Discord Phoenix process.
pub fn boot() {
   #[cfg(target_os = "macos")]
   self_update::take_over_sign_in_if_asked();
   bootstrap::bootstrap_entry();
}
