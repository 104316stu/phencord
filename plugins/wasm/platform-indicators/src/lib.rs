//! WASM port of `PlatformIndicators` (`platformIndicators`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gateway;

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use gateway::{
   GuildPayload,
   MemberListUpdatePayload,
   MessagePayload,
   PresencePayload,
   PresenceUserPayload,
   ReadyPayload,
   ReadySupplementalPayload,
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
   Settings,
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
};

/// Maximum cached presence records per signed-in account.
pub const MAX_CACHE_ENTRIES: usize = 4096;
/// Messages whose author is remembered.
pub const MAX_MSG_AUTHORS: usize = 2048;
/// A person in the member list, its number is the person.
const MEMBER_ID: &str = "member";
/// The name on a profile, two levels inside the line it stands in.
const PROFILE_NAME_ID: &str = "profile-open-name";
/// Around the whole profile, its number is the person.
const PROFILE_ID: &str = "profile-loading";
/// A message, with the name of its author in it.
const MESSAGE_ID: &str = "msg";
const MESSAGE_AUTHOR_PREFIX: &str = "message-author-";
const ICON_PX: f32 = 14.0;
/// `type` of a friend in `READY.relationships`.
const FRIEND: u64 = 1;

/// Settings for `PlatformIndicators`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct PlatformIndicatorsSettings {
   #[setting(
      key = "list",
      label = "List",
      description = "Show in the member list if people use a computer, a phone or a browser",
      default = true,
      requires_restart = false
   )]
   pub list:                   bool,
   #[setting(
      key = "badges",
      label = "Badges",
      description = "Show icons for a computer, a phone or a browser next to the name on profiles",
      default = true,
      requires_restart = false
   )]
   pub badges:                 bool,
   #[setting(
      key = "messages",
      label = "Messages",
      description = "Add emoji for a computer, a phone or a browser after names in chat",
      default = true,
      requires_restart = false
   )]
   pub messages:               bool,
   #[setting(
      key = "colorMobileIndicator",
      label = "Color Mobile Indicator",
      description = "Color the phone icon by status, yellow for Idle and red for Do Not Disturb. Off keeps it green.",
      default = true,
      requires_restart = false
   )]
   pub color_mobile_indicator: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
   Online,
   Idle,
   DoNotDisturb,
}

impl Status {
   fn parse(status: Option<&str>) -> Option<Self> {
      match status? {
         "" | "offline" => None,
         "idle" => Some(Self::Idle),
         "dnd" => Some(Self::DoNotDisturb),
         _ => Some(Self::Online),
      }
   }

   fn color(self) -> UiColor {
      UiColor::Rgba(match self {
         Self::Online => 0x23A5_5AFF,
         Self::Idle => 0xF0B2_32FF,
         Self::DoNotDisturb => 0xF23F_43FF,
      })
   }
}

/// Where somebody uses Discord right now, and their status there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserClientPlatforms {
   pub desktop: Option<Status>,
   pub mobile:  Option<Status>,
   pub web:     Option<Status>,
}

impl UserClientPlatforms {
   fn is_online(&self) -> bool {
      self.desktop.or(self.mobile).or(self.web).is_some()
   }

   /// Nothing but text can be added to a name in chat.
   fn emoji(&self) -> String {
      [(self.desktop, '💻'), (self.mobile, '📱'), (self.web, '🌐')]
         .into_iter()
         .filter_map(|(status, emoji)| status.map(|_| emoji))
         .collect()
   }

   fn icons(&self, color_mobile: bool) -> Vec<UiLeafElement> {
      let mobile = self
         .mobile
         .map(|status| if color_mobile { status } else { Status::Online });
      [
         (self.desktop, "Screen"),
         (mobile, "MobilePhone"),
         (self.web, "Browser"),
      ]
      .into_iter()
      .filter_map(|(status, icon)| {
         Some(UiLeafElement::Icon(UiIconSpec {
            icon_name: icon.to_owned(),
            size_px:   Some(ICON_PX),
            color:     Some(status?.color()),
            tooltip:   None,
         }))
      })
      .collect()
   }
}

fn row(gap_px: f32, children: Vec<UiLeafElement>) -> UiOp {
   UiOp::PushElement(UiElement::Row(UiBoxSpec {
      gap_px: Some(gap_px),
      padding_px: None,
      children,
   }))
}

/// Nothing to see, but the gap behind it keeps the rest off the name.
fn space() -> UiLeafElement {
   UiLeafElement::Text(UiTextSpec {
      text:         String::new(),
      color:        None,
      font_size_px: None,
      bold:         false,
      tooltip:      None,
   })
}

fn places(settings: PlatformIndicatorsSettings) -> Vec<UiTarget> {
   let id = |id: &str| UiLeafTarget::Id(id.to_owned());
   let mut places = Vec::new();
   if settings.list {
      places.push(UiTarget::Leaf(id(MEMBER_ID)));
   }
   if settings.badges {
      places.push(UiTarget::ParentOf(ParentTarget {
         child: id(PROFILE_NAME_ID),
         depth: 2,
      }));
   }
   places
}

