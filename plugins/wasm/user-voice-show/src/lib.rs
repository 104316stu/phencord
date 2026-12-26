//! WASM port of `UserVoiceShow` (`userVoiceShow`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gateway;
mod state;

use std::collections::BTreeMap;

use gateway::{
   ChannelPayload,
   GuildPayload,
   MessagePayload,
   ReadyPayload,
   UserPayload,
   VoiceStatePayload,
   VoiceStatesPayload,
};
use phencord_sdk::{
   BoundedCache,
   Cx,
   CxV2,
   GatewayEvent,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   TextContext,
   UiBoxSpec,
   UiColor,
   UiElement,
   UiIconSpec,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   UiTextSpec,
   Verdict,
   json_id_str,
};
pub use state::{
   UserVoiceShowSettings,
   VoiceChannelPresence,
};

const MAX_VOICE_STATE_ENTRIES: usize = 1024;
/// Channels of all servers one can talk in.
const MAX_CHANNEL_NAMES: usize = 8192;
/// Messages whose author is remembered.
const MAX_MSG_AUTHORS: usize = 2048;
/// Letters of a channel's name in the member list, the rest is cut off.
const MAX_LETTERS_IN_LIST: usize = 12;
/// The name Discord's servers send for a channel the account may not view.
const NAME_OF_HIDDEN: &str = "___hidden___";
/// What Discord shows for it.
const SHOWN_FOR_HIDDEN: &str = "No Access";

/// A person in the member list, its number is the person.
const MEMBER_ID: &str = "member";
/// The name on a profile, two levels inside the line it stands in.
const PROFILE_NAME_ID: &str = "profile-open-name";
/// Around the whole profile, its number is the person.
const PROFILE_ID: &str = "profile-loading";
/// A message, with the name of its author in it.
const MESSAGE_ID: &str = "msg";
const MESSAGE_AUTHOR_PREFIX: &str = "message-author-";
const COLOR_GREEN: u32 = 0x23A5_5AFF;

fn places(settings: UserVoiceShowSettings) -> Vec<UiTarget> {
   let id = |id: &str| UiLeafTarget::Id(id.to_owned());
   let mut places = Vec::new();
   if settings.show_in_member_list {
      places.push(UiTarget::Leaf(id(MEMBER_ID)));
   }
   if settings.show_in_user_profile_modal {
      places.push(UiTarget::ParentOf(ParentTarget {
         child: id(PROFILE_NAME_ID),
         depth: 2,
      }));
   }
   places
}

fn text_places(settings: UserVoiceShowSettings) -> Vec<UiTarget> {
   settings
      .show_in_messages
      .then(|| UiTarget::Leaf(UiLeafTarget::Id(MESSAGE_ID.to_owned())))
      .into_iter()
      .collect()
}

/// The person whose name on a profile `node` is around.
fn person_on_profile(node: &UiNodeSnapshot) -> Option<u64> {
   node
      .ancestors
      .iter()
      .find(|around| around.id_name.as_deref() == Some(PROFILE_ID))?
      .id_number
}

/// The name of a channel, short enough to leave room for the person.
fn shortened(name: &str) -> String {
   if name.chars().count() <= MAX_LETTERS_IN_LIST {
      return name.to_owned();
   }
   let start: String = name.chars().take(MAX_LETTERS_IN_LIST - 1).collect();
   format!("{}…", start.trim_end())
}

fn word(text: String) -> UiLeafElement {
   UiLeafElement::Text(UiTextSpec {
      text,
      color: Some(UiColor::Rgba(COLOR_GREEN)),
      font_size_px: Some(11.0),
      bold: false,
      tooltip: None,
   })
}

fn speaker_and(channel: String) -> [UiLeafElement; 2] {
   let speaker = UiLeafElement::Icon(UiIconSpec {
      icon_name: "VoiceNormal".to_owned(),
      size_px:   Some(14.0),
      color:     Some(UiColor::Rgba(COLOR_GREEN)),
      tooltip:   None,
   });
   [speaker, word(channel)]
}

fn row(children: Vec<UiLeafElement>) -> UiOp {
   UiOp::PushElement(UiElement::Row(UiBoxSpec {
      gap_px: Some(3.0),
      padding_px: None,
      children,
   }))
}

