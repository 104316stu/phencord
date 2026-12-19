//! Sensitive JSON redactor, key sorter, settings schema, and CSS builder for `viewRaw`.

#![forbid(unsafe_code)]

use phencord_sdk::Settings;
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ViewRawSettings {
    #[setting(
        key = "clickMethod",
        label = "Click Method",
        description = "Change the button to view the raw content/data of any message.",
        default = "Left",
        options = [
            ("Left Click to view the raw content.", "Left"),
            ("Right click to view the raw content.", "Right"),
        ]
    )]
    pub click_method: String,
    #[setting(
        key = "messageContextMenu",
        label = "Message Context Menu",
        description = "Show in message context menu",
        default = false
    )]
    pub message_context_menu: bool,
    #[setting(
        key = "sortKeys",
        label = "Sort Keys",
        description = "Alphabetically sort the keys of the raw data.",
        default = true
    )]
    pub sort_keys: bool,
    #[setting(
        key = "stripSensitiveData",
        label = "Strip Sensitive Data",
        description = "Remove sensitive data from the raw data, such as your email and phone number.",
        default = true
    )]
    pub strip_sensitive_data: bool,
    #[setting(
        key = "showRawMessage",
        label = "Show Raw Message",
        description = "Allow viewing raw JSON data of messages",
        default = true
    )]
    pub show_raw_message: bool,
    #[setting(
        key = "showRawGuild",
        label = "Show Raw Guild",
        description = "Allow viewing raw JSON data of servers",
        default = true
    )]
    pub show_raw_guild: bool,
    #[setting(
        key = "showRawUser",
        label = "Show Raw User",
        description = "Allow viewing raw JSON data of users",
        default = true
    )]
    pub show_raw_user: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawInspectKind {
    Message,
    Guild,
    User,
}

fn is_sensitive_json_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "email"
            | "phone"
            | "token"
            | "access_token"
            | "refresh_token"
            | "webhook_token"
            | "authorization"
            | "cookie"
            | "cookies"
            | "session_id"
            | "backup_codes"
            | "totp"
            | "billing"
            | "payment"
            | "password"
            | "secret"
            | "mfa_enabled"
            | "authenticator_types"
            | "personal_connection_id"
            | "analytics_token"
            | "ip"
    )
}

pub fn strip_sensitive_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if !is_sensitive_json_key(k) {
                    out.insert(k.clone(), strip_sensitive_json(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(strip_sensitive_json).collect()),
        other => other.clone(),
    }
}

pub fn sort_json_keys(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for k in keys {
                if let Some(v) = map.get(k) {
                    out.insert(k.clone(), sort_json_keys(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(sort_json_keys).collect()),
        other => other.clone(),
    }
}

fn transform_json_owned(value: Value, sort_keys: bool, strip_sensitive: bool) -> Value {
    match value {
        Value::Object(map) => {
            let mut items: Vec<(String, Value)> = map
                .into_iter()
                .filter(|(k, _)| !strip_sensitive || !is_sensitive_json_key(k))
                .map(|(k, v)| (k, transform_json_owned(v, sort_keys, strip_sensitive)))
                .collect();
            if sort_keys {
                items.sort_by(|(a, _), (b, _)| a.cmp(b));
            }
            let mut out = Map::with_capacity(items.len());
            for (k, v) in items {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(
            arr.into_iter()
                .map(|v| transform_json_owned(v, sort_keys, strip_sensitive))
                .collect(),
        ),
        other => other,
    }
}

fn transform_json_ref(value: &Value, sort_keys: bool, strip_sensitive: bool) -> Value {
    match value {
        Value::Object(map) => {
            let mut items: Vec<(&str, &Value)> = map
                .iter()
                .filter(|(k, _)| !strip_sensitive || !is_sensitive_json_key(k))
                .map(|(k, v)| (k.as_str(), v))
                .collect();
            if sort_keys {
                items.sort_by_key(|(a, _)| *a);
            }
            let mut out = Map::with_capacity(items.len());
            for (k, v) in items {
                out.insert(k.to_owned(), transform_json_ref(v, sort_keys, strip_sensitive));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|v| transform_json_ref(v, sort_keys, strip_sensitive))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub(crate) fn format_raw_json_owned(
    value: Value,
    sort_keys: bool,
    strip_sensitive: bool,
) -> String {
    let processed = transform_json_owned(value, sort_keys, strip_sensitive);
    serde_json::to_string_pretty(&processed).unwrap_or_else(|_| "{}".to_owned())
}

pub fn format_raw_json(value: &Value, sort_keys: bool, strip_sensitive: bool) -> String {
    let processed = transform_json_ref(value, sort_keys, strip_sensitive);
    serde_json::to_string_pretty(&processed).unwrap_or_else(|_| "{}".to_owned())
}

pub fn inspect_raw_object(
    kind: RawInspectKind,
    value: &Value,
    settings: &ViewRawSettings,
) -> Option<String> {
    let allowed = match kind {
        RawInspectKind::Message => settings.show_raw_message,
        RawInspectKind::Guild => settings.show_raw_guild,
        RawInspectKind::User => settings.show_raw_user,
    };
    if !allowed {
        return None;
    }
    Some(format_raw_json(
        value,
        settings.sort_keys,
        settings.strip_sensitive_data,
    ))
}

pub fn build_css(settings: &ViewRawSettings) -> String {
    let click = match settings.click_method.as_str() {
        "Right" => "right",
        _ => "left",
    };
    let ctx_menu = usize::from(settings.message_context_menu);
    format!(
        "/* Phencord: ViewRaw (click={click}, contextMenu={ctx_menu}) */\n\
         :root {{\n\
           --phencord-viewraw-click: \"{click}\";\n\
           --phencord-viewraw-context-menu: {ctx_menu};\n\
         }}\n\
         .phencord-viewraw-modal pre {{\n\
           font-family: var(--font-code);\n\
           white-space: pre-wrap;\n\
           word-break: break-word;\n\
         }}\n"
    )
}
