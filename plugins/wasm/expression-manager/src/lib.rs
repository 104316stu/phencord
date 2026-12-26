//! WASM `@0.3.0` port of `ExpressionManager` (`expressionManager`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod commands;
mod decode;
mod decode_gateway;
mod handlers;
mod messages;

use cache::ExpressionCache;
pub use commands::{
   CONFIRM_DELETE_CHORD,
   DELETE_CONFIRM_WINDOW_MS,
   EXPR_CMD_PANEL_ID,
   PendingDelete,
   build_clone_emoji_cmd,
   build_delete_emoji_cmd,
   build_delete_sticker_cmd,
   build_list_guild_emojis_cmd,
   build_list_guild_stickers_cmd,
   build_rename_emoji_cmd,
   build_rename_sticker_cmd,
   derive_clone_emoji_name,
   parse_channel_guild_id,
   validate_emoji_name,
   validate_sticker_name,
   validate_sticker_tags,
};
pub use decode::{
   CachedExpression,
   ExpressionKind,
   ExpressionUrl,
   MAX_EMOJIS_PER_GUILD,
   MAX_STICKERS_PER_GUILD,
   MAX_TOAST_BYTES,
   truncate_utf8,
   validate_expression_cdn_url,
   validate_snowflake,
};
use decode::{
   parse_guild_delete,
   parse_guild_expressions,
   parse_ready_guild_expressions,
};
use messages::{
   MessageCache,
   MessagePayload,
};
use phencord_sdk::{
   Cx,
   CxV2,
   DynamicMenuItem,
   GatewayEvent,
   HostError,
   KeybindEvent,
   MenuKind,
   MenuTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   StoreQuery,
   StoreSnapshotEntry,
   ToastKind,
   Verdict,
};

pub const ITEM_COPY_LINK: &str = "phencord-em-copy-link";
pub const ITEM_OPEN_IMAGE: &str = "phencord-em-open-image";
pub const ITEM_DOWNLOAD: &str = "phencord-em-download";
pub const ITEM_CLONE_EMOJI: &str = "phencord-em-clone-emoji";
pub const ITEM_RENAME_EMOJI: &str = "phencord-em-rename-emoji";
pub const ITEM_DELETE_EMOJI: &str = "phencord-em-delete-emoji";
pub const ITEM_RENAME_STICKER: &str = "phencord-em-rename-sticker";
pub const ITEM_DELETE_STICKER: &str = "phencord-em-delete-sticker";

/// Honest settings backed by live host capabilities (no unimplemented `recents`
/// or multipart sticker-clone controls).
#[derive(Clone, Debug, PartialEq, Eq, phencord_sdk::Settings)]
pub struct ExpressionManagerSettings {
   #[setting(
      key = "editAndDelete",
      label = "Edit And Delete",
      description = "Offer to clone emoji, and to rename or delete emoji and stickers, when you right-click a message",
      default = true
   )]
   pub edit_and_delete: bool,

   #[setting(
      key = "stickerCopyAndOpen",
      label = "Sticker Copy And Open",
      description = "Offer to copy the link of a sticker and open its picture when you right-click a message",
      default = true
   )]
   pub sticker_copy_and_open: bool,

   #[setting(
      key = "cloneGuildId",
      label = "Clone Guild ID",
      description = "ID of the server that gets cloned emoji. Empty means the server you have open.",
      default = "",
      placeholder = "123456789012345678"
   )]
   pub clone_guild_id: String,

   #[setting(
      key = "cloneEmojiName",
      label = "Clone Emoji Name",
      description = "Name for cloned emoji, 2 to 32 letters, numbers or underscores. Empty keeps the old name.",
      default = "",
      placeholder = "my_emoji"
   )]
   pub clone_emoji_name: String,

   #[setting(
      key = "renameValue",
      label = "Rename Value",
      description = "New name for an emoji or sticker that you rename from the right-click menu, at least 2 characters",
      default = "",
      placeholder = "new_name"
   )]
   pub rename_value: String,

   #[setting(
      key = "stickerTagsValue",
      label = "Sticker Tags Value",
      description = "Emoji or words that help find a sticker, set when you rename it. Empty keeps the old ones.",
      default = "",
      placeholder = "😀"
   )]
   pub sticker_tags_value: String,
}

impl Default for ExpressionManagerSettings {
   fn default() -> Self {
      Self {
         edit_and_delete:       true,
         sticker_copy_and_open: true,
         clone_guild_id:        String::new(),
         clone_emoji_name:      String::new(),
         rename_value:          String::new(),
         sticker_tags_value:    String::new(),
      }
   }
}

