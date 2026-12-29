//! Zero-conflict `#![forbid(unsafe_code)]` WIT v0.2 adapters for `ui_tap`,
//! context menus, composer/picker/upload hooks, REST execution, Step 5
//! `rest_intercept` cross-OS draining, SSRF-safe Discord CDN attachment fetch,
//! and declarative `actions::read` store snapshots.
//!
//! Registered by a single `pub mod wasm_v2_io;` line in `lib.rs` so Stage 0C-1
//! can plug `wasm_bridge` callbacks in via [`set_callbacks`] /
//! [`update_callbacks`] with zero merge conflicts.

pub(crate) mod actions_bridge;
pub(crate) mod attachment_fetch;
pub(crate) mod backend;
pub(crate) mod deferred;
pub(crate) mod dispatch;
pub(crate) mod http_fetch;
pub(crate) mod rest_drainer;
pub(crate) mod rest_store_bridge;
pub(crate) mod state;
pub(crate) mod ui_bridge;
pub(crate) mod ui_table;

#[cfg(test)] mod tests;

/// `sidebar_collapse` has hooks to attach or a window to draw again.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) fn mark_sidebar_collapse_dirty() {
   deferred::mark_io_dirty(deferred::IO_DIRTY_SIDEBAR_COLLAPSE);
}

/// Reserved `ui_tap::listen` plugin slot identifying listeners attached by
/// WASM v0.2 plugins (never collides with native registry indices).
pub(crate) const WASM_UI_PLUGIN_SLOT: usize = u32::MAX as usize;
/// Reserved `UiAction::key` identifying WASM mouse/button slot tokens.
pub(crate) const WASM_UI_ACTION_KEY_TAG: u32 = 0x5741_534D;

#[allow(unused_imports)]
pub(crate) use attachment_fetch::{
   ALLOWED_CDN_HOSTS,
   FETCH_TIMEOUT,
   fetch_attachment,
   fetch_bounded_cdn_bytes,
   is_valid_attachment_url,
};
#[allow(unused_imports)]
pub(crate) use backend::{
   cancel_request,
   composer_insert,
   composer_mention,
   register_menu_contributor,
   request_composer_text,
   request_visible_channel,
   rest_send,
   set_picker_send_policy,
   set_sidebar_collapsed,
   set_ui_targets,
   set_ui_text_scopes,
   set_upload_filename_callback,
   set_upload_filename_policy,
   store_read,
   subscribe_rest_responses,
   unregister_menu_contributors,
};
#[allow(unused_imports)]
pub(crate) use dispatch::{
   collect_menu_items,
   dispatch_on_ui,
   dispatch_on_ui_text,
   dispatch_ui_action,
   eval_picker_send,
   match_ui_targets,
   rewrite_upload_filename,
};
#[allow(unused_imports)]
pub(crate) use rest_drainer::{
   drain_once as drain_rest_events_once,
   notify_rest_observed,
   sync_drainer_active,
};
#[cfg(test)] pub(crate) use state::reset_for_tests;
#[allow(unused_imports)]
pub(crate) use state::{
   ActionKind,
   IoCallbacks,
   flush_deferred_io_side_effects,
   has_any_ui_hook,
   has_expr_picker_contributors,
   has_menu_contributors,
   has_menu_p1_contributors,
   has_menu_p2_contributors,
   has_picker_intercept,
   has_ui_targets,
   has_ui_text_scopes,
   has_upload_filename_callback,
   has_upload_filename_hook,
   has_upload_filename_policy,
   revoke_plugin,
   set_callbacks,
   subscribed_rest_classes,
   update_callbacks,
   wants_gif_picker,
   wants_sticker_picker,
};
#[allow(unused_imports)]
pub(crate) use ui_table::{
   WasmUiHit,
   WasmUiTable,
   generation as ui_table_generation,
   table as ui_table,
};
