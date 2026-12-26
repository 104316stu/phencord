//! Context-menu command handlers and guild expression action helpers for
//! [`ExpressionManager`].

#![forbid(unsafe_code)]

use phencord_sdk::{
   CxV2,
   DynamicMenuItem,
   HostError,
   MenuKind,
   MenuTarget,
   ToastKind,
};

use crate::{
   ExpressionManager,
   ExpressionManagerSettings,
   ITEM_CLONE_EMOJI,
   ITEM_COPY_LINK,
   ITEM_DELETE_EMOJI,
   ITEM_DELETE_STICKER,
   ITEM_DOWNLOAD,
   ITEM_OPEN_IMAGE,
   ITEM_RENAME_EMOJI,
   ITEM_RENAME_STICKER,
   commands::{
      CONFIRM_DELETE_CHORD,
      EXPR_CMD_PANEL_ID,
      PendingDelete,
      build_clone_emoji_cmd,
      build_rename_emoji_cmd,
      build_rename_sticker_cmd,
      derive_clone_emoji_name,
      validate_emoji_name,
      validate_sticker_name,
      validate_sticker_tags,
   },
   decode::{
      CachedExpression,
      ExpressionKind,
      ExpressionUrl,
      MAX_TOAST_BYTES,
      truncate_utf8,
      validate_expression_cdn_url,
      validate_snowflake,
   },
};

impl ExpressionManager {
   pub(crate) fn resolve_target(&self, target: &MenuTarget) -> Option<ExpressionUrl> {
      match target.kind {
         MenuKind::ExpressionPicker => {
            if let Some(expr) = target.url.as_deref().and_then(validate_expression_cdn_url) {
               return Some(expr);
            }
            let id = target.message_id.as_deref().and_then(validate_snowflake)?;
            self.cache.get(id).map(CachedExpression::canonical_url)
         },
         MenuKind::Message => {
            match self.message_expressions(target) {
               [only] => Some(only.canonical_url()),
               _ => None,
            }
         },
         _ => None,
      }
   }

   /// The emoji and stickers inside the message whose menu is open.
   fn message_expressions(&self, target: &MenuTarget) -> &[CachedExpression] {
      if target.kind != MenuKind::Message {
         return &[];
      }
      target
         .message_id
         .as_deref()
         .map_or(&[], |id| self.messages.get(id))
   }

   /// A message with several emoji offers to clone each of them.
   fn clone_items(&self, target: &MenuTarget) -> Vec<DynamicMenuItem> {
      if !self.edit_and_delete {
         return Vec::new();
      }
      self
         .message_expressions(target)
         .iter()
         .filter(|e| e.kind == ExpressionKind::Emoji)
         .map(|e| {
            let name = e.name.as_deref().unwrap_or("emoji");
            Self::menu_item(
               &format!("{ITEM_CLONE_EMOJI}:{}", e.id),
               &format!("Clone :{name}: to Server"),
               false,
            )
         })
         .collect()
   }

   pub(crate) fn allow_copy_open(&self, kind: ExpressionKind) -> bool {
      kind != ExpressionKind::Sticker || self.sticker_copy_and_open
   }

   pub(crate) fn target_guild_for_clone(&self, target: &MenuTarget) -> Option<String> {
      validate_snowflake(&self.clone_guild_id)
         .or_else(|| target.guild_id.as_deref().and_then(validate_snowflake))
         .map(str::to_owned)
   }

   pub(crate) fn toast(cx: &mut CxV2<'_, ExpressionManagerSettings>, body: &str, kind: ToastKind) {
      let clamped = truncate_utf8(body, MAX_TOAST_BYTES);
      let _ = cx.system().show_typed_toast(clamped, kind);
   }

   pub(crate) fn send_cmd(
      cx: &mut CxV2<'_, ExpressionManagerSettings>,
      cmd_json: &str,
      ok_toast: &str,
   ) {
      match cx
         .ui_tap()
         .publish_panel_snapshot(EXPR_CMD_PANEL_ID, cmd_json)
      {
         Ok(()) => Self::toast(cx, ok_toast, ToastKind::Success),
         Err(HostError::PermissionDenied) => {
            Self::toast(
               cx,
               "Expression action permission denied",
               ToastKind::Failure,
            );
         },
         Err(_) => {
            Self::toast(cx, "Failed to queue expression action", ToastKind::Failure);
         },
      }
   }

   pub(crate) fn menu_item(item_id: &str, label: &str, danger: bool) -> DynamicMenuItem {
      DynamicMenuItem {
         item_id: item_id.to_owned(),
         label: label.to_owned(),
         sublabel: None,
         danger,
         disabled: false,
      }
   }