fn text_places(settings: PlatformIndicatorsSettings) -> Vec<UiTarget> {
   settings
      .messages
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

fn parse_client_platforms(presence: PresencePayload) -> Option<(String, UserClientPlatforms)> {
   let uid = presence.user_id.or_else(|| presence.user?.id)?;
   let cs = presence.client_status?;
   Some((uid, UserClientPlatforms {
      desktop: Status::parse(cs.desktop.as_deref()),
      mobile:  Status::parse(cs.mobile.as_deref()),
      web:     Status::parse(cs.web.as_deref()),
   }))
}

#[phencord_sdk::plugin_v2(
    id = "platformIndicators",
    name = "PlatformIndicators",
    description = "Shows whether people use Discord on a computer, a phone or in a browser, in the member list, on profiles and after names in chat",
    authors = ["aerosstube"],
    tags = ["Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage],
    needs_v2 = [UiTapLayout, UiTapText],
    gateway_events = [
        "READY",
        "READY_SUPPLEMENTAL",
        "GUILD_CREATE",
        "GUILD_MEMBER_LIST_UPDATE",
        "PRESENCE_UPDATE",
    ],
    hooks = [GatewayEvent, IncomingMessage, UiLayout, UiText],
)]
#[derive(Debug)]
pub struct PlatformIndicators {
   enabled:     bool,
   /// Who is online for each signed-in account.
   presences:   BTreeMap<Option<String>, BoundedCache<UserClientPlatforms>>,
   /// The friends of each account. Discord tells it every change of them.
   friends:     BTreeMap<Option<String>, BTreeSet<String>>,
   /// Who wrote which message.
   msg_authors: BoundedCache<String>,
}

impl Default for PlatformIndicators {
   fn default() -> Self {
      Self {
         enabled:     false,
         presences:   BTreeMap::new(),
         friends:     BTreeMap::new(),
         msg_authors: BoundedCache::new(MAX_MSG_AUTHORS),
      }
   }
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

   /// Works in the newest word about somebody. `false` if nothing is to be
   /// drawn differently, as when they start a game.
   fn change(&mut self, event: &GatewayEvent, uid: String, plats: UserClientPlatforms) -> bool {
      let before = self.platforms_for_user(&uid).cloned();
      // The other accounts may not hear of it, and what they were told before
      // must not win.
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
         self.online(event).insert(uid.clone(), plats);
      }
      self.platforms_for_user(&uid) != before.as_ref()
   }

   /// What a server says about people. It may be old when it is about a friend.
   fn learn_from_server(
      &mut self,
      event: &GatewayEvent,
      presences: impl IntoIterator<Item = PresencePayload>,
   ) -> bool {
      let mut changed = false;
      let people = presences.into_iter().filter_map(parse_client_platforms);
      for (uid, plats) in people.take(MAX_CACHE_ENTRIES) {
         if !self.friends.values().any(|friends| friends.contains(&uid)) {
            changed |= self.change(event, uid, plats);
         }
      }
      changed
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

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for PlatformIndicators {
   fn manifest_v2() -> PluginManifestV2 {
      PlatformIndicators::manifest_v2()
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
      self.presences.clear();
      self.friends.clear();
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
      let changed = match event.name.as_str() {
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
            true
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
            true
         },
         "GUILD_CREATE" => {
            let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
               return;
            };
            self.learn_from_server(event, guild.presences.into_iter().flatten())
         },
         // The people one can see. Big servers tell nothing about the others.
         "GUILD_MEMBER_LIST_UPDATE" => {
            let Ok(list) = serde_json::from_str::<MemberListUpdatePayload>(&event.payload_json)
            else {
               return;
            };
            self.learn_from_server(event, list.presences())
         },
         "PRESENCE_UPDATE" => {
            let Ok(presence) = serde_json::from_str::<PresencePayload>(&event.payload_json) else {
               return;
            };
            parse_client_platforms(presence)
               .is_some_and(|(uid, plats)| self.change(event, uid, plats))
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
            author: Some(PresenceUserPayload { id: Some(author) }),
         }) = serde_json::from_str(payload_json)
         {
            self.msg_authors.insert(id, author);
         }
      }
      Verdict::Pass
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || self.presences.is_empty() {
         return Vec::new();
      }
      let is_member = node.id_name.as_deref() == Some(MEMBER_ID);
      let person = if is_member {
         node.id_number
      } else {
         person_on_profile(node)
      };
      let platforms = person.and_then(|person| self.platforms_for_user(&person.to_string()));
      let Some(platforms) = platforms else {
         return Vec::new();
      };
      let mut icons = platforms.icons(cx.settings().color_mobile_indicator);
      vec![if is_member {
         row(2.0, icons)
      } else {
         icons.insert(0, space());
         row(4.0, icons)
      }]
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
         .and_then(|author| self.platforms_for_user(author))
         .map(|platforms| UiTextOp::SetText(format!("{} {}", snap.text, platforms.emoji())))
         .into_iter()
         .collect()
   }
}

#[cfg(test)] mod tests;
