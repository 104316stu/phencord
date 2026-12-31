//! `#[forbid(unsafe_code)]` backend methods matching `HostBackend` v0.2
//! signatures 1-to-1 for UI tap, context menus, composer, picker/upload
//! policies, REST execution, REST response subscription, attachment fetch,
//! request cancellation, and declarative store reads.

#![forbid(unsafe_code)]
// Glue entrypoints consumed by `wasm_bridge` after Stage 0C-1 merges.
#![cfg_attr(not(test), allow(dead_code))]

use std::sync::atomic::Ordering;

use phencord_sdk::{
   types::HostError,
   types_v2_rest::{
      RestInterceptClass,
      RestResponse,
      RestRoute,
      StoreQuery,
      UploadFilenamePolicy,
   },
   types_v2_ui::{
      MenuKind,
      ParentTarget,
      UiTarget,
   },
};
use phencord_wasm_host::{
   security_v2::{
      MAX_COMPOSER_INSERT_BYTES,
      MAX_STORE_READ_BATCH,
   },
   security_v2_ops::{
      MAX_MENU_KINDS,
      MAX_REST_INTERCEPT_CLASSES,
      MAX_UI_PARENT_DEPTH,
      MAX_UI_TARGETS,
      MAX_UI_TEXT_SCOPES,
      is_valid_snowflake,
      validate_rest_route,
      validate_upload_filename_policy,
   },
   security_v2_validate::{
      validate_store_queries,
      validate_ui_targets,
   },
};
use serde_json::json;

use super::{
   attachment_fetch,
   rest_store_bridge,
   state::{
      self,
      RequestKind,
   },
   ui_bridge,
};
use crate::plugins::api::actions::{
   RestError,
   RestResponse as ApiResponse,
};

const MAX_REST_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

fn normalize_ui_targets(targets: &[UiTarget]) -> Vec<UiTarget> {
   targets
      .iter()
      .map(|t| {
         match t {
            UiTarget::ParentOf(p) => {
               UiTarget::ParentOf(ParentTarget {
                  child: p.child.clone(),
                  depth: p.depth.clamp(1, MAX_UI_PARENT_DEPTH),
               })
            },
            other => other.clone(),
         }
      })
      .collect()
}

/// Replaces declarative UI layout targets owned by `plugin_id`.
pub(crate) fn set_ui_targets(plugin_id: &str, targets: &[UiTarget]) -> Result<(), HostError> {
   if targets.len() > MAX_UI_TARGETS {
      return Err(HostError::LimitExceeded);
   }
   validate_ui_targets(targets)?;
   let normalized = normalize_ui_targets(targets);
   let (any_ui, had_ui) = {
      let mut st = state::lock_state();
      let had_ui = !st.ui_targets.is_empty() || !st.ui_text_scopes.is_empty();
      if normalized.is_empty() {
         st.ui_targets.remove(plugin_id);
      } else {
         st.ui_targets.insert(plugin_id.to_owned(), normalized);
      }
      state::publish_ui_table(&st);
      state::publish_flags(&st);
      (
         !st.ui_targets.is_empty() || !st.ui_text_scopes.is_empty(),
         had_ui,
      )
   };
   let mut dirty = state::IO_DIRTY_UI_SYNC;
   if any_ui || had_ui {
      dirty |= state::IO_DIRTY_UI_REFRESH;
   }
   state::mark_io_dirty(dirty);
   Ok(())
}

/// Collapses or restores the outer channel sidebar column for `plugin_id`.
pub(crate) fn set_sidebar_collapsed(plugin_id: &str, collapsed: bool) -> Result<(), HostError> {
   if crate::sidebar_collapse::set_collapsed(plugin_id, collapsed) {
      Ok(())
   } else {
      Err(HostError::Unavailable)
   }
}

/// Replaces declarative UI text scopes owned by `plugin_id`.
pub(crate) fn set_ui_text_scopes(plugin_id: &str, scopes: &[UiTarget]) -> Result<(), HostError> {
   if scopes.len() > MAX_UI_TEXT_SCOPES {
      return Err(HostError::LimitExceeded);
   }
   validate_ui_targets(scopes)?;
   let normalized = normalize_ui_targets(scopes);
   let (any_ui, had_ui) = {
      let mut st = state::lock_state();
      let had_ui = !st.ui_targets.is_empty() || !st.ui_text_scopes.is_empty();
      if normalized.is_empty() {
         st.ui_text_scopes.remove(plugin_id);
      } else {
         st.ui_text_scopes.insert(plugin_id.to_owned(), normalized);
      }
      state::publish_ui_table(&st);
      state::publish_flags(&st);
      (
         !st.ui_targets.is_empty() || !st.ui_text_scopes.is_empty(),
         had_ui,
      )
   };
   let mut dirty = state::IO_DIRTY_UI_SYNC;
   if any_ui || had_ui {
      dirty |= state::IO_DIRTY_UI_REFRESH;
   }
   state::mark_io_dirty(dirty);
   Ok(())
}

