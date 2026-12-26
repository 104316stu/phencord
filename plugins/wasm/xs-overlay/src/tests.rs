//! Unit tests for the `xsOverlay` WASM Component v0.2 plugin.

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use phencord_sdk::{
   ABI_VERSION_V2,
   Cx,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LocalOverlayRequest,
   LocalOverlayTransport,
   LogLevel,
   NarratorUtterance,
   Plugin,
   SettingReader,
   SettingValue,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
   Verdict,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   DEFAULT_UDP_PORT,
   DEFAULT_WS_PORT,
   MAX_OVERLAY_WIRE_BYTES,
   MAX_XSOVERLAY_PAYLOAD_BYTES,
   ShownNames,
   XsOverlay,
   XsOverlayEndpoint,
   XsOverlayEventKind,
   XsOverlayInput,
   XsOverlaySettings,
   build_local_overlay_request,
   build_xsoverlay_notification,
   encode_xsoverlay_udp_json,
   notification_command,
};

#[derive(Default)]
pub(crate) struct MockV2Host {
   pub grants:          BTreeSet<Grant>,
   pub grants_v2:       BTreeSet<GrantV2>,
   pub unix_ms:         u64,
   pub current_user_id: Option<String>,
   pub settings:        BTreeMap<String, SettingValue>,
   pub overlays:        Vec<LocalOverlayRequest>,
   pub denials:         Vec<&'static str>,
}

impl MockV2Host {
   pub(crate) fn for_xsoverlay() -> Self {
      let m = XsOverlay::manifest_v2();
      Self {
         grants: m.base.needs.into_iter().collect(),
         grants_v2: m.needs_v2.into_iter().collect(),
         ..Self::default()
      }
   }

   pub(crate) fn set_bool(&mut self, key: &str, v: bool) {
      self.settings.insert(key.to_owned(), SettingValue::Bool(v));
   }

   pub(crate) fn set_str(&mut self, key: &str, v: &str) {
      self
         .settings
         .insert(key.to_owned(), SettingValue::String(v.to_owned()));
   }

   pub(crate) fn set_num(&mut self, key: &str, v: f64) {
      self
         .settings
         .insert(key.to_owned(), SettingValue::Number(v));
   }
}

impl SettingReader for MockV2Host {
   fn get_bool(&self, key: &str) -> Option<bool> {
      match self.settings.get(key) {
         Some(SettingValue::Bool(v)) => Some(*v),
         _ => None,
      }
   }

   fn get_string(&self, key: &str) -> Option<String> {
      match self.settings.get(key) {
         Some(SettingValue::String(v)) => Some(v.clone()),
         _ => None,
      }
   }

   fn get_number(&self, key: &str) -> Option<f64> {
      match self.settings.get(key) {
         Some(SettingValue::Number(v)) => Some(*v),
         _ => None,
      }
   }
}

