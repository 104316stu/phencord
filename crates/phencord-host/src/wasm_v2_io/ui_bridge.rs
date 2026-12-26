//! Pure-safe translators between host UI/menu/composer/REST/store types and
//! WIT v0.2 types, enforcing icon allowlists, string bounds, and filename
//! sanitization.

#![forbid(unsafe_code)]

use std::sync::atomic::{
   AtomicU64,
   Ordering,
};

#[cfg(test)] use phencord_sdk::types_v2_ui::ParentTarget;
use phencord_sdk::{
   types_v2::UiColor as WitUiColor,
   types_v2_rest::{
      FilenameAnonymiseMode,
      UploadFilenamePolicy,
   },
   types_v2_ui::{
      DispatchPhase as WitDispatchPhase,
      MenuKind as WitMenuKind,
      MenuTarget as WitMenuTarget,
      MouseButton as WitMouseButton,
      UiBoxSpec,
      UiElement,
      UiLeafElement,
      UiLeafTarget,
      UiMouseBinding,
      UiTarget as WitUiTarget,
   },
};
#[cfg(test)]
use phencord_wasm_host::security_v2_ops::MAX_UI_PARENT_DEPTH;
use phencord_wasm_host::{
   security_v2::MAX_URL_BYTES,
   security_v2_ops::{
      MAX_UPLOAD_FILENAME_BYTES,
      sanitize_upload_filename,
   },
};

use super::state::{
   self,
   ActionKind,
   BoundMouseAction,
};
use crate::plugins::api::{
   DispatchPhase as HostDispatchPhase,
   MouseButton as HostMouseButton,
   Ui,
   UiAction,
   UiColor as HostUiColor,
   UiMouseAction,
   menus::{
      MenuKind as HostMenuKind,
      MenuTarget as HostMenuTarget,
   },
};

static FILENAME_SEQ: AtomicU64 = AtomicU64::new(1);

/// Maximum UTF-8 bytes copied per string field into a `UiNodeSnapshot` or
/// `UiTextSnapshot`.
pub(crate) const MAX_SNAPSHOT_STR_BYTES: usize = 256;

/// Truncates `s` to at most `max_bytes` on a UTF-8 char boundary.
pub(crate) fn clamp_utf8(s: &str, max_bytes: usize) -> String {
   if s.len() <= max_bytes {
      return s.to_owned();
   }
   let mut end = max_bytes;
   while end > 0 && !s.is_char_boundary(end) {
      end -= 1;
   }
   s[..end].to_owned()
}

/// Validates a guest-supplied Mana icon name against a static host allowlist.
pub(crate) fn allowlisted_icon_name(name: &str) -> Option<&'static str> {
   Some(match name {
      "Calendar" => "Calendar",
      "Clock" => "Clock",
      "PaperClock" => "PaperClock",
      "Keyboard" => "Keyboard",
      "Copy" => "Copy",
      "Code" => "Code",
      "AngleBrackets" => "AngleBrackets",
      "At" => "At",
      "ArrowLargeRight" => "ArrowLargeRight",
      "Language" => "Language",
      "Eye" => "Eye",
      "EyeSlash" => "EyeSlash",
      "Folder" => "Folder",
      "GameController" => "GameController",
      "Bell" => "Bell",
      "BellSlash" => "BellSlash",
      "Crown" => "Crown",
      "Link" => "Link",
      "LinkExternalSmall" => "LinkExternalSmall",
      "CircleInformation" => "CircleInformation",
      "Settings" => "Settings",
      "Download" => "Download",
      "Trash" => "Trash",
      "PlusSmall" => "PlusSmall",
      "User" => "User",
      "UserCircle" => "UserCircle",
      "Retry" => "Retry",
      "Refresh" => "Refresh",
      "Star" => "Star",
      "StarOutline" => "StarOutline",
      "CheckmarkSmall" => "CheckmarkSmall",
      "XSmall" => "XSmall",
      "GlobeEarth" => "GlobeEarth",
      "Image" => "Image",
      "Book" => "Book",
      "PencilSparkle" => "PencilSparkle",
      "ChevronSmallDown" => "ChevronSmallDown",
      "ChevronSmallUp" => "ChevronSmallUp",
      "ChevronSmallLeft" => "ChevronSmallLeft",
      "ChevronSmallRight" => "ChevronSmallRight",
      "PuzzlePiece" => "PuzzlePiece",
      "Wrench" => "Wrench",
      "File" => "File",
      "Browser" => "Browser",
      "MobilePhone" => "MobilePhone",
      "Screen" => "Screen",
      "VoiceNormal" => "VoiceNormal",
      _ => return None,
   })
}

