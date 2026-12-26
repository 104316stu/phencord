//! In-memory UI config & theme metadata caches, debounced persistence, and
//! native input syncing.

use std::{
   fs::{
      self,
      OpenOptions,
   },
   io::Read,
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Arc,
      LazyLock,
      Mutex,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
   },
   time::Duration,
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_themes::{
   ParamKind,
   ParamSpec,
   css::{
      ThemeMeta,
      parse_theme_header,
   },
};

use super::state::{
   clear_theme_param_error,
   set_notice,
   set_theme_param_error,
};
use crate::native_input::{
   self,
   InputField,
};

#[derive(Clone, Debug)]
pub(super) struct CachedLocalTheme {
   pub(super) fname:  String,
   pub(super) path:   PathBuf,
   pub(super) meta:   ThemeMeta,
   pub(super) params: Vec<ParamSpec>,
}

pub(super) static CONFIG_LOCK: Mutex<()> = Mutex::new(());
static CACHED_CONFIG: LazyLock<RwLock<Option<Arc<PhencordConfig>>>> =
   LazyLock::new(|| RwLock::new(None));
static CACHED_LOCAL_THEMES: LazyLock<RwLock<Option<Arc<Vec<CachedLocalTheme>>>>> =
   LazyLock::new(|| RwLock::new(None));
static CACHED_CONFIG_GEN: AtomicU64 = AtomicU64::new(0);
pub(super) static CONFIG_DIRTY: AtomicBool = AtomicBool::new(false);
static PLUGIN_SETTINGS_DIRTY: AtomicBool = AtomicBool::new(false);
static SAVE_DEBOUNCE_GEN: AtomicU64 = AtomicU64::new(0);
static SAVE_FLUSHER_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Invalidates cached `PhencordConfig` and local `.theme.css` metadata
/// snapshots so the next GPUI render refreshes them once from disk (called by
/// `apply_all_user_config`).
pub fn invalidate_ui_caches() {
   *CACHED_CONFIG
      .write()
      .unwrap_or_else(PoisonError::into_inner) = None;
   *CACHED_LOCAL_THEMES
      .write()
      .unwrap_or_else(PoisonError::into_inner) = None;
   crate::gallery::forget();
}

pub(super) fn update_cached_config(cfg: &PhencordConfig) {
   *CACHED_CONFIG
      .write()
      .unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(cfg.clone()));
}

pub(super) fn set_cached_config_gen(gen: u64) {
   CACHED_CONFIG_GEN.store(gen, Ordering::Release);
}

pub(super) fn cached_config(paths: &PhencordPaths) -> Arc<PhencordConfig> {
   if let Some(cfg) = CACHED_CONFIG
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .as_ref()
   {
      return Arc::clone(cfg);
   }
   let loaded = Arc::new(PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default());
   *CACHED_CONFIG
      .write()
      .unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&loaded));
   loaded
}

const MAX_THEME_HEADER_BYTES: u64 = 64 * 1024;

fn decode_utf8_prefix(buf: Vec<u8>) -> String {
   match String::from_utf8(buf) {
      Ok(s) => s,
      Err(err) => {
         let valid_up_to = err.utf8_error().valid_up_to();
         let incomplete = err.utf8_error().error_len().is_none();
         let mut bytes = err.into_bytes();
         if incomplete {
            bytes.truncate(valid_up_to);
            String::from_utf8(bytes).unwrap_or_default()
         } else {
            String::from_utf8_lossy(&bytes).into_owned()
         }
      },
   }
}

pub(super) fn read_theme_header_prefix(path: &Path) -> Option<String> {
   let pre_meta = fs::symlink_metadata(path).ok()?;
   if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
      return None;
   }
   let mut opts = OpenOptions::new();
   opts.read(true);
   #[cfg(unix)]
   {
      use std::os::unix::fs::OpenOptionsExt as _;
      opts.custom_flags(libc::O_NOFOLLOW);
   }
   let file = opts.open(path).ok()?;
   let meta = file.metadata().ok()?;
   if !meta.is_file() {
      return None;
   }
   let cap = meta.len().min(MAX_THEME_HEADER_BYTES) as usize;
   let mut buf = Vec::with_capacity(cap);
   file
      .take(MAX_THEME_HEADER_BYTES)
      .read_to_end(&mut buf)
      .ok()?;
   Some(decode_utf8_prefix(buf))
}

