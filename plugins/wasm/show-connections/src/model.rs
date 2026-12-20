//! Bounded cache and UI helpers for `showConnections`.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, VecDeque};

use phencord_sdk::{UiAncestorInfo, UiNodeSnapshot};
use serde::Serialize;

use crate::parse::{is_valid_snowflake, truncate_utf8, UserProfileResponse, MAX_STR_BYTES};
use crate::urls::{build_connection_url, has_unsafe_chars, platform_display_name, platform_icon_name};

pub const MAX_CACHED_USERS: usize = 1024;
const MAX_PANEL_JSON_BYTES: usize = 32 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConnectionEntry {
    pub platform: String,
    pub label: String,
    pub name: String,
    pub verified: bool,
    pub profile_url: Option<String>,
    pub icon_name: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UserConnections {
    pub user_id: String,
    pub display_name: String,
    pub accounts: Vec<ConnectionEntry>,
}

#[derive(Debug, Default)]
pub struct ConnectionsCache {
    entries: BTreeMap<String, UserConnections>,
    order: VecDeque<String>,
    last_user_id: Option<String>,
}

impl ConnectionsCache {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.last_user_id = None;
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
        let display_name = user
            .global_name
            .as_deref()
            .or(user.username.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty() && !has_unsafe_chars(s))
            .map_or_else(|| uid.to_owned(), |s| truncate_utf8(s, MAX_STR_BYTES).to_owned());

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

    pub fn panel_snapshot_json(&self, icon_size_px: f32, icon_spacing_px: f32) -> String {
        #[derive(Serialize)]
        struct Snapshot<'a> {
            #[serde(rename = "iconSize")]
            icon_size: f32,
            #[serde(rename = "iconSpacing")]
            icon_spacing: f32,
            #[serde(rename = "cachedUsers")]
            cached_users: usize,
            active: Option<&'a UserConnections>,
        }
        let snap = Snapshot {
            icon_size: icon_size_px,
            icon_spacing: icon_spacing_px,
            cached_users: self.entries.len(),
            active: self.last_user(),
        };
        serde_json::to_string(&snap)
            .ok()
            .filter(|s| s.len() <= MAX_PANEL_JSON_BYTES)
            .unwrap_or_else(|| {
                serde_json::json!({
                    "iconSize": icon_size_px,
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

fn id_from_str(candidate: &str) -> Option<String> {
    if let Some(rest) = candidate.strip_prefix("rail-dm-") {
        let mut parts = rest.split('-');
        let _ch = parts.next();
        if let Some(uid) = parts.next() {
            if is_valid_snowflake(uid) {
                return Some(uid.to_owned());
            }
        }
    }
    for prefix in [
        "profile-connections-",
        "profile-body-",
        "popout-frame-",
        "member-row-",
    ] {
        if let Some(rest) = candidate.strip_prefix(prefix) {
            if prefix == "member-row-" && rest.starts_with("host-") {
                continue;
            }
            if let Some(uid) = rest.split(['-', '.']).next() {
                if is_valid_snowflake(uid) {
                    return Some(uid.to_owned());
                }
            }
        }
    }
    None
}

fn ancestor_user_id(ancestors: &[UiAncestorInfo]) -> Option<String> {
    for a in ancestors {
        for cand in [a.id_name.as_deref(), a.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some(uid) = id_from_str(cand) {
                return Some(uid);
            }
        }
        if let Some(num) = a.id_number {
            let s = num.to_string();
            if is_valid_snowflake(&s) {
                return Some(s);
            }
        }
    }
    None
}

pub fn extract_user_id_from_node(node: &UiNodeSnapshot) -> Option<String> {
    for cand in [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(uid) = id_from_str(cand) {
            return Some(uid);
        }
    }
    ancestor_user_id(&node.ancestors)
}
