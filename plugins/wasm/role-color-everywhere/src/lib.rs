//! WASM `@0.2.0` port of `RoleColorEverywhere` (`roleColorEverywhere`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod color;
mod gateway;
mod places;
mod roles;
mod settings;
mod unknown;

use std::collections::BTreeMap;

pub use color::apply_saturation;
use gateway::{
   GuildDeletePayload,
   GuildPayload,
   MemberListUpdatePayload,
   MemberPayload,
   MembersChunkPayload,
   MessageCreatePayload,
   ReadyPayload,
   ReadySupplementalPayload,
   RoleDeletePayload,
   RoleEventPayload,
   TypingStartPayload,
   VoiceStatePayload,
   parse_u64_id,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   HostError,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   StoreSnapshotEntry,
   TextContext,
   TextRunColor,
   UiColor,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   Verdict,
   mentions::word_around,
};
use places::{
   CHANNEL_LIST_ID,
   DM_LIST_ID,
   is_name_in_dialog,
};
pub use places::{
   Place,
   role_color_targets,
   role_color_text_scopes,
};
use roles::RoleCache;
pub use settings::RoleColorEverywhereSettings;
use unknown::Unknown;

const MAX_RUN_OPS: usize = 8;
/// Groups of the member list whose color is remembered.
const MAX_GROUPS: usize = 64;

/// What is open on the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Open {
   #[default]
   Unknown,
   /// Direct messages and groups, nobody has a role there.
   Dms,
   Guild(u64),
}

fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
   let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
   if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   head.parse::<u64>().ok().filter(|&n| n != 0)
}

fn find_path_id(path: &[String], prefixes: &[&str]) -> Option<u64> {
   for seg in path.iter().rev() {
      for prefix in prefixes {
         if let Some(id) = parse_prefixed_u64(seg, prefix) {
            return Some(id);
         }
      }
   }
   None
}

fn path_has_prefix(path: &[String], prefix: &str) -> bool {
   path.iter().any(|s| s.starts_with(prefix))
}

fn rgba(rgb: u32) -> UiColor {
   UiColor::Rgba(((rgb & 0x00FF_FFFF) << 8) | 0xFF)
}

fn paint(rgb: Option<u32>) -> Vec<UiTextOp> {
   rgb.map(|rgb| UiTextOp::SetColor(rgba(rgb)))
      .into_iter()
      .collect()
}

