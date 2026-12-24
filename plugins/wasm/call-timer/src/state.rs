//! Settings schema, duration formatting, CSS generation, and gateway payload
//! for `CallTimer`.

use phencord_sdk::{
   SelectChoice,
   SelectSpec,
   SettingDef,
   SettingKind,
   SettingReader,
   Settings,
   deserialize_opt_id,
   read_bool,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct VoiceStateUpdatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub user_id:    Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub channel_id: Option<String>,
   /// Unix time in seconds. Ignored when it is anything else.
   #[serde(default)]
   connected_at:   Value,
}

impl VoiceStateUpdatePayload {
   /// Unix time in milliseconds at which the user joined.
   pub(crate) fn connected_ms(&self) -> Option<u64> {
      /// Above this it is not in seconds.
      const MAX_SECONDS: u64 = 100_000_000_000;
      let at = self
         .connected_at
         .as_u64()
         .or_else(|| self.connected_at.as_str()?.parse().ok())
         .filter(|&at| at > 0)?;
      Some(if at > MAX_SECONDS { at } else { at * 1_000 })
   }
}

/// Vencord `CallTimer` display formats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CallTimerFormat {
   #[default]
   Stopwatch,
   Human,
}

impl CallTimerFormat {
   pub fn from_setting(raw: &str) -> Self {
      if raw.trim().eq_ignore_ascii_case("human") {
         Self::Human
      } else {
         Self::Stopwatch
      }
   }

   pub const fn as_str(self) -> &'static str {
      match self {
         Self::Stopwatch => "stopwatch",
         Self::Human => "human",
      }
   }
}

/// Active settings snapshot for `CallTimer`.
///
/// Manifest schema exposes the exact 2 Vencord settings (`format`,
/// `showInHoverCard`), while `load()` also honors the optional `trackSelf`
/// override defaulting to `true`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallTimerSettings {
   pub format:             CallTimerFormat,
   pub show_in_hover_card: bool,
   pub track_self:         bool,
}

impl Default for CallTimerSettings {
   fn default() -> Self {
      Self {
         format:             CallTimerFormat::Stopwatch,
         show_in_hover_card: true,
         track_self:         true,
      }
   }
}

impl Settings for CallTimerSettings {
   fn schema() -> Vec<SettingDef> {
      vec![
         SettingDef {
            key:              "format".to_owned(),
            label:            "Format".to_owned(),
            description:      "The timer format. This can be any valid moment.js format".to_owned(),
            kind:             SettingKind::Select(SelectSpec {
               default_val: "stopwatch".to_owned(),
               options:     vec![
                  SelectChoice {
                     label: "30d 23:00:42".to_owned(),
                     value: "stopwatch".to_owned(),
                  },
                  SelectChoice {
                     label: "30d 23h 00m 42s".to_owned(),
                     value: "human".to_owned(),
                  },
               ],
            }),
            requires_restart: false,
         },
         SettingDef {
            key:              "showInHoverCard".to_owned(),
            label:            "Show In Hover Card".to_owned(),
            description:
               "Show how long a user has been connected when hovering over them in a voice channel"
                  .to_owned(),
            kind:             SettingKind::Bool(true),
            requires_restart: false,
         },
      ]
   }

   fn load(reader: &dyn SettingReader) -> Self {
      let format = reader
         .get_string("format")
         .map_or(CallTimerFormat::Stopwatch, |raw| {
            CallTimerFormat::from_setting(&raw)
         });
      Self {
         format,
         show_in_hover_card: read_bool(reader, "showInHoverCard", true),
         track_self: read_bool(reader, "trackSelf", true),
      }
   }
}

/// Formats an elapsed voice call duration in milliseconds using Vencord's
/// `"stopwatch"` (`HH:MM:SS` / `Xd HH:MM:SS`) or `"human"` (`1h 2m 3s` / `30d
/// 23h 0m 42s`) format.
pub fn format_call_duration(elapsed_ms: u64, format: CallTimerFormat) -> String {
   let total_secs = elapsed_ms / 1_000;
   let days = total_secs / 86_400;
   let hours = (total_secs % 86_400) / 3_600;
   let minutes = (total_secs % 3_600) / 60;
   let seconds = total_secs % 60;

   match format {
      CallTimerFormat::Stopwatch => {
         if days > 0 {
            format!("{days}d {hours:02}:{minutes:02}:{seconds:02}")
         } else {
            format!("{hours:02}:{minutes:02}:{seconds:02}")
         }
      },
      CallTimerFormat::Human => {
         let mut parts = Vec::with_capacity(4);
         if days > 0 {
            parts.push(format!("{days}d"));
         }
         if hours > 0 || days > 0 {
            parts.push(format!("{hours}h"));
         }
         if minutes > 0 || hours > 0 || days > 0 {
            parts.push(format!("{minutes}m"));
         }
         parts.push(format!("{seconds}s"));
         parts.join(" ")
      },
   }
}

pub(crate) fn build_css(settings: CallTimerSettings) -> String {
   let sample = format_call_duration(0, settings.format);
   let hover_display = if settings.show_in_hover_card {
      "inline-flex"
   } else {
      "none !important"
   };
   format!(
      ":root {{\n\
           --phencord-call-timer-format: \"{fmt}\";\n\
           --phencord-call-timer-zero: \"{sample}\";\n\
           --phencord-call-timer-track-self: {track_self};\n\
         }}\n\
         .vc-call-timer {{\n\
           font-variant-numeric: tabular-nums;\n\
           white-space: nowrap;\n\
         }}\n\
         .vc-call-timer-hover {{\n\
           display: {hover_display};\n\
         }}\n",
      fmt = settings.format.as_str(),
      track_self = u8::from(settings.track_self),
   )
}