/// The picture a guest means with an icon name, `avatar:<user id>/<hash>`,
/// `avatar:<user id>` for a person without one, or `role-icon:<role
/// id>/<hash>`.
fn named_picture(name: &str, size: f32) -> Option<Ui> {
   let (kind, rest) = name.split_once(':')?;
   let (folder, round) = match kind {
      "avatar" => ("avatars", true),
      "role-icon" => ("role-icons", false),
      _ => return None,
   };
   let (id, hash) = match rest.split_once('/') {
      Some((id, hash)) => (id, Some(hash)),
      None => (rest, None),
   };
   if id.len() > 20 || !id.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   let id: u64 = id.parse().ok()?;
   let is_hash = |hash: &str| {
      (1..=64).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
   };
   let path = match hash {
      Some(hash) if is_hash(hash) => format!("{folder}/{id}/{hash}.png?size=32"),
      None if round => format!("embed/avatars/{}.png", (id >> 22) % 6),
      _ => return None,
   };
   let url = format!("https://cdn.discordapp.com/{path}");
   Some(Ui::Picture { url, size, round })
}

/// Converts a WIT v0.2 `UiColor` into a host `plugins::api::UiColor`.
pub(crate) fn convert_ui_color(color: &WitUiColor) -> HostUiColor {
   match color {
      WitUiColor::Rgba(rgba) => HostUiColor::Rgb(rgba >> 8),
      WitUiColor::SemanticToken(token) => {
         match token.to_ascii_lowercase().as_str() {
            "strong" | "header-primary" | "text-strong" => HostUiColor::Strong,
            "muted" | "text-muted" | "channels-default" => HostUiColor::Muted,
            "link" | "text-link" => HostUiColor::Link,
            "icon" | "icon-default" | "interactive-normal" => HostUiColor::Icon,
            "error" | "danger" | "status-danger" | "text-danger" => HostUiColor::Error,
            _ => HostUiColor::Normal,
         }
      },
   }
}

/// Converts a WIT v0.2 `MouseButton` to host `plugins::api::MouseButton`.
pub(crate) fn convert_mouse_button(button: WitMouseButton) -> HostMouseButton {
   match button {
      WitMouseButton::Left => HostMouseButton::Left,
      WitMouseButton::Right => HostMouseButton::Right,
      WitMouseButton::Middle => HostMouseButton::Middle,
   }
}

/// Converts a WIT v0.2 `DispatchPhase` to host `plugins::api::DispatchPhase`.
pub(crate) fn convert_dispatch_phase(phase: WitDispatchPhase) -> HostDispatchPhase {
   match phase {
      WitDispatchPhase::Capture => HostDispatchPhase::Capture,
      WitDispatchPhase::Bubble => HostDispatchPhase::Bubble,
   }
}

/// Registers a revocable `BoundMouseAction` slot and produces a host `UiAction`
/// carrying the slot token.
pub(crate) fn bind_action_slot(
   kind: ActionKind,
   plugin_id: &str,
   action_id: &str,
   target_id: Option<&str>,
   payload_json: Option<&str>,
   button: WitMouseButton,
   phase: WitDispatchPhase,
) -> UiAction {
   let slot_id = state::register_mouse_action(BoundMouseAction {
      kind,
      plugin_id: plugin_id.to_owned(),
      action_id: action_id.to_owned(),
      target_id: target_id.map(str::to_owned),
      payload_json: payload_json.map(str::to_owned),
      button,
      phase,
   });
   UiAction::new(super::WASM_UI_ACTION_KEY_TAG, slot_id)
}

