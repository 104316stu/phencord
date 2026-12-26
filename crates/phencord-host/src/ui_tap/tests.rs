//! `sync` with the hooks, the message and the window refresh faked.

use std::{
   cell::{
      Cell,
      RefCell,
   },
   sync::{
      Arc,
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
      mpsc,
   },
   thread::{
      self,
      JoinHandle,
   },
   time::Duration,
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_themes::{
   ElementRules,
   ThemeEngine,
   ThemeMode,
};

use super::{
   ACTIVE,
   GENERATION,
   SYNC_DEFERRED,
   TABLE,
   THEME_GENERATION,
   THEME_RULES,
   THEME_SYNC_PENDING,
   UI_TAP_POISONED,
   WANTED_BACKDROP,
   WANTED_PLUGINS,
   WANTED_THEME,
   changes_layout,
   host_window_changed,
   on_theme_mode_changed,
   on_trailing,
   on_ui_thread,
   refresh::{
      COLD_REFRESH_PENDING,
      COLD_REFRESH_RETRIES,
      cold_relayouts,
      forget_window,
      request_theme_repaint,
      saw_main_window,
      set_cold_relayout,
      tests::{
         SetupGuard,
         posts,
         set_alive,
         set_main_window,
         set_post,
         set_tap,
         setup_with_theme_lock,
         take_relayouts,
      },
   },
   sync,
   sync_backdrop,
   sync_theme,
   table::Table,
};
use crate::plugins::UiPlugin;

pub(super) const WINDOW: usize = 0x1000;

thread_local! {
    /// `Some(attached)` replaces patching the hooks in.
    static ATTACH: Cell<Option<bool>> = const { Cell::new(None) };
    static ATTACHES: Cell<u32> = const { Cell::new(0) };
    /// `Some(waits)` replaces asking whether this is the UI thread.
    pub(super) static WAITS: Cell<Option<bool>> = const { Cell::new(None) };
    /// `Some(wanted)` replaces `wasm_v2_io::has_any_ui_hook()`.
    pub(super) static WASM_UI: Cell<Option<bool>> = const { Cell::new(None) };
    /// Runs while the faked hooks are patched in.
    static WHILE_PATCHING: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    /// `Some(found)` replaces `plugins::ui_plugins`.
    static UI_PLUGINS: RefCell<Option<(Vec<UiPlugin>, Arc<PhencordConfig>)>> =
        const { RefCell::new(None) };
    /// `Some(calls)` records `theme_paint::sync` calls instead of touching
    /// global `theme_paint::SYMS` (which `theme_paint::tests` sets to fake
    /// addresses).
    static PAINT_SYNCED: RefCell<Option<Vec<Option<Arc<ElementRules>>>>> =
        const { RefCell::new(None) };
}

pub(super) fn fake_ui_plugins() -> Option<(Vec<UiPlugin>, Arc<PhencordConfig>)> {
   UI_PLUGINS.with_borrow(Clone::clone)
}

#[cfg_attr(all(target_os = "macos", target_arch = "x86_64"), allow(dead_code))]
pub(super) fn record_fake_paint_sync(rules: &Option<Arc<ElementRules>>) -> bool {
   PAINT_SYNCED.with_borrow_mut(|slot| {
      let Some(calls) = slot.as_mut() else {
         return false;
      };
      calls.push(rules.clone());
      true
   })
}

fn take_paint_syncs() -> Vec<Option<Arc<ElementRules>>> {
   PAINT_SYNCED.with_borrow_mut(|slot| slot.as_mut().map_or_else(Vec::new, std::mem::take))
}

pub(super) fn fake_attach() -> Option<bool> {
   let attached = ATTACH.get()?;
   ATTACHES.set(ATTACHES.get() + 1);
   if let Some(meanwhile) = WHILE_PATCHING.take() {
      meanwhile();
   }
   Some(attached)
}

pub(super) fn fake_attach_waits() -> Option<bool> {
   WAITS.get()
}

pub(super) fn fake_wasm_ui() -> Option<bool> {
   WASM_UI.get()
}

/// A clean UI tap whose hooks attach, `off_ui_thread` telling whether this
/// thread is another one than the UI thread. Messages are posted and the window
/// refresh succeeds.
pub(super) fn setup_sync(off_ui_thread: bool) -> SetupGuard {
   let guard = setup_with_theme_lock(Some(true), Some(true));
   WANTED_PLUGINS.store(false, Ordering::Release);
   WANTED_THEME.store(false, Ordering::Release);
   WANTED_BACKDROP.store(false, Ordering::Release);
   SYNC_DEFERRED.store(false, Ordering::Release);
   THEME_SYNC_PENDING.store(false, Ordering::SeqCst);
   UI_TAP_POISONED.store(false, Ordering::Release);
   COLD_REFRESH_PENDING.store(false, Ordering::Release);
   COLD_REFRESH_RETRIES.store(0, Ordering::Release);
   set_cold_relayout(Some(true));
   *THEME_RULES.write().unwrap_or_else(PoisonError::into_inner) = None;
   THEME_GENERATION.fetch_add(1, Ordering::AcqRel);
   ATTACH.set(Some(true));
   ATTACHES.set(0);
   WAITS.set(Some(off_ui_thread));
   WASM_UI.set(Some(false));
   UI_PLUGINS.set(Some((Vec::new(), Arc::default())));
   PAINT_SYNCED.set(Some(Vec::new()));
   guard
}

pub(super) fn attaches() -> u32 {
   ATTACHES.get()
}

pub(super) fn live() -> bool {
   ACTIVE.load(Ordering::Acquire)
}

#[test]
fn hooks_attach_right_away_on_the_ui_thread() {
   let _g = setup_sync(false);
   sync(true);
   assert_eq!(attaches(), 1);
   assert!(live());
   assert!(!SYNC_DEFERRED.load(Ordering::Acquire));
}

#[test]
fn hooks_wanted_off_the_ui_thread_attach_on_it() {
   let _g = setup_sync(true);
   sync(true);
   assert_eq!(attaches(), 0, "patched off the UI thread");
   assert!(!live());
   WAITS.set(Some(false));
   on_ui_thread();
   assert_eq!(attaches(), 1);
   assert!(live());
   saw_main_window(WINDOW);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW]);
}

