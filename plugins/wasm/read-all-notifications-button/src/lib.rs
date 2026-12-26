//! WASM `@0.2.0` port of `ReadAllNotificationsButton`
//! (`readAllNotificationsButton`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod decode;

use phencord_sdk::{
   Cx,
   CxV2,
   HostError,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   StoreQuery,
   StoreSnapshotEntry,
   ToastKind,
   UiActionEvent,
   UiBoxSpec,
   UiElement,
   UiIconButtonSpec,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
};

pub const ACTION_READ_ALL: &str = "read_all_notifications";
pub const MAX_MARK_GUILDS_CHUNK: usize = 256;
pub const MAX_TOOLTIP_BYTES: usize = 256;
/// The column with Home and the servers. Home itself has no room for a button.
const RAIL_ID: &str = "rail";
const RAIL_WIDTH_PX: f32 = 72.0;
/// Width of the icon button the host draws.
const BUTTON_PX: f32 = 28.0;

pub fn read_all_targets() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::Id(RAIL_ID.to_owned()))]
}

fn is_rail(node: &UiNodeSnapshot) -> bool {
   node.matched_target_idx == 0 && node.id_name.as_deref() == Some(RAIL_ID)
}

fn clamp_utf8(s: &str, max_bytes: usize) -> String {
   if s.len() <= max_bytes {
      return s.to_owned();
   }
   let mut end = max_bytes;
   while end > 0 && !s.is_char_boundary(end) {
      end -= 1;
   }
   s[..end].to_owned()
}

/// A check mark in the middle of the rail. Nothing can be centred there, so an
/// empty text and the gap behind it take up the space on the left.
pub fn read_all_button_element() -> UiElement {
   UiElement::Row(UiBoxSpec {
      gap_px:     Some((RAIL_WIDTH_PX - BUTTON_PX) / 2.0),
      padding_px: None,
      children:   vec![
         UiLeafElement::Text(UiTextSpec {
            text:         String::new(),
            color:        None,
            font_size_px: Some(10.0),
            bold:         false,
            tooltip:      None,
         }),
         UiLeafElement::IconButton(UiIconButtonSpec {
            action_id:    ACTION_READ_ALL.to_owned(),
            icon_name:    "CheckmarkSmall".to_owned(),
            tooltip:      Some("Mark all servers as read".to_owned()),
            target_id:    None,
            payload_json: None,
            color:        None,
            active:       false,
         }),
      ],
   })
}

#[phencord_sdk::plugin_v2(
    id = "readAllNotificationsButton",
    name = "ReadAllNotificationsButton",
    description = "Puts a check mark above the Home button that marks every server as read",
    authors = ["aerosstube"],
    tags = ["Notifications", "Shortcuts"],
    default_enabled = false,
    requires_restart = false,
    needs = [Notifications, UiSurface],
    needs_v2 = [UiTapLayout, DiscordStoreRead, ReadStateActions],
    hooks = [UiLayout, UiAction, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ReadAllNotificationsButton {
   enabled:     bool,
   pending_req: Option<u64>,
}

impl ReadAllNotificationsButton {
   pub fn has_pending_request(&self) -> bool {
      self.pending_req.is_some()
   }

   fn finish_guild_list(&mut self, cx: &mut CxV2<'_, NoSettings>, guild_ids: &[String]) {
      if guild_ids.is_empty() {
         let _ = cx
            .system()
            .show_typed_toast("No servers to mark as read", ToastKind::Info);
         return;
      }
      let mut acked = 0usize;
      let mut failed = 0usize;
      let mut rate_limited = false;
      for chunk in guild_ids.chunks(MAX_MARK_GUILDS_CHUNK) {
         match cx.actions().mark_guilds_read(chunk) {
            Ok(()) => acked = acked.saturating_add(chunk.len()),
            Err(HostError::LimitExceeded) => {
               failed = failed.saturating_add(chunk.len());
               rate_limited = true;
               break;
            },
            Err(_) => {
               failed = failed.saturating_add(chunk.len());
            },
         }
      }
      let (msg, kind) = if acked > 0 && failed == 0 {
         let plural = if acked == 1 { "" } else { "s" };
         (
            format!("Marked {acked} server{plural} as read"),
            ToastKind::Success,
         )
      } else if acked > 0 {
         (
            format!("Marked {acked} of {} servers as read", guild_ids.len()),
            ToastKind::Warning,
         )
      } else if rate_limited {
         (
            "Rate limited marking servers read; try again shortly".to_owned(),
            ToastKind::Warning,
         )
      } else {
         (
            "Could not mark servers as read".to_owned(),
            ToastKind::Failure,
         )
      };
      let _ = cx
         .system()
         .show_typed_toast(&clamp_utf8(&msg, MAX_TOOLTIP_BYTES), kind);
   }
}

impl Plugin for ReadAllNotificationsButton {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      ReadAllNotificationsButton::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ReadAllNotificationsButton {
   fn manifest_v2() -> PluginManifestV2 {
      ReadAllNotificationsButton::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui_tap().set_ui_targets(&read_all_targets())?;
      self.enabled = true;
      self.pending_req = None;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      if let Some(req_id) = self.pending_req.take() {
         let _ = cx.rest().cancel_request(req_id);
      }
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || !is_rail(node) {
         return Vec::new();
      }
      vec![UiOp::InsertElement(UiInsert {
         index:   0,
         element: read_all_button_element(),
      })]
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled || action.action_id != ACTION_READ_ALL || self.pending_req.is_some() {
         return;
      }
      match cx.rest().store_read(&[StoreQuery::GuildList]) {
         Ok(req_id) => {
            self.pending_req = Some(req_id);
         },
         Err(_) => {
            let _ = cx
               .system()
               .show_typed_toast("Could not read server list", ToastKind::Failure);
         },
      }
   }

   fn on_store_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      if self.pending_req != Some(req_id) {
         return;
      }
      self.pending_req = None;
      if !self.enabled {
         return;
      }
      let Ok(entries) = res else {
         let _ = cx
            .system()
            .show_typed_toast("Could not read server list", ToastKind::Failure);
         return;
      };
      let Some(raw) = entries
         .first()
         .filter(|e| e.found)
         .and_then(|e| e.snapshot_json.as_deref())
      else {
         let _ = cx
            .system()
            .show_typed_toast("Server list unavailable", ToastKind::Info);
         return;
      };
      let guild_ids = decode::parse_guild_id_list(raw);
      self.finish_guild_list(cx, &guild_ids);
   }
}

#[cfg(test)] mod tests;
