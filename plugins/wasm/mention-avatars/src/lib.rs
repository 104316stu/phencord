//! `mentionAvatars` puts the picture of a person into their mention and the
//! icon of a role into the mention of the role.
//!
//! A mention is an element of its own in the chat. Its text tells whom it
//! means, and the next time Discord lays it out the picture goes in front.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod known;
mod payload;

use known::{
   Known,
   Picture,
};
use payload::{
   MemberEvent,
   RoleEvent,
   WireMessage,
};
use phencord_sdk::{
   BoundedCache,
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
   Settings,
   StoreQuery,
   StoreSnapshotEntry,
   UiElement,
   UiIconSpec,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   UiTextSpec,
   Verdict,
   mentions::{
      Mention,
      Mentions,
      Place,
      word_around,
   },
};

const MAX_PICTURES: usize = 2_048;
const PICTURE_PX: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct MentionAvatarsSettings {
   #[setting(
      key = "showAtSymbol",
      label = "Show @ Symbol",
      description = "Keep the @ in front of people's names in mentions",
      default = true
   )]
   pub show_at_symbol:  bool,
   #[setting(
      key = "showRoleIcons",
      label = "Show Role Icons",
      description = "Put the icon of a role into its mention, if it has one",
      default = true
   )]
   pub show_role_icons: bool,
}

fn element(picture: &Picture) -> UiElement {
   UiElement::Leaf(match picture {
      Picture::Named(name) => {
         UiLeafElement::Icon(UiIconSpec {
            icon_name: name.clone(),
            size_px:   Some(PICTURE_PX),
            color:     None,
            tooltip:   None,
         })
      },
      Picture::Emoji(emoji) => {
         UiLeafElement::Text(UiTextSpec {
            text:         emoji.clone(),
            color:        None,
            font_size_px: None,
            bold:         false,
            tooltip:      None,
         })
      },
   })
}

/// Every mention of the chat, and whatever else can be clicked in a text.
fn words() -> UiTarget {
   UiTarget::Leaf(UiLeafTarget::IdPrefix("chat-row-".to_owned()))
}

#[phencord_sdk::plugin_v2(
    id = "mentionAvatars",
    name = "MentionAvatars",
    description = "Puts a small picture into each mention, the avatar or the role's icon",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage],
    needs_v2 = [UiTapLayout, UiTapText, DiscordStoreRead],
    gateway_events = ["GUILD_MEMBER_UPDATE", "GUILD_ROLE_CREATE", "GUILD_ROLE_UPDATE"],
    hooks = [GatewayEvent, IncomingMessage, UiLayout, UiText, AsyncCallbacks],
)]
#[derive(Debug)]
pub struct MentionAvatars {
   enabled:  bool,
   mentions: Mentions,
   known:    Known,
   /// By the name of the element of the mention.
   pictures: BoundedCache<Picture>,
}

impl Default for MentionAvatars {
   fn default() -> Self {
      Self {
         enabled:  false,
         mentions: Mentions::default(),
         known:    Known::default(),
         pictures: BoundedCache::new(MAX_PICTURES),
      }
   }
}

impl MentionAvatars {
   /// Whom the mention at `place` with the text `name` stands for, and whether
   /// others can be told apart only now.
   fn whose(
      &mut self,
      cx: &mut CxV2<'_, MentionAvatarsSettings>,
      guild: Option<&str>,
      place: &Place,
      name: &str,
   ) -> (Option<Mention>, bool) {
      let around = self.mentions.around(place);
      if let Some(named) = self.known.by_name(guild, around, name).cloned() {
         let (_, others_wait) = self.mentions.look_up(place, false);
         return (Some(named), others_wait);
      }
      if let Some(guild) = guild {
         let people = around.iter().filter_map(|mention| {
            match mention {
               Mention::User(id) => Some(StoreQuery::Member(guild.to_owned(), id.clone())),
               _ => None,
            }
         });
         self
            .known
            .ask(people, |queries| cx.rest().store_read(queries));
      }
      let (counted, others_wait) = self.mentions.look_up(place, true);
      // Somebody with other names is not meant, whatever stands there.
      let counted = counted.filter(|mention| self.known.may_be(guild, mention, name));
      (counted, others_wait)
   }

