//! Pure-safe URL validators, bounded upsert helper, and chunked snapshot
//! serializer for `mentionAvatars`.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   HashMap,
   VecDeque,
};

use serde_json::{
   Value,
   json,
};

pub const MAX_SNAPSHOT_BYTES: usize = 24 * 1024;
const MAX_HASH_LEN: usize = 64;

/// Validates a non-zero numeric Discord snowflake string.
pub fn is_valid_snowflake(raw: &str) -> bool {
   !raw.is_empty()
      && raw.len() <= 20
      && raw.bytes().all(|b| b.is_ascii_digit())
      && raw.parse::<u64>().is_ok_and(|id| id != 0)
}

/// Validates an avatar or role-icon hash (`[A-Za-z0-9_-]{1,64}`).
pub fn is_valid_asset_hash(raw: &str) -> bool {
   !raw.is_empty()
      && raw.len() <= MAX_HASH_LEN
      && raw
         .bytes()
         .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Builds a Discord CDN avatar URL for a user (`gif` for animated `a_` hashes,
/// `png` otherwise, or default embed avatar when `avatar_hash` is absent:
/// `discriminator % 5` for non-zero legacy/bot discriminators and
/// `(uid >> 22) % 6` for migrated `"0"`/absent accounts).
pub fn user_avatar_url(
   user_id: &str,
   avatar_hash: Option<&str>,
   discriminator: Option<&str>,
) -> Option<String> {
   if !is_valid_snowflake(user_id) {
      return None;
   }
   let uid = user_id.parse::<u64>().ok()?;
   match avatar_hash.map(str::trim).filter(|h| !h.is_empty()) {
      Some(hash) if is_valid_asset_hash(hash) => {
         let ext = if hash.starts_with("a_") { "gif" } else { "png" };
         Some(format!(
            "https://cdn.discordapp.com/avatars/{uid}/{hash}.{ext}?size=32"
         ))
      },
      Some(_) => None,
      None => {
         let idx = discriminator
            .map(str::trim)
            .and_then(|d| d.parse::<u64>().ok())
            .filter(|&d| d != 0)
            .map_or((uid >> 22) % 6, |d| d % 5);
         Some(format!(
            "https://cdn.discordapp.com/embed/avatars/{idx}.png"
         ))
      },
   }
}

/// Builds a Discord CDN role-icon URL when `icon_hash` is present and valid.
pub fn role_icon_url(role_id: &str, icon_hash: Option<&str>) -> Option<String> {
   if !is_valid_snowflake(role_id) {
      return None;
   }
   let hash = icon_hash.map(str::trim).filter(|h| !h.is_empty())?;
   if !is_valid_asset_hash(hash) {
      return None;
   }
   Some(format!(
      "https://cdn.discordapp.com/role-icons/{role_id}/{hash}.png?size=32"
   ))
}

pub(super) struct SnapshotChunk {
   pub json:      String,
   pub replace:   bool,
   pub user_keys: Vec<String>,
   pub role_keys: Vec<String>,
}

pub(super) fn upsert_bounded(
   map: &mut HashMap<String, String>,
   order: &mut VecDeque<String>,
   cap: usize,
   id: &str,
   url: String,
) -> Option<(String, String, Option<String>)> {
   if cap == 0 {
      return None;
   }
   if let Some(existing) = map.get_mut(id) {
      if *existing == url {
         return None;
      }
      *existing = url.clone();
      return Some((id.to_owned(), url, None));
   }
   let mut evicted = None;
   while map.len() >= cap {
      let Some(oldest) = order.pop_front() else {
         break;
      };
      map.remove(&oldest);
      evicted = Some(oldest);
   }
   let key = id.to_owned();
   map.insert(key.clone(), url.clone());
   order.push_back(key.clone());
   Some((key, url, evicted))
}

pub(super) fn value_id_string(val: &Value) -> Option<String> {
   if let Some(s) = val.as_str() {
      return is_valid_snowflake(s).then(|| s.to_owned());
   }
   val.as_u64().filter(|&n| n != 0).map(|n| n.to_string())
}

pub(super) fn build_snapshot_json(
   enabled: bool,
   show_at_symbol: bool,
   show_role_icons: bool,
   replace: bool,
   users: &BTreeMap<String, String>,
   roles: &BTreeMap<String, String>,
) -> String {
   json!({
      "enabled": enabled,
      "show_at_symbol": show_at_symbol,
      "show_role_icons": show_role_icons,
      "replace": replace,
      "users": users,
      "roles": roles,
   })
   .to_string()
}

/// Splits user/role deltas into snapshot JSON chunks strictly fitting inside
/// [`MAX_SNAPSHOT_BYTES`] with O(1) incremental byte-size accounting. Also
/// returns per-chunk key manifests so callers can acknowledge only published
/// entries on rate-limit errors.
pub(super) fn chunk_snapshot_batches(
   enabled: bool,
   show_at_symbol: bool,
   show_role_icons: bool,
   replace_first: bool,
   force_empty: bool,
   users_delta: &[(String, String)],
   roles_delta: &[(String, String)],
) -> Vec<SnapshotChunk> {
   const BASE_JSON_OVERHEAD: usize = 128;

   let mut out = Vec::new();
   let mut users = BTreeMap::new();
   let mut roles = BTreeMap::new();
   let mut replace = replace_first;
   let mut est_bytes = BASE_JSON_OVERHEAD;

   let flush_chunk = |out: &mut Vec<SnapshotChunk>,
                      replace: &mut bool,
                      users: &mut BTreeMap<String, String>,
                      roles: &mut BTreeMap<String, String>,
                      est_bytes: &mut usize| {
      let json = build_snapshot_json(
         enabled,
         show_at_symbol,
         show_role_icons,
         *replace,
         users,
         roles,
      );
      if json.len() <= MAX_SNAPSHOT_BYTES {
         out.push(SnapshotChunk {
            json,
            replace: *replace,
            user_keys: users.keys().cloned().collect(),
            role_keys: roles.keys().cloned().collect(),
         });
      }
      *replace = false;
      users.clear();
      roles.clear();
      *est_bytes = BASE_JSON_OVERHEAD;
   };

   if users_delta.is_empty() && roles_delta.is_empty() {
      if force_empty {
         flush_chunk(
            &mut out,
            &mut replace,
            &mut users,
            &mut roles,
            &mut est_bytes,
         );
      }
      return out;
   }

   for (k, v) in users_delta {
      let entry_bytes = k.len() + v.len() + 6;
      let prev_bytes = users.get(k).map_or(0, |p| k.len() + p.len() + 6);
      if est_bytes
         .saturating_sub(prev_bytes)
         .saturating_add(entry_bytes)
         > MAX_SNAPSHOT_BYTES
         && !users.is_empty()
      {
         flush_chunk(
            &mut out,
            &mut replace,
            &mut users,
            &mut roles,
            &mut est_bytes,
         );
      }
      if let Some(prev) = users.insert(k.clone(), v.clone()) {
         est_bytes = est_bytes.saturating_sub(k.len() + prev.len() + 6);
      }
      est_bytes = est_bytes.saturating_add(entry_bytes);
   }

   for (k, v) in roles_delta {
      let entry_bytes = k.len() + v.len() + 6;
      let prev_bytes = roles.get(k).map_or(0, |p| k.len() + p.len() + 6);
      if est_bytes
         .saturating_sub(prev_bytes)
         .saturating_add(entry_bytes)
         > MAX_SNAPSHOT_BYTES
         && (!users.is_empty() || !roles.is_empty())
      {
         flush_chunk(
            &mut out,
            &mut replace,
            &mut users,
            &mut roles,
            &mut est_bytes,
         );
      }
      if let Some(prev) = roles.insert(k.clone(), v.clone()) {
         est_bytes = est_bytes.saturating_sub(k.len() + prev.len() + 6);
      }
      est_bytes = est_bytes.saturating_add(entry_bytes);
   }

   if !users.is_empty() || !roles.is_empty() {
      flush_chunk(
         &mut out,
         &mut replace,
         &mut users,
         &mut roles,
         &mut est_bytes,
      );
   }
   out
}

/// Splits user/role deltas into snapshot JSON chunks strictly fitting inside
/// [`MAX_SNAPSHOT_BYTES`]. Always emits one snapshot when `force_empty` is
/// `true` and both delta slices are empty.
pub fn chunk_snapshots(
   enabled: bool,
   show_at_symbol: bool,
   show_role_icons: bool,
   replace_first: bool,
   force_empty: bool,
   users_delta: &[(String, String)],
   roles_delta: &[(String, String)],
) -> Vec<String> {
   chunk_snapshot_batches(
      enabled,
      show_at_symbol,
      show_role_icons,
      replace_first,
      force_empty,
      users_delta,
      roles_delta,
   )
   .into_iter()
   .map(|c| c.json)
   .collect()
}
