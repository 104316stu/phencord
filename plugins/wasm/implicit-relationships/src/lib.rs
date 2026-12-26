//! WASM `@0.2.0` port of `ImplicitRelationships` (`implicitRelationships`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod model;
mod parse;

use std::collections::{
   BTreeMap,
   BTreeSet,
   VecDeque,
};

pub use model::{
   AffinitySignals,
   AffinityTracker,
   ImplicitContact,
   MAX_DM_CHANNELS,
   MAX_RELATIONSHIPS,
   MAX_SHARED_GUILDS_PER_USER,
   MAX_TRACKED_USERS,
   extract_user_id_from_node,
};
use parse::{
   ChannelPayload,
   GuildPayload,
   MessagePayload,
   OutgoingCmdPayload,
   ReadyPayload,
   RelationshipPayload,
   RelationshipRemovePayload,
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
   ToastKind,
   UiColor,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
   Verdict,
};

const COMMAND_NAME: &str = "/implicit-relationships";
/// How many people the command names unless it says another number.
const DEFAULT_LIMIT: usize = 5;
const MAX_MEMBER_VIEWS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct ImplicitRelationshipsSettings {
   #[setting(
      key = "sortByAffinity",
      label = "Sort By Affinity",
      description = "List the people you interact with most first in /implicit-relationships. When this is off, names go from A to Z.",
      default = true,
      requires_restart = false
   )]
   pub sort_by_affinity: bool,
}

impl Default for ImplicitRelationshipsSettings {
   fn default() -> Self {
      Self {
         sort_by_affinity: true,
      }
   }
}

pub fn implicit_ui_targets() -> Vec<UiTarget> {
   vec![
      UiTarget::Leaf(UiLeafTarget::Id("member".to_owned())),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("member-row-".to_owned())),
   ]
}

fn parse_command_limit(content: &str) -> Option<usize> {
   let trimmed = content.trim();
   if trimmed == COMMAND_NAME {
      return Some(DEFAULT_LIMIT);
   }
   let rest = trimmed.strip_prefix(COMMAND_NAME)?;
   let arg = rest.strip_prefix(' ')?.trim();
   if arg.is_empty() {
      return Some(DEFAULT_LIMIT);
   }
   arg.parse::<usize>().ok().map(|n| n.max(1))
}

#[phencord_sdk::plugin_v2(
    id = "implicitRelationships",
    name = "ImplicitRelationships",
    description = "Shows how much you have to do with people who are not your friends. The member list gets a score, and /implicit-relationships names the closest ones.",
    authors = ["aerosstube"],
    tags = ["Friends", "Servers"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, OutgoingMessage, Notifications],
    needs_v2 = [UiTapLayout],
    gateway_events = [
        "READY",
        "RELATIONSHIP_ADD",
        "RELATIONSHIP_UPDATE",
        "RELATIONSHIP_REMOVE",
        "CHANNEL_CREATE",
        "GUILD_CREATE",
        "MESSAGE_CREATE",
    ],
    hooks = [GatewayEvent, OutgoingMessage, UiLayout],
)]
#[derive(Debug, Default)]
pub struct ImplicitRelationships {
   enabled:      bool,
   tracker:      AffinityTracker,
   /// Last observed member-list `view_id` per visible user id, so live score
   /// changes from gateway events repaint the member list without hover.
   member_views: BTreeMap<String, u64>,
   view_order:   VecDeque<String>,
}

impl ImplicitRelationships {
   pub fn tracker(&self) -> &AffinityTracker {
      &self.tracker
   }

   fn record_member_view(&mut self, uid: &str, view_id: u64) {
      if view_id == 0 {
         return;
      }
      if !self.member_views.contains_key(uid) {
         while self.view_order.len() >= MAX_MEMBER_VIEWS {
            if let Some(oldest) = self.view_order.pop_front() {
               self.member_views.remove(&oldest);
            }
         }
         self.view_order.push_back(uid.to_owned());
      }
      self.member_views.insert(uid.to_owned(), view_id);
   }

   fn notify_changed_member_views(
      &self,
      cx: &mut CxV2<'_, ImplicitRelationshipsSettings>,
      before: &[Option<u32>],
   ) {
      let mut notified = BTreeSet::new();
      for ((uid, &view_id), &prev_score) in self.member_views.iter().zip(before) {
         if self.tracker.score_for(uid) != prev_score && notified.insert(view_id) {
            let _ = cx.ui_tap().notify_view(view_id);
         }
      }
   }
}

impl Plugin for ImplicitRelationships {
   type Settings = ImplicitRelationshipsSettings;

   fn manifest() -> PluginManifest {
      ImplicitRelationships::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ImplicitRelationships {
   fn manifest_v2() -> PluginManifestV2 {
      ImplicitRelationships::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      cx.ui_tap().set_ui_targets(&implicit_ui_targets())?;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.tracker.clear();
      self.member_views.clear();
      self.view_order.clear();
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      let before: Vec<Option<u32>> = self
         .member_views
         .keys()
         .map(|uid| self.tracker.score_for(uid))
         .collect();
      match event.name.as_str() {
         "READY" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            let host_self = event
               .current_user_id
               .clone()
               .or_else(|| cx.gateway().current_user_id().ok().flatten());
            self.tracker.apply_ready(&ready, host_self.as_deref());
         },
         "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
            let Ok(rel) = serde_json::from_str::<RelationshipPayload>(&event.payload_json) else {
               return;
            };
            self.tracker.apply_relationship_add(&rel);
         },
         "RELATIONSHIP_REMOVE" => {
            let Ok(rel) = serde_json::from_str::<RelationshipRemovePayload>(&event.payload_json)
            else {
               return;
            };
            self.tracker.apply_relationship_remove(&rel);
         },
         "CHANNEL_CREATE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            self.tracker.apply_channel_create(&ch);
         },
         "GUILD_CREATE" => {
            let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
               return;
            };
            self.tracker.apply_guild_create(&guild);
         },
         "MESSAGE_CREATE" => {
            let Ok(msg) = serde_json::from_str::<MessagePayload>(&event.payload_json) else {
               return;
            };
            self.tracker.apply_message_create(&msg);
         },
         _ => return,
      }
      if !before.is_empty() {
         self.notify_changed_member_views(cx, &before);
      }
   }

   fn on_outgoing_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled || !payload_json.contains(COMMAND_NAME) {
         return Verdict::Pass;
      }
      let Ok(payload) = serde_json::from_str::<OutgoingCmdPayload>(payload_json) else {
         return Verdict::Pass;
      };
      let Some(limit) = payload.content.as_deref().and_then(parse_command_limit) else {
         return Verdict::Pass;
      };
      let report = self
         .tracker
         .format_command_report(cx.settings().sort_by_affinity, limit);
      let _ = cx.system().show_typed_toast(&report, ToastKind::Info);
      Verdict::Block
   }

   fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let Some(uid) = extract_user_id_from_node(node) else {
         return Vec::new();
      };
      if let Some(view_id) = node.view_id {
         self.record_member_view(&uid, view_id);
      }
      let Some(score) = self.tracker.score_for(&uid) else {
         return Vec::new();
      };
      vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(
         UiTextSpec {
            text:         format!("Affinity {score}"),
            color:        Some(UiColor::SemanticToken("muted".to_owned())),
            font_size_px: Some(11.0),
            bold:         false,
            tooltip:      Some("Implicit relationship score".to_owned()),
         },
      )))]
   }
}

#[cfg(test)] mod tests;
