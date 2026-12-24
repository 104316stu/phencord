//! WASM port of `PlatformIndicators` (`platformIndicators`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gateway;

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use gateway::{
   PresencePayload,
   ReadyPayload,
   ReadySupplementalPayload,
};
use phencord_sdk::{
   BoundedCache,
   Cx,
   GatewayEvent,
   Plugin,
   PluginError,
   PluginManifest,
   SettingValue,
   Settings,
   Verdict,
   json_id_str,
};
use serde_json::Value;

/// Maximum cached presence records per signed-in account.
pub const MAX_CACHE_ENTRIES: usize = 4096;
/// `type` of a friend in `READY.relationships`.
const FRIEND: u64 = 1;

/// Settings for `PlatformIndicators`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct PlatformIndicatorsSettings {
   #[setting(
      key = "list",
      label = "List",
      description = "Show indicators in the member list",
      default = true,
      requires_restart = false
   )]
   pub list:                   bool,
   #[setting(
      key = "badges",
      label = "Badges",
      description = "Show indicators in user profiles, as badges",
      default = true,
      requires_restart = false
   )]
   pub badges:                 bool,
   #[setting(
      key = "messages",
      label = "Messages",
      description = "Show indicators inside messages. Applies to messages loaded from now on.",
      default = true,
      requires_restart = false
   )]
   pub messages:               bool,
   #[setting(
      key = "colorMobileIndicator",
      label = "Color Mobile Indicator",
      description = "Whether to make the mobile indicator match the color of the user status.",
      default = true,
      requires_restart = false
   )]
   pub color_mobile_indicator: bool,
}

/// Active client platforms for a single Discord user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserClientPlatforms {
   pub desktop: bool,
   pub mobile:  bool,
   pub web:     bool,
}

impl UserClientPlatforms {
   fn is_online(&self) -> bool {
      self.desktop || self.mobile || self.web
   }

   pub fn badge_text(&self) -> Option<String> {
      let mut icons = String::new();
      if self.desktop {
         icons.push('🖥');
      }
      if self.mobile {
         icons.push('📱');
      }
      if self.web {
         icons.push('🌐');
      }
      if icons.is_empty() {
         None
      } else {
         Some(format!(" [{icons}]"))
      }
   }
}

/// Returns the CSS color value for a mobile indicator given Discord presence
/// `status`.
pub fn platform_indicator_color(status: &str, color_mobile: bool) -> &'static str {
   if !color_mobile {
      return "var(--status-positive, #23a55a)";
   }
   match status {
      "online" => "var(--status-positive, #23a55a)",
      "idle" => "var(--status-warning, #f0b232)",
      "dnd" => "var(--status-danger, #f23f43)",
      _ => "var(--interactive-muted, #80848e)",
   }
}

fn build_css(settings: PlatformIndicatorsSettings) -> String {
   let disp = |on: bool| if on { "inline-flex" } else { "none" };
   let mobile_idle = platform_indicator_color("idle", settings.color_mobile_indicator);
   let mobile_dnd = platform_indicator_color("dnd", settings.color_mobile_indicator);

   format!(
      ":root {{\n\
           --phencord-platform-list: {};\n\
           --phencord-platform-badges: {};\n\
           --phencord-platform-messages: {};\n\
           --phencord-platform-color-mobile: {};\n\
         }}\n\
         .vc-platform-indicator {{ align-items: center; gap: 3px; margin-left: 4px; }}\n\
         .vc-platform-indicator-list {{ display: {} !important; }}\n\
         .vc-platform-indicator-badge {{ display: {} !important; }}\n\
         .vc-platform-indicator-message {{ display: {} !important; }}\n\
         .vc-platform-indicator-mobile[data-status=\"idle\"] {{ color: {mobile_idle}; }}\n\
         .vc-platform-indicator-mobile[data-status=\"dnd\"] {{ color: {mobile_dnd}; }}\n",
      u8::from(settings.list),
      u8::from(settings.badges),
      u8::from(settings.messages),
      u8::from(settings.color_mobile_indicator),
      disp(settings.list),
      disp(settings.badges),
      disp(settings.messages),
   )
}

fn parse_client_platforms(presence: PresencePayload) -> Option<(String, UserClientPlatforms)> {
   let uid = presence.user_id.or_else(|| presence.user?.id)?;
   let cs = presence.client_status?;
   let active = |val: Option<&str>| val.is_some_and(|s| !s.is_empty() && s != "offline");
   Some((uid, UserClientPlatforms {
      desktop: active(cs.desktop.as_deref()),
      mobile:  active(cs.mobile.as_deref()),
      web:     active(cs.web.as_deref()),
   }))
}

#[phencord_sdk::plugin(
    id = "platformIndicators",
    name = "PlatformIndicators",
    description = "Adds platform indicators (Desktop, Mobile, Web...) to users",
    authors = ["aerosstube"],
    tags = ["Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, DynamicTheme],
)]
#[derive(Debug, Default)]
pub struct PlatformIndicators {
   enabled:   bool,
   /// Who is online for each signed-in account.
   presences: BTreeMap<Option<String>, BoundedCache<UserClientPlatforms>>,
   /// The friends of each account. Discord tells it every change of them.
   friends:   BTreeMap<Option<String>, BTreeSet<String>>,
}

impl PlatformIndicators {
   pub fn cached_presence_count(&self) -> usize {
      self.presences.values().map(BoundedCache::len).sum()
   }