#[test]
fn the_ui_thread_applies_the_latest_sync() {
   let _g = setup_sync(true);
   sync(true);
   sync(false);
   WAITS.set(Some(false));
   on_ui_thread();
   assert_eq!(attaches(), 0, "attached for a sync that was overtaken");
   assert!(!live());

   WAITS.set(Some(true));
   sync(true);
   sync(true);
   WAITS.set(Some(false));
   on_ui_thread();
   on_ui_thread();
   assert_eq!(attaches(), 1);
   assert!(live());
}

#[test]
fn an_attach_without_a_window_to_post_to_waits_for_one() {
   let _g = setup_sync(true);
   set_post(Some(false));
   sync(true);
   set_post(Some(true));
   let posted = posts();
   host_window_changed();
   assert_eq!(posts(), posted + 1, "nothing posted to the new window");
   WAITS.set(Some(false));
   on_ui_thread();
   assert_eq!(attaches(), 1);
   assert!(live());
}

#[test]
fn a_live_div_hook_follows_the_plugins_while_patching_waits() {
   let _g = setup_sync(true);
   // Only the text hook is left to patch in.
   super::hook::ORIG_DIV_LAYOUT.store(1, Ordering::Release);
   sync(true);
   let live_off_ui_thread = live();
   sync(false);
   let off_after = !live();
   super::hook::ORIG_DIV_LAYOUT.store(0, Ordering::Release);
   assert!(live_off_ui_thread && off_after);
   assert_eq!(attaches(), 0);
}

