//! WASM `@0.2.0` port of `ShowHiddenChannels` (`showHiddenChannels`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod model;
mod parse;
mod parse_seed;
mod perms;

use std::collections::BTreeSet;

pub use model::{
   CachedChannel,
   CachedOverwrite,
   CachedRole,
   GuildPermState,
   HiddenChannelInfo,
   HiddenChannelsStore,
   PERM_ADMINISTRATOR,
   PERM_VIEW_CHANNEL,
   channel_type_label,
};
use parse::{
   ChannelPayload,
   GuildDeletePayload,
   MemberPayload,
   RoleEventPayload,
   VoiceStateBatchPayload,
   VoiceStatePayload,
   is_valid_snowflake,
};
use parse_seed::{
   parse_guild_payload,
   parse_ready_payload,
};
use phencord_sdk::{
   Cx,
   CxV2,
   DynamicMenuItem,
   GatewayEvent,
   MenuKind,
   MenuTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   ToastKind,
   UiActionEvent,
   UiBadge,
   UiBoxSpec,
   UiColor,
   UiElement,
   UiIconSpec,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiPanelItem,
   UiSurfaceKind,
   UiTarget,
   UiTextSpec,
};

pub const PANEL_ID: &str = "showHiddenChannels";
const MENU_VIEW_HIDDEN: &str = "phencord-view-hidden-channels";
const PANEL_ITEM_ID: &str = "show-hidden-channels-summary";
const ACTION_VIEW_SELECTED: &str = "show-hidden-channels-open";
const MAX_SURFACE_BADGES: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ShowHiddenChannelsSettings {
   #[setting(
        key = "channelFilter",
        label = "Channel Filter",
        description = "Which hidden channels to show. Other hidden channels only show their name and topic if Discord didn't hide them, but in voice channels you can still see who's connected.",
        default = "0",
        options = [
            ("All hidden channels", "0"),
            ("Only voice and stage channels", "1"),
            ("Only voice and stage channels with users connected", "2")
        ],
        requires_restart = true
    )]
   pub channel_filter: String,
   #[setting(
        key = "showMode",
        label = "Show Mode",
        description = "The mode used to display hidden channels.",
        default = "0",
        options = [
            ("Plain style with Lock Icon instead", "0"),
            ("Muted style with hidden eye icon on the right", "1")
        ],
        requires_restart = true
    )]
   pub show_mode:      String,
}

impl Default for ShowHiddenChannelsSettings {
   fn default() -> Self {
      Self {
         channel_filter: "0".to_owned(),
         show_mode:      "0".to_owned(),
      }
   }
}

pub fn hidden_channels_ui_targets() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
      "channel-row-".to_owned(),
   ))]
}

fn extract_channel_id(node: &UiNodeSnapshot) -> Option<String> {
   for cand in [node.id_name.as_deref(), node.automation_id.as_deref()]
      .into_iter()
      .flatten()
   {
      if let Some(rest) = cand.strip_prefix("channel-row-") {
         if let Some(last) = rest.split('-').rev().find(|seg| is_valid_snowflake(seg)) {
            return Some(last.to_owned());
         }
      }
   }
   None
}

#[phencord_sdk::plugin_v2(
    id = "showHiddenChannels",
    name = "ShowHiddenChannels",
    description = "Shows hidden channels. Discord heavily limited this functionality. More info in the plugin settings.",
    authors = ["aerosstube"],
    tags = ["Servers", "Utility"],
    default_enabled = false,
    requires_restart = true,
    needs = [Gateway, UiSurface, Notifications],
    needs_v2 = [UiTapLayout, ContextMenus, SettingsPanelSnapshot, ClipboardWrite],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "CHANNEL_CREATE",
        "CHANNEL_UPDATE",
        "CHANNEL_DELETE",
        "GUILD_ROLE_CREATE",
        "GUILD_ROLE_UPDATE",
        "GUILD_ROLE_DELETE",
        "GUILD_MEMBER_UPDATE",
        "VOICE_STATE_UPDATE",
        "VOICE_STATE_UPDATE_BATCH",
    ],
    hooks = [GatewayEvent, UiLayout, MenuContributor, UiAction],
)]
#[derive(Debug, Default)]
pub struct ShowHiddenChannels {
   enabled:       bool,
   store:         HiddenChannelsStore,
   active_badges: BTreeSet<String>,
   last_snapshot: Option<String>,
   /// What the last snapshot was made of: server, filter and mode.
   snapshot_of:   Option<(Option<u64>, String, String)>,
   last_summary:  Option<Vec<(String, usize)>>,
}

impl ShowHiddenChannels {
   pub fn store(&self) -> &HiddenChannelsStore {
      &self.store
   }