/// Registers (or replaces) context-menu contributor kinds owned by `plugin_id`.
pub(crate) fn register_menu_contributor(
   plugin_id: &str,
   kinds: &[MenuKind],
) -> Result<(), HostError> {
   if kinds.len() > MAX_MENU_KINDS {
      return Err(HostError::LimitExceeded);
   }
   let mut dedup = Vec::with_capacity(kinds.len());
   for &kind in kinds {
      if !dedup.contains(&kind) {
         dedup.push(kind);
      }
   }
   let (needs_p1, needs_p2, needs_expr_picker) = {
      let mut st = state::lock_state();
      if dedup.is_empty() {
         st.menu_contributors.remove(plugin_id);
      } else {
         st.menu_contributors
            .insert(plugin_id.to_owned(), dedup.clone());
      }
      state::publish_flags(&st);
      (
         dedup.iter().any(|&k| state::menu_kind_is_pipeline1(k)),
         dedup.iter().any(|&k| state::menu_kind_is_pipeline2(k)),
         dedup.contains(&MenuKind::ExpressionPicker),
      )
   };
   let mut dirty = 0u8;
   if needs_p1 {
      dirty |= state::IO_DIRTY_MENUS_P1;
   }
   if needs_p2 {
      dirty |= state::IO_DIRTY_MENUS_P2;
   }
   if needs_expr_picker {
      dirty |= state::IO_DIRTY_MENUS_EXPR_PICKER;
   }
   state::mark_io_dirty(dirty);
   Ok(())
}

/// Removes context-menu contributor registrations owned by `plugin_id`.
pub(crate) fn unregister_menu_contributors(plugin_id: &str) -> Result<(), HostError> {
   let mut st = state::lock_state();
   st.menu_contributors.remove(plugin_id);
   state::publish_flags(&st);
   Ok(())
}

/// Requests the current composer text asynchronously; completion arrives via
/// `on_composer_text`.
#[allow(dead_code)]
pub(crate) fn request_composer_text(plugin_id: &str) -> Result<u64, HostError> {
   let (req_id, _cancelled) = state::alloc_request(plugin_id, RequestKind::ComposerText)?;
   let pid = plugin_id.to_owned();
   let queued = crate::actions::composer_text(move |text| {
      if state::finish_request(req_id, &pid) {
         state::dispatch_composer_text(&pid, req_id, text);
      }
   });
   if !queued {
      state::abort_request(req_id);
      return Err(HostError::Unavailable);
   }
   Ok(req_id)
}

/// Requests the visible channel ID asynchronously; completion arrives via
/// `on_visible_channel`.
#[allow(dead_code)]
pub(crate) fn request_visible_channel(plugin_id: &str) -> Result<u64, HostError> {
   let (req_id, _cancelled) = state::alloc_request(plugin_id, RequestKind::VisibleChannel)?;
   let pid = plugin_id.to_owned();
   let queued = crate::actions::visible_channel(move |ch| {
      if state::finish_request(req_id, &pid) {
         state::dispatch_visible_channel(&pid, req_id, ch.map(|id| id.to_string()));
      }
   });
   if !queued {
      state::abort_request(req_id);
      return Err(HostError::Unavailable);
   }
   Ok(req_id)
}

/// Inserts bounded UTF-8 text into Discord's visible composer.
pub(crate) fn composer_insert(_plugin_id: &str, text: &str, focus: bool) -> Result<(), HostError> {
   if text.len() > MAX_COMPOSER_INSERT_BYTES {
      return Err(HostError::LimitExceeded);
   }
   if crate::actions::composer_insert(text, focus) {
      Ok(())
   } else {
      Err(HostError::Unavailable)
   }
}

/// Inserts a validated `<@user_id>` mention into Discord's visible composer.
pub(crate) fn composer_mention(
   _plugin_id: &str,
   channel_id: &str,
   user_id: &str,
) -> Result<(), HostError> {
   if !is_valid_snowflake(channel_id) || !is_valid_snowflake(user_id) {
      return Err(HostError::InvalidArgument);
   }
   let ch = channel_id
      .parse::<u64>()
      .map_err(|_| HostError::InvalidArgument)?;
   let uid = user_id
      .parse::<u64>()
      .map_err(|_| HostError::InvalidArgument)?;
   if crate::actions::composer_mention(ch, uid) {
      Ok(())
   } else {
      Err(HostError::Unavailable)
   }
}