/// Converts a WIT v0.2 `UiMouseBinding` into a host `UiMouseAction`.
pub(crate) fn convert_mouse_binding(plugin_id: &str, b: &UiMouseBinding) -> UiMouseAction {
   let action = bind_action_slot(
      ActionKind::UiMouse,
      plugin_id,
      &b.action_id,
      b.target_id.as_deref(),
      b.payload_json.as_deref(),
      b.button,
      b.phase,
   );
   UiMouseAction::new(
      convert_mouse_button(b.button),
      convert_dispatch_phase(b.phase),
      action,
   )
}

fn with_tooltip(ui: Ui, text: Option<&str>) -> Ui {
   match text.filter(|text| !text.trim().is_empty()) {
      Some(text) => {
         Ui::Tooltip {
            ui:   Box::new(ui),
            text: text.to_owned(),
         }
      },
      None => ui,
   }
}

/// Converts a validated WIT v0.2 `UiLeafElement` into a host `Ui`.
fn convert_leaf(plugin_id: &str, leaf: &UiLeafElement) -> Option<Ui> {
   Some(match leaf {
      UiLeafElement::Text(t) => {
         let ui = Ui::Text {
            text:   t.text.clone(),
            color:  t.color.as_ref().map(convert_ui_color),
            size:   t.font_size_px,
            weight: t.bold.then_some(600.0),
         };
         with_tooltip(ui, t.tooltip.as_deref())
      },
      UiLeafElement::Icon(i) if i.icon_name.contains(':') => {
         named_picture(&i.icon_name, i.size_px.unwrap_or(16.0))?
      },
      UiLeafElement::Icon(i) => {
         let icon = allowlisted_icon_name(&i.icon_name)?;
         let ui = Ui::Icon {
            icon,
            size: i.size_px.unwrap_or(16.0),
            color: i.color.as_ref().map(convert_ui_color),
         };
         with_tooltip(ui, i.tooltip.as_deref())
      },
      UiLeafElement::IconButton(b) => {
         let icon = allowlisted_icon_name(&b.icon_name)?;
         let action = bind_action_slot(
            ActionKind::UiAction,
            plugin_id,
            &b.action_id,
            b.target_id.as_deref(),
            b.payload_json.as_deref(),
            WitMouseButton::Left,
            WitDispatchPhase::Bubble,
         );
         let button = Ui::icon_button(icon, b.tooltip.clone().unwrap_or_default(), action);
         match &b.color {
            Some(color) => button.color(convert_ui_color(color)),
            None if b.active => button.color(HostUiColor::Strong),
            None => button,
         }
      },
      UiLeafElement::Button(b) => {
         let action = bind_action_slot(
            ActionKind::UiAction,
            plugin_id,
            &b.action_id,
            b.target_id.as_deref(),
            b.payload_json.as_deref(),
            WitMouseButton::Left,
            WitDispatchPhase::Bubble,
         );
         Ui::button(b.label.clone(), action)
      },
   })
}

fn box_padding(spec: &UiBoxSpec) -> f32 {
   spec
      .padding_px
      .filter(|px| px.is_finite())
      .map_or(0.0, |px| px.clamp(0.0, 64.0))
}

fn convert_box_children(plugin_id: &str, spec: &UiBoxSpec) -> Vec<Ui> {
   spec
      .children
      .iter()
      .filter_map(|child| convert_leaf(plugin_id, child))
      .collect()
}

