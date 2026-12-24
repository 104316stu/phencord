//! Host-side dispatch entrypoints for `wasm_v2_io` (`ui_tap`, menus, picker
//! send, and upload filename rewriting).

#![forbid(unsafe_code)]
// Glue entrypoints consumed by `wasm_bridge` after Stage 0C-1 merges.
#![cfg_attr(not(test), allow(dead_code))]

use std::sync::Once;

use phencord_sdk::{
   MenuRowPlace,
   MenuRowStyle,
   types::UiActionEvent,
   types_v2_rest::{
      PickerSendEvent,
      PickerVerdict,
   },
   types_v2_ui::{
      DynamicMenuItem,
      UiMouseEvent,
      UiNodeSnapshot,
      UiOp,
      UiTextOp,
      UiTextSnapshot,
   },
};
use phencord_wasm_host::{
   security_v2::MAX_COMPOSER_INSERT_BYTES,
   security_v2_ops::{
      validate_and_bound_ui_ops,
      validate_and_bound_ui_text_ops,
   },
   security_v2_validate::is_valid_dynamic_menu_item,
};

use super::{
   state,
   ui_bridge,
};
use crate::plugins::api::{
   MOD_ALT,
   MOD_CTRL,
   MOD_PLATFORM,
   MOD_SHIFT,
   UiAction,
   menus::{
      MenuItemSpec,
      MenuPlace,
      MenuTarget as HostMenuTarget,
   },
};

const MAX_DYNAMIC_MENU_ITEMS_PER_PLUGIN: usize = 16;

/// Returns matching `(plugin_id, target_index)` pairs for a laid-out `Div`.
pub(crate) fn match_ui_targets(
   id_name: Option<&str>,
   automation: Option<&str>,
   label: Option<&str>,
   ancestors: &[(Option<&str>, Option<&str>, Option<&str>)],
) -> Vec<(String, u16)> {
   let mut matches = Vec::new();
   let st = state::lock_state();
   for (plugin_id, targets) in &st.ui_targets {
      for (idx, target) in targets.iter().enumerate() {
         if ui_bridge::matches_ui_target(target, id_name, automation, label, ancestors) {
            matches.push((plugin_id.clone(), u16::try_from(idx).unwrap_or(u16::MAX)));
         }
      }
   }
   matches
}

/// Invokes the registered `on_ui` callback and validates/bounds returned ops.
pub(crate) fn dispatch_on_ui(
   plugin_id: &str,
   snap: &UiNodeSnapshot,
   frame_ops_used: &mut usize,
) -> Vec<UiOp> {
   let Some(cb) = state::callbacks().on_ui else {
      return Vec::new();
   };
   let allow_mouse = state::plugin_allows_ui_mouse(plugin_id);
   let ops = cb(plugin_id, snap);
   validate_and_bound_ui_ops(ops, allow_mouse, frame_ops_used).unwrap_or_else(|err| {
      static FIRST: Once = Once::new();
      FIRST.call_once(|| {
         log::warn!(
            "wasm_v2_io: left out what `{plugin_id}` draws, {frame_ops_used} operations in this frame: {err:?}"
         );
      });
      Vec::new()
   })
}

/// Invokes the registered `on_ui_text` callback and validates/bounds returned
/// text ops.
pub(crate) fn dispatch_on_ui_text(plugin_id: &str, snap: &UiTextSnapshot) -> Vec<UiTextOp> {
   let Some(cb) = state::callbacks().on_ui_text else {
      return Vec::new();
   };
   let ops = cb(plugin_id, snap);
   validate_and_bound_ui_text_ops(ops).unwrap_or_default()
}

/// Mints a CSPRNG `GestureToken` only for real pointer events targeting a
/// plugin holding `GrantV2::MessageActions`, injecting `"gesture_token"` into
/// `payload_json` without touching `wit/`. Fails closed (no token minted) on
/// synthetic/keyboard clicks, missing grant, non-object JSON, or CSPRNG error.
fn inject_gesture_token(
   existing: Option<&str>,
   plugin_id: &str,
   trusted_pointer: bool,
) -> (Option<String>, Option<u64>) {
   if !trusted_pointer || !state::plugin_allows_message_actions(plugin_id) {
      return (existing.map(str::to_owned), None);
   }
   let mut obj = match existing {
      None => serde_json::Map::new(),
      Some(raw) => {
         match serde_json::from_str::<serde_json::Value>(raw) {
            Ok(serde_json::Value::Object(map)) => map,
            _ => return (Some(raw.to_owned()), None),
         }
      },
   };
   let Some(token) = crate::native_input::keybinds::mint_gesture_token(plugin_id) else {
      return (existing.map(str::to_owned), None);
   };
   if token.0 == 0 {
      return (existing.map(str::to_owned), None);
   }
   obj.insert("gesture_token".to_owned(), serde_json::Value::from(token.0));
   (
      Some(serde_json::Value::Object(obj).to_string()),
      Some(token.0),
   )
}

