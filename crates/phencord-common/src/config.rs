use std::{
   collections::BTreeMap,
   fs::{
      self,
      OpenOptions,
   },
   io::Write as _,
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Mutex,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
   time::Duration,
};

use anyhow::{
   Context,
   Result,
};
use serde::{
   Deserialize,
   Serialize,
};

use crate::holiday::Holiday;

static CONFIG_SAVE_LOCK: Mutex<()> = Mutex::new(());
static CONFIG_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

const MAX_THEME_FILENAME_LEN: usize = 255;
const MAX_THEME_PARAM_KEY_LEN: usize = 64;
const MAX_THEME_PARAM_VALUE_LEN: usize = 512;
const MAX_THEME_PARAM_THEMES: usize = 64;
const MAX_THEME_PARAMS_PER_THEME: usize = 32;

/// Returns `true` when `name` is a plain filename without path separators,
/// drive/ADS colons, traversal segments, whitespace-only content, or ASCII
/// control characters.
pub fn is_safe_plain_filename(name: &str) -> bool {
   !name.trim().is_empty()
      && name.len() <= MAX_THEME_FILENAME_LEN
      && name != "."
      && !name.contains("..")
      && name
         .bytes()
         .all(|b| b >= 0x20 && b != 0x7F && b != b'/' && b != b'\\' && b != b':')
}

