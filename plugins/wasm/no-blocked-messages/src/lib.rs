//! WASM `@0.2.0` port of `NoBlockedMessages` (`noBlockedMessages`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod decode;
mod state;

use std::collections::HashSet;

use decode::{
   IncomingMessageRef,
   MessageAuthorBatch,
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
   RestInterceptClass,
   RestInterceptEvent,
   SettingValue,
   Settings,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
};
use state::{
   BlockedState,
   ProtoUpdatePayload,
   ReadyPayload,
   RelationshipPayload,
   is_valid_preloaded_proto_update,
   parse_u64_id,
};
pub use state::{
   MAX_REST_BODY_BYTES,
   MAX_REST_MESSAGES_PER_BATCH,
   MAX_TRACKED_MESSAGES,
   MAX_TRACKED_USERS,
   build_css,
};

/// The line "2 blocked messages - Show" in place of the messages. Its number is
/// the id of the first one.
const COLLAPSED: &str = "collapsed";
/// A message that is shown.
const MESSAGE: &str = "msg";
/// The row around either of them, with the same number. It has some room of its
/// own that has to go too.
const ROW: &str = "chat-item";
/// The date of a new day, in the row of its first message.
const DIVIDER: &str = "chat-divider";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct NoBlockedMessagesSettings {
   #[setting(
      key = "ignoreMessages",
      label = "Ignore Messages",
      description = "Empty new messages from people you blocked or ignored as soon as they arrive",
      default = false,
      requires_restart = false
   )]
   pub ignore_messages:        bool,
   #[setting(
      key = "applyToIgnoredUsers",
      label = "Apply To Ignored Users",
      description = "Hide messages from people you ignored too, not only from those you blocked",
      default = true
   )]
   pub apply_to_ignored_users: bool,
}

/// What Discord 2.0.102043 draws of messages from these people.
pub fn no_blocked_targets() -> Vec<UiTarget> {
   [COLLAPSED, MESSAGE, ROW, DIVIDER]
      .map(|id| UiTarget::Leaf(UiLeafTarget::Id(id.to_owned())))
      .into()
}

/// Whether the label of a collapsed line is about blocked people, or about
/// ignored ones if those count. Discord collapses spam in the same way.
fn is_about_blocked(label: &str, apply_to_ignored: bool) -> bool {
   label.contains("blocked message") || (apply_to_ignored && label.contains("ignored message"))
}