   pub(crate) fn arm_delete(
      &mut self,
      cx: &mut CxV2<'_, ExpressionManagerSettings>,
      kind: ExpressionKind,
      guild_id: String,
      id: String,
   ) {
      let now_ms = cx.time().now_ms().unwrap_or(0);
      if cx.keybinds().set_keybinds(&[CONFIRM_DELETE_CHORD]).is_err() {
         Self::toast(
            cx,
            "Failed to arm delete confirmation keybind",
            ToastKind::Failure,
         );
         return;
      }
      self.pending_delete = Some(PendingDelete {
         kind,
         guild_id,
         id,
         armed_at_ms: now_ms,
      });
      Self::toast(
         cx,
         "Press Ctrl+Alt+Backspace within 10s to confirm delete",
         ToastKind::Info,
      );
   }

   pub(crate) fn clear_pending_clone(&mut self, cx: &mut CxV2<'_, ExpressionManagerSettings>) {
      self.pending_clone = None;
      if let Some(id) = self.pending_visible_req.take() {
         let _ = cx.rest().cancel_request(id);
      }
      if let Some(id) = self.pending_store_req.take() {
         let _ = cx.rest().cancel_request(id);
      }
   }

   pub(crate) fn handle_clone_emoji(
      &mut self,
      cx: &mut CxV2<'_, ExpressionManagerSettings>,
      target: &MenuTarget,
      expr: &ExpressionUrl,
   ) {
      self.clear_pending_clone(cx);
      let cached_name = self
         .cache
         .get(&expr.id)
         .or_else(|| {
            self
               .message_expressions(target)
               .iter()
               .find(|e| e.id == expr.id)
         })
         .and_then(|e| e.name.as_deref());
      let name = if self.clone_emoji_name.trim().is_empty() {
         derive_clone_emoji_name(cached_name, &expr.id)
      } else if let Some(valid) = validate_emoji_name(&self.clone_emoji_name) {
         valid.to_owned()
      } else {
         Self::toast(
            cx,
            "Invalid Clone Emoji Name (A-Za-z0-9_, 2-32 chars)",
            ToastKind::Failure,
         );
         return;
      };
      let Some(guild_id) = self.target_guild_for_clone(target) else {
         self.pending_clone = Some((name, expr.url.clone()));
         match cx.system().request_visible_channel() {
            Ok(req_id) => {
               self.pending_visible_req = Some(req_id);
            },
            Err(_) => {
               self.pending_clone = None;
               Self::toast(
                  cx,
                  "Open a server channel or set Clone Guild ID",
                  ToastKind::Failure,
               );
            },
         }
         return;
      };
      let Some(cmd) = build_clone_emoji_cmd(&guild_id, &name, &expr.url) else {
         Self::toast(cx, "Invalid emoji clone request", ToastKind::Failure);
         return;
      };
      Self::send_cmd(cx, &cmd, &format!("Cloning emoji :{name}:"));
   }

   pub(crate) fn handle_rename_emoji(
      &self,
      cx: &mut CxV2<'_, ExpressionManagerSettings>,
      expr: &ExpressionUrl,
   ) {
      let Some((guild_id, cached)) = self.cache.get_with_guild(&expr.id) else {
         Self::toast(cx, "Emoji not found in guild cache", ToastKind::Failure);
         return;
      };
      if cached.kind != ExpressionKind::Emoji {
         return;
      }
      let Some(name) = validate_emoji_name(&self.rename_value) else {
         Self::toast(
            cx,
            "Set Rename Value (A-Za-z0-9_, 2-32 chars) in settings",
            ToastKind::Failure,
         );
         return;
      };
      let Some(cmd) = build_rename_emoji_cmd(guild_id, &expr.id, name) else {
         Self::toast(cx, "Invalid emoji rename request", ToastKind::Failure);
         return;
      };
      Self::send_cmd(cx, &cmd, &format!("Renaming emoji to :{name}:"));
   }

   pub(crate) fn handle_rename_sticker(
      &self,
      cx: &mut CxV2<'_, ExpressionManagerSettings>,
      expr: &ExpressionUrl,
   ) {
      let Some((guild_id, cached)) = self.cache.get_with_guild(&expr.id) else {
         Self::toast(cx, "Sticker not found in guild cache", ToastKind::Failure);
         return;
      };
      if cached.kind != ExpressionKind::Sticker {
         return;
      }
      let Some(name) = validate_sticker_name(&self.rename_value) else {
         Self::toast(
            cx,
            "Set Rename Value (2-30 chars) in settings",
            ToastKind::Failure,
         );
         return;
      };
      let raw_tags = if !self.sticker_tags_value.trim().is_empty() {
         self.sticker_tags_value.as_str()
      } else {
         cached.tags.as_deref().unwrap_or("")
      };
      let Some(tags) = validate_sticker_tags(raw_tags) else {
         Self::toast(cx, "Set Sticker Tags Value in settings", ToastKind::Failure);
         return;
      };
      let Some(cmd) = build_rename_sticker_cmd(guild_id, &expr.id, name, tags) else {
         Self::toast(cx, "Invalid sticker rename request", ToastKind::Failure);
         return;
      };
      Self::send_cmd(cx, &cmd, &format!("Renaming sticker to {name}"));
   }