pub(crate) fn should_sync_picker_hooks(
   was_gif: bool,
   was_sticker: bool,
   now_gif: bool,
   now_sticker: bool,
) -> bool {
   (!was_gif && now_gif) || (!was_sticker && now_sticker)
}

/// Sets or clears GIF/sticker picker send interception flags for `plugin_id`.
pub(crate) fn set_picker_send_policy(
   plugin_id: &str,
   intercept_gif: bool,
   intercept_sticker: bool,
) -> Result<(), HostError> {
   let newly_enabled = {
      let mut st = state::lock_state();
      let was_gif = state::wants_gif_picker();
      let was_sticker = state::wants_sticker_picker();
      if !intercept_gif && !intercept_sticker {
         st.picker_policies.remove(plugin_id);
      } else {
         st.picker_policies
            .insert(plugin_id.to_owned(), (intercept_gif, intercept_sticker));
      }
      state::publish_flags(&st);
      should_sync_picker_hooks(
         was_gif,
         was_sticker,
         state::wants_gif_picker(),
         state::wants_sticker_picker(),
      )
   };
   if newly_enabled {
      state::mark_io_dirty(state::IO_DIRTY_BUS_RESYNC);
   }
   Ok(())
}

/// Sets or clears a push-based upload filename policy for `plugin_id`.
pub(crate) fn set_upload_filename_policy(
   plugin_id: &str,
   policy: Option<&UploadFilenamePolicy>,
) -> Result<(), HostError> {
   let validated = match policy {
      Some(p) => {
         let mut norm = validate_upload_filename_policy(p)?;
         if !norm.consistent_name.is_empty() {
            let strict = ui_bridge::sanitize_upload_filename_strict(&norm.consistent_name)
               .ok_or(HostError::InvalidArgument)?;
            if strict != norm.consistent_name {
               return Err(HostError::InvalidArgument);
            }
            norm.consistent_name = strict;
         }
         Some(norm)
      },
      None => None,
   };
   let newly_enabled = {
      let mut st = state::lock_state();
      let was = state::has_upload_filename_hook();
      match validated {
         Some(p) => {
            st.upload_policies.insert(plugin_id.to_owned(), p);
         },
         None => {
            st.upload_policies.remove(plugin_id);
         },
      }
      state::publish_flags(&st);
      !was && state::has_upload_filename_hook()
   };
   if newly_enabled {
      state::mark_io_dirty(state::IO_DIRTY_BUS_RESYNC);
   }
   Ok(())
}

/// Enables or disables the guest upload filename rewrite callback for
/// `plugin_id`.
pub(crate) fn set_upload_filename_callback(
   plugin_id: &str,
   enabled: bool,
) -> Result<(), HostError> {
   let newly_enabled = {
      let mut st = state::lock_state();
      let was = state::has_upload_filename_hook();
      if enabled {
         st.upload_callbacks.insert(plugin_id.to_owned());
      } else {
         st.upload_callbacks.remove(plugin_id);
      }
      state::publish_flags(&st);
      !was && state::has_upload_filename_hook()
   };
   if newly_enabled {
      state::mark_io_dirty(state::IO_DIRTY_BUS_RESYNC);
   }
   Ok(())
}

/// What a plugin gets to know about the answer to its request. An answer that
/// refuses is an answer too, with the status and the words of Discord. Only
/// without one, and with one that is too long, there is an error.
pub(super) fn rest_answer(res: Result<ApiResponse, RestError>) -> Result<RestResponse, HostError> {
   let refused = |status_code: u16, body: serde_json::Value| {
      RestResponse {
         status_code,
         body_json: body.to_string(),
      }
   };
   match res {
      Ok(resp) if resp.body.len() > MAX_REST_RESPONSE_BYTES => Err(HostError::LimitExceeded),
      Ok(resp) => {
         String::from_utf8(resp.body)
            .map(|body_json| {
               RestResponse {
                  status_code: resp.status,
                  body_json,
               }
            })
            .map_err(|_| HostError::Internal)
      },
      Err(RestError::Api {
         code,
         message,
         status,
      }) => Ok(refused(status, json!({ "code": code, "message": message }))),
      Err(RestError::Status(status, text)) => Ok(refused(status, json!({ "message": text }))),
      Err(RestError::RateLimited { retry_after }) => {
         Ok(refused(429, json!({ "retry_after": retry_after })))
      },
      Err(RestError::Transport) => Err(HostError::Internal),
   }
}

