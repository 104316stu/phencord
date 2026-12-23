//! WASM `@0.3.0` port of `AccountPanelServerProfile`
//! (`accountPanelServerProfile`), wired to the verified account panel anchors
//! and owner-gated host profile modal trigger.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod decode;
mod types;

use std::collections::{
   HashMap,
   VecDeque,
};

pub use decode::{
   CachedGuildProfile,
   CachedGuildSummary,
   parse_store_channel_guild,
   truncate_utf8,
   validate_snowflake,
};
use decode::{
   MAX_TOAST_BYTES,
   parse_mouse_guild_id,
   parse_store_guild,
   parse_user_profile_event,
};
use phencord_sdk::{
   BoundedCache,
   Cx,
   CxV2,
   DispatchPhase,
   DynamicMenuItem,
   HostError,
   MenuKind,
   MenuTarget,
   MouseButton,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
   StoreQuery,
   StoreSnapshotEntry,
   ToastKind,
   UiLeafTarget,
   UiMouseBinding,
   UiMouseEvent,
   UiMouseVerdict,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
};
pub use types::{
   ACTION_ALT_CLICK,
   ACTION_PRIMARY_CLICK,
   ANCHOR_ACCOUNT_ROW,
   ANCHOR_ACCOUNT_TARGET,
   ANCHOR_ACCOUNT_TRIGGER,
   AccountPanelServerProfileSettings,
   ITEM_VIEW_MAIN_PROFILE,
   ITEM_VIEW_SERVER_PROFILE,
   OPEN_PROFILE_PANEL_ID,
   PANEL_ID,
   ProfileMode,
};
use types::{
   MAX_CACHED_GUILDS,
   MAX_CACHED_PROFILES,
   MAX_PENDING_REQUESTS,
   OpenProfileRequest,
   PanelSnapshot,
   PendingStore,
};

#[phencord_sdk::plugin_v2(
    id = "accountPanelServerProfile",
    name = "AccountPanelServerProfile",
    description = "Right click your account panel in the bottom left to view your profile in the current server",
    authors = ["aerosstube"],
    tags = ["Appearance", "Servers"],
    default_enabled = false,
    requires_restart = false,
    deps = [],
    needs = [Notifications, Gateway],
    needs_v2 = [
        UiTapLayout,
        UiTapMouse,
        ContextMenus,
        SettingsPanelSnapshot,
        DiscordStoreRead,
        DiscordRestIntercept,
        Navigation,
    ],
    hooks = [UiLayout, UiMouse, MenuContributor, AsyncCallbacks],
)]
#[derive(Debug)]
pub struct AccountPanelServerProfile {
   enabled:                   bool,
   prioritize_server_profile: bool,
   last_mode:                 ProfileMode,
   active_guild_id:           Option<String>,
   guilds:                    BoundedCache<CachedGuildSummary>,
   profiles:                  BoundedCache<CachedGuildProfile>,
   pending_visible:           HashMap<u64, bool>,
   pending_visible_order:     VecDeque<u64>,
   pending_store:             HashMap<u64, PendingStore>,
   pending_store_order:       VecDeque<u64>,
}

impl Default for AccountPanelServerProfile {
   fn default() -> Self {
      Self {
         enabled:                   false,
         prioritize_server_profile: false,
         last_mode:                 ProfileMode::Main,
         active_guild_id:           None,
         guilds:                    BoundedCache::new(MAX_CACHED_GUILDS),
         profiles:                  BoundedCache::new(MAX_CACHED_PROFILES),
         pending_visible:           HashMap::new(),
         pending_visible_order:     VecDeque::new(),
         pending_store:             HashMap::new(),
         pending_store_order:       VecDeque::new(),
      }
   }
}

