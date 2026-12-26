//! Bounded cache and UI helpers for `showConnections`.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   VecDeque,
};

use phencord_sdk::BoundedCache;
use serde::Serialize;

use crate::{
   parse::{
      MAX_STR_BYTES,
      UserProfileResponse,
      is_valid_snowflake,
      truncate_utf8,
   },
   urls::{
      build_connection_url,
      has_unsafe_chars,
      platform_display_name,
      platform_icon_name,
   },
};

pub const MAX_CACHED_USERS: usize = 1024;
const MAX_PANEL_JSON_BYTES: usize = 32 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConnectionEntry {
   pub platform:    String,
   pub label:       String,
   pub name:        String,
   pub verified:    bool,
   pub profile_url: Option<String>,
   pub icon_name:   &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UserConnections {
   pub user_id:      String,
   pub display_name: String,
   pub accounts:     Vec<ConnectionEntry>,
}

#[derive(Debug)]
pub struct ConnectionsCache {
   entries:      BTreeMap<String, UserConnections>,
   order:        VecDeque<String>,
   last_user_id: Option<String>,
   /// Everybody whose profile has been read, also those without accounts.
   known:        BoundedCache<()>,
}

impl Default for ConnectionsCache {
   fn default() -> Self {
      Self {
         entries:      BTreeMap::new(),
         order:        VecDeque::new(),
         last_user_id: None,
         known:        BoundedCache::new(MAX_CACHED_USERS),
      }
   }
}

impl ConnectionsCache {
   pub fn is_known(&self, user_id: &str) -> bool {
      self.known.contains_key(user_id)
   }

   pub fn mark_known(&mut self, user_id: &str) {
      self.known.insert(user_id.to_owned(), ());
   }

   pub fn clear(&mut self) {
      self.entries.clear();
      self.order.clear();
      self.last_user_id = None;
      self.known.clear();
   }

   pub fn len(&self) -> usize {
      self.entries.len()
   }

   pub fn is_empty(&self) -> bool {
      self.entries.is_empty()
   }

   pub fn get(&self, user_id: &str) -> Option<&UserConnections> {
      self.entries.get(user_id)
   }

   pub fn last_user(&self) -> Option<&UserConnections> {
      let uid = self.last_user_id.as_deref()?;
      self.entries.get(uid)
   }

   pub(crate) fn record_profile(&mut self, profile: &UserProfileResponse) -> Option<String> {
      let user = profile.user.as_ref()?;
      let uid = user.id.as_deref().filter(|s| is_valid_snowflake(s))?;
      self.mark_known(uid);
      let display_name = user
         .global_name
         .as_deref()
         .or(user.username.as_deref())
         .map(str::trim)
         .filter(|s| !s.is_empty() && !has_unsafe_chars(s))
         .map_or_else(
            || uid.to_owned(),
            |s| truncate_utf8(s, MAX_STR_BYTES).to_owned(),
         );

      let mut accounts = Vec::with_capacity(profile.connected_accounts.len());
      for raw in &profile.connected_accounts {
         let Some(platform_raw) = raw.platform.as_deref() else {
            continue;
         };
         let platform = truncate_utf8(platform_raw.trim(), 32).to_ascii_lowercase();
         if platform.is_empty() || has_unsafe_chars(&platform) {
            continue;
         }
         let raw_name = raw.name.as_deref().unwrap_or("").trim();
         if raw_name.is_empty() || has_unsafe_chars(raw_name) {
            continue;
         }
         let name = truncate_utf8(raw_name, MAX_STR_BYTES).to_owned();
         let raw_id = raw.id.as_deref().unwrap_or("").trim();
         let profile_url = build_connection_url(&platform, raw_id, &name);
         let label = platform_display_name(&platform).to_owned();
         let icon_name = platform_icon_name(&platform);
         accounts.push(ConnectionEntry {
            platform,
            label,
            name,
            verified: raw.verified == Some(true),
            profile_url,
            icon_name,
         });
      }

      if accounts.is_empty() {
         if self.entries.remove(uid).is_some() {
            if let Some(pos) = self.order.iter().position(|existing| existing == uid) {
               self.order.remove(pos);
            }
            if self.last_user_id.as_deref() == Some(uid) {
               self.last_user_id = self.order.back().cloned();
            }
            return Some(uid.to_owned());
         }
         return None;
      }

      if !self.entries.contains_key(uid) {
         while self.order.len() >= MAX_CACHED_USERS {
            if let Some(oldest) = self.order.pop_front() {
               self.entries.remove(&oldest);
            }
         }
         self.order.push_back(uid.to_owned());
      } else if let Some(pos) = self.order.iter().position(|existing| existing == uid) {
         self.order.remove(pos);
         self.order.push_back(uid.to_owned());
      }

      let record = UserConnections {
         user_id: uid.to_owned(),
         display_name,
         accounts,
      };
      self.entries.insert(uid.to_owned(), record);
      self.last_user_id = Some(uid.to_owned());
      Some(uid.to_owned())
   }

   pub fn panel_snapshot_json(&self, icon_spacing_px: f32) -> String {
      #[derive(Serialize)]
      struct Snapshot<'a> {
         #[serde(rename = "iconSpacing")]
         icon_spacing: f32,
         #[serde(rename = "cachedUsers")]
         cached_users: usize,
         active:       Option<&'a UserConnections>,
      }
      let snap = Snapshot {
         icon_spacing: icon_spacing_px,
         cached_users: self.entries.len(),
         active:       self.last_user(),
      };
      serde_json::to_string(&snap)
         .ok()
         .filter(|s| s.len() <= MAX_PANEL_JSON_BYTES)
         .unwrap_or_else(|| {
            serde_json::json!({
                "iconSpacing": icon_spacing_px,
                "cachedUsers": self.entries.len(),
                "active": serde_json::Value::Null
            })
            .to_string()
         })
   }
}

pub fn spacing_gap_px(icon_spacing: &str) -> f32 {
   match icon_spacing {
      "0" => 2.0,
      "2" => 10.0,
      _ => 6.0,
   }
}