#[test]
fn a_sync_that_starts_meanwhile_applies_after_it() {
   let _g = setup_sync(false);
   let later: Arc<std::sync::Mutex<Option<JoinHandle<()>>>> = Arc::default();
   let handle = Arc::clone(&later);
   WHILE_PATCHING.set(Some(Box::new(move || {
      let (done, finished) = mpsc::channel();
      let other = thread::spawn(move || {
         sync(false);
         let _ = done.send(());
      });
      // It cannot finish before this sync has.
      let _ = finished.recv_timeout(Duration::from_millis(200));
      *handle.lock().unwrap() = Some(other);
   })));
   sync(true);
   let other = later.lock().unwrap().take().unwrap();
   other.join().unwrap();
   assert!(!live(), "the earlier sync won");
}

#[test]
fn switching_off_and_on_again_lays_the_window_out_at_once() {
   let _g = setup_sync(false);
   let plugin = UiPlugin {
      index:       1,
      id:          "ui",
      targets:     &[],
      text_scopes: &[],
   };
   UI_PLUGINS.set(Some((vec![plugin], Arc::default())));
   sync(true);
   saw_main_window(WINDOW);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW], "on");
   sync(false);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW], "off");
   // Config-watcher switch back on outside Settings: must relayout at once
   // without `workspace`.
   sync(true);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW], "on again at once");
   sync(false);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW], "off again at once");
   sync(true);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW], "on third time at once");
}

#[test]
fn switching_back_on_after_window_drop_waits_for_next_sighting() {
   let _g = setup_sync(false);
   let plugin = UiPlugin {
      index:       1,
      id:          "ui",
      targets:     &[],
      text_scopes: &[],
   };
   UI_PLUGINS.set(Some((vec![plugin], Arc::default())));
   sync(true);
   saw_main_window(WINDOW);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW]);

   sync(false);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW]);

   // macOS window closed while tap was off: alive() stops relayout on
   // switch-on.
   set_alive(Some(false));
   sync(true);
   on_ui_thread();
   assert!(take_relayouts().is_empty());
   assert_eq!(super::refresh::MAIN_WINDOW.load(Ordering::Acquire), 0);
   set_alive(Some(true));
   saw_main_window(WINDOW + 1);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW + 1]);

   // Windows WM_NCDESTROY while tap was off: forget_window() clears
   // MAIN_WINDOW.
   sync(false);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW + 1]);
   forget_window();
   sync(true);
   on_ui_thread();
   assert!(take_relayouts().is_empty());
   saw_main_window(WINDOW + 2);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW + 2]);
}

/// `config` with `key` of plugin `id` set to `value`.
fn with_setting(config: &PhencordConfig, id: &str, key: &str, value: bool) -> PhencordConfig {
   let mut config = config.clone();
   config
      .plugin_settings
      .entry(id.to_owned())
      .or_default()
      .insert(key.to_owned(), serde_json::Value::Bool(value));
   config
}

#[test]
fn a_config_saved_for_other_settings_keeps_the_table() {
   let _g = setup_sync(false);
   set_main_window(WINDOW);
   let plugin = UiPlugin {
      index:       1,
      id:          "ui",
      targets:     &[],
      text_scopes: &[],
   };
   let config = PhencordConfig::default();
   UI_PLUGINS.set(Some((vec![plugin], Arc::new(config.clone()))));
   sync(true);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW]);
   let generation = GENERATION.load(Ordering::Acquire);

   let config = with_setting(&config, "other", "on", true);
   UI_PLUGINS.set(Some((vec![plugin], Arc::new(config.clone()))));
   sync(true);
   on_ui_thread();
   assert_eq!(
      GENERATION.load(Ordering::Acquire),
      generation,
      "table replaced"
   );
   assert!(take_relayouts().is_empty());

   UI_PLUGINS.set(Some((
      vec![plugin],
      Arc::new(with_setting(&config, "ui", "on", true)),
   )));
   sync(true);
   on_ui_thread();
   assert_ne!(GENERATION.load(Ordering::Acquire), generation);
   assert_eq!(take_relayouts(), [WINDOW], "a setting of the UI plugin");
}