impl AccountPanelServerProfile {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }

   pub fn last_mode(&self) -> ProfileMode {
      self.last_mode
   }

   pub fn active_guild_id(&self) -> Option<&str> {
      self.active_guild_id.as_deref()
   }

   pub fn cached_profile(&self, guild_id: &str) -> Option<&CachedGuildProfile> {
      self.profiles.get(guild_id)
   }

   fn account_targets() -> [UiTarget; 3] {
      [
         UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            ANCHOR_ACCOUNT_TRIGGER.to_owned(),
         )),
         UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            ANCHOR_ACCOUNT_TARGET.to_owned(),
         )),
         UiTarget::Leaf(UiLeafTarget::IdOrAutomation(ANCHOR_ACCOUNT_ROW.to_owned())),
      ]
   }

   fn toast(cx: &mut CxV2<'_, AccountPanelServerProfileSettings>, body: &str, kind: ToastKind) {
      let clamped = truncate_utf8(body, MAX_TOAST_BYTES);
      let _ = cx.system().show_typed_toast(clamped, kind);
   }

   fn publish_snapshot(&self, cx: &mut CxV2<'_, AccountPanelServerProfileSettings>) {
      let active_gid = self.active_guild_id.as_deref();
      let snap = PanelSnapshot {
         prioritize_server_profile: self.prioritize_server_profile,
         mode:                      self.last_mode,
         active_guild_id:           active_gid,
         active_guild:              active_gid.and_then(|gid| self.guilds.get(gid)),
         active_profile:            active_gid.and_then(|gid| self.profiles.get(gid)),
      };
      if let Ok(json) = serde_json::to_string(&snap) {
         let _ = cx.ui_tap().publish_panel_snapshot(PANEL_ID, &json);
      }
   }

   fn track_visible(&mut self, req_id: u64, open_on_resolve: bool) {
      while self.pending_visible.len() >= MAX_PENDING_REQUESTS {
         let Some(evict) = self.pending_visible_order.pop_front() else {
            break;
         };
         self.pending_visible.remove(&evict);
      }
      self.pending_visible_order.push_back(req_id);
      self.pending_visible.insert(req_id, open_on_resolve);
   }

   fn track_store(
      &mut self,
      cx: &mut CxV2<'_, AccountPanelServerProfileSettings>,
      req_id: u64,
      entry: PendingStore,
   ) {
      while self.pending_store.len() >= MAX_PENDING_REQUESTS {
         let Some(evict) = self.pending_store_order.pop_front() else {
            break;
         };
         if self.pending_store.remove(&evict).is_some() {
            let _ = cx.rest().cancel_request(evict);
         }
      }
      self.pending_store_order.push_back(req_id);
      self.pending_store.insert(req_id, entry);
   }

   fn dispatch_open_profile(
      &mut self,
      cx: &mut CxV2<'_, AccountPanelServerProfileSettings>,
      guild_id: Option<String>,
   ) -> bool {
      let valid_gid = guild_id.and_then(|g| validate_snowflake(&g).map(str::to_owned));
      let user_id = cx
         .gateway()
         .current_user_id()
         .ok()
         .flatten()
         .and_then(|u| validate_snowflake(&u).map(str::to_owned));
      let req = OpenProfileRequest {
         user_id:  user_id.as_deref(),
         guild_id: valid_gid.as_deref(),
      };
      let Ok(json) = serde_json::to_string(&req) else {
         return false;
      };
      let ok = cx
         .ui_tap()
         .publish_panel_snapshot(OPEN_PROFILE_PANEL_ID, &json)
         .is_ok();
      if !ok {
         Self::toast(cx, "Profile modal unavailable", ToastKind::Failure);
         return false;
      }
      match valid_gid {
         Some(gid) => {
            self.active_guild_id = Some(gid.clone());
            self.last_mode = ProfileMode::Server;
            if let Ok(req_id) = cx.rest().store_read(&[StoreQuery::Guild(gid.clone())]) {
               self.track_store(cx, req_id, PendingStore::Guild { expected_gid: gid });
            }
         },
         None => {
            self.last_mode = ProfileMode::Main;
         },
      }
      self.publish_snapshot(cx);
      true
   }

   fn request_open_server_profile(
      &mut self,
      cx: &mut CxV2<'_, AccountPanelServerProfileSettings>,
      hint_guild_id: Option<String>,
   ) -> bool {
      if let Some(gid) = hint_guild_id.and_then(|g| validate_snowflake(&g).map(str::to_owned)) {
         return self.dispatch_open_profile(cx, Some(gid));
      }
      if let Ok(req_id) = cx.system().request_visible_channel() {
         self.track_visible(req_id, true);
         return true;
      }
      let fallback = self.active_guild_id.clone();
      if fallback.is_none() {
         Self::toast(
            cx,
            "No active server; showing main profile",
            ToastKind::Info,
         );
      }
      self.dispatch_open_profile(cx, fallback)
   }
}

impl Plugin for AccountPanelServerProfile {
   type Settings = AccountPanelServerProfileSettings;