/// Dispatches a button or mouse listener attached by a WASM plugin.
/// `ActionKind::UiAction` slots (`Button`/`IconButton`) route directly to
/// `on_ui_action` without requiring `GrantV2::UiTapMouse`;
/// `ActionKind::UiMouse` slots (`AttachClick`/`AttachMouseDown`) enforce mouse
/// grant and return `UiMouseVerdict::stop_propagation`.
pub(crate) fn dispatch_ui_action(action: UiAction) -> bool {
   let Some(slot) = state::lookup_mouse_action(action.arg) else {
      return false;
   };
   match slot.kind {
      state::ActionKind::UiAction => {
         let shift = (action.modifiers & MOD_SHIFT) != 0;
         if crate::gpui::chat_button_clicked(&slot.plugin_id, &slot.action_id, shift) {
            return false;
         }
         if let Some(cb) = state::callbacks().on_ui_action {
            let ev = UiActionEvent {
               action_id:    slot.action_id,
               target_id:    slot.target_id,
               payload_json: slot.payload_json,
            };
            cb(&slot.plugin_id, &ev);
         }
         false
      },
      state::ActionKind::UiMouse => {
         if !state::plugin_allows_ui_mouse(&slot.plugin_id) {
            return false;
         }
         let Some(cb) = state::callbacks().on_ui_mouse_action else {
            return false;
         };
         let (payload_json, minted_token) = inject_gesture_token(
            slot.payload_json.as_deref(),
            &slot.plugin_id,
            action.trusted_pointer,
         );
         struct TokenScopeGuard<'a> {
            plugin_id: &'a str,
            token:     Option<u64>,
         }
         impl Drop for TokenScopeGuard<'_> {
            fn drop(&mut self) {
               if let Some(tok) = self.token {
                  let _ = crate::native_input::keybinds::consume_gesture_token(self.plugin_id, tok);
               }
            }
         }
         let _tok_guard = TokenScopeGuard {
            plugin_id: &slot.plugin_id,
            token:     minted_token,
         };
         let ev = UiMouseEvent {
            action_id: slot.action_id,
            target_id: slot.target_id,
            button: slot.button,
            phase: slot.phase,
            shift: (action.modifiers & MOD_SHIFT) != 0,
            ctrl: (action.modifiers & MOD_CTRL) != 0,
            alt: (action.modifiers & MOD_ALT) != 0,
            meta: (action.modifiers & MOD_PLATFORM) != 0,
            payload_json,
            clicks: action.clicks,
         };
         cb(&slot.plugin_id, &ev).stop_propagation
      },
   }
}

/// Collects validated `MenuItemSpec` entries contributed by active WASM plugins
/// for `host_target`.
pub(crate) fn collect_menu_items(host_target: &HostMenuTarget) -> Vec<MenuItemSpec> {
   let Some(wit_target) = ui_bridge::host_menu_target_to_wit(host_target) else {
      return Vec::new();
   };
   let Some(build_cb) = state::callbacks().build_menu_items else {
      return Vec::new();
   };
   let plugin_ids: Vec<String> = {
      let st = state::lock_state();
      st.menu_contributors
         .iter()
         .filter(|(_, kinds)| kinds.contains(&wit_target.kind))
         .map(|(id, _)| id.clone())
         .collect()
   };
   let mut out = Vec::new();
   for pid in plugin_ids {
      let items: Vec<DynamicMenuItem> = build_cb(&pid, &wit_target);
      let first = out.len();
      for item in items.into_iter().take(MAX_DYNAMIC_MENU_ITEMS_PER_PLUGIN) {
         if !is_valid_dynamic_menu_item(&item) || item.disabled {
            continue;
         }
         let click_pid = pid.clone();
         let click_item_id = item.item_id.clone();
         let click_kind = wit_target.kind;
         let mut spec = MenuItemSpec::new(item.item_id, item.label, None, move |target| {
            if !state::is_menu_contributor_active(&click_pid, click_kind) {
               return;
            }
            if let (Some(click_cb), Some(wt)) = (
               state::callbacks().on_menu_click,
               ui_bridge::host_menu_target_to_wit(&target),
            ) {
               click_cb(&click_pid, &click_item_id, &wt);
            }
         });
         if item.danger {
            spec = spec.danger();
         }
         let style = MenuRowStyle::decode(item.sublabel.as_deref());
         add_menu_row(&mut out, first, spec, style);
      }
   }
   out
}