#[phencord_sdk::plugin_v2(
    id = "userVoiceShow",
    name = "UserVoiceShow",
    description = "Shows which voice channel people are in, in the member list, on their profiles and after their names in chat",
    authors = ["aerosstube"],
    tags = ["Voice", "Appearance", "Friends"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage],
    needs_v2 = [UiTapLayout, UiTapText],
    gateway_events = [
        "READY",
        "READY_SUPPLEMENTAL",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "CHANNEL_CREATE",
        "CHANNEL_UPDATE",
        "VOICE_STATE_UPDATE",
        "VOICE_STATE_UPDATE_BATCH",
        "PASSIVE_UPDATE_V2",
    ],
    hooks = [GatewayEvent, IncomingMessage, UiLayout, UiText],
)]
#[derive(Debug)]
pub struct UserVoiceShow {
   enabled:        bool,
   channel_names:  BoundedCache<String>,
   presence:       BTreeMap<String, VoiceChannelPresence>,
   /// The same people by [`VoiceChannelPresence::since`].
   presence_order: BTreeMap<u64, String>,
   /// Who wrote which message.
   msg_authors:    BoundedCache<String>,
}

impl Default for UserVoiceShow {
   fn default() -> Self {
      Self {
         enabled:        false,
         channel_names:  BoundedCache::new(MAX_CHANNEL_NAMES),
         presence:       BTreeMap::new(),
         presence_order: BTreeMap::new(),
         msg_authors:    BoundedCache::new(MAX_MSG_AUTHORS),
      }
   }
}

impl UserVoiceShow {
   pub fn presence_for_user(&self, user_id: &str) -> Option<&VoiceChannelPresence> {
      self.presence.get(user_id)
   }

   fn record_channel(&mut self, channel: ChannelPayload) -> Option<(String, String)> {
      const VOICE: u64 = 2;
      const GROUP: u64 = 3;
      const STAGE: u64 = 13;
      if channel
         .kind
         .is_some_and(|kind| !matches!(kind, VOICE | GROUP | STAGE))
      {
         return None;
      }
      let id = channel.id?;
      let name = channel.name?;
      let trimmed = name.trim();
      if trimmed.is_empty() {
         return None;
      }
      let owned = if trimmed == NAME_OF_HIDDEN {
         SHOWN_FOR_HIDDEN.to_owned()
      } else {
         trimmed.to_owned()
      };
      self.channel_names.insert(id.clone(), owned.clone());
      Some((id, owned))
   }

   /// Works in that somebody joined, moved or left. `false` if nothing is to
   /// be shown differently, as when people mute themselves.
   fn change_voice_state(&mut self, state: VoiceStatePayload, account: Option<&str>) -> bool {
      let Some(user_id) = state.user_id else {
         return false;
      };
      let Some(channel_id) = state.channel_id else {
         return self.leave(&user_id, state.guild_id.as_deref());
      };
      let channel_name = self
         .channel_names
         .get(&channel_id)
         .cloned()
         .unwrap_or_else(|| "Voice".to_owned());
      let known = self.presence.get(&user_id);
      let changed = known.is_none_or(|known| known.channel_name != channel_name);
      let since = match known {
         Some(known) => known.since,
         None => self.make_room_for(&user_id),
      };
      self.presence.insert(user_id, VoiceChannelPresence {
         account: account.map(str::to_owned),
         guild_id: state.guild_id,
         channel_id,
         channel_name,
         since,
      });
      changed
   }

   /// The place of somebody new. Who came first is forgotten when there are too
   /// many.
   fn make_room_for(&mut self, user_id: &str) -> u64 {
      while self.presence.len() >= MAX_VOICE_STATE_ENTRIES {
         let Some((_, oldest)) = self.presence_order.pop_first() else {
            break;
         };
         self.presence.remove(&oldest);
      }
      let since = self
         .presence_order
         .last_key_value()
         .map_or(0, |(last, _)| last + 1);
      self.presence_order.insert(since, user_id.to_owned());
      since
   }

   /// Whoever left this server may be in voice elsewhere by now.
   fn leave(&mut self, user_id: &str, guild_id: Option<&str>) -> bool {
      let known = self.presence.get(user_id);
      let Some(known) = known.filter(|known| known.guild_id.as_deref() == guild_id) else {
         return false;
      };
      self.presence_order.remove(&known.since);
      self.presence.remove(user_id);
      true
   }

   fn forget(&mut self, gone: impl Fn(&VoiceChannelPresence) -> bool) {
      let order = &mut self.presence_order;
      self.presence.retain(|_, presence| {
         let gone = gone(presence);
         if gone {
            order.remove(&presence.since);
         }
         !gone
      });
   }

   fn ingest_guild(&mut self, guild: GuildPayload, account: Option<&str>) {
      let changed = guild.partial_updates.and_then(|partial| partial.channels);
      for channel in guild.channels.into_iter().chain(changed).flatten() {
         self.record_channel(channel);
      }
      for mut state in guild.voice_states.into_iter().flatten() {
         state.guild_id.clone_from(&guild.id);
         self.change_voice_state(state, account);
      }
   }
}

