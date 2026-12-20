//! Lock-free UI snapshot cache, unified setting schema lookup, and health
//! fingerprinting for WASM plugins.
//!
//! Browsing the Plugins tab or opening a WASM plugin modal reads only an
//! immutable `Arc<WasmUiSnapshot>` — zero `BRIDGE` locking, zero disk I/O, and
//! zero Wasmtime initialization.

#![forbid(unsafe_code)]

use std::{
   collections::HashSet,
   hash::{
      Hash,
      Hasher,
   },
   path::PathBuf,
   sync::{
      Arc,
      LazyLock,
      PoisonError,
      RwLock,
   },
};

use phencord_common::PhencordConfig;
use phencord_sdk::types::Grant;
use phencord_wasm_host::{
   DiscoveredPlugin,
   HostInitError,
   PluginHealth,
   WasmPluginHost,
   truncate_utf8,
};

use super::is_shadow_forbidden;

/// Maximum UTF-8 byte length stored for dynamic rejection or breaker error
/// messages so interned GPUI strings stay bounded and safe for `INTERNED`.
pub(crate) const MAX_REASON_BYTES: usize = 200;

/// Concise UI-safe summary of a `.wasm` file rejected during discovery or
/// shadow policy checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RejectedWasmFile {
   pub(crate) file_name: String,
   pub(crate) reason:    String,
}

/// Pure-data UI snapshot of discovered WASM plugins and scan rejections.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct WasmUiSnapshot {
   pub(crate) plugins:       Vec<DiscoveredPlugin>,
   pub(crate) rejected:      Vec<RejectedWasmFile>,
   pub(crate) shadowed:      HashSet<String>,
   pub(crate) engine_active: bool,
}

/// Unified native/WASM setting metadata used by GPUI input, select, and focus
/// handlers so numeric settings always save as JSON numbers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SettingValueMeta {
   Bool(bool),
   String(String),
   Select(String),
   Number {
      default: f64,
      min:     f64,
      max:     f64,
   },
}

static UI_SNAPSHOT: LazyLock<RwLock<Arc<WasmUiSnapshot>>> =
   LazyLock::new(|| RwLock::new(Arc::new(WasmUiSnapshot::default())));

/// Truncates `reason` to at most `max_bytes` UTF-8 bytes on a char boundary,
/// normalizing newlines to spaces and appending `"..."` when truncated.
pub(crate) fn truncate_reason_to(reason: &str, max_bytes: usize) -> String {
   let normalized = reason.replace(['\r', '\n'], " ");
   let trimmed = normalized.trim();
   if trimmed.len() <= max_bytes {
      return trimmed.to_owned();
   }
   let prefix = truncate_utf8(trimmed, max_bytes.saturating_sub(3));
   format!("{prefix}...")
}

/// Truncates `reason` to at most [`MAX_REASON_BYTES`] UTF-8 bytes on a char
/// boundary, normalizing newlines to spaces for clean single-line rendering.
pub(crate) fn truncate_reason(reason: &str) -> String {
   truncate_reason_to(reason, MAX_REASON_BYTES)
}

/// Builds a `RejectedWasmFile` list from raw `scan_dir` rejections.
pub(crate) fn format_scan_rejections(
   rejected: &[(PathBuf, HostInitError)],
) -> Vec<RejectedWasmFile> {
   rejected
      .iter()
      .map(|(path, err)| {
         let raw_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.wasm");
         RejectedWasmFile {
            file_name: truncate_reason(raw_name),
            reason:    truncate_reason(&err.to_string()),
         }
      })
      .collect()
}

/// Projects `host` plus cached scan rejections into a pure-data
/// [`WasmUiSnapshot`], moving forbidden-shadow plugins into `rejected`.
pub(crate) fn build_ui_snapshot(
   host: &WasmPluginHost,
   scan_rejected: &[RejectedWasmFile],
   shadowed: &HashSet<String>,
) -> WasmUiSnapshot {
   let mut plugins = Vec::new();
   let mut rejected = scan_rejected.to_vec();

   for mut entry in host.discovered_plugins() {
      if is_shadow_forbidden(&entry.manifest.id) {
         let raw_name = entry
            .file_name
            .unwrap_or_else(|| format!("{}.wasm", entry.manifest.id));
         rejected.push(RejectedWasmFile {
            file_name: truncate_reason(&raw_name),
            reason:    truncate_reason(
               "Cannot override required, core, or FakeNitro built-in plugin",
            ),
         });
         continue;
      }
      if let PluginHealth::Tripped { reason } = &mut entry.health {
         *reason = truncate_reason(reason);
      }
      plugins.push(entry);
   }

   WasmUiSnapshot {
      plugins,
      rejected,
      shadowed: shadowed.clone(),
      engine_active: host.has_engine(),
   }
}

/// Publishes `next` into the cached snapshot and returns `true` if contents
/// changed.
pub(crate) fn publish_ui_snapshot(next: WasmUiSnapshot) -> bool {
   let mut guard = UI_SNAPSHOT.write().unwrap_or_else(PoisonError::into_inner);
   if **guard == next {
      return false;
   }
   *guard = Arc::new(next);
   true
}

