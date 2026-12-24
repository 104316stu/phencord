//! Diffs per-plugin JSON settings snapshots into typed [`SettingValue`]
//! updates.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   io::{
      self,
      Write,
   },
   mem::discriminant,
};

use phencord_common::PhencordConfig;
use phencord_sdk::types::{
   SettingDef,
   SettingKind,
   SettingValue,
};
use serde_json::Value;

/// Maximum serialized byte size allowed for JSON object/array plugin settings.
pub(super) const MAX_SETTING_JSON_BYTES: usize = 64 * 1024;

struct BoundedWriter {
   buf:      Vec<u8>,
   limit:    usize,
   exceeded: bool,
}

impl Write for BoundedWriter {
   fn write(&mut self, data: &[u8]) -> io::Result<usize> {
      if self.buf.len().saturating_add(data.len()) > self.limit {
         self.exceeded = true;
         return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "setting JSON exceeded byte cap",
         ));
      }
      self.buf.extend_from_slice(data);
      Ok(data.len())
   }

   fn flush(&mut self) -> io::Result<()> {
      Ok(())
   }
}

/// Serializes a JSON value without unbounded allocation, returning `None` if
/// the output exceeds [`MAX_SETTING_JSON_BYTES`].
pub(super) fn serialize_setting_json_bounded(val: &Value) -> Option<String> {
   let mut writer = BoundedWriter {
      buf:      Vec::new(),
      limit:    MAX_SETTING_JSON_BYTES,
      exceeded: false,
   };
   if let Err(err) = serde_json::to_writer(&mut writer, val) {
      if writer.exceeded {
         log::warn!("wasm_plugins: JSON setting exceeded {MAX_SETTING_JSON_BYTES} bytes, omitting");
      } else {
         log::warn!("wasm_plugins: failed to serialize JSON setting: {err}");
      }
      return None;
   }
   String::from_utf8(writer.buf).ok()
}

fn json_to_setting_value(val: &Value) -> Option<SettingValue> {
   match val {
      Value::Bool(b) => Some(SettingValue::Bool(*b)),
      Value::String(s) => Some(SettingValue::String(s.clone())),
      Value::Number(n) => {
         n.as_f64()
            .filter(|v| v.is_finite())
            .map(SettingValue::Number)
      },
      Value::Object(_) | Value::Array(_) => {
         serialize_setting_json_bounded(val).map(SettingValue::String)
      },
      _ => None,
   }
}

fn default_setting_value(def: &SettingDef) -> SettingValue {
   match &def.kind {
      SettingKind::Bool(b) => SettingValue::Bool(*b),
      SettingKind::String(spec) => SettingValue::String(spec.default_val.clone()),
      SettingKind::Select(spec) => SettingValue::String(spec.default_val.clone()),
      SettingKind::Number(range) => SettingValue::Number(range.default_val),
   }
}

/// Computes `(key, next_value)` pairs for settings of `plugin_id` that changed
/// between `prev` and `next`, mapping removed keys back to their manifest
/// defaults.
pub(crate) fn diff_plugin_settings(
   prev: &PhencordConfig,
   next: &PhencordConfig,
   plugin_id: &str,
   defs: &[SettingDef],
) -> Vec<(String, SettingValue)> {
   let group = if matches!(plugin_id, "noTrack" | "_core/noTrack" | "no-telemetry") {
      &["noTrack", "_core/noTrack", "no-telemetry"][..]
   } else {
      std::slice::from_ref(&plugin_id)
   };
   if group
      .iter()
      .all(|id| prev.plugin_settings.get(*id) == next.plugin_settings.get(*id))
   {
      return Vec::new();
   }

   let mut keys: BTreeSet<&str> = BTreeSet::new();
   for id in group {
      for cfg in [prev, next] {
         if let Some(m) = cfg.plugin_settings.get(*id) {
            keys.extend(m.keys().map(String::as_str));
         }
      }
   }
   for def in defs {
      keys.insert(def.key.as_str());
   }

   let mut changed = Vec::new();
   for key in keys {
      let old_val = prev.plugin_setting_value(plugin_id, key);
      let new_val = next.plugin_setting_value(plugin_id, key);
      if old_val == new_val {
         continue;
      }
      let converted = match new_val {
         Some(v) => json_to_setting_value(v),
         None => {
            defs
               .iter()
               .find(|d| d.key == key)
               .map(default_setting_value)
         },
      };
      if let Some(sv) = converted {
         changed.push((key.to_owned(), sv));
      }
   }
   changed
}

/// What the plugin sees for `def`: the default also in place of a value of
/// another type.
pub(super) fn setting_value(
   cfg: &PhencordConfig,
   plugin_id: &str,
   def: &SettingDef,
) -> SettingValue {
   let default = default_setting_value(def);
   cfg.plugin_setting_value(plugin_id, &def.key)
      .and_then(json_to_setting_value)
      .filter(|value| discriminant(value) == discriminant(&default))
      .unwrap_or(default)
}
