//! KeepCurrentChannel plugin: tracks the visible pane's channel (via `channel-header` layout and
//! `select_channel` sidebar clicks) and deep-links back to it once per `READY`, refusing unknown
//! guilds so Discord never sends a lurker `PUT /guilds/<id>/members/@me?lurker=true`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, PoisonError, RwLock};

use phencord_common::PhencordConfig;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::plugins::api::actions;
use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, UiNode, UiTarget,
};

use super::helpers::{unix_ms_now, MAX_PERSISTED_ENTRIES};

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
    capabilities: HookCaps(HookCaps::LOCAL_STORE.0 | HookCaps::GATEWAY.0 | HookCaps::UI.0),
    settings: &[],
};

const CHANNEL_HEADER: UiTarget = UiTarget::Id("channel-header");
pub(super) const TARGETS: &[UiTarget] = &[CHANNEL_HEADER];

const MAX_TRACKED_GUILDS: usize = 4096;
const MAX_TRACKED_CHANNELS: usize = 16_384;
const HEADER_POLL_DEBOUNCE_MS: u64 = 250;
const AWAITING_READY_TIMEOUT_MS: u64 = 15_000;
const RESTORE_GUARD_WINDOW_MS: u64 = 3_000;
const PENDING_GUILD_WINDOW_MS: u64 = 5_000;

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
    fn enforce_caps(&mut self, max: usize) {
        while self.by_account.len() > max {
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

    fn has_any(&self) -> bool {
        self.last_location.is_some() || !self.by_account.is_empty()
    }
}

#[derive(Default)]
struct KeepChannelRuntime {
    seen_guilds: HashSet<u64>,
    /// `Some(guild_id)` for guild channels/threads, `None` for DM / group DM channels.
    channel_to_guild: HashMap<u64, Option<u64>>,
    /// Prevents startup `channel-header` frames from clobbering the saved location before `READY`.
    awaiting_ready_since_ms: Option<u64>,
    /// `(target_channel, until_ms)` while a post-`READY` deep link is switching the visible pane.
    restore_guard: Option<(u64, u64)>,
    /// `(guild_id, channel_id, expires_at_ms)` if a saved guild arrives in `GUILD_CREATE` right
    /// after `READY` without being listed in `READY.guilds`.
    pending_guild_restore: Option<(u64, u64, u64)>,
}

static KEEP_CURRENT_CHANNEL_ENABLED: AtomicBool = AtomicBool::new(false);
static LAST_HEADER_POLL_MS: AtomicU64 = AtomicU64::new(0);

static KEEP_CURRENT_CHANNEL_STATE: LazyLock<RwLock<KeepCurrentChannelPersisted>> =
    LazyLock::new(|| RwLock::new(KeepCurrentChannelPersisted::default()));
static RUNTIME: LazyLock<RwLock<KeepChannelRuntime>> =
    LazyLock::new(|| RwLock::new(KeepChannelRuntime::default()));

fn parse_snowflake(v: Option<&Value>) -> Option<u64> {
    let val = v?;
    val.as_str()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .or_else(|| val.as_u64())
        .filter(|&id| id != 0)
}

fn insert_channel_mapping(rt: &mut KeepChannelRuntime, ch_id: u64, guild_id: Option<u64>) {
    if rt.channel_to_guild.contains_key(&ch_id) || rt.channel_to_guild.len() < MAX_TRACKED_CHANNELS
    {
        rt.channel_to_guild.insert(ch_id, guild_id);
    }
}

fn ingest_guild_channels(rt: &mut KeepChannelRuntime, guild_obj: &Value, gid: u64) {
    if rt.seen_guilds.len() < MAX_TRACKED_GUILDS {
        rt.seen_guilds.insert(gid);
    }
    for key in ["channels", "threads"] {
        if let Some(arr) = guild_obj.get(key).and_then(Value::as_array) {
            for ch in arr {
                if let Some(cid) = parse_snowflake(ch.get("id")) {
                    insert_channel_mapping(rt, cid, Some(gid));
                }
            }
        }
    }
}

/// Returns `true` iff `guild_id` was observed in `READY` or `GUILD_CREATE` (and not deleted).
pub(super) fn is_guild_seen(guild_id: u64) -> bool {
    RUNTIME
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .seen_guilds
        .contains(&guild_id)
}

fn persist_store_async(val: Value) {
    let cfg = PhencordConfig::default();
    PluginContext::new(&KEEP_CURRENT_CHANNEL_SPEC, &cfg).save_store_async(val);
}

fn record_channel_inner(
    account_id: Option<&str>,
    guild_id: Option<&str>,
    channel_id: &str,
    now_ms: u64,
    ctx: Option<&PluginContext<'_>>,
    async_save: bool,
) -> Option<Value> {
    let clean_channel = channel_id.trim();
    if clean_channel.is_empty() {
        return None;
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
            return None;
        }
        let loc = SavedChannelLocation {
            guild_id: clean_guild,
            channel_id: clean_channel.to_owned(),
            saved_at_ms: now_ms,
        };
        st.last_location = Some(loc.clone());
        if let Some(acct) = clean_acct {
            if !st.by_account.contains_key(acct) {
                st.enforce_caps(MAX_PERSISTED_ENTRIES.saturating_sub(1));
            }
            st.by_account.insert(acct.to_owned(), loc);
        }
        serde_json::to_value(&*st).ok()
    };
    if let (Some(c), Some(val)) = (ctx, serialized.as_ref()) {
        if async_save {
            c.save_store_async(val.clone());
        } else {
            c.save_store(val);
        }
    }
    serialized
}

