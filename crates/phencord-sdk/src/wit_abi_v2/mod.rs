//! Quarantined `wasm32` Component Model v0.2 export bridge backed by
//! `phencord-sdk-abi-v2`.

#![deny(unsafe_code)]

pub use phencord_sdk_abi_v2::bindings_v2;
mod bridge_v2;
mod convert_v1;
mod convert_v2;
mod convert_v2_rest;
mod convert_v2_system;
mod convert_v2_ui;
mod convert_v2_wave3;
mod export_v2;
mod host_api_v2;

pub use bindings_v2::{
   __export_phencord_plugin_v2,
   Guest,
   exports::phencord::plugin0_2_0::{
      guest_async,
      guest_composer,
      guest_keybinds,
      guest_menus,
      guest_timers,
      guest_ui_tap,
      guest_urls,
   },
   phencord::{
      plugin0_1_0::types::{
         GatewayEvent,
         SettingValue,
         UiActionEvent,
         Verdict,
         VoiceDecision,
         VoiceEvent,
      },
      plugin0_2_0::types_v2::PluginManifestV2,
   },
};
pub use bridge_v2::{
   bridge_v2_build_menu_items,
   bridge_v2_disable,
   bridge_v2_enable,
   bridge_v2_evaluate_open_url,
   bridge_v2_manifest,
   bridge_v2_on_attachment_response,
   bridge_v2_on_composer_text,
   bridge_v2_on_edit_message,
   bridge_v2_on_gateway_event,
   bridge_v2_on_http_response,
   bridge_v2_on_incoming_message,
   bridge_v2_on_keybind,
   bridge_v2_on_menu_click,
   bridge_v2_on_outgoing_message,
   bridge_v2_on_picker_send,
   bridge_v2_on_rest_intercept,
   bridge_v2_on_rest_response,
   bridge_v2_on_setting_changed,
   bridge_v2_on_store_response,
   bridge_v2_on_tick,
   bridge_v2_on_timer,
   bridge_v2_on_ui,
   bridge_v2_on_ui_action,
   bridge_v2_on_ui_mouse_action,
   bridge_v2_on_ui_text,
   bridge_v2_on_visible_channel,
   bridge_v2_on_voice_event,
   bridge_v2_rewrite_upload_filename,
};
pub use host_api_v2::WasmHostApiV2;
