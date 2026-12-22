//! WASM v0.2 port of `KeepCurrentChannel` (`keepCurrentChannel`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gateway;
mod store;

use std::collections::{
   HashMap,
   HashSet,
};

use gateway::{
   ChannelPayload,
   GuildPayload,
   ReadyPayload,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   NavRoute,
   NavigateStatus,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
};
pub use store::SavedChannelLocation;
use store::{
   KeepCurrentChannelPersisted,
   parse_snowflake_str,
};

const CHANNEL_HEADER_ANCHOR: &str = "channel-header";
const MAX_TRACKED_GUILDS: usize = 1024;
const MAX_TRACKED_CHANNELS: usize = 16_384;
const HEADER_POLL_DEBOUNCE_MS: u64 = 250;
const AWAITING_READY_TIMEOUT_MS: u64 = 15_000;
const RESTORE_GUARD_WINDOW_MS: u64 = 3_000;
const PENDING_GUILD_WINDOW_MS: u64 = 5_000;
const VISIBLE_REQ_TIMEOUT_MS: u64 = 5_000;

fn channel_header_targets() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
      CHANNEL_HEADER_ANCHOR.to_owned(),
   ))]
}

#[derive(Debug, Default)]
struct KeepChannelRuntime {
   channel_map_ready:       bool,
   seen_guilds:             HashSet<u64>,
   unavailable_guilds:      HashSet<u64>,
   channel_to_guild:        HashMap<u64, Option<u64>>,
   awaiting_ready_since_ms: Option<u64>,
   restore_guard:           Option<(u64, u64)>,
   pending_guild_restore:   Option<(u64, u64, Option<String>, u64)>,
}