pub(super) fn load_local_themes(paths: &PhencordPaths) -> Vec<CachedLocalTheme> {
   let mut entries_list = Vec::new();
   if let Ok(entries) = fs::read_dir(&paths.themes_dir) {
      for entry in entries.flatten() {
         let path = entry.path();
         let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
         };
         if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            continue;
         }
         let fname = entry.file_name().to_string_lossy().into_owned();
         if !fname.ends_with(".theme.css") {
            continue;
         }
         let Some(raw) = read_theme_header_prefix(&path) else {
            continue;
         };
         let (meta, params) = parse_theme_header(&raw);
         entries_list.push(CachedLocalTheme {
            fname,
            path,
            meta,
            params,
         });
      }
   }
   entries_list.sort_by(|a, b| a.fname.cmp(&b.fname));
   entries_list
}

pub(super) fn cached_local_themes(paths: &PhencordPaths) -> Arc<Vec<CachedLocalTheme>> {
   if let Some(list) = CACHED_LOCAL_THEMES
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .as_ref()
   {
      return Arc::clone(list);
   }
   let arc = Arc::new(load_local_themes(paths));
   *CACHED_LOCAL_THEMES
      .write()
      .unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&arc));
   arc
}

/// Flushes any pending debounced text-input edits to `config.json` immediately
/// and applies deferred plugin setting updates once per debounce/blur instead
/// of every keystroke.
#[cfg_attr(test, allow(dead_code))]
pub fn flush_pending_config_save() {
   if !CONFIG_DIRTY.load(Ordering::Acquire) && !PLUGIN_SETTINGS_DIRTY.load(Ordering::Acquire) {
      return;
   }
   let Ok(paths) = PhencordPaths::resolve() else {
      return;
   };
   let (apply_plugins, latest_cfg, cfg_gen) = {
      let _guard = CONFIG_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      let save_needed = CONFIG_DIRTY.swap(false, Ordering::AcqRel);
      let snapshot = CACHED_CONFIG
         .read()
         .unwrap_or_else(PoisonError::into_inner)
         .clone();
      let mut cfg_gen = CACHED_CONFIG_GEN.load(Ordering::Acquire);
      if save_needed {
         if let Some(ref cfg) = snapshot {
            let prev_write = crate::mark_self_config_write(cfg);
            if let Err(e) = cfg.save(&paths.config_file) {
               crate::restore_self_config_write(prev_write);
               log::error!("settings ui: failed to flush debounced config: {e}");
               CONFIG_DIRTY.store(true, Ordering::Release);
               return;
            }
            cfg_gen = crate::wasm_bridge::next_config_gen();
            CACHED_CONFIG_GEN.store(cfg_gen, Ordering::Release);
         }
      }
      let apply_plugins = PLUGIN_SETTINGS_DIRTY.swap(false, Ordering::AcqRel);
      (apply_plugins, snapshot, cfg_gen)
   };
   if apply_plugins {
      if let Some(cfg) = latest_cfg {
         crate::plugins::apply_native_config(&cfg);
         crate::wasm_bridge::enqueue_sync_config(cfg_gen, Arc::clone(&cfg));
         crate::wallpaper::tell_theme_hook();
      }
   }
}

fn schedule_debounced_config_flush() {
   SAVE_DEBOUNCE_GEN.fetch_add(1, Ordering::AcqRel);
   if SAVE_FLUSHER_ACTIVE.swap(true, Ordering::AcqRel) {
      return;
   }
   let _ = std::thread::Builder::new()
      .name("phencord-cfg-flush".to_owned())
      .spawn(|| {
         loop {
            let seen = SAVE_DEBOUNCE_GEN.load(Ordering::Acquire);
            std::thread::sleep(Duration::from_millis(350));
            if SAVE_DEBOUNCE_GEN.load(Ordering::Acquire) == seen {
               flush_pending_config_save();
               SAVE_FLUSHER_ACTIVE.store(false, Ordering::Release);
               // Re-check in case a keystroke raced right before clearing
               // `SAVE_FLUSHER_ACTIVE`.
               if SAVE_DEBOUNCE_GEN.load(Ordering::Acquire) != seen
                  && !SAVE_FLUSHER_ACTIVE.swap(true, Ordering::AcqRel)
               {
                  continue;
               }
               break;
            }
         }
      });
}

