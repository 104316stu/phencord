//! WASM `@0.2.0` port of `ShowHiddenThings` (`showHiddenThings`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod extract;
mod model;
mod parse;
mod types;

use std::collections::BTreeSet;

pub use extract::extract_prefixed_id;
pub use model::{
   ChannelMeta,
   GuildMeta,
   HiddenThingsStore,
   MAX_CACHED_CHANNELS,
   MAX_CACHED_GUILDS,
   MAX_CACHED_MEMBERS,
   MemberMeta,
   RoleFlagMeta,
};
pub use parse::parse_iso8601_unix_ms;
use parse::{
   ChannelPayload,
   GuildPayload,
   MemberPayload,
   ReadyPayload,
   UserProfileResponse,
   truncate_utf8,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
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
   Verdict,
};
use serde_json::json;

pub const PANEL_ID: &str = "showHiddenThings";
/// Matches `POLICY_SHOW_HIDDEN_MOD_VIEW` in
/// `phencord-host::plugin_bus::wave3_policy`.
const POLICY_SHOW_HIDDEN_MOD_VIEW: u32 = 1 << 12;
/// Matches `POLICY_SHOW_HIDDEN_TIMEOUT_PERM` there.
const POLICY_SHOW_HIDDEN_TIMEOUT_PERM: u32 = 1 << 11;
/// Phencord reads the servers that paused their invites from this panel item.
const PAUSED_ITEM_ID: &str = "showHiddenThings:paused";
/// A panel item takes 2 KiB.
const MAX_PAUSED_PER_ITEM: usize = 40;
const PANEL_ITEM_ID: &str = "show-hidden-things-summary";
const ACTION_SUMMARY: &str = "show-hidden-things-toast";
const MAX_SURFACE_BADGES: usize = 16;
const MAX_TOOLTIP_BYTES: usize = 256;

fn clamp_tooltip(raw: &str) -> String {
   truncate_utf8(raw, MAX_TOOLTIP_BYTES).to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct ShowHiddenThingsSettings {
   #[setting(
      key = "showTimeouts",
      label = "Show Timeouts",
      description = "Show member timeout icons in chat.",
      default = true,
      requires_restart = false
   )]
   pub show_timeouts:       bool,
   #[setting(
      key = "showInvitesPaused",
      label = "Show Invites Paused",
      description = "Show the invites paused tooltip in the server list.",
      default = true,
      requires_restart = false
   )]
   pub show_invites_paused: bool,
   #[setting(
      key = "showModView",
      label = "Show Mod View",
      description = "Show the member mod view context menu item in all servers.",
      default = true,
      requires_restart = false
   )]
   pub show_mod_view:       bool,
}

impl Default for ShowHiddenThingsSettings {
   fn default() -> Self {
      Self {
         show_timeouts:       true,
         show_invites_paused: true,
         show_mod_view:       true,
      }
   }
}

pub fn hidden_things_ui_targets() -> Vec<UiTarget> {
   vec![
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("member-row-".to_owned())),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("rail-guild-".to_owned())),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         "channel-row-".to_owned(),
      )),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         "profile-body-".to_owned(),
      )),
   ]
}

#[phencord_sdk::plugin_v2(
    id = "showHiddenThings",
    name = "ShowHiddenThings",
    description = "Displays various hidden & moderator-only things regardless of permissions.",
    authors = ["aerosstube"],
    tags = ["Servers", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, UiSurface, Notifications, Time],
    needs_v2 = [
        DiscordRestIntercept,
        UiTapLayout,
        SettingsPanelSnapshot,
        ClientPolicy,
    ],
    gateway_events = ["READY", "GUILD_CREATE", "GUILD_UPDATE", "GUILD_MEMBER_UPDATE", "CHANNEL_UPDATE"],
    hooks = [GatewayEvent, UiLayout, AsyncCallbacks, UiAction],
)]
#[derive(Debug, Default)]
pub struct ShowHiddenThings {
   enabled:       bool,
   store:         HiddenThingsStore,
   active_badges: BTreeSet<String>,
   last_snapshot: Option<String>,
   /// The servers Phencord was told, with the time until which they paused.
   told_paused:   Option<Vec<(String, Option<u64>)>>,
}

impl ShowHiddenThings {
   pub fn store(&self) -> &HiddenThingsStore {
      &self.store
   }

   /// Discord then shows its own "Open in Mod View" in every server, and its
   /// own icon beside whoever is timed out.
   fn sync_policy(cx: &mut CxV2<'_, ShowHiddenThingsSettings>) {
      let settings = *cx.settings();
      let mut policy = 0;
      if settings.show_mod_view {
         policy |= POLICY_SHOW_HIDDEN_MOD_VIEW;
      }
      if settings.show_timeouts {
         policy |= POLICY_SHOW_HIDDEN_TIMEOUT_PERM;
      }
      let _ = cx.policy().set_client_ui_policy(policy, None, None);
   }