   fn manifest() -> PluginManifest {
      AccountPanelServerProfile::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for AccountPanelServerProfile {
   fn manifest_v2() -> PluginManifestV2 {
      AccountPanelServerProfile::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui_tap().set_ui_targets(&Self::account_targets())?;
      if let Err(err) = cx.ui_tap().register_menu_contributor(&[MenuKind::User]) {
         let _ = cx.ui_tap().set_ui_targets(&[]);
         return Err(err.into());
      }
      if let Err(err) = cx
         .rest()
         .subscribe_rest_responses(&[RestInterceptClass::UserProfile])
      {
         let _ = cx.ui_tap().unregister_menu_contributors();
         let _ = cx.ui_tap().set_ui_targets(&[]);
         return Err(err.into());
      }
      self.prioritize_server_profile = cx.settings().prioritize_server_profile;
      self.last_mode = if self.prioritize_server_profile {
         ProfileMode::Server
      } else {
         ProfileMode::Main
      };
      self.active_guild_id = None;
      self.guilds.clear();
      self.profiles.clear();
      self.pending_visible.clear();
      self.pending_visible_order.clear();
      self.pending_store.clear();
      self.pending_store_order.clear();
      self.enabled = true;
      if let Ok(req_id) = cx.system().request_visible_channel() {
         self.track_visible(req_id, false);
      }
      self.publish_snapshot(cx);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      for req_id in self.pending_store_order.drain(..) {
         let _ = cx.rest().cancel_request(req_id);
      }
      self.pending_store.clear();
      self.pending_visible.clear();
      self.pending_visible_order.clear();
      self.guilds.clear();
      self.profiles.clear();
      self.active_guild_id = None;
      let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
      let _ = cx.rest().subscribe_rest_responses(&[]);
      let _ = cx.ui_tap().unregister_menu_contributors();
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      value: &phencord_sdk::SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      if let ("prioritizeServerProfile", phencord_sdk::SettingValue::Bool(v)) = (key, value) {
         self.prioritize_server_profile = *v;
         self.last_mode = if *v {
            ProfileMode::Server
         } else {
            ProfileMode::Main
         };
         let _ = cx.ui_tap().set_ui_targets(&Self::account_targets());
         self.publish_snapshot(cx);
      }
   }

   fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, snap: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let target_id = snap.id_name.clone().or_else(|| snap.automation_id.clone());
      let mut ops = Vec::with_capacity(2);
      ops.push(UiOp::AttachMouseDown(UiMouseBinding {
         action_id:    ACTION_ALT_CLICK.to_owned(),
         button:       MouseButton::Right,
         phase:        DispatchPhase::Capture,
         target_id:    target_id.clone(),
         payload_json: None,
      }));
      if self.prioritize_server_profile {
         ops.push(UiOp::AttachMouseDown(UiMouseBinding {
            action_id: ACTION_PRIMARY_CLICK.to_owned(),
            button: MouseButton::Left,
            phase: DispatchPhase::Capture,
            target_id,
            payload_json: None,
         }));
      }
      ops
   }

   fn on_ui_mouse_action(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      ev: &UiMouseEvent,
   ) -> UiMouseVerdict {
      if !self.enabled || ev.phase != DispatchPhase::Capture {
         return UiMouseVerdict::default();
      }
      let hint_gid = ev.payload_json.as_deref().and_then(parse_mouse_guild_id);
      let handled = match (
         self.prioritize_server_profile,
         ev.action_id.as_str(),
         ev.button,
      ) {
         (false, ACTION_ALT_CLICK, MouseButton::Right)
         | (true, ACTION_PRIMARY_CLICK, MouseButton::Left) => {
            self.request_open_server_profile(cx, hint_gid)
         },
         (true, ACTION_ALT_CLICK, MouseButton::Right) => self.dispatch_open_profile(cx, None),
         _ => false,
      };
      UiMouseVerdict {
         stop_propagation: handled,
      }
   }

   fn build_menu_items(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      if !self.enabled || target.kind != MenuKind::User {
         return Vec::new();
      }
      let self_uid = cx.gateway().current_user_id().ok().flatten();
      let (Some(target_uid), Some(self_uid)) = (target.user_id.as_deref(), self_uid.as_deref())
      else {
         return Vec::new();
      };
      if target_uid != self_uid {
         return Vec::new();
      }
      if target
         .guild_id
         .as_deref()
         .and_then(validate_snowflake)
         .is_none()
      {
         return Vec::new();
      }
      let mut items = Vec::with_capacity(2);
      items.push(DynamicMenuItem {
         item_id:  ITEM_VIEW_SERVER_PROFILE.to_owned(),
         label:    "View Server Profile".to_owned(),
         sublabel: None,
         danger:   false,
         disabled: false,
      });
      if self.prioritize_server_profile {
         items.push(DynamicMenuItem {
            item_id:  ITEM_VIEW_MAIN_PROFILE.to_owned(),
            label:    "View Main Profile".to_owned(),
            sublabel: None,
            danger:   false,
            disabled: false,
         });
      }
      items
   }

   fn on_menu_click(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      item_id: &str,
      target: &MenuTarget,
   ) {
      if !self.enabled || target.kind != MenuKind::User {
         return;
      }
      match item_id {
         ITEM_VIEW_SERVER_PROFILE => {
            let gid = target
               .guild_id
               .as_deref()
               .and_then(validate_snowflake)
               .map(str::to_owned);
            let _ = self.request_open_server_profile(cx, gid);
         },
         ITEM_VIEW_MAIN_PROFILE if self.prioritize_server_profile => {
            let _ = self.dispatch_open_profile(cx, None);
         },
         _ => {},
      }
   }

   fn on_visible_channel(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      channel_id: Option<&str>,
   ) {
      let Some(open_on_resolve) = self.pending_visible.remove(&req_id) else {
         return;
      };
      self.pending_visible_order.retain(|&id| id != req_id);
      if !self.enabled {
         return;
      }
      let Some(cid) = channel_id.and_then(validate_snowflake).map(str::to_owned) else {
         self.active_guild_id = None;
         if open_on_resolve {
            Self::toast(
               cx,
               "No active server; showing main profile",
               ToastKind::Info,
            );
            let _ = self.dispatch_open_profile(cx, None);
         } else {
            self.publish_snapshot(cx);
         }
         return;
      };
      if let Ok(store_req_id) = cx.rest().store_read(&[StoreQuery::Channel(cid)]) {
         self.track_store(cx, store_req_id, PendingStore::Channel { open_on_resolve });
      } else if open_on_resolve {
         let fallback = self.active_guild_id.clone();
         let _ = self.dispatch_open_profile(cx, fallback);
      }
   }

   fn on_rest_intercept(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      ev: &RestInterceptEvent,
   ) -> Verdict {
      if !self.enabled || ev.class != RestInterceptClass::UserProfile || ev.status_code >= 400 {
         return Verdict::Pass;
      }
      let Some(self_uid) = cx.gateway().current_user_id().ok().flatten() else {
         return Verdict::Pass;
      };
      if let Some(profile) = parse_user_profile_event(ev.guild_id.as_deref(), &ev.body_json) {
         if profile.user_id.as_deref() != Some(self_uid.as_str()) {
            return Verdict::Pass;
         }
         let gid = profile.guild_id.clone();
         self.profiles.insert(gid.clone(), profile);
         if self.active_guild_id.is_none() || self.active_guild_id.as_deref() == Some(gid.as_str())
         {
            self.active_guild_id = Some(gid);
            self.publish_snapshot(cx);
         }
      }
      Verdict::Pass
   }

   fn on_store_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      let Some(pending) = self.pending_store.remove(&req_id) else {
         return;
      };
      self.pending_store_order.retain(|&id| id != req_id);
      if !self.enabled {
         return;
      }
      let raw = res
         .ok()
         .and_then(|entries| entries.first())
         .filter(|e| e.found)
         .and_then(|e| e.snapshot_json.as_deref());
      match pending {
         PendingStore::Channel { open_on_resolve } => {
            let gid = raw.and_then(parse_store_channel_guild).and_then(|(_, g)| g);
            self.active_guild_id = gid.clone();
            if open_on_resolve {
               if gid.is_none() {
                  Self::toast(
                     cx,
                     "No active server; showing main profile",
                     ToastKind::Info,
                  );
               }
               let _ = self.dispatch_open_profile(cx, gid);
            } else {
               self.publish_snapshot(cx);
            }
         },
         PendingStore::Guild { expected_gid } => {
            let Some(summary) = raw.and_then(parse_store_guild) else {
               return;
            };
            let matches_active = self.active_guild_id.as_deref() == Some(expected_gid.as_str())
               || self.active_guild_id.as_deref() == Some(summary.id.as_str());
            self.guilds.insert(summary.id.clone(), summary);
            if matches_active {
               self.publish_snapshot(cx);
            }
         },
      }
   }
}

#[cfg(test)] mod tests;
