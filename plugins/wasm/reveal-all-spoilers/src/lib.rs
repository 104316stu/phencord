//! `revealAllSpoilers` ABI v2 (`@0.3.0`) WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   DispatchPhase,
   MouseButton,
   NoSettings,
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

pub const ANCHOR_TILE_SPOILER_COVER: &str = "tile-spoiler-cover";
pub const ANCHOR_SPOILER_COVER: &str = "spoiler-cover";
pub const ANCHOR_CONTAINER_SPOILER_PREFIX: &str = "container-spoiler-";
pub const ANCHOR_TEXT_PREVIEW_SPOILER_PREFIX: &str = "text-preview-spoiler-";
pub const ANCHOR_FILE_SPOILER_PREFIX: &str = "file-spoiler-";
pub const ANCHOR_AUDIO_SPOILER_PREFIX: &str = "audio-spoiler-";
pub const ANCHOR_SPOILER_PREFIX: &str = "spoiler-";
pub const ACTION_REVEAL_SPOILERS: &str = "reveal-all-spoilers";
pub const REVEAL_PANEL_ID: &str = "revealAllSpoilers:reveal";

const SPOILER_PREFIX_TARGET_IDX: u16 = 6;
const MESSAGE_ID_PREFIXES: &[&str] = &[
   ANCHOR_CONTAINER_SPOILER_PREFIX,
   "message-row-",
   "message-header-",
   "message-author-",
   "message-content-",
   "chat-row-",
];

/// Registers all verified Discord Phoenix `2.0.101686` spoiler UI anchors.
pub fn spoiler_targets() -> Vec<UiTarget> {
   vec![
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         ANCHOR_TILE_SPOILER_COVER.to_owned(),
      )),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         ANCHOR_SPOILER_COVER.to_owned(),
      )),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         ANCHOR_CONTAINER_SPOILER_PREFIX.to_owned(),
      )),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         ANCHOR_TEXT_PREVIEW_SPOILER_PREFIX.to_owned(),
      )),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         ANCHOR_FILE_SPOILER_PREFIX.to_owned(),
      )),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         ANCHOR_AUDIO_SPOILER_PREFIX.to_owned(),
      )),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         ANCHOR_SPOILER_PREFIX.to_owned(),
      )),
   ]
}

fn is_spoiler_anchor(name: &str) -> bool {
   name.starts_with(ANCHOR_TILE_SPOILER_COVER)
      || name.starts_with(ANCHOR_SPOILER_COVER)
      || name.starts_with(ANCHOR_CONTAINER_SPOILER_PREFIX)
      || name.starts_with(ANCHOR_TEXT_PREVIEW_SPOILER_PREFIX)
      || name.starts_with(ANCHOR_FILE_SPOILER_PREFIX)
      || name.starts_with(ANCHOR_AUDIO_SPOILER_PREFIX)
      || name.starts_with(ANCHOR_SPOILER_PREFIX)
}

fn is_spoiler_cover_node(node: &UiNodeSnapshot) -> bool {
   node
      .id_name
      .as_deref()
      .is_some_and(|n| n.starts_with(ANCHOR_SPOILER_COVER))
      || node
         .automation_id
         .as_deref()
         .is_some_and(|n| n.starts_with(ANCHOR_SPOILER_COVER))
}

fn is_spoiler_node(node: &UiNodeSnapshot) -> bool {
   node.id_name.as_deref().is_some_and(is_spoiler_anchor)
      || node.automation_id.as_deref().is_some_and(is_spoiler_anchor)
}

fn parse_nonzero_u64(raw: &str) -> Option<String> {
   if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   let parsed = raw.parse::<u64>().ok()?;
   (parsed != 0).then(|| parsed.to_string())
}

fn parse_message_id_from_str(s: &str) -> Option<String> {
   for prefix in MESSAGE_ID_PREFIXES {
      if let Some(rest) = s.strip_prefix(prefix) {
         let head = rest.split(['-', '.']).next()?;
         if let Some(id) = parse_nonzero_u64(head) {
            return Some(id);
         }
      }
   }
   None
}

fn legacy_id_number(name: Option<&str>, number: Option<u64>) -> Option<String> {
   let n = number.filter(|&v| v != 0)?;
   matches!(name, Some("msg" | "message-row")).then(|| n.to_string())
}

