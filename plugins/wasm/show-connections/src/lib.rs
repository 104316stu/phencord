//! WASM `@0.2.0` port of `ShowConnections` (`showConnections`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod model;
mod parse;
mod urls;

use std::collections::{
   BTreeMap,
   BTreeSet,
};

pub use model::{
   ConnectionEntry,
   ConnectionsCache,
   MAX_CACHED_USERS,
   UserConnections,
   spacing_gap_px,
};
use parse::{
   UserProfileResponse,
   truncate_utf8,
};
use phencord_sdk::{
   Cx,
   CxV2,
   HostError,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
   RestResponse,
   RestRoute,
   SettingValue,
   Settings,
   ToastKind,
   UiActionEvent,
   UiBadge,
   UiBoxSpec,
   UiElement,
   UiIconButtonSpec,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   UiSurfaceKind,
   Verdict,
   profile::{
      OpenProfile,
      Profile,
   },
};
pub use urls::{
   ALLOWED_CONNECTION_HOSTS,
   build_connection_url,
   percent_encode_segment,
   platform_display_name,
   platform_icon_name,
   validate_connection_url,
};

pub const PANEL_ID: &str = "showConnections";
const ACTION_CONNECTION_CLICK: &str = "show-connections-click";
const MAX_SURFACE_BADGES: usize = 16;
const MAX_ROW_BUTTONS: usize = 16;
const MAX_TOOLTIP_BYTES: usize = 256;
const MAX_WAITING: usize = 8;
/// The host takes no shorter time.
const PROFILE_WAIT_MS: u64 = 1_000;

#[derive(Clone, Debug, PartialEq, Settings)]
pub struct ShowConnectionsSettings {
   #[setting(
        key = "iconSpacing",
        label = "Icon Spacing",
        description = "Space between the icons of linked accounts",
        default = "1",
        options = [("Compact", "0"), ("Cozy", "1"), ("Roomy", "2")]
    )]
   pub icon_spacing: String,
}

impl Default for ShowConnectionsSettings {
   fn default() -> Self {
      Self {
         icon_spacing: "1".to_owned(),
      }
   }
}

#[phencord_sdk::plugin_v2(
    id = "showConnections",
    name = "ShowConnections",
    description = "Shows linked accounts as icons on small profiles and next to direct messages. Click an icon to open the account's page.",
    authors = ["aerosstube"],
    tags = ["Friends", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [UiSurface, Notifications],
    needs_v2 = [
        DiscordRestIntercept,
        DiscordRestRead,
        Timers,
        UiTapLayout,
        OpenUrl,
        ClipboardWrite,
        SettingsPanelSnapshot,
    ],
    hooks = [UiLayout, UiAction, AsyncCallbacks, TimerCallback],
)]
#[derive(Debug, Default)]
pub struct ShowConnections {
   enabled:       bool,
   cache:         ConnectionsCache,
   active_badges: BTreeSet<String>,
   last_snapshot: Option<String>,
   /// People whose open profile has not been read, with the timer that asks for
   /// it or the request.
   waiting:       BTreeMap<String, Waiting>,
   profile:       OpenProfile,
}

/// Discord keeps profiles for a while and does not ask for them again, so one
/// it has read before the plugin came never passes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waiting {
   Timer(u64),
   Request(u64),
}

impl ShowConnections {
   pub fn cache(&self) -> &ConnectionsCache {
      &self.cache
   }