   fn picture_of(
      &mut self,
      cx: &mut CxV2<'_, MentionAvatarsSettings>,
      guild: Option<&str>,
      mention: &Mention,
   ) -> Option<Picture> {
      if matches!(mention, Mention::Role(_)) && !cx.settings().show_role_icons {
         return None;
      }
      let picture = self.known.picture(mention).cloned();
      if picture.is_none() {
         let query = match mention {
            Mention::User(id) => Some(StoreQuery::User(id.clone())),
            Mention::Role(_) => guild.map(|guild| StoreQuery::GuildRoles(guild.to_owned())),
            Mention::Everyone => None,
         };
         self
            .known
            .ask(query, |queries| cx.rest().store_read(queries));
      }
      picture
   }
}

impl Plugin for MentionAvatars {
   type Settings = MentionAvatarsSettings;

   fn manifest() -> PluginManifest {
      MentionAvatars::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for MentionAvatars {
   fn manifest_v2() -> PluginManifestV2 {
      MentionAvatars::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui_tap().set_ui_targets(&[words()])?;
      cx.ui_tap().set_ui_text_scopes(&[words()])?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      *self = Self::default();
      let _ = cx.ui_tap().set_ui_targets(&[]);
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
      let news = if event.name == "GUILD_MEMBER_UPDATE" {
         let member = serde_json::from_str::<MemberEvent>(&event.payload_json);
         member.is_ok_and(|member| self.known.rename(member))
      } else {
         let changed = serde_json::from_str::<RoleEvent>(&event.payload_json);
         changed
            .map(|event| self.known.meet_role(event.role))
            .is_ok()
      };
      if news {
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_incoming_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      if let Ok(message) = serde_json::from_str::<WireMessage>(payload_json) {
         let mentioned = message.mentions.into_iter().flatten();
         for user in message.author.into_iter().chain(mentioned) {
            self.known.meet(user);
         }
      }
      if self.mentions.read(payload_json) {
         let _ = cx.ui().request_refresh();
      }
      Verdict::Pass
   }

   fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      let word = node.id_name.as_deref();
      let Some(picture) = word.and_then(|word| self.pictures.get(word)) else {
         return Vec::new();
      };
      vec![UiOp::InsertElement(UiInsert {
         index:   0,
         element: element(picture),
      })]
   }

   fn on_ui_text(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      snap: &UiTextSnapshot,
   ) -> Vec<UiTextOp> {
      let (Some(name), Some(word)) = (snap.text.strip_prefix('@'), word_around(&snap.id_path))
      else {
         return Vec::new();
      };
      let Some(place) = Place::of(word).filter(|_| self.enabled) else {
         return Vec::new();
      };
      let guild = cx.messages().active_guild_id().ok().flatten();
      let (mention, others_wait) = self.whose(cx, guild.as_deref(), &place, name);
      let picture = mention
         .as_ref()
         .and_then(|mention| self.picture_of(cx, guild.as_deref(), mention));
      let changed = self.pictures.get(word) != picture.as_ref();
      if changed {
         match picture {
            Some(picture) => self.pictures.insert(word.to_owned(), picture),
            None => self.pictures.remove(word),
         };
      }
      if changed || others_wait {
         let _ = cx.ui().request_refresh();
      }
      if matches!(mention, Some(Mention::User(_))) && !cx.settings().show_at_symbol {
         return vec![UiTextOp::SetText(name.to_owned())];
      }
      Vec::new()
   }

   fn on_store_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      if self.known.answer(req_id, res.unwrap_or_default()) {
         let _ = cx.ui().request_refresh();
      }
   }
}

#[cfg(test)] mod tests;
