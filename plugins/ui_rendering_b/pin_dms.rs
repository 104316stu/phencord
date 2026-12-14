//! `PinDMs` native plugin (`pinDms`).

#[cfg(test)]
use std::collections::BTreeMap;

#[cfg(test)]
use serde::{Deserialize, Serialize};
#[cfg(test)]
use serde_json::{Value, json};

#[cfg(test)]
use super::helpers::{
    MAX_CACHE_ENTRIES, MAX_ID_LEN, MAX_PIN_DM_CATEGORIES_PER_USER,
    MAX_PIN_DM_CHANNELS_PER_CATEGORY, MAX_PIN_DM_NAME_CHARS, MAX_PIN_DM_USERS,
    cap_timestamp_map_before_insert, setting_bool_with_alias, setting_select_value,
    truncate_chars,
};
#[cfg(test)]
use crate::plugins::api::PluginContext;
use crate::plugins::api::{HookCaps, NativePlugin, PluginSpec};

#[cfg(test)]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PinDmCategory {
    pub id: String,
    pub name: String,
    pub color: u32,
    pub collapsed: bool,
    #[serde(alias = "ids")]
    pub channels: Vec<String>,
}

#[cfg(test)]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PinDmsStore {
    /// `0` = Most recent message, `1` = Custom order.
    pub pin_order: u8,
    pub can_collapse_dm_section: bool,
    pub dm_section_collapsed: bool,
    /// `user_id` -> ordered list of pinned DM categories.
    pub user_categories: BTreeMap<String, Vec<PinDmCategory>>,
    /// `channel_id` -> last message UTC timestamp in ms (used when `pin_order == 0`).
    pub last_message_ts: BTreeMap<String, u64>,
}

#[cfg(test)]
impl PinDmsStore {
    fn enforce_caps(&mut self) {
        while self.user_categories.len() > MAX_PIN_DM_USERS {
            if self.user_categories.pop_last().is_none() {
                break;
            }
        }
        for cats in self.user_categories.values_mut() {
            cats.truncate(MAX_PIN_DM_CATEGORIES_PER_USER);
            for cat in cats.iter_mut() {
                cat.id = truncate_chars(&cat.id, MAX_ID_LEN);
                cat.name = truncate_chars(&cat.name, MAX_PIN_DM_NAME_CHARS);
                cat.channels.truncate(MAX_PIN_DM_CHANNELS_PER_CATEGORY);
                for ch in &mut cat.channels {
                    if ch.len() > MAX_ID_LEN {
                        *ch = truncate_chars(ch, MAX_ID_LEN);
                    }
                }
            }
        }
        while self.last_message_ts.len() > MAX_CACHE_ENTRIES {
            let Some(oldest_key) = self
                .last_message_ts
                .iter()
                .min_by_key(|(_, &ts)| ts)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.last_message_ts.remove(&oldest_key);
        }
    }