   fn seed_self_user_id_if_missing(
      &mut self,
      cx: &mut CxV2<'_, ShowHiddenChannelsSettings>,
      event_uid: Option<&str>,
   ) {
      if self.store.self_user_id().is_some() {
         return;
      }
      let candidate = event_uid
         .filter(|s| is_valid_snowflake(s))
         .map(str::to_owned)
         .or_else(|| cx.gateway().current_user_id().ok().flatten());
      self.store.set_self_user_id(candidate.as_deref());
   }

   fn sync_surfaces(&mut self, cx: &mut CxV2<'_, ShowHiddenChannelsSettings>) {
      let filter = cx.settings().channel_filter.clone();
      let show_mode = cx.settings().show_mode.clone();
      // Something happens in some server all the time, mostly in another one.
      let made_of = (self.store.panel_revision(), filter, show_mode);
      if self.snapshot_of.as_ref() != Some(&made_of) {
         let snap = self.store.panel_snapshot_json(&made_of.1, &made_of.2);
         if self.last_snapshot.as_deref() == Some(snap.as_str())
            || cx.ui_tap().publish_panel_snapshot(PANEL_ID, &snap).is_ok()
         {
            self.last_snapshot = Some(snap);
            self.snapshot_of = Some(made_of);
         }
      }

      let summary = self.store.all_hidden_summary(&cx.settings().channel_filter);
      if self.last_summary.as_ref() == Some(&summary) {
         return;
      }
      self.last_summary = Some(summary.clone());
      let total: usize = summary.iter().map(|(_, c)| *c).sum();
      let _ = cx.ui().upsert_panel_item(&UiPanelItem {
         id:        PANEL_ITEM_ID.to_owned(),
         title:     "Hidden Channels".to_owned(),
         subtitle:  Some(format!("{total} hidden across {} servers", summary.len())),
         action_id: Some(ACTION_VIEW_SELECTED.to_owned()),
      });

      let mut next_badges = BTreeSet::new();
      for (gid, count) in summary.into_iter().take(MAX_SURFACE_BADGES) {
         let badge_id = format!("shc-{gid}");
         let _ = cx.ui().upsert_badge(&UiBadge {
            id:        badge_id.clone(),
            target_id: gid,
            surface:   UiSurfaceKind::UserPanel,
            text:      format!("{count} hidden"),
            tooltip:   Some("Hidden channels detected via role overwrites".to_owned()),
            color_hex: None,
         });
         next_badges.insert(badge_id);
      }
      for stale in self.active_badges.difference(&next_badges) {
         let _ = cx.ui().remove_badge(stale);
      }
      self.active_badges = next_badges;
   }
}

impl Plugin for ShowHiddenChannels {
   type Settings = ShowHiddenChannelsSettings;