/// Converts a validated WIT v0.2 `UiElement` into a host `Ui`.
pub(crate) fn convert_ui_element(plugin_id: &str, el: &UiElement) -> Option<Ui> {
   match el {
      UiElement::Leaf(leaf) => convert_leaf(plugin_id, leaf),
      UiElement::Row(spec) => {
         Some(
            Ui::row(
               spec.gap_px.unwrap_or(4.0),
               convert_box_children(plugin_id, spec),
            )
            .padding(box_padding(spec)),
         )
      },
      UiElement::Column(spec) => {
         Some(
            Ui::column(
               spec.gap_px.unwrap_or(4.0),
               convert_box_children(plugin_id, spec),
            )
            .padding(box_padding(spec)),
         )
      },
   }
}

/// Checks whether a leaf selector matches `(id_name, automation, label)`.
pub(crate) fn matches_leaf_target(
   leaf: &UiLeafTarget,
   id_name: Option<&str>,
   automation: Option<&str>,
   label: Option<&str>,
) -> bool {
   match leaf {
      UiLeafTarget::Id(s) => id_name == Some(s.as_str()),
      UiLeafTarget::IdPrefix(p) => id_name.is_some_and(|n| n.starts_with(p.as_str())),
      UiLeafTarget::Automation(s) => automation == Some(s.as_str()),
      UiLeafTarget::AutomationPrefix(p) => automation.is_some_and(|a| a.starts_with(p.as_str())),
      UiLeafTarget::IdOrAutomation(s) => {
         id_name == Some(s.as_str()) || automation == Some(s.as_str())
      },
      UiLeafTarget::IdOrAutomationPrefix(p) => {
         id_name.is_some_and(|n| n.starts_with(p.as_str()))
            || automation.is_some_and(|a| a.starts_with(p.as_str()))
      },
      UiLeafTarget::Label(s) => label == Some(s.as_str()),
   }
}

/// Matches a `ParentOf` child selector at a given descendant depth
/// (`1..=MAX_UI_PARENT_DEPTH`).
#[cfg(test)]
pub(crate) fn matches_parent_of_child(
   parent: &ParentTarget,
   child_id: Option<&str>,
   child_automation: Option<&str>,
   child_label: Option<&str>,
   child_depth: usize,
) -> bool {
   child_depth == usize::from(parent.depth.clamp(1, MAX_UI_PARENT_DEPTH))
      && matches_leaf_target(&parent.child, child_id, child_automation, child_label)
}

/// Evaluates a `UiTarget` against a node and its enclosing ancestor chain
/// (nearest first). Note: live layout `ParentOf` matching learns container
/// keys via `WasmUiTable::inner` + `Learned` in `ui_tap::hook`.
pub(crate) fn matches_ui_target(
   target: &WitUiTarget,
   id_name: Option<&str>,
   automation: Option<&str>,
   label: Option<&str>,
   ancestors: &[(Option<&str>, Option<&str>, Option<&str>)],
) -> bool {
   match target {
      WitUiTarget::Leaf(leaf) => matches_leaf_target(leaf, id_name, automation, label),
      WitUiTarget::ParentOf(parent) => {
         let _ = parent.depth;
         false
      },
      WitUiTarget::Within(leaf) => {
         matches_leaf_target(leaf, id_name, automation, label)
            || ancestors
               .iter()
               .any(|&(aid, aauto, alabel)| matches_leaf_target(leaf, aid, aauto, alabel))
      },
   }
}

pub(crate) fn host_menu_kind_to_wit(kind: HostMenuKind) -> Option<WitMenuKind> {
   Some(match kind {
      HostMenuKind::Role => WitMenuKind::Role,
      HostMenuKind::SearchResult => WitMenuKind::SearchResult,
      HostMenuKind::Guild => WitMenuKind::Guild,
      HostMenuKind::Message => WitMenuKind::Message,
      HostMenuKind::User => WitMenuKind::User,
      HostMenuKind::Channel => WitMenuKind::Channel,
      HostMenuKind::ChatImage => WitMenuKind::ChatImage,
      HostMenuKind::MediaViewer => WitMenuKind::MediaViewer,
      HostMenuKind::ExpressionPicker => WitMenuKind::ExpressionPicker,
   })
}

