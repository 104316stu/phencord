//! WASM port of `NoReplyMention` (`noReplyMention`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod state;

use phencord_sdk::{
   Cx,
   CxV2,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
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
use serde_json::{
   Value,
   json,
};
pub use state::NoReplyMentionSettings;
use state::{
   IncomingMessagePayload,
   ReplyTargets,
};

/// The message box and the line above it with who gets the reply and the
/// switch.
const COMPOSER: &str = "composer-area";
const LINE_ABOVE: &str = "Toolbar";
const TOOLTIPS: &str = "layers-tips";
/// Elements of the reply bar that Discord always creates even without a screen
/// reader. Role-colored authors use `reply-bar-styled-name` instead of plain
/// `reply-name` / `reply-bar-name`.
const REPLY_NAMES: [&str; 3] = ["reply-name", "reply-bar-name", "reply-bar-styled-name"];
const REPLY_MENTION_WRAP: &str = "reply-mention-wrap";
const REPLY_MENTION_ICON: &str = "reply-mention-icon";
const TARGET_MENTION_ICON: u16 = 2;
/// The switch by its label, on and off.
const SWITCH: [&str; 2] = ["Mention ON", "Mention OFF"];
/// What it says when the mouse is over it.
const HINTS: [&str; 2] = [
   "Click to disable pinging the original author.",
   "Click to enable pinging the original author.",
];

fn targets() -> Vec<UiTarget> {
   vec![
      UiTarget::Leaf(UiLeafTarget::Label(SWITCH[0].to_owned())),
      UiTarget::Leaf(UiLeafTarget::Label(SWITCH[1].to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(REPLY_MENTION_ICON.to_owned())),
   ]
}

fn text_scopes() -> Vec<UiTarget> {
   [COMPOSER, TOOLTIPS]
      .map(|id| UiTarget::Leaf(UiLeafTarget::Id(id.to_owned())))
      .into()
}

/// The `@` icon inside `reply-mention-icon`, recolored when no screen reader
/// labels the outer button.
fn icon(on: bool) -> UiElement {
   let color = UiColor::SemanticToken(if on { "link" } else { "muted" }.to_owned());
   UiElement::Row(UiBoxSpec {
      gap_px:     None,
      padding_px: None,
      children:   vec![UiLeafElement::Icon(UiIconSpec {
         icon_name: "At".to_owned(),
         size_px:   Some(16.0),
         color:     Some(color),
         tooltip:   None,
      })],
   })
}

/// The switch as Discord draws it.
fn switch(on: bool) -> UiElement {
   let color = UiColor::SemanticToken(if on { "link" } else { "muted" }.to_owned());
   UiElement::Row(UiBoxSpec {
      gap_px:     Some(4.0),
      padding_px: None,
      children:   vec![
         UiLeafElement::Icon(UiIconSpec {
            icon_name: "At".to_owned(),
            size_px:   Some(16.0),
            color:     Some(color.clone()),
            tooltip:   None,
         }),
         UiLeafElement::Text(UiTextSpec {
            text:         if on { "ON" } else { "OFF" }.to_owned(),
            color:        Some(color),
            font_size_px: Some(14.0),
            bold:         true,
            tooltip:      None,
         }),
      ],
   })
}

#[phencord_sdk::plugin_v2(
    id = "noReplyMention",
    name = "NoReplyMention",
    description = "Turns off the ping in every reply, except for people and roles you list",
    authors = ["aerosstube"],
    tags = ["Chat", "Notifications"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, IncomingMessage],
    needs_v2 = [UiTapLayout, UiTapText],
    hooks = [OutgoingMessage, IncomingMessage, UiLayout, UiText],
)]
#[derive(Debug, Default)]
pub struct NoReplyMention {
   enabled:             bool,
   targets:             ReplyTargets,
   /// The name above the message box.
   replying_to:         Option<String>,
   /// The switch above the message box shows the opposite of what Discord
   /// thinks. Off is where it begins, a click turns the ping on.
   turned:              bool,
   /// Whether Discord's own mention toggle is currently OFF (clicked by the
   /// user so the plugin shows `@ ON` and restores the ping).
   discord_mention_off: bool,
}