   fn manifest() -> PluginManifest {
      ShowHiddenChannels::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ShowHiddenChannels {
   fn manifest_v2() -> PluginManifestV2 {
      ShowHiddenChannels::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.last_snapshot = None;
      self.snapshot_of = None;
      self.last_summary = None;
      cx.ui_tap().set_ui_targets(&hidden_channels_ui_targets())?;
      cx.ui_tap().register_menu_contributor(&[MenuKind::Guild])?;
      self.seed_self_user_id_if_missing(cx, None);
      self.sync_surfaces(cx);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.store.clear();
      self.last_snapshot = None;
      self.snapshot_of = None;
      self.last_summary = None;
      for badge_id in std::mem::take(&mut self.active_badges) {
         let _ = cx.ui().remove_badge(&badge_id);
      }
      let _ = cx.ui().remove_panel_item(PANEL_ITEM_ID);
      let _ = cx.ui_tap().unregister_menu_contributors();
      let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if self.enabled {
         self.sync_surfaces(cx);
      }
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      let changed = match event.name.as_str() {
         "READY" => {
            let host_self = event
               .current_user_id
               .clone()
               .or_else(|| cx.gateway().current_user_id().ok().flatten());
            let Ok(ready) = parse_ready_payload(&event.payload_json, host_self.as_deref()) else {
               return;
            };
            self.store.apply_ready(&ready, host_self.as_deref());
            true
         },
         "GUILD_CREATE" => {
            self.seed_self_user_id_if_missing(cx, event.current_user_id.as_deref());
            let self_id = event
               .current_user_id
               .as_deref()
               .or_else(|| self.store.self_user_id());
            let Ok(guild) = parse_guild_payload(&event.payload_json, self_id) else {
               return;
            };
            self.store.apply_guild_create(&guild)
         },
         "GUILD_DELETE" => {
            let Ok(ev) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json) else {
               return;
            };
            ev.id
               .as_deref()
               .is_some_and(|gid| self.store.apply_guild_delete(gid))
         },
         "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            self.store.apply_channel_upsert(&ch)
         },
         "CHANNEL_DELETE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            self.store.apply_channel_delete(&ch)
         },
         "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
            let Ok(ev) = serde_json::from_str::<RoleEventPayload>(&event.payload_json) else {
               return;
            };
            match (ev.guild_id.as_deref(), ev.role.as_ref()) {
               (Some(gid), Some(role)) => self.store.apply_role_upsert(gid, role),
               _ => false,
            }
         },
         "GUILD_ROLE_DELETE" => {
            let Ok(ev) = serde_json::from_str::<RoleEventPayload>(&event.payload_json) else {
               return;
            };
            match (ev.guild_id.as_deref(), ev.role_id.as_deref()) {
               (Some(gid), Some(rid)) => self.store.apply_role_delete(gid, rid),
               _ => false,
            }
         },
         "GUILD_MEMBER_UPDATE" => {
            self.seed_self_user_id_if_missing(cx, event.current_user_id.as_deref());
            let Ok(m) = serde_json::from_str::<MemberPayload>(&event.payload_json) else {
               return;
            };
            self.store.apply_member_update(&m)
         },
         "VOICE_STATE_UPDATE" => {
            let Ok(vs) = serde_json::from_str::<VoiceStatePayload>(&event.payload_json) else {
               return;
            };
            self.store.apply_voice_state(&vs)
         },
         "VOICE_STATE_UPDATE_BATCH" => {
            let Ok(batch) = serde_json::from_str::<VoiceStateBatchPayload>(&event.payload_json)
            else {
               return;
            };
            self.store.apply_voice_state_batch(&batch)
         },
         _ => false,
      };
      if changed {
         self.sync_surfaces(cx);
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let Some(cid) = extract_channel_id(node) else {
         return Vec::new();
      };
      let filter = cx.settings().channel_filter.clone();
      let show_mode = cx.settings().show_mode.clone();
      let Some(info) = self.store.find_hidden_channel(&cid, &filter) else {
         return Vec::new();
      };
      let label = if show_mode == "1" {
         "Hidden".to_owned()
      } else {
         "Locked".to_owned()
      };
      let tooltip = match info.topic.as_deref() {
         Some(topic) => format!("{} [{}] — {topic}", info.name, info.channel_type),
         None => format!("{} [{}]", info.name, info.channel_type),
      };
      vec![UiOp::PushElement(UiElement::Row(UiBoxSpec {
         gap_px:     Some(4.0),
         padding_px: Some(2.0),
         children:   vec![
            UiLeafElement::Icon(UiIconSpec {
               icon_name: "EyeSlash".to_owned(),
               size_px:   Some(12.0),
               color:     Some(UiColor::SemanticToken("muted".to_owned())),
               tooltip:   Some(tooltip.clone()),
            }),
            UiLeafElement::Text(UiTextSpec {
               text:         label,
               color:        Some(UiColor::SemanticToken("muted".to_owned())),
               font_size_px: Some(11.0),
               bold:         show_mode != "1",
               tooltip:      Some(tooltip),
            }),
         ],
      }))]
   }

   fn build_menu_items(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      if !self.enabled
         || target.kind != MenuKind::Guild
         || !target.guild_id.as_deref().is_some_and(is_valid_snowflake)
      {
         return Vec::new();
      }
      vec![DynamicMenuItem {
         item_id:  MENU_VIEW_HIDDEN.to_owned(),
         label:    "View Hidden Channels".to_owned(),
         sublabel: None,
         danger:   false,
         disabled: false,
      }]
   }

   fn on_menu_click(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      item_id: &str,
      target: &MenuTarget,
   ) {
      if !self.enabled || item_id != MENU_VIEW_HIDDEN {
         return;
      }
      let Some(gid) = target.guild_id.as_deref().filter(|s| is_valid_snowflake(s)) else {
         return;
      };
      self.store.select_guild(gid);
      self.sync_surfaces(cx);
      let filter = cx.settings().channel_filter.clone();
      let report = self.store.format_guild_report(gid, &filter);
      if !self.store.hidden_in_guild(gid, &filter).is_empty() {
         let _ = cx.system().copy_text(&report);
      }
      let _ = cx.system().show_typed_toast(&report, ToastKind::Info);
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled || action.action_id != ACTION_VIEW_SELECTED {
         return;
      }
      let filter = cx.settings().channel_filter.clone();
      let summary = self.store.all_hidden_summary(&filter);
      let total: usize = summary.iter().map(|(_, c)| *c).sum();
      let _ = cx.system().show_typed_toast(
         &format!("{total} hidden channels across {} servers", summary.len()),
         ToastKind::Info,
      );
   }
}

#[cfg(test)] mod tests;
