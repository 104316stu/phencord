//! Core Discord Phoenix actions layer: UI-thread job queue, App update wrapper,
//! native toasts, confirm dialogs, Discord clipboard, external URLs, guarded
//! deep-link navigation, visible composer access, one-view cached repaints,
//! authenticated REST requests, read-guarded `State` store snapshots, native
//! client ops, and attachment download helpers.

mod abi;
mod active_channel;
mod addrs;
mod app;
pub(crate) mod chat_ops;
mod clipboard;
mod composer;
mod downloads;
#[cfg(test)] mod downloads_tests;
mod expressions;
#[cfg(test)] mod expressions_tests;
mod files;
mod jobs;
mod lists;
mod nav;
mod notice;
mod notify;
mod ops;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod pages;
mod profile;
mod profile_card;
mod rest;
mod rest_decode;
mod store;
mod store_addrs;
mod store_read;
mod store_read_ext;
#[cfg(test)] pub(crate) mod tests;
#[cfg(test)] mod tests_101686;
#[cfg(test)] mod tests_ffi;
#[cfg(test)] mod tests_ffi_heap;
#[cfg(test)] mod tests_ffi_workspace;
#[cfg(test)] pub(crate) mod tests_store;
#[cfg(test)] mod tests_store_ext;
#[cfg(test)] mod tests_store_extra;
#[cfg(test)] mod tests_store_ffi;
pub(crate) mod upload_file;
mod workspace;

use std::ffi::c_void;

pub(crate) use active_channel::{
   active_channel_id,
   active_guild_id,
   mark_active_channel_stale,
   record_selected_channel,
   request_active_channel_refresh_if_stale,
   set_active_channel_tracking,
};
#[cfg(test)]
pub(crate) use active_channel::{
   record_active_location_for_tests,
   reset_for_tests as reset_active_channel_for_tests,
};
pub(crate) use addrs::{
   ACTIONS_ENABLED_ON_MACOS,
   has_composer_insert_sigs,
   has_composer_mention_sigs,
   has_composer_text_sigs,
   has_keep_current_channel_sigs,
   has_toast_sigs,
   has_view_raw_sigs,
};
#[cfg(test)]
pub(crate) use addrs::{
   has_account_windows_sigs,
   has_profile_sigs,
};
pub(crate) use clipboard::copy_text;
pub(crate) use composer::{
   composer_insert,
   composer_mention,
   composer_replace,
   composer_text,
   visible_channel,
};
#[allow(unused_imports)]
pub(crate) use downloads::{
   save_attachment_to_downloads,
   save_bytes_to_downloads,
};
#[allow(unused_imports)]
pub(crate) use expressions::{
   ExpressionError,
   ExpressionRequest,
   create_guild_emoji,
   delete_guild_emoji,
   delete_guild_sticker,
   list_guild_emojis,
   list_guild_stickers,
   rename_guild_emoji,
   rename_guild_sticker,
   send_expression_request,
};
pub(crate) use files::{
   fetch_attachment,
   save_to_downloads,
   validate_attachment_url,
};
#[cfg(target_os = "windows")]
pub(crate) use jobs::on_host_window_changed;
#[cfg_attr(
   not(any(target_os = "macos", target_os = "windows")),
   allow(unused_imports)
)]
pub(crate) use jobs::on_ui_thread;
pub(crate) use jobs::{
   drop_plugin_jobs,
   with_plugin_scope,
};
pub(crate) use lists::refresh_lists;
pub(crate) use nav::{
   navigate,
   open_url,
   validate_open_url,
};
pub(crate) use notice::{
   confirm,
   toast,
};
pub(crate) use notify::notify_view;
pub(crate) use ops::{
   mark_channel_read,
   mark_guilds_read,
   restore_status_on_disable,
   set_status,
};
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub(crate) use pages::{
   WorkspaceRef,
   note_entity_used,
   with_workspace,
};
use phencord_sigscan::ActionSigs;
#[cfg_attr(test, allow(unused_imports))]
pub(crate) use profile::{
   has_open_profile_sigs,
   init as init_profile,
   open_profile,
   open_profile_card,
};
#[allow(unused_imports)]
pub(crate) use profile_card::init as init_profile_card;
pub(crate) use profile_card::{
   mouse,
   window_size,
};
pub(crate) use rest::rest;
pub(crate) use store::{
   StoreBackend,
   enter_hook_scope,
   occupied_voice_channels,
   read,
};
pub(crate) use store_addrs::{
   has_fetch_attachment_sigs,
   has_mark_guilds_sigs,
   has_rest_sigs,
   has_set_status_sigs,
   has_store_sigs,
};
pub(crate) use workspace::{
   AccountWindows,
   refresh_all_live_windows,
   update_account_windows,
};

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn clear_store_addrs_for_tests() {
   store_addrs::set_store_addrs_for_tests(None);
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn rest_slot_count_for_tests() -> usize {
   rest::rest_slot_count_for_tests()
}

/// Initializes live action addresses from the verified `ScanReport` at loader
/// bootstrap.
///
/// # Safety
/// `sigs` must come from a `ScanReport` of the current process image mapped at
/// `base_live`.
pub(crate) unsafe fn init(base_live: usize, sigs: &ActionSigs) {
   // SAFETY: forwarded from bootstrap.
   unsafe {
      app::init(base_live, sigs);
      store::init(base_live, sigs);
   }
}

/// Initializes Wave 4 action addresses (`nav::UploadFile`) from the verified
/// `ScanReport` at loader bootstrap. Attaches zero inline hooks.
///
/// # Safety
/// `sigs` must come from a `ScanReport` of the current process image mapped at
/// `base_live`.
pub(crate) unsafe fn init_wave4(base_live: usize, sigs: &phencord_sigscan::Wave3HookSigs) {
   // SAFETY: forwarded from bootstrap.
   unsafe {
      upload_file::init(base_live, sigs);
      chat_ops::init(base_live, sigs);
   }
}

#[cfg(test)]
pub(crate) fn record_app_ptr(app_ptr: *const c_void) {
   app::record_app_ptr(app_ptr);
}

/// Records the live `&App` pointer from `theme_hook::active_theme_detour`.
pub(crate) fn record_app_ptr_often(app_ptr: *const c_void) {
   app::record_app_ptr_often(app_ptr);
}
