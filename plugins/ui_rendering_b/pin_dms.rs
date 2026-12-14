//! `PinDMs` native plugin (`pinDms`).

use std::collections::BTreeMap;
use std::sync::{LazyLock, PoisonError, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::helpers::{
    MAX_CACHE_ENTRIES, MAX_ID_LEN, MAX_PIN_DM_CATEGORIES_PER_USER,
    MAX_PIN_DM_CHANNELS_PER_CATEGORY, MAX_PIN_DM_NAME_CHARS, MAX_PIN_DM_USERS,
    cap_timestamp_map_before_insert, non_empty_str, setting_bool_with_alias, setting_select_value,
    truncate_chars,
};
use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, SelectChoice, SettingDef, SettingKind,
    snowflake_timestamp_ms,
};

const PIN_ORDER_OPTIONS: &[SelectChoice] = &[
    SelectChoice {
        label: "Most recent message",
        value: "0",
    },
    SelectChoice {
        label: "Custom (right click channels to reorder)",
        value: "1",
    },
];

const PIN_DMS_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "pinOrder",
        label: "Pin Order",
        description: "Which order should pinned DMs be displayed in?",
        kind: SettingKind::Select {
            default: "0",
            options: PIN_ORDER_OPTIONS,
        },
        requires_restart: false,
    },
    SettingDef {
        key: "canCollapseDmSection",
        label: "Can Collapse DM Section",
        description: "Allow uncategorised DMs section to be collapsable",
        kind: SettingKind::Bool { default: false },
        requires_restart: false,
    },
    SettingDef {
        key: "dmSectionCollapsed",
        label: "DM Section Collapsed",
        description: "Collapse DM section",
        kind: SettingKind::Bool { default: false },
        requires_restart: false,
    },
    SettingDef {
        key: "userBasedCategoryList",
        label: "User Based Category List",
        description: "",
        kind: SettingKind::String {
            default: "{}",
            placeholder: "{}",
        },
        requires_restart: false,
    },
];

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

static PIN_DMS_STATE: LazyLock<RwLock<PinDmsStore>> =
    LazyLock::new(|| RwLock::new(PinDmsStore::default()));

/// Returns a snapshot of the live in-memory `PinDmsStore`.
pub fn pin_dms_snapshot() -> PinDmsStore {
    PIN_DMS_STATE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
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
    settings: PIN_DMS_SETTINGS,
};

impl NativePlugin for PinDmsPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &PIN_DMS_SPEC
    }

    fn on_enable(&self, ctx: &PluginContext<'_>) {
        let loaded = PinDmsStore::from_value(&ctx.load_store());
        let snapshot = {
            let mut st = PIN_DMS_STATE
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            if !loaded.user_categories.is_empty() || !loaded.last_message_ts.is_empty() {
                *st = loaded;
            }
            st.sync_from_context_in_memory(ctx);
            st.to_value()
        };
        ctx.save_store(&snapshot);
        self.sync_theme(ctx);
    }

    fn on_settings_changed(&self, ctx: &PluginContext<'_>) {
        let snapshot = {
            let mut st = PIN_DMS_STATE
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            st.sync_from_context_in_memory(ctx);
            st.to_value()
        };
        ctx.save_store(&snapshot);
        self.sync_theme(ctx);
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        let snapshot = {
            let mut st = PIN_DMS_STATE
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            let val = if !st.user_categories.is_empty() || !st.last_message_ts.is_empty() {
                Some(st.to_value())
            } else {
                None
            };
            *st = PinDmsStore::default();
            val
        };
        if let Some(val) = snapshot {
            ctx.save_store(&val);
        }
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        let order = if setting_select_value(ctx, "pinOrder") == "1" {
            1
        } else {
            0
        };
        let can_collapse = ctx.bool("canCollapseDmSection");
        let collapsed = setting_bool_with_alias(ctx, "dmSectionCollapsed", "dmSectioncollapsed");

        let collapse_header_rule = if can_collapse {
            ".vc-pindms-dm-header { cursor: pointer; user-select: none; }\n\
             .vc-pindms-collapse-icon { display: inline-flex; transition: transform 150ms ease; }\n"
        } else {
            ".vc-pindms-collapse-icon { display: none; }\n"
        };
        let collapsed_list_rule = if collapsed {
            ".vc-pindms-uncategorised-list { display: none !important; }\n\
             .vc-pindms-collapse-icon { transform: rotate(-90deg); }\n"
        } else {
            ".vc-pindms-uncategorised-list { display: block; }\n"
        };

        let snapshot = pin_dms_snapshot();
        let pinned_total: usize = snapshot
            .user_categories
            .iter()
            .flat_map(|(uid, cats)| {
                cats.iter()
                    .map(|cat| snapshot.ordered_channels(uid, &cat.id).len())
            })
            .sum();

        Some(format!(
            ":root {{\n\
               --phencord-pindms-order: {order};\n\
               --phencord-pindms-can-collapse: {};\n\
               --phencord-pindms-collapsed: {};\n\
               --phencord-pindms-pinned-count: {pinned_total};\n\
             }}\n\
             .vc-pindms-section-container {{ padding: 4px 8px; }}\n\
             {collapse_header_rule}\
             {collapsed_list_rule}",
            u8::from(can_collapse),
            u8::from(collapsed),
        ))
    }

    fn on_incoming_message(&self, msg: &mut Value, _ctx: &PluginContext<'_>) -> bool {
        if msg.get("guild_id").is_some_and(|v| !v.is_null()) {
            return false;
        }
        let Some(channel_id) = non_empty_str(msg, "channel_id") else {
            return false;
        };
        let Some(ts_ms) = non_empty_str(msg, "id").and_then(snowflake_timestamp_ms) else {
            return false;
        };
        // Update bounded in-memory activity cache only; persisted in `on_disable()` to avoid
        // synchronous disk writes on Discord's message parser thread.
        let mut st = PIN_DMS_STATE
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        st.record_channel_activity(channel_id, ts_ms);
        false
    }
}