/// Adds a row to `rows`, or to the submenu it belongs in. The rows from `first`
/// on are of the same plugin.
fn add_menu_row(
   rows: &mut Vec<MenuItemSpec>,
   first: usize,
   mut row: MenuItemSpec,
   style: MenuRowStyle,
) {
   let icon = |name: Option<String>| name.as_deref().and_then(crate::gpui::icon_name);
   row.icon = icon(style.icon);
   row.without = style.without;
   let place = match style.place {
      MenuRowPlace::End => MenuPlace::End,
      MenuRowPlace::Before(anchors) => MenuPlace::Before(anchors),
      MenuRowPlace::After(anchors) => MenuPlace::After(anchors),
      MenuRowPlace::GroupEnd(anchors) => MenuPlace::GroupEnd(anchors),
      MenuRowPlace::BeforeLastGroup => MenuPlace::BeforeLastGroup,
   };
   let Some(parent) = style.parent else {
      rows.push(row.at(place));
      return;
   };
   let known = rows[first..]
      .iter_mut()
      .find(|r| !r.children.is_empty() && r.id == parent.id);
   if let Some(submenu) = known {
      submenu.children.push(row);
      return;
   }
   let mut submenu =
      MenuItemSpec::new(parent.id, parent.label, icon(parent.icon), |_| {}).at(place);
   submenu.children.push(row);
   rows.push(submenu);
}

/// Evaluates picker send interception across registered WASM plugins.
pub(crate) fn eval_picker_send(ev: &PickerSendEvent) -> PickerVerdict {
   let want_gif = matches!(ev, PickerSendEvent::GifUrl(_));
   let plugin_ids: Vec<String> = {
      let st = state::lock_state();
      st.picker_policies
         .iter()
         .filter(|&(_, &(g, s))| if want_gif { g } else { s })
         .map(|(id, _)| id.clone())
         .collect()
   };
   if plugin_ids.is_empty() {
      return PickerVerdict::Pass;
   }
   let Some(cb) = state::callbacks().on_picker_send else {
      return PickerVerdict::Pass;
   };
   for pid in plugin_ids {
      match cb(&pid, ev) {
         PickerVerdict::Pass => {},
         PickerVerdict::InsertIntoComposer(text) if text.len() <= MAX_COMPOSER_INSERT_BYTES => {
            return PickerVerdict::InsertIntoComposer(text);
         },
         PickerVerdict::InsertIntoComposer(_) => {
            log::warn!(
               "wasm_v2_io: plugin `{pid}` returned oversized InsertIntoComposer, failing open to Pass"
            );
         },
         PickerVerdict::Block => {
            return PickerVerdict::Block;
         },
      }
   }
   PickerVerdict::Pass
}

/// Rewrites an upload filename using enabled WASM guest callback or push
/// policy, always sanitizing output through `sanitize_upload_filename_strict`.
pub(crate) fn rewrite_upload_filename(original: &str) -> Option<String> {
   let (callback_ids, push_policy) = {
      let st = state::lock_state();
      let cbs: Vec<String> = st.upload_callbacks.iter().cloned().collect();
      let policy = st
         .upload_policies
         .values()
         .find(|p| p.anonymise_by_default)
         .cloned();
      (cbs, policy)
   };
   if !callback_ids.is_empty() {
      if let Some(cb) = state::callbacks().rewrite_upload_name {
         for pid in callback_ids {
            if let Some(next) = cb(&pid, original) {
               if let Some(sanitized) = ui_bridge::sanitize_upload_filename_strict(&next) {
                  return Some(sanitized);
               }
            }
         }
      }
   }
   push_policy.and_then(|p| ui_bridge::apply_upload_filename_policy(&p, original))
}

#[cfg(test)]
mod tests {
   use phencord_sdk::MenuRow;

   use super::*;

   fn add(rows: &mut Vec<MenuItemSpec>, first: usize, row: MenuRow) {
      let item = row.build();
      let style = MenuRowStyle::decode(item.sublabel.as_deref());
      let spec = MenuItemSpec::new(item.item_id, item.label, None, |_| {});
      add_menu_row(rows, first, spec, style);
   }

   #[test]
   fn rows_of_one_submenu_share_a_parent_within_their_plugin() {
      let engine = |id: &str| {
         MenuRow::new(id, id)
            .after(&["copy-native-link"])
            .in_submenu("search", "Search", None)
      };
      let mut rows = Vec::new();
      add(&mut rows, 0, engine("a"));
      add(
         &mut rows,
         0,
         MenuRow::new("alone", "Alone").group_end(&["privacy"]),
      );
      add(&mut rows, 0, engine("b"));
      // The next plugin starts at 2 and has a submenu of its own.
      add(&mut rows, 2, engine("c"));
      let shape: Vec<(&str, usize)> = rows
         .iter()
         .map(|row| (row.id.as_str(), row.children.len()))
         .collect();
      assert_eq!(shape, [("search", 2), ("alone", 0), ("search", 1)]);
      assert_eq!(rows[0].label, "Search");
      assert_eq!(
         rows[0].place,
         MenuPlace::After(vec!["copy-native-link".to_owned()])
      );
      assert_eq!(rows[0].children[1].id, "b");
      assert_eq!(
         rows[1].place,
         MenuPlace::GroupEnd(vec!["privacy".to_owned()])
      );
   }
}