   /// Tells Phencord which servers paused their invites, so that Discord says
   /// so in their tooltips.
   fn sync_paused(&mut self, cx: &mut CxV2<'_, ShowHiddenThingsSettings>, now_ms: u64) {
      if !cx.settings().show_invites_paused {
         if self.told_paused.take().is_some() {
            let _ = cx.ui().remove_panel_item(PAUSED_ITEM_ID);
         }
         return;
      }
      let paused: Vec<(String, Option<u64>)> = self
         .store
         .paused_guilds(now_ms)
         .into_iter()
         .map(|server| {
            let until = server
               .invites_disabled_until_ms
               .filter(|_| !server.has_invites_disabled_feature);
            (server.id.clone(), until)
         })
         .collect();
      if self.told_paused.as_ref() == Some(&paused) {
         return;
      }
      let mut parts = paused.chunks(MAX_PAUSED_PER_ITEM);
      let mut reset = true;
      loop {
         let part = parts.next().unwrap_or_default();
         let told = cx.ui().upsert_panel_item(&UiPanelItem {
            id:        PAUSED_ITEM_ID.to_owned(),
            title:     json!({ "reset": reset, "servers": part }).to_string(),
            subtitle:  None,
            action_id: None,
         });
         if told.is_err() {
            cx.log()
               .warn("[showHiddenThings] the paused servers were not taken");
            return;
         }
         reset = false;
         if parts.len() == 0 {
            break;
         }
      }
      self.told_paused = Some(paused);
   }

   fn sync_surfaces(&mut self, cx: &mut CxV2<'_, ShowHiddenThingsSettings>) {
      let settings = *cx.settings();
      let now_ms = cx.time().unix_ms().unwrap_or(0);
      self.sync_paused(cx, now_ms);
      let snap = self.store.panel_snapshot_json(
         settings.show_timeouts,
         settings.show_invites_paused,
         settings.show_mod_view,
         now_ms,
      );
      if self.last_snapshot.as_deref() != Some(snap.as_str())
         && cx.ui_tap().publish_panel_snapshot(PANEL_ID, &snap).is_ok()
      {
         self.last_snapshot = Some(snap);
      }

      let timeout_count = if settings.show_timeouts {
         self.store.active_timeouts(now_ms).len()
      } else {
         0
      };
      let paused_count = if settings.show_invites_paused {
         self.store.paused_guilds(now_ms).len()
      } else {
         0
      };
      let _ = cx.ui().upsert_panel_item(&UiPanelItem {
         id:        PANEL_ITEM_ID.to_owned(),
         title:     "Hidden Things".to_owned(),
         subtitle:  Some(format!(
            "{timeout_count} active timeouts • {paused_count} paused servers"
         )),
         action_id: Some(ACTION_SUMMARY.to_owned()),
      });

      let mut next_badges = BTreeSet::new();
      if settings.show_timeouts {
         for m in self
            .store
            .active_timeouts(now_ms)
            .into_iter()
            .take(MAX_SURFACE_BADGES / 2)
         {
            let badge_id = format!("sht-to-{}-{}", m.guild_id, m.user_id);
            let _ = cx.ui().upsert_badge(&UiBadge {
               id:        badge_id.clone(),
               target_id: m.user_id.clone(),
               surface:   UiSurfaceKind::MemberList,
               text:      "Timed out".to_owned(),
               tooltip:   m.timeout_until.as_deref().map(clamp_tooltip),
               color_hex: Some("#f0b232ff".to_owned()),
            });
            next_badges.insert(badge_id);
         }
      }
      if settings.show_invites_paused {
         for g in self
            .store
            .paused_guilds(now_ms)
            .into_iter()
            .take(MAX_SURFACE_BADGES / 2)
         {
            let badge_id = format!("sht-inv-{}", g.id);
            let _ = cx.ui().upsert_badge(&UiBadge {
               id:        badge_id.clone(),
               target_id: g.id.clone(),
               surface:   UiSurfaceKind::UserPanel,
               text:      "Invites paused".to_owned(),
               tooltip:   g.active_invites_disabled_until(now_ms).map(clamp_tooltip),
               color_hex: Some("#f23f43ff".to_owned()),
            });
            next_badges.insert(badge_id);
         }
      }
      for stale in self.active_badges.difference(&next_badges) {
         let _ = cx.ui().remove_badge(stale);
      }
      self.active_badges = next_badges;
   }

   pub(crate) fn build_badge_row(
      icon: &str,
      text: String,
      tooltip: String,
      token: &str,
   ) -> Vec<UiOp> {
      let clamped_tooltip = clamp_tooltip(&tooltip);
      vec![UiOp::PushElement(UiElement::Row(UiBoxSpec {
         gap_px:     Some(4.0),
         padding_px: Some(2.0),
         children:   vec![
            UiLeafElement::Icon(UiIconSpec {
               icon_name: icon.to_owned(),
               size_px:   Some(12.0),
               color:     Some(UiColor::SemanticToken(token.to_owned())),
               tooltip:   Some(clamped_tooltip.clone()),
            }),
            UiLeafElement::Text(UiTextSpec {
               text,
               color: Some(UiColor::SemanticToken(token.to_owned())),
               font_size_px: Some(11.0),
               bold: false,
               tooltip: Some(clamped_tooltip),
            }),
         ],
      }))]
   }
}