#[phencord_sdk::plugin_v2(
    id = "keepCurrentChannel",
    name = "KeepCurrentChannel",
    description = "Attempt to navigate to the channel you were in before switching accounts or loading Discord.",
    authors = ["aerosstube"],
    tags = ["Utility", "Organisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [LocalStore, Gateway, Time],
    needs_v2 = [UiTapLayout, Navigation],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "CHANNEL_CREATE",
        "CHANNEL_UPDATE",
        "CHANNEL_DELETE",
    ],
    hooks = [GatewayEvent, UiLayout, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct KeepCurrentChannel {
   enabled:               bool,
   persisted:             KeepCurrentChannelPersisted,
   runtime:               KeepChannelRuntime,
   last_header_poll_ms:   Option<u64>,
   last_restored_user_id: u64,
   pending_visible_req:   Option<(u64, u64)>,
   /// Accounts Discord was logged in to before the plugin came up. Their user
   /// may have opened a channel already.
   earlier_logins:        HashSet<String>,
   /// Discord was logged in before the plugin came up. `earlier_logins` misses
   /// accounts that have no saved channel of their own.
   came_late:             bool,
   /// Restored if this request is answered with no open channel.
   restore_request:       Option<(u64, SavedChannelLocation, Option<String>)>,
}

impl KeepCurrentChannel {
   pub fn record_channel(
      &mut self,
      account_id: Option<&str>,
      guild_id: Option<&str>,
      channel_id: &str,
      now_ms: u64,
   ) {
      let _ = self
         .persisted
         .record_location(account_id, guild_id, channel_id, now_ms, false);
   }

   pub fn restore_channel(&self, account_id: Option<&str>) -> Option<SavedChannelLocation> {
      self.persisted.restore_location(account_id)
   }

   pub fn is_guild_seen(&self, guild_id: u64) -> bool {
      self.runtime.seen_guilds.contains(&guild_id)
   }

   pub fn is_known_route(&self, guild: Option<u64>, channel_id: u64) -> bool {
      match guild {
         Some(gid) => {
            self.runtime.seen_guilds.contains(&gid)
               && self.runtime.channel_to_guild.get(&channel_id) == Some(&Some(gid))
         },
         None => self.runtime.channel_to_guild.get(&channel_id) == Some(&None),
      }
   }

   fn insert_channel_mapping(&mut self, ch_id: u64, guild_id: Option<u64>) {
      if self.runtime.channel_to_guild.contains_key(&ch_id)
         || self.runtime.channel_to_guild.len() < MAX_TRACKED_CHANNELS
      {
         self.runtime.channel_to_guild.insert(ch_id, guild_id);
      }
   }

   fn ingest_guild_channels(&mut self, guild: &GuildPayload, gid: u64) {
      if self.runtime.seen_guilds.len() < MAX_TRACKED_GUILDS {
         self.runtime.seen_guilds.insert(gid);
      }
      for channels in [&guild.channels, &guild.threads].into_iter().flatten() {
         for ch in channels {
            if let Some(cid) = parse_snowflake_str(ch.id.as_deref()) {
               self.insert_channel_mapping(cid, Some(gid));
            }
         }
      }
   }

   fn persist_bounded(&self, cx: &mut CxV2<'_, NoSettings>) {
      if let Some(json) = self.persisted.serialize_bounded() {
         let _ = cx.store().set(store::STORE_KEY, &json);
      }
   }

   fn drop_and_persist(&mut self, cx: &mut CxV2<'_, NoSettings>, acct: Option<&str>, ch_id: &str) {
      if self.persisted.drop_location(acct, ch_id) {
         self.persist_bounded(cx);
      }
   }

   fn record_observed_channel(&mut self, cx: &mut CxV2<'_, NoSettings>, channel_id: u64) {
      if channel_id == 0 || !self.enabled {
         return;
      }
      let mono_ms = cx.time().now_ms().unwrap_or(0);
      if let Some(since) = self.runtime.awaiting_ready_since_ms {
         if mono_ms.saturating_sub(since) < AWAITING_READY_TIMEOUT_MS {
            return;
         }
         self.runtime.awaiting_ready_since_ms = None;
      }
      if !self.runtime.channel_map_ready {
         return;
      }
      if let Some((target, until)) = self.runtime.restore_guard {
         if channel_id == target || mono_ms >= until {
            self.runtime.restore_guard = None;
         } else {
            return;
         }
      }
      let Some(opt_guild) = self.runtime.channel_to_guild.get(&channel_id).copied() else {
         return;
      };
      let ch_str = channel_id.to_string();
      let guild_str = opt_guild.map(|g| g.to_string());
      let acct = cx.gateway().current_user_id().ok().flatten();
      let wall_ms = cx.time().unix_ms().unwrap_or(0);
      if self.persisted.record_location(
         acct.as_deref(),
         guild_str.as_deref(),
         &ch_str,
         wall_ms,
         true,
      ) {
         self.persist_bounded(cx);
      }
   }

   fn navigate_if_known(
      &mut self,
      cx: &mut CxV2<'_, NoSettings>,
      guild: Option<u64>,
      ch_id: u64,
      acct: Option<&str>,
      mono_ms: u64,
   ) {
      if !self.is_known_route(guild, ch_id) {
         self.drop_and_persist(cx, acct, &ch_id.to_string());
         return;
      }
      let route = match guild {
         Some(gid) => NavRoute::GuildChannel(gid.to_string(), ch_id.to_string()),
         None => NavRoute::DmChannel(ch_id.to_string()),
      };
      match cx.system().navigate(&route) {
         Ok(NavigateStatus::Navigated | NavigateStatus::AlreadyThere) => {
            self.runtime.restore_guard =
               Some((ch_id, mono_ms.saturating_add(RESTORE_GUARD_WINDOW_MS)));
            self.runtime.pending_guild_restore = None;
         },
         Ok(NavigateStatus::Unavailable) | Err(_) => {
            cx.log().debug(&format!(
               "keepCurrentChannel: navigation unavailable for {ch_id}"
            ));
         },
      }
   }

   fn attempt_restore(
      &mut self,
      cx: &mut CxV2<'_, NoSettings>,
      loc: &SavedChannelLocation,
      acct: Option<&str>,
      mono_ms: u64,
   ) {
      let Some(ch_id) = parse_snowflake_str(Some(&loc.channel_id)) else {
         self.drop_and_persist(cx, acct, &loc.channel_id);
         return;
      };
      let saved_guild = parse_snowflake_str(loc.guild_id.as_deref());
      if let Some(gid) = saved_guild {
         if self.runtime.unavailable_guilds.contains(&gid) {
            self.runtime.pending_guild_restore = Some((
               gid,
               ch_id,
               acct.map(str::to_owned),
               mono_ms.saturating_add(PENDING_GUILD_WINDOW_MS),
            ));
            return;
         }
      }
      self.navigate_if_known(cx, saved_guild, ch_id, acct, mono_ms);
   }

   pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
      if let Ok(Some(raw)) = cx.store().get(store::STORE_KEY) {
         if let Ok(mut loaded) = serde_json::from_str::<KeepCurrentChannelPersisted>(&raw) {
            loaded.enforce_caps(store::MAX_PERSISTED_ACCOUNTS);
            self.persisted = loaded;
         }
      }
      let has_saved = self.persisted.has_any();
      let mono_ms = cx.time().now_ms().unwrap_or(0);
      // The current user is the one that logged in first, whoever is shown.
      let first_login = cx.gateway().current_user_id().ok().flatten();
      let no_user = first_login.is_none();
      self.came_late = !no_user;
      self.earlier_logins = first_login.into_iter().collect();
      for id in self.persisted.by_account.keys() {
         if cx.gateway().is_own_account(id).unwrap_or(false) {
            self.earlier_logins.insert(id.clone());
         }
      }
      self.runtime = KeepChannelRuntime {
         awaiting_ready_since_ms: (has_saved && no_user).then_some(mono_ms),
         ..KeepChannelRuntime::default()
      };
      self.last_header_poll_ms = None;
      self.pending_visible_req = None;
      self.restore_request = None;
      self.enabled = true;
      cx.ui_tap().set_ui_targets(&channel_header_targets())?;
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
      let polled = self.pending_visible_req.take().map(|(req_id, _)| req_id);
      let restore = self.restore_request.take().map(|(req_id, ..)| req_id);
      for req_id in polled.into_iter().chain(restore) {
         let _ = cx.rest().cancel_request(req_id);
      }
      self.earlier_logins.clear();
      self.came_late = false;
      self.enabled = false;
      self.last_header_poll_ms = None;
      self.last_restored_user_id = 0;
      self.persisted = KeepCurrentChannelPersisted::default();
      self.runtime = KeepChannelRuntime::default();
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn handle_gateway_event_inner(&mut self, cx: &mut CxV2<'_, NoSettings>, event: &GatewayEvent) {
      match event.name.as_str() {
         "READY" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            let ready_uid = ready
               .user
               .as_ref()
               .and_then(|u| parse_snowflake_str(u.id.as_deref()))
               .or_else(|| parse_snowflake_str(event.current_user_id.as_deref()))
               .or_else(|| {
                  parse_snowflake_str(cx.gateway().current_user_id().ok().flatten().as_deref())
               });
            let acct = ready_uid.map(|id| id.to_string());
            self.runtime = KeepChannelRuntime {
               channel_map_ready: true,
               ..KeepChannelRuntime::default()
            };
            // Index DMs before guild channels so multi-guild accounts never
            // drop DM routes.
            for dm in ready.private_channels.iter().flatten() {
               if let Some(cid) = parse_snowflake_str(dm.id.as_deref()) {
                  self.insert_channel_mapping(cid, None);
               }
            }
            for g in ready.guilds.iter().flatten() {
               let Some(gid) = parse_snowflake_str(g.id.as_deref()) else {
                  continue;
               };
               if g.unavailable == Some(true) {
                  if self.runtime.unavailable_guilds.len() < MAX_TRACKED_GUILDS {
                     self.runtime.unavailable_guilds.insert(gid);
                  }
               } else {
                  self.ingest_guild_channels(g, gid);
               }
            }
            let prev = self.last_restored_user_id;
            self.last_restored_user_id = ready_uid.unwrap_or(u64::MAX);
            let should_restore = ready_uid.map_or(prev == 0, |uid| prev != uid);
            let late = acct.as_ref().is_some_and(|id| {
               self.earlier_logins.remove(id)
                  || (self.came_late && !self.persisted.by_account.contains_key(id))
            });
            if should_restore {
               // It would be checked against the channels of another account.
               self.restore_request = None;
               if let Some(saved) = self.restore_channel(acct.as_deref()) {
                  if late {
                     if let Ok(req_id) = cx.system().request_visible_channel() {
                        self.restore_request = Some((req_id, saved, acct));
                        return;
                     }
                  }
                  let mono_ms = cx.time().now_ms().unwrap_or(0);
                  self.attempt_restore(cx, &saved, acct.as_deref(), mono_ms);
               }
            }
         },
         "GUILD_CREATE" => {
            let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
               return;
            };
            if guild.unavailable == Some(true) {
               return;
            }
            let Some(gid) = parse_snowflake_str(guild.id.as_deref()) else {
               return;
            };
            let mono_ms = cx.time().now_ms().unwrap_or(0);
            self.runtime.unavailable_guilds.remove(&gid);
            self.ingest_guild_channels(&guild, gid);
            let pending = match self.runtime.pending_guild_restore.take() {
               Some((pg, ch, acct, exp)) if pg == gid && mono_ms <= exp => Some((ch, acct)),
               other => {
                  self.runtime.pending_guild_restore = other;
                  None
               },
            };
            if let Some((ch_id, acct)) = pending {
               self.navigate_if_known(cx, Some(gid), ch_id, acct.as_deref(), mono_ms);
            }
         },
         "GUILD_DELETE" => {
            let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
               return;
            };
            if guild.unavailable == Some(true) {
               return;
            }
            if let Some(gid) = parse_snowflake_str(guild.id.as_deref()) {
               self.runtime.seen_guilds.remove(&gid);
               self.runtime.unavailable_guilds.remove(&gid);
               self.runtime.channel_to_guild.retain(|_, g| *g != Some(gid));
            }
         },
         "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
            if let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) {
               if let Some(cid) = parse_snowflake_str(ch.id.as_deref()) {
                  self.insert_channel_mapping(cid, parse_snowflake_str(ch.guild_id.as_deref()));
               }
            }
         },
         "CHANNEL_DELETE" => {
            if let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) {
               if let Some(cid) = parse_snowflake_str(ch.id.as_deref()) {
                  self.runtime.channel_to_guild.remove(&cid);
               }
            }
         },
         _ => {},
      }
   }

   pub fn handle_gateway_event(&mut self, cx: &mut CxV2<'_, NoSettings>, event: &GatewayEvent) {
      if self.enabled {
         self.handle_gateway_event_inner(cx, event);
      }
   }

   pub fn poll_visible_channel_from_header(&mut self, cx: &mut CxV2<'_, NoSettings>) {
      if !self.enabled {
         return;
      }
      let mono_ms = cx.time().now_ms().unwrap_or(0);
      if self
         .last_header_poll_ms
         .is_some_and(|prev| mono_ms.saturating_sub(prev) < HEADER_POLL_DEBOUNCE_MS)
      {
         return;
      }
      if !self.runtime.channel_map_ready {
         return;
      }
      if self
         .runtime
         .awaiting_ready_since_ms
         .is_some_and(|since| mono_ms.saturating_sub(since) < AWAITING_READY_TIMEOUT_MS)
      {
         return;
      }
      if let Some((req_id, sent_ms)) = self.pending_visible_req {
         if mono_ms.saturating_sub(sent_ms) < VISIBLE_REQ_TIMEOUT_MS {
            return;
         }
         let _ = cx.rest().cancel_request(req_id);
         self.pending_visible_req = None;
      }
      self.last_header_poll_ms = Some(mono_ms);
      if let Ok(req_id) = cx.system().request_visible_channel() {
         self.pending_visible_req = Some((req_id, mono_ms));
      }
   }
}

