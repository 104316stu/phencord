//! `revealAllSpoilers` ABI v2 (`@0.3.0`) WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::VecDeque;

use phencord_sdk::{
   Cx,
   CxV2,
   DispatchPhase,
   MouseButton,
   NoSettings,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   UiLeafTarget,
   UiMouseBinding,
   UiMouseEvent,
   UiMouseVerdict,
   UiNodeSnapshot,
   UiOp,
   UiPanelItem,
   UiTarget,
};

/// `POLICY_REVEAL_ALL_SPOILERS` bit matching
/// `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_REVEAL_ALL_SPOILERS: u32 = 1 << 4;

pub const ACTION_REVEAL_SPOILERS: &str = "reveal-all-spoilers";
pub const REVEAL_PANEL_ID: &str = "revealAllSpoilers:reveal";
pub const MAX_COVERED_MESSAGES: usize = 512;
pub const MAX_REVEALED_CHANNELS: usize = 256;

const WORDS: &str = "{}/group/{}";
const WORD: &str = "{}/part/{}/{}";
const TARGET_COVER: u16 = 2;

/// Covered words, and covered pictures and files around their "Spoiler" sign.
pub fn spoiler_targets() -> Vec<UiTarget> {
   vec![
      UiTarget::Leaf(UiLeafTarget::Id(WORDS.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(WORD.to_owned())),
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Id("mh-upper".to_owned()),
         depth: 2,
      }),
   ]
}

/// Whether a click on `node` is a click on a spoiler. Several words lie in a
/// box of their own inside the covered words, one listener is enough.
fn is_spoiler(node: &UiNodeSnapshot) -> bool {
   if node.matched_target_idx == TARGET_COVER {
      return node.label.is_some();
   }
   !node
      .ancestors
      .iter()
      .any(|a| matches!(a.id_name.as_deref(), Some(WORDS | WORD)))
}

fn parse_nonzero_u64(raw: &str) -> Option<u64> {
   if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   raw.parse::<u64>().ok().filter(|&n| n != 0)
}

/// Channel and message around a spoiler. Discord writes both into the name of
/// the row, `chat-messages-<channel>-<message>`, when a screen reader is
/// active; otherwise the enclosing `msg#<id>` row carries the message id alone.
pub fn message_of(node: &UiNodeSnapshot) -> Option<(Option<u64>, u64)> {
   if let Some(pair) = node.ancestors.iter().find_map(|a| {
      let (channel, message) = a
         .automation_id
         .as_deref()?
         .strip_prefix("chat-messages-")?
         .split_once('-')?;
      Some((
         Some(parse_nonzero_u64(channel)?),
         parse_nonzero_u64(message)?,
      ))
   }) {
      return Some(pair);
   }
   node.ancestors.iter().find_map(|a| {
      if a.automation_id.is_some() || a.id_name.as_deref() != Some("msg") {
         return None;
      }
      let message = a.id_number.filter(|&n| n != 0)?;
      Some((None, message))
   })
}

/// Scope triggered by a modified click on a spoiler cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealScope {
   None,
   Message,
   Chat,
}

/// Classifies click modifiers: `Ctrl+Shift` / `Meta+Shift` reveals the active
/// channel, `Ctrl` / `Meta` reveals the clicked message's spoilers, and plain
/// or Shift-only clicks pass through untouched.
pub fn classify_click_scope(ev: &UiMouseEvent) -> RevealScope {
   let primary = ev.ctrl || ev.meta;
   if primary && ev.shift {
      RevealScope::Chat
   } else if primary {
      RevealScope::Message
   } else {
      RevealScope::None
   }
}

fn emit_reveal_payload(cx: &mut CxV2<'_, NoSettings>, json_payload: String) {
   let _ = cx.ui().upsert_panel_item(&UiPanelItem {
      id:        REVEAL_PANEL_ID.to_owned(),
      title:     json_payload,
      subtitle:  None,
      action_id: None,
   });
}

/// Arms Discord Phoenix's lazy user-spoiler detours (`spoiler_kind == 4`,
/// leaving NSFW/content warnings `0..=3` intact) and reveals spoilers strictly
/// on `Ctrl+Click` (single message) or `Ctrl+Shift+Click` (active channel).
#[phencord_sdk::plugin_v2(
    id = "revealAllSpoilers",
    name = "RevealAllSpoilers",
    description = "Reveals every spoiler in a message when you Ctrl-click. Add Shift for the whole channel.",
    authors = ["aerosstube"],
    tags = ["Accessibility", "Chat", "Shortcuts", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [UiSurface],
    needs_v2 = [ClientPolicy, UiTapLayout, UiTapMouse],
    hooks = [UiLayout, UiMouse],
)]
#[derive(Debug, Default)]
pub struct RevealAllSpoilersPlugin {
   active:   bool,
   /// Channel and message of the spoilers drawn so far, the newest last.
   covered:  VecDeque<(u64, u64)>,
   /// Channels where every spoiler was asked for.
   revealed: VecDeque<u64>,
}

