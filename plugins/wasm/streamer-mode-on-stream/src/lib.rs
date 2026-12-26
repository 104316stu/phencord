//! WASM port of `StreamerModeOnStream` (`streamerModeOnStream`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::{
   BTreeSet,
   VecDeque,
};

use phencord_sdk::{
   Cx,
   GatewayEvent,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
};
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
struct StreamEventPayload {
   #[serde(default)]
   stream_key: Option<String>,
}

/// Upper bound on tracked own stream keys to keep guest memory bounded.
pub const MAX_STREAM_ENTRIES: usize = 1024;

#[phencord_sdk::plugin(
    id = "streamerModeOnStream",
    name = "StreamerModeOnStream",
    description = "Turns Streamer Mode on while you share your screen and off again afterwards",
    authors = ["aerosstube"],
    tags = ["Privacy", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, StreamerMode],
)]
#[derive(Debug, Default)]
pub struct StreamerModeOnStream {
   enabled:              bool,
   active_streams:       BTreeSet<String>,
   stream_order:         VecDeque<String>,
   streamer_mode_active: bool,
}

impl StreamerModeOnStream {
   pub fn is_streamer_mode_active(&self) -> bool {
      self.streamer_mode_active
   }

   pub fn active_stream_count(&self) -> usize {
      self.active_streams.len()
   }

   fn resolve_current_user_id(cx: &mut Cx<'_, NoSettings>, event: &GatewayEvent) -> Option<String> {
      event
         .current_user_id
         .as_deref()
         .map(str::trim)
         .filter(|id| !id.is_empty())
         .map(str::to_owned)
         .or_else(|| {
            cx.gateway()
               .current_user_id()
               .ok()
               .flatten()
               .map(|id| id.trim().to_owned())
               .filter(|id| !id.is_empty())
         })
   }

   fn clear_streams(&mut self, cx: &mut Cx<'_, NoSettings>) {
      self.active_streams.clear();
      self.stream_order.clear();
      if self.streamer_mode_active {
         self.streamer_mode_active = false;
         let _ = cx.voice().request_streamer_mode(false);
      }
   }

   fn handle_stream_create(&mut self, cx: &mut Cx<'_, NoSettings>, stream_key: &str) {
      if stream_key.trim().is_empty() {
         return;
      }
      let was_empty = self.active_streams.is_empty();
      if !self.active_streams.contains(stream_key) {
         while self.active_streams.len() >= MAX_STREAM_ENTRIES {
            let Some(oldest) = self.stream_order.pop_front() else {
               break;
            };
            self.active_streams.remove(&oldest);
         }
         let owned = stream_key.to_owned();
         self.stream_order.push_back(owned.clone());
         self.active_streams.insert(owned);
      }
      if was_empty {
         self.streamer_mode_active = true;
         let _ = cx.voice().request_streamer_mode(true);
      }
   }

   fn handle_stream_delete(&mut self, cx: &mut Cx<'_, NoSettings>, stream_key: &str) {
      if !self.active_streams.remove(stream_key) {
         return;
      }
      if let Some(pos) = self.stream_order.iter().position(|k| k == stream_key) {
         self.stream_order.remove(pos);
      }
      if self.active_streams.is_empty() && self.streamer_mode_active {
         self.streamer_mode_active = false;
         let _ = cx.voice().request_streamer_mode(false);
      }
   }
}

