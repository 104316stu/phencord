//! Pure-Rust CustomRPC activity and typed WIT v0.2 `CustomRpcSnapshot` builder.

use phencord_sdk::{CustomRpcSnapshot, RpcButton};
use serde_json::{json, Map, Value};

use crate::spec::CustomRpcSettings;
use crate::url_guard::is_valid_http_url;

const MIN_RPC_TEXT_CHARS: usize = 2;
const MAX_RPC_IMAGE_CHARS: usize = 300;
const MAX_RPC_BUTTON_URL_CHARS: usize = 512;
const MAX_CONFIG_JSON_BYTES: usize = 16 * 1024;

fn is_valid_rpc_image(image: &str) -> bool {
    if image.is_empty()
        || image.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '\\' | '"' | '\'' | '<' | '>')
        })
    {
        return false;
    }
    if let Some(rest) = image
        .strip_prefix("mp:")
        .or_else(|| image.strip_prefix("spotify:"))
    {
        return !rest.is_empty();
    }
    if image.starts_with("//") {
        return false;
    }
    if image.contains("://") {
        return is_valid_http_url(image);
    }
    if let Some((scheme, _)) = image.split_once(':') {
        let looks_like_scheme = !scheme.is_empty()
            && scheme.bytes().enumerate().all(|(i, b)| {
                if i == 0 {
                    b.is_ascii_alphabetic()
                } else {
                    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')
                }
            });
        if looks_like_scheme {
            return false;
        }
    }
    true
}

/// Validates a Discord numeric snowflake string (1..=20 ASCII digits, non-zero `u64`).
pub fn validate_snowflake(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 20 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let parsed: u64 = trimmed.parse().ok()?;
    (parsed != 0).then_some(trimmed)
}

fn sanitize_rpc_text(raw: &str, max_chars: usize) -> String {
    raw.trim().chars().take(max_chars).collect()
}

fn direct_field<'a>(settings: &'a CustomRpcSettings, key: &str) -> &'a str {
    match key {
        "appID" => &settings.app_id,
        "appName" => &settings.app_name,
        "details" => &settings.details,
        "state" => &settings.state,
        "type" => &settings.activity_type,
        "timestampMode" => &settings.timestamp_mode,
        "imageBig" => &settings.image_big,
        "imageBigTooltip" => &settings.image_big_tooltip,
        "imageSmall" => &settings.image_small,
        "imageSmallTooltip" => &settings.image_small_tooltip,
        "buttonOneText" => &settings.button_one_text,
        "buttonOneURL" => &settings.button_one_url,
        "buttonTwoText" => &settings.button_two_text,
        "buttonTwoURL" => &settings.button_two_url,
        _ => "",
    }
}

fn resolve_rpc_field(
    settings: &CustomRpcSettings,
    key: &str,
    cfg_obj: Option<&Map<String, Value>>,
) -> String {
    let direct = direct_field(settings, key).trim();
    if !direct.is_empty() {
        return direct.to_owned();
    }
    if let Some(val) = cfg_obj.and_then(|obj| obj.get(key)) {
        if let Some(s) = val.as_str() {
            return s.trim().to_owned();
        }
        if let Some(n) = val.as_i64() {
            return n.to_string();
        }
        if let Some(n) = val.as_u64() {
            return n.to_string();
        }
    }
    String::new()
}

fn resolve_rpc_u64(
    settings: &CustomRpcSettings,
    key: &str,
    cfg_obj: Option<&Map<String, Value>>,
) -> u64 {
    let direct = match key {
        "startTime" => settings.start_time,
        "endTime" => settings.end_time,
        _ => 0.0,
    };
    if direct > 0.0 {
        return direct.round() as u64;
    }
    if let Some(val) = cfg_obj.and_then(|obj| obj.get(key)) {
        if let Some(u) = val.as_u64() {
            return u;
        }
        if let Some(f) = val.as_f64().filter(|f| *f > 0.0) {
            return f.round() as u64;
        }
    }
    0
}

fn rpc_text(
    settings: &CustomRpcSettings,
    key: &str,
    label: &str,
    cfg_obj: Option<&Map<String, Value>>,
    notes: &mut Vec<String>,
) -> Option<String> {
    let text = sanitize_rpc_text(&resolve_rpc_field(settings, key, cfg_obj), 128);
    if text.is_empty() {
        return None;
    }
    if text.chars().count() < MIN_RPC_TEXT_CHARS {
        notes.push(format!(
            "{label} needs at least {MIN_RPC_TEXT_CHARS} characters, it is left out"
        ));
        return None;
    }
    Some(text)
}

