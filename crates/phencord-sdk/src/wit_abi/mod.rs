//! Quarantined `wasm32` Component Model bindings and export bridge via
//! `wit-bindgen`.

#![deny(unsafe_code)]

pub mod bindings;
mod bridge;
mod convert;

pub use bindings::{
   __export_phencord_plugin,
   GatewayEvent,
   Guest,
   PluginManifest,
   SettingValue,
   UiActionEvent,
   Verdict,
   VoiceDecision,
   VoiceEvent,
};
pub use bridge::{
   WasmHostApi,
   bridge_disable,
   bridge_enable,
   bridge_manifest,
   bridge_on_edit_message,
   bridge_on_gateway_event,
   bridge_on_incoming_message,
   bridge_on_outgoing_message,
   bridge_on_setting_changed,
   bridge_on_tick,
   bridge_on_ui_action,
   bridge_on_voice_event,
};
