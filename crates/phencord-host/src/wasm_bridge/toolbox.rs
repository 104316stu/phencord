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
pub(super) const ACTION_COPY_DIAGNOSTICS: &str = "copy_diagnostics";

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
   CopyDebugInfo,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StatusSummary {
   enabled_plugins: usize,
   active_theme:    Option<String>,
   safe_mode:       bool,
}

pub(crate) fn is_toolbox_plugin(plugin_id: &str) -> bool {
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
      ACTION_COPY_DIAGNOSTICS => Some(ToolboxPlan::CopyDebugInfo),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReloadToastState {
   Ready,
   Busy,
   Reloaded,
   Failed,
}

fn collect_status_summary(cfg: &PhencordConfig) -> StatusSummary {
   let mut has_fake_nitro = cfg.fake_nitro.enabled;
   let mut enabled_plugins = 0usize;
   for (id, &enabled) in &cfg.plugins {
      if !enabled {
         continue;
      }
      if matches!(id.as_str(), "fakeNitro" | "fakenitro") {
         has_fake_nitro = true;
      } else {
         enabled_plugins += 1;
      }
   }
   enabled_plugins += usize::from(has_fake_nitro);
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
   state: ReloadToastState,
   summary: &StatusSummary,
) -> String {
   let theme = summary.active_theme.as_deref().unwrap_or("none");
   let safe = if summary.safe_mode { ", safe mode" } else { "" };
   let state_tag = match state {
      ReloadToastState::Busy => "reload in progress",
      ReloadToastState::Reloaded => "reloaded",
      ReloadToastState::Failed => "reload failed",
      ReloadToastState::Ready => "ready",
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
      None if state == ReloadToastState::Busy => "Phencord reload already in progress".to_owned(),
      None => format!("Phencord {state_tag} ({stats})"),
   }
}

fn resolve_reload_toast<E>(
   load_res: Result<PhencordConfig, E>,
   fallback_cfg: &PhencordConfig,
   tab: Option<Tab>,
   opened_now: bool,
) -> (String, ToastKind) {
   let (summary, state, kind) = match load_res {
      Ok(cfg) => {
         (
            collect_status_summary(&cfg),
            ReloadToastState::Reloaded,
            ToastKind::Success,
         )
      },
      Err(_) => {
         (
            collect_status_summary(fallback_cfg),
            ReloadToastState::Failed,
            ToastKind::Error,
         )
      },
   };
   let msg = format_status_toast(tab, opened_now, state, &summary);
   (msg, kind)
}

fn spawn_reload_and_notify(tab: Option<Tab>, opened_now: bool, fallback_cfg: Arc<PhencordConfig>) {
   let Ok(paths) = PhencordPaths::resolve() else {
      let summary = collect_status_summary(&fallback_cfg);
      let msg = format_status_toast(tab, opened_now, ReloadToastState::Failed, &summary);
      let _ = crate::actions::toast(&msg, ToastKind::Error);
      return;
   };
   if RELOAD_IN_FLIGHT.swap(true, Ordering::AcqRel) {
      let summary = collect_status_summary(&fallback_cfg);
      let msg = format_status_toast(tab, opened_now, ReloadToastState::Busy, &summary);
      let _ = crate::actions::toast(&msg, ToastKind::Plain);
      return;
   }
   let thread_cfg = Arc::clone(&fallback_cfg);
   let spawn_res = std::thread::Builder::new()
      .name("phencord-toolbox".to_owned())
      .spawn(move || {
         let _guard = ReloadGuard;
         crate::apply_all_user_config_scoped(&paths, ReloadScope::CONFIG | ReloadScope::ASSETS);
         let (msg, kind) = resolve_reload_toast(
            PhencordConfig::load_or_default(&paths.config_file),
            &thread_cfg,
            tab,
            opened_now,
         );
         let _ = crate::actions::toast(&msg, kind);
      });
   if spawn_res.is_err() {
      RELOAD_IN_FLIGHT.store(false, Ordering::Release);
      let summary = collect_status_summary(&fallback_cfg);
      let msg = format_status_toast(tab, opened_now, ReloadToastState::Failed, &summary);
      let _ = crate::actions::toast(&msg, ToastKind::Error);
   }
}

/// Opens a page of the Phencord settings. The buttons of the toolbox stand
/// behind the settings, so nobody can press them while these are open.
fn open_tab(tab: Tab) -> bool {
   settings::note_closed();
   settings::request_open_settings_tab(tab) || crate::ui_tap::ask_for_settings()
}

pub(super) fn handle_ui_action(ev: &UiActionEvent, cfg: &Arc<PhencordConfig>) {
   let Some(plan) = plan_action(ev.action_id.as_str(), cfg) else {
      return;
   };
   match plan {
      ToolboxPlan::OpenTab { tab, reload_assets } => {
         let opened_now = open_tab(tab);
         if reload_assets {
            spawn_reload_and_notify(Some(tab), opened_now, Arc::clone(cfg));
         } else if !opened_now {
            let summary = collect_status_summary(cfg);
            let msg = format_status_toast(Some(tab), opened_now, ReloadToastState::Ready, &summary);
            let _ = crate::actions::toast(&msg, ToastKind::Plain);
         }
      },
      ToolboxPlan::ReloadAssets => {
         spawn_reload_and_notify(None, false, Arc::clone(cfg));
      },
      ToolboxPlan::CopyDebugInfo => {
         let report = crate::diagnostics::support_debug_report(cfg);
         let (msg, kind) = if crate::native_input::copy_text(&report) {
            ("Copied Phencord debug info", ToastKind::Success)
         } else {
            ("Could not copy the debug info", ToastKind::Error)
         };
         let _ = crate::actions::toast(msg, kind);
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
      assert_eq!(
         plan_action(ACTION_COPY_DIAGNOSTICS, &default_cfg),
         Some(ToolboxPlan::CopyDebugInfo)
      );
      assert_eq!(plan_action("unknown", &default_cfg), None);
   }

   #[test]
   fn format_status_toast_sanitizes_theme_and_reports_open_vs_queued() {
      let summary = StatusSummary {
         enabled_plugins: 4,
         active_theme:    Some(sanitize_theme_name("/Users/alice/themes/glass.theme.css")),
         safe_mode:       true,
      };
      let opened = format_status_toast(
         Some(Tab::Plugins),
         true,
         ReloadToastState::Reloaded,
         &summary,
      );
      assert_eq!(
         opened,
         "Phencord Plugins (reloaded; 4 enabled, theme: glass.theme.css, safe mode)"
      );
      let queued = format_status_toast(
         Some(Tab::General),
         false,
         ReloadToastState::Reloaded,
         &summary,
      );
      assert_eq!(
         queued,
         "Phencord reloaded (4 enabled, theme: glass.theme.css, safe mode) - open User Settings for Phencord Settings"
      );
      let failed = format_status_toast(None, false, ReloadToastState::Failed, &summary);
      assert_eq!(
         failed,
         "Phencord reload failed (4 enabled, theme: glass.theme.css, safe mode)"
      );
      let busy = format_status_toast(None, false, ReloadToastState::Busy, &summary);
      assert_eq!(busy, "Phencord reload already in progress");
   }

   #[test]
   fn resolve_reload_toast_reports_error_on_config_load_failure() {
      let mut fallback = PhencordConfig::default();
      fallback.plugins.clear();
      fallback.fake_nitro.enabled = false;
      fallback.plugins.insert("other".to_owned(), true);
      let mut fresh = PhencordConfig::default();
      fresh.plugins.clear();
      fresh.fake_nitro.enabled = false;
      fresh.plugins.insert("a".to_owned(), true);
      fresh.plugins.insert("b".to_owned(), true);

      let (ok_msg, ok_kind) =
         resolve_reload_toast::<&str>(Ok(fresh), &fallback, Some(Tab::Plugins), true);
      assert_eq!(ok_kind, ToastKind::Success);
      assert!(ok_msg.contains("reloaded; 2 enabled"), "got: {ok_msg}");

      let (err_msg, err_kind) =
         resolve_reload_toast(Err("bad json"), &fallback, Some(Tab::Plugins), false);
      assert_eq!(err_kind, ToastKind::Error);
      assert!(err_msg.contains("reload failed"), "got: {err_msg}");
      assert!(!err_msg.contains("reloaded"), "got: {err_msg}");
      assert!(err_msg.contains("1 enabled"), "got: {err_msg}");

      let (err_none_msg, err_none_kind) =
         resolve_reload_toast(Err("bad json"), &fallback, None, false);
      assert_eq!(err_none_kind, ToastKind::Error);
      assert!(
         err_none_msg.contains("reload failed (1 enabled"),
         "got: {err_none_msg}"
      );
   }

   #[test]
   fn collect_status_summary_deduplicates_fake_nitro() {
      let mut cfg = PhencordConfig::default();
      cfg.plugins.clear();
      cfg.fake_nitro.enabled = true;
      assert_eq!(collect_status_summary(&cfg).enabled_plugins, 1);

      cfg.plugins.insert("fakeNitro".to_owned(), true);
      cfg.plugins.insert("fakenitro".to_owned(), true);
      cfg.plugins.insert("other".to_owned(), true);
      cfg.plugins.insert("disabled".to_owned(), false);
      assert_eq!(collect_status_summary(&cfg).enabled_plugins, 2);

      cfg.fake_nitro.enabled = false;
      cfg.plugins.clear();
      cfg.plugins.insert("fakeNitro".to_owned(), true);
      cfg.plugins.insert("fakenitro".to_owned(), false);
      assert_eq!(collect_status_summary(&cfg).enabled_plugins, 1);

      cfg.plugins.insert("fakeNitro".to_owned(), false);
      assert_eq!(collect_status_summary(&cfg).enabled_plugins, 0);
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
   fn a_button_opens_the_settings_every_time() {
      let _guard = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      let prev_tab = gpui::selected_tab();
      for _ in 0..2 {
         // Nobody has told that the settings of the last time are closed.
         settings::set_open_for_tests(true);
         open_tab(Tab::Plugins);
         assert!(!settings::is_open());
         assert!(
            settings::take_pending_for_tests(),
            "shows its page when Discord opens them"
         );
      }
      let presses = crate::ui_tap::presses_of_the_gear(|| assert!(open_tab(Tab::Plugins)));
      assert_eq!(presses, 1, "and has the gear open them");
      let _ = settings::take_pending_for_tests();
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
         let host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
         wasm_bridge::live::set(Some(Arc::clone(host.live())));
         st.host = Some(host);
      }
      v2_dispatch::dispatch_ui_action_for_tests(TOOLBOX_PLUGIN_ID, &ev);
      assert!(!settings::take_pending_for_tests());

      wasm_bridge::reset_for_tests();
      gpui::select_tab(prev_tab);
   }
}