pub(crate) fn host_menu_target_to_wit(target: &HostMenuTarget) -> Option<WitMenuTarget> {
   let kind = host_menu_kind_to_wit(target.kind)?;
   Some(WitMenuTarget {
      kind,
      guild_id: target.guild_id.map(|id| id.to_string()),
      channel_id: target.channel_id.map(|id| id.to_string()),
      message_id: target.message_id.map(|id| id.to_string()),
      user_id: target.user_id.map(|id| id.to_string()),
      role_id: target.role_id.map(|id| id.to_string()),
      query_text: None,
      url: target.url.as_deref().map(|u| clamp_utf8(u, MAX_URL_BYTES)),
   })
}

/// Defense-in-depth wrapper over `sanitize_upload_filename` that also strips
/// leading dots/`..` sequences and re-checks Windows DOS reserved device stems
/// (preventing `"../../CON.txt"` -> `"....CON.txt"` bypasses).
pub(crate) fn sanitize_upload_filename_strict(raw: &str) -> Option<String> {
   const RESERVED: &[&str] = &[
      "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
      "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
   ];
   let base = sanitize_upload_filename(raw)?;
   let cleaned = base
      .trim_start_matches(['.', ' '])
      .trim_end_matches(['.', ' ']);
   if cleaned.is_empty() || cleaned.contains("..") {
      return None;
   }
   let stem = cleaned.split('.').next().unwrap_or(cleaned).trim_end();
   if RESERVED.contains(&stem.to_ascii_uppercase().as_str()) {
      return None;
   }
   Some(cleaned.to_owned())
}

/// Applies a push-based `UploadFilenamePolicy` and sanitizes the result via
/// [`sanitize_upload_filename_strict`], preserving the original `.ext` within
/// `MAX_UPLOAD_FILENAME_BYTES`.
pub(crate) fn apply_upload_filename_policy(
   policy: &UploadFilenamePolicy,
   original: &str,
) -> Option<String> {
   let ext = match original.rsplit_once('.') {
      Some((stem, e)) if !stem.is_empty() && !e.is_empty() && e.len() <= 16 => format!(".{e}"),
      _ => String::new(),
   };
   let max_base_len = MAX_UPLOAD_FILENAME_BYTES.saturating_sub(ext.len()).max(1);
   let len = usize::from(policy.name_length).clamp(1, max_base_len);
   match policy.mode {
      FilenameAnonymiseMode::Consistent => {
         let raw_base = if policy.consistent_name.is_empty() {
            "attachment"
         } else {
            &policy.consistent_name
         };
         let base = clamp_utf8(raw_base, max_base_len);
         let candidate = format!("{base}{ext}");
         sanitize_upload_filename_strict(&candidate)
      },
      FilenameAnonymiseMode::Timestamp => {
         let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
         let base = clamp_utf8(&format!("{ms}"), max_base_len);
         let candidate = format!("{base}{ext}");
         sanitize_upload_filename_strict(&candidate)
      },
      FilenameAnonymiseMode::RandomAlnum => {
         const ALPH: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
         // Retry up to 8 times if a short random stem (e.g. len == 3) collides
         // with a Windows reserved DOS device name like `CON` or `NUL`.
         for _ in 0..8 {
            let mut seed = FILENAME_SEQ
               .fetch_add(1, Ordering::Relaxed)
               .wrapping_mul(0x9E37_79B9_7F4A_7C15)
               ^ (std::time::SystemTime::now()
                  .duration_since(std::time::UNIX_EPOCH)
                  .unwrap_or_default()
                  .as_nanos() as u64);
            let mut base = String::with_capacity(len);
            for _ in 0..len {
               seed = seed
                  .wrapping_mul(6_364_136_223_846_793_005)
                  .wrapping_add(1_442_695_040_888_963_407);
               let idx = ((seed >> 33) as usize) % ALPH.len();
               base.push(ALPH[idx] as char);
            }
            let candidate = format!("{base}{ext}");
            if let Some(sanitized) = sanitize_upload_filename_strict(&candidate) {
               return Some(sanitized);
            }
         }
         None
      },
   }
}
