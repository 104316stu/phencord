//! WASM v0.2 port of `TypingTweaks` (`typingTweaks`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gateway;
mod roles;
mod typists;

use gateway::{
   GuildDeletePayload,
   GuildPayload,
   MemberPayload,
   MessagePayload,
   ReadyPayload,
   RelationshipPayload,
   RoleDeletePayload,
   RoleEventPayload,
   TypingStartPayload,
   parse_u64_id,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   Settings,
   TextRunColor,
   UiBoxSpec,
   UiColor,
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
};
use roles::RoleColorCache;
use typists::{
   Typist,
   Typists,
   several,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct TypingTweaksSettings {
   #[setting(
      key = "showAvatars",
      label = "Show Avatars",
      description = "Put pictures of up to three people who are typing above the message box",
      default = true
   )]
   pub show_avatars:           bool,
   #[setting(
      key = "showRoleColors",
      label = "Show Role Colors",
      description = "Color the names of people who are typing by their role on the server",
      default = true
   )]
   pub show_role_colors:       bool,
   #[setting(
      key = "alternativeFormatting",
      label = "Alternative Formatting",
      description = "Name two people and count the others when more than three are typing",
      default = true
   )]
   pub alternative_formatting: bool,
}

/// The line that says who is typing. Discord lays the box around its dots and
/// its text out as an element of its own only for screen readers, so nothing
/// can rely on that one.
const LINE: &str = "typing-row";
const AVATAR_PX: f32 = 16.0;
const MAX_AVATARS: usize = 3;

fn avatars(people: &[&Typist]) -> UiElement {
   let pictures = people.iter().take(MAX_AVATARS).map(|person| {
      UiLeafElement::Icon(UiIconSpec {
         icon_name: match &person.avatar {
            Some(hash) => format!("avatar:{}/{hash}", person.user),
            None => format!("avatar:{}", person.user),
         },
         size_px:   Some(AVATAR_PX),
         color:     None,
         tooltip:   None,
      })
   });
   UiElement::Row(UiBoxSpec {
      gap_px:     Some(2.0),
      padding_px: None,
      children:   pictures.collect(),
   })
}

fn tweaks_text_scopes() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
      LINE.to_owned(),
   ))]
}

fn find_path_number(path: &[String], name: &str) -> Option<u64> {
   for (idx, seg) in path.iter().enumerate().rev() {
      for sep in [':', '#', '-'] {
         if let Some(rest) = seg.strip_prefix(name).and_then(|s| s.strip_prefix(sep)) {
            let digits = rest.split('-').next().unwrap_or(rest);
            if let Ok(n) = digits.parse::<u64>() {
               if n != 0 {
                  return Some(n);
               }
            }
         }
      }
      if seg == name {
         if let Some(next) = path.get(idx + 1) {
            if let Ok(n) = next.parse::<u64>() {
               if n != 0 {
                  return Some(n);
               }
            }
         }
      }
   }
   None
}

const MAX_TYPING_TEXT_OPS: usize = 4;

fn names_any_typist(snap: &UiTextSnapshot, people: &[&Typist]) -> bool {
   if !snap.runs.is_empty() {
      return snap.runs.iter().any(|run| {
         let range = run.start_byte as usize..run.end_byte as usize;
         snap
            .text
            .get(range)
            .is_some_and(|slice| people.iter().any(|p| p.name == slice))
      });
   }
   people
      .iter()
      .any(|p| typists::find_word(&snap.text, &p.name).is_some())
}

#[phencord_sdk::plugin_v2(
    id = "typingTweaks",
    name = "TypingTweaks",
    description = "Shows pictures of the people who are typing and colors their names by role",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Time, UiSurface],
    needs_v2 = [UiTapText, UiTapLayout],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "GUILD_ROLE_CREATE",
        "GUILD_ROLE_UPDATE",
        "GUILD_ROLE_DELETE",
        "GUILD_MEMBER_UPDATE",
        "RELATIONSHIP_ADD",
        "RELATIONSHIP_UPDATE",
        "RELATIONSHIP_REMOVE",
        "TYPING_START",
        "MESSAGE_CREATE",
    ],
    hooks = [GatewayEvent, UiText, UiLayout],
)]
#[derive(Debug, Default)]
pub struct TypingTweaks {
   enabled: bool,
   cache:   RoleColorCache,
   typists: Typists,
   /// The channel the line on the screen belongs to.
   channel: u64,
}

