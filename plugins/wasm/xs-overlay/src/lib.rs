//! WASM Component v0.2 port of `XSOverlay` (`xsOverlay`).
//!
//! Uses WIT v0.2 `host-system::send-local-overlay-notification` (loopback-only
//! bridge) with zero raw sockets and zero background threads.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod message;
mod names;
mod payload;
mod settings;

use std::collections::VecDeque;

use message::{
   IncomingMessagePayload,
   XsOverlayGateState,
   author_display_title,
   infer_event_kind,
   message_text,
};
use names::ServerNames;
pub use payload::{
   DEFAULT_UDP_PORT,
   DEFAULT_WS_PORT,
   MAX_OVERLAY_WIRE_BYTES,
   MAX_XSOVERLAY_PAYLOAD_BYTES,
   ShownNames,
   XsOverlayEndpoint,
   XsOverlayEventKind,
   XsOverlayInput,
   XsOverlayPayload,
   XsOverlaySettings,
   build_local_overlay_request,
   build_xsoverlay_notification,
   encode_xsoverlay_udp_json,
   notification_command,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   LocalOverlayRequest,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   Verdict,
   helpers::was_read_before,
};

const MAX_PENDING_NOTIFICATIONS: usize = 64;

#[phencord_sdk::plugin_v2(
    id = "xsOverlay",
    name = "XSOverlay",
    description = "Sends new messages to XSOverlay so you can read them in VR",
    authors = ["aerosstube"],
    tags = ["Notifications"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, Time],
    needs_v2 = [LocalNotifier],
    hooks = [GatewayEvent, IncomingMessage],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "CHANNEL_CREATE",
        "CHANNEL_UPDATE",
        "GUILD_ROLE_CREATE",
        "GUILD_ROLE_UPDATE",
    ],
)]
#[derive(Debug, Default)]
pub struct XsOverlay {
   enabled:      bool,
   gate:         XsOverlayGateState,
   names:        ServerNames,
   last_payload: Option<(XsOverlayEndpoint, XsOverlayPayload)>,
   pending:      VecDeque<LocalOverlayRequest>,
}

impl XsOverlay {
   /// Returns the most recently formatted XSOverlay notification payload, if
   /// any.
   pub fn last_payload(&self) -> Option<&(XsOverlayEndpoint, XsOverlayPayload)> {
      self.last_payload.as_ref()
   }

   /// Drains queued loopback overlay notifications into
   /// `host-system::local-notifier`.
   pub fn flush_pending(&mut self, cx: &mut CxV2<'_, XsOverlaySettings>) {
      while let Some(req) = self.pending.pop_front() {
         if let Err(err) = cx.system().send_local_overlay_notification(&req) {
            cx.log()
               .debug(&format!("XSOverlay loopback delivery skipped: {err}"));
         }
      }
   }

   fn deliver_request(&mut self, req: LocalOverlayRequest) {
      if self.pending.len() >= MAX_PENDING_NOTIFICATIONS {
         self.pending.pop_front();
      }
      self.pending.push_back(req);
   }
}

impl Plugin for XsOverlay {
   type Settings = XsOverlaySettings;

   fn manifest() -> PluginManifest {
      XsOverlay::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      Ok(())
   }

   fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
      self.last_payload = None;
      self.pending.clear();
      self.gate.clear();
      self.names = ServerNames::default();
   }

   fn on_gateway_event(&mut self, _cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if self.enabled {
         self.names.hear(event);
      }
   }

   fn on_incoming_message(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled || was_read_before(payload_json) {
         return Verdict::Pass;
      }
      let Ok(msg) = serde_json::from_str::<IncomingMessagePayload>(payload_json) else {
         return Verdict::Pass;
      };
      let content = message_text(&msg);
      if content.is_empty() {
         return Verdict::Pass;
      }

      let me = cx.gateway().current_user_id().ok().flatten();
      let author_id = msg.author.as_ref().and_then(|a| a.id.as_deref());
      let is_self = msg.is_self
         || msg.author.as_ref().is_some_and(|a| a.is_self)
         || (me.is_some() && author_id.is_some() && author_id == me.as_deref());
      if is_self {
         return Verdict::Pass;
      }

      let input = XsOverlayInput {
         kind: infer_event_kind(&msg),
         title: author_display_title(&msg),
         content,
         names: self.names.shown_in(&msg),
         is_bot: msg.author.as_ref().is_some_and(|a| a.bot),
         icon_base64: None,
      };

      // Messages filtered out by settings do not consume the burst limit.
      let Some((endpoint, overlay_payload)) = build_xsoverlay_notification(&input, cx.settings())
      else {
         return Verdict::Pass;
      };

      let now_ms = cx.time().unix_ms().unwrap_or(0);
      if !self.gate.allow_and_record(msg.id.as_deref(), now_ms) {
         return Verdict::Pass;
      }

      if let Some(req) = build_local_overlay_request(&endpoint, &overlay_payload) {
         self.deliver_request(req);
      }
      self.last_payload = Some((endpoint, overlay_payload));
      Verdict::Pass
   }
}

impl PluginV2 for XsOverlay {
   fn manifest_v2() -> PluginManifestV2 {
      XsOverlay::manifest_v2()
   }

   fn on_incoming_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      let verdict = cx.with_v1(|v1| self.on_incoming_message(v1, payload_json));
      self.flush_pending(cx);
      verdict
   }
}

#[cfg(test)] mod tests;
#[cfg(test)] mod tests_message;