   fn sync_panel_and_badges(&mut self, cx: &mut CxV2<'_, ShowConnectionsSettings>) {
      let settings = cx.settings().clone();
      let gap_px = spacing_gap_px(&settings.icon_spacing);
      let snap = self.cache.panel_snapshot_json(gap_px);
      if self.last_snapshot.as_deref() != Some(snap.as_str())
         && cx.ui_tap().publish_panel_snapshot(PANEL_ID, &snap).is_ok()
      {
         self.last_snapshot = Some(snap);
      }

      let mut next_badges = BTreeSet::new();
      if let Some(user) = self.cache.last_user() {
         for (idx, acc) in user.accounts.iter().take(MAX_SURFACE_BADGES).enumerate() {
            let badge_id = format!("conn-{}-{idx}", user.user_id);
            let raw_tooltip = match acc.profile_url.as_deref() {
               Some(url) => format!("{}: {} ({url})", acc.label, acc.name),
               None => format!("{}: {}", acc.label, acc.name),
            };
            let tooltip = truncate_utf8(&raw_tooltip, MAX_TOOLTIP_BYTES).to_owned();
            let _ = cx.ui().upsert_badge(&UiBadge {
               id:        badge_id.clone(),
               target_id: user.user_id.clone(),
               surface:   UiSurfaceKind::UserProfile,
               text:      if acc.verified {
                  format!("{} ✓", acc.label)
               } else {
                  acc.label.clone()
               },
               tooltip:   Some(tooltip),
               color_hex: None,
            });
            next_badges.insert(badge_id);
         }
      }
      for stale in self.active_badges.difference(&next_badges) {
         let _ = cx.ui().remove_badge(stale);
      }
      self.active_badges = next_badges;
   }

   /// Asks for a profile that is open although nobody has read it. The answer
   /// to Discord's own request is given a moment to arrive first.
   fn wait_for_profile(&mut self, cx: &mut CxV2<'_, ShowConnectionsSettings>, uid: String) {
      if self.waiting.len() >= MAX_WAITING || self.waiting.contains_key(&uid) {
         return;
      }
      if let Ok(timer) = cx.system().set_timer(PROFILE_WAIT_MS, false) {
         self.waiting.insert(uid, Waiting::Timer(timer));
      }
   }

   fn read_profile(&mut self, cx: &mut CxV2<'_, ShowConnectionsSettings>, body_json: &str) {
      let Ok(profile) = serde_json::from_str::<UserProfileResponse>(body_json) else {
         return;
      };
      if self.cache.record_profile(&profile).is_some() {
         self.sync_panel_and_badges(cx);
         let _ = cx.ui().request_refresh();
      }
   }

   fn open_or_copy(cx: &mut CxV2<'_, ShowConnectionsSettings>, url: &str) {
      if cx.system().open_url(url).is_ok() {
         let _ = cx
            .system()
            .show_typed_toast("Opened connection link", ToastKind::Success);
         return;
      }
      Self::copy_or_notify(cx, url, "connection link");
   }

   fn copy_or_notify(cx: &mut CxV2<'_, ShowConnectionsSettings>, value: &str, label: &str) {
      match cx.system().copy_text(value) {
         Ok(true) => {
            let _ = cx
               .system()
               .show_typed_toast(&format!("Copied {label}: {value}"), ToastKind::Success);
         },
         _ => {
            let _ = cx
               .system()
               .show_typed_toast(&format!("Failed to copy {label}"), ToastKind::Failure);
         },
      }
   }
}

impl Plugin for ShowConnections {
   type Settings = ShowConnectionsSettings;

