//! Typed plugin settings contract, reader trait, and safe clamping/validation
//! helpers.

#![forbid(unsafe_code)]

use crate::types::SettingDef;

/// Read-only view scoped strictly to the calling plugin's own settings
/// namespace.
pub trait SettingReader {
   fn get_bool(&self, key: &str) -> Option<bool>;
   fn get_string(&self, key: &str) -> Option<String>;
   fn get_number(&self, key: &str) -> Option<f64>;
}

/// Typed settings struct exposed through [`crate::Cx::settings`].
pub trait Settings: Sized {
   /// Returns the static schema emitted in [`crate::PluginManifest::settings`].
   fn schema() -> Vec<SettingDef>;

   /// Reads and validates every setting field from `reader`, falling back to
   /// defaults.
   fn load(reader: &dyn SettingReader) -> Self;
}

/// Marker settings type for plugins with zero configurable settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoSettings;

impl Settings for NoSettings {
   fn schema() -> Vec<SettingDef> {
      Vec::new()
   }

   fn load(_reader: &dyn SettingReader) -> Self {
      Self
   }
}

/// Reads a boolean setting, falling back to `default` when absent.
pub fn read_bool(reader: &dyn SettingReader, key: &str, default: bool) -> bool {
   reader.get_bool(key).unwrap_or(default)
}

/// Reads a string setting, falling back to `default` when absent.
pub fn read_string(reader: &dyn SettingReader, key: &str, default: &str) -> String {
   reader.get_string(key).unwrap_or_else(|| default.to_owned())
}

/// Clamps `value` to `min..=max`, substituting `default` for non-finite
/// numbers.
pub fn clamp_number(value: f64, default: f64, min: f64, max: f64) -> f64 {
   if !min.is_finite() || !max.is_finite() || min > max {
      return if value.is_finite() { value } else { default };
   }
   let candidate = if value.is_finite() { value } else { default };
   if candidate.is_finite() {
      candidate.clamp(min, max)
   } else {
      min
   }
}

/// Reads a numeric setting and clamps it into `min..=max`.
pub fn read_number(reader: &dyn SettingReader, key: &str, default: f64, min: f64, max: f64) -> f64 {
   let raw = reader.get_number(key).unwrap_or(default);
   clamp_number(raw, default, min, max)
}

/// Validates a select option against `options`, falling back to `default` when
/// unmatched.
pub fn validate_select(value: &str, default: &str, options: &[&str]) -> String {
   if options.contains(&value) {
      value.to_owned()
   } else {
      default.to_owned()
   }
}

/// Reads a select setting and validates it against `options`, falling back to
/// `default`.
pub fn read_select(
   reader: &dyn SettingReader,
   key: &str,
   default: &str,
   options: &[&str],
) -> String {
   match reader.get_string(key) {
      Some(value) => validate_select(&value, default, options),
      None => default.to_owned(),
   }
}