/// Returns `true` when `key` contains only ASCII alphanumeric characters, `-`,
/// or `_` and fits within the length cap.
pub fn is_safe_param_key(key: &str) -> bool {
   !key.is_empty()
      && key.len() <= MAX_THEME_PARAM_KEY_LEN
      && key
         .bytes()
         .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Returns `true` when `val` fits within the length cap and contains no NUL or
/// ASCII control characters.
pub fn is_safe_param_value(val: &str) -> bool {
   val.len() <= MAX_THEME_PARAM_VALUE_LEN && val.bytes().all(|b| b >= 0x20 && b != 0x7F)
}

#[path = "backdrop_config.rs"] mod backdrop_config;

pub use backdrop_config::{
   BackdropChange,
   BackdropConfig,
   BackdropFit,
   BackdropTweak,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelConfig {
   pub enabled: bool,
   pub port:    u16,
}

impl Default for PanelConfig {
   fn default() -> Self {
      Self {
         enabled: false,
         port:    37912,
      }
   }
}

/// Where updates come from.
pub const UPDATE_REPO: &str = "104316stu/phencord";
/// What this is a fork of. Its releases lack what the fork adds, so a copy that
/// was set up for them gets the ones of the fork.
const UPSTREAM_REPO: &str = "aerosstube/phencord";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateConfig {
   /// Automatically check for Phencord updates and Phoenix compatibility in
   /// background.
   pub auto_check:                bool,
   /// Hours between two of these checks while Discord stays open.
   pub check_every_hours:         u32,
   /// Show a bottom-right toast notification when an update is available.
   pub notify_on_update:          bool,
   /// GitHub repository slug (`owner/repo`) used for Releases checks.
   pub github_repo:               String,
   /// Release channel (`beta` or `nightly`).
   pub channel:                   String,
   /// Dismissed version tag so toast stays hidden until a newer release ships.
   pub dismissed_version:         Option<String>,
   /// SHA-256 of the last Discord Phoenix binary Phencord booted on (detects
   /// Discord updates).
   pub last_phoenix_sha:          Option<String>,
   /// Dismissed Discord Phoenix binary SHA-256 so post-update notices stay
   /// hidden until a patch ships.
   pub dismissed_phoenix_sha:     Option<String>,
   /// Dismissed upstream Discord Phoenix version so pre-update notices stay
   /// hidden until the next Discord build.
   pub dismissed_phoenix_version: Option<String>,
}

impl UpdateConfig {
   pub const MIN_CHECK_EVERY_HOURS: u32 = 1;
   pub const MAX_CHECK_EVERY_HOURS: u32 = 7 * 24;

   /// Clamps `check_every_hours` to the supported `1..=168` range.
   pub const fn clamp_check_every_hours(hours: u32) -> u32 {
      if hours < Self::MIN_CHECK_EVERY_HOURS {
         Self::MIN_CHECK_EVERY_HOURS
      } else if hours > Self::MAX_CHECK_EVERY_HOURS {
         Self::MAX_CHECK_EVERY_HOURS
      } else {
         hours
      }
   }

   /// Normalizes the configured release channel to `"beta"` or `"nightly"`
   /// (migrates legacy `"stable"` to `"beta"`).
   pub fn normalized_channel(&self) -> &'static str {
      match self.channel.trim().to_ascii_lowercase().as_str() {
         "nightly" | "canary" | "dev" => "nightly",
         _ => "beta",
      }
   }

   /// Time between two automatic checks, `None` when there are none.
   pub fn check_every(&self) -> Option<Duration> {
      const HOUR: u64 = 60 * 60;
      self.auto_check.then(|| {
         Duration::from_secs(
            u64::from(Self::clamp_check_every_hours(self.check_every_hours)) * HOUR,
         )
      })
   }
}

impl Default for UpdateConfig {
   fn default() -> Self {
      Self {
         auto_check:                true,
         check_every_hours:         1,
         notify_on_update:          true,
         github_repo:               UPDATE_REPO.to_owned(),
         channel:                   "beta".to_owned(),
         dismissed_version:         None,
         last_phoenix_sha:          None,
         dismissed_phoenix_sha:     None,
         dismissed_phoenix_version: None,
      }
   }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeNitroConfig {
   /// Master switch for the built-in FakeNitro plugin.
   pub enabled:                        bool,
   /// Send emoji that need Nitro, even where custom emoji are not allowed.
   pub enable_emoji_bypass:            bool,
   /// How large the emoji you send are, in pixels (16..=1024).
   pub emoji_size:                     u32,
   /// Show emoji sent this way like real ones, only on your screen.
   pub transform_emojis:               bool,
   /// Send stickers that need Nitro as pictures, where the channel allows them.
   pub enable_sticker_bypass:          bool,
   /// How large the stickers you send are, in pixels (16..=1024).
   pub sticker_size:                   u32,
   /// Show stickers sent this way like real ones, only on your screen.
   pub transform_stickers:             bool,
   /// Do both in messages with other text too.
   pub transform_compound_sentence:    bool,
   /// Share your screen in the quality that needs Nitro.
   pub enable_stream_quality_bypass:   bool,
   /// Hide the long address of the picture behind `hyperlink_text`.
   pub use_hyperlinks:                 bool,
   /// `{{NAME}}` becomes the name of the emoji, or the word sticker.
   pub hyperlink_text:                 String,
   /// Skip the warning in channels that show links without a picture.
   pub disable_embed_permission_check: bool,
   /// Unlock Nitro Client Themes and Custom Themes locally.
   pub enable_client_themes:           bool,
}

impl Default for FakeNitroConfig {
   fn default() -> Self {
      Self {
         enabled:                        true,
         enable_emoji_bypass:            true,
         emoji_size:                     48,
         transform_emojis:               true,
         enable_sticker_bypass:          true,
         sticker_size:                   160,
         transform_stickers:             true,
         transform_compound_sentence:    false,
         enable_stream_quality_bypass:   true,
         use_hyperlinks:                 true,
         hyperlink_text:                 "{{NAME}}".to_owned(),
         disable_embed_permission_check: false,
         enable_client_themes:           true,
      }
   }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhencordConfig {
   /// Apply custom QuickCSS (`quickcss.css`) on top of themes.
   pub custom_css_enabled:   bool,
   /// Active theme filename inside `themes/` (e.g. "phencord-glass.theme.css").
   pub active_theme:         Option<String>,
   /// Per-theme `@param` overrides (`theme_filename` -> `param_name` -> value).
   #[serde(default)]
   pub theme_params:         BTreeMap<String, BTreeMap<String, String>>,
   /// Direct URLs to online `.theme.css` files.
   pub online_themes:        Vec<String>,
   pub backdrop:             BackdropConfig,
   /// The user's changes to the wallpapers of themes, by theme file.
   #[serde(default)]
   pub theme_backdrops:      BTreeMap<String, BackdropTweak>,
   /// Whether the New Year's look was put on, and what was on before.
   #[serde(skip_serializing_if = "Holiday::is_unused")]
   pub holiday:              Holiday,
   /// Built-in native FakeNitro plugin configuration.
   pub fake_nitro:           FakeNitroConfig,
   /// Plugin ID -> enabled state.
   pub plugins:              BTreeMap<String, bool>,
   /// Per-plugin setting values (`plugin_id` -> `setting_key` -> JSON value).
   #[serde(default)]
   pub plugin_settings:      BTreeMap<String, BTreeMap<String, serde_json::Value>>,
   /// Plugin IDs pinned to the top of the Plugins list (Vencord Favorite star).
   #[serde(default)]
   pub favorite_plugins:     Vec<String>,
   /// Show Phencord's own loading step timings on the main Phencord settings
   /// tab.
   #[serde(default)]
   pub show_startup_timings: bool,
   pub panel:                PanelConfig,
   pub updates:              UpdateConfig,
   pub safe_mode:            bool,
}

impl Default for PhencordConfig {
   fn default() -> Self {
      let mut plugins = BTreeMap::new();
      plugins.insert("no-telemetry".to_owned(), true);
      plugins.insert("silent-typing".to_owned(), false);
      plugins.insert("message-logger".to_owned(), false);
      Self {
         custom_css_enabled: true,
         active_theme: None,
         theme_params: BTreeMap::new(),
         online_themes: Vec::new(),
         backdrop: BackdropConfig::default(),
         theme_backdrops: BTreeMap::new(),
         holiday: Holiday::default(),
         fake_nitro: FakeNitroConfig::default(),
         plugins,
         plugin_settings: BTreeMap::new(),
         favorite_plugins: Vec::new(),
         show_startup_timings: false,
         panel: PanelConfig::default(),
         updates: UpdateConfig::default(),
         safe_mode: false,
      }
   }
}

impl PhencordConfig {
   /// Changes the wallpaper of the theme that is on, or the wallpaper of plain
   /// Discord without one.
   pub fn change_backdrop(&mut self, change: BackdropChange) {
      let Some(theme) = &self.active_theme else {
         let backdrop = &mut self.backdrop;
         match change {
            BackdropChange::Shown(shown) => backdrop.enabled = shown,
            BackdropChange::Dim(dim) => backdrop.dim = dim,
            BackdropChange::SurfaceOpacity(opacity) => backdrop.surface_opacity = opacity,
            BackdropChange::Blur(blur) => backdrop.blur = blur,
            BackdropChange::Fit(fit) => backdrop.fit = fit,
            BackdropChange::Snow(snow) => backdrop.snow = snow,
            BackdropChange::LyingSnow(lying_snow) => backdrop.lying_snow = lying_snow,
         }
         return;
      };
      let tweak = self.theme_backdrops.entry(theme.clone()).or_default();
      match change {
         BackdropChange::Shown(shown) => tweak.shown = Some(shown),
         BackdropChange::Dim(dim) => tweak.dim = Some(dim),
         BackdropChange::SurfaceOpacity(opacity) => tweak.surface_opacity = Some(opacity),
         BackdropChange::Blur(blur) => tweak.blur = Some(blur),
         BackdropChange::Fit(fit) => tweak.fit = Some(fit),
         BackdropChange::Snow(snow) => tweak.snow = Some(snow),
         BackdropChange::LyingSnow(lying_snow) => tweak.lying_snow = Some(lying_snow),
      }
   }

   /// Sanitizes non-finite float values to defaults and clamps numeric settings
   /// to safe ranges.
   pub fn sanitize(&mut self) {
      self.backdrop.sanitize();
      self.holiday.sanitize();
      self.fake_nitro.emoji_size = self.fake_nitro.emoji_size.clamp(16, 1024);
      self.fake_nitro.sticker_size = self.fake_nitro.sticker_size.clamp(16, 1024);
      self.updates.check_every_hours =
         UpdateConfig::clamp_check_every_hours(self.updates.check_every_hours);
      self.updates.channel = self.updates.normalized_channel().to_owned();
      let repo = self.updates.github_repo.trim();
      let is_known = ["phencord/phencord", UPSTREAM_REPO]
         .into_iter()
         .any(|known| repo.eq_ignore_ascii_case(known));
      if repo.is_empty() || is_known {
         self.updates.github_repo = UpdateConfig::default().github_repo;
      } else if repo.len() != self.updates.github_repo.len() {
         self.updates.github_repo = repo.to_owned();
      }
      if self
         .active_theme
         .as_deref()
         .is_some_and(|s| !is_safe_plain_filename(s))
      {
         self.active_theme = None;
      }
      let mut kept_backdrops = 0usize;
      self.theme_backdrops.retain(|theme, tweak| {
         tweak.sanitize();
         let keep = kept_backdrops < MAX_THEME_PARAM_THEMES
            && is_safe_plain_filename(theme)
            && *tweak != BackdropTweak::default();
         kept_backdrops += usize::from(keep);
         keep
      });
      let mut kept_themes = 0usize;
      self.theme_params.retain(|theme, params| {
         if kept_themes >= MAX_THEME_PARAM_THEMES || !is_safe_plain_filename(theme) {
            return false;
         }
         let mut kept_params = 0usize;
         params.retain(|key, val| {
            if kept_params >= MAX_THEME_PARAMS_PER_THEME
               || !is_safe_param_key(key)
               || !is_safe_param_value(val)
            {
               return false;
            }
            kept_params += 1;
            true
         });
         if params.is_empty() {
            return false;
         }
         kept_themes += 1;
         true
      });
   }

   /// Applies backwards-compatible migrations that require knowing which JSON
   /// keys were explicitly present.
   pub fn migrate_legacy_from_json(&mut self, value: &serde_json::Value) {
      if value.get("show_startup_timings").is_none()
         && self.plugins.get("startupTimings") == Some(&true)
      {
         self.show_startup_timings = true;
      }
   }

   pub fn load_or_default(path: &Path) -> Result<Self> {
      if !path.exists() {
         return Ok(Self::default());
      }
      let raw = fs::read_to_string(path)
         .with_context(|| format!("failed to read config {}", path.display()))?;
      let value: serde_json::Value = serde_json::from_str(&raw)
         .with_context(|| format!("failed to parse config {}", path.display()))?;
      let mut parsed: Self = serde_json::from_value(value.clone())
         .with_context(|| format!("failed to parse config {}", path.display()))?;
      parsed.migrate_legacy_from_json(&value);
      parsed.sanitize();
      Ok(parsed)
   }

   pub fn save(&self, path: &Path) -> Result<()> {
      let _guard = CONFIG_SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
      let parent_dir = path.parent().filter(|p| !p.as_os_str().is_empty());
      if let Some(parent) = parent_dir {
         fs::create_dir_all(parent)?;
      }

      let mut payload = serde_json::to_string_pretty(self)?;
      payload.push('\n');

      let pid = std::process::id();
      let seq = CONFIG_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
      let tmp_name = format!("config.{pid}.{seq}.tmp");
      let tmp = match parent_dir {
         Some(parent) => parent.join(&tmp_name),
         None => PathBuf::from(&tmp_name),
      };

      let write_res = (|| -> Result<()> {
         let mut opts = OpenOptions::new();
         opts.write(true).create_new(true);
         #[cfg(unix)]
         {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
         }
         let mut file = opts
            .open(&tmp)
            .with_context(|| format!("failed to create temp config {}", tmp.display()))?;
         file
            .write_all(payload.as_bytes())
            .with_context(|| format!("failed to write temp config {}", tmp.display()))?;
         file
            .sync_all()
            .with_context(|| format!("failed to sync temp config {}", tmp.display()))?;
         #[cfg(unix)]
         {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).with_context(|| {
               format!("failed to set permissions on temp config {}", tmp.display())
            })?;
         }
         Ok(())
      })();

      if let Err(err) = write_res {
         let _ = fs::remove_file(&tmp);
         return Err(err);
      }

      if let Err(err) = fs::rename(&tmp, path) {
         let _ = fs::remove_file(&tmp);
         return Err(err).with_context(|| format!("failed to replace config {}", path.display()));
      }

      Ok(())
   }

   /// Looks up a plugin setting value, falling back to legacy IDs for
   /// `noTrack`.
   pub fn plugin_setting_value(&self, plugin_id: &str, key: &str) -> Option<&serde_json::Value> {
      if let Some(val) = self.plugin_settings.get(plugin_id).and_then(|m| m.get(key)) {
         return Some(val);
      }
      if matches!(plugin_id, "noTrack" | "_core/noTrack" | "no-telemetry") {
         for alias in ["noTrack", "_core/noTrack", "no-telemetry"] {
            if alias != plugin_id {
               if let Some(val) = self.plugin_settings.get(alias).and_then(|m| m.get(key)) {
                  return Some(val);
               }
            }
         }
      }
      None
   }

   pub fn plugin_setting_bool(&self, plugin_id: &str, key: &str, default: bool) -> bool {
      self
         .plugin_setting_value(plugin_id, key)
         .and_then(|v| v.as_bool())
         .unwrap_or(default)
   }

   pub fn plugin_setting_str<'a>(
      &'a self,
      plugin_id: &str,
      key: &str,
      default: &'a str,
   ) -> &'a str {
      self
         .plugin_setting_value(plugin_id, key)
         .and_then(|v| v.as_str())
         .unwrap_or(default)
   }

   pub fn plugin_setting_f64(&self, plugin_id: &str, key: &str, default: f64) -> f64 {
      self
         .plugin_setting_value(plugin_id, key)
         .and_then(|v| v.as_f64())
         .unwrap_or(default)
   }

   pub fn set_plugin_setting(&mut self, plugin_id: &str, key: &str, value: serde_json::Value) {
      self
         .plugin_settings
         .entry(plugin_id.to_owned())
         .or_default()
         .insert(key.to_owned(), value);
   }

   pub fn reset_plugin_settings(&mut self, plugin_id: &str) {
      self.plugin_settings.remove(plugin_id);
      if plugin_id == "noTrack" {
         self.plugin_settings.remove("_core/noTrack");
         self.plugin_settings.remove("no-telemetry");
      }
   }

   pub fn theme_param(&self, theme_file: &str, name: &str) -> Option<&str> {
      self
         .theme_params
         .get(theme_file)
         .and_then(|m| m.get(name))
         .map(String::as_str)
   }

   pub fn set_theme_param(&mut self, theme_file: &str, name: &str, value: String) {
      if !is_safe_plain_filename(theme_file)
         || !is_safe_param_key(name)
         || !is_safe_param_value(&value)
      {
         return;
      }
      if !self.theme_params.contains_key(theme_file)
         && self.theme_params.len() >= MAX_THEME_PARAM_THEMES
      {
         return;
      }
      let params = self.theme_params.entry(theme_file.to_owned()).or_default();
      if !params.contains_key(name) && params.len() >= MAX_THEME_PARAMS_PER_THEME {
         return;
      }
      params.insert(name.to_owned(), value);
   }

   pub fn reset_theme_params(&mut self, theme_file: &str) {
      self.theme_params.remove(theme_file);
   }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