#[test]
fn ui_plugin_setting_change_rebuilds_table_and_relayouts_without_restart() {
   let _g = setup_sync(false);
   set_main_window(WINDOW);
   let irc = UiPlugin {
      index:       1,
      id:          "ircColors",
      targets:     &[],
      text_scopes: &[],
   };
   let config = PhencordConfig::default();
   UI_PLUGINS.set(Some((vec![irc], Arc::new(config.clone()))));
   sync(true);
   on_ui_thread();
   let gen_before = GENERATION.load(Ordering::Acquire);
   assert_eq!(take_relayouts(), [WINDOW]);

   let off = with_setting(&config, "ircColors", "memberListColors", false);
   UI_PLUGINS.set(Some((vec![irc], Arc::new(off))));
   sync(true);
   on_ui_thread();
   assert_ne!(GENERATION.load(Ordering::Acquire), gen_before);
   assert_eq!(take_relayouts(), [WINDOW], "the window is laid out again");
   let table = TABLE.read().unwrap().clone().expect("the tap is on");
   assert_eq!(
      table
         .config
         .plugin_settings
         .get("ircColors")
         .and_then(|m| m.get("memberListColors"))
         .and_then(serde_json::Value::as_bool),
      Some(false),
   );
}

#[test]
fn layout_follows_the_plugins_and_their_settings() {
   let config: Arc<PhencordConfig> = Arc::default();
   let a = UiPlugin {
      index:       1,
      id:          "a",
      targets:     &[],
      text_scopes: &[],
   };
   let b = UiPlugin {
      index: 2,
      id: "b",
      ..a
   };
   let old = Table::new(vec![a], Arc::clone(&config));
   assert!(!changes_layout(Some(&old), true, &[a], &config));
   assert!(
      !changes_layout(Some(&old), true, &[a], &PhencordConfig::default()),
      "same settings in another config"
   );
   assert!(
      !changes_layout(
         Some(&old),
         true,
         &[a],
         &with_setting(&config, "b", "on", true)
      ),
      "setting of another plugin"
   );
   assert!(
      changes_layout(
         Some(&old),
         true,
         &[a],
         &with_setting(&config, "a", "on", true)
      ),
      "setting of the plugin"
   );
   assert!(
      changes_layout(Some(&old), true, &[a, b], &config),
      "plugin enabled"
   );
   assert!(changes_layout(Some(&old), false, &[], &config), "tap off");
   assert!(
      changes_layout(Some(&old), false, &[a], &config),
      "tap off, same plugins"
   );
   assert!(changes_layout(None, true, &[a], &config), "tap on");
   assert!(!changes_layout(None, false, &[], &config));
}

/// Serializes tests that touch both `ThemeEngine::global()` and `ui_tap`
/// globals. Lock order matches `native_input::windows::tests`
/// (`THEME_TEST_LOCK` before `refresh::tests::LOCK`), and `Drop` restores both
/// globals even on panic.
pub(super) struct ThemeSyncTestGuard {
   pub(super) paths: PhencordPaths,
   _sync:            SetupGuard,
}

impl ThemeSyncTestGuard {
   pub(super) fn acquire(label: &str) -> Self {
      static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
      let sync = setup_sync(false);
      let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
      let dir = std::env::temp_dir().join(format!(
         "phencord-ui-tap-{label}-{}-{seq}",
         std::process::id()
      ));
      let _ = std::fs::remove_dir_all(&dir);
      let paths = PhencordPaths::from_root(dir);
      paths.ensure_dirs().unwrap();
      let eng = ThemeEngine::global();
      eng.set_active_mode(ThemeMode::Dark);
      let _ = eng.reload_from_config(&paths, &PhencordConfig::default());
      Self { paths, _sync: sync }
   }
}

impl Drop for ThemeSyncTestGuard {
   fn drop(&mut self) {
      let eng = ThemeEngine::global();
      eng.set_active_mode(ThemeMode::Dark);
      let _ = eng.reload_from_config(&self.paths, &PhencordConfig::default());
      THEME_SYNC_PENDING.store(false, Ordering::SeqCst);
      SYNC_DEFERRED.store(false, Ordering::Release);
      UI_TAP_POISONED.store(false, Ordering::Release);
      COLD_REFRESH_PENDING.store(false, Ordering::Release);
      COLD_REFRESH_RETRIES.store(0, Ordering::Release);
      set_cold_relayout(None);
      WANTED_THEME.store(false, Ordering::Release);
      WANTED_PLUGINS.store(false, Ordering::Release);
      WANTED_BACKDROP.store(false, Ordering::Release);
      ACTIVE.store(false, Ordering::Release);
      *THEME_RULES.write().unwrap_or_else(PoisonError::into_inner) = None;
      THEME_GENERATION.fetch_add(1, Ordering::AcqRel);
      let _ = std::fs::remove_dir_all(&self.paths.root);
   }
}

