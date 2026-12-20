//! Pure-safe host action handler for `vencordToolbox` UI clicks.
//!
//! Executes strictly after `BRIDGE` is released and only when
//! `dispatch_ui_action_for("vencordToolbox", ev)` succeeded under
//! `Grant::UiSurface` + `ImplementedHooks::UI_ACTION`. Never dereferences
//! cached GPUI pointers outside guarded UI-thread callbacks and runs config /
//! theme hot-reloads off the UI thread.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
   health,
};
use phencord_sdk::types::UiActionEvent;
use phencord_themes::ThemeEngine;

use crate::{
   diagnostics::redact_local_paths,
   gpui::Tab,
   plugins::api::actions::ToastKind,
   settings,
   watcher::ReloadScope,
};

pub(super) const TOOLBOX_PLUGIN_ID: &str = "vencordToolbox";
pub(super) const ACTION_OPEN_TOOLBOX: &str = "open_toolbox";
pub(super) const ACTION_OPEN_PLUGINS: &str = "open_plugins";
pub(super) const ACTION_OPEN_SETTINGS: &str = "open_settings";
pub(super) const ACTION_RELOAD_ASSETS: &str = "reload_assets";

static RELOAD_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

struct ReloadGuard;

impl Drop for ReloadGuard {
   fn drop(&mut self) {
      RELOAD_IN_FLIGHT.store(false, Ordering::Release);
   }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolboxPlan {
   OpenTab {
      tab:           Tab,
      reload_assets: bool,
   },
   ReloadAssets,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StatusSummary {
   enabled_plugins: usize,
   active_theme:    Option<String>,
   safe_mode:       bool,
}

pub(super) fn is_toolbox_plugin(plugin_id: &str) -> bool {
   plugin_id == TOOLBOX_PLUGIN_ID
}

pub(super) fn plan_action(action_id: &str, cfg: &PhencordConfig) -> Option<ToolboxPlan> {
   match action_id {
      ACTION_OPEN_TOOLBOX => {
         let show_plugins = cfg.plugin_setting_bool(TOOLBOX_PLUGIN_ID, "showPluginMenu", true);
         Some(ToolboxPlan::OpenTab {
            tab:           if show_plugins {
               Tab::Plugins
            } else {
               Tab::General
            },
            reload_assets: true,
         })
      },
      ACTION_OPEN_PLUGINS => {
         if !cfg.plugin_setting_bool(TOOLBOX_PLUGIN_ID, "showPluginMenu", true) {
            return None;
         }
         Some(ToolboxPlan::OpenTab {
            tab:           Tab::Plugins,
            reload_assets: false,
         })
      },
      ACTION_OPEN_SETTINGS => {
         Some(ToolboxPlan::OpenTab {
            tab:           Tab::General,
            reload_assets: false,
         })
      },
      ACTION_RELOAD_ASSETS => Some(ToolboxPlan::ReloadAssets),
      _ => None,
   }
}

fn sanitize_theme_name(raw: &str) -> String {
   if raw.contains('/') || raw.contains('\\') {
      let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
      if !base.is_empty() {
         return base.to_owned();
      }
   }
   redact_local_paths(raw)
}

fn collect_status_summary(cfg: &PhencordConfig) -> StatusSummary {
   let enabled_plugins =
      cfg.plugins.values().filter(|&&v| v).count() + usize::from(cfg.fake_nitro.enabled);
   let health_snap = health::snapshot();
   let active_theme = ThemeEngine::global()
      .snapshot()
      .active_theme
      .map(|t| sanitize_theme_name(&t));
   StatusSummary {
      enabled_plugins,
      active_theme,
      safe_mode: cfg.safe_mode || health_snap.safe_mode,
   }
}

fn tab_target_label(tab: Tab) -> &'static str {
   match tab {
      Tab::Plugins => "Plugins",
      Tab::General => "Phencord Settings",
      Tab::Themes => "Themes",
      Tab::Updater => "Updater",
      Tab::Backup => "Backup & Restore",
   }
}

fn format_status_toast(
   tab: Option<Tab>,
   opened_now: bool,
   reloaded: bool,
   reload_busy: bool,
   summary: &StatusSummary,
) -> String {
   let theme = summary.active_theme.as_deref().unwrap_or("none");
   let safe = if summary.safe_mode { ", safe mode" } else { "" };
   let state_tag = if reload_busy {
      "reload in progress"
   } else if reloaded {
      "reloaded"
   } else {
      "ready"
   };
   let stats = format!("{} enabled, theme: {theme}{safe}", summary.enabled_plugins);
   match tab {
      Some(t) if opened_now => {
         format!("Phencord {} ({state_tag}; {stats})", tab_target_label(t))
      },
      Some(t) => {
         format!(
            "Phencord {state_tag} ({stats}) - open User Settings for {}",
            tab_target_label(t)
         )
      },
      None if reload_busy => "Phencord reload already in progress".to_owned(),
      None => format!("Phencord {state_tag} ({stats})"),
   }
}

fn spawn_reload_and_notify(tab: Option<Tab>, opened_now: bool, fallback_cfg: Arc<PhencordConfig>) {
   let Ok(paths) = PhencordPaths::resolve() else {
      let summary = collect_status_summary(&fallback_cfg);
      let msg = format_status_toast(tab, opened_now, false, false, &summary);
      let _ = crate::actions::toast(&msg, ToastKind::Plain);
      return;
   };
   if RELOAD_IN_FLIGHT.swap(true, Ordering::AcqRel) {
      let summary = collect_status_summary(&fallback_cfg);
      let msg = format_status_toast(tab, opened_now, false, true, &summary);
      let _ = crate::actions::toast(&msg, ToastKind::Plain);
      return;
   }
   let thread_cfg = Arc::clone(&fallback_cfg);
   let spawn_res = std::thread::Builder::new()
      .name("phencord-toolbox".to_owned())
      .spawn(move || {
         let _guard = ReloadGuard;
         crate::apply_all_user_config_scoped(&paths, ReloadScope::CONFIG | ReloadScope::ASSETS);
         let fresh_cfg = PhencordConfig::load_or_default(&paths.config_file)
            .unwrap_or_else(|_| (*thread_cfg).clone());
         let summary = collect_status_summary(&fresh_cfg);
         let msg = format_status_toast(tab, opened_now, true, false, &summary);
         let _ = crate::actions::toast(&msg, ToastKind::Success);
      });
   if spawn_res.is_err() {
      RELOAD_IN_FLIGHT.store(false, Ordering::Release);
      let summary = collect_status_summary(&fallback_cfg);
      let msg = format_status_toast(tab, opened_now, false, false, &summary);
      let _ = crate::actions::toast(&msg, ToastKind::Error);
   }
}

pub(super) fn handle_ui_action(ev: &UiActionEvent, cfg: &Arc<PhencordConfig>) {
   let Some(plan) = plan_action(ev.action_id.as_str(), cfg) else {
      return;
   };
   match plan {
      ToolboxPlan::OpenTab { tab, reload_assets } => {
         let opened_now = settings::request_open_settings_tab(tab);
         if reload_assets {
            spawn_reload_and_notify(Some(tab), opened_now, Arc::clone(cfg));
         } else {
            let summary = collect_status_summary(cfg);
            let msg = format_status_toast(Some(tab), opened_now, false, false, &summary);
            let _ = crate::actions::toast(&msg, ToastKind::Plain);
         }
      },
      ToolboxPlan::ReloadAssets => {
         spawn_reload_and_notify(None, false, Arc::clone(cfg));
      },
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::types::Grant;
   use phencord_wasm_host::{
      GrantSet,
      MockHostBackend,
      WasmPluginHost,
   };
   use serde_json::json;

   use super::*;
   use crate::{
      gpui,
      wasm_bridge::{
         self,
         v2_dispatch,
      },
   };

   fn cfg_with(show_plugin_menu: Option<bool>, safe_mode: bool) -> PhencordConfig {
      let mut cfg = PhencordConfig {
         safe_mode,
         ..PhencordConfig::default()
      };
      if let Some(val) = show_plugin_menu {
         cfg.set_plugin_setting(TOOLBOX_PLUGIN_ID, "showPluginMenu", json!(val));
      }
      cfg
   }

   #[test]
   fn plan_action_maps_real_actions_and_honors_show_plugin_menu() {
      let default_cfg = cfg_with(None, false);
      assert_eq!(
         plan_action(ACTION_OPEN_TOOLBOX, &default_cfg),
         Some(ToolboxPlan::OpenTab {
            tab:           Tab::Plugins,
            reload_assets: true,
         })
      );
      let no_menu_cfg = cfg_with(Some(false), false);
      assert_eq!(
         plan_action(ACTION_OPEN_TOOLBOX, &no_menu_cfg),
         Some(ToolboxPlan::OpenTab {
            tab:           Tab::General,
            reload_assets: true,
         })
      );
      assert_eq!(plan_action(ACTION_OPEN_PLUGINS, &no_menu_cfg), None);
      assert_eq!(
         plan_action(ACTION_OPEN_PLUGINS, &default_cfg),
         Some(ToolboxPlan::OpenTab {
            tab:           Tab::Plugins,
            reload_assets: false,
         })
      );
      assert_eq!(
         plan_action(ACTION_OPEN_SETTINGS, &default_cfg),
         Some(ToolboxPlan::OpenTab {
            tab:           Tab::General,
            reload_assets: false,
         })
      );
      assert_eq!(
         plan_action(ACTION_RELOAD_ASSETS, &default_cfg),
         Some(ToolboxPlan::ReloadAssets)
      );
      assert_eq!(plan_action("copy_diagnostics", &default_cfg), None);
      assert_eq!(plan_action("unknown", &default_cfg), None);
   }

   #[test]
   fn format_status_toast_sanitizes_theme_and_reports_open_vs_queued() {
      let summary = StatusSummary {
         enabled_plugins: 4,
         active_theme:    Some(sanitize_theme_name("/Users/alice/themes/glass.theme.css")),
         safe_mode:       true,
      };
      let opened = format_status_toast(Some(Tab::Plugins), true, true, false, &summary);
      assert_eq!(
         opened,
         "Phencord Plugins (reloaded; 4 enabled, theme: glass.theme.css, safe mode)"
      );
      let queued = format_status_toast(Some(Tab::General), false, true, false, &summary);
      assert_eq!(
         queued,
         "Phencord reloaded (4 enabled, theme: glass.theme.css, safe mode) - open User Settings for Phencord Settings"
      );
      let busy = format_status_toast(None, false, false, true, &summary);
      assert_eq!(busy, "Phencord reload already in progress");
   }

   #[test]
   fn request_open_settings_tab_queues_when_closed_and_refreshes_when_open() {
      let _guard = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      let prev_tab = gpui::selected_tab();
      settings::set_open_for_tests(false);
      let _ = settings::take_pending_for_tests();

      assert!(!settings::request_open_settings_tab(Tab::Plugins));
      assert_eq!(gpui::selected_tab(), Tab::Plugins);
      assert!(!settings::is_open());
      assert!(settings::take_pending_for_tests());

      settings::set_open_for_tests(true);
      assert!(settings::request_open_settings_tab(Tab::General));
      assert_eq!(gpui::selected_tab(), Tab::General);
      assert!(!settings::take_pending_for_tests());

      settings::set_open_for_tests(false);
      gpui::select_tab(prev_tab);
   }

   #[test]
   fn revoke_toolbox_clears_pending_settings_open_only_for_owner() {
      use phencord_wasm_host::HostBackend;

      let _guard = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      let prev_tab = gpui::selected_tab();
      settings::set_open_for_tests(false);
      settings::clear_pending_open();

      let backend = crate::wasm_bridge::LoaderHostBackend::new(Arc::new(std::sync::RwLock::new(
         Arc::new(PhencordConfig::default()),
      )));
      assert!(!settings::request_open_settings_tab(Tab::Plugins));
      backend.revoke_plugin_resources("otherPlugin");
      assert!(settings::take_pending_for_tests());

      assert!(!settings::request_open_settings_tab(Tab::Plugins));
      backend.revoke_plugin_resources(TOOLBOX_PLUGIN_ID);
      assert!(!settings::take_pending_for_tests());

      gpui::select_tab(prev_tab);
   }

   #[test]
   fn dispatch_ui_action_ignores_toolbox_without_ui_surface_grant_or_active_slot() {
      let _guard = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      let prev_tab = gpui::selected_tab();
      settings::set_open_for_tests(false);
      let _ = settings::take_pending_for_tests();
      wasm_bridge::reset_for_tests();
      wasm_bridge::set_active_grants_for_tests(GrantSet::from_bits_u64(0));

      let ev = UiActionEvent {
         action_id:    ACTION_OPEN_PLUGINS.to_owned(),
         target_id:    None,
         payload_json: None,
      };
      v2_dispatch::dispatch_ui_action_for_tests(TOOLBOX_PLUGIN_ID, &ev);
      assert!(!settings::take_pending_for_tests());

      // Even with `Grant::UiSurface` in the global mask, an unregistered or
      // inactive plugin slot must never trigger host toolbox actions.
      wasm_bridge::set_active_grants_for_tests(GrantSet::from_grants(&[Grant::UiSurface]));
      let lock = wasm_bridge::bridge_lock();
      {
         let mut st = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
         st.host = Some(WasmPluginHost::new(Arc::new(MockHostBackend::new())));
      }
      v2_dispatch::dispatch_ui_action_for_tests(TOOLBOX_PLUGIN_ID, &ev);
      assert!(!settings::take_pending_for_tests());

      wasm_bridge::reset_for_tests();
      gpui::select_tab(prev_tab);
   }
}
