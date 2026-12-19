//! Settings schema, tag parser, and single-pass command expander for `CustomCommands`.

use std::collections::BTreeMap;

use phencord_sdk::{read_string, SettingDef, SettingKind, SettingReader, Settings, StringSpec};
use serde_json::Value;

pub const MAX_CUSTOM_CMD_OUTPUT_BYTES: usize = 4096;

/// Settings for `CustomCommands`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomCommandsSettings {
    pub tags_list: String,
    pub tag_component: String,
}

impl Settings for CustomCommandsSettings {
    fn schema() -> Vec<SettingDef> {
        vec![
            SettingDef {
                key: "tagsList".to_owned(),
                label: "Tags List".to_owned(),
                description: String::new(),
                kind: SettingKind::String(StringSpec {
                    default_val: String::new(),
                    placeholder: "{\"tag\":\"response\"} or name=response lines".to_owned(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "tagComponent".to_owned(),
                label: "Tag Component".to_owned(),
                description: String::new(),
                kind: SettingKind::String(StringSpec {
                    default_val: String::new(),
                    placeholder: "Quick tag entry (name=response)".to_owned(),
                }),
                requires_restart: false,
            },
        ]
    }

    fn load(reader: &dyn SettingReader) -> Self {
        Self {
            tags_list: read_string(reader, "tagsList", ""),
            tag_component: read_string(reader, "tagComponent", ""),
        }
    }
}

/// Parses custom tags from a JSON object, JSON string, or `name=response` lines.
pub(crate) fn parse_tags_from_value(val: &Value, out: &mut BTreeMap<String, String>) {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                let key = normalize_tag_key(k);
                if key.is_empty() {
                    continue;
                }
                if let Some(resp) = extract_tag_response(v) {
                    out.insert(key, resp);
                }
            }
        }
        Value::String(s) => parse_tags_from_str(s, out),
        _ => {}
    }
}

fn extract_tag_response(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Value::Object(obj) => obj
            .get("message")
            .or_else(|| obj.get("response"))
            .or_else(|| obj.get("value"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        _ => None,
    }
}

fn normalize_tag_key(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('/')
        .trim_start_matches('!')
        .to_lowercase()
}

/// Parses custom tags from a raw JSON object string, JSON-encoded string, or
/// `name=response` / `name: response` lines.
pub(crate) fn parse_tags_from_str(raw: &str, out: &mut BTreeMap<String, String>) {
    let mut trimmed = raw.trim();
    // Legacy default left `{}` at the start of the field; text typed after it is still `name=answer`.
    if let Some(rest) = trimmed.strip_prefix("{}") {
        trimmed = rest.trim_start();
    }
    if trimmed.is_empty() {
        return;
    }
    if trimmed.starts_with('{') || trimmed.starts_with('"') {
        if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
            match parsed {
                Value::Object(_) => {
                    parse_tags_from_value(&parsed, out);
                    return;
                }
                Value::String(inner) => {
                    if inner != raw {
                        parse_tags_from_str(&inner, out);
                    }
                    return;
                }
                _ => {}
            }
        }
    }
    for line in trimmed.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(sep) = line.find(['=', ':']) else {
            continue;
        };
        let (k, v) = (&line[..sep], &line[sep + 1..]);
        let key = normalize_tag_key(k);
        let val = v.trim();
        if !key.is_empty() && !val.is_empty() {
            out.insert(key, val.to_owned());
        }
    }
}

/// Merges stored tags with `tagsList` and `tagComponent` in native precedence order.
pub(crate) fn merge_tags(
    stored: &BTreeMap<String, String>,
    settings: &CustomCommandsSettings,
) -> BTreeMap<String, String> {
    let mut tags = stored.clone();
    parse_tags_from_str(&settings.tags_list, &mut tags);
    if !settings.tag_component.trim().is_empty() {
        parse_tags_from_str(&settings.tag_component, &mut tags);
    }
    tags
}

fn push_str_capped(out: &mut String, s: &str, max_bytes: usize) {
    let remaining = max_bytes.saturating_sub(out.len());
    if remaining == 0 {
        return;
    }
    if s.len() <= remaining {
        out.push_str(s);
        return;
    }
    let mut cut = remaining;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    out.push_str(&s[..cut]);
}