#[test]
fn theme_without_element_rules_attaches_zero_hooks_and_rules_attach_on_demand() {
   let env = ThemeSyncTestGuard::acquire("theme");

   // 1. Token-only theme: zero element rules -> zero hooks attached.
   std::fs::write(
      env.paths.themes_dir.join("tokens-only.theme.css"),
      ":root { --bg-4: #101218; }",
   )
   .unwrap();
   let mut cfg = PhencordConfig {
      active_theme: Some("tokens-only.theme.css".to_owned()),
      ..PhencordConfig::default()
   };
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();
   sync_theme();
   assert_eq!(attaches(), 0, "token-only theme must attach zero UI hooks");
   assert!(!live());

   // 2. Theme with element rules: hooks attach on demand even with 0 UI
   //    plugins.
   std::fs::write(
      env.paths.themes_dir.join("with-rules.theme.css"),
      "#sidebar-nav { border-radius: 12px; }",
   )
   .unwrap();
   cfg.active_theme = Some("with-rules.theme.css".to_owned());
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();
   sync_theme();
   assert_eq!(attaches(), 1, "element rules must attach UI tap hooks");
   assert!(live());

   // 3. Clearing theme turns the tap back off.
   cfg.active_theme = None;
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();
   sync_theme();
   assert!(!live());
}

#[test]
fn on_theme_mode_changed_never_attaches_synchronously_and_defers_to_ui_thread() {
   let env = ThemeSyncTestGuard::acquire("mode-defer");
   std::fs::write(
      env.paths.themes_dir.join("rules.theme.css"),
      "#sidebar-nav { border-radius: 8px; }",
   )
   .unwrap();
   let cfg = PhencordConfig {
      active_theme: Some("rules.theme.css".to_owned()),
      ..PhencordConfig::default()
   };
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();

   // Even when already on the UI thread (mimicking `active_theme_detour` on
   // macOS), `on_theme_mode_changed` must only set `THEME_SYNC_PENDING` and
   // post — never attach inline hooks synchronously.
   set_post(Some(false));
   let posted_before = posts();
   on_theme_mode_changed();
   assert_eq!(
      attaches(),
      0,
      "on_theme_mode_changed must never attach synchronously"
   );
   assert!(!live());
   assert!(THEME_SYNC_PENDING.load(Ordering::Acquire));
   assert_eq!(posts(), posted_before + 1);

   // Once a host window can take messages, `host_window_changed` re-posts the
   // pending theme sync and `on_ui_thread` performs the attach.
   set_post(Some(true));
   host_window_changed();
   assert_eq!(posts(), posted_before + 2);
   assert_eq!(attaches(), 0);
   on_ui_thread();
   assert!(!THEME_SYNC_PENDING.load(Ordering::Acquire));
   assert_eq!(attaches(), 1);
   assert!(live());
   assert!(THEME_RULES.read().unwrap().is_some());
}