   pub(crate) fn build_menu_items_inner(&self, target: &MenuTarget) -> Vec<DynamicMenuItem> {
      if !self.enabled {
         return Vec::new();
      }
      let Some(expr) = self.resolve_target(target) else {
         return self.clone_items(target);
      };
      let mut items = Vec::with_capacity(7);
      if self.allow_copy_open(expr.kind) {
         items.push(Self::menu_item(
            ITEM_COPY_LINK,
            "Copy Expression Link",
            false,
         ));
         items.push(Self::menu_item(
            ITEM_OPEN_IMAGE,
            "Open Expression Image",
            false,
         ));
      }
      items.push(Self::menu_item(ITEM_DOWNLOAD, "Download Expression", false));
      if self.edit_and_delete {
         let cached_owner = self.cache.get_with_guild(&expr.id).map(|(_, e)| e.kind);
         match expr.kind {
            ExpressionKind::Emoji => {
               items.push(Self::menu_item(
                  ITEM_CLONE_EMOJI,
                  "Clone Emoji to Server",
                  false,
               ));
               if cached_owner == Some(ExpressionKind::Emoji) {
                  items.push(Self::menu_item(
                     ITEM_RENAME_EMOJI,
                     "Rename Guild Emoji",
                     false,
                  ));
                  items.push(Self::menu_item(
                     ITEM_DELETE_EMOJI,
                     "Delete Guild Emoji",
                     true,
                  ));
               }
            },
            ExpressionKind::Sticker => {
               if cached_owner == Some(ExpressionKind::Sticker) {
                  items.push(Self::menu_item(
                     ITEM_RENAME_STICKER,
                     "Rename Guild Sticker",
                     false,
                  ));
                  items.push(Self::menu_item(
                     ITEM_DELETE_STICKER,
                     "Delete Guild Sticker",
                     true,
                  ));
               }
            },
         }
      }
      items
   }

   pub(crate) fn handle_menu_click(
      &mut self,
      cx: &mut CxV2<'_, ExpressionManagerSettings>,
      item_id: &str,
      target: &MenuTarget,
   ) {
      if !self.enabled {
         return;
      }
      let Some(expr) = self.resolve_target(target) else {
         let id = item_id
            .strip_prefix(ITEM_CLONE_EMOJI)
            .and_then(|rest| rest.strip_prefix(':'));
         let expr = self
            .message_expressions(target)
            .iter()
            .find(|e| Some(e.id.as_str()) == id && e.kind == ExpressionKind::Emoji)
            .map(CachedExpression::canonical_url);
         if let Some(expr) = expr.filter(|_| self.edit_and_delete) {
            self.handle_clone_emoji(cx, target, &expr);
         }
         return;
      };
      match item_id {
         ITEM_COPY_LINK => {
            if !self.allow_copy_open(expr.kind) {
               return;
            }
            match cx.system().copy_text(&expr.url) {
               Ok(true) => Self::toast(cx, "Copied expression link", ToastKind::Success),
               Ok(false) | Err(_) => {
                  Self::toast(cx, "Failed to copy expression link", ToastKind::Failure);
               },
            }
         },
         ITEM_OPEN_IMAGE => {
            if !self.allow_copy_open(expr.kind) {
               return;
            }
            match cx.system().open_url(&expr.url) {
               Ok(()) => Self::toast(cx, "Opened expression image", ToastKind::Success),
               Err(_) => {
                  Self::toast(cx, "Failed to open expression image", ToastKind::Failure);
               },
            }
         },
         ITEM_DOWNLOAD => {
            let hint = expr.download_filename_hint();
            match cx
               .actions()
               .save_attachment_to_downloads(&expr.url, Some(&hint))
            {
               Ok(_) => Self::toast(cx, &format!("Downloading {hint}"), ToastKind::Success),
               Err(_) => {
                  Self::toast(cx, "Failed to download expression", ToastKind::Failure);
               },
            }
         },
         ITEM_CLONE_EMOJI if self.edit_and_delete && expr.kind == ExpressionKind::Emoji => {
            self.handle_clone_emoji(cx, target, &expr);
         },
         ITEM_RENAME_EMOJI if self.edit_and_delete => {
            self.handle_rename_emoji(cx, &expr);
         },
         ITEM_DELETE_EMOJI if self.edit_and_delete => {
            if let Some((gid, cached)) = self.cache.get_with_guild(&expr.id) {
               if cached.kind == ExpressionKind::Emoji {
                  self.arm_delete(cx, ExpressionKind::Emoji, gid.to_owned(), expr.id);
               }
            }
         },
         ITEM_RENAME_STICKER if self.edit_and_delete => {
            self.handle_rename_sticker(cx, &expr);
         },
         ITEM_DELETE_STICKER if self.edit_and_delete => {
            if let Some((gid, cached)) = self.cache.get_with_guild(&expr.id) {
               if cached.kind == ExpressionKind::Sticker {
                  self.arm_delete(cx, ExpressionKind::Sticker, gid.to_owned(), expr.id);
               }
            }
         },
         _ => {},
      }
   }
}