fn mutate_config_lightweight(
   immediate: bool,
   mutate: impl FnOnce(&mut PhencordConfig),
) -> Option<(u64, PhencordConfig)> {
   let paths = PhencordPaths::resolve().ok()?;
   let _guard = CONFIG_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   let mut cfg = if let Some(cached) = CACHED_CONFIG
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .as_ref()
   {
      (**cached).clone()
   } else {
      PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default()
   };
   mutate(&mut cfg);
   update_cached_config(&cfg);
   let mut cfg_gen = 0;
   if immediate {
      let was_dirty = CONFIG_DIRTY.swap(false, Ordering::AcqRel);
      let prev_write = crate::mark_self_config_write(&cfg);
      if let Err(e) = cfg.save(&paths.config_file) {
         crate::restore_self_config_write(prev_write);
         if was_dirty {
            CONFIG_DIRTY.store(true, Ordering::Release);
         }
         log::error!("settings ui: failed to save config: {e}");
         set_notice(format!("Failed to save config: {e}"));
      } else {
         cfg_gen = crate::wasm_bridge::next_config_gen();
         CACHED_CONFIG_GEN.store(cfg_gen, Ordering::Release);
      }
   } else {
      CONFIG_DIRTY.store(true, Ordering::Release);
      schedule_debounced_config_flush();
   }
   Some((cfg_gen, cfg))
}

pub(super) fn mutate_config_save_only(
   clear_plugin_dirty: bool,
   mutate: impl FnOnce(&mut PhencordConfig),
) -> Option<(u64, Arc<PhencordConfig>)> {
   let paths = PhencordPaths::resolve().ok()?;
   let _guard = CONFIG_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   let was_dirty = CONFIG_DIRTY.swap(false, Ordering::AcqRel);
   let mut cfg = if was_dirty {
      CACHED_CONFIG
         .read()
         .unwrap_or_else(PoisonError::into_inner)
         .as_ref()
         .map(|c| (**c).clone())
         .unwrap_or_else(|| PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default())
   } else {
      PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default()
   };
   mutate(&mut cfg);
   let prev_write = crate::mark_self_config_write(&cfg);
   if let Err(e) = cfg.save(&paths.config_file) {
      crate::restore_self_config_write(prev_write);
      if was_dirty {
         CONFIG_DIRTY.store(true, Ordering::Release);
      }
      log::error!("settings ui: failed to save config: {e}");
      set_notice(format!("Failed to save config: {e}"));
      return None;
   }
   if clear_plugin_dirty {
      PLUGIN_SETTINGS_DIRTY.store(false, Ordering::Release);
   }
   let cfg_gen = crate::wasm_bridge::next_config_gen();
   CACHED_CONFIG_GEN.store(cfg_gen, Ordering::Release);
   let arc = Arc::new(cfg);
   *CACHED_CONFIG
      .write()
      .unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&arc));
   Some((cfg_gen, arc))
}

pub(super) fn coerce_plugin_setting_value(
   plugin_id: &str,
   key: &str,
   raw: &str,
) -> Option<serde_json::Value> {
   match crate::wasm_bridge::find_setting_meta(plugin_id, key) {
      Some(crate::wasm_bridge::SettingValueMeta::Number { min, max, .. }) => {
         let num = raw.trim().parse::<f64>().ok()?;
         if !num.is_finite() {
            return None;
         }
         Some(serde_json::json!(num.clamp(min, max)))
      },
      _ => Some(serde_json::Value::String(raw.to_owned())),
   }
}

/// Saves a change of the settings and makes everything follow it.
pub(crate) fn change_config(mutate: impl FnOnce(&mut PhencordConfig)) {
   mutate_config_and_reload(mutate);
}