#[test]
fn token_only_theme_after_on_theme_mode_changed_never_resurrects_stale_rules() {
   let env = ThemeSyncTestGuard::acquire("mode-stale");
   std::fs::write(
      env.paths.themes_dir.join("rules.theme.css"),
      "#sidebar-nav { border-radius: 8px; }",
   )
   .unwrap();
   std::fs::write(
      env.paths.themes_dir.join("tokens.theme.css"),
      ":root { --bg-4: #101218; }",
   )
   .unwrap();

   // 1. Detached with rules loaded: queue mode flip, then switch to token-only
   //    before `on_ui_thread` runs -> draining must NOT attach or load rules.
   let mut cfg = PhencordConfig {
      active_theme: Some("rules.theme.css".to_owned()),
      ..PhencordConfig::default()
   };
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();
   on_theme_mode_changed();
   assert_eq!(attaches(), 0);

   cfg.active_theme = Some("tokens.theme.css".to_owned());
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();
   sync_theme();
   on_ui_thread();
   assert_eq!(attaches(), 0, "stale rules must not attach on drain");
   assert!(!live());
   assert!(!WANTED_THEME.load(Ordering::Acquire));
   assert!(THEME_RULES.read().unwrap().is_none());

   // 2. Live with rules loaded: queue mode flip, switch to token-only, drain
   //    `on_ui_thread` -> tap stays off with zero stale rules.
   cfg.active_theme = Some("rules.theme.css".to_owned());
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();
   sync_theme();
   assert!(live());
   assert!(THEME_RULES.read().unwrap().is_some());

   on_theme_mode_changed();
   cfg.active_theme = Some("tokens.theme.css".to_owned());
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();
   sync_theme();
   assert!(!live());
   assert!(THEME_RULES.read().unwrap().is_none());

   on_ui_thread();
   assert!(!live(), "draining mode flip must not resurrect stale rules");
   assert!(!WANTED_THEME.load(Ordering::Acquire));
   assert!(THEME_RULES.read().unwrap().is_none());
}

#[test]
fn box_only_theme_delegates_to_theme_paint_and_attaches_zero_ui_tap_hooks() {
   let env = ThemeSyncTestGuard::acquire("box-only");

   std::fs::write(
      env.paths.themes_dir.join("box-only.theme.css"),
      "#sidebar-nav::box { background: #112233; }",
   )
   .unwrap();
   let mut cfg = PhencordConfig {
      active_theme: Some("box-only.theme.css".to_owned()),
      ..PhencordConfig::default()
   };
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();
   sync_theme();

   let synced = take_paint_syncs();
   assert_eq!(synced.len(), 1);
   let rules = synced[0]
      .as_ref()
      .expect("theme_paint::sync must receive ::box rules");
   assert!(rules.needs_paint_quad_hook());
   assert!(!rules.needs_div_hook());
   assert!(!rules.needs_text_hook());
   assert!(!WANTED_THEME.load(Ordering::Acquire));
   assert_eq!(
      attaches(),
      0,
      "::box-only theme must attach zero div_layout/text_model hooks"
   );
   assert!(!live());
   assert!(THEME_RULES.read().unwrap().is_none());

   // Clearing the theme notifies theme_paint::sync(None) and stays detached.
   cfg.active_theme = None;
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();
   sync_theme();
   let cleared = take_paint_syncs();
   assert_eq!(cleared.len(), 1);
   assert!(cleared[0].is_none());
   assert!(!WANTED_THEME.load(Ordering::Acquire));
   assert_eq!(attaches(), 0);
   assert!(!live());
}

#[test]
fn poisoned_element_rules_block_sync_theme_without_attaching_hooks() {
   let env = ThemeSyncTestGuard::acquire("poisoned");
   std::fs::write(
      env.paths.themes_dir.join("rules.theme.css"),
      "#sidebar-nav { border-radius: 12px; }",
   )
   .unwrap();
   let cfg = PhencordConfig {
      active_theme: Some("rules.theme.css".to_owned()),
      ..PhencordConfig::default()
   };
   ThemeEngine::global()
      .reload_from_config(&env.paths, &cfg)
      .unwrap();

   UI_TAP_POISONED.store(true, Ordering::Release);
   sync_theme();
   assert_eq!(attaches(), 0, "poisoned element rules must not attach");
   assert!(!live());
   assert!(!WANTED_THEME.load(Ordering::Acquire));
   assert!(THEME_RULES.read().unwrap().is_none());
   assert!(take_paint_syncs().first().is_some_and(Option::is_none));
}

