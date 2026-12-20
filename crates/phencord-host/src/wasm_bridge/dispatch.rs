//! Event dispatchers forwarding message, gateway, and voice events into active
//! WASM plugins.

#![forbid(unsafe_code)]

use std::sync::PoisonError;

use phencord_common::health;
use phencord_sdk::{
   types::{
      GatewayEvent,
      Grant,
      Verdict,
      VoiceDecision,
      VoiceEvent,
   },
   types_v2::{
      OpenUrlRequest,
      UrlVerdict,
   },
};
use phencord_wasm_host::security_v2::{
   MAX_URL_BYTES,
   parse_safe_url,
};

use super::{
   WasmBridgeState,
   active_hook_caps,
   bridge_get,
   has_active_grant,
   v2_backend_policy,
   v2_policy_state,
};

/// Publishes updated hook atomics and returns deferred UI/health notifications
/// only when a slot's health or active state actually flipped.
pub(super) fn publish_after_dispatch(
   st: &mut WasmBridgeState,
) -> Option<(health::HookState, String, bool)> {
   let prev_caps = active_hook_caps();
   st.publish_atomics();
   if active_hook_caps() != prev_caps {
      v2_backend_policy::mark_bus_sync_dirty();
   }
   st.refresh_snapshot_on_health_change()
}

pub(super) fn flush_dispatch_transition(transition: Option<(health::HookState, String, bool)>) {
   v2_backend_policy::flush_deferred_policy_side_effects();
   let Some((state, detail, dt_changed)) = transition else {
      return;
   };
   health::set_subsystem("wasm_plugins", state, detail);
   if dt_changed {
      crate::ui_tap::request_theme_repaint();
   }
   crate::native_input::schedule_ui_refresh();
}

/// Maximum byte size accepted for a guest-returned `Verdict::Modified` payload
/// (2 MiB).
pub(super) const MAX_MODIFIED_PAYLOAD_BYTES: usize = 2 * 1024 * 1024;

pub(super) fn apply_modified_json(target: &mut serde_json::Value, next: &str, kind: &str) -> bool {
   if next.len() > MAX_MODIFIED_PAYLOAD_BYTES {
      log::warn!(
         "wasm_plugins: {kind} modified payload exceeded {MAX_MODIFIED_PAYLOAD_BYTES} bytes"
      );
      return false;
   }
   match serde_json::from_str::<serde_json::Value>(next) {
      Ok(val) if val.is_object() => {
         *target = val;
         true
      },
      Ok(_) => {
         log::warn!("wasm_plugins: {kind} message returned non-object JSON");
         false
      },
      Err(err) => {
         log::warn!("wasm_plugins: {kind} message returned invalid JSON: {err}");
         false
      },
   }
}

/// Outcome of applying outgoing-message [`Verdict`]s across active WASM
/// plugins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutgoingDispatchOutcome {
   Unchanged,
   Modified,
   Blocked,
}

fn apply_outgoing_verdict(
   msg: &mut serde_json::Value,
   verdict: Verdict,
) -> OutgoingDispatchOutcome {
   match verdict {
      Verdict::Modified(next) => {
         if apply_modified_json(msg, &next, "outgoing") {
            OutgoingDispatchOutcome::Modified
         } else {
            OutgoingDispatchOutcome::Unchanged
         }
      },
      Verdict::Block => OutgoingDispatchOutcome::Blocked,
      Verdict::Pass => OutgoingDispatchOutcome::Unchanged,
   }
}

/// Dispatches an outgoing Discord message JSON object to active WASM plugins,
/// preserving `Verdict::Block` and short-circuiting subsequent plugins.
pub(crate) fn dispatch_outgoing_message_outcome(
   msg: &mut serde_json::Value,
) -> OutgoingDispatchOutcome {
   if !has_active_grant(Grant::OutgoingMessage) {
      return OutgoingDispatchOutcome::Unchanged;
   }
   let Ok(payload) = serde_json::to_string(msg) else {
      return OutgoingDispatchOutcome::Unchanged;
   };
   let Some(lock) = bridge_get() else {
      return OutgoingDispatchOutcome::Unchanged;
   };
   let (verdict, transition) = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      let verdict = st
         .host
         .as_mut()
         .map_or(Verdict::Pass, |h| h.dispatch_outgoing_message(&payload));
      let transition = publish_after_dispatch(&mut st);
      (verdict, transition)
   };
   flush_dispatch_transition(transition);
   apply_outgoing_verdict(msg, verdict)
}