    pub fn from_value(val: &Value) -> Self {
        let mut store: Self = serde_json::from_value(val.clone()).unwrap_or_default();
        store.enforce_caps();
        store
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({}))
    }

    /// Applies all 4 settings from `ctx` into this store without touching disk (safe under locks).
    fn sync_from_context_in_memory(&mut self, ctx: &PluginContext<'_>) {
        let order_raw = setting_select_value(ctx, "pinOrder");
        self.pin_order = if order_raw == "1" { 1 } else { 0 };
        self.can_collapse_dm_section = ctx.bool("canCollapseDmSection");
        self.dm_section_collapsed =
            setting_bool_with_alias(ctx, "dmSectionCollapsed", "dmSectioncollapsed");

        // Parse `userBasedCategoryList` from either a JSON object or a JSON-encoded string.
        let parsed_categories: Option<BTreeMap<String, Vec<PinDmCategory>>> = ctx
            .config
            .plugin_settings
            .get(ctx.spec.id)
            .and_then(|m| m.get("userBasedCategoryList"))
            .and_then(|v| match v {
                Value::Object(_) => serde_json::from_value(v.clone()).ok(),
                Value::String(s) => serde_json::from_str(s).ok(),
                _ => None,
            })
            .or_else(|| {
                let raw = ctx.str("userBasedCategoryList");
                serde_json::from_str(raw).ok()
            });

        if let Some(cats) = parsed_categories {
            if !cats.is_empty() {
                for (uid, list) in cats {
                    for cat in list {
                        self.upsert_category(&uid, cat);
                    }
                }
            }
        }
        self.enforce_caps();
    }

    /// Synchronizes all 4 settings from `ctx` into this store and persists via `ctx.save_store()`.
    /// Callers holding `PIN_DMS_STATE` MUST call `sync_from_context_in_memory` and drop the lock first.
    #[allow(dead_code)]
    pub fn sync_from_context(&mut self, ctx: &PluginContext<'_>) {
        self.sync_from_context_in_memory(ctx);
        ctx.save_store(&self.to_value());
    }

    pub fn upsert_category(&mut self, user_id: &str, mut category: PinDmCategory) {
        if user_id.is_empty() || user_id.len() > MAX_ID_LEN {
            return;
        }
        if !self.user_categories.contains_key(user_id)
            && self.user_categories.len() >= MAX_PIN_DM_USERS
        {
            return;
        }
        category.id = truncate_chars(&category.id, MAX_ID_LEN);
        category.name = truncate_chars(&category.name, MAX_PIN_DM_NAME_CHARS);
        category.channels.truncate(MAX_PIN_DM_CHANNELS_PER_CATEGORY);
        let list = self.user_categories.entry(user_id.to_owned()).or_default();
        if let Some(existing) = list.iter_mut().find(|c| c.id == category.id) {
            *existing = category;
        } else if list.len() < MAX_PIN_DM_CATEGORIES_PER_USER {
            list.push(category);
        }
    }

    #[allow(dead_code)]
    pub fn pin_channel(&mut self, user_id: &str, category_id: &str, channel_id: &str) -> bool {
        if channel_id.is_empty() || channel_id.len() > MAX_ID_LEN {
            return false;
        }
        let Some(list) = self.user_categories.get_mut(user_id) else {
            return false;
        };
        let Some(cat) = list.iter_mut().find(|c| c.id == category_id) else {
            return false;
        };
        if cat.channels.len() >= MAX_PIN_DM_CHANNELS_PER_CATEGORY
            || cat.channels.iter().any(|c| c == channel_id)
        {
            return false;
        }
        cat.channels.push(channel_id.to_owned());
        true
    }

    #[allow(dead_code)]
    pub fn unpin_channel(&mut self, user_id: &str, channel_id: &str) -> bool {
        let Some(list) = self.user_categories.get_mut(user_id) else {
            return false;
        };
        let mut removed = false;
        for cat in list.iter_mut() {
            let before = cat.channels.len();
            cat.channels.retain(|c| c != channel_id);
            if cat.channels.len() != before {
                removed = true;
            }
        }
        removed
    }

    #[allow(dead_code)]
    pub fn reorder_channel(
        &mut self,
        user_id: &str,
        category_id: &str,
        channel_id: &str,
        new_index: usize,
    ) -> bool {
        let Some(list) = self.user_categories.get_mut(user_id) else {
            return false;
        };
        let Some(cat) = list.iter_mut().find(|c| c.id == category_id) else {
            return false;
        };
        let Some(pos) = cat.channels.iter().position(|c| c == channel_id) else {
            return false;
        };
        let item = cat.channels.remove(pos);
        let dest = new_index.min(cat.channels.len());
        cat.channels.insert(dest, item);
        true
    }

    pub fn record_channel_activity(&mut self, channel_id: &str, ts_ms: u64) -> bool {
        let is_pinned = self
            .user_categories
            .values()
            .flat_map(|cats| cats.iter())
            .any(|cat| cat.channels.iter().any(|c| c == channel_id));
        if !is_pinned {
            return false;
        }
        let prev = self.last_message_ts.get(channel_id).copied().unwrap_or(0);
        if ts_ms > prev {
            cap_timestamp_map_before_insert(&mut self.last_message_ts, channel_id, MAX_CACHE_ENTRIES);
            self.last_message_ts.insert(channel_id.to_owned(), ts_ms);
            true
        } else {
            false
        }
    }

    /// Returns pinned channel IDs in `category_id`, ordered according to `self.pin_order`.
    pub fn ordered_channels(&self, user_id: &str, category_id: &str) -> Vec<String> {
        let Some(cat) = self
            .user_categories
            .get(user_id)
            .and_then(|cats| cats.iter().find(|c| c.id == category_id))
        else {
            return Vec::new();
        };

        if self.pin_order == 1 {
            return cat.channels.clone();
        }

        let mut indexed: Vec<(usize, &String)> = cat.channels.iter().enumerate().collect();
        indexed.sort_by(|(idx_a, ch_a), (idx_b, ch_b)| {
            let ts_a = self.last_message_ts.get(*ch_a).copied().unwrap_or(0);
            let ts_b = self.last_message_ts.get(*ch_b).copied().unwrap_or(0);
            ts_b.cmp(&ts_a).then_with(|| idx_a.cmp(idx_b))
        });
        indexed.into_iter().map(|(_, ch)| ch.clone()).collect()
    }
}

pub struct PinDmsPlugin;

pub const PIN_DMS_SPEC: PluginSpec = PluginSpec {
    id: "pinDms",
    name: "PinDMs",
    description: "Discord already has this: right-click a DM and pin it.",
    authors: &["aerosstube"],
    tags: &["Friends", "Organisation"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::NONE,
    settings: &[],
};

impl NativePlugin for PinDmsPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &PIN_DMS_SPEC
    }
}
