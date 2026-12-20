//! Bounded lock-safe in-memory avatar and role-icon URL cache backing
//! `mentionAvatars`.
//!
//! Enforces a strict `https://cdn.discordapp.com/` /
//! `https://media.discordapp.net/` allowlist with zero blocking I/O on render
//! paths, FIFO capacity caps, and full wipe on disable/revoke.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeMap,
      HashMap,
      VecDeque,
   },
   sync::{
      LazyLock,
      RwLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use serde::Deserialize;

pub const MENTION_AVATARS_PLUGIN_ID: &str = "mentionAvatars";
pub const MENTION_AVATARS_PANEL_ID: &str = "mentionAvatars:cache";

pub const MAX_USER_AVATARS: usize = 2048;
pub const MAX_ROLE_ICONS: usize = 512;
pub const MAX_AVATAR_URL_BYTES: usize = 256;

const ALLOWED_PREFIXES: &[&str] = &[
   "https://cdn.discordapp.com/",
   "https://media.discordapp.net/",
];

static CACHE: LazyLock<RwLock<MentionAvatarsCache>> =
   LazyLock::new(|| RwLock::new(MentionAvatarsCache::new()));
static HAS_CACHE_ENTRIES: AtomicBool = AtomicBool::new(false);

/// Validated snapshot payload sent over the existing `publish_panel_snapshot`
/// host bridge by `mentionAvatars` (no `wit/` schema change).
#[derive(Debug, Deserialize)]
pub struct MentionAvatarsSnapshot {
   #[serde(default)]
   pub enabled:         bool,
   #[serde(default = "default_true")]
   pub show_at_symbol:  bool,
   #[serde(default = "default_true")]
   pub show_role_icons: bool,
   #[serde(default)]
   pub replace:         bool,
   #[serde(default)]
   pub users:           BTreeMap<String, String>,
   #[serde(default)]
   pub roles:           BTreeMap<String, String>,
}

const fn default_true() -> bool {
   true
}

/// Validates that `raw` is a bounded, clean `https://` URL hosted on
/// `cdn.discordapp.com` or `media.discordapp.net` without UNC markers,
/// userinfo, ports, backslashes, fragments, control chars, or path traversal.
pub fn validate_discord_media_url(raw: &str) -> Option<&str> {
   if raw.is_empty() || raw.len() > MAX_AVATAR_URL_BYTES || !raw.is_ascii() {
      return None;
   }
   let bytes = raw.as_bytes();
   if bytes.iter().any(|&b| b <= 0x20 || b == 0x7F || b == b'\\') {
      return None;
   }
   if raw.starts_with("//") || raw.contains('#') {
      return None;
   }
   let rest = ALLOWED_PREFIXES.iter().find_map(|prefix| {
      (bytes.len() > prefix.len() && bytes[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes()))
         .then(|| &raw[prefix.len()..])
   })?;

   let (path, query) = match rest.split_once('?') {
      Some((p, q)) => (p, Some(q)),
      None => (rest, None),
   };
   if path.is_empty()
      || path.starts_with('/')
      || path.ends_with('/')
      || path.contains("//")
      || path.contains('@')
      || path.contains(':')
      || path.contains("..")
   {
      return None;
   }
   let lower_path = path.to_ascii_lowercase();
   if lower_path.contains("%2e") || lower_path.contains("%2f") || lower_path.contains("%5c") {
      return None;
   }
   if !path
      .bytes()
      .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
   {
      return None;
   }
   if let Some(q) = query {
      if q.is_empty() {
         return None;
      }
      let lower_q = q.to_ascii_lowercase();
      if lower_q.contains("..")
         || lower_q.contains("%2e")
         || lower_q.contains("%2f")
         || lower_q.contains("%5c")
      {
         return None;
      }
      if !q
         .bytes()
         .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'=' | b'&' | b'-' | b'_' | b'.'))
      {
         return None;
      }
   }
   Some(raw)
}

/// Bounded FIFO in-memory map for `user_id -> avatar_url` and
/// `role_id -> icon_url`.
pub struct MentionAvatarsCache {
   users:      HashMap<u64, String>,
   user_order: VecDeque<u64>,
   roles:      HashMap<u64, String>,
   role_order: VecDeque<u64>,
   max_users:  usize,
   max_roles:  usize,
}

impl Default for MentionAvatarsCache {
   fn default() -> Self {
      Self::new()
   }
}

impl MentionAvatarsCache {
   pub fn new() -> Self {
      Self::with_limits(MAX_USER_AVATARS, MAX_ROLE_ICONS)
   }

   pub fn with_limits(max_users: usize, max_roles: usize) -> Self {
      Self {
         users: HashMap::new(),
         user_order: VecDeque::new(),
         roles: HashMap::new(),
         role_order: VecDeque::new(),
         max_users,
         max_roles,
      }
   }

   pub fn set_user_avatar(&mut self, user_id: u64, url: &str) -> bool {
      insert_bounded(
         &mut self.users,
         &mut self.user_order,
         self.max_users,
         user_id,
         url,
      )
   }

   pub fn set_role_icon(&mut self, role_id: u64, url: &str) -> bool {
      insert_bounded(
         &mut self.roles,
         &mut self.role_order,
         self.max_roles,
         role_id,
         url,
      )
   }