/// Resets the UI snapshot cache to empty.
pub(crate) fn clear_ui_snapshot() {
   let mut guard = UI_SNAPSHOT.write().unwrap_or_else(PoisonError::into_inner);
   if !guard.plugins.is_empty()
      || !guard.rejected.is_empty()
      || !guard.shadowed.is_empty()
      || guard.engine_active
   {
      *guard = Arc::new(WasmUiSnapshot::default());
   }
}

/// Reads the cached immutable [`WasmUiSnapshot`] without locking `BRIDGE`,
/// touching disk, or initializing Wasmtime.
pub(crate) fn ui_snapshot() -> Arc<WasmUiSnapshot> {
   Arc::clone(&UI_SNAPSHOT.read().unwrap_or_else(PoisonError::into_inner))
}

/// Finds a discovered WASM plugin inside the cached snapshot by exact ID or
/// canonical plugin ID alias.
pub(crate) fn find_wasm_plugin(id: &str) -> Option<DiscoveredPlugin> {
   let snap = ui_snapshot();
   if let Some(exact) = snap.plugins.iter().find(|p| p.manifest.id == id) {
      return Some(exact.clone());
   }
   let cid = crate::plugins::canonical_plugin_id(id);
   snap
      .plugins
      .iter()
      .find(|p| crate::plugins::canonical_plugin_id(&p.manifest.id) == cid)
      .cloned()
}

/// Returns whether a discovered WASM plugin is explicitly enabled in `cfg`.
/// Checks the exact ID, its canonical ID, and any legacy aliases (e.g.
/// `no-telemetry` / `_core/noTrack` for `noTrack`).
///
/// Never trusts `manifest.default_enabled`.
pub(crate) fn is_wasm_enabled(cfg: &PhencordConfig, plugin_id: &str) -> bool {
   if let Some(&v) = cfg.plugins.get(plugin_id) {
      return v;
   }
   let cid = crate::plugins::canonical_plugin_id(plugin_id);
   if let Some(&v) = cfg.plugins.get(cid) {
      return v;
   }
   for &alias in crate::plugins::legacy_aliases(cid) {
      if let Some(&v) = cfg.plugins.get(alias) {
         return v;
      }
   }
   false
}

/// Resolves setting metadata checking discovered WASM manifests first (so
/// shadowing WASM plugins use their own schema), then falling back to built-in
/// native specs.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn find_setting_meta(plugin_id: &str, key: &str) -> Option<SettingValueMeta> {
   if let Some(wasm) = find_wasm_plugin(plugin_id) {
      let def = wasm.manifest.settings.iter().find(|s| s.key == key)?;
      return Some(match &def.kind {
         phencord_sdk::types::SettingKind::Bool(default) => SettingValueMeta::Bool(*default),
         phencord_sdk::types::SettingKind::String(spec) => {
            SettingValueMeta::String(spec.default_val.clone())
         },
         phencord_sdk::types::SettingKind::Select(spec) => {
            SettingValueMeta::Select(spec.default_val.clone())
         },
         phencord_sdk::types::SettingKind::Number(range) => {
            SettingValueMeta::Number {
               default: range.default_val,
               min:     range.min,
               max:     range.max,
            }
         },
      });
   }

   let spec = crate::plugins::find_spec(plugin_id)?;
   let def = spec.settings.iter().find(|s| s.key == key)?;
   Some(match def.kind {
      crate::plugins::api::SettingKind::Bool { default } => SettingValueMeta::Bool(default),
      crate::plugins::api::SettingKind::String { default, .. } => {
         SettingValueMeta::String(default.to_owned())
      },
      crate::plugins::api::SettingKind::Select { default, .. } => {
         SettingValueMeta::Select(default.to_owned())
      },
      crate::plugins::api::SettingKind::Number {
         default, min, max, ..
      } => SettingValueMeta::Number { default, min, max },
   })
}

/// Lightweight FNV-1a hasher to avoid allocating while fingerprinting slot
/// health transitions after event dispatches.
struct FnvHasher(u64);

impl FnvHasher {
   const fn new() -> Self {
      Self(0xCBF2_9CE4_8422_2325)
   }
}

impl Hasher for FnvHasher {
   fn finish(&self) -> u64 {
      self.0
   }

   fn write(&mut self, bytes: &[u8]) {
      for &b in bytes {
         self.0 ^= u64::from(b);
         self.0 = self.0.wrapping_mul(0x0100_0000_01B3);
      }
   }
}

/// Computes a fingerprint over non-forbidden `DynamicTheme` slots so theme
/// repaints fire only when a dynamic-theme plugin changes live status.
pub(super) fn host_dynamic_theme_fingerprint(host: &WasmPluginHost) -> u64 {
   let mut theme = FnvHasher::new();

   for m in host.discovered_manifests() {
      if is_shadow_forbidden(&m.id) || !m.needs.contains(&Grant::DynamicTheme) {
         continue;
      }
      let active = host.is_active(&m.id);
      let theme_live = active || matches!(host.plugin_health(&m.id), PluginHealth::NeedsRestart);
      m.id.hash(&mut theme);
      theme_live.hash(&mut theme);
   }

   theme.finish()
}

#[cfg(test)]
pub(crate) fn set_ui_snapshot_for_tests(snapshot: WasmUiSnapshot) {
   *UI_SNAPSHOT.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(snapshot);
}