/// Single-pass template scanner that never re-scans substituted `{args}` / `{idx}` values
/// (preventing exponential expansion) and caps output at [`MAX_CUSTOM_CMD_OUTPUT_BYTES`].
pub fn expand_custom_command(content: &str, tags: &BTreeMap<String, String>) -> Option<String> {
    let trimmed = content.trim();
    let (prefix, rest) = if let Some(r) = trimmed.strip_prefix('/') {
        ('/', r)
    } else {
        ('!', trimmed.strip_prefix('!')?)
    };
    let (cmd_raw, args_raw) = match rest.find(char::is_whitespace) {
        Some(pos) => (&rest[..pos], rest[pos..].trim()),
        None => (rest, ""),
    };
    let cmd = cmd_raw.to_lowercase();
    if cmd.is_empty() {
        return None;
    }
    if let Some(template) = tags.get(&cmd) {
        let parts: Vec<&str> = args_raw.split_whitespace().collect();
        let bytes = template.as_bytes();
        let mut out = String::with_capacity(template.len().min(MAX_CUSTOM_CMD_OUTPUT_BYTES));
        let mut i = 0usize;
        let mut had_placeholder = false;

        while i < bytes.len() && out.len() < MAX_CUSTOM_CMD_OUTPUT_BYTES {
            if bytes[i] == b'{' {
                let max_close = (i + 1 + 16).min(bytes.len());
                let mut close_pos = None;
                let mut k = i + 1;
                while k < max_close {
                    if bytes[k] == b'}' {
                        close_pos = Some(k);
                        break;
                    }
                    if bytes[k] == b'{' {
                        break;
                    }
                    k += 1;
                }
                if let Some(close) = close_pos {
                    let token = &template[i + 1..close];
                    if token == "args" {
                        had_placeholder = true;
                        push_str_capped(&mut out, args_raw, MAX_CUSTOM_CMD_OUTPUT_BYTES);
                        i = close + 1;
                        continue;
                    }
                    if !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit()) {
                        had_placeholder = true;
                        if let Some(part) =
                            token.parse::<usize>().ok().and_then(|idx| parts.get(idx))
                        {
                            push_str_capped(&mut out, part, MAX_CUSTOM_CMD_OUTPUT_BYTES);
                        }
                        i = close + 1;
                        continue;
                    }
                }
                push_str_capped(&mut out, "{", MAX_CUSTOM_CMD_OUTPUT_BYTES);
                i += 1;
                continue;
            }
            let next_brace = template[i..]
                .find('{')
                .map_or(bytes.len(), |rel| i + rel);
            push_str_capped(
                &mut out,
                &template[i..next_brace],
                MAX_CUSTOM_CMD_OUTPUT_BYTES,
            );
            i = next_brace;
        }

        if !had_placeholder && !args_raw.is_empty() && out.len() < MAX_CUSTOM_CMD_OUTPUT_BYTES {
            push_str_capped(&mut out, " ", MAX_CUSTOM_CMD_OUTPUT_BYTES);
            push_str_capped(&mut out, args_raw, MAX_CUSTOM_CMD_OUTPUT_BYTES);
        }
        return Some(out);
    }

    if prefix == '/' {
        let builtin = match cmd.as_str() {
            "shrug" => Some(r"¯\_(ツ)_/¯"),
            "tableflip" => Some("(╯°□°)╯︵ ┻━┻"),
            "unflip" => Some("┬─┬ノ( º _ ºノ)"),
            _ => None,
        };
        if let Some(emoticon) = builtin {
            if args_raw.is_empty() {
                return Some(emoticon.to_owned());
            }
            let mut out = String::with_capacity(
                (args_raw.len() + 1 + emoticon.len()).min(MAX_CUSTOM_CMD_OUTPUT_BYTES),
            );
            push_str_capped(&mut out, args_raw, MAX_CUSTOM_CMD_OUTPUT_BYTES);
            push_str_capped(&mut out, " ", MAX_CUSTOM_CMD_OUTPUT_BYTES);
            push_str_capped(&mut out, emoticon, MAX_CUSTOM_CMD_OUTPUT_BYTES);
            return Some(out);
        }
    }
    None
}