/// Persists the currently active guild/channel location (globally and optionally per account).
pub fn keep_current_channel_record(
    account_id: Option<&str>,
    guild_id: Option<&str>,
    channel_id: &str,
    now_ms: u64,
    ctx: Option<&PluginContext<'_>>,
) {
    let _ = record_channel_inner(account_id, guild_id, channel_id, now_ms, ctx, false);
}

/// Returns the saved channel location to navigate back to on `READY` / account switch.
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

/// Records an observed visible or sidebar-selected channel id, preserving guild metadata from
/// Gateway state and skipping pre-restore default frames.
pub(super) fn record_observed_channel(channel_id: u64, explicit_click: bool) {
    if channel_id == 0 || !KEEP_CURRENT_CHANNEL_ENABLED.load(Ordering::Acquire) {
        return;
    }
    let now_ms = unix_ms_now();
    let mapped = {
        let mut rt = RUNTIME.write().unwrap_or_else(PoisonError::into_inner);
        if explicit_click {
            rt.awaiting_ready_since_ms = None;
            rt.restore_guard = None;
            rt.pending_guild_restore = None;
        } else {
            if let Some(since) = rt.awaiting_ready_since_ms {
                if now_ms.saturating_sub(since) < AWAITING_READY_TIMEOUT_MS {
                    return;
                }
                rt.awaiting_ready_since_ms = None;
            }
            if let Some((target, until)) = rt.restore_guard {
                if channel_id == target || now_ms >= until {
                    rt.restore_guard = None;
                } else {
                    return;
                }
            }
        }
        rt.channel_to_guild.get(&channel_id).copied()
    };

    let ch_str = channel_id.to_string();
    let guild_str = match mapped {
        Some(Some(g)) => Some(g.to_string()),
        Some(None) => None,
        None => {
            // Channel not yet in our Gateway map: keep an existing guild_id for this same channel
            // rather than downgrading it to None.
            KEEP_CURRENT_CHANNEL_STATE
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .last_location
                .as_ref()
                .filter(|loc| loc.channel_id == ch_str)
                .and_then(|loc| loc.guild_id.clone())
        }
    };
    let acct = crate::plugins::api::current_user_id().map(|id| id.to_string());
    if let Some(val) =
        record_channel_inner(acct.as_deref(), guild_str.as_deref(), &ch_str, now_ms, None, true)
    {
        persist_store_async(val);
    }
}

