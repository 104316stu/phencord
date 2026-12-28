//! Honest per-plugin availability evaluation combining
//! `plugins/availability` rules with full WASM v2 grant and Wave 3/4 policy
//! hook checks.

#![forbid(unsafe_code)]

use phencord_sigscan::ScanReport;
use phencord_wasm_host::GrantSet;
use serde::{
   Deserialize,
   Serialize,
};

use super::{
   catalog::BuiltInPlugin,
   eval_grants::{
      eval_generic_v2_grants,
      eval_ui_and_fallback_rules,
   },
   eval_rules::eval_wave_and_hook_rules,
};
use crate::{
   actions::{
      has_account_windows_sigs,
      has_composer_insert_sigs,
      has_profile_sigs,
   },
   plugins::{
      api::HookCaps,
      availability::{
         ScanAvailability,
         TargetArch,
         TargetOs,
         TargetPlatform,
         support_entry,
         support_entry_by_id,
      },
      registry::FAKENITRO_SPEC,
      support::PluginSupport,
   },
   wasm_bridge::grants_to_hook_caps,
};

/// Evaluated support status for one plugin on one Discord binary/platform.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum PluginStatus {
   Works,
   Partly { reason: String },
   Broken { missing: String },
}

/// Additional `ScanReport` fields used by Wave 3/4 WASM plugins beyond the
/// core [`ScanAvailability`] snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExtraScan {
   pub(crate) gpui_ok:             bool,
   pub(crate) ui_tap_alloc:        bool,
   pub(crate) telemetry_any:       bool,
   pub(crate) always_animate:      bool,
   pub(crate) suspicious_download: bool,
   pub(crate) better_folders:      bool,
   pub(crate) emoji_sort:          bool,
   pub(crate) emoji_frecency:      bool,
   pub(crate) image_zoom:          bool,
   pub(crate) muted_servers_badge: bool,
   pub(crate) profile_theme:       bool,
   pub(crate) forum_defaults:      bool,
   pub(crate) spoiler_reveal:      bool,
   pub(crate) syntax_highlight:    bool,
   pub(crate) mod_view_perm:       bool,
   pub(crate) sort_friend_reqs:    bool,
   pub(crate) avatar_zoom:         bool,
   pub(crate) voice_messages:      bool,
   pub(crate) open_user_profile:   bool,
   pub(crate) upload_file_nav:     bool,
   pub(crate) chat_pane_edit_ops:  bool,
}

impl ExtraScan {
   pub(crate) fn from_report(report: &ScanReport) -> Self {
      let mut out = Self {
         gpui_ok: report.gpui.is_ok(),
         ..Self::default()
      };
      if let Ok(gpui) = &report.gpui {
         if let Some(ut) = &gpui.ui_tap {
            out.ui_tap_alloc = ut.alloc_rva != 0 && ut.dealloc_rva != 0;
         }
      }
      if let Ok(ph) = &report.plugin_hooks {
         let tel = &ph.telemetry;
         out.telemetry_any = tel.science.is_some() || tel.beaker.is_some() || tel.metrics.is_some();
         let w3 = &ph.wave3;
         out.always_animate = w3.animate_gifs_rva.is_some()
            && w3.animate_emojis_rva.is_some()
            && w3.animate_stickers_rva.is_some();
         out.suspicious_download = w3.suspicious_download_rva.is_some();
         out.better_folders =
            w3.folder_toggle_rva.is_some() && w3.folder_collapse_all_rva.is_some();
         out.emoji_sort = w3.emoji_sort_truncate_rva.is_some() && w3.emoji_drop_slice_rva.is_some();
         out.emoji_frecency = w3.emoji_sort_truncate_rva.is_some()
            && w3.emoji_frecency_lookup_rva.is_some()
            && w3.state_frecency_off.is_some()
            && w3.state_favorite_emojis_off.is_some();
         out.image_zoom = w3.max_zoom_formula_rva.is_some()
            && w3.zoom_wheel_step_rva.is_some()
            && w3.zoom_out_step_rva.is_some();
         out.muted_servers_badge =
            w3.guild_activity_badge_rva.is_some() && w3.guild_muted_badge_rva.is_some();
         out.profile_theme = w3.profile_theme_render_rva.is_some();
         out.forum_defaults =
            w3.forum_default_sort_rva.is_some() && w3.forum_default_layout_rva.is_some();
         out.spoiler_reveal = w3.spoiler_inline_revealed_rva.is_some()
            && w3.spoiler_app_revealed_rva.is_some()
            && w3.spoiler_state_revealed_rva.is_some();
         out.syntax_highlight = w3.syntax_highlight_dispatch_rva.is_some();
         out.mod_view_perm = w3.mod_view_perm_gate_rva.is_some();
         out.sort_friend_reqs = w3.friend_requests_sort_rva.is_some();
         out.avatar_zoom = w3.avatar_zoom_slider_rva.is_some() && w3.avatar_zoom_set_rva.is_some();
         out.voice_messages =
            w3.voice_msg_recording_gate_rva.is_some() && w3.voice_msg_recording_exp_rva.is_some();
         let actions = report.actions.as_ref().ok();
         out.open_user_profile = w3.open_user_profile_rva.is_some()
            && w3.open_user_profile_drop_rva.is_some()
            && actions.is_some_and(has_profile_sigs);
         out.upload_file_nav = w3.window_dispatch_action_rva.is_some()
            && w3.nav_upload_file_typeid_rva.is_some()
            && w3.nav_upload_file_handler_rva.is_some()
            && actions.is_some_and(has_account_windows_sigs);
         out.chat_pane_edit_ops = w3.chat_pane_view_typeid_rva.is_some()
            && w3.chat_pane_ops_typeid_rva.is_some()
            && w3.chat_pane_ops_get_rva.is_some()
            && w3.chat_pane_reply_rva.is_some()
            && w3.chat_pane_edit_rva.is_some()
            && actions.is_some_and(has_composer_insert_sigs);
      }
      out
   }
}