impl NoReplyMention {
   fn silenced(settings: &NoReplyMentionSettings, (author, roles): (Option<&str>, &[u64])) -> bool {
      let user_listed = author.is_some_and(|uid| settings.user_list.contains(uid));
      let role_listed = roles.iter().any(|&rid| {
         settings
            .role_list
            .iter()
            .any(|s| s.parse::<u64>().ok() == Some(rid))
      });
      (user_listed || role_listed) != settings.should_ping_listed
   }

   fn is_reply_silenced(&self, cx: &mut CxV2<'_, NoReplyMentionSettings>) -> bool {
      let name = self.replying_to.as_deref().unwrap_or("");
      let guild = cx.messages().active_guild_id().ok().flatten();
      Self::silenced(
         cx.settings(),
         self.targets.lookup_name(name, guild.as_deref()),
      )
   }
}

impl Plugin for NoReplyMention {
   type Settings = NoReplyMentionSettings;

   fn manifest() -> PluginManifest {
      NoReplyMention::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }

   fn on_incoming_message(
      &mut self,
      _cx: &mut Cx<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      let Ok(msg) = serde_json::from_str::<IncomingMessagePayload>(payload_json) else {
         return Verdict::Pass;
      };
      let nick = msg.member.as_ref().and_then(|m| m.nick.as_deref());
      if let Some((author, id)) = msg
         .author
         .as_ref()
         .and_then(|a| Some((a, a.id.as_deref()?)))
      {
         let name = nick
            .or(author.global_name.as_deref())
            .or(author.username.as_deref());
         if let Some(name) = name {
            self
               .targets
               .remember_name(name, id, msg.guild_id.as_deref());
         }
      }
      let author_id = msg.author.and_then(|a| a.id);
      if let (Some(id), Some(author)) = (msg.id, author_id.as_ref()) {
         self.targets.remember_author(id, author.clone());
      }
      let Some(guild) = msg.guild_id else {
         return Verdict::Pass;
      };
      if let (Some(member), Some(author)) = (msg.member, author_id.as_deref()) {
         self.targets.remember_roles(&guild, author, member);
      }
      for mention in msg.mentions.into_iter().flatten() {
         if let (Some(member), Some(id)) = (mention.member, mention.id) {
            self.targets.remember_roles(&guild, &id, member);
         }
      }
      Verdict::Pass
   }

   fn on_outgoing_message(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled || !payload_json.contains("message_reference") {
         return Verdict::Pass;
      }
      let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
         return Verdict::Pass;
      };
      let Some(reference) = msg.get("message_reference").and_then(Value::as_object) else {
         return Verdict::Pass;
      };
      let mentions = msg.get("allowed_mentions");
      let turned = std::mem::take(&mut self.turned);
      self.discord_mention_off = false;
      if reference.is_empty() {
         return Verdict::Pass;
      }
      let ref_message_id = json_id_str(reference.get("message_id"));
      let ref_guild_id = json_id_str(reference.get("guild_id"));
      let author = match ref_message_id.as_deref() {
         Some(mid) => self.targets.lookup(mid, ref_guild_id.as_deref()),
         None => (None, &[][..]),
      };
      if !Self::silenced(cx.settings(), author) {
         return Verdict::Pass;
      }
      // Another plugin can answer somebody else without the line.
      let named = self.replying_to.as_deref().unwrap_or("");
      let lookup_guild = ref_guild_id.or_else(|| cx.messages().active_guild_id().ok().flatten());
      let clicked = mentions.is_some();
      if clicked
         && !(turned && self.targets.lookup_name(named, lookup_guild.as_deref()).0 == author.0)
      {
         return Verdict::Pass;
      }
      let Some(root) = msg.as_object_mut() else {
         return Verdict::Pass;
      };
      if clicked {
         // Discord turned the ping off, on the screen it was turned on.
         root.remove("allowed_mentions");
      } else {
         root.insert(
            "allowed_mentions".to_owned(),
            json!({ "parse": ["users", "roles", "everyone"], "replied_user": false }),
         );
      }
      serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
   }
}

