//! Gateway-backed folder tint color cache for `PlainFolderIcon`.

#![forbid(unsafe_code)]

use std::collections::HashMap;

use serde::Deserialize;

const MAX_PROTO_B64_LEN: usize = 256 * 1024;
pub(crate) const MAX_FOLDER_COLORS: usize = 512;

#[derive(Default, Deserialize)]
struct JsonGuildFolder {
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    id: Option<String>,
    #[serde(default)]
    color: Option<u64>,
}

#[derive(Default, Deserialize)]
struct ReadyUserSettings {
    #[serde(default)]
    guild_folders: Vec<JsonGuildFolder>,
}

#[derive(Default, Deserialize)]
struct ReadyPayload {
    #[serde(default)]
    user_settings_proto: Option<String>,
    #[serde(default)]
    user_settings: Option<ReadyUserSettings>,
}

#[derive(Default, Deserialize)]
struct ProtoUpdateSettings {
    #[serde(default, rename = "type")]
    proto_type: Option<u64>,
    #[serde(default)]
    proto: Option<String>,
}

#[derive(Default, Deserialize)]
struct ProtoUpdatePayload {
    #[serde(default)]
    settings: Option<ProtoUpdateSettings>,
    #[serde(default)]
    proto: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct FolderColorCache {
    colors: HashMap<u64, u32>,
}

impl FolderColorCache {
    pub(crate) fn get(&self, folder_id: u64) -> Option<u32> {
        self.colors.get(&folder_id).copied()
    }

    pub(crate) fn clear(&mut self) {
        self.colors.clear();
    }

    /// Ingests `READY` or `USER_SETTINGS_PROTO_UPDATE` JSON after `event.name` has been checked.
    /// Returns `true` when cached folder colors changed.
    pub(crate) fn ingest_gateway(&mut self, event_name: &str, payload_json: &str) -> bool {
        let next = match event_name {
            "READY" => serde_json::from_str::<ReadyPayload>(payload_json)
                .ok()
                .and_then(|p| parse_ready_folder_colors(&p)),
            "USER_SETTINGS_PROTO_UPDATE" => {
                serde_json::from_str::<ProtoUpdatePayload>(payload_json)
                    .ok()
                    .and_then(|p| parse_proto_update_folder_colors(&p))
            }
            _ => None,
        };
        let Some(next) = next else {
            return false;
        };
        if self.colors == next {
            return false;
        }
        self.colors = next;
        true
    }
}

fn parse_ready_folder_colors(data: &ReadyPayload) -> Option<HashMap<u64, u32>> {
    if let Some(proto_b64) = data.user_settings_proto.as_deref() {
        if let Some(bytes) = decode_base64(proto_b64) {
            if let Some(map) = parse_preloaded_guild_folder_colors(&bytes) {
                return Some(map);
            }
        }
    }
    let folders = &data.user_settings.as_ref()?.guild_folders;
    Some(parse_json_guild_folder_colors(folders))
}

fn parse_proto_update_folder_colors(data: &ProtoUpdatePayload) -> Option<HashMap<u64, u32>> {
    if let Some(ty) = data.settings.as_ref().and_then(|s| s.proto_type) {
        // Type 1 is `PreloadedUserSettings`; ignore Frecency (type 2) or unknown protos.
        if ty != 1 {
            return None;
        }
    }
    let proto_b64 = data
        .settings
        .as_ref()
        .and_then(|s| s.proto.as_deref())
        .or(data.proto.as_deref())?;
    let bytes = decode_base64(proto_b64)?;
    parse_preloaded_guild_folder_colors(&bytes)
}

fn parse_json_guild_folder_colors(folders: &[JsonGuildFolder]) -> HashMap<u64, u32> {
    let mut out = HashMap::new();
    for entry in folders {
        if out.len() >= MAX_FOLDER_COLORS {
            break;
        }
        let Some(id) = entry
            .id
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&id| id != 0)
        else {
            continue;
        };
        let Some(rgb) = entry
            .color
            .map(|c| (c as u32) & 0x00FF_FFFF)
            .filter(|&c| c != 0)
        else {
            continue;
        };
        out.insert(id, rgb);
    }
    out
}