/// Dispatches edited Discord message text to active WASM plugins.
pub(crate) fn dispatch_edit_message(content: &mut String) -> bool {
   if !has_active_grant(Grant::EditMessage) {
      return false;
   }
   let Some(lock) = bridge_get() else {
      return false;
   };
   let ((verdict, saw_block), transition) = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      let outcome = st.host.as_mut().map_or((Verdict::Pass, false), |h| {
         h.dispatch_edit_message_nonblocking(content)
      });
      let transition = publish_after_dispatch(&mut st);
      (outcome, transition)
   };
   flush_dispatch_transition(transition);
   if saw_block {
      log::warn!(
         "wasm_plugins: edit Verdict::Block cannot abort edit in bool dispatcher (preserving earlier edits)"
      );
   }
   match verdict {
      Verdict::Modified(next) => {
         if next.len() > MAX_MODIFIED_PAYLOAD_BYTES {
            log::warn!(
               "wasm_plugins: edit modified payload exceeded {MAX_MODIFIED_PAYLOAD_BYTES} bytes"
            );
            return false;
         }
         *content = next;
         true
      },
      Verdict::Block => {
         log::warn!(
            "wasm_plugins: edit Verdict::Block cannot abort edit in bool dispatcher (failing open)"
         );
         false
      },
      Verdict::Pass => false,
   }
}

/// Outcome of applying an incoming-message [`Verdict`] onto a mutable JSON
/// payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IncomingDispatchOutcome {
   Unchanged,
   Modified,
   Blocked,
}

pub(super) fn apply_incoming_verdict(
   msg: &mut serde_json::Value,
   verdict: Verdict,
) -> IncomingDispatchOutcome {
   match verdict {
      Verdict::Modified(next) => {
         if apply_modified_json(msg, &next, "incoming") {
            IncomingDispatchOutcome::Modified
         } else {
            IncomingDispatchOutcome::Unchanged
         }
      },
      Verdict::Block => IncomingDispatchOutcome::Blocked,
      Verdict::Pass => IncomingDispatchOutcome::Unchanged,
   }
}

/// Suppresses a blocked incoming message's body, media, and mentions strictly
/// when the author is known and not one of the signed-in accounts (`own`).
/// Keeps structural envelope fields intact so `from_str_message` always parses
/// a valid `Message`.
pub(crate) fn suppress_blocked_foreign_message(msg: &mut serde_json::Value, own: &[u64]) -> bool {
   let author_id = msg.get("author").and_then(|a| a.get("id")).and_then(|v| {
      v.as_str()
         .and_then(|s| s.parse::<u64>().ok())
         .or_else(|| v.as_u64())
   });
   if !author_id.is_some_and(|a| a != 0 && !own.is_empty() && !own.contains(&a)) {
      return false;
   }
   let Some(obj) = msg.as_object_mut() else {
      return false;
   };
   obj.insert(
      "content".to_owned(),
      serde_json::Value::String(String::new()),
   );
   for key in [
      "embeds",
      "attachments",
      "sticker_items",
      "components",
      "mentions",
   ] {
      if obj.contains_key(key) {
         obj.insert(key.to_owned(), serde_json::Value::Array(Vec::new()));
      }
   }
   true
}

/// Dispatches an incoming Discord message JSON object to active WASM plugins,
/// preserving `Verdict::Block` explicitly for callers.
pub(crate) fn dispatch_incoming_message_outcome(
   msg: &mut serde_json::Value,
) -> IncomingDispatchOutcome {
   if !has_active_grant(Grant::IncomingMessage) {
      return IncomingDispatchOutcome::Unchanged;
   }
   let Ok(payload) = serde_json::to_string(msg) else {
      return IncomingDispatchOutcome::Unchanged;
   };
   let Some(lock) = bridge_get() else {
      return IncomingDispatchOutcome::Unchanged;
   };
   let (verdict, transition) = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      let verdict = st
         .host
         .as_mut()
         .map_or(Verdict::Pass, |h| h.dispatch_incoming_message(&payload));
      let transition = publish_after_dispatch(&mut st);
      (verdict, transition)
   };
   flush_dispatch_transition(transition);
   apply_incoming_verdict(msg, verdict)
}

/// Dispatches an incoming Discord message JSON object to active WASM plugins,
/// honoring `Verdict::Block` on foreign messages via safe body/media
/// suppression while refusing to suppress own or unattributed messages.
pub(crate) fn dispatch_incoming_message(msg: &mut serde_json::Value) -> bool {
   match dispatch_incoming_message_outcome(msg) {
      IncomingDispatchOutcome::Modified => true,
      IncomingDispatchOutcome::Blocked => {
         let own = crate::plugins::signed_in_accounts();
         if suppress_blocked_foreign_message(msg, &own) {
            true
         } else {
            log::warn!(
               "wasm_plugins: incoming Verdict::Block refused for own or unattributed message"
            );
            false
         }
      },
      IncomingDispatchOutcome::Unchanged => false,
   }
}