impl HostApi for MockV2Host {
   fn log(&mut self, _: LogLevel, _: &str) {}
   fn now_ms(&mut self) -> Result<u64, HostError> {
      Ok(self.unix_ms)
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      if !self.grants.contains(&Grant::Time) {
         self.denials.push("time");
         return Err(HostError::PermissionDenied);
      }
      Ok(self.unix_ms)
   }
   fn store_get(&mut self, _: &str) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn store_set(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn store_remove(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      if !self.grants.contains(&Grant::Gateway) {
         self.denials.push("gateway");
         return Err(HostError::PermissionDenied);
      }
      Ok(self.current_user_id.clone())
   }
   fn is_own_account(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn is_foreign_user(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn emit_local_notice(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_call_idle_policy(&mut self, _: bool, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn set_notification_volume_scale(&mut self, _: Option<f32>) -> Result<(), HostError> {
      Ok(())
   }
   fn set_volume_boost(&mut self, _: Option<f64>) -> Result<(), HostError> {
      Ok(())
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      Ok(None)
   }
   fn request_streamer_mode(&mut self, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_speak(&mut self, _: &NarratorUtterance) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn show_toast(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_badge(&mut self, _: &UiBadge) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_badge(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_panel_item(&mut self, _: &UiPanelItem) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_panel_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn register_menu_item(&mut self, _: &UiMenuItem) -> Result<(), HostError> {
      Ok(())
   }
   fn unregister_menu_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_css(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn set_semantic_tokens(&mut self, _: &[ThemeToken]) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      Ok(())
   }
}

impl HostApiV2 for MockV2Host {
   fn send_local_overlay_notification(
      &mut self,
      req: &LocalOverlayRequest,
   ) -> Result<(), HostError> {
      if !self.grants_v2.contains(&GrantV2::LocalNotifier) {
         self.denials.push("local-notifier");
         return Err(HostError::PermissionDenied);
      }
      if req.port < 1_024 || req.payload_json.len() > MAX_XSOVERLAY_PAYLOAD_BYTES {
         return Err(HostError::InvalidArgument);
      }
      self.overlays.push(req.clone());
      Ok(())
   }
}

#[test]
fn manifest_v2_declares_least_privilege_loopback_notifier() {
   let m = XsOverlay::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "xsOverlay");
   assert_eq!(m.base.name, "XSOverlay");
   assert_eq!(m.base.tags, vec!["Notifications"]);
   assert_eq!(m.base.settings.len(), 13);
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::IncomingMessage,
      Grant::Time
   ]);
   assert_eq!(m.needs_v2, vec![GrantV2::LocalNotifier]);
   assert_eq!(m.gateway_events, [
      "READY",
      "GUILD_CREATE",
      "CHANNEL_CREATE",
      "CHANNEL_UPDATE",
      "GUILD_ROLE_CREATE",
      "GUILD_ROLE_UPDATE",
   ]);
   assert!(m.hooks.contains(ImplementedHooks::INCOMING_MESSAGE));
   assert!(!m.hooks.contains(ImplementedHooks::TIMER_CALLBACK));
}

#[test]
fn xsoverlay_builds_udp_and_ws_unwrapped_payloads_honoring_settings() {
   let settings = XsOverlaySettings {
      prefer_udp: true,
      ping_color: "#ff00aa".to_owned(),
      channel_ping_color: "#00ccff".to_owned(),
      sound_path: "warning".to_owned(),
      timeout: 4.0,
      length_based_timeout: true,
      opacity: 0.8,
      volume: 0.5,
      ..XsOverlaySettings::default()
   };

   let bot_input = XsOverlayInput {
      kind:        XsOverlayEventKind::ServerMessage,
      title:       "Bot".to_owned(),
      content:     "hello".to_owned(),
      names:       ShownNames::default(),
      is_bot:      true,
      icon_base64: None,
   };
   assert!(build_xsoverlay_notification(&bot_input, &settings).is_none());

   let input = XsOverlayInput {
      kind:        XsOverlayEventKind::ServerMessage,
      title:       "Alice (#general)".to_owned(),
      content:     "Hey <@123456> check <#789012> and @here".to_owned(),
      names:       ShownNames::default(),
      is_bot:      false,
      icon_base64: Some("iVBORw0KGgo=".to_owned()),
   };
   let (endpoint, payload) =
      build_xsoverlay_notification(&input, &settings).expect("notification should be built");
   assert_eq!(endpoint, XsOverlayEndpoint::Udp {
      host: "127.0.0.1",
      port: DEFAULT_UDP_PORT,
   });
   assert_eq!(payload.message_type, 1);
   assert_eq!(payload.audio_path, "warning");
   assert_eq!(payload.source_app, "Phencord");
   assert!(payload.use_base64_icon);
   assert_eq!(payload.icon, "iVBORw0KGgo=");
   assert!((payload.opacity - 0.8).abs() < 1.0e-5);
   assert!((payload.volume - 0.5).abs() < 1.0e-5);
   assert!(payload.timeout > 4.0);
   assert!(
      payload
         .content
         .contains("<color=#ff00aa>@unknown-user</color>")
   );
   assert!(payload.content.contains("<color=#00ccff>#unknown</color>"));
   assert!(payload.content.contains("<color=#ff00aa>@here</color>"));

   let tmp_inject = XsOverlayInput {
      kind:        XsOverlayEventKind::DirectMessage,
      title:       "<b>Mallory</b>".to_owned(),
      content:     "<size=999>boom</size>".to_owned(),
      names:       ShownNames::default(),
      is_bot:      false,
      icon_base64: None,
   };
   let (_, tmp_payload) =
      build_xsoverlay_notification(&tmp_inject, &settings).expect("escaped notification");
   assert_eq!(tmp_payload.title, "&lt;b&gt;Mallory&lt;/b&gt;");
   assert_eq!(tmp_payload.content, "&lt;size=999&gt;boom&lt;/size&gt;");

   let wire = encode_xsoverlay_udp_json(&payload).expect("valid JSON");
   let parsed: Value = serde_json::from_str(&wire).expect("parseable JSON");
   assert_eq!(parsed["messageType"], json!(1));
   assert_eq!(parsed["sourceApp"], json!("Phencord"));
   assert_eq!(parsed["useBase64Icon"], json!(true));

   let udp_req = build_local_overlay_request(&endpoint, &payload).expect("udp req");
   assert_eq!(udp_req.transport, LocalOverlayTransport::UdpLoopback);
   assert_eq!(udp_req.port, DEFAULT_UDP_PORT);
   assert!(udp_req.payload_json.len() <= MAX_XSOVERLAY_PAYLOAD_BYTES);

   // WebSocket mode emits the unwrapped inner notification JSON (host wraps
   // once in SendNotification).
   let ws_settings = XsOverlaySettings {
      prefer_udp: false,
      web_socket_port: 42_123.0,
      call_notifications: false,
      ..settings
   };
   let call_in = XsOverlayInput {
      kind:        XsOverlayEventKind::Call,
      title:       "Incoming Call".to_owned(),
      content:     "Ringing...".to_owned(),
      names:       ShownNames::default(),
      is_bot:      false,
      icon_base64: None,
   };
   assert!(build_xsoverlay_notification(&call_in, &ws_settings).is_none());

   let dm_in = XsOverlayInput {
      kind:        XsOverlayEventKind::DirectMessage,
      title:       "Bob".to_owned(),
      content:     "hi".to_owned(),
      names:       ShownNames::default(),
      is_bot:      false,
      icon_base64: None,
   };
   let (ws_ep, ws_payload) =
      build_xsoverlay_notification(&dm_in, &ws_settings).expect("DM allowed");
   assert_eq!(ws_ep, XsOverlayEndpoint::WebSocket {
      port: 42_123,
      url:  "ws://127.0.0.1:42123/?client=Phencord".to_owned(),
   });
   let ws_req = build_local_overlay_request(&ws_ep, &ws_payload).expect("ws req");
   assert_eq!(ws_req.transport, LocalOverlayTransport::WsLoopback);
   assert_eq!(ws_req.port, 42_123);
   assert!(ws_req.payload_json.len() <= MAX_XSOVERLAY_PAYLOAD_BYTES);
   let inner: Value = serde_json::from_str(&ws_req.payload_json).expect("inner json");
   assert_eq!(inner["messageType"], 1);
   assert_eq!(inner["sourceApp"], "Phencord");
   assert!(inner.get("command").is_none());
   assert!(inner.get("jsonData").is_none());

   let wrapped: Value =
      serde_json::from_str(&notification_command(&ws_req.payload_json)).expect("envelope json");
   assert_eq!(wrapped["command"], "SendNotification");
   assert_eq!(wrapped["jsonData"], ws_req.payload_json.as_str());
   assert!(wrapped.to_string().len() <= MAX_OVERLAY_WIRE_BYTES);
}

#[test]
fn xsoverlay_validates_hex_alpha_and_sanitizes_non_finite_floats() {
   let settings = XsOverlaySettings {
      prefer_udp: false,
      ping_color: "#112233ZZ".to_owned(),
      channel_ping_color: "#445566aa".to_owned(),
      timeout: f64::NAN,
      length_based_timeout: false,
      opacity: f64::INFINITY,
      volume: f64::NEG_INFINITY,
      web_socket_port: f64::NAN,
      ..XsOverlaySettings::default()
   };
   let input = XsOverlayInput {
      kind:        XsOverlayEventKind::DirectMessage,
      title:       "Alice".to_owned(),
      content:     "ping <@123> <#456>".to_owned(),
      names:       ShownNames::default(),
      is_bot:      false,
      icon_base64: None,
   };
   let (ep, payload) = build_xsoverlay_notification(&input, &settings).expect("payload built");
   assert!(
      payload
         .content
         .contains("<color=#7289da>@unknown-user</color>")
   );
   assert!(payload.content.contains("<color=#445566>#unknown</color>"));
   assert!(payload.timeout.is_finite());
   assert!((payload.timeout - 3.0).abs() < 1.0e-5);
   assert!(payload.opacity.is_finite());
   assert!((payload.opacity - 1.0).abs() < 1.0e-5);
   assert!(payload.volume.is_finite());
   assert!((payload.volume - 0.2).abs() < 1.0e-5);
   assert_eq!(ep, XsOverlayEndpoint::WebSocket {
      port: DEFAULT_WS_PORT,
      url:  format!("ws://127.0.0.1:{DEFAULT_WS_PORT}/?client=Phencord"),
   });

   let mut host = MockV2Host::for_xsoverlay();
   host.unix_ms = 1_700_000_000_000;
   let mut plugin = XsOverlay::default();
   let mut cx = Cx::new(&mut host);
   plugin.enable(&mut cx).unwrap();
   let incoming = json!({
       "channel_id": "dm-1",
       "content": "hi",
       "author": { "username": "Bob", "bot": false }
   })
   .to_string();
   assert_eq!(
      plugin.on_incoming_message(&mut cx, &incoming),
      Verdict::Pass
   );
   assert!(plugin.last_payload().is_some());
   plugin.disable(&mut cx);
   assert!(plugin.last_payload().is_none());
}