   fn manifest() -> PluginManifest {
      ShowConnections::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ShowConnections {
   fn manifest_v2() -> PluginManifestV2 {
      ShowConnections::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.last_snapshot = None;
      cx.rest()
         .subscribe_rest_responses(&[RestInterceptClass::UserProfile])?;
      cx.ui_tap().set_ui_targets(&OpenProfile::targets())?;
      self.sync_panel_and_badges(cx);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.cache.clear();
      self.last_snapshot = None;
      self.profile = OpenProfile::default();
      for waiting in std::mem::take(&mut self.waiting).into_values() {
         let _ = match waiting {
            Waiting::Timer(id) => cx.system().cancel_timer(id),
            Waiting::Request(id) => cx.rest().cancel_request(id),
         };
      }
      for badge_id in std::mem::take(&mut self.active_badges) {
         let _ = cx.ui().remove_badge(&badge_id);
      }
      let _ = cx.rest().subscribe_rest_responses(&[]);
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if self.enabled {
         self.sync_panel_and_badges(cx);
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
      self.read_profile(cx, &ev.body_json);
      Verdict::Pass
   }

   fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, _now_ms: u64) {
      let Some((uid, waiting)) = self
         .waiting
         .iter_mut()
         .find(|(_, waiting)| **waiting == Waiting::Timer(timer_id))
      else {
         return;
      };
      if self.cache.is_known(uid) {
         let uid = uid.clone();
         self.waiting.remove(&uid);
         return;
      }
      match cx
         .rest()
         .rest_send(&RestRoute::GetUserProfile(uid.clone(), None))
      {
         Ok(request) => *waiting = Waiting::Request(request),
         Err(_) => {
            let uid = uid.clone();
            self.waiting.remove(&uid);
         },
      }
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      let Some(uid) = self
         .waiting
         .iter()
         .find(|(_, waiting)| **waiting == Waiting::Request(req_id))
         .map(|(uid, _)| uid.clone())
      else {
         return;
      };
      self.waiting.remove(&uid);
      if let Ok(response) = res {
         if (200..300).contains(&response.status_code) {
            self.read_profile(cx, &response.body_json);
         }
      }
      // Whatever came, this profile is not asked for again.
      self.cache.mark_known(&uid);
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      if let Some(changed) = self.profile.name(node) {
         if changed {
            let _ = cx.ui().request_refresh();
         }
         return Vec::new();
      }
      let Some(Profile {
         user_id: uid,
         beside_dm,
      }) = self.profile.body(node)
      else {
         return Vec::new();
      };
      let Some(user) = self.cache.get(&uid) else {
         if !self.cache.is_known(&uid) {
            self.wait_for_profile(cx, uid);
         }
         return Vec::new();
      };
      let settings = cx.settings().clone();
      let gap_px = spacing_gap_px(&settings.icon_spacing);
      let children: Vec<UiLeafElement> = user
         .accounts
         .iter()
         .take(MAX_ROW_BUTTONS)
         .map(|acc| {
            let raw_tooltip = match acc.profile_url.as_deref() {
               Some(url) => format!("{} — {} (click to open link: {url})", acc.label, acc.name),
               None => format!("{} — {} (click to copy handle)", acc.label, acc.name),
            };
            let tooltip = truncate_utf8(&raw_tooltip, MAX_TOOLTIP_BYTES).to_owned();
            let payload = acc
               .profile_url
               .as_deref()
               .map_or_else(|| format!("{}: {}", acc.label, acc.name), str::to_owned);
            UiLeafElement::IconButton(UiIconButtonSpec {
               action_id:    ACTION_CONNECTION_CLICK.to_owned(),
               icon_name:    acc.icon_name.to_owned(),
               tooltip:      Some(tooltip),
               target_id:    Some(user.user_id.clone()),
               payload_json: Some(payload),
               color:        None,
               active:       acc.verified,
            })
         })
         .collect();
      if children.is_empty() {
         return Vec::new();
      }
      vec![UiOp::PushElement(UiElement::Row(UiBoxSpec {
         gap_px: Some(gap_px),
         padding_px: beside_dm.then_some(12.0),
         children,
      }))]
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled || action.action_id != ACTION_CONNECTION_CLICK {
         return;
      }
      let Some(payload) = action.payload_json.as_deref() else {
         return;
      };
      if payload.starts_with("https://") {
         if validate_connection_url(payload) {
            Self::open_or_copy(cx, payload);
         } else {
            let _ = cx
               .system()
               .show_typed_toast("Blocked unsafe connection link", ToastKind::Failure);
         }
      } else if !payload.is_empty() {
         Self::copy_or_notify(cx, payload, "connection");
      }
   }
}

#[cfg(test)] mod tests;