/// Dispatches a Discord Gateway event to active WASM plugins holding
/// [`Grant::Gateway`].
pub(crate) fn dispatch_gateway_event(event: &str, data: &serde_json::Value) {
   if !has_active_grant(Grant::Gateway) {
      return;
   }
   let Ok(payload_json) = serde_json::to_string(data) else {
      return;
   };
   let Some(lock) = bridge_get() else {
      return;
   };
   let ev = GatewayEvent {
      name: event.to_owned(),
      payload_json,
      current_user_id: crate::plugins::api::current_user_id().map(|id| id.to_string()),
   };
   let transition = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      if let Some(host) = st.host.as_mut() {
         host.dispatch_gateway_event(&ev);
      }
      publish_after_dispatch(&mut st)
   };
   flush_dispatch_transition(transition);
}

/// Dispatches a voice event to active WASM plugins holding the event's required
/// grant.
pub(super) fn dispatch_voice_event(event: &VoiceEvent) -> VoiceDecision {
   let required = match event {
      VoiceEvent::SoundPlay(_) => Grant::Sound,
      VoiceEvent::VoiceJoin(_) => Grant::VoiceJoin,
      VoiceEvent::VoiceVolume(_) => Grant::VoiceVolume,
   };
   if !has_active_grant(required) {
      return VoiceDecision::Pass;
   }
   let Some(lock) = bridge_get() else {
      return VoiceDecision::Pass;
   };
   let (decision, transition) = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      let decision = st
         .host
         .as_mut()
         .map_or(VoiceDecision::Pass, |h| h.dispatch_voice_event(event));
      let transition = publish_after_dispatch(&mut st);
      (decision, transition)
   };
   flush_dispatch_transition(transition);
   decision
}

/// Evaluates an `OPEN_URL` request across active WASM `open-url` plugins.
/// Returns `UrlVerdict::Pass` in ~1 ns when no plugin enabled URL interception.
pub(crate) fn evaluate_open_url(raw_url: &str) -> UrlVerdict {
   if !v2_policy_state::is_url_intercept_active() {
      return UrlVerdict::Pass;
   }
   let Ok(parsed) = parse_safe_url(raw_url, MAX_URL_BYTES) else {
      return UrlVerdict::Pass;
   };
   let Some(lock) = bridge_get() else {
      return UrlVerdict::Pass;
   };
   let req = OpenUrlRequest {
      url:    raw_url.to_owned(),
      scheme: parsed.scheme,
      host:   parsed.host.map(|h| h.to_ascii_lowercase()),
   };
   let (verdict, transition) = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      let verdict = st
         .host
         .as_mut()
         .map_or(UrlVerdict::Pass, |h| h.dispatch_open_url(&req));
      let transition = publish_after_dispatch(&mut st);
      (verdict, transition)
   };
   flush_dispatch_transition(transition);
   verdict
}

/// Dispatches a due host-owned timer event into an active WASM plugin.
pub(crate) fn dispatch_timer(plugin_id: &str, timer_id: u64, now_ms: u64) {
   let Some(lock) = bridge_get() else {
      return;
   };
   let transition = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      if let Some(host) = st.host.as_mut() {
         host.dispatch_timer(plugin_id, timer_id, now_ms);
      }
      publish_after_dispatch(&mut st)
   };
   flush_dispatch_transition(transition);
}

#[cfg(test)]
mod tests {
   use serde_json::json;

   use super::*;

   #[test]
   fn apply_outgoing_verdict_preserves_block_without_mutating_payload() {
      let mut msg = json!({ "content": "/edituser test" });
      assert_eq!(
         apply_outgoing_verdict(&mut msg, Verdict::Block),
         OutgoingDispatchOutcome::Blocked
      );
      assert_eq!(msg["content"], "/edituser test");

      assert_eq!(
         apply_outgoing_verdict(&mut msg, Verdict::Pass),
         OutgoingDispatchOutcome::Unchanged
      );
      assert_eq!(msg["content"], "/edituser test");

      assert_eq!(
         apply_outgoing_verdict(
            &mut msg,
            Verdict::Modified(r#"{"content":"rewritten"}"#.to_owned())
         ),
         OutgoingDispatchOutcome::Modified
      );
      assert_eq!(msg["content"], "rewritten");

      assert_eq!(
         apply_outgoing_verdict(&mut msg, Verdict::Modified("not-json".to_owned())),
         OutgoingDispatchOutcome::Unchanged
      );
      assert_eq!(
         apply_outgoing_verdict(&mut msg, Verdict::Modified("[]".to_owned())),
         OutgoingDispatchOutcome::Unchanged
      );
      assert_eq!(msg["content"], "rewritten");
   }
}