#[phencord_sdk::plugin_v2(
    id = "noBlockedMessages",
    name = "NoBlockedMessages",
    description = "Hides chat messages from people you have blocked or ignored",
    authors = ["aerosstube"],
    tags = ["Accessibility", "Chat"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, DynamicTheme],
    needs_v2 = [UiTapLayout, DiscordRestIntercept],
    gateway_events = [
        "READY",
        "RELATIONSHIP_ADD",
        "RELATIONSHIP_UPDATE",
        "RELATIONSHIP_REMOVE",
        "USER_SETTINGS_PROTO_UPDATE",
    ],
    hooks = [GatewayEvent, IncomingMessage, UiLayout, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct NoBlockedMessages {
   enabled: bool,
   state:   BlockedState,
   /// Rows that hold nothing but a hidden line.
   empty:   HashSet<u64>,
   /// Rows with a date.
   dated:   HashSet<u64>,
}

impl NoBlockedMessages {
   pub fn is_blocked(&self, user_id: u64) -> bool {
      self.state.is_blocked(user_id)
   }

   pub fn is_ignored(&self, user_id: u64) -> bool {
      self.state.is_ignored(user_id)
   }

   pub fn blocked_count(&self) -> usize {
      self.state.blocked_len()
   }

   pub fn ignored_count(&self) -> usize {
      self.state.ignored_len()
   }

   pub fn tracked_message_count(&self) -> usize {
      self.state.msg_author_len()
   }

   pub fn apply_enable(
      &mut self,
      cx: &mut CxV2<'_, NoBlockedMessagesSettings>,
   ) -> Result<(), PluginError> {
      self.enabled = true;
      let css = build_css(cx.settings().apply_to_ignored_users);
      cx.ui().set_css(&css)?;
      cx.ui_tap().set_ui_targets(&no_blocked_targets())?;
      cx.rest()
         .subscribe_rest_responses(&[RestInterceptClass::ChannelMessages])?;
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoBlockedMessagesSettings>) {
      self.enabled = false;
      self.state.clear();
      self.empty.clear();
      self.dated.clear();
      let _ = cx.rest().subscribe_rest_responses(&[]);
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui().clear_css();
   }
}

impl Plugin for NoBlockedMessages {
   type Settings = NoBlockedMessagesSettings;

   fn manifest() -> PluginManifest {
      NoBlockedMessages::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for NoBlockedMessages {
   fn manifest_v2() -> PluginManifestV2 {
      NoBlockedMessages::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      _value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      if key == "applyToIgnoredUsers" {
         self.empty.clear();
         let css = build_css(cx.settings().apply_to_ignored_users);
         let _ = cx.ui().set_css(&css);
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      let changed = match event.name.as_str() {
         "READY" => {
            serde_json::from_str::<ReadyPayload>(&event.payload_json)
               .ok()
               .is_some_and(|p| self.state.ingest_ready(&p))
         },
         "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
            serde_json::from_str::<RelationshipPayload>(&event.payload_json)
               .ok()
               .is_some_and(|r| self.state.ingest_relationship(&r))
         },
         "RELATIONSHIP_REMOVE" => {
            serde_json::from_str::<RelationshipPayload>(&event.payload_json)
               .ok()
               .is_some_and(|r| self.state.remove_relationship(&r))
         },
         "USER_SETTINGS_PROTO_UPDATE" => {
            serde_json::from_str::<ProtoUpdatePayload>(&event.payload_json)
               .ok()
               .is_some_and(|p| is_valid_preloaded_proto_update(&p))
         },
         _ => false,
      };
      if changed {
         self.empty.clear();
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_rest_intercept(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      ev: &RestInterceptEvent,
   ) -> Verdict {
      if !self.enabled
         || ev.class != RestInterceptClass::ChannelMessages
         || !(200..300).contains(&ev.status_code)
         || ev.body_json.len() > MAX_REST_BODY_BYTES
      {
         return Verdict::Pass;
      }
      let Ok(batch) = serde_json::from_str::<MessageAuthorBatch>(&ev.body_json) else {
         return Verdict::Pass;
      };
      let mut changed = false;
      for (msg_id, author_id) in batch.0 {
         changed |= self.state.record_message_author(msg_id, author_id);
      }
      if changed {
         let _ = cx.ui().request_refresh();
      }
      Verdict::Pass
   }

   fn on_incoming_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      let Ok(msg) = serde_json::from_str::<IncomingMessageRef>(payload_json) else {
         return Verdict::Pass;
      };
      let Some(author_id) = parse_u64_id(msg.author.as_ref().and_then(|a| a.id.as_deref())) else {
         return Verdict::Pass;
      };
      if let Some(msg_id) = parse_u64_id(msg.id.as_deref()) {
         self.state.record_message_author(msg_id, author_id);
      }
      let apply_ignored = cx.settings().apply_to_ignored_users;
      // Enforced on foreign messages via `suppress_blocked_foreign_message` on
      // the host.
      if cx.settings().ignore_messages && self.state.should_hide_author(author_id, apply_ignored) {
         Verdict::Block
      } else {
         Verdict::Pass
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let apply_ignored = cx.settings().apply_to_ignored_users;
      let Some(message) = node.id_number else {
         return Vec::new();
      };
      let hide = match node.id_name.as_deref() {
         Some(ROW) => self.empty.contains(&message),
         Some(DIVIDER) => {
            if self.dated.len() < MAX_TRACKED_MESSAGES {
               self.dated.insert(message);
            }
            false
         },
         Some(COLLAPSED) => {
            let hide = match self.state.author_of(message) {
               Some(author) => self.state.should_hide_author(author, apply_ignored),
               // Loaded before the plugin was turned on.
               None => {
                  let label = node.label.as_deref().unwrap_or("");
                  is_about_blocked(label, apply_ignored)
               },
            };
            // The row was laid out before its line. It can go from now on.
            if hide
               && !self.dated.contains(&message)
               && self.empty.len() < MAX_TRACKED_MESSAGES
               && self.empty.insert(message)
            {
               let _ = cx.ui().request_refresh();
            }
            hide
         },
         _ => {
            self
               .state
               .author_of(message)
               .is_some_and(|author| self.state.should_hide_author(author, apply_ignored))
         },
      };
      if hide { vec![UiOp::Hide] } else { Vec::new() }
   }
}

#[cfg(test)] mod tests;
