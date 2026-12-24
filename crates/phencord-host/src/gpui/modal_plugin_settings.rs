//! Shared GPUI settings section renderer for built-in native and WASM plugins.

use phencord_common::PhencordConfig;

use super::{
   actions::Action,
   builder::Builder,
   chat_modal,
   raw_div::RawDiv,
   style::{
      BtnSize,
      BtnVariant,
   },
};

pub(super) enum SettingControlKind<'a> {
   Bool {
      default: bool,
   },
   Select {
      default: &'a str,
      options: Vec<(&'a str, &'a str)>,
   },
   String {
      default:     &'a str,
      placeholder: &'a str,
   },
   Number {
      default: f64,
      min:     f64,
      max:     f64,
      step:    f64,
      unit:    &'a str,
   },
}

pub(super) struct SettingControl<'a> {
   pub(super) key:              &'a str,
   pub(super) label:            &'a str,
   pub(super) description:      &'a str,
   pub(super) requires_restart: bool,
   pub(super) kind:             SettingControlKind<'a>,
}

impl<'a> From<&'a crate::plugins::api::SettingDef> for SettingControl<'a> {
   fn from(def: &'a crate::plugins::api::SettingDef) -> Self {
      use crate::plugins::api::SettingKind;
      let kind = match def.kind {
         SettingKind::Bool { default } => SettingControlKind::Bool { default },
         SettingKind::Select { default, options } => {
            SettingControlKind::Select {
               default,
               options: options.iter().map(|o| (o.value, o.label)).collect(),
            }
         },
         SettingKind::String {
            default,
            placeholder,
         } => {
            SettingControlKind::String {
               default,
               placeholder,
            }
         },
         SettingKind::Number {
            default,
            min,
            max,
            step,
            unit,
         } => {
            SettingControlKind::Number {
               default,
               min,
               max,
               step,
               unit,
            }
         },
      };
      Self {
         key: def.key,
         label: def.label,
         description: def.description,
         requires_restart: def.requires_restart,
         kind,
      }
   }
}

impl<'a> From<&'a phencord_sdk::types::SettingDef> for SettingControl<'a> {
   fn from(def: &'a phencord_sdk::types::SettingDef) -> Self {
      use phencord_sdk::types::SettingKind;
      let kind = match &def.kind {
         SettingKind::Bool(default) => SettingControlKind::Bool { default: *default },
         SettingKind::Select(spec) => {
            SettingControlKind::Select {
               default: spec.default_val.as_str(),
               options: spec
                  .options
                  .iter()
                  .map(|o| (o.value.as_str(), o.label.as_str()))
                  .collect(),
            }
         },
         SettingKind::String(spec) => {
            SettingControlKind::String {
               default:     spec.default_val.as_str(),
               placeholder: spec.placeholder.as_str(),
            }
         },
         SettingKind::Number(range) => {
            SettingControlKind::Number {
               default: range.default_val,
               min:     range.min,
               max:     range.max,
               step:    range.step,
               unit:    range.unit.as_str(),
            }
         },
      };
      Self {
         key: def.key.as_str(),
         label: def.label.as_str(),
         description: def.description.as_str(),
         requires_restart: def.requires_restart,
         kind,
      }
   }
}

pub(super) fn discrete_step_count(min: f64, max: f64, step: f64) -> usize {
   if step.is_finite() && step > 0.0 && max.is_finite() && min.is_finite() && max >= min {
      let raw_steps = (max - min) / step;
      if raw_steps.is_finite() && (0.0..=1_000_000.0).contains(&raw_steps) {
         return (raw_steps.round() as usize).saturating_add(1);
      }
   }
   0
}

pub(super) fn format_number_setting(v: f64) -> String {
   if v.fract().abs() < 1.0e-6 {
      format!("{}", v.round() as i64)
   } else {
      format!("{v:.2}")
         .trim_end_matches('0')
         .trim_end_matches('.')
         .to_owned()
   }
}

/// A setting that is not just a field, as in Vencord.
#[derive(Debug, PartialEq, Eq)]
enum Special {
   Hidden,
   Button(&'static str, chat_modal::Control),
}

/// `setting` returns the chosen value of a setting of the same plugin.
fn special<'a>(plugin_id: &str, key: &str, setting: impl Fn(&str) -> &'a str) -> Option<Special> {
   if plugin_id != "translate" {
      return None;
   }
   let is_hidden = match key {
      // They are in the window.
      "receivedInput" | "receivedOutput" | "sentInput" | "sentOutput" => true,
      "deeplApiKey" => !matches!(setting("service"), "deepl" | "deepl-pro"),
      "kagiSession" => setting("service") != "kagi",
      "manageTranslateSettings" => {
         return Some(Special::Button(
            "Customize translation languages & Auto-Translate",
            chat_modal::Control::OpenTranslate,
         ));
      },
      _ => false,
   };
   is_hidden.then_some(Special::Hidden)
}