/// Extracts the enclosing non-zero Discord message ID from the spoiler node or
/// its nearest message ancestor.
pub fn extract_message_id(node: &UiNodeSnapshot) -> Option<String> {
   node
      .id_name
      .as_deref()
      .and_then(parse_message_id_from_str)
      .or_else(|| {
         node
            .automation_id
            .as_deref()
            .and_then(parse_message_id_from_str)
      })
      .or_else(|| {
         node
            .nearest_id
            .as_deref()
            .and_then(parse_message_id_from_str)
      })
      .or_else(|| {
         node.ancestors.iter().find_map(|a| {
            a.id_name
               .as_deref()
               .and_then(parse_message_id_from_str)
               .or_else(|| {
                  a.automation_id
                     .as_deref()
                     .and_then(parse_message_id_from_str)
               })
               .or_else(|| legacy_id_number(a.id_name.as_deref(), a.id_number))
         })
      })
      .or_else(|| legacy_id_number(node.id_name.as_deref(), node.id_number))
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

fn emit_reveal_payload(cx: &mut CxV2<'_, NoSettings>, json_payload: String) -> bool {
   cx.ui()
      .upsert_panel_item(&UiPanelItem {
         id:        REVEAL_PANEL_ID.to_owned(),
         title:     json_payload,
         subtitle:  None,
         action_id: None,
      })
      .is_ok()
}

/// Arms Discord Phoenix's lazy user-spoiler detours (`spoiler_kind == 4`,
/// leaving NSFW/content warnings `0..=3` intact) and reveals spoilers strictly
/// on `Ctrl+Click` (single message) or `Ctrl+Shift+Click` (active channel).
#[phencord_sdk::plugin_v2(
    id = "revealAllSpoilers",
    name = "RevealAllSpoilers",
    description = "Reveal all spoilers in a message by Ctrl-clicking a spoiler, or in the chat with Ctrl+Shift-click",
    authors = ["aerosstube"],
    tags = ["Accessibility", "Chat", "Shortcuts", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [UiSurface],
    needs_v2 = [ClientPolicy, UiTapLayout, UiTapMouse, Navigation],
    hooks = [UiLayout, UiMouse, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct RevealAllSpoilersPlugin {
   active:              bool,
   pending_visible_req: Option<u64>,
}

impl RevealAllSpoilersPlugin {
   pub fn is_active(&self) -> bool {
      self.active
   }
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
      self.pending_visible_req = None;
      self.active = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.active = false;
      self.pending_visible_req = None;
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui().remove_panel_item(REVEAL_PANEL_ID);
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }

   fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.active || !is_spoiler_node(node) {
         return Vec::new();
      }
      // `spoiler-cover` matches both the dedicated target (index 1) and the
      // generic `spoiler-` prefix (index 6); attach only once per node.
      if node.matched_target_idx == SPOILER_PREFIX_TARGET_IDX && is_spoiler_cover_node(node) {
         return Vec::new();
      }
      vec![UiOp::AttachMouseDown(UiMouseBinding {
         action_id:    ACTION_REVEAL_SPOILERS.to_owned(),
         button:       MouseButton::Left,
         phase:        DispatchPhase::Capture,
         target_id:    extract_message_id(node),
         payload_json: None,
      })]
   }

   fn on_ui_mouse_action(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      ev: &UiMouseEvent,
   ) -> UiMouseVerdict {
      if !self.active || ev.action_id != ACTION_REVEAL_SPOILERS || ev.button != MouseButton::Left {
         return UiMouseVerdict::default();
      }
      match classify_click_scope(ev) {
         RevealScope::None => UiMouseVerdict::default(),
         RevealScope::Message => {
            let Some(msg_id) = ev.target_id.as_deref().and_then(parse_nonzero_u64) else {
               return UiMouseVerdict::default();
            };
            let ok = emit_reveal_payload(cx, format!(r#"{{"msg_id":"{msg_id}"}}"#));
            UiMouseVerdict {
               stop_propagation: ok,
            }
         },
         RevealScope::Chat => {
            let msg_revealed = ev
               .target_id
               .as_deref()
               .and_then(parse_nonzero_u64)
               .is_some_and(|msg_id| {
                  emit_reveal_payload(cx, format!(r#"{{"msg_id":"{msg_id}"}}"#))
               });
            match cx.system().request_visible_channel() {
               Ok(req_id) => {
                  self.pending_visible_req = Some(req_id);
                  UiMouseVerdict {
                     stop_propagation: true,
                  }
               },
               Err(_) => {
                  UiMouseVerdict {
                     stop_propagation: msg_revealed,
                  }
               },
            }
         },
      }
   }

   fn on_visible_channel(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      channel_id: Option<&str>,
   ) {
      if !self.active || self.pending_visible_req != Some(req_id) {
         return;
      }
      self.pending_visible_req = None;
      let Some(cid) = channel_id.and_then(parse_nonzero_u64) else {
         return;
      };
      let _ = emit_reveal_payload(cx, format!(r#"{{"channel_id":"{cid}"}}"#));
   }
}

#[cfg(test)] mod tests;
