//! Unit tests for `ui_tap::keep_boxes`: applies with the first UI plugin or
//! element-rule theme, restores with the last, ignores wallpaper-only mode,
//! skips foreign bytes, avoids duplicate writes, logs write errors once, and
//! defers off-UI-thread writes until `on_ui_thread`.

use std::sync::atomic::Ordering;

use phencord_common::PhencordConfig;
use phencord_hook::HookError;
use phencord_themes::ThemeEngine;

use super::{
   keep_boxes::test_hooks as kb,
   on_ui_thread,
   refresh::tests::{
      set_main_window,
      take_relayouts,
   },
   sync,
   sync_backdrop,
   sync_theme,
   tests::{
      ThemeSyncTestGuard,
      WAITS,
      WASM_UI,
      WINDOW,
      attaches,
      live,
      setup_sync,
   },
};

const ORIG: [u8; 4] = [0xE8, 0x6A, 0x68, 0x38];
const PATCHED: [u8; 4] = [0x28, 0x00, 0x80, 0x52];

#[test]
fn applies_with_first_plugin_and_restores_with_last_and_skips_repeat_writes() {
   let env = ThemeSyncTestGuard::acquire("keep-boxes-lifecycle");
   set_main_window(WINDOW);
   let mut code = ORIG;
   kb::install_buffer(&mut code, &ORIG, &PATCHED);

   // First UI plugin enables the patch and requests a full re-layout.
   sync(true);
   on_ui_thread();
   assert_eq!(code, PATCHED);
   assert!(kb::is_applied());
   assert_eq!(kb::writes(), 1);
   assert_eq!(take_relayouts(), [WINDOW]);

   // Repeated sync(true) writes nothing.
   sync(true);
   assert_eq!(code, PATCHED);
   assert_eq!(kb::writes(), 1);

   // Adding a theme with element rules while plugin is on writes nothing extra.
   std::fs::write(
      env.paths.themes_dir.join("rules.theme.css"),
      "#sidebar-nav { border-radius: 8px; }",
   )
   .unwrap();
   let mut cfg = PhencordConfig {
      active_theme: Some("rules.theme.css".to_owned()),
      ..PhencordConfig::default()
   };
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();
   sync_theme();
   on_ui_thread();
   assert_eq!(code, PATCHED);
   assert_eq!(kb::writes(), 1);
   let _ = take_relayouts();

   // Turning the UI plugin off while the element-rule theme is still on keeps
   // the patch applied.
   sync(false);
   assert_eq!(code, PATCHED);
   assert!(kb::is_applied());
   assert_eq!(kb::writes(), 1);

   // Clearing the last consumer (the element-rule theme) restores the original
   // bytes and requests a full re-layout.
   cfg.active_theme = None;
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();
   sync_theme();
   on_ui_thread();
   assert_eq!(code, ORIG);
   assert!(!kb::is_applied());
   assert_eq!(kb::writes(), 2);
   assert_eq!(take_relayouts(), [WINDOW]);

   // Repeated sync(false) writes nothing.
   sync(false);
   assert_eq!(kb::writes(), 2);

   kb::reset();
}

#[test]
fn wallpaper_only_never_applies_keep_boxes_and_toggle_under_wallpaper_relayouts() {
   let _g = setup_sync(false);
   set_main_window(WINDOW);
   let mut code = ORIG;
   kb::install_buffer(&mut code, &ORIG, &PATCHED);

   // Wallpaper activates ui_tap (`under_panel`) without touching keep_boxes.
   sync_backdrop(true);
   on_ui_thread();
   assert!(live());
   assert_eq!(code, ORIG);
   assert!(!kb::is_applied());
   assert_eq!(kb::writes(), 0);
   let _ = take_relayouts();

   // Enabling a UI plugin while wallpaper is active applies keep_boxes and
   // triggers a full re-layout even though `live` stayed true.
   sync(true);
   on_ui_thread();
   assert_eq!(code, PATCHED);
   assert!(kb::is_applied());
   assert_eq!(kb::writes(), 1);
   assert_eq!(take_relayouts(), [WINDOW]);

   // Disabling the plugin while wallpaper stays active restores keep_boxes and
   // triggers a full re-layout.
   sync(false);
   on_ui_thread();
   assert!(live());
   assert_eq!(code, ORIG);
   assert!(!kb::is_applied());
   assert_eq!(kb::writes(), 2);
   assert_eq!(take_relayouts(), [WINDOW]);

   kb::reset();
}

