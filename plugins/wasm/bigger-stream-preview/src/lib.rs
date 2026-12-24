//! `BiggerStreamPreview` (`biggerStreamPreview`): "View Stream Preview" in the
//! menu of a person who streams.
//!
//! Phencord asks Discord for the preview and shows it. The plugin knows who
//! streams where.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::BTreeMap;

use phencord_sdk::{
   Cx,
   CxV2,
   DynamicMenuItem,
   GatewayEvent,
   MenuKind,
   MenuRow,
   MenuTarget,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   UiPanelItem,
   deserialize_opt_id,
};
use serde::{
   Deserialize,
   Deserializer,
};

/// Phencord shows the preview of the stream in this panel item.
pub const PANEL_ID: &str = "biggerStreamPreview:open";
const MENU_ITEM_ID: &str = "view-stream-preview";
const MAX_STREAMS: usize = 2_048;

fn list_or_null<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
   D: Deserializer<'de>,
   T: Deserialize<'de>,
{
   Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Deserialize)]
struct VoiceState {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   user_id:     Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   channel_id:  Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   guild_id:    Option<String>,
   #[serde(default)]
   self_stream: Option<bool>,
}

/// A server, a call, or several changes at once.
#[derive(Debug, Deserialize)]
struct VoiceStates {
   /// Of a server.
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:           Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   guild_id:     Option<String>,
   /// Of a call.
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   channel_id:   Option<String>,
   #[serde(default)]
   unavailable:  Option<bool>,
   #[serde(default, deserialize_with = "list_or_null")]
   voice_states: Vec<VoiceState>,
}

#[derive(Debug, Deserialize)]
struct Supplemental {
   #[serde(default, deserialize_with = "list_or_null")]
   guilds: Vec<VoiceStates>,
}

/// Where somebody streams.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stream {
   /// `None` in a call.
   guild:   Option<String>,
   channel: String,
}

#[phencord_sdk::plugin_v2(
    id = "biggerStreamPreview",
    name = "BiggerStreamPreview",
    description = "This plugin allows you to enlarge stream previews",
    authors = ["aerosstube"],
    tags = ["Media", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, UiSurface],
    needs_v2 = [ContextMenus, DiscordRestRead],
    gateway_events = [
        "READY",
        "READY_SUPPLEMENTAL",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "CALL_CREATE",
        "CALL_DELETE",
        "VOICE_STATE_UPDATE",
        "VOICE_STATE_UPDATE_BATCH",
    ],
    hooks = [GatewayEvent, MenuContributor],
)]
#[derive(Debug, Default)]
pub struct BiggerStreamPreview {
   /// By the person.
   streams: BTreeMap<String, Stream>,
}

impl BiggerStreamPreview {
   /// Takes what Discord says of a person. `guild` and `call` tell where, when
   /// that is not said with it.
   fn learn(&mut self, state: VoiceState, guild: Option<&str>, call: Option<&str>) {
      let Some(user) = state.user_id else {
         return;
      };
      let channel = state.channel_id.or_else(|| call.map(str::to_owned));
      match channel.filter(|_| state.self_stream == Some(true)) {
         Some(channel) => {
            if self.streams.len() < MAX_STREAMS || self.streams.contains_key(&user) {
               self.streams.insert(user, Stream {
                  guild: state.guild_id.or_else(|| guild.map(str::to_owned)),
                  channel,
               });
            }
         },
         None => {
            self.streams.remove(&user);
         },
      }
   }

   fn learn_all(&mut self, states: VoiceStates) {
      let guild = states.guild_id.or(states.id);
      for state in states.voice_states {
         self.learn(state, guild.as_deref(), states.channel_id.as_deref());
      }
   }

   /// Discord's name for the stream of `user`.
   fn stream_key(&self, user: &str) -> Option<String> {
      let Stream { guild, channel } = self.streams.get(user)?;
      Some(match guild {
         Some(guild) => format!("guild:{guild}:{channel}:{user}"),
         None => format!("call:{channel}:{user}"),
      })
   }
}

impl Plugin for BiggerStreamPreview {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      BiggerStreamPreview::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for BiggerStreamPreview {
   fn manifest_v2() -> PluginManifestV2 {
      BiggerStreamPreview::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.streams.clear();
      cx.ui_tap().register_menu_contributor(&[MenuKind::User])?;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.streams.clear();
      let _ = cx.ui_tap().unregister_menu_contributors();
      let _ = cx.ui().remove_panel_item(PANEL_ID);
   }

   fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      let payload = event.payload_json.as_str();
      match event.name.as_str() {
         "READY" => self.streams.clear(),
         "READY_SUPPLEMENTAL" => {
            let Ok(ready) = serde_json::from_str::<Supplemental>(payload) else {
               return;
            };
            for guild in ready.guilds {
               self.learn_all(guild);
            }
         },
         "GUILD_CREATE" | "CALL_CREATE" | "VOICE_STATE_UPDATE_BATCH" => {
            if let Ok(states) = serde_json::from_str::<VoiceStates>(payload) {
               self.learn_all(states);
            }
         },
         "GUILD_DELETE" | "CALL_DELETE" => {
            let Ok(gone) = serde_json::from_str::<VoiceStates>(payload) else {
               return;
            };
            if gone.unavailable == Some(true) {
               return;
            }
            let is_call = event.name == "CALL_DELETE";
            self.streams.retain(|_, stream| {
               if is_call {
                  stream.guild.is_some() || Some(&stream.channel) != gone.channel_id.as_ref()
               } else {
                  stream.guild.is_none() || stream.guild != gone.id
               }
            });
         },
         "VOICE_STATE_UPDATE" => {
            if let Ok(state) = serde_json::from_str::<VoiceState>(payload) {
               self.learn(state, None, None);
            }
         },
         _ => {},
      }
   }

   fn build_menu_items(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      let streams = target
         .user_id
         .as_ref()
         .is_some_and(|user| self.streams.contains_key(user));
      if target.kind != MenuKind::User || !streams {
         return Vec::new();
      }
      vec![
         MenuRow::new(MENU_ITEM_ID, "View Stream Preview")
            .icon("ScreenArrow")
            .build(),
      ]
   }

   fn on_menu_click(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      item_id: &str,
      target: &MenuTarget,
   ) {
      let key = target
         .user_id
         .as_deref()
         .filter(|_| item_id == MENU_ITEM_ID)
         .and_then(|user| self.stream_key(user));
      let Some(key) = key else {
         return;
      };
      let shown = cx.ui().upsert_panel_item(&UiPanelItem {
         id:        PANEL_ID.to_owned(),
         title:     key,
         subtitle:  None,
         action_id: None,
      });
      if shown.is_err() {
         cx.log()
            .warn("[biggerStreamPreview] could not ask for the preview");
      }
   }
}

#[cfg(test)] mod tests;