/// Appends the Vencord-style `"Settings"` heading, typed controls, divider, and
/// `"Reset to Defaults"` button to a plugin modal body.
pub(super) fn append_plugin_settings_section(
   b: &Builder,
   mut body: RawDiv,
   cfg: &PhencordConfig,
   plugin_id: &str,
   controls: &[SettingControl<'_>],
) -> RawDiv {
   if controls.is_empty() {
      body = b.push_div(body, b.section_heading("Settings"));
      return b.push_div(body, b.muted_text("There are no settings for this plugin."));
   }

   body = b.push_div(body, b.section_heading("Settings"));
   for s in controls {
      match special(plugin_id, s.key, |key| {
         cfg.plugin_setting_str(plugin_id, key, "")
      }) {
         Some(Special::Hidden) => continue,
         Some(Special::Button(label, control)) => {
            let id = format!("pc-ps-{plugin_id}-{}", s.key);
            let action = Action::Chat(control);
            let button = b.button(&id, label, BtnVariant::Primary, BtnSize::Sm, action);
            body = b.push_div(body, b.push_button(b.h_row_auto(0.0, false), button));
            continue;
         },
         None => {},
      }
      let ctl_id = format!("pc-ps-{plugin_id}-{}", s.key);
      let desc_owned;
      let desc_str = if s.requires_restart {
         if s.description.is_empty() {
            "Requires restarting Discord to apply."
         } else {
            desc_owned = format!("{} (Requires restart)", s.description);
            desc_owned.as_str()
         }
      } else {
         s.description
      };
      match &s.kind {
         SettingControlKind::Bool { default } => {
            let cur = cfg.plugin_setting_bool(plugin_id, s.key, *default);
            body = b.push_div(
               body,
               b.switch_row(
                  &ctl_id,
                  s.label,
                  desc_str,
                  cur,
                  Action::TogglePluginSettingBool(plugin_id.to_owned(), s.key.to_owned()),
               ),
            );
         },
         SettingControlKind::Select { default, options } => {
            let cur_owned = match cfg
               .plugin_settings
               .get(plugin_id)
               .and_then(|m| m.get(s.key))
            {
               Some(serde_json::Value::String(v)) => v.clone(),
               Some(serde_json::Value::Number(n)) => n.to_string(),
               Some(serde_json::Value::Bool(v)) => v.to_string(),
               _ => (*default).to_owned(),
            };
            let mut sec = b.v_stack(6.0);
            sec = b.push_div(sec, b.card_title(s.label));
            if !desc_str.is_empty() {
               sec = b.push_div(sec, b.muted_text(desc_str));
            }
            let native_opts: Vec<(String, String)> = options
               .iter()
               .map(|(value, label)| ((*value).to_owned(), (*label).to_owned()))
               .collect();
            if let Some(sel) = b.native_select(
               &ctl_id,
               s.label,
               &cur_owned,
               &native_opts,
               Action::SelectPluginSetting(plugin_id.to_owned(), s.key.to_owned()),
            ) {
               sec = b.push_div(sec, sel);
            }
            body = b.push_div(body, sec);
         },
         SettingControlKind::String {
            default,
            placeholder,
         } => {
            let cur = cfg.plugin_setting_str(plugin_id, s.key, default);
            let mut sec = b.v_stack(6.0);
            sec = b.push_div(sec, b.card_title(s.label));
            if !desc_str.is_empty() {
               sec = b.push_div(sec, b.muted_text(desc_str));
            }
            let ph = if placeholder.is_empty() {
               s.label
            } else {
               placeholder
            };
            sec = b.push_div(sec, b.text_input_plugin_setting(plugin_id, s.key, cur, ph));
            body = b.push_div(body, sec);
         },
         SettingControlKind::Number {
            default,
            min,
            max,
            step,
            unit,
         } => {
            let cur = cfg
               .plugin_setting_f64(plugin_id, s.key, *default)
               .clamp(*min, *max);
            let mut sec = b.v_stack(6.0);
            sec = b.push_div(sec, b.card_title(s.label));
            if !desc_str.is_empty() {
               sec = b.push_div(sec, b.muted_text(desc_str));
            }
            let step_count = discrete_step_count(*min, *max, *step);
            if *step > 0.0 && (2..=21).contains(&step_count) {
               let cur_val = format_number_setting(cur);
               let opts: Vec<(String, String)> = (0..step_count)
                  .map(|i| {
                     let v = (*min + *step * i as f64).min(*max);
                     let raw = format_number_setting(v);
                     let lbl = if unit.is_empty() {
                        raw.clone()
                     } else {
                        format!("{raw}{unit}")
                     };
                     (raw, lbl)
                  })
                  .collect();
               if let Some(sel) = b.native_select(
                  &ctl_id,
                  s.label,
                  &cur_val,
                  &opts,
                  Action::SelectPluginSetting(plugin_id.to_owned(), s.key.to_owned()),
               ) {
                  sec = b.push_div(sec, sel);
               }
            } else {
               let cur_str = if cur.fract().abs() < 1.0e-6 {
                  format!("{}", cur.round() as i64)
               } else {
                  format!("{cur}")
               };
               let ph = if unit.is_empty() {
                  format!("{min}..{max}")
               } else {
                  format!("{min}..{max} {unit}")
               };
               sec = b.push_div(
                  sec,
                  b.text_input_plugin_setting(plugin_id, s.key, &cur_str, &ph),
               );
            }
            body = b.push_div(body, sec);
         },
      }
   }

   body = b.push_div(body, b.divider());
   let mut reset_row = b.h_row(10.0, true, false);
   reset_row = b.push_button(
      reset_row,
      b.button(
         &format!("pc-np-reset-{plugin_id}"),
         "Reset to Defaults",
         BtnVariant::CriticalPrimary,
         BtnSize::Sm,
         Action::ResetPluginSettings(plugin_id.to_owned()),
      ),
   );
   b.push_div(body, reset_row)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn translate_shows_what_the_service_needs() {
      let hidden = |service: &'static str| {
         ["sentOutput", "service", "deeplApiKey", "kagiSession"]
            .map(|key| special("translate", key, |_| service) == Some(Special::Hidden))
      };
      assert_eq!(hidden(""), [true, false, true, true]);
      assert_eq!(hidden("deepl-pro"), [true, false, false, true]);
      assert_eq!(hidden("kagi"), [true, false, true, false]);
      assert!(matches!(
         special("translate", "manageTranslateSettings", |_| ""),
         Some(Special::Button(..))
      ));
      assert_eq!(special("other", "sentOutput", |_| ""), None);
   }
}