/// Parses `PreloadedUserSettings` field 14 (`GuildFolders`) into `folder_id -> 0x00RRGGBB`.
/// Returns `None` when field 14 is absent so partial updates preserve existing colors.
pub(crate) fn parse_preloaded_guild_folder_colors(bytes: &[u8]) -> Option<HashMap<u64, u32>> {
    let mut pos = 0usize;
    let mut saw_guild_folders = false;
    let mut out = HashMap::new();
    while pos < bytes.len() {
        let tag = read_varint(bytes, &mut pos)?;
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        if field_num == 14 && wire_type == 2 {
            let slice = read_len_delimited(bytes, &mut pos)?;
            saw_guild_folders = true;
            parse_guild_folders_msg(slice, &mut out);
        } else {
            skip_field(wire_type, bytes, &mut pos)?;
        }
    }
    saw_guild_folders.then_some(out)
}

fn parse_guild_folders_msg(bytes: &[u8], out: &mut HashMap<u64, u32>) {
    let mut pos = 0usize;
    while pos < bytes.len() && out.len() < MAX_FOLDER_COLORS {
        let Some(tag) = read_varint(bytes, &mut pos) else {
            return;
        };
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        if field_num == 1 && wire_type == 2 {
            let Some(folder_bytes) = read_len_delimited(bytes, &mut pos) else {
                return;
            };
            if let Some((id, rgb)) = parse_single_folder_msg(folder_bytes) {
                out.insert(id, rgb);
            }
        } else if skip_field(wire_type, bytes, &mut pos).is_none() {
            return;
        }
    }
}

fn parse_single_folder_msg(bytes: &[u8]) -> Option<(u64, u32)> {
    let mut pos = 0usize;
    let mut folder_id: Option<u64> = None;
    let mut color: Option<u32> = None;
    while pos < bytes.len() {
        let tag = read_varint(bytes, &mut pos)?;
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        match (field_num, wire_type) {
            (2, 2) => {
                let inner = read_len_delimited(bytes, &mut pos)?;
                folder_id = parse_wrapped_varint(inner);
            }
            (2, 0) => folder_id = Some(read_varint(bytes, &mut pos)?),
            (4, 2) => {
                let inner = read_len_delimited(bytes, &mut pos)?;
                color = parse_wrapped_varint(inner).map(|v| (v as u32) & 0x00FF_FFFF);
            }
            (4, 0) => color = Some((read_varint(bytes, &mut pos)? as u32) & 0x00FF_FFFF),
            _ => skip_field(wire_type, bytes, &mut pos)?,
        }
    }
    let id = folder_id.filter(|&id| id != 0)?;
    let rgb = color.filter(|&c| c != 0)?;
    Some((id, rgb))
}

fn parse_wrapped_varint(bytes: &[u8]) -> Option<u64> {
    let mut pos = 0usize;
    let mut val = None;
    while pos < bytes.len() {
        let tag = read_varint(bytes, &mut pos)?;
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        if field_num == 1 && wire_type == 0 {
            val = Some(read_varint(bytes, &mut pos)?);
        } else {
            skip_field(wire_type, bytes, &mut pos)?;
        }
    }
    val
}

fn read_varint(bytes: &[u8], pos: &mut usize) -> Option<u64> {
    let mut out = 0u64;
    let mut shift = 0u32;
    for _ in 0..10 {
        let byte = *bytes.get(*pos)?;
        *pos += 1;
        out |= u64::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(out);
        }
        shift += 7;
    }
    None
}

fn read_len_delimited<'a>(bytes: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let len = usize::try_from(read_varint(bytes, pos)?).ok()?;
    let end = pos.checked_add(len)?;
    let slice = bytes.get(*pos..end)?;
    *pos = end;
    Some(slice)
}

fn skip_field(wire_type: u64, bytes: &[u8], pos: &mut usize) -> Option<()> {
    match wire_type {
        0 => {
            read_varint(bytes, pos)?;
            Some(())
        }
        1 => {
            let end = pos.checked_add(8)?;
            if end > bytes.len() {
                return None;
            }
            *pos = end;
            Some(())
        }
        2 => {
            read_len_delimited(bytes, pos)?;
            Some(())
        }
        5 => {
            let end = pos.checked_add(4)?;
            if end > bytes.len() {
                return None;
            }
            *pos = end;
            Some(())
        }
        _ => None,
    }
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let raw = input.trim();
    if raw.is_empty() || raw.len() > MAX_PROTO_B64_LEN {
        return None;
    }
    let mut out = Vec::with_capacity(raw.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in raw.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}