impl Plugin for UserVoiceShow {
   type Settings = UserVoiceShowSettings;

   fn manifest() -> PluginManifest {
      UserVoiceShow::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for UserVoiceShow {
   fn manifest_v2() -> PluginManifestV2 {
      UserVoiceShow::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      let settings = *cx.settings();
      cx.ui_tap().set_ui_targets(&places(settings))?;
      cx.ui_tap().set_ui_text_scopes(&text_places(settings))?;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.channel_names.clear();
      self.presence.clear();
      self.presence_order.clear();
      self.msg_authors.clear();
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().set_ui_text_scopes(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if self.enabled {
         let settings = *cx.settings();
         let _ = cx.ui_tap().set_ui_targets(&places(settings));
         let _ = cx.ui_tap().set_ui_text_scopes(&text_places(settings));
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      let account = event.current_user_id.as_deref();
      let changed = match event.name.as_str() {
         // The second one tells who was in a voice channel when Discord
         // connected.
         "READY" | "READY_SUPPLEMENTAL" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            if event.name == "READY" {
               self.forget(|presence| presence.account.as_deref() == account);
            }
            for guild in ready.guilds.into_iter().flatten() {
               self.ingest_guild(guild, account);
            }
            true
         },
         "GUILD_CREATE" => {
            let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
               return;
            };
            self.ingest_guild(guild, account);
            true
         },
         "GUILD_DELETE" => {
            let Ok(GuildPayload { id: Some(id), .. }) = serde_json::from_str(&event.payload_json)
            else {
               return;
            };
            // Another account may still be there.
            self.forget(|presence| {
               presence.guild_id.as_ref() == Some(&id) && presence.account.as_deref() == account
            });
            true
         },
         "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            let Some((cid, cname)) = self.record_channel(ch) else {
               return;
            };
            let mut changed = false;
            for presence in self.presence.values_mut() {
               if presence.channel_id == cid && presence.channel_name != cname {
                  presence.channel_name.clone_from(&cname);
                  changed = true;
               }
            }
            changed
         },
         "VOICE_STATE_UPDATE" => {
            let Ok(state) = serde_json::from_str::<VoiceStatePayload>(&event.payload_json) else {
               return;
            };
            self.change_voice_state(state, account)
         },
         "VOICE_STATE_UPDATE_BATCH" | "PASSIVE_UPDATE_V2" => {
            let Ok(states) = serde_json::from_str::<VoiceStatesPayload>(&event.payload_json) else {
               return;
            };
            let mut changed = false;
            for user in states.removed_voice_states.iter().flatten() {
               if let Some(user) = json_id_str(Some(user)) {
                  changed |= self.leave(&user, states.guild_id.as_deref());
               }
            }
            for mut state in states.voice_states.into_iter().flatten() {
               state.guild_id = state.guild_id.or_else(|| states.guild_id.clone());
               changed |= self.change_voice_state(state, account);
            }
            changed
         },
         _ => return,
      };
      if changed {
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_incoming_message_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if self.enabled {
         if let Ok(MessagePayload {
            id: Some(id),
            author: Some(UserPayload { id: Some(author) }),
         }) = serde_json::from_str(payload_json)
         {
            self.msg_authors.insert(id, author);
         }
      }
      Verdict::Pass
   }

   fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || self.presence.is_empty() {
         return Vec::new();
      }
      let is_member = node.id_name.as_deref() == Some(MEMBER_ID);
      let person = if is_member {
         node.id_number
      } else {
         person_on_profile(node)
      };
      let Some(presence) = person.and_then(|person| self.presence.get(&person.to_string())) else {
         return Vec::new();
      };
      let name = shortened(&presence.channel_name);
      let mut children = speaker_and(name).to_vec();
      if !is_member {
         // Nothing to see, but the gap behind it keeps the rest off the name.
         children.insert(0, word(String::new()));
      }
      vec![row(children)]
   }

   fn on_ui_text(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      snap: &UiTextSnapshot,
   ) -> Vec<UiTextOp> {
      if !self.enabled || snap.context != TextContext::MessageAuthor {
         return Vec::new();
      }
      snap
         .id_path
         .last()
         .and_then(|name| name.strip_prefix(MESSAGE_AUTHOR_PREFIX))
         .and_then(|message| self.msg_authors.get(message))
         .and_then(|author| self.presence.get(author))
         .map(|presence| UiTextOp::SetText(format!("{} (🔊 {})", snap.text, presence.channel_name)))
         .into_iter()
         .collect()
   }
}

#[cfg(test)] mod tests;