#[test]
fn cold_theme_repaint_wakes_idle_window_and_retries_bounded_via_trailing() {
   let _g = setup_sync(false);
   assert_eq!(super::refresh::MAIN_WINDOW.load(Ordering::Acquire), 0);
   assert!(!live());

   // Posts immediately even when `MAIN_WINDOW == 0` and invokes cold repaint
   // without stranding `REFRESH_WANTED` on an inactive tap.
   set_cold_relayout(Some(true));
   request_theme_repaint();
   assert_eq!(posts(), 1);
   assert!(COLD_REFRESH_PENDING.load(Ordering::Acquire));
   on_ui_thread();
   assert_eq!(cold_relayouts(), 1);
   assert!(!COLD_REFRESH_PENDING.load(Ordering::Acquire));
   saw_main_window(WINDOW);
   on_ui_thread();
   assert!(
      take_relayouts().is_empty(),
      "cold repaint must not strand REFRESH_WANTED while inactive"
   );
   set_main_window(0);
   set_tap(false);

   // Host-window swap re-posts a pending cold repaint.
   request_theme_repaint();
   let before_swap = posts();
   host_window_changed();
   assert_eq!(posts(), before_swap + 1);
   on_ui_thread();
   assert!(!COLD_REFRESH_PENDING.load(Ordering::Acquire));

   // Failed cold repaints back off through `on_trailing` and stop cleanly
   // after `MAX_REFRESH_RETRIES + 1` attempts.
   set_cold_relayout(Some(false));
   request_theme_repaint();
   for _ in 0..=super::refresh::MAX_REFRESH_RETRIES + 1 {
      if !COLD_REFRESH_PENDING.load(Ordering::Acquire) {
         break;
      }
      on_trailing();
   }
   assert_eq!(cold_relayouts(), super::refresh::MAX_REFRESH_RETRIES + 1);
   assert!(!COLD_REFRESH_PENDING.load(Ordering::Acquire));
   assert_eq!(COLD_REFRESH_RETRIES.load(Ordering::Acquire), 0);
   saw_main_window(WINDOW);
   on_ui_thread();
   assert!(
      take_relayouts().is_empty(),
      "exhausted cold repaint must not strand REFRESH_WANTED while inactive"
   );
}

#[test]
fn sync_backdrop_toggles_hook_and_respects_other_holders() {
   let _g = setup_sync(false);

   // Turning backdrop on attaches the UI tap and lays out the window once seen.
   sync_backdrop(true);
   assert_eq!(attaches(), 1);
   assert!(live());
   assert!(WANTED_BACKDROP.load(Ordering::Acquire));
   saw_main_window(WINDOW);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW]);

   // Duplicate `true` is a no-op.
   sync_backdrop(true);
   assert_eq!(attaches(), 1);
   on_ui_thread();
   assert!(take_relayouts().is_empty());

   // Turning backdrop off disables the tap and lays out the window again.
   sync_backdrop(false);
   assert!(!live());
   assert!(!WANTED_BACKDROP.load(Ordering::Acquire));
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW]);

   // Turning backdrop back on with a cached main window lays out at once.
   sync_backdrop(true);
   assert!(live());
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW]);
   sync_backdrop(false);
   on_ui_thread();
   assert_eq!(take_relayouts(), [WINDOW]);

   // Duplicate `false` is a no-op.
   sync_backdrop(false);
   on_ui_thread();
   assert!(take_relayouts().is_empty());

   // Turning backdrop off while a UI plugin is still enabled keeps the hook
   // live until the plugin is also disabled.
   sync(true);
   assert!(live());
   sync_backdrop(true);
   sync_backdrop(false);
   assert!(
      live(),
      "plugin must keep tap active after backdrop turns off"
   );
   sync(false);
   assert!(!live());

   // Off the UI thread, `sync_backdrop(true)` defers attach until
   // `on_ui_thread`.
   drop(_g);
   let _g2 = setup_sync(true);
   sync_backdrop(true);
   assert_eq!(attaches(), 0);
   assert!(!live());
   WAITS.set(Some(false));
   on_ui_thread();
   assert_eq!(attaches(), 1);
   assert!(live());
   sync_backdrop(false);
   assert!(!live());
}
