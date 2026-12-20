//! Owner-gated pure-safe Wave 4 host bridges called strictly outside `BRIDGE`
//! locks.

#![forbid(unsafe_code)]

use phencord_sdk::types_v2_ui::{
   DispatchPhase,
   MouseButton,
   UiMouseEvent,
   UiMouseVerdict,
};

use super::registry::plugin_has_ui_mouse_grant;

pub(super) const BETTER_UPLOAD_BUTTON_ID: &str = "betterUploadButton";
pub(super) const ANCHOR_COMPOSER_ATTACH: &str = "composer-attach";
pub(super) const ACTION_UPLOAD_LEFT: &str = "better-upload-button-upload";

/// Invokes `actions::upload_file::trigger_upload_file()` when
/// `betterUploadButton` handles a capture left-click on `"composer-attach"` and
/// requests propagation stop. Must be called strictly outside `BRIDGE` locks.
///
/// Returns `Some(triggered)` when the owner-gated upload path ran (letting
/// propagation continue if native upload dispatch is unavailable so the click
/// is never silently swallowed), or `None` for all other plugins/events.
pub(super) fn after_ui_mouse_action(
   plugin_id: &str,
   ev: &UiMouseEvent,
   verdict: UiMouseVerdict,
) -> Option<bool> {
   if plugin_id != BETTER_UPLOAD_BUTTON_ID
      || !plugin_has_ui_mouse_grant(plugin_id)
      || !verdict.stop_propagation
      || ev.action_id != ACTION_UPLOAD_LEFT
      || ev.button != MouseButton::Left
      || ev.phase != DispatchPhase::Capture
      || ev.target_id.as_deref() != Some(ANCHOR_COMPOSER_ATTACH)
   {
      return None;
   }
   Some(crate::actions::upload_file::trigger_upload_file())
}
