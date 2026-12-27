//! `streamClips` ABI v2 WASM Component plugin for Phencord.
//!
//! Phencord itself records, see `plugin_bus/stream_clips` of the host. The
//! plugin tells it how much to keep and which shortcut saves.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
};
use serde::Serialize;

/// Where Phencord looks for what to record.
const STATE_PANEL: &str = "streamClipsState";
const DEFAULT_SECONDS: u32 = 120;

#[derive(Clone, Debug, Settings)]
pub struct StreamClipsSettings {
   #[setting(
        key = "length",
        label = "Clip length",
        description = "How much of a stream is kept and can be saved. Each minute needs about 60 MB of memory for each stream",
        default = "120",
        options = [
            ("30 seconds", "30"),
            ("1 minute", "60"),
            ("2 minutes", "120"),
            ("5 minutes", "300")
        ]
    )]
   pub length:   String,
   #[setting(
        key = "shortcut",
        label = "Shortcut",
        description = "Saves the clip, in other programs too. Only taken while you watch a stream",
        default = "0",
        options = [
            ("Alt+C", "0"),
            ("Alt+S", "1"),
            ("Ctrl+Shift+S", "2"),
            ("F8", "3"),
            ("F9", "4"),
            ("Alt+F10", "5")
        ]
    )]
   pub shortcut: String,
}

#[phencord_sdk::plugin_v2(
    id = "streamClips",
    name = "StreamClips",
    description = "Keeps the last minutes of every screen share you watch. Alt+C saves them as a clip, only the stream and without sound.",
    authors = ["104316stu"],
    tags = ["Voice", "Media"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [SettingsPanelSnapshot],
    gateway_events = [],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct StreamClips {}

type Ctx<'a> = CxV2<'a, StreamClipsSettings>;

#[derive(Debug, PartialEq, Eq, Serialize)]
struct State {
   seconds:  u32,
   shortcut: u32,
}

fn state(length: &str, shortcut: &str) -> State {
   State {
      seconds:  length.parse().unwrap_or(DEFAULT_SECONDS),
      shortcut: shortcut.parse().unwrap_or_default(),
   }
}

fn publish(cx: &mut Ctx<'_>) {
   let state = state(&cx.settings().length, &cx.settings().shortcut);
   if let Ok(json) = serde_json::to_string(&state) {
      let _ = cx.ui_tap().publish_panel_snapshot(STATE_PANEL, &json);
   }
}

impl Plugin for StreamClips {
   type Settings = StreamClipsSettings;

   fn manifest() -> PluginManifest {
      StreamClips::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for StreamClips {
   fn manifest_v2() -> PluginManifestV2 {
      StreamClips::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut Ctx<'_>) -> Result<(), PluginError> {
      publish(cx);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut Ctx<'_>) {
      let _ = cx.ui_tap().clear_panel_snapshot(STATE_PANEL);
   }

   fn on_setting_changed_v2(&mut self, cx: &mut Ctx<'_>, _key: &str, _value: &SettingValue) {
      publish(cx);
   }
}

#[cfg(test)] mod tests;