impl Plugin for ShowHiddenThings {
   type Settings = ShowHiddenThingsSettings;

   fn manifest() -> PluginManifest {
      ShowHiddenThings::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ShowHiddenThings {
   fn manifest_v2() -> PluginManifestV2 {
      ShowHiddenThings::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.last_snapshot = None;
      cx.rest()
         .subscribe_rest_responses(&[RestInterceptClass::UserProfile])?;
      cx.ui_tap().set_ui_targets(&hidden_things_ui_targets())?;
      Self::sync_policy(cx);
      self.sync_surfaces(cx);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.store.clear();
      self.last_snapshot = None;
      for badge_id in std::mem::take(&mut self.active_badges) {
         let _ = cx.ui().remove_badge(&badge_id);
      }
      let _ = cx.ui().remove_panel_item(PANEL_ITEM_ID);
      if self.told_paused.take().is_some() {
         let _ = cx.ui().remove_panel_item(PAUSED_ITEM_ID);
      }
      let _ = cx.rest().subscribe_rest_responses(&[]);
      let _ = cx.policy().set_client_ui_policy(0, None, None);
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      _value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      if matches!(key, "showModView" | "showTimeouts") {
         Self::sync_policy(cx);
      }
      self.sync_surfaces(cx);
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      let changed = match event.name.as_str() {
         "READY" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            self.store.apply_ready(&ready);
            true
         },
         "GUILD_CREATE" => {
            let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
               return;
            };
            self.store.apply_guild_create(&guild)
         },
         "GUILD_UPDATE" => {
            let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
               return;
            };
            self.store.apply_guild_update(&guild)
         },
         "GUILD_MEMBER_UPDATE" => {
            let Ok(member) = serde_json::from_str::<MemberPayload>(&event.payload_json) else {
               return;
            };
            self.store.apply_member_update(&member, None)
         },
         "CHANNEL_UPDATE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            self.store.apply_channel_update(&ch, None)
         },
         _ => false,
      };
      if changed {
         self.sync_surfaces(cx);
      }
   }

   fn on_rest_intercept(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      ev: &RestInterceptEvent,
   ) -> Verdict {
      if !self.enabled || ev.class != RestInterceptClass::UserProfile {
         return Verdict::Pass;
      }
      if !(200..300).contains(&ev.status_code) {
         return Verdict::Pass;
      }
      let Ok(profile) = serde_json::from_str::<UserProfileResponse>(&ev.body_json) else {
         return Verdict::Pass;
      };
      if self
         .store
         .apply_user_profile(&profile, ev.guild_id.as_deref())
      {
         self.sync_surfaces(cx);
      }
      Verdict::Pass
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let settings = *cx.settings();
      let now_ms = cx.time().unix_ms().unwrap_or(0);

      if settings.show_invites_paused {
         if let Some(gid) = extract_prefixed_id(node, "rail-guild-", false) {
            if let Some(g) = self
               .store
               .guild(&gid)
               .filter(|g| g.is_invites_paused(now_ms))
            {
               let tip = g.active_invites_disabled_until(now_ms).map_or_else(
                  || "Invites paused for this server".to_owned(),
                  |u| format!("Invites paused until {u}"),
               );
               return Self::build_badge_row("Bell", "Invites paused".to_owned(), tip, "error");
            }
         }
      }

      if let Some(cid) = extract_prefixed_id(node, "channel-row-", true) {
         if let Some(summary) = self.store.channel(&cid).and_then(ChannelMeta::flag_summary) {
            return Self::build_badge_row("CircleInformation", summary.clone(), summary, "muted");
         }
      }

      if settings.show_timeouts {
         let uid = extract_prefixed_id(node, "member-row-", true)
            .or_else(|| extract_prefixed_id(node, "profile-body-", false));
         if let Some(uid) = uid {
            let gid = extract::extract_guild_context(node);
            if let Some(m) = self
               .store
               .member_for_ui(gid.as_deref(), &uid)
               .filter(|m| m.is_timed_out(now_ms))
            {
               let tip = m.timeout_until.as_deref().map_or_else(
                  || "Timed out".to_owned(),
                  |u| format!("Timed out until {u}"),
               );
               return Self::build_badge_row(
                  "CircleInformation",
                  "Timed out".to_owned(),
                  tip,
                  "error",
               );
            }
         }
      }

      Vec::new()
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled || action.action_id != ACTION_SUMMARY {
         return;
      }
      let now_ms = cx.time().unix_ms().unwrap_or(0);
      let t = self.store.active_timeouts(now_ms).len();
      let p = self.store.paused_guilds(now_ms).len();
      let _ = cx.system().show_typed_toast(
         &format!(
            "{t} active timeouts, {p} paused servers, {} tracked channels",
            self.store.channel_count()
         ),
         ToastKind::Info,
      );
   }
}

#[cfg(test)] mod tests;