/// Executes a typed allowlisted Discord REST request via `actions::rest` (which
/// runs with `SUPPRESS_REST_OBSERVE`), returning `Unavailable` when the native
/// REST client is unavailable (e.g. Linux).
pub(crate) fn rest_send(plugin_id: &str, route: &RestRoute) -> Result<u64, HostError> {
   let normalized = validate_rest_route(route)?;
   let (method, path, body) = rest_store_bridge::build_rest_request(&normalized)?;
   let (req_id, cancelled) = state::alloc_request(plugin_id, RequestKind::Rest)?;
   let pid = plugin_id.to_owned();
   let wanted = match normalized {
      RestRoute::GetMessage(m) => Some(m.message_id),
      _ => None,
   };

   let queued = crate::actions::rest(method, &path, body, move |res| {
      if cancelled.load(Ordering::Acquire) || !state::finish_request(req_id, &pid) {
         return;
      }
      let answer = rest_answer(res).map(|resp| {
         match &wanted {
            Some(id) => rest_store_bridge::pick_message(id, resp),
            None => resp,
         }
      });
      state::dispatch_rest_response(&pid, req_id, answer);
   });
   if !queued {
      state::abort_request(req_id);
      return Err(HostError::Unavailable);
   }
   Ok(req_id)
}

/// Cancels an in-flight request owned by `plugin_id`.
pub(crate) fn cancel_request(plugin_id: &str, req_id: u64) -> Result<(), HostError> {
   state::cancel_request(plugin_id, req_id)
}

/// Updates `plugin_id`'s REST response observation bitmask, syncs the combined
/// union mask into `rest_intercept`, and starts/stops the lazy cross-OS
/// drainer.
pub(crate) fn subscribe_rest_responses(
   plugin_id: &str,
   classes: &[RestInterceptClass],
) -> Result<(), HostError> {
   if classes.len() > MAX_REST_INTERCEPT_CLASSES {
      return Err(HostError::LimitExceeded);
   }
   let mask = classes.iter().fold(0u32, |acc, &c| {
      acc | rest_store_bridge::rest_intercept_class_bit(c)
   });
   let (prev_combined, combined) = {
      let mut st = state::lock_state();
      if mask == 0 {
         st.rest_subscriptions.remove(plugin_id);
      } else {
         st.rest_subscriptions.insert(plugin_id.to_owned(), mask);
      }
      let prev_combined = state::subscribed_rest_classes();
      let combined = state::publish_flags(&st);
      (prev_combined, combined)
   };
   if combined != prev_combined {
      state::mark_io_dirty(state::IO_DIRTY_REST_SYNC);
   }
   Ok(())
}

/// Validates a Discord CDN attachment URL.
pub(crate) fn is_valid_attachment_url(url: &str) -> bool {
   attachment_fetch::is_valid_attachment_url(url)
}

/// Fetches a Discord CDN attachment URL (bounded `<= 512 KiB`, SSRF-safe).
pub(crate) fn fetch_attachment(plugin_id: &str, url: &str) -> Result<u64, HostError> {
   attachment_fetch::fetch_attachment(plugin_id, url)
}

/// Schedules declarative read-locked Discord store snapshot queries via
/// `actions::read`.
pub(crate) fn store_read(plugin_id: &str, queries: &[StoreQuery]) -> Result<u64, HostError> {
   if queries.len() > MAX_STORE_READ_BATCH {
      return Err(HostError::LimitExceeded);
   }
   validate_store_queries(queries)?;
   let (req_id, cancelled) = state::alloc_request(plugin_id, RequestKind::StoreRead)?;
   let pid = plugin_id.to_owned();
   let owned_queries = queries.to_vec();

   let queued = crate::actions::read(
      move |view| rest_store_bridge::snapshot_store_queries(view, &owned_queries),
      move |res| {
         if cancelled.load(Ordering::Acquire) || !state::finish_request(req_id, &pid) {
            return;
         }
         let mapped = match res {
            Some(raw) => rest_store_bridge::serialize_store_snapshots(raw),
            None => Err(HostError::Unavailable),
         };
         state::dispatch_store_response(&pid, req_id, mapped);
      },
   );
   if !queued {
      state::abort_request(req_id);
      return Err(HostError::Unavailable);
   }
   Ok(req_id)
}