   pub fn user_avatar(&self, user_id: u64) -> Option<String> {
      (user_id != 0)
         .then(|| self.users.get(&user_id).cloned())
         .flatten()
   }

   pub fn role_icon(&self, role_id: u64) -> Option<String> {
      (role_id != 0)
         .then(|| self.roles.get(&role_id).cloned())
         .flatten()
   }

   pub fn is_empty(&self) -> bool {
      self.users.is_empty() && self.roles.is_empty()
   }

   pub fn clear_all(&mut self) {
      self.users.clear();
      self.user_order.clear();
      self.roles.clear();
      self.role_order.clear();
   }

   #[cfg(test)]
   pub fn counts(&self) -> (usize, usize) {
      (self.users.len(), self.roles.len())
   }
}

fn insert_bounded(
   map: &mut HashMap<u64, String>,
   order: &mut VecDeque<u64>,
   cap: usize,
   id: u64,
   raw_url: &str,
) -> bool {
   if id == 0 || cap == 0 {
      return false;
   }
   let Some(clean) = validate_discord_media_url(raw_url) else {
      return false;
   };
   if let Some(existing) = map.get_mut(&id) {
      if existing != clean {
         existing.clear();
         existing.push_str(clean);
      }
      return true;
   }
   while map.len() >= cap {
      let Some(oldest) = order.pop_front() else {
         break;
      };
      map.remove(&oldest);
   }
   map.insert(id, clean.to_owned());
   order.push_back(id);
   true
}

fn parse_nonzero_id(raw: &str) -> Option<u64> {
   raw.parse::<u64>().ok().filter(|&id| id != 0)
}

/// Parses and validates a `mentionAvatars` snapshot JSON, applies options and
/// bounded cache entries, and returns `(enabled, show_at_symbol,
/// show_role_icons)`. Returns `Err(())` on invalid JSON or oversized batch.
pub fn apply_mention_avatars_snapshot_json(json: &str) -> Result<(bool, bool, bool), ()> {
   let snap: MentionAvatarsSnapshot = serde_json::from_str(json).map_err(|_| ())?;
   if snap.users.len() > MAX_USER_AVATARS || snap.roles.len() > MAX_ROLE_ICONS {
      return Err(());
   }
   let mut users = Vec::with_capacity(snap.users.len());
   for (id_s, url) in &snap.users {
      if let (Some(id), Some(valid)) = (parse_nonzero_id(id_s), validate_discord_media_url(url)) {
         users.push((id, valid.to_owned()));
      }
   }
   let mut roles = Vec::with_capacity(snap.roles.len());
   for (id_s, url) in &snap.roles {
      if let (Some(id), Some(valid)) = (parse_nonzero_id(id_s), validate_discord_media_url(url)) {
         roles.push((id, valid.to_owned()));
      }
   }

   let mut cache = CACHE.write().unwrap_or_else(|e| e.into_inner());
   if !snap.enabled {
      cache.clear_all();
      HAS_CACHE_ENTRIES.store(false, Ordering::Release);
      super::wave3_policy::set_mention_avatars_options(true, true);
      return Ok((false, true, true));
   }
   super::wave3_policy::set_mention_avatars_options(snap.show_at_symbol, snap.show_role_icons);
   if snap.replace {
      cache.clear_all();
   }
   for (id, url) in users {
      cache.set_user_avatar(id, &url);
   }
   for (id, url) in roles {
      cache.set_role_icon(id, &url);
   }
   HAS_CACHE_ENTRIES.store(!cache.is_empty(), Ordering::Release);
   Ok((true, snap.show_at_symbol, snap.show_role_icons))
}

/// Lock-free-fast-path lookup for a cached user avatar URL (zero I/O).
#[inline]
#[cfg_attr(not(test), allow(dead_code))]
pub fn lookup_user_avatar(user_id: u64) -> Option<String> {
   if user_id == 0 || !HAS_CACHE_ENTRIES.load(Ordering::Acquire) {
      return None;
   }
   CACHE
      .read()
      .unwrap_or_else(|e| e.into_inner())
      .user_avatar(user_id)
}

/// Lock-free-fast-path lookup for a cached role icon URL (zero I/O).
#[inline]
#[cfg_attr(not(test), allow(dead_code))]
pub fn lookup_role_icon(role_id: u64) -> Option<String> {
   if role_id == 0 || !HAS_CACHE_ENTRIES.load(Ordering::Acquire) {
      return None;
   }
   CACHE
      .read()
      .unwrap_or_else(|e| e.into_inner())
      .role_icon(role_id)
}

/// Clears all cached user avatar and role icon entries and resets policy
/// options to defaults.
pub fn clear_mention_avatars() {
   clear_all();
   super::wave3_policy::set_mention_avatars_options(true, true);
}

/// Clears all cached user avatar and role icon entries.
pub fn clear_all() {
   let mut cache = CACHE.write().unwrap_or_else(|e| e.into_inner());
   cache.clear_all();
   HAS_CACHE_ENTRIES.store(false, Ordering::Release);
}

#[cfg(test)]
pub fn cache_counts() -> (usize, usize) {
   CACHE.read().unwrap_or_else(|e| e.into_inner()).counts()
}
