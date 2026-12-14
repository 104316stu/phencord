//! ImplicitRelationships and KeepCurrentChannel plugins.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, PoisonError, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, SettingDef, SettingKind,
};

use super::helpers::{unix_ms_now, MAX_PERSISTED_ENTRIES};

// ---------------------------------------------------------------------------
// 4. ImplicitRelationships
// ---------------------------------------------------------------------------

static IMPLICIT_RELATIONSHIPS_SETTINGS: &[SettingDef] = &[SettingDef {
    key: "sortByAffinity",
    label: "Sort By Affinity",
    description: "Whether to sort implicit relationships by their affinity to you.",
    kind: SettingKind::Bool { default: true },
    requires_restart: true,
}];

pub static IMPLICIT_RELATIONSHIPS_SPEC: PluginSpec = PluginSpec {
    id: "implicitRelationships",
    name: "ImplicitRelationships",
    description: "Shows your implicit relationships in the Friends tab.",
    authors: &["aerosstube"],
    tags: &["Friends", "Servers"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(HookCaps::GATEWAY.0 | HookCaps::LOCAL_STORE.0),
    settings: IMPLICIT_RELATIONSHIPS_SETTINGS,
};

#[derive(Clone, Debug, PartialEq)]
pub struct ImplicitRelationshipEntry {
    pub user_id: String,
    pub username: String,
    pub affinity: f64,
    pub mutual_guilds: u32,
    pub is_explicit_friend: bool,
}

static IMPLICIT_RELATIONSHIPS_SORT_BY_AFFINITY: AtomicBool = AtomicBool::new(true);
static IMPLICIT_AFFINITY_MAP: LazyLock<RwLock<BTreeMap<String, ImplicitRelationshipEntry>>> =
    LazyLock::new(|| RwLock::new(BTreeMap::new()));

/// Returns a sorted snapshot of live implicit relationships observed via Gateway events.
#[allow(dead_code)]
pub fn implicit_relationships_snapshot(ctx: &PluginContext<'_>) -> Vec<ImplicitRelationshipEntry> {
    let entries: Vec<ImplicitRelationshipEntry> = IMPLICIT_AFFINITY_MAP
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .values()
        .cloned()
        .collect();
    implicit_relationships_filter_and_sort(&entries, ctx)
}

/// Filters out explicit friends and sorts implicit relationships according to `sortByAffinity`.
pub fn implicit_relationships_filter_and_sort(
    entries: &[ImplicitRelationshipEntry],
    ctx: &PluginContext<'_>,
) -> Vec<ImplicitRelationshipEntry> {
    let sort_by_affinity = ctx.bool("sortByAffinity");
    let mut out: Vec<ImplicitRelationshipEntry> = entries
        .iter()
        .filter(|e| !e.is_explicit_friend && (e.affinity > 0.0 || e.mutual_guilds > 0))
        .cloned()
        .collect();

    if sort_by_affinity {
        out.sort_by(|a, b| {
            b.affinity
                .total_cmp(&a.affinity)
                .then_with(|| b.mutual_guilds.cmp(&a.mutual_guilds))
                .then_with(|| {
                    a.username
                        .to_ascii_lowercase()
                        .cmp(&b.username.to_ascii_lowercase())
                })
                .then_with(|| a.user_id.cmp(&b.user_id))
        });
    } else {
        out.sort_by(|a, b| {
            a.username
                .to_ascii_lowercase()
                .cmp(&b.username.to_ascii_lowercase())
                .then_with(|| a.user_id.cmp(&b.user_id))
        });
    }
    out
}

/// Returns whether `ImplicitRelationships` currently prefers affinity sorting.
pub fn implicit_relationships_sort_by_affinity() -> bool {
    IMPLICIT_RELATIONSHIPS_SORT_BY_AFFINITY.load(Ordering::Acquire)
}

pub(super) struct ImplicitRelationshipsPlugin;

impl NativePlugin for ImplicitRelationshipsPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &IMPLICIT_RELATIONSHIPS_SPEC
    }

    fn on_enable(&self, ctx: &PluginContext<'_>) {
        IMPLICIT_RELATIONSHIPS_SORT_BY_AFFINITY
            .store(ctx.bool("sortByAffinity"), Ordering::Release);
    }

    fn on_settings_changed(&self, ctx: &PluginContext<'_>) {
        IMPLICIT_RELATIONSHIPS_SORT_BY_AFFINITY
            .store(ctx.bool("sortByAffinity"), Ordering::Release);
    }

    fn on_gateway_event(&self, event: &str, data: &Value, _ctx: &PluginContext<'_>) {
        let self_id = crate::plugins::api::current_user_id().map(|id| id.to_string());
        let mut map = IMPLICIT_AFFINITY_MAP
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        match event {
            "READY" => {
                if let Some(rels) = data.get("relationships").and_then(Value::as_array) {
                    for rel in rels {
                        let uid = rel
                            .get("id")
                            .or_else(|| rel.get("user").and_then(|u| u.get("id")))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if uid.is_empty() {
                            continue;
                        }
                        let rtype = rel.get("type").and_then(Value::as_u64).unwrap_or(0);
                        let uname = rel
                            .get("user")
                            .and_then(|u| u.get("username"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        if rtype == 1 {
                            if let Some(e) = map.get_mut(uid) {
                                e.is_explicit_friend = true;
                            } else if map.len() < MAX_PERSISTED_ENTRIES {
                                map.insert(
                                    uid.to_owned(),
                                    ImplicitRelationshipEntry {
                                        user_id: uid.to_owned(),
                                        username: uname,
                                        affinity: 0.0,
                                        mutual_guilds: 0,
                                        is_explicit_friend: true,
                                    },
                                );
                            }
                        }
                    }
                }
            }
            "TYPING_START" | "VOICE_STATE_UPDATE" => {
                let uid = data
                    .get("user_id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if uid.is_empty() || self_id.as_deref() == Some(uid) {
                    return;
                }
                let uname = data
                    .get("member")
                    .and_then(|m| m.get("user"))
                    .and_then(|u| u.get("username"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let weight = if event == "VOICE_STATE_UPDATE" { 1.5 } else { 0.5 };
                if let Some(e) = map.get_mut(uid) {
                    e.affinity = (e.affinity + weight).min(1000.0);
                    if !uname.is_empty() {
                        e.username = uname.to_owned();
                    }
                } else if map.len() < MAX_PERSISTED_ENTRIES {
                    map.insert(
                        uid.to_owned(),
                        ImplicitRelationshipEntry {
                            user_id: uid.to_owned(),
                            username: uname.to_owned(),
                            affinity: weight,
                            mutual_guilds: 1,
                            is_explicit_friend: false,
                        },
                    );
                }
            }
            _ => {}
        }
    }

    fn on_disable(&self, _ctx: &PluginContext<'_>) {
        IMPLICIT_RELATIONSHIPS_SORT_BY_AFFINITY.store(true, Ordering::Release);
        IMPLICIT_AFFINITY_MAP
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

// ---------------------------------------------------------------------------
// 5. KeepCurrentChannel
// ---------------------------------------------------------------------------

pub static KEEP_CURRENT_CHANNEL_SPEC: PluginSpec = PluginSpec {
    id: "keepCurrentChannel",
    name: "KeepCurrentChannel",
    description: "Attempt to navigate to the channel you were in before switching accounts or loading Discord.",
    authors: &["aerosstube"],
    tags: &["Utility", "Organisation"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(HookCaps::LOCAL_STORE.0 | HookCaps::GATEWAY.0),
    settings: &[],
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedChannelLocation {
    pub guild_id: Option<String>,
    pub channel_id: String,
    pub saved_at_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct KeepCurrentChannelPersisted {
    last_location: Option<SavedChannelLocation>,
    by_account: BTreeMap<String, SavedChannelLocation>,
}

impl KeepCurrentChannelPersisted {
    fn enforce_caps(&mut self) {
        while self.by_account.len() > MAX_PERSISTED_ENTRIES {
            let Some(oldest) = self
                .by_account
                .iter()
                .min_by_key(|(_, loc)| loc.saved_at_ms)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.by_account.remove(&oldest);
        }
    }
}

static KEEP_CURRENT_CHANNEL_STATE: LazyLock<RwLock<KeepCurrentChannelPersisted>> =
    LazyLock::new(|| RwLock::new(KeepCurrentChannelPersisted::default()));

fn record_channel_inner(
    account_id: Option<&str>,
    guild_id: Option<&str>,
    channel_id: &str,
    now_ms: u64,
    ctx: Option<&PluginContext<'_>>,
    async_save: bool,
) {
    let clean_channel = channel_id.trim();
    if clean_channel.is_empty() {
        return;
    }
    let clean_guild = guild_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let clean_acct = account_id.map(str::trim).filter(|s| !s.is_empty());

    let serialized = {
        let mut st = KEEP_CURRENT_CHANNEL_STATE
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let last_same = st.last_location.as_ref().is_some_and(|prev| {
            prev.channel_id == clean_channel && prev.guild_id == clean_guild
        });
        let acct_same = match clean_acct {
            Some(acct) => st.by_account.get(acct).is_some_and(|prev| {
                prev.channel_id == clean_channel && prev.guild_id == clean_guild
            }),
            None => true,
        };
        if async_save && last_same && acct_same {
            return;
        }
        let loc = SavedChannelLocation {
            guild_id: clean_guild,
            channel_id: clean_channel.to_owned(),
            saved_at_ms: now_ms,
        };
        st.last_location = Some(loc.clone());
        if let Some(acct) = clean_acct {
            if !st.by_account.contains_key(acct) {
                while st.by_account.len() >= MAX_PERSISTED_ENTRIES {
                    let Some(oldest) = st
                        .by_account
                        .iter()
                        .min_by_key(|(_, loc)| loc.saved_at_ms)
                        .map(|(k, _)| k.clone())
                    else {
                        break;
                    };
                    st.by_account.remove(&oldest);
                }
            }
            st.by_account.insert(acct.to_owned(), loc);
        }
        serde_json::to_value(&*st).ok()
    };
    if let (Some(c), Some(val)) = (ctx, serialized) {
        if async_save {
            c.save_store_async(val);
        } else {
            c.save_store(&val);
        }
    }
}

/// Persists the currently active guild/channel location (globally and optionally per account).
pub fn keep_current_channel_record(
    account_id: Option<&str>,
    guild_id: Option<&str>,
    channel_id: &str,
    now_ms: u64,
    ctx: Option<&PluginContext<'_>>,
) {
    record_channel_inner(account_id, guild_id, channel_id, now_ms, ctx, false);
}

/// Returns the saved channel location to navigate back to on `CONNECTION_OPEN` / account switch.
pub fn keep_current_channel_restore(account_id: Option<&str>) -> Option<SavedChannelLocation> {
    let st = KEEP_CURRENT_CHANNEL_STATE
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(acct) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(loc) = st.by_account.get(acct) {
            return Some(loc.clone());
        }
    }
    st.last_location.clone()
}

pub(super) struct KeepCurrentChannelPlugin;

impl NativePlugin for KeepCurrentChannelPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &KEEP_CURRENT_CHANNEL_SPEC
    }

    fn on_enable(&self, ctx: &PluginContext<'_>) {
        if let Ok(mut loaded) =
            serde_json::from_value::<KeepCurrentChannelPersisted>(ctx.load_store())
        {
            loaded.enforce_caps();
            *KEEP_CURRENT_CHANNEL_STATE
                .write()
                .unwrap_or_else(PoisonError::into_inner) = loaded;
        }
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        *KEEP_CURRENT_CHANNEL_STATE
            .write()
            .unwrap_or_else(PoisonError::into_inner) = KeepCurrentChannelPersisted::default();
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn on_gateway_event(&self, event: &str, data: &Value, ctx: &PluginContext<'_>) {
        let self_id = crate::plugins::api::current_user_id().map(|id| id.to_string());
        let should_record = match event {
            "MESSAGE_ACK" => true,
            "TYPING_START" => {
                let uid = data
                    .get("user_id")
                    .and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|n| n.to_string())));
                uid.is_some() && uid == self_id
            }
            _ => false,
        };
        if !should_record {
            return;
        }
        let Some(ch) = data
            .get("channel_id")
            .and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|n| n.to_string())))
        else {
            return;
        };
        let guild = data
            .get("guild_id")
            .and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|n| n.to_string())));
        let now_ms = unix_ms_now();
        record_channel_inner(
            self_id.as_deref(),
            guild.as_deref(),
            &ch,
            now_ms,
            Some(ctx),
            true,
        );
    }
}