pub(super) fn mutate_config_and_reload(mutate: impl FnOnce(&mut PhencordConfig)) {
   let Ok(paths) = PhencordPaths::resolve() else {
      return;
   };
   if mutate_config_save_only(true, mutate).is_some() {
      crate::apply_all_user_config_scoped(
         &paths,
         crate::watcher::ReloadScope::CONFIG | crate::watcher::ReloadScope::ASSETS,
      );
   }
}

pub(super) fn theme_param_validation_error(spec: &ParamSpec) -> String {
   match &spec.kind {
      ParamKind::Color { .. } => "Invalid color".to_owned(),
      ParamKind::Number {
         min: Some(lo),
         max: Some(hi),
         ..
      } => format!("Expected {lo}..{hi}"),
      ParamKind::Number { .. } => "Invalid number".to_owned(),
      ParamKind::Switch { .. } => "Expected on or off".to_owned(),
      ParamKind::Select { .. } => "Invalid option".to_owned(),
   }
}

/// Validates and commits a submitted `ThemeParamText` value, updating inline
/// validation state without overwriting config on invalid input.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn commit_theme_param(theme_file: &str, param_name: &str, value: &str) {
   let Ok(paths) = PhencordPaths::resolve() else {
      return;
   };
   let themes = cached_local_themes(&paths);
   let Some(spec) = themes
      .iter()
      .find(|t| t.fname == theme_file)
      .and_then(|t| t.params.iter().find(|p| p.name == param_name))
   else {
      return;
   };
   let Some(valid_val) = spec.validate_input(value) else {
      set_theme_param_error(theme_file, param_name, theme_param_validation_error(spec));
      return;
   };
   clear_theme_param_error(theme_file, param_name);
   let _ = mutate_config_lightweight(true, |cfg| {
      cfg.set_theme_param(theme_file, param_name, valid_val);
   });
   crate::apply_all_user_config_scoped(&paths, crate::watcher::ReloadScope::ASSETS);
}

/// Persists live edits from `native_input` cleanly in memory with debounced
/// disk writes, avoiding heavy `PluginRuntime`/`backdrop`/theme-file reloads on
/// every single keystroke.
#[cfg_attr(test, allow(dead_code))]
pub fn on_native_input_changed(field: InputField, value: &str, submitted: bool) {
   match field {
      InputField::PluginSearch | InputField::HistorySearch => {
         // Query is kept strictly in `native_input` RAM (zero disk writes, zero
         // reloads).
      },
      InputField::FakeNitroHyperlinkText => {
         if let Some((_, cfg)) = mutate_config_lightweight(submitted, |cfg| {
            cfg.fake_nitro.hyperlink_text = value.to_owned();
         }) {
            crate::fakenitro::apply_config(&cfg.fake_nitro);
         }
      },
      InputField::OnlineThemeUrl => {
         let lines: Vec<String> = value
            .lines()
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty())
            .collect();
         let _ = mutate_config_lightweight(submitted, |cfg| cfg.online_themes = lines);
      },
      InputField::PluginSettingText => {
         if let Some((plugin_id, key)) = native_input::active_plugin_setting() {
            let Some(json_val) = coerce_plugin_setting_value(&plugin_id, &key, value) else {
               return;
            };
            let is_wasm = crate::wasm_bridge::find_wasm_plugin(&plugin_id).is_some();
            if let Some((cfg_gen, cfg)) = mutate_config_lightweight(submitted, |cfg| {
               cfg.set_plugin_setting(&plugin_id, &key, json_val);
               if !submitted || !is_wasm {
                  PLUGIN_SETTINGS_DIRTY.store(!submitted, Ordering::Release);
               }
            }) {
               if submitted {
                  if is_wasm {
                     crate::wasm_bridge::enqueue_sync_config(cfg_gen, Arc::new(cfg));
                  } else {
                     crate::plugins::apply_native_config(&cfg);
                     crate::wasm_bridge::enqueue_sync_config(cfg_gen, Arc::new(cfg));
                     crate::wallpaper::tell_theme_hook();
                  }
               }
            }
         }
      },
      InputField::ThemeParamText => {
         // Theme param commits are handled by `native_input::state` via
         // `commit_theme_param`, never passed through
         // `on_native_input_changed`.
      },
   }
}