pub(super) fn push_unique(out: &mut Vec<String>, item: impl Into<String>) {
   let val = item.into();
   if !out.contains(&val) {
      out.push(val);
   }
}

pub(super) const fn actions_supported(platform: TargetPlatform) -> bool {
   platform.has_desktop_os_hooks()
      && platform.has_actions_layout()
      && (!matches!(platform.os, TargetOs::MacOs) || crate::actions::ACTIONS_ENABLED_ON_MACOS)
}

pub(super) const fn wave3_verified_arch(platform: TargetPlatform) -> bool {
   matches!(
      (platform.os, platform.arch),
      (TargetOs::MacOs, TargetArch::Arm64) | (TargetOs::Windows, TargetArch::X64)
   )
}

fn derived_caps_for_base_rules(plugin: &BuiltInPlugin) -> HookCaps {
   let mut grants = GrantSet::from_grants(&plugin.needs);
   grants |= GrantSet::from_grants_v2(&plugin.needs_v2);
   let mut caps = grants_to_hook_caps(grants);

   caps = match plugin.id.as_str() {
      "alwaysExpandRoles" => caps.union(HookCaps::EXPAND_ROLES),
      "loadingQuotes" => caps.union(HookCaps::LOADING_QUOTES),
      "noMosaic" => caps.union(HookCaps::NO_MOSAIC),
      "noTypingAnimation" => caps.union(HookCaps::TYPING_ANIMATION),
      _ => caps,
   };

   if matches!(
      plugin.id.as_str(),
      "musicRichPresence"
         | "decor"
         | "reviewDB"
         | "editUsers"
         | "showHiddenThings"
         | "permissionsViewer"
         | "directFileDownload.desktop"
         | "noProfileThemes"
   ) {
      caps = HookCaps(caps.0 & !HookCaps::GATEWAY.0);
   }
   if matches!(
      plugin.id.as_str(),
      "fixImagesQuality" | "imageLink" | "showHiddenThings" | "directFileDownload.desktop"
   ) {
      caps = HookCaps(caps.0 & !HookCaps::INCOMING_MESSAGE.0);
   }
   if matches!(
      plugin.id.as_str(),
      "decor" | "reviewDB" | "showConnections" | "directFileDownload.desktop"
   ) {
      caps = HookCaps(caps.0 & !HookCaps::OPEN_URL.0);
   }
   if plugin.id == "noTrack" {
      caps = HookCaps(caps.0 & !HookCaps::OUTGOING_MESSAGE.0);
   }
   caps
}

/// Evaluates one built-in plugin on `(platform, scan, extra)` using the real
/// `plugins/availability` rules plus WASM v2 grant and Wave 3/4 policy checks.
pub(crate) fn evaluate_plugin(
   plugin: &BuiltInPlugin,
   platform: TargetPlatform,
   scan: &ScanAvailability,
   extra: &ExtraScan,
) -> PluginStatus {
   let base = if plugin.is_native {
      support_entry(&FAKENITRO_SPEC, platform, Some(scan))
   } else {
      let caps = derived_caps_for_base_rules(plugin);
      support_entry_by_id(&plugin.id, caps, platform, Some(scan))
   };

   if let PluginSupport::UnavailableOnPlatform { missing, .. } = base.support {
      return PluginStatus::Broken {
         missing: missing.to_string(),
      };
   }

   let mut missing = Vec::new();
   let mut notes = Vec::new();
   if let Some(partial) = base.partial {
      push_unique(&mut notes, partial.body.as_ref());
   }

   if !plugin.is_native {
      let handled =
         eval_wave_and_hook_rules(plugin, platform, scan, extra, &mut missing, &mut notes)
            || eval_ui_and_fallback_rules(plugin, platform, scan, &mut missing, &mut notes);
      let mut not_found = Vec::new();
      eval_generic_v2_grants(plugin, platform, scan, &mut not_found);
      if !handled {
         missing.append(&mut not_found);
      } else if missing.is_empty() && notes.is_empty() && !not_found.is_empty() {
         notes.push(format!(
            "It also uses {}, not found here.",
            not_found.join(", ")
         ));
      }
   }

   if !missing.is_empty() {
      PluginStatus::Broken {
         missing: missing.join(", "),
      }
   } else if !notes.is_empty() {
      PluginStatus::Partly {
         reason: notes.join(" "),
      }
   } else {
      PluginStatus::Works
   }
}
