//! Vencord 1-to-1 plugin details and settings modal for discovered WASM
//! Component plugins.

use phencord_common::PhencordConfig;
use phencord_sdk::types::Grant;
use phencord_wasm_host::{
   DiscoveredPlugin,
   PluginHealth,
};

use super::{
   actions::Action,
   builder::Builder,
   modal_plugin_settings::{
      SettingControl,
      append_plugin_settings_section,
   },
   raw_div::RawDiv,
   style::{
      BtnSize,
      BtnVariant,
      FG_FAV_ACTIVE,
      FG_FAV_INACTIVE,
      FG_ICON_MUTED,
      FG_MODAL_PILL,
      NOTICE_BG,
      NOTICE_BORDER,
      OVERFLOW_HIDDEN,
      POSITION_RELATIVE,
      TAB_ACTIVE_LINE,
      gpui_frac,
      gpui_px,
   },
};
use crate::{
   plugins::canonical_plugin_id,
   wasm_bridge::{
      is_shadow_forbidden,
      truncate_reason,
   },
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

fn wasm_modal_header_actions(b: &Builder, plugin_id: &str, is_favorite: bool) -> RawDiv {
   let ic = b.sym.icons.as_ref();
   let mut outer = b.style_div(b.h_row_auto(12.0, false), |s| {
      s.flex_shrink(0.0);
   });
   let mut pills = b.h_row_auto(4.0, false);
   pills = b.push_div(
      pills,
      b.circle_icon_pill(
         &format!("pc-wp-fav-{plugin_id}"),
         ic.map(|i| if is_favorite { i.star } else { i.star_outline }),
         if is_favorite { "★" } else { "☆" },
         if is_favorite {
            "Unfavorite plugin"
         } else {
            "Favorite plugin - pins it to the top of the plugin list"
         },
         is_favorite,
         if is_favorite {
            FG_FAV_ACTIVE
         } else {
            FG_FAV_INACTIVE
         },
         Action::ToggleFavoritePlugin(plugin_id.to_owned()),
      ),
   );
   pills = b.push_div(
      pills,
      b.circle_icon_pill(
         &format!("pc-wp-dir-{plugin_id}"),
         ic.map(|i| i.folder),
         "📁",
         "Open Plugins Folder",
         false,
         FG_MODAL_PILL,
         Action::OpenPluginsDir,
      ),
   );
   outer = b.push_div(outer, pills);
   outer = b.push_button(
      outer,
      b.icon_button_styled(
         &format!("pc-wp-close-{plugin_id}"),
         ic.map(|i| i.close_large),
         "✕",
         "Close",
         32.0,
         None,
         Some(FG_ICON_MUTED),
         Action::ClosePluginModal,
      ),
   );
   outer
}

fn reset_notice_card(
   b: &Builder,
   plugin_id: &str,
   title: &str,
   body: &str,
   is_error: bool,
) -> RawDiv {
   let (bg, border) = if is_error {
      ([0.992, 0.55, 0.48, 0.14], [0.992, 0.55, 0.52, 0.45])
   } else {
      (b.pal.warn_bg, b.pal.warn_border)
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

/// Builds the floating Vencord 1-to-1 `PluginModal` for a discovered WASM
/// plugin using snapshot data only (zero Wasmtime init, zero `BRIDGE` lock).
pub(super) fn build_wasm_plugin_popup_card(
   b: &Builder,
   cfg: &PhencordConfig,
   plugin: &DiscoveredPlugin,
) -> RawDiv {
   let m = &plugin.manifest;
   let cid = canonical_plugin_id(&m.id);
   let is_fav = cfg
      .favorite_plugins
      .iter()
      .any(|id| canonical_plugin_id(id) == cid);

   let mut modal = b.flex_col(b.flex(b.raw_div()));
   modal = b.style_div(modal, |s| {
      s.position(POSITION_RELATIVE);
      s.size(gpui_px(680.0), gpui_frac(0.86));
      s.max_size(gpui_frac(0.92), gpui_px(840.0));
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.corner_radii(12.0, 12.0, 12.0, 12.0);
      s.bg(b.pal.modal_bg);
      s.border_color(b.pal.modal_border);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
   });
   modal = b.occlude(modal);

   // Sticky header matching native PluginModal geometry.
   let mut header = b.v_stack(8.0);
   header = b.style_div(header, |s| {
      s.flex_shrink(0.0);
      s.padding(20.0, 24.0, 16.0, 24.0);
      s.border_widths(0.0, 0.0, 1.0, 0.0);
      s.border_color(b.pal.divider);
   });
   let mut hdr = b.h_row(12.0, true, false);
   hdr = b.push_div(
      hdr,
      b.text_line(&m.name, 20.0, Some(700.0), b.pal.text_strong),
   );
   hdr = b.push_div(hdr, wasm_modal_header_actions(b, &m.id, is_fav));
   header = b.push_div(header, hdr);
   header = b.push_div(header, b.body_text(&m.description));

   let mut tags = b.h_row_auto(6.0, true);
   tags = b.style_div(tags, |s| {
      s.margin(4.0, 0.0, 0.0, 0.0);
   });
   tags = b.push_div(
      tags,
      b.status_pill("WASM", NOTICE_BG, NOTICE_BORDER, TAB_ACTIVE_LINE),
   );
   tags = b.push_div(tags, b.wasm_source_pill(plugin.source));
   for tag in &m.tags {
      tags = b.push_div(tags, b.tag_pill(tag));
   }
   header = b.push_div(header, tags);
   modal = b.push_div(modal, header);

   // Scrollable body: breaker/shadow notices, authors, metadata, permissions,
   // settings.
   let mut body = b.scroll_v_stack(&format!("pc-wp-scroll-{}", m.id), 14.0, 18.0, 24.0);

   match &plugin.health {
      PluginHealth::Tripped { reason } => {
         let bounded = truncate_reason(reason);
         let msg =
            format!("Repeated crashes or timeouts tripped this plugin's safety breaker. {bounded}");
         body = b.push_div(
            body,
            reset_notice_card(
               b,
               &m.id,
               "Plugin Stopped (Circuit Breaker Tripped)",
               &msg,
               true,
            ),
         );
      },
      PluginHealth::NeedsRestart => {
         body = b.push_div(
            body,
            reset_notice_card(
               b,
               &m.id,
               "Restarting After Trap",
               "This plugin trapped recently and will automatically retry on the next event (safety breaker trips at 3 traps in 60s).",
               false,
            ),
         );
      },
      PluginHealth::Disabled | PluginHealth::Active => {},
   }

   body = b.push_plugin_modal_notice(body, &m.id);

   if plugin.source == phencord_wasm_host::PluginSource::UserOverride
      || (crate::plugins::find_spec(&m.id).is_some() && !is_shadow_forbidden(&m.id))
   {
      body = b.push_div(
         body,
         b.warning_card(
            Some("Overrides Built-in Plugin"),
            "Remove this .wasm file to restore the built-in plugin.",
         ),
      );
   }

   let author_refs: Vec<&str> = if m.authors.is_empty() {
      vec!["Unknown author"]
   } else {
      m.authors.iter().map(String::as_str).collect()
   };
   body = b.push_div(
      body,
      b.authors_section_for(&format!("pc-wp-{}", m.id), &author_refs),
   );

   let meta_line = match plugin.file_name.as_deref() {
      Some(fname) => format!("Version: v{}  |  File: {fname}", m.version),
      None => format!("Version: v{}", m.version),
   };
   body = b.push_div(body, b.muted_text(&meta_line));

   if m.requires_restart {
      body = b.push_div(
         body,
         b.muted_text("Toggling this plugin requires restarting Discord to apply."),
      );
   }

   body = b.push_div(body, b.section_heading("Permissions"));
   if m.needs.is_empty() {
      body = b.push_div(
         body,
         b.muted_text("This plugin requests no special permissions."),
      );
   } else {
      let mut grants_row = b.h_row_auto(6.0, true);
      for &grant in &m.needs {
         grants_row = b.push_div(grants_row, b.tag_pill(grant_label(grant)));
      }
      body = b.push_div(body, grants_row);
   }
   if plugin.permission_denials > 0 {
      body = b.push_div(
         body,
         b.muted_text(&format!("Blocked: {}", plugin.permission_denials)),
      );
   }

   let controls: Vec<SettingControl<'_>> = m.settings.iter().map(SettingControl::from).collect();
   body = append_plugin_settings_section(b, body, cfg, &m.id, &controls);

   modal = b.push_stateful_div(modal, body);
   modal
}