   pub fn platforms_for_user(&self, user_id: &str) -> Option<&UserClientPlatforms> {
      let mut friends = self.friends.iter();
      if let Some((account, _)) = friends.find(|(_, friends)| friends.contains(user_id)) {
         // Not online for this one means not online.
         return self.presences.get(account)?.get(user_id);
      }
      self
         .presences
         .values()
         .find_map(|online| online.get(user_id))
   }

   /// Who is online for the account the event is about.
   fn online(&mut self, event: &GatewayEvent) -> &mut BoundedCache<UserClientPlatforms> {
      let account = event.current_user_id.clone();
      let online = self.presences.entry(account);
      online.or_insert_with(|| BoundedCache::new(MAX_CACHE_ENTRIES))
   }
}

fn who_is_online(
   presences: impl IntoIterator<Item = PresencePayload>,
) -> impl Iterator<Item = (String, UserClientPlatforms)> {
   presences
      .into_iter()
      .filter_map(parse_client_platforms)
      .filter(|(_, plats)| plats.is_online())
}

impl Plugin for PlatformIndicators {
   type Settings = PlatformIndicatorsSettings;

   fn manifest() -> PluginManifest {
      PlatformIndicators::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.presences.clear();
      self.friends.clear();
      let css = build_css(*cx.settings());
      cx.ui().set_css(&css)?;
      Ok(())
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
      self.presences.clear();
      self.friends.clear();
      let _ = cx.ui().clear_css();
      let _ = cx.ui().clear_semantic_tokens();
   }

   fn on_setting_changed(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if self.enabled {
         let css = build_css(*cx.settings());
         let _ = cx.ui().set_css(&css);
      }
   }

   fn on_gateway_event(&mut self, _cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      match event.name.as_str() {
         "READY" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            let friends = ready.relationships.into_iter().flatten();
            let friends = friends.filter(|known| known.kind == Some(FRIEND));
            let friends = friends.filter_map(|known| known.id).collect();
            self.friends.insert(event.current_user_id.clone(), friends);
            let online = self.online(event);
            online.clear();
            let people = who_is_online(ready.presences.into_iter().flatten());
            for (uid, plats) in people.take(MAX_CACHE_ENTRIES) {
               online.insert(uid, plats);
            }
         },
         // Who was online when Discord connected.
         "READY_SUPPLEMENTAL" => {
            let Ok(ready) = serde_json::from_str::<ReadySupplementalPayload>(&event.payload_json)
            else {
               return;
            };
            let merged = ready.merged_presences.unwrap_or_default();
            let friends: BTreeMap<_, _> =
               who_is_online(merged.friends.into_iter().flatten()).collect();
            // What a server says about a friend may be old.
            let known = self.friends.get(&event.current_user_id);
            let is_friend = |uid: &str| {
               friends.contains_key(uid) || known.is_some_and(|known| known.contains(uid))
            };
            let others: Vec<_> =
               who_is_online(merged.guilds.into_iter().flatten().flatten().flatten())
                  .filter(|(uid, _)| !is_friend(uid))
                  .take(MAX_CACHE_ENTRIES.saturating_sub(friends.len()))
                  .collect();
            let online = self.online(event);
            // Whoever comes first is forgotten first.
            for (uid, plats) in others.into_iter().chain(friends) {
               online.insert(uid, plats);
            }
         },
         "PRESENCE_UPDATE" => {
            let Ok(presence) = serde_json::from_str::<PresencePayload>(&event.payload_json) else {
               return;
            };
            if let Some((uid, plats)) = parse_client_platforms(presence) {
               // The other accounts may not hear of it, and what they were told
               // before must not win.
               for (account, online) in &mut self.presences {
                  let friends = self.friends.get(account);
                  let is_friend = friends.is_some_and(|friends| friends.contains(&uid));
                  if !plats.is_online() {
                     online.remove(&uid);
                  } else if is_friend || online.contains_key(&uid) {
                     online.insert(uid.clone(), plats.clone());
                  }
               }
               if plats.is_online() {
                  self.online(event).insert(uid, plats);
               }
            }
         },
         _ => {},
      }
   }

   fn on_incoming_message(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled || !cx.settings().messages || self.presences.is_empty() {
         return Verdict::Pass;
      }
      let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
         return Verdict::Pass;
      };
      let Some(uid) = msg.get("author").and_then(|a| json_id_str(a.get("id"))) else {
         return Verdict::Pass;
      };
      let Some(badge) = self
         .platforms_for_user(&uid)
         .and_then(UserClientPlatforms::badge_text)
      else {
         return Verdict::Pass;
      };
      let Some(author) = msg.get_mut("author").and_then(Value::as_object_mut) else {
         return Verdict::Pass;
      };
      if let Some(gn) = author.get("global_name").and_then(Value::as_str) {
         if !gn.is_empty() {
            if !gn.contains(&badge) {
               author.insert(
                  "global_name".to_owned(),
                  Value::String(format!("{gn}{badge}")),
               );
               return serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified);
            }
            return Verdict::Pass;
         }
      }
      if let Some(un) = author.get("username").and_then(Value::as_str) {
         if !un.is_empty() && !un.contains(&badge) {
            author.insert("username".to_owned(), Value::String(format!("{un}{badge}")));
            return serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified);
         }
      }
      Verdict::Pass
   }
}

#[cfg(test)] mod tests;