impl RevealAllSpoilersPlugin {
   pub fn is_active(&self) -> bool {
      self.active
   }

   fn note_covered(&mut self, channel: u64, message: u64) {
      if self.covered.contains(&(channel, message)) {
         return;
      }
      if self.covered.len() >= MAX_COVERED_MESSAGES {
         self.covered.pop_front();
      }
      self.covered.push_back((channel, message));
   }

   /// Uncovers the channel. The host knows only messages that came while the
   /// plugin was on, so the others follow one by one.
   fn reveal_channel(&mut self, cx: &mut CxV2<'_, NoSettings>, channel: u64) {
      if !self.revealed.contains(&channel) {
         if self.revealed.len() >= MAX_REVEALED_CHANNELS {
            self.revealed.pop_front();
         }
         self.revealed.push_back(channel);
      }
      emit_reveal_payload(cx, format!(r#"{{"channel_id":"{channel}"}}"#));
      self.covered.retain(|&(at, message)| {
         let here = at == channel;
         if here {
            reveal_message(cx, message);
         }
         !here
      });
   }
}

/// Uncovers the channel of a message whose row does not name it. Which other
/// messages belong to that channel only the host can tell.
fn reveal_channel_of_message(cx: &mut CxV2<'_, NoSettings>, message: u64) {
   emit_reveal_payload(cx, format!(r#"{{"channel_of_msg":"{message}"}}"#));
}

fn reveal_message(cx: &mut CxV2<'_, NoSettings>, message: u64) {
   emit_reveal_payload(cx, format!(r#"{{"msg_id":"{message}"}}"#));
}

impl Plugin for RevealAllSpoilersPlugin {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      RevealAllSpoilersPlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for RevealAllSpoilersPlugin {
   fn manifest_v2() -> PluginManifestV2 {
      RevealAllSpoilersPlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      // Arms the lazy spoiler detours ONLY; the host registry reveals nothing
      // until a Ctrl+Click or Ctrl+Shift+Click emits a scoped reveal command.
      cx.policy()
         .set_client_ui_policy(POLICY_REVEAL_ALL_SPOILERS, None, None)?;
      if let Err(err) = cx.ui_tap().set_ui_targets(&spoiler_targets()) {
         let _ = cx.policy().set_client_ui_policy(0, None, None);
         return Err(err.into());
      }
      self.active = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.active = false;
      self.covered.clear();
      self.revealed.clear();
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui().remove_panel_item(REVEAL_PANEL_ID);
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.active || !is_spoiler(node) {
         return Vec::new();
      }
      let Some((channel, message)) = message_of(node) else {
         return Vec::new();
      };
      if let Some(channel) = channel {
         if self.revealed.contains(&channel) {
            reveal_message(cx, message);
            return Vec::new();
         }
         self.note_covered(channel, message);
      }
      vec![UiOp::AttachMouseDown(UiMouseBinding {
         action_id:    ACTION_REVEAL_SPOILERS.to_owned(),
         button:       MouseButton::Left,
         phase:        DispatchPhase::Capture,
         target_id:    Some(message.to_string()),
         payload_json: channel.map(|ch| ch.to_string()),
      })]
   }

   /// The click goes on to Discord, which uncovers the clicked spoiler itself.
   fn on_ui_mouse_action(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      ev: &UiMouseEvent,
   ) -> UiMouseVerdict {
      if self.active && ev.action_id == ACTION_REVEAL_SPOILERS && ev.button == MouseButton::Left {
         let number = |raw: &Option<String>| raw.as_deref().and_then(parse_nonzero_u64);
         match classify_click_scope(ev) {
            RevealScope::None => {},
            RevealScope::Message => {
               if let Some(message) = number(&ev.target_id) {
                  reveal_message(cx, message);
               }
            },
            RevealScope::Chat => {
               if let Some(channel) = number(&ev.payload_json) {
                  self.reveal_channel(cx, channel);
               } else if let Some(message) = number(&ev.target_id) {
                  reveal_channel_of_message(cx, message);
               }
            },
         }
      }
      UiMouseVerdict::default()
   }
}

#[cfg(test)] mod tests;
