//! The window with details and settings of a discovered WASM plugin.

use phencord_common::PhencordConfig;
use phencord_sdk::types::Grant;
use phencord_wasm_host::{
   DiscoveredPlugin,
   PluginHealth,
   PluginSource,
};

use super::{
   actions::Action,
   builder::Builder,
   modal_plugin::{
      NEEDS_RESTART,
      authors,
      is_favorite_id,
   },
   modal_plugin_settings::{
      SettingControl,
      plugin_settings_section,
   },
   modal_window::Head,
   raw_div::RawDiv,
   style::{
      BtnSize,
      BtnVariant,
   },
};
use crate::wasm_bridge::{
   is_shadow_forbidden,
   truncate_reason,
};

/// Human-readable English label for a declared WASM capability grant.
pub(super) const fn grant_label(grant: Grant) -> &'static str {
   match grant {
      Grant::Gateway => "Gateway Events",
      Grant::OutgoingMessage => "Outgoing Messages",
      Grant::EditMessage => "Edit Messages",
      Grant::IncomingMessage => "Incoming Messages",
      Grant::DynamicTheme => "Dynamic Themes & CSS",
      Grant::Notifications => "Notifications",
      Grant::LocalStore => "Local Storage",
      Grant::Sound => "Sound & Ringtones",
      Grant::VoiceVolume => "Voice Volume",
      Grant::VoiceCallIdle => "Call Idle Policy",
      Grant::VoiceJoin => "Voice Channel Join",
      Grant::StreamerMode => "Streamer Mode",
      Grant::Narrator => "Voice Narrator (TTS)",
      Grant::UiSurface => "UI Descriptors",
      Grant::Time => "Periodic Timers",
   }
}

fn reset_notice_card(
   b: &Builder,
   plugin_id: &str,
   title: &str,
   body: &str,
   is_error: bool,
) -> RawDiv {
   let [bg, border] = if is_error {
      b.error_colors()
   } else {
      [b.pal.warn_bg, b.pal.warn_border]
   };
   let mut card = b.card(8.0, 14.0, 16.0, bg, border);
   card = b.push_div(card, b.card_title(title));
   card = b.push_div(card, b.body_text(body));
   let mut row = b.h_row(8.0, true, false);
   row = b.push_button(
      row,
      b.button(
         &format!("pc-wp-reset-{plugin_id}"),
         "Reset Plugin",
         if is_error {
            BtnVariant::CriticalPrimary
         } else {
            BtnVariant::Secondary
         },
         BtnSize::Sm,
         Action::ResetWasmPlugin(plugin_id.to_owned()),
      ),
   );
   b.push_div(card, row)
}

/// The window of a discovered WASM plugin, from snapshot data only (zero
/// Wasmtime init, zero `BRIDGE` lock).
pub(super) fn build_wasm_plugin_popup_card(
   b: &Builder,
   cfg: &PhencordConfig,
   plugin: &DiscoveredPlugin,
) -> RawDiv {
   let m = &plugin.manifest;
   let folder = b.sym.icons.as_ref().map(|i| i.folder);
   let head = Head {
      title: &m.name,
      note:  &m.description,
      icons: b.window_icons(&m.id, is_favorite_id(cfg, &m.id), [(
         "dir",
         folder,
         "📁",
         "Open Plugins Folder",
         Action::OpenPluginsDir,
      )]),
      pills: b
         .wasm_source_pill(plugin.source)
         .into_iter()
         .chain(m.tags.iter().map(|tag| b.tag_pill(tag)))
         .collect(),
   };
   let mut sections = Vec::new();
   match &plugin.health {
      PluginHealth::Tripped { reason } => {
         let bounded = truncate_reason(reason);
         let msg =
            format!("Repeated crashes or timeouts tripped this plugin's safety breaker. {bounded}");
         sections.push(reset_notice_card(
            b,
            &m.id,
            "Plugin Stopped (Circuit Breaker Tripped)",
            &msg,
            true,
         ));
      },
      PluginHealth::NeedsRestart => {
         sections.push(reset_notice_card(
            b,
            &m.id,
            "Restarting After Trap",
            "This plugin trapped recently and will automatically retry on the next event (safety breaker trips at 3 traps in 60s).",
            false,
         ));
      },
      PluginHealth::Disabled | PluginHealth::Active => {},
   }
   sections.extend(b.plugin_modal_notice(&m.id));
   if plugin.source == PluginSource::UserOverride
      || (crate::plugins::find_spec(&m.id).is_some() && !is_shadow_forbidden(&m.id))
   {
      sections.push(b.warning_card(
         Some("Overrides Built-in Plugin"),
         "Remove this .wasm file to restore the built-in plugin.",
      ));
   }
   if m.requires_restart {
      sections.push(b.note(NEEDS_RESTART));
   }
   let controls: Vec<SettingControl<'_>> = m.settings.iter().map(SettingControl::from).collect();
   sections.push(plugin_settings_section(b, cfg, &m.id, &controls));
   sections.push(b.page_section("About", "", about(b, plugin)));
   b.window(&format!("pc-wp-scroll-{}", m.id), head, sections)
}

fn about(b: &Builder, plugin: &DiscoveredPlugin) -> RawDiv {
   let m = &plugin.manifest;
   let made_by = if m.authors.is_empty() {
      "Unknown author".to_owned()
   } else {
      authors(&m.authors)
   };
   let version = match plugin.source {
      PluginSource::Builtin => format!("{}, came with Phencord", m.version),
      PluginSource::User | PluginSource::UserOverride => m.version.clone(),
   };
   let blocked = (plugin.permission_denials > 0).then(|| plugin.permission_denials.to_string());
   let facts = [
      ("Made by", Some(made_by)),
      ("Version", Some(version)),
      ("File", plugin.file_name.clone()),
      ("Blocked", blocked),
   ];
   let list = b.facts(
      facts
         .into_iter()
         .filter_map(|(label, value)| Some((label, value?))),
   );
   let permissions = if m.needs.is_empty() {
      b.body_text("This plugin requests no special permissions.")
   } else {
      b.pill_row(m.needs.iter().map(|&grant| grant_label(grant)))
   };
   b.push_div(list, b.fact("Permissions", permissions))
}