#[phencord_sdk::plugin_v2(
    id = "expressionManager",
    name = "ExpressionManager",
    description = "Adds options to the right-click menu of a message that clone its emoji to your server and save, rename or delete its emoji and stickers",
    authors = ["aerosstube"],
    tags = ["Emotes", "Servers"],
    default_enabled = false,
    requires_restart = false,
    deps = [],
    needs = [Gateway, IncomingMessage, Notifications, Time],
    needs_v2 = [
        ContextMenus,
        OpenUrl,
        ClipboardWrite,
        DownloadsWrite,
        DiscordRestWrite,
        SettingsPanelSnapshot,
        Keybind,
        Navigation,
        DiscordStoreRead,
    ],
    gateway_events = ["READY", "GUILD_CREATE", "GUILD_UPDATE", "GUILD_DELETE"],
    hooks = [GatewayEvent, IncomingMessage, MenuContributor, AsyncCallbacks, Keybind],
)]
#[derive(Debug, Default)]
pub struct ExpressionManager {
   pub(crate) enabled:               bool,
   pub(crate) sticker_copy_and_open: bool,
   pub(crate) edit_and_delete:       bool,
   pub(crate) clone_guild_id:        String,
   pub(crate) clone_emoji_name:      String,
   pub(crate) rename_value:          String,
   pub(crate) sticker_tags_value:    String,
   pub(crate) active_guild_id:       Option<String>,
   pub(crate) pending_visible_req:   Option<u64>,
   pub(crate) pending_store_req:     Option<u64>,
   pub(crate) pending_clone:         Option<(String, String)>,
   pub(crate) pending_delete:        Option<PendingDelete>,
   pub(crate) cache:                 ExpressionCache,
   pub(crate) messages:              MessageCache,
}

impl ExpressionManager {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }

   pub fn cached_guild_count(&self) -> usize {
      self.cache.guild_count()
   }

   pub fn cached_expression_count(&self) -> usize {
      self.cache.expression_count()
   }

   pub fn cached_expression(&self, id: &str) -> Option<&CachedExpression> {
      self.cache.get(id)
   }

   pub fn active_guild_id(&self) -> Option<&str> {
      self.active_guild_id.as_deref()
   }

   pub fn pending_delete(&self) -> Option<&PendingDelete> {
      self.pending_delete.as_ref()
   }
}

impl Plugin for ExpressionManager {
   type Settings = ExpressionManagerSettings;

   fn manifest() -> PluginManifest {
      ExpressionManager::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ExpressionManager {
   fn manifest_v2() -> PluginManifestV2 {
      ExpressionManager::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui_tap()
         .register_menu_contributor(&[MenuKind::Message, MenuKind::ExpressionPicker])?;
      let s = cx.settings().clone();
      self.sticker_copy_and_open = s.sticker_copy_and_open;
      self.edit_and_delete = s.edit_and_delete;
      self.clone_guild_id = s.clone_guild_id;
      self.clone_emoji_name = s.clone_emoji_name;
      self.rename_value = s.rename_value;
      self.sticker_tags_value = s.sticker_tags_value;
      self.active_guild_id = None;
      self.pending_visible_req = None;
      self.pending_store_req = None;
      self.pending_clone = None;
      self.pending_delete = None;
      self.cache.clear();
      self.messages.clear();
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.active_guild_id = None;
      self.clear_pending_clone(cx);
      self.pending_delete = None;
      self.cache.clear();
      self.messages.clear();
      let _ = cx.keybinds().set_keybinds(&[]);
      let _ = cx.ui_tap().unregister_menu_contributors();
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      match (key, value) {
         ("stickerCopyAndOpen", SettingValue::Bool(v)) => self.sticker_copy_and_open = *v,
         ("editAndDelete", SettingValue::Bool(v)) => {
            self.edit_and_delete = *v;
            if !*v {
               self.pending_delete = None;
               self.clear_pending_clone(cx);
               let _ = cx.keybinds().set_keybinds(&[]);
            }
         },
         ("cloneGuildId", SettingValue::String(v)) => self.clone_guild_id = v.clone(),
         ("cloneEmojiName", SettingValue::String(v)) => self.clone_emoji_name = v.clone(),
         ("renameValue", SettingValue::String(v)) => self.rename_value = v.clone(),
         ("stickerTagsValue", SettingValue::String(v)) => self.sticker_tags_value = v.clone(),
         _ => {},
      }
   }

   fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      match event.name.as_str() {
         "READY" => {
            for parsed in parse_ready_guild_expressions(&event.payload_json) {
               self.cache.insert_guild(parsed.guild_id, parsed.expressions);
            }
         },
         "GUILD_CREATE" | "GUILD_UPDATE" => {
            if let Some(parsed) = parse_guild_expressions(&event.payload_json) {
               self.cache.insert_guild(parsed.guild_id, parsed.expressions);
            }
         },
         "GUILD_DELETE" => {
            if let Some(gid) = parse_guild_delete(&event.payload_json) {
               self.cache.remove_guild(&gid);
            }
         },
         _ => {},
      }
   }

   fn on_incoming_message_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if self.enabled {
         if let Ok(msg) = serde_json::from_str::<MessagePayload>(payload_json) {
            self.messages.record(&msg);
         }
      }
      Verdict::Pass
   }