impl Plugin for StreamerModeOnStream {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      StreamerModeOnStream::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.active_streams.clear();
      self.stream_order.clear();
      self.streamer_mode_active = false;
      Ok(())
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      self.clear_streams(cx);
      self.enabled = false;
   }

   fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      if event.name == "READY" {
         self.clear_streams(cx);
         return;
      }
      if !matches!(event.name.as_str(), "STREAM_CREATE" | "STREAM_DELETE") {
         return;
      }
      let Some(self_id) = Self::resolve_current_user_id(cx, event) else {
         return;
      };
      let Ok(data) = serde_json::from_str::<StreamEventPayload>(&event.payload_json) else {
         return;
      };
      let Some(key) = data.stream_key.as_deref() else {
         return;
      };
      if !key.ends_with(&format!(":{self_id}")) {
         return;
      }
      if event.name == "STREAM_CREATE" {
         self.handle_stream_create(cx, key);
      } else {
         self.handle_stream_delete(cx, key);
      }
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::{
      Grant,
      testing::{
         MockHost,
         TestHarness,
      },
   };
   use serde_json::json;

   use super::*;

   fn stream_event(name: &str, stream_key: &str, current_user_id: Option<&str>) -> GatewayEvent {
      GatewayEvent {
         name:            name.to_owned(),
         payload_json:    json!({ "stream_key": stream_key }).to_string(),
         current_user_id: current_user_id.map(str::to_owned),
      }
   }

   #[test]
   fn manifest_matches_native_spec() {
      let manifest = StreamerModeOnStream::manifest();
      assert_eq!(manifest.id, "streamerModeOnStream");
      assert_eq!(manifest.name, "StreamerModeOnStream");
      assert!(!manifest.default_enabled);
      assert_eq!(manifest.tags, vec!["Privacy", "Utility"]);
      assert_eq!(manifest.needs, vec![Grant::Gateway, Grant::StreamerMode]);
      assert!(manifest.settings.is_empty());
   }

   #[test]
   fn tracks_own_stream_transitions_and_ignores_others() {
      let mut harness = TestHarness::<StreamerModeOnStream>::new();
      harness.enable().expect("enable");

      harness.dispatch_gateway(&stream_event("STREAM_CREATE", "g:c:other", Some("me")));
      assert_eq!(harness.host().streamer_mode_requests, Vec::<bool>::new());
      assert!(!harness.plugin().is_streamer_mode_active());

      // Suffix mismatch (`:me` vs `:same`) must not match.
      harness.dispatch_gateway(&stream_event("STREAM_CREATE", "g:c:same", Some("me")));
      assert_eq!(harness.host().streamer_mode_requests, Vec::<bool>::new());

      // First own stream enables streamer mode; second own stream does not
      // duplicate request.
      harness.dispatch_gateway(&stream_event("STREAM_CREATE", "g:c1:me", Some("me")));
      harness.dispatch_gateway(&stream_event("STREAM_CREATE", "g:c2:me", Some("me")));
      assert_eq!(harness.host().streamer_mode_requests, vec![true]);
      assert!(harness.plugin().is_streamer_mode_active());
      assert_eq!(harness.plugin().active_stream_count(), 2);

      // Ending one stream keeps streamer mode on until the last own stream
      // stops.
      harness.dispatch_gateway(&stream_event("STREAM_DELETE", "g:c1:me", Some("me")));
      assert_eq!(harness.host().streamer_mode_requests, vec![true]);
      assert!(harness.plugin().is_streamer_mode_active());

      // Deleting an unknown stream is a no-op.
      harness.dispatch_gateway(&stream_event("STREAM_DELETE", "g:missing:me", Some("me")));
      assert_eq!(harness.host().streamer_mode_requests, vec![true]);

      harness.dispatch_gateway(&stream_event("STREAM_DELETE", "g:c2:me", Some("me")));
      assert_eq!(harness.host().streamer_mode_requests, vec![true, false]);
      assert!(!harness.plugin().is_streamer_mode_active());
   }

   #[test]
   fn falls_back_to_gateway_user_id_and_resets_on_ready_and_disable() {
      let mut host = MockHost::for_plugin::<StreamerModeOnStream>();
      host.current_user_id = Some("42".to_owned());
      let mut harness = TestHarness::<StreamerModeOnStream>::with_host(host);
      harness.enable().expect("enable");

      harness.dispatch_gateway(&stream_event("STREAM_CREATE", "guild:vc:42", None));
      assert_eq!(harness.host().streamer_mode_requests, vec![true]);

      // READY clears stale streams and requests restore.
      harness.dispatch_gateway(&GatewayEvent {
         name:            "READY".to_owned(),
         payload_json:    "{}".to_owned(),
         current_user_id: None,
      });
      assert_eq!(harness.host().streamer_mode_requests, vec![true, false]);
      assert_eq!(harness.plugin().active_stream_count(), 0);

      // Starting again and disabling restores streamer mode once.
      harness.dispatch_gateway(&stream_event("STREAM_CREATE", "guild:vc:42", None));
      harness.disable();
      assert_eq!(harness.host().streamer_mode_requests, vec![
         true, false, true, false
      ]);

      // Disabling when inactive does not send an extra restore request.
      harness.disable();
      assert_eq!(harness.host().streamer_mode_requests.len(), 4);
   }

   #[test]
   fn ignores_events_when_disabled_or_malformed() {
      let mut harness = TestHarness::<StreamerModeOnStream>::new();
      harness.dispatch_gateway(&stream_event("STREAM_CREATE", "g:c:42", Some("42")));
      assert!(harness.host().streamer_mode_requests.is_empty());

      harness.enable().expect("enable");
      harness.dispatch_gateway(&GatewayEvent {
         name:            "STREAM_CREATE".to_owned(),
         payload_json:    "{not-json".to_owned(),
         current_user_id: Some("42".to_owned()),
      });
      harness.dispatch_gateway(&stream_event("STREAM_CREATE", "g:c:42", None));
      assert!(harness.host().streamer_mode_requests.is_empty());
   }

   #[test]
   fn bounds_tracked_streams_to_max_capacity() {
      let mut harness = TestHarness::<StreamerModeOnStream>::new();
      harness.enable().expect("enable");
      for idx in 0..(MAX_STREAM_ENTRIES + 50) {
         harness.dispatch_gateway(&stream_event(
            "STREAM_CREATE",
            &format!("g:{idx}:me"),
            Some("me"),
         ));
      }
      assert_eq!(harness.plugin().active_stream_count(), MAX_STREAM_ENTRIES);
      assert_eq!(harness.host().streamer_mode_requests, vec![true]);
   }
}