impl TypingTweaks {
   pub fn apply_enable(
      &mut self,
      cx: &mut CxV2<'_, TypingTweaksSettings>,
   ) -> Result<(), PluginError> {
      self.enabled = true;
      cx.ui_tap().set_ui_text_scopes(&tweaks_text_scopes())?;
      cx.ui_tap()
         .set_ui_targets(&[UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            LINE.to_owned(),
         ))])?;
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, TypingTweaksSettings>) {
      self.enabled = false;
      self.cache.clear_all();
      self.typists = Typists::default();
      let _ = cx.ui_tap().set_ui_text_scopes(&[]);
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn ingest_gateway(&mut self, event: &GatewayEvent) {
      match event.name.as_str() {
         "READY" => {
            if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
               self.cache.ingest_ready(&ready);
               let me = ready.user.as_ref().and_then(|u| u.id.as_deref());
               self.typists.me = parse_u64_id(me).unwrap_or(0);
               for r in ready.relationships.iter().flatten() {
                  self.ingest_relationship(r, false);
               }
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
                  }
               }
            }
         },
         "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
            if let Ok(ev) = serde_json::from_str::<RoleEventPayload>(&event.payload_json) {
               if let (Some(gid), Some(role)) = (parse_u64_id(ev.guild_id.as_deref()), &ev.role) {
                  self.cache.ingest_role(gid, role);
                  self.cache.recompute_guild_name_colors(gid);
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
               }
            }
         },
         "GUILD_MEMBER_UPDATE" => {
            if let Ok(member) = serde_json::from_str::<MemberPayload>(&event.payload_json) {
               if let Some(gid) = parse_u64_id(member.guild_id.as_deref()) {
                  self.cache.ingest_member(gid, None, &member);
               }
            }
         },
         "TYPING_START" => {
            if let Ok(payload) = serde_json::from_str::<TypingStartPayload>(&event.payload_json) {
               if let (Some(gid), Some(member)) =
                  (parse_u64_id(payload.guild_id.as_deref()), &payload.member)
               {
                  let uid = parse_u64_id(payload.user_id.as_deref());
                  self.cache.ingest_member(gid, uid, member);
               }
            }
         },
         "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" | "RELATIONSHIP_REMOVE" => {
            if let Ok(r) = serde_json::from_str::<RelationshipPayload>(&event.payload_json) {
               self.ingest_relationship(&r, event.name == "RELATIONSHIP_REMOVE");
            }
         },
         _ => {},
      }
   }

   fn ingest_relationship(&mut self, r: &RelationshipPayload, removed: bool) {
      const BLOCKED: u8 = 2;
      if let Some(user) = parse_u64_id(r.id.as_deref()) {
         self
            .typists
            .set_blocked(user, !removed && r.kind == Some(BLOCKED));
      }
   }

   /// Keeps who types where. Returns the channel in which that has changed.
   fn ingest_typing(&mut self, event: &GatewayEvent, now_ms: u64) -> Option<u64> {
      match event.name.as_str() {
         "TYPING_START" => {
            let p: TypingStartPayload = serde_json::from_str(&event.payload_json).ok()?;
            let channel = parse_u64_id(p.channel_id.as_deref())?;
            let user = parse_u64_id(p.user_id.as_deref())?;
            let guild = parse_u64_id(p.guild_id.as_deref());
            let (name, avatar) = self.cache.name_and_avatar(guild, user)?;
            self.typists.start(channel, user, name, avatar, now_ms);
            Some(channel)
         },
         "MESSAGE_CREATE" => {
            let p: MessagePayload = serde_json::from_str(&event.payload_json).ok()?;
            let channel = parse_u64_id(p.channel_id.as_deref())?;
            self
               .typists
               .stop(channel, parse_u64_id(p.author?.id.as_deref())?);
            // Discord draws the line anew itself.
            None
         },
         _ => None,
      }
   }
}

impl Plugin for TypingTweaks {
   type Settings = TypingTweaksSettings;

   fn manifest() -> PluginManifest {
      TypingTweaks::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }

   fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      self.ingest_gateway(event);
      let now_ms = cx.time().now_ms().unwrap_or(0);
      // The line can be drawn before this event got here.
      if self.ingest_typing(event, now_ms) == Some(self.channel) {
         let _ = cx.ui().request_refresh();
      }
   }
}

impl PluginV2 for TypingTweaks {
   fn manifest_v2() -> PluginManifestV2 {
      TypingTweaks::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || !cx.settings().show_avatars {
         return Vec::new();
      }
      let now_ms = cx.time().now_ms().unwrap_or(0);
      let mut people = Vec::new();
      if let Some(line) = node.label.as_deref() {
         people = self.typists.named_in(line, self.channel, now_ms);
      }
      if people.is_empty() {
         people = self.typists.in_channel(self.channel, now_ms);
         if several(&people).is_none() {
            return Vec::new();
         }
      }
      vec![UiOp::InsertElement(UiInsert {
         index:   0,
         element: avatars(&people),
      })]
   }

   fn on_ui_text(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      snap: &UiTextSnapshot,
   ) -> Vec<UiTextOp> {
      let settings = *cx.settings();
      let channel = find_path_number(&snap.id_path, "chat-typing-channel").unwrap_or(0);
      if self.channel != channel {
         self.channel = channel;
         // The pictures come before the text and need the channel too.
         let _ = cx.ui().request_refresh();
      }
      if settings.alternative_formatting {
         let now_ms = cx.time().now_ms().unwrap_or(0);
         let people = self.typists.in_channel(self.channel, now_ms);
         // Discord names nobody when more than three people type.
         if !names_any_typist(snap, &people) {
            if let Some(line) = several(&people) {
               return vec![UiTextOp::SetText(line)];
            }
         }
      }
      if !settings.show_role_colors {
         return Vec::new();
      }
      let Some(guild_id) = find_path_number(&snap.id_path, "chat-typing-guild") else {
         return Vec::new();
      };
      let mut ops = Vec::with_capacity(MAX_TYPING_TEXT_OPS);
      for run in &snap.runs {
         if ops.len() >= MAX_TYPING_TEXT_OPS {
            break;
         }
         let start = run.start_byte as usize;
         let end = run.end_byte as usize;
         let Some(slice) = snap.text.get(start..end) else {
            continue;
         };
         if let Some(rgb) = self.cache.role_color_for_typing_name(guild_id, slice) {
            let rgba = ((rgb & 0x00FF_FFFF) << 8) | 0xFF;
            ops.push(UiTextOp::SetRunColor(TextRunColor {
               run_index: run.run_index,
               color:     UiColor::Rgba(rgba),
            }));
         }
      }
      ops
   }
}

#[cfg(test)] mod tests;