   fn on_visible_channel(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      channel_id: Option<&str>,
   ) {
      if !self.enabled || self.pending_visible_req != Some(req_id) {
         return;
      }
      self.pending_visible_req = None;
      let Some(cid) = channel_id.and_then(validate_snowflake) else {
         self.active_guild_id = None;
         if self.pending_clone.take().is_some() {
            Self::toast(
               cx,
               "Open a server channel or set Clone Guild ID",
               ToastKind::Failure,
            );
         }
         return;
      };
      if let Ok(store_req) = cx.rest().store_read(&[StoreQuery::Channel(cid.to_owned())]) {
         self.pending_store_req = Some(store_req);
      } else if self.pending_clone.take().is_some() {
         Self::toast(
            cx,
            "Open a server channel or set Clone Guild ID",
            ToastKind::Failure,
         );
      }
   }

   fn on_store_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      if !self.enabled || self.pending_store_req != Some(req_id) {
         return;
      }
      self.pending_store_req = None;
      self.active_guild_id = res
         .ok()
         .and_then(|entries| entries.first())
         .filter(|e| e.found)
         .and_then(|e| e.snapshot_json.as_deref())
         .and_then(parse_channel_guild_id);
      if let Some((name, url)) = self.pending_clone.take() {
         let Some(guild_id) = self.active_guild_id.as_deref().and_then(validate_snowflake) else {
            Self::toast(
               cx,
               "Open a server channel or set Clone Guild ID",
               ToastKind::Failure,
            );
            return;
         };
         let Some(cmd) = build_clone_emoji_cmd(guild_id, &name, &url) else {
            Self::toast(cx, "Invalid emoji clone request", ToastKind::Failure);
            return;
         };
         Self::send_cmd(cx, &cmd, &format!("Cloning emoji :{name}:"));
      }
   }

   fn on_keybind(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &KeybindEvent) {
      if !self.enabled
         || !self.edit_and_delete
         || ev.chord != CONFIRM_DELETE_CHORD
         || ev.gesture_token == 0
      {
         return;
      }
      let Some(pending) = self.pending_delete.take() else {
         return;
      };
      let _ = cx.keybinds().set_keybinds(&[]);
      let now_ms = cx.time().now_ms().unwrap_or(u64::MAX);
      if !pending.is_fresh(now_ms) {
         Self::toast(cx, "Delete confirmation expired", ToastKind::Failure);
         return;
      }
      let (cmd, label) = match pending.kind {
         ExpressionKind::Emoji => {
            (
               build_delete_emoji_cmd(&pending.guild_id, &pending.id, ev.gesture_token),
               "Deleting guild emoji",
            )
         },
         ExpressionKind::Sticker => {
            (
               build_delete_sticker_cmd(&pending.guild_id, &pending.id, ev.gesture_token),
               "Deleting guild sticker",
            )
         },
      };
      let Some(cmd_json) = cmd else {
         Self::toast(cx, "Invalid delete request", ToastKind::Failure);
         return;
      };
      Self::send_cmd(cx, &cmd_json, label);
   }

   fn build_menu_items(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      self.build_menu_items_inner(target)
   }

   fn on_menu_click(
      &mut self,
      cx: &mut CxV2<'_, ExpressionManagerSettings>,
      item_id: &str,
      target: &MenuTarget,
   ) {
      self.handle_menu_click(cx, item_id, target);
   }
}

#[cfg(test)] mod tests;
#[cfg(test)] mod tests_messages;