/// Builds a typed WIT v0.2 [`CustomRpcSnapshot`] from `CustomRPC` settings.
pub fn build_custom_rpc_snapshot(
    settings: &CustomRpcSettings,
    app_started_ms: u64,
    now_ms: u64,
    notes: &mut Vec<String>,
) -> Result<Option<CustomRpcSnapshot>, String> {
    if !settings.enable_presence {
        return Ok(None);
    }

    let parsed_cfg: Option<Value> = {
        let raw_cfg = settings.config.trim();
        if raw_cfg.is_empty() {
            None
        } else if raw_cfg.len() > MAX_CONFIG_JSON_BYTES {
            return Err("CustomRPC config JSON exceeds 16 KiB".to_owned());
        } else {
            serde_json::from_str::<Value>(raw_cfg).ok()
        }
    };
    let cfg_obj = parsed_cfg.as_ref().and_then(Value::as_object);

    let app_id_raw = resolve_rpc_field(settings, "appID", cfg_obj);
    let app_id = validate_snowflake(&app_id_raw)
        .ok_or_else(|| "CustomRPC requires a valid numeric Discord Application ID".to_owned())?
        .to_owned();

    let app_name = sanitize_rpc_text(&resolve_rpc_field(settings, "appName", cfg_obj), 128);
    let type_str = {
        let direct = settings.activity_type.trim();
        if direct.is_empty() || direct == "0" {
            let from_cfg = resolve_rpc_field(&CustomRpcSettings { activity_type: String::new(), ..settings.clone() }, "type", cfg_obj);
            if from_cfg.is_empty() {
                direct.to_owned()
            } else {
                from_cfg
            }
        } else {
            direct.to_owned()
        }
    };
    let activity_type: u8 = match type_str.trim() {
        "" | "0" | "Playing" | "playing" => 0,
        "1" | "Streaming" | "streaming" => {
            notes.push(
                "Discord's local RPC does not accept Streaming, the activity is shown as Playing"
                    .to_owned(),
            );
            0
        }
        "2" | "Listening" | "listening" => 2,
        "3" | "Watching" | "watching" => 3,
        "5" | "Competing" | "competing" => 5,
        other => {
            return Err(format!("Unsupported CustomRPC activity type: {other}"));
        }
    };

    let details = rpc_text(settings, "details", "Details", cfg_obj, notes);
    let state = rpc_text(settings, "state", "State", cfg_obj, notes);

    let ts_mode = {
        let direct = settings.timestamp_mode.trim();
        if direct.is_empty() || direct == "0" {
            let from_cfg = resolve_rpc_field(&CustomRpcSettings { timestamp_mode: String::new(), ..settings.clone() }, "timestampMode", cfg_obj);
            if from_cfg.is_empty() {
                direct.to_owned()
            } else {
                from_cfg
            }
        } else {
            direct.to_owned()
        }
    };
    let (mut start_timestamp_ms, mut end_timestamp_ms) = (None, None);
    match ts_mode.trim() {
        "1" => start_timestamp_ms = Some(app_started_ms),
        "2" => start_timestamp_ms = Some(now_ms),
        "3" => {
            let start_s = resolve_rpc_u64(settings, "startTime", cfg_obj);
            let end_s = resolve_rpc_u64(settings, "endTime", cfg_obj);
            if start_s > 0 && end_s > 0 && end_s < start_s {
                return Err("CustomRPC endTime cannot be earlier than startTime".to_owned());
            }
            if start_s > 0 {
                start_timestamp_ms = Some(start_s.saturating_mul(1_000));
            }
            if end_s > 0 {
                end_timestamp_ms = Some(end_s.saturating_mul(1_000));
            }
        }
        _ => {}
    }

    let mut resolve_asset = |img_key: &str, tip_key: &str, label: &str| -> (Option<String>, Option<String>) {
        let image = resolve_rpc_field(settings, img_key, cfg_obj);
        if image.is_empty() {
            return (None, None);
        }
        if image.chars().count() > MAX_RPC_IMAGE_CHARS {
            notes.push(format!(
                "{label} is longer than {MAX_RPC_IMAGE_CHARS} characters, it is left out"
            ));
            return (None, None);
        }
        if !is_valid_rpc_image(&image) {
            notes.push(format!(
                "{label} must be a Discord asset key, mp:/spotify: reference, or public https:// URL, it is left out"
            ));
            return (None, None);
        }
        let tip = rpc_text(settings, tip_key, &format!("{label} Tooltip"), cfg_obj, notes);
        (Some(image), tip)
    };
    let (large_image_key, large_image_text) =
        resolve_asset("imageBig", "imageBigTooltip", "Large Image");
    let (small_image_key, small_image_text) =
        resolve_asset("imageSmall", "imageSmallTooltip", "Small Image");

    let mut buttons = Vec::with_capacity(2);
    for (text_key, url_key) in [
        ("buttonOneText", "buttonOneURL"),
        ("buttonTwoText", "buttonTwoURL"),
    ] {
        let label = sanitize_rpc_text(&resolve_rpc_field(settings, text_key, cfg_obj), 32);
        let url = resolve_rpc_field(settings, url_key, cfg_obj);
        if !label.is_empty() {
            if !is_valid_http_url(&url) || url.chars().count() > MAX_RPC_BUTTON_URL_CHARS {
                notes.push(format!(
                    "Button '{label}' needs a public https:// URL, it is left out"
                ));
                continue;
            }
            buttons.push(RpcButton { label, url });
        }
    }

    Ok(Some(CustomRpcSnapshot {
        app_id,
        app_name,
        activity_type,
        details,
        state,
        large_image_key,
        large_image_text,
        small_image_key,
        small_image_text,
        start_timestamp_ms,
        end_timestamp_ms,
        buttons,
    }))
}

