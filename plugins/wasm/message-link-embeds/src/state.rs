//! Settings schema, CSS generation, and pure message/date helpers for
//! `MessageLinkEmbeds`.

use phencord_sdk::{
   SelectChoice,
   SelectSpec,
   SettingDef,
   SettingKind,
   SettingReader,
   Settings,
   StringSpec,
   read_bool,
   read_string,
   validate_select,
};
use serde_json::Value;

const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
const MAX_ID_BYTES: usize = 64;

/// Active settings snapshot for `MessageLinkEmbeds`.
///
/// Manifest schema exposes the exact 4 native settings
/// (`messageBackgroundColor`, `listMode`, `idList`, `clearMessageCache`), while
/// `load()` also honors the optional legacy `automodEmbeds` override for
/// `dynamic_css` parity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageLinkEmbedsSettings {
   pub message_background_color: bool,
   pub list_mode:                String,
   pub id_list:                  String,
   pub clear_message_cache:      String,
   pub automod_embeds:           String,
}

impl Default for MessageLinkEmbedsSettings {
   fn default() -> Self {
      Self {
         message_background_color: false,
         list_mode:                "blacklist".to_owned(),
         id_list:                  String::new(),
         clear_message_cache:      String::new(),
         automod_embeds:           "never".to_owned(),
      }
   }
}

impl Settings for MessageLinkEmbedsSettings {
   fn schema() -> Vec<SettingDef> {
      vec![
            SettingDef {
                key: "messageBackgroundColor".to_owned(),
                label: "Message Background Color".to_owned(),
                description: "Make the stripe at the side of the preview gray instead of blue".to_owned(),
                kind: SettingKind::Bool(false),
                requires_restart: false,
            },
            SettingDef {
                key: "listMode".to_owned(),
                label: "List Mode".to_owned(),
                description: "Blacklist skips what is in ID List. Whitelist shows previews only for what is in it.".to_owned(),
                kind: SettingKind::Select(SelectSpec {
                    default_val: "blacklist".to_owned(),
                    options: vec![
                        SelectChoice {
                            label: "Blacklist".to_owned(),
                            value: "blacklist".to_owned(),
                        },
                        SelectChoice {
                            label: "Whitelist".to_owned(),
                            value: "whitelist".to_owned(),
                        },
                    ],
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "idList".to_owned(),
                label: "ID List".to_owned(),
                description: "IDs of servers, channels or people, separated by commas".to_owned(),
                kind: SettingKind::String(StringSpec {
                    default_val: String::new(),
                    placeholder: "guild_id, channel_id, user_id".to_owned(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "clearMessageCache".to_owned(),
                label: "Clear Message Cache".to_owned(),
                description: "Type anything here to forget the messages the plugin remembers".to_owned(),
                kind: SettingKind::String(StringSpec {
                    default_val: String::new(),
                    placeholder: "Set any text to clear cached message previews".to_owned(),
                }),
                requires_restart: false,
            },
        ]
   }

   fn load(reader: &dyn SettingReader) -> Self {
      let raw_mode = read_string(reader, "listMode", "blacklist");
      let list_mode = validate_select(&raw_mode, "blacklist", &["blacklist", "whitelist"]);
      let raw_automod = read_string(reader, "automodEmbeds", "never");
      let automod_embeds = validate_select(&raw_automod, "never", &["never", "prefer", "always"]);
      Self {
         message_background_color: read_bool(reader, "messageBackgroundColor", false),
         list_mode,
         id_list: read_string(reader, "idList", ""),
         clear_message_cache: read_string(reader, "clearMessageCache", ""),
         automod_embeds,
      }
   }
}

pub(crate) fn build_css(settings: &MessageLinkEmbedsSettings) -> String {
   let automod = match settings.automod_embeds.as_str() {
      "always" => "always",
      "prefer" => "prefer",
      _ => "never",
   };
   let bg = if settings.message_background_color {
      "var(--background-primary, #313338)"
   } else {
      "var(--background-secondary, #2b2d31)"
   };
   format!(
      ":root {{\n\
           --phencord-mle-bg: {bg};\n\
           --phencord-mle-mode: \"{automod}\";\n\
         }}\n\
         [class*=\"embedFull\"][data-phencord-mle=\"true\"] {{ background: {bg} !important; }}"
   )
}

pub(crate) fn is_snowflake(s: &str) -> bool {
   let len = s.len();
   (15..=22).contains(&len) && s.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn snowflake_timestamp_ms(id: &str) -> Option<u64> {
   let raw: u64 = id.trim().parse().ok()?;
   Some((raw >> 22) + DISCORD_EPOCH_MS)
}

/// Howard Hinnant's days-to-civil inverse formula (UTC Gregorian date).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
   let z = days_since_epoch + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097);
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let y = yoe + era * 400;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let d = doy - (153 * mp + 2) / 5 + 1;
   let m = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = if m <= 2 { y + 1 } else { y };
   (year, m as u32, d as u32)
}

pub(crate) fn format_iso8601_from_ms(ts_ms: u64) -> String {
   let secs = (ts_ms / 1000) as i64;
   let millis = ts_ms % 1000;
   let days = secs.div_euclid(86_400);
   let sod = secs.rem_euclid(86_400);
   let (year, month, day) = civil_from_days(days);
   let hour = sod / 3600;
   let min = (sod % 3600) / 60;
   let sec = sod % 60;
   format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}.{millis:03}Z")
}

pub(crate) fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
   if s.len() <= max_bytes {
      return s.to_owned();
   }
   let mut cut = max_bytes;
   while cut > 0 && !s.is_char_boundary(cut) {
      cut -= 1;
   }
   s[..cut].to_owned()
}

pub(crate) fn json_str_id(val: &Value) -> Option<String> {
   if let Some(s) = val.as_str() {
      if !s.is_empty() && s.len() <= MAX_ID_BYTES {
         return Some(s.to_owned());
      }
   } else if let Some(n) = val.as_u64() {
      return Some(n.to_string());
   }
   None
}

pub(crate) fn msg_author_id(msg: &Value) -> Option<String> {
   msg.get("author")
      .and_then(|a| a.get("id"))
      .and_then(json_str_id)
}

pub(crate) fn msg_author_name(msg: &Value) -> String {
   let Some(author) = msg.get("author") else {
      return "Unknown".to_owned();
   };
   author
      .get("global_name")
      .and_then(Value::as_str)
      .filter(|s| !s.is_empty())
      .or_else(|| {
         author
            .get("username")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
      })
      .unwrap_or("Unknown")
      .to_owned()
}

pub(crate) fn parse_id_list(raw: &str) -> Vec<&str> {
   raw.split(|c: char| c == ',' || c == ';' || c == '\n' || c.is_whitespace())
      .map(str::trim)
      .filter(|s| !s.is_empty())
      .collect()
}