#[phencord_sdk::plugin_v2(
    id = "roleColorEverywhere",
    name = "RoleColorEverywhere",
    description = "Colors names in voice channels, reactions, polls and the member list, role headings, mentions and, if you turn it on, messages by role",
    authors = ["aerosstube"],
    tags = ["Roles", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage],
    needs_v2 = [UiTapLayout, UiTapText, DiscordStoreRead],
    gateway_events = [
        "READY",
        "READY_SUPPLEMENTAL",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "GUILD_ROLE_CREATE",
        "GUILD_ROLE_UPDATE",
        "GUILD_ROLE_DELETE",
        "GUILD_MEMBER_UPDATE",
        "GUILD_MEMBER_LIST_UPDATE",
        "GUILD_MEMBERS_CHUNK",
        "VOICE_STATE_UPDATE",
        "MESSAGE_CREATE",
        "TYPING_START",
    ],
    hooks = [GatewayEvent, IncomingMessage, UiLayout, UiText, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct RoleColorEverywhere {
   enabled:      bool,
   cache:        RoleCache,
   unknown:      Unknown,
   open:         Open,
   /// Where each of the text scopes is.
   places:       Vec<Place>,
   /// The name of a group in the member list and its number of people are two
   /// texts. This is the color of the first one by the id both stand in.
   group_colors: BTreeMap<String, u32>,
}

impl RoleColorEverywhere {
   pub fn member_color(&self, guild_id: u64, user_id: u64) -> Option<u32> {
      self.cache.member_color(guild_id, user_id)
   }

   pub fn role_header_color(&self, guild_id: Option<u64>, header_text: &str) -> Option<u32> {
      self.cache.role_header_color(guild_id, header_text)
   }

   fn sync_ui(
      &mut self,
      cx: &mut CxV2<'_, RoleColorEverywhereSettings>,
   ) -> Result<(), PluginError> {
      let s = *cx.settings();
      let (places, scopes): (Vec<Place>, Vec<UiTarget>) =
         role_color_text_scopes(s).into_iter().unzip();
      self.places = places;
      cx.ui_tap().set_ui_targets(&role_color_targets(s))?;
      cx.ui_tap().set_ui_text_scopes(&scopes)?;
      Ok(())
   }

   fn open_guild(&self) -> Option<u64> {
      match self.open {
         Open::Guild(gid) => Some(gid),
         Open::Unknown | Open::Dms => None,
      }
   }

   fn hear_message(&mut self, cx: &mut CxV2<'_, RoleColorEverywhereSettings>, json: &str) {
      let Ok(msg) = serde_json::from_str::<MessageCreatePayload>(json) else {
         return;
      };
      self.cache.ingest_message(&msg);
      let channel = parse_u64_id(msg.channel_id.as_deref());
      let Some(gid) = parse_u64_id(msg.guild_id.as_deref())
         .or_else(|| self.cache.guild_for_channel(channel?))
         .or_else(|| self.open_guild())
      else {
         return;
      };
      let ask_now = cx.settings().chat_mentions && self.open_guild() == Some(gid);
      for mention in &msg.mentions {
         if let Some(uid) = parse_u64_id(mention.user.id.as_deref()) {
            if !self.cache.knows(gid, uid) {
               self.unknown.note_mention(gid, uid);
               if ask_now {
                  self.unknown.want((gid, uid));
               }
            }
         }
      }
      if ask_now {
         self.ask(cx);
      }
   }

   fn hear_voice_state(
      &mut self,
      voice_users: bool,
      guild: Option<&str>,
      state: &VoiceStatePayload,
   ) {
      let guild = parse_u64_id(guild);
      let user = parse_u64_id(state.user_id.as_deref());
      if let Some((gid, member)) = guild.zip(state.member.as_ref()) {
         self.cache.ingest_member(gid, user, member);
      }
      if let Some((gid, uid)) = guild.zip(user) {
         let joined = state.channel_id.is_some();
         self.unknown.note_voice(gid, uid, joined);
         if joined && voice_users && self.open_guild() == Some(gid) {
            self.want_person(gid, uid);
         }
      }
   }

   fn ask_open_guild(&mut self, cx: &mut CxV2<'_, RoleColorEverywhereSettings>) {
      let Some(gid) = self.open_guild() else {
         return;
      };
      let s = *cx.settings();
      let mut people = Vec::new();
      if s.voice_users {
         people.extend(self.unknown.voice_in(gid));
      }
      if s.chat_mentions {
         people.extend(self.unknown.mentions_in(gid));
      }
      for uid in people {
         self.want_person(gid, uid);
      }
      self.ask(cx);
   }

   /// Notes somebody whose roles are not known yet.
   fn want_person(&mut self, gid: u64, uid: u64) {
      if !self.cache.knows(gid, uid) {
         self.unknown.want((gid, uid));
      }
   }

   fn ask(&mut self, cx: &mut CxV2<'_, RoleColorEverywhereSettings>) {
      self.unknown.ask(|queries| cx.rest().store_read(queries));
   }

   fn color_name(&self, name: &str) -> Vec<UiTextOp> {
      paint(self.cache.color_for_name(self.open_guild(), name))
   }

   /// Leaves the username under a name as it is.
   fn color_shown_name(&self, name: &str) -> Vec<UiTextOp> {
      paint(
         self
            .open_guild()
            .and_then(|gid| self.cache.color_for_shown_name(gid, name)),
      )
   }

   fn color_in_member_list(&mut self, snap: &UiTextSnapshot) -> Vec<UiTextOp> {
      // `mh.0.kmember-list-rows.k<group>.0` around the heading of a group,
      // `mh.0.kmember-list-rows.k<user>.kmb-<user>.1.0.0` around a name.
      let Some(around) = snap.id_path.last().filter(|id| id.starts_with("mh.")) else {
         return Vec::new();
      };
      if let Some((_, user)) = around.split_once(".kmb-") {
         let uid = user.split('.').next().and_then(|id| id.parse().ok());
         return paint(
            self
               .open_guild()
               .zip(uid)
               .and_then(|(gid, uid)| self.cache.member_color(gid, uid)),
         );
      }
      let is_count = snap.text.trim_start().starts_with('—');
      if is_count {
         return paint(self.group_colors.get(around).copied());
      }
      let color = self.cache.role_header_color(self.open_guild(), &snap.text);
      match color {
         Some(rgb) => {
            if self.group_colors.len() >= MAX_GROUPS {
               self.group_colors.clear();
            }
            self.group_colors.insert(around.clone(), rgb);
         },
         None => {
            self.group_colors.remove(around);
         },
      }
      paint(color)
   }

   fn color_in_chat(&self, s: RoleColorEverywhereSettings, snap: &UiTextSnapshot) -> Vec<UiTextOp> {
      let gid = self.open_guild();
      if matches!(
         snap.context,
         TextContext::MessageAuthor | TextContext::ReplyAuthor
      ) {
         let author = find_path_id(&snap.id_path, &[
            "message-row-",
            "message-header-",
            "message-author-",
         ])
         .and_then(|mid| self.cache.message_author_color(gid, mid));
         return match author {
            Some(rgb) => paint(Some(rgb)),
            None => self.color_name(&snap.text),
         };
      }
      let mut ops = Vec::new();
      // Mentions, links and code keep the color they have in a message.
      let is_plain = word_around(&snap.id_path).is_none();
      if s.color_chat_messages && is_plain && path_has_prefix(&snap.id_path, "message-content-") {
         let author = find_path_id(&snap.id_path, &["message-content-", "message-row-"])
            .and_then(|mid| self.cache.message_author_color(gid, mid));
         ops = paint(author.map(|rgb| apply_saturation(rgb, s.message_saturation)));
      }
      if s.chat_mentions {
         ops.extend(self.tint_mention_runs(gid, snap, true));
         if ops.is_empty() && snap.text.starts_with('@') {
            return self.color_name(&snap.text);
         }
      }
      ops
   }

   fn tint_mention_runs(
      &self,
      gid: Option<u64>,
      snap: &UiTextSnapshot,
      require_at: bool,
   ) -> Vec<UiTextOp> {
      let mut ops = Vec::new();
      for run in &snap.runs {
         if ops.len() >= MAX_RUN_OPS {
            break;
         }
         let start = run.start_byte as usize;
         let end = run.end_byte as usize;
         let Some(slice) = snap.text.get(start..end) else {
            continue;
         };
         if require_at && !slice.trim_start().starts_with('@') {
            continue;
         }
         if let Some(rgb) = self.cache.color_for_name(gid, slice) {
            ops.push(UiTextOp::SetRunColor(TextRunColor {
               run_index: run.run_index,
               color:     rgba(rgb),
            }));
         }
      }
      ops
   }
}

impl Plugin for RoleColorEverywhere {
   type Settings = RoleColorEverywhereSettings;

   fn manifest() -> PluginManifest {
      RoleColorEverywhere::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for RoleColorEverywhere {
   fn manifest_v2() -> PluginManifestV2 {
      RoleColorEverywhere::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.sync_ui(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.cache.clear_all();
      self.unknown = Unknown::default();
      self.group_colors.clear();
      self.places.clear();
      self.open = Open::Unknown;
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().set_ui_text_scopes(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      let _ = self.sync_ui(cx);
      self.ask_open_guild(cx);
      let _ = cx.ui().request_refresh();
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      match event.name.as_str() {
         "READY" => {
            if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
               self.cache.ingest_ready(&ready);
            }
         },
         "READY_SUPPLEMENTAL" => {
            let more = serde_json::from_str::<ReadySupplementalPayload>(&event.payload_json);
            let more = more.unwrap_or_default();
            for (guild, members) in more.guilds.iter().zip(&more.merged_members) {
               if let Some(gid) = parse_u64_id(guild.id.as_deref()) {
                  for member in &members.0 {
                     self.cache.ingest_member(gid, None, member);
                  }
               }
            }
            let voice_users = cx.settings().voice_users;
            for guild in &more.guilds {
               if let Some(gid) = parse_u64_id(guild.id.as_deref()) {
                  self.unknown.clear_voice(gid);
               }
               for state in &guild.voice_states {
                  self.hear_voice_state(voice_users, guild.id.as_deref(), state);
               }
            }
            self.ask(cx);
         },
         "VOICE_STATE_UPDATE" => {
            if let Ok(state) = serde_json::from_str::<VoiceStatePayload>(&event.payload_json) {
               let voice_users = cx.settings().voice_users;
               self.hear_voice_state(voice_users, state.guild_id.as_deref(), &state);
               self.ask(cx);
            }
         },
         "GUILD_CREATE" => {
            if let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) {
               self.cache.ingest_guild(&guild);
            }
         },
         "GUILD_DELETE" => {
            if let Ok(del) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json) {
               if del.unavailable != Some(true) {
                  if let Some(gid) = parse_u64_id(del.id.as_deref()) {
                     self.cache.remove_guild(gid);
                     self.unknown.drop_guild(gid);
                  }
               }
            }
         },
         "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
            if let Ok(ev) = serde_json::from_str::<RoleEventPayload>(&event.payload_json) {
               if let (Some(gid), Some(role)) = (parse_u64_id(ev.guild_id.as_deref()), &ev.role) {
                  self.cache.ingest_role(gid, role);
                  self.cache.recompute_guild_member_colors(gid);
                  let _ = cx.ui().request_refresh();
               }
            }
         },
         "GUILD_ROLE_DELETE" => {
            if let Ok(ev) = serde_json::from_str::<RoleDeletePayload>(&event.payload_json) {
               if let (Some(gid), Some(rid)) = (
                  parse_u64_id(ev.guild_id.as_deref()),
                  parse_u64_id(ev.role_id.as_deref()),
               ) {
                  self.cache.remove_role(gid, rid);
                  let _ = cx.ui().request_refresh();
               }
            }
         },
         // Note: `GUILD_MEMBER_ADD` is accepted here defensively though the
         // manifest declares only events in `ALLOWED_GATEWAY_EVENTS`
         // (`GUILD_MEMBER_UPDATE`, `GUILD_MEMBER_LIST_UPDATE`).
         "GUILD_MEMBER_UPDATE" | "GUILD_MEMBER_ADD" => {
            if let Ok(member) = serde_json::from_str::<MemberPayload>(&event.payload_json) {
               if let Some(gid) = parse_u64_id(member.guild_id.as_deref()) {
                  self.cache.ingest_member(gid, None, &member);
               }
            }
         },
         "GUILD_MEMBER_LIST_UPDATE" => {
            if let Ok(list) = serde_json::from_str::<MemberListUpdatePayload>(&event.payload_json) {
               self.cache.ingest_member_list(&list);
            }
         },
         // What Discord asked its server for, the authors of a channel it
         // opens for example.
         "GUILD_MEMBERS_CHUNK" => {
            if let Ok(chunk) = serde_json::from_str::<MembersChunkPayload>(&event.payload_json) {
               if let Some(gid) = parse_u64_id(chunk.guild_id.as_deref()) {
                  for member in &chunk.members {
                     self.cache.ingest_member(gid, None, member);
                  }
                  let _ = cx.ui().request_refresh();
               }
            }
         },
         "MESSAGE_CREATE" => self.hear_message(cx, &event.payload_json),
         "TYPING_START" => {
            if let Ok(typing) = serde_json::from_str::<TypingStartPayload>(&event.payload_json) {
               if let (Some(gid), Some(member)) =
                  (parse_u64_id(typing.guild_id.as_deref()), &typing.member)
               {
                  self
                     .cache
                     .ingest_member(gid, parse_u64_id(typing.user_id.as_deref()), member);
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
         self.hear_message(cx, payload_json);
      }
      Verdict::Pass
   }

   fn on_store_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      let members = self.unknown.answer(req_id, res.unwrap_or_default());
      let news = members.iter().filter(|&&(gid, ref member)| {
         let user = parse_u64_id(member.user_id.as_deref());
         !user.is_some_and(|uid| self.cache.knows(gid, uid))
      });
      let news: Vec<_> = news.collect();
      for (gid, member) in &news {
         self.cache.ingest_member(*gid, None, member);
      }
      let visible = match self.open {
         Open::Guild(open) => news.iter().any(|&&(gid, _)| gid == open),
         Open::Unknown => !news.is_empty(),
         Open::Dms => false,
      };
      if visible {
         let _ = cx.ui().request_refresh();
      }
      self.ask(cx);
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      match (node.id_name.as_deref(), node.id_number) {
         (Some(CHANNEL_LIST_ID), Some(gid)) => {
            let changed = self.open != Open::Guild(gid);
            self.open = Open::Guild(gid);
            if changed {
               self.ask_open_guild(cx);
            }
         },
         (Some(DM_LIST_ID), _) => self.open = Open::Dms,
         _ => {},
      }
      Vec::new()
   }

   fn on_ui_text(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      snap: &UiTextSnapshot,
   ) -> Vec<UiTextOp> {
      if !self.enabled || self.open == Open::Dms {
         return Vec::new();
      }
      match self.places.get(usize::from(snap.matched_scope_idx)) {
         Some(Place::Chat) => self.color_in_chat(*cx.settings(), snap),
         Some(Place::MemberList) => self.color_in_member_list(snap),
         Some(Place::Voice) => self.color_shown_name(&snap.text),
         Some(Place::Dialog) if is_name_in_dialog(*cx.settings(), &snap.id_path) => {
            self.color_shown_name(&snap.text)
         },
         Some(Place::Typing) => self.tint_mention_runs(self.open_guild(), snap, false),
         Some(Place::Dialog) | None => Vec::new(),
      }
   }
}

#[cfg(test)] mod tests;