impl Plugin for KeepCurrentChannel {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      KeepCurrentChannel::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for KeepCurrentChannel {
   fn manifest_v2() -> PluginManifestV2 {
      KeepCurrentChannel::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      self.handle_gateway_event(cx, event);
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      let is_header = node.id_name.as_deref() == Some(CHANNEL_HEADER_ANCHOR)
         || node.automation_id.as_deref() == Some(CHANNEL_HEADER_ANCHOR);
      if is_header {
         self.poll_visible_channel_from_header(cx);
      }
      Vec::new()
   }

   fn on_visible_channel(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      channel_id: Option<&str>,
   ) {
      let restore = self.restore_request.take_if(|(id, ..)| *id == req_id);
      if let Some((_, saved, acct)) = restore {
         if channel_id.is_none() {
            let mono_ms = cx.time().now_ms().unwrap_or(0);
            self.attempt_restore(cx, &saved, acct.as_deref(), mono_ms);
         }
         return;
      }
      if self.pending_visible_req.map(|(id, _)| id) != Some(req_id) {
         return;
      }
      self.pending_visible_req = None;
      if let Some(ch_id) = parse_snowflake_str(channel_id) {
         self.record_observed_channel(cx, ch_id);
      }
   }
}

#[cfg(test)] mod tests;