/// Second source for sidebar clicks called from `plugin_bus::client_actions::detour_select_channel`.
pub fn keep_current_channel_on_select(channel_id: u64) {
    record_observed_channel(channel_id, true);
}

/// Debounced `channel-header` layout handler that queries the visible pane's channel via actions.
pub(super) fn poll_visible_channel_from_header() {
    if !KEEP_CURRENT_CHANNEL_ENABLED.load(Ordering::Acquire) {
        return;
    }
    let now_ms = unix_ms_now();
    let prev = LAST_HEADER_POLL_MS.load(Ordering::Acquire);
    if prev != 0 && now_ms.saturating_sub(prev) < HEADER_POLL_DEBOUNCE_MS {
        return;
    }
    if LAST_HEADER_POLL_MS
        .compare_exchange(prev, now_ms, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let skip = {
        let rt = RUNTIME.read().unwrap_or_else(PoisonError::into_inner);
        rt.awaiting_ready_since_ms
            .is_some_and(|since| now_ms.saturating_sub(since) < AWAITING_READY_TIMEOUT_MS)
    };
    if skip {
        return;
    }
    actions::visible_channel(|ch| {
        if let Some(ch_id) = ch {
            record_observed_channel(ch_id, false);
        }
    });
}

fn attempt_restore(loc: &SavedChannelLocation, now_ms: u64) {
    let Ok(ch_id) = loc.channel_id.trim().parse::<u64>() else {
        return;
    };
    if ch_id == 0 {
        return;
    }
    let saved_guild = loc
        .guild_id
        .as_deref()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&g| g != 0);
    let mapped_guild = RUNTIME
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .channel_to_guild
        .get(&ch_id)
        .copied()
        .flatten();
    let effective_guild = saved_guild.or(mapped_guild);

    let path = match effective_guild {
        Some(gid) => format!("/channels/{gid}/{ch_id}"),
        None => format!("/channels/@me/{ch_id}"),
    };
    if actions::navigate(&path, is_guild_seen).is_queued() {
        let mut rt = RUNTIME.write().unwrap_or_else(PoisonError::into_inner);
        rt.restore_guard = Some((ch_id, now_ms.saturating_add(RESTORE_GUARD_WINDOW_MS)));
        rt.pending_guild_restore = None;
        log::info!("keepCurrentChannel: restoring {path}");
    } else if let Some(gid) = effective_guild {
        let mut rt = RUNTIME.write().unwrap_or_else(PoisonError::into_inner);
        rt.pending_guild_restore =
            Some((gid, ch_id, now_ms.saturating_add(PENDING_GUILD_WINDOW_MS)));
        log::info!(
            "keepCurrentChannel: deferred/refused restore for unseen guild {gid} (channel {ch_id})"
        );
    }
}

pub(super) struct KeepCurrentChannelPlugin;

