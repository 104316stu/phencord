//! `showMeYourName` writes the usernames of people beside their names in the
//! chat, or in place of them.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod payload;

use payload::{
   ReadyPayload,
   Relationship,
   WireMessage,
   WireUser,
};
use phencord_sdk::{
   BoundedCache,
   Cx,
   CxV2,
   GatewayEvent,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   TextContext,
   UiLeafTarget,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   Verdict,
};

const MAX_MESSAGES: usize = 4_096;
const MAX_FRIENDS: usize = 4_096;

/// Settings for `ShowMeYourName`.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ShowMeYourNameSettings {
   #[setting(
        key = "mode",
        label = "Mode",
        description = "What chat shows as the name of a person. With two names, the second one stands in parentheses.",
        default = "user-nick",
        options = [
            ("Username (Nickname)", "user-nick"),
            ("Nickname (Username)", "nick-user"),
            ("Username only", "user"),
            ("Nickname only", "nick"),
        ],
        requires_restart = false
    )]
   pub mode:             String,
   #[setting(
        key = "friendNicknames",
        label = "Friend Nicknames",
        description = "Where to use the nicknames you gave your friends",
        default = "dms",
        options = [
            ("In direct messages only", "dms"),
            ("Everywhere, ahead of server nicknames", "always"),
            ("Everywhere without a server nickname", "fallback"),
        ],
        requires_restart = false
    )]
   pub friend_nicknames: String,
   #[setting(
      key = "displayNames",
      label = "Display Names",
      description = "Write the display name people picked for themselves where their username would stand",
      default = false,
      requires_restart = false
   )]
   pub display_names:    bool,
   #[setting(
      key = "inReplies",
      label = "In Replies",
      description = "Also change the names in reply previews",
      default = false,
      requires_restart = false
   )]
   pub in_replies:       bool,
}

#[derive(Debug)]
struct Person {
   id:           String,
   username:     String,
   display_name: Option<String>,
}

#[phencord_sdk::plugin_v2(
    id = "showMeYourName",
    name = "ShowMeYourName",
    description = "Shows usernames beside nicknames in chat, or only one of the two",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage],
    needs_v2 = [UiTapText],
    gateway_events = ["READY", "RELATIONSHIP_ADD", "RELATIONSHIP_UPDATE", "RELATIONSHIP_REMOVE"],
    hooks = [GatewayEvent, IncomingMessage, UiText],
)]
#[derive(Debug)]
pub struct ShowMeYourName {
   enabled:      bool,
   /// Who wrote a message, by its ID.
   authors:      BoundedCache<Person>,
   /// Who wrote the message that this one answers.
   replied_to:   BoundedCache<Person>,
   /// What the user calls friends.
   friend_nicks: BoundedCache<String>,
}

impl Default for ShowMeYourName {
   fn default() -> Self {
      Self {
         enabled:      false,
         authors:      BoundedCache::new(MAX_MESSAGES),
         replied_to:   BoundedCache::new(MAX_MESSAGES),
         friend_nicks: BoundedCache::new(MAX_FRIENDS),
      }
   }
}

impl Person {
   fn of(user: WireUser) -> Option<Self> {
      Some(Self {
         id:           user.id?,
         username:     user.username.filter(|name| !name.is_empty())?,
         display_name: user.global_name.filter(|name| !name.is_empty()),
      })
   }
}

/// The message whose row a name stands in.
fn message_of(id_path: &[String]) -> Option<&str> {
   id_path.iter().rev().find_map(|name| {
      let ids = name
         .strip_prefix("message-author-")
         .or_else(|| name.strip_prefix("chat-messages-"))?;
      ids.rsplit('-').next()
   })
}

impl ShowMeYourName {
   fn learn_nick(&mut self, relationship: Relationship) {
      let Some(id) = relationship.id else {
         return;
      };
      match relationship.nickname.filter(|nick| !nick.is_empty()) {
         Some(nick) => self.friend_nicks.insert(id, nick),
         None => self.friend_nicks.remove(&id),
      };
   }

   /// What stands in the chat for `person`, whom Discord calls `name` there.
   fn shown(
      &self,
      settings: &ShowMeYourNameSettings,
      in_dm: bool,
      person: &Person,
      name: &str,
   ) -> String {
      let display_name = person.display_name.as_deref();
      let real = display_name
         .filter(|_| settings.display_names)
         .unwrap_or(&person.username);
      // Discord writes them in direct messages already.
      let friend = self.friend_nicks.get(&person.id).filter(|_| !in_dm);
      let has_server_nick = name != person.username && Some(name) != display_name;
      let nick = match (settings.friend_nicknames.as_str(), friend) {
         ("always", Some(friend)) => friend,
         ("fallback", Some(friend)) if !has_server_nick => friend,
         _ => name,
      };
      match settings.mode.as_str() {
         "user" => real.to_owned(),
         "nick" => nick.to_owned(),
         _ if nick == real => real.to_owned(),
         "nick-user" => format!("{nick} ({real})"),
         _ => format!("{real} ({nick})"),
      }
   }
}

impl Plugin for ShowMeYourName {
   type Settings = ShowMeYourNameSettings;

   fn manifest() -> PluginManifest {
      ShowMeYourName::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ShowMeYourName {
   fn manifest_v2() -> PluginManifestV2 {
      ShowMeYourName::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      let messages = UiTarget::Leaf(UiLeafTarget::Id("msg".to_owned()));
      cx.ui_tap().set_ui_text_scopes(&[messages])?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      *self = Self::default();
      let _ = cx.ui_tap().set_ui_text_scopes(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      let _ = cx.ui().request_refresh();
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      if event.name == "READY" {
         let ready = serde_json::from_str::<ReadyPayload>(&event.payload_json);
         for relationship in ready.unwrap_or_default().relationships {
            self.learn_nick(relationship);
         }
      } else if let Ok(changed) = serde_json::from_str::<Relationship>(&event.payload_json) {
         // Who is no friend any more has no nickname in the event.
         self.learn_nick(changed);
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_incoming_message_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      let message = serde_json::from_str::<WireMessage>(payload_json).unwrap_or_default();
      let Some(id) = message.id else {
         return Verdict::Pass;
      };
      let answered = message
         .referenced_message
         .and_then(|answered| answered.author);
      if let Some(author) = answered.and_then(Person::of) {
         self.replied_to.insert(id.clone(), author);
      }
      if let Some(author) = message.author.and_then(Person::of) {
         self.authors.insert(id, author);
      }
      Verdict::Pass
   }

   fn on_ui_text(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      snap: &UiTextSnapshot,
   ) -> Vec<UiTextOp> {
      let people = match snap.context {
         TextContext::MessageAuthor => &self.authors,
         TextContext::ReplyAuthor if cx.settings().in_replies => &self.replied_to,
         _ => return Vec::new(),
      };
      let Some(person) = message_of(&snap.id_path).and_then(|message| people.get(message)) else {
         return Vec::new();
      };
      let (at, name) = if snap.context == TextContext::ReplyAuthor {
         snap
            .text
            .strip_prefix('@')
            .map_or(("", snap.text.as_str()), |name| ("@", name))
      } else {
         ("", snap.text.as_str())
      };
      let in_dm = matches!(cx.messages().active_guild_id(), Ok(None));
      let shown = self.shown(cx.settings(), in_dm, person, name);
      if shown == name {
         return Vec::new();
      }
      vec![UiTextOp::SetText(format!("{at}{shown}"))]
   }
}

#[cfg(test)] mod tests;
