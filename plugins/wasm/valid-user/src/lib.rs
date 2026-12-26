//! WASM `@0.2.0` port of `ValidUser` (`validUser`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod parse;
mod unknown;

use cache::PendingUserRead;
pub use cache::{
   ERROR_TTL_MS,
   MAX_IN_FLIGHT_READS,
   MAX_NEGATIVE_ENTRIES,
   MAX_USERS,
   NEGATIVE_TTL_MS,
   NegativeCache,
   UserEntry,
   UserLruCache,
   UserState,
   is_valid_snowflake,
};
use parse::{
   GuildCreatePayload,
   GuildMemberListUpdatePayload,
   MessageUsersPayload,
   ReadyPayload,
   UserProfilePayload,
   WireMember,
   WireUser,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   HostError,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
   RestResponse,
   RestRoute,
   StoreQuery,
   StoreSnapshotEntry,
   UiLeafTarget,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   Verdict,
   mentions::{
      Mention,
      Mentions,
      Place,
      word_around,
   },
};
use unknown::is_unknown_user;

/// The texts of a message.
pub fn valid_user_scopes() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::Id("msg".to_owned()))]
}

#[phencord_sdk::plugin_v2(
    id = "validUser",
    name = "ValidUser",
    description = "Replaces unknown-user mentions in messages with the person's name",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, Time, UiSurface],
    needs_v2 = [UiTapText, DiscordRestIntercept, DiscordStoreRead, DiscordRestRead],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_MEMBER_UPDATE",
        "GUILD_MEMBER_LIST_UPDATE",
    ],
    hooks = [GatewayEvent, IncomingMessage, UiText, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ValidUser {
   enabled:  bool,
   state:    UserState,
   mentions: Mentions,
}

impl ValidUser {
   pub fn state(&self) -> &UserState {
      &self.state
   }

   pub fn lookup_display_name(&mut self, user_id: &str) -> Option<&str> {
      self
         .state
         .users
         .get_touch(user_id)
         .map(UserEntry::display_name)
   }

   fn enqueue_rest_get_user(
      &mut self,
      cx: &mut CxV2<'_, NoSettings>,
      user_id: &str,
      now_ms: u64,
      generation: u64,
   ) {
      if self.state.pending_rest.len() >= cache::MAX_PENDING_READS {
         self.state.in_flight.remove(user_id);
         self
            .state
            .negative
            .insert(user_id.to_owned(), now_ms, ERROR_TTL_MS);
         return;
      }
      match cx.rest().rest_send(&RestRoute::GetUser(user_id.to_owned())) {
         Ok(req_id) => {
            self.state.pending_rest.insert(req_id, PendingUserRead {
               user_id: user_id.to_owned(),
               generation,
            });
         },
         Err(_) => {
            self.state.in_flight.remove(user_id);
            self
               .state
               .negative
               .insert(user_id.to_owned(), now_ms, ERROR_TTL_MS);
         },
      }
   }

   fn maybe_request_user(&mut self, cx: &mut CxV2<'_, NoSettings>, user_id: &str, now_ms: u64) {
      if !self.state.can_query_store(user_id, now_ms) {
         return;
      }
      self.state.in_flight.insert(user_id.to_owned());
      let generation = self.state.generation;
      match cx
         .rest()
         .store_read(&[StoreQuery::User(user_id.to_owned())])
      {
         Ok(req_id) => {
            self.state.pending.insert(req_id, PendingUserRead {
               user_id: user_id.to_owned(),
               generation,
            });
         },
         Err(_) => {
            self.enqueue_rest_get_user(cx, user_id, now_ms, generation);
         },
      }
   }

   fn resolve_or_fetch(
      &mut self,
      cx: &mut CxV2<'_, NoSettings>,
      user_id: &str,
      now_ms: u64,
   ) -> Option<String> {
      if let Some(name) = self.lookup_display_name(user_id) {
         return Some(name.to_owned());
      }
      self.maybe_request_user(cx, user_id, now_ms);
      None
   }

   /// Whom an unknown mention at `place` stands for.
   fn whose(&self, place: &Place, mention: Option<Mention>) -> Option<String> {
      match mention {
         Some(Mention::User(id)) => Some(id),
         Some(_) => None,
         // Something here only looks like a mention, or not all of them have
         // been drawn yet. One person needs no order.
         None => {
            let mut users = self.mentions.around(place).iter().filter_map(|m| {
               match m {
                  Mention::User(id) => Some(id),
                  _ => None,
               }
            });
            let first = users.next()?;
            users.all(|id| id == first).then(|| first.clone())
         },
      }
   }
}

impl Plugin for ValidUser {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      ValidUser::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ValidUser {
   fn manifest_v2() -> PluginManifestV2 {
      ValidUser::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.state.clear();
      self.mentions.clear();
      cx.ui_tap().set_ui_text_scopes(&valid_user_scopes())?;
      cx.rest()
         .subscribe_rest_responses(&[RestInterceptClass::UserProfile])?;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.state.clear();
      self.mentions.clear();
      let _ = cx.ui_tap().set_ui_text_scopes(&[]);
      let _ = cx.rest().subscribe_rest_responses(&[]);
   }

   fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      // Check event.name strictly BEFORE deserializing; zero serde_json::Value
      // DOM.
      match event.name.as_str() {
         "READY" => {
            if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
               if let Some(me) = ready.user.as_ref() {
                  me.apply(&mut self.state);
               }
               for user in &ready.users {
                  user.apply(&mut self.state);
               }
               for guild in &ready.guilds {
                  for member in &guild.members {
                     if let Some(user) = member.user.as_ref() {
                        user.apply(&mut self.state);
                     }
                  }
               }
            }
         },
         "GUILD_CREATE" => {
            if let Ok(guild) = serde_json::from_str::<GuildCreatePayload>(&event.payload_json) {
               for member in &guild.members {
                  if let Some(user) = member.user.as_ref() {
                     user.apply(&mut self.state);
                  }
               }
            }
         },
         "GUILD_MEMBER_UPDATE" => {
            if let Ok(member) = serde_json::from_str::<WireMember>(&event.payload_json) {
               if let Some(user) = member.user.as_ref() {
                  user.apply(&mut self.state);
               }
            }
         },
         "GUILD_MEMBER_LIST_UPDATE" => {
            if let Ok(list) =
               serde_json::from_str::<GuildMemberListUpdatePayload>(&event.payload_json)
            {
               for op in &list.ops {
                  if let Some(user) = op
                     .item
                     .as_ref()
                     .and_then(|i| i.member.as_ref())
                     .and_then(|m| m.user.as_ref())
                  {
                     user.apply(&mut self.state);
                  }
                  for item in &op.items {
                     if let Some(user) = item.member.as_ref().and_then(|m| m.user.as_ref()) {
                        user.apply(&mut self.state);
                     }
                  }
               }
            }
         },
         _ => {},
      }
   }

   fn on_incoming_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if self.enabled {
         if let Ok(msg) = serde_json::from_str::<MessageUsersPayload>(payload_json) {
            msg.apply(&mut self.state);
         }
         if self.mentions.read(payload_json) {
            let _ = cx.ui().request_refresh();
         }
      }
      Verdict::Pass
   }

   fn on_rest_intercept(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      ev: &RestInterceptEvent,
   ) -> Verdict {
      if self.enabled
         && ev.class == RestInterceptClass::UserProfile
         && (200..300).contains(&ev.status_code)
      {
         if let Ok(profile) = serde_json::from_str::<UserProfilePayload>(&ev.body_json) {
            profile.apply(&mut self.state);
         }
      }
      Verdict::Pass
   }

   fn on_ui_text(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      snap: &UiTextSnapshot,
   ) -> Vec<UiTextOp> {
      if !self.enabled || !snap.text.starts_with('@') {
         return Vec::new();
      }
      let Some(place) = word_around(&snap.id_path).and_then(Place::of) else {
         return Vec::new();
      };
      let unknown = is_unknown_user(&snap.text);
      let (mention, others_wait) = self.mentions.look_up(&place, unknown);
      if others_wait {
         let _ = cx.ui().request_refresh();
      }
      if !unknown {
         return Vec::new();
      }
      let Some(user_id) = self.whose(&place, mention) else {
         return Vec::new();
      };
      let now_ms = cx.time().now_ms().unwrap_or(0);
      self
         .resolve_or_fetch(cx, &user_id, now_ms)
         .map(|name| vec![UiTextOp::SetText(format!("@{name}"))])
         .unwrap_or_default()
   }

   fn on_store_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      let Some(pending) = self.state.pending.remove(&req_id) else {
         return;
      };
      if self.state.generation != pending.generation || !self.enabled {
         self.state.in_flight.remove(&pending.user_id);
         return;
      }
      if let Ok(entries) = res {
         if let Some(json) = entries
            .first()
            .filter(|entry| entry.found)
            .and_then(|entry| entry.snapshot_json.as_deref())
         {
            if let Ok(user) = serde_json::from_str::<WireUser>(json) {
               let uid = user.id.as_deref().unwrap_or(&pending.user_id);
               self.state.in_flight.remove(&pending.user_id);
               self
                  .state
                  .upsert_user(uid, user.username.as_deref(), user.global_name.as_deref());
               let _ = cx.ui().request_refresh();
               return;
            }
         }
      }
      let now_ms = cx.time().now_ms().unwrap_or(0);
      self.enqueue_rest_get_user(cx, &pending.user_id, now_ms, pending.generation);
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      let Some(pending) = self.state.pending_rest.remove(&req_id) else {
         return;
      };
      self.state.in_flight.remove(&pending.user_id);
      if self.state.generation != pending.generation || !self.enabled {
         return;
      }
      let now_ms = cx.time().now_ms().unwrap_or(0);
      match res {
         Ok(resp) if (200..=299).contains(&resp.status_code) => {
            if let Ok(user) = serde_json::from_str::<WireUser>(&resp.body_json) {
               let uid = user.id.as_deref().unwrap_or(&pending.user_id);
               self
                  .state
                  .upsert_user(uid, user.username.as_deref(), user.global_name.as_deref());
               let _ = cx.ui().request_refresh();
               return;
            }
            self
               .state
               .negative
               .insert(pending.user_id, now_ms, ERROR_TTL_MS);
         },
         Ok(resp) if resp.status_code == 404 => {
            self
               .state
               .negative
               .insert(pending.user_id, now_ms, NEGATIVE_TTL_MS);
         },
         _ => {
            self
               .state
               .negative
               .insert(pending.user_id, now_ms, ERROR_TTL_MS);
         },
      }
   }
}

#[cfg(test)] mod tests;