#[test]
fn foreign_bytes_are_left_untouched_and_logged_once() {
   let _g = setup_sync(false);
   let foreign = [0x1F, 0x20, 0x03, 0xD5]; // nop
   let mut code = foreign;
   kb::install_buffer(&mut code, &ORIG, &PATCHED);

   sync(true);
   assert!(live(), "ui_tap must keep working on keep_boxes mismatch");
   assert_eq!(code, foreign);
   assert!(!kb::is_applied());
   assert_eq!(kb::writes(), 0);
   assert_eq!(kb::error_logs(), 1);

   // Second call must neither write nor log again.
   sync(false);
   sync(true);
   assert_eq!(code, foreign);
   assert_eq!(kb::writes(), 0);
   assert_eq!(kb::error_logs(), 1);

   kb::reset();
}

#[test]
fn write_error_logs_once_and_does_not_break_ui_tap() {
   let _g = setup_sync(false);
   let mut code = ORIG;
   kb::install_buffer(&mut code, &ORIG, &PATCHED);
   kb::fail_writes(|addr| HookError::MemoryProtect { addr, code: 13 });

   sync(true);
   assert!(live());
   assert_eq!(code, ORIG);
   assert!(!kb::is_applied());
   assert_eq!(kb::writes(), 1);
   assert_eq!(kb::error_logs(), 1);

   // Repeated sync neither retries a permanent failure nor spams the log.
   sync(false);
   sync(true);
   assert!(live());
   assert_eq!(kb::writes(), 1);
   assert_eq!(kb::error_logs(), 1);

   kb::reset();
}

#[test]
fn busy_error_logs_once_and_recovers_on_next_sync() {
   let _g = setup_sync(false);
   let mut code = ORIG;
   kb::install_buffer(&mut code, &ORIG, &PATCHED);
   kb::fail_writes(|addr| HookError::Busy { addr });

   // First and second Busy failures both retry the write, yet log only once.
   sync(true);
   sync(true);
   assert!(live());
   assert_eq!(code, ORIG);
   assert!(!kb::is_applied());
   assert_eq!(kb::writes(), 2);
   assert_eq!(kb::error_logs(), 1);

   kb::reset();
}

#[test]
fn off_ui_thread_defers_keep_boxes_enable_and_restore_until_on_ui_thread() {
   let _g = setup_sync(true);
   set_main_window(WINDOW);
   let mut code = ORIG;
   kb::install_buffer(&mut code, &ORIG, &PATCHED);

   // 1. Both hooks and keep_boxes wait off the UI thread.
   sync(true);
   assert_eq!(attaches(), 0);
   assert_eq!(kb::writes(), 0);
   assert_eq!(code, ORIG);

   WAITS.set(Some(false));
   on_ui_thread();
   assert_eq!(attaches(), 1);
   assert_eq!(kb::writes(), 1);
   assert_eq!(code, PATCHED);
   assert_eq!(take_relayouts(), [WINDOW]);

   // 2. Restore off the UI thread when hooks are already attached also waits
   //    for `on_ui_thread` (Windows does not park threads during patch_bytes).
   crate::ui_tap::hook::ORIG_DIV_LAYOUT.store(1, Ordering::Release);
   WAITS.set(Some(true));
   sync(false);
   assert_eq!(kb::writes(), 1, "restored off the UI thread");
   assert_eq!(code, PATCHED);

   WAITS.set(Some(false));
   on_ui_thread();
   crate::ui_tap::hook::ORIG_DIV_LAYOUT.store(0, Ordering::Release);
   assert_eq!(kb::writes(), 2);
   assert_eq!(code, ORIG);
   assert_eq!(take_relayouts(), [WINDOW]);

   kb::reset();
}

#[test]
fn wasm_ui_plugin_applies_and_restores_keep_boxes_without_native_plugins() {
   let _g = setup_sync(false);
   set_main_window(WINDOW);
   let mut code = ORIG;
   kb::install_buffer(&mut code, &ORIG, &PATCHED);

   // Mirrors `wasm_v2_io::deferred::flush_deferred_io_side_effects`:
   // `WANTED_PLUGINS` stays `false`, only `has_any_ui_hook()` flips.
   WASM_UI.set(Some(true));
   sync(false);
   on_ui_thread();
   assert!(live());
   assert_eq!(code, PATCHED);
   assert!(kb::is_applied());
   assert_eq!(kb::writes(), 1);
   assert_eq!(take_relayouts(), [WINDOW]);

   WASM_UI.set(Some(false));
   sync(false);
   on_ui_thread();
   assert!(!live());
   assert_eq!(code, ORIG);
   assert!(!kb::is_applied());
   assert_eq!(kb::writes(), 2);
   assert_eq!(take_relayouts(), [WINDOW]);

   kb::reset();
}