/// Converts a [`CustomRpcSnapshot`] into the Discord Rich Presence activity JSON payload.
pub fn snapshot_to_activity_json(snap: &CustomRpcSnapshot) -> Value {
    let mut activity = Map::new();
    activity.insert(
        "application_id".to_owned(),
        Value::String(snap.app_id.clone()),
    );
    if !snap.app_name.is_empty() {
        activity.insert("name".to_owned(), Value::String(snap.app_name.clone()));
    }
    activity.insert("type".to_owned(), Value::from(snap.activity_type));
    if let Some(details) = &snap.details {
        activity.insert("details".to_owned(), Value::String(details.clone()));
    }
    if let Some(state) = &snap.state {
        activity.insert("state".to_owned(), Value::String(state.clone()));
    }

    let mut timestamps = Map::new();
    if let Some(start) = snap.start_timestamp_ms {
        timestamps.insert("start".to_owned(), Value::from(start));
    }
    if let Some(end) = snap.end_timestamp_ms {
        timestamps.insert("end".to_owned(), Value::from(end));
    }
    if !timestamps.is_empty() {
        activity.insert("timestamps".to_owned(), Value::Object(timestamps));
    }

    let mut assets = Map::new();
    if let Some(k) = &snap.large_image_key {
        assets.insert("large_image".to_owned(), Value::String(k.clone()));
    }
    if let Some(t) = &snap.large_image_text {
        assets.insert("large_text".to_owned(), Value::String(t.clone()));
    }
    if let Some(k) = &snap.small_image_key {
        assets.insert("small_image".to_owned(), Value::String(k.clone()));
    }
    if let Some(t) = &snap.small_image_text {
        assets.insert("small_text".to_owned(), Value::String(t.clone()));
    }
    if !assets.is_empty() {
        activity.insert("assets".to_owned(), Value::Object(assets));
    }

    if !snap.buttons.is_empty() {
        let labels: Vec<Value> = snap
            .buttons
            .iter()
            .map(|b| Value::String(b.label.clone()))
            .collect();
        let urls: Vec<Value> = snap
            .buttons
            .iter()
            .map(|b| Value::String(b.url.clone()))
            .collect();
        activity.insert("buttons".to_owned(), Value::Array(labels));
        activity.insert("metadata".to_owned(), json!({ "button_urls": urls }));
    }

    Value::Object(activity)
}

/// Builds a validated Discord Rich Presence activity JSON payload, discarding notes.
pub fn build_custom_rpc_activity(
    settings: &CustomRpcSettings,
    app_started_ms: u64,
    now_ms: u64,
) -> Result<Option<Value>, String> {
    build_custom_rpc(settings, app_started_ms, now_ms, &mut Vec::new())
}

/// Builds a validated Discord Rich Presence activity JSON payload while collecting warnings.
pub fn build_custom_rpc(
    settings: &CustomRpcSettings,
    app_started_ms: u64,
    now_ms: u64,
    notes: &mut Vec<String>,
) -> Result<Option<Value>, String> {
    build_custom_rpc_snapshot(settings, app_started_ms, now_ms, notes)
        .map(|opt| opt.as_ref().map(snapshot_to_activity_json))
}

/// Returns CustomRPC layout CSS when presence is enabled.
pub fn dynamic_css(settings: &CustomRpcSettings) -> Option<String> {
    if !settings.enable_presence {
        return None;
    }
    Some(
        "/* Phencord: CustomRPC */\n\
         [class*=\"activity\"][class*=\"customRpc\"] [class*=\"buttons\"] {\n\
           display: flex;\n\
           flex-direction: column;\n\
           gap: 6px;\n\
         }\n"
        .to_owned(),
    )
}