impl PluginV2 for NoReplyMention {
   fn manifest_v2() -> PluginManifestV2 {
      NoReplyMention::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      cx.ui_tap().set_ui_targets(&targets())?;
      cx.ui_tap().set_ui_text_scopes(&text_scopes())?;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      *self = Self::default();
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().set_ui_text_scopes(&[]);
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      if node.matched_target_idx == TARGET_MENTION_ICON {
         if node.child_count == 0
            || node
               .ancestors
               .iter()
               .any(|a| a.label.as_deref().is_some_and(|l| SWITCH.contains(&l)))
         {
            return Vec::new();
         }
         if !self.is_reply_silenced(cx) {
            self.turned = false;
            return Vec::new();
         }
         self.turned = true;
         return vec![
            UiOp::RemoveChild(node.child_count - 1),
            UiOp::PushElement(icon(self.discord_mention_off)),
         ];
      }
      let label = node.label.as_deref();
      let Some(off) = SWITCH.iter().position(|&s| Some(s) == label) else {
         return Vec::new();
      };
      // The sign and the word come last (2 children at rest without a screen
      // reader, 3+ when hovered or with screen-reader chrome).
      if node.child_count < 2 || !self.is_reply_silenced(cx) {
         self.turned = false;
         return Vec::new();
      }
      self.turned = true;
      self.discord_mention_off = off == 1;
      vec![
         UiOp::RemoveChild(node.child_count - 1),
         UiOp::RemoveChild(node.child_count - 2),
         UiOp::PushElement(switch(off == 1)),
      ]
   }

   fn on_ui_text(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      snap: &UiTextSnapshot,
   ) -> Vec<UiTextOp> {
      if !self.enabled {
         return Vec::new();
      }
      if snap.matched_scope_idx == 0 {
         let text = snap.text.as_str();
         // Without a screen reader, Discord still draws the `"ON"` / `"OFF"`
         // label inside `reply-mention-wrap`, so flip it in place and sync the
         // `@` icon color on transitions.
         if matches!(text, "ON" | "OFF")
            && snap.id_path.iter().any(|name| name == REPLY_MENTION_WRAP)
         {
            let discord_off = text == "OFF";
            let changed = self.discord_mention_off != discord_off;
            self.discord_mention_off = discord_off;
            if !self.is_reply_silenced(cx) {
               self.turned = false;
               return Vec::new();
            }
            self.turned = true;
            if changed {
               let _ = cx.ui().request_refresh();
            }
            let show_on = discord_off;
            let color = UiColor::SemanticToken(if show_on { "link" } else { "muted" }.to_owned());
            return vec![
               UiTextOp::SetText(if show_on { "ON" } else { "OFF" }.to_owned()),
               UiTextOp::SetColor(color),
            ];
         }
         // The name stands right before the switch (one of `REPLY_NAMES`
         // always, or under `Toolbar` when a screen reader wraps the bar).
         let in_reply_name = snap
            .id_path
            .iter()
            .any(|name| REPLY_NAMES.contains(&name.as_str()) || name.ends_with(LINE_ABOVE));
         if !HINTS.contains(&text) && !["ON", "OFF"].contains(&text) && in_reply_name {
            let guild = cx.messages().active_guild_id().ok().flatten();
            let known = self.targets.lookup_name(text, guild.as_deref()).0.is_some();
            self.replying_to = known.then(|| text.to_owned());
         }
      } else if self.turned {
         if let Some(hint) = HINTS.iter().position(|&hint| hint == snap.text) {
            return vec![UiTextOp::SetText(HINTS[1 - hint].to_owned())];
         }
      }
      Vec::new()
   }
}

#[cfg(test)] mod tests;