impl NativePlugin for KeepCurrentChannelPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &KEEP_CURRENT_CHANNEL_SPEC
    }

    fn on_enable(&self, ctx: &PluginContext<'_>) {
        let mut has_saved = false;
        if let Ok(mut loaded) =
            serde_json::from_value::<KeepCurrentChannelPersisted>(ctx.load_store())
        {
            loaded.enforce_caps(MAX_PERSISTED_ENTRIES);
            has_saved = loaded.has_any();
            *KEEP_CURRENT_CHANNEL_STATE.write().unwrap_or_else(PoisonError::into_inner) = loaded;
        }
        {
            let mut rt = RUNTIME.write().unwrap_or_else(PoisonError::into_inner);
            rt.awaiting_ready_since_ms =
                (has_saved && crate::plugins::api::current_user_id().is_none())
                    .then(unix_ms_now);
            rt.restore_guard = None;
            rt.pending_guild_restore = None;
        }
        LAST_HEADER_POLL_MS.store(0, Ordering::Release);
        KEEP_CURRENT_CHANNEL_ENABLED.store(true, Ordering::Release);
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        KEEP_CURRENT_CHANNEL_ENABLED.store(false, Ordering::Release);
        LAST_HEADER_POLL_MS.store(0, Ordering::Release);
        *KEEP_CURRENT_CHANNEL_STATE.write().unwrap_or_else(PoisonError::into_inner) =
            KeepCurrentChannelPersisted::default();
        *RUNTIME.write().unwrap_or_else(PoisonError::into_inner) = KeepChannelRuntime::default();
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn ui_targets(&self) -> &'static [UiTarget] {
        TARGETS
    }

    fn on_ui(&self, node: &mut UiNode<'_>, _ctx: &PluginContext<'_>) {
        if node.target() != CHANNEL_HEADER {
            return;
        }
        poll_visible_channel_from_header();
    }

    fn on_gateway_event(&self, event: &str, data: &Value, _ctx: &PluginContext<'_>) {
        match event {
            "READY" => {
                let acct = parse_snowflake(data.get("user").and_then(|u| u.get("id")))
                    .or_else(crate::plugins::api::current_user_id)
                    .map(|id| id.to_string());
                {
                    let mut rt = RUNTIME.write().unwrap_or_else(PoisonError::into_inner);
                    *rt = KeepChannelRuntime::default();
                    if let Some(guilds) = data.get("guilds").and_then(Value::as_array) {
                        for g in guilds {
                            if let Some(gid) = parse_snowflake(g.get("id")) {
                                ingest_guild_channels(&mut rt, g, gid);
                            }
                        }
                    }
                    if let Some(dms) = data.get("private_channels").and_then(Value::as_array) {
                        for dm in dms {
                            if let Some(cid) = parse_snowflake(dm.get("id")) {
                                insert_channel_mapping(&mut rt, cid, None);
                            }
                        }
                    }
                }
                if let Some(saved) = keep_current_channel_restore(acct.as_deref()) {
                    attempt_restore(&saved, unix_ms_now());
                }
            }
            "GUILD_CREATE" => {
                let Some(gid) = parse_snowflake(data.get("id")) else {
                    return;
                };
                let now_ms = unix_ms_now();
                let pending = {
                    let mut rt = RUNTIME.write().unwrap_or_else(PoisonError::into_inner);
                    ingest_guild_channels(&mut rt, data, gid);
                    match rt.pending_guild_restore {
                        Some((pg, ch, exp)) if pg == gid && now_ms <= exp => {
                            rt.pending_guild_restore = None;
                            Some(ch)
                        }
                        _ => None,
                    }
                };
                if let Some(ch_id) = pending {
                    let path = format!("/channels/{gid}/{ch_id}");
                    if actions::navigate(&path, is_guild_seen).is_queued() {
                        let mut rt = RUNTIME.write().unwrap_or_else(PoisonError::into_inner);
                        rt.restore_guard =
                            Some((ch_id, now_ms.saturating_add(RESTORE_GUARD_WINDOW_MS)));
                        log::info!("keepCurrentChannel: restored {path} after GUILD_CREATE");
                    }
                }
            }
            "GUILD_DELETE" => {
                if data.get("unavailable").and_then(Value::as_bool) == Some(true) {
                    return;
                }
                if let Some(gid) = parse_snowflake(data.get("id")) {
                    let mut rt = RUNTIME.write().unwrap_or_else(PoisonError::into_inner);
                    rt.seen_guilds.remove(&gid);
                    rt.channel_to_guild.retain(|_, g| *g != Some(gid));
                }
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
                if let Some(cid) = parse_snowflake(data.get("id")) {
                    let gid = parse_snowflake(data.get("guild_id"));
                    let mut rt = RUNTIME.write().unwrap_or_else(PoisonError::into_inner);
                    insert_channel_mapping(&mut rt, cid, gid);
                }
            }
            "CHANNEL_DELETE" => {
                if let Some(cid) = parse_snowflake(data.get("id")) {
                    let mut rt = RUNTIME.write().unwrap_or_else(PoisonError::into_inner);
                    rt.channel_to_guild.remove(&cid);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
pub(super) fn reset_header_debounce_for_tests() {
    LAST_HEADER_POLL_MS.store(0, Ordering::Release);
}
