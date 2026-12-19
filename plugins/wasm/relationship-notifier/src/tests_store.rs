//! Store atomicity, budget-fitting, corrupt-recovery, and account-isolation tests.

use std::collections::BTreeSet;

use phencord_sdk::testing::{MockHost, TestHarness};
use phencord_sdk::{
    Cx, GatewayEvent, HostApi, HostError, LogLevel, NarratorUtterance, Plugin, SettingReader,
    ThemeToken, UiBadge, UiMenuItem, UiPanelItem,
};
use serde_json::{json, Value};

use crate::diff::RelationshipSnapshot;
use crate::store_codec::{
    fit_snapshot_to_budget_counted, shard_key, split_utf8_chunks, MAX_SHARDS_PER_ACCOUNT,
    MAX_SHARD_VALUE_BYTES, MAX_SINGLE_ACCOUNT_BUDGET, MAX_STORE_KEYS, MAX_STORE_TOTAL_BUDGET,
    META_KEY,
};
use crate::RelationshipNotifier;

struct FaultHost {
    inner: MockHost,
    fail_set_substring: Option<String>,
    fail_remove_substring: Option<String>,
    set_keys: Vec<String>,
}

impl FaultHost {
    fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<RelationshipNotifier>(),
            fail_set_substring: None,
            fail_remove_substring: None,
            set_keys: Vec::new(),
        }
    }
}

impl SettingReader for FaultHost {
    fn get_bool(&self, key: &str) -> Option<bool> {
        self.inner.get_bool(key)
    }

    fn get_string(&self, key: &str) -> Option<String> {
        self.inner.get_string(key)
    }

    fn get_number(&self, key: &str) -> Option<f64> {
        self.inner.get_number(key)
    }
}

impl HostApi for FaultHost {
    fn log(&mut self, level: LogLevel, message: &str) {
        self.inner.log(level, message);
    }
    fn now_ms(&mut self) -> Result<u64, HostError> {
        self.inner.now_ms()
    }
    fn unix_ms(&mut self) -> Result<u64, HostError> {
        self.inner.unix_ms()
    }
    fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> {
        self.inner.store_get(key)
    }
    fn store_set(&mut self, key: &str, value: &str) -> Result<(), HostError> {
        self.set_keys.push(key.to_owned());
        if self
            .fail_set_substring
            .as_deref()
            .is_some_and(|needle| key.contains(needle))
        {
            return Err(HostError::LimitExceeded);
        }
        self.inner.store_set(key, value)
    }
    fn store_remove(&mut self, key: &str) -> Result<(), HostError> {
        if self
            .fail_remove_substring
            .as_deref()
            .is_some_and(|needle| key.contains(needle))
        {
            return Err(HostError::LimitExceeded);
        }
        self.inner.store_remove(key)
    }
    fn store_clear(&mut self) -> Result<(), HostError> {
        self.inner.store_clear()
    }
    fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.current_user_id()
    }
    fn is_own_account(&mut self, user_id: &str) -> Result<bool, HostError> {
        self.inner.is_own_account(user_id)
    }
    fn is_foreign_user(&mut self, user_id: &str) -> Result<bool, HostError> {
        self.inner.is_foreign_user(user_id)
    }
    fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_channel_id()
    }
    fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_guild_id()
    }
    fn emit_local_notice(&mut self, channel_id: &str, body: &str) -> Result<(), HostError> {
        self.inner.emit_local_notice(channel_id, body)
    }
    fn set_call_idle_policy(&mut self, a: bool, b: bool) -> Result<(), HostError> {
        self.inner.set_call_idle_policy(a, b)
    }
    fn set_notification_volume_scale(&mut self, s: Option<f32>) -> Result<(), HostError> {
        self.inner.set_notification_volume_scale(s)
    }
    fn set_volume_boost(&mut self, m: Option<f64>) -> Result<(), HostError> {
        self.inner.set_volume_boost(m)
    }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
        self.inner.os_double_click_ms()
    }
    fn request_streamer_mode(&mut self, enable: bool) -> Result<(), HostError> {
        self.inner.request_streamer_mode(enable)
    }
    fn narrator_speak(&mut self, u: &NarratorUtterance) -> Result<(), HostError> {
        self.inner.narrator_speak(u)
    }
    fn narrator_stop(&mut self) -> Result<(), HostError> {
        self.inner.narrator_stop()
    }
    fn show_toast(&mut self, title: &str, body: &str) -> Result<(), HostError> {
        self.inner.show_toast(title, body)
    }
    fn upsert_badge(&mut self, badge: &UiBadge) -> Result<(), HostError> {
        self.inner.upsert_badge(badge)
    }
    fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_badge(id)
    }
    fn upsert_panel_item(&mut self, item: &UiPanelItem) -> Result<(), HostError> {
        self.inner.upsert_panel_item(item)
    }
    fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_panel_item(id)
    }
    fn register_menu_item(&mut self, item: &UiMenuItem) -> Result<(), HostError> {
        self.inner.register_menu_item(item)
    }
    fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.unregister_menu_item(id)
    }
    fn set_css(&mut self, css: &str) -> Result<(), HostError> {
        self.inner.set_css(css)
    }
    fn clear_css(&mut self) -> Result<(), HostError> {
        self.inner.clear_css()
    }
    fn set_semantic_tokens(&mut self, tokens: &[ThemeToken]) -> Result<(), HostError> {
        self.inner.set_semantic_tokens(tokens)
    }
    fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
        self.inner.clear_semantic_tokens()
    }
    fn request_refresh(&mut self) -> Result<(), HostError> {
        self.inner.request_refresh()
    }
}

fn multi_shard_snapshot(count: usize, tag: &str) -> RelationshipSnapshot {
    let mut snap = RelationshipSnapshot::default();
    let pad = "🦀".repeat(25);
    for i in 0..count {
        snap.friends
            .insert(format!("u_{i:04}"), format!("{tag}_{pad}_{i:04}"));
    }
    snap
}

fn gw_for(account: &str, name: &str, payload: Value) -> GatewayEvent {
    GatewayEvent {
        name: name.to_owned(),
        payload_json: payload.to_string(),
        current_user_id: Some(account.to_owned()),
    }
}

#[test]
fn mid_write_shard_and_meta_failures_preserve_previous_generation() {
    let snap_v1 = multi_shard_snapshot(1000, "v1");
    let snap_v2 = multi_shard_snapshot(1000, "v2");
    let snap_v3 = multi_shard_snapshot(1000, "v3");

    let mut host = FaultHost::new();
    let mut plugin = RelationshipNotifier::default();
    {
        let mut cx = Cx::new(&mut host);
        plugin.enable(&mut cx).expect("enable");
        plugin.sync_snapshot(&mut cx, "42", snap_v1.clone(), true);
    }
    let meta_after_v1 = host.inner.store.get(META_KEY).cloned().expect("meta v1");
    assert!(host.inner.store.contains_key(&shard_key("42", 1, 0)));
    assert!(host.inner.store.contains_key(&shard_key("42", 1, 1)));

    // Fail shard 1 of generation 2: shard 0 must be rolled back and v1 must remain readable.
    host.fail_set_substring = Some("g:2:a:42:1".to_owned());
    {
        let mut cx = Cx::new(&mut host);
        plugin.sync_snapshot(&mut cx, "42", snap_v2.clone(), false);
    }
    assert_eq!(host.inner.store.get(META_KEY), Some(&meta_after_v1));
    assert!(!host.inner.store.contains_key(&shard_key("42", 2, 0)));
    assert!(host.inner.store.contains_key(&shard_key("42", 1, 0)));
    assert!(host.inner.store.contains_key(&shard_key("42", 1, 1)));

    // Fail `meta` write for generation 3: all gen-3 shards roll back and v1 still reloads.
    host.fail_set_substring = Some(META_KEY.to_owned());
    {
        let mut cx = Cx::new(&mut host);
        plugin.sync_snapshot(&mut cx, "42", snap_v2, false);
    }
    assert_eq!(host.inner.store.get(META_KEY), Some(&meta_after_v1));
    assert!(!host.inner.store.contains_key(&shard_key("42", 3, 0)));
    assert!(!host.inner.store.contains_key(&shard_key("42", 3, 1)));

    // Restart from store: previous v1 snapshot must be 100% intact.
    {
        let mut restarted = RelationshipNotifier::default();
        let mut cx = Cx::new(&mut host.inner);
        restarted.enable(&mut cx).expect("restart");
        assert_eq!(restarted.snapshots.get("42"), Some(&snap_v1));
    }

    // Clear fault and block old-gen remove once: new gen commits and old keys retry cleanly.
    host.fail_set_substring = None;
    host.fail_remove_substring = Some("g:1:a:42:".to_owned());
    {
        let mut cx = Cx::new(&mut host);
        plugin.sync_snapshot(&mut cx, "42", snap_v3.clone(), false);
    }
    assert!(host.inner.store.contains_key(&shard_key("42", 4, 0)));
    assert!(plugin.store_book.pending_removals.contains(&shard_key("42", 1, 0)));

    host.fail_remove_substring = None;
    let mut snap_v4 = snap_v3;
    snap_v4.friends.remove("u_0001");
    {
        let mut cx = Cx::new(&mut host);
        plugin.sync_snapshot(&mut cx, "42", snap_v4, false);
    }
    assert!(plugin.store_book.pending_removals.is_empty());
    assert!(!host.inner.store.contains_key(&shard_key("42", 1, 0)));
    assert!(!host.inner.store.contains_key(&shard_key("42", 4, 0)));
}

#[test]
fn unchanged_accounts_are_not_rewritten_on_persist() {
    let mut host = FaultHost::new();
    let mut plugin = RelationshipNotifier::default();
    let mut a1 = RelationshipSnapshot::default();
    a1.friends.insert("f1".to_owned(), "Alice".to_owned());
    let mut a2 = RelationshipSnapshot::default();
    a2.friends.insert("f2".to_owned(), "Bob".to_owned());

    {
        let mut cx = Cx::new(&mut host);
        plugin.enable(&mut cx).expect("enable");
        plugin.sync_snapshot(&mut cx, "1", a1.clone(), true);
        plugin.sync_snapshot(&mut cx, "2", a2, true);
    }

    host.set_keys.clear();
    a1.friends.insert("f3".to_owned(), "Carol".to_owned());
    {
        let mut cx = Cx::new(&mut host);
        plugin.sync_snapshot(&mut cx, "1", a1, false);
    }
    assert!(
        host.set_keys.iter().all(|k| !k.contains(":a:2:")),
        "unchanged account 2 must not be rewritten: {:?}",
        host.set_keys
    );
    assert!(host.set_keys.iter().any(|k| k.contains(":a:1:")));
}

#[test]
fn fit_snapshot_to_budget_handles_large_uniform_and_skewed_ready_in_under_10_serializations() {
    let uniform = multi_shard_snapshot(4500, "big");
    let raw_len = serde_json::to_string(&uniform).unwrap().len();
    assert!(raw_len > 520 * 1024, "expected >520 KiB snapshot, got {raw_len}");

    let (kept, shards, serializations) =
        fit_snapshot_to_budget_counted("42", 1, &uniform, MAX_SINGLE_ACCOUNT_BUDGET);
    assert!(
        serializations <= 10,
        "uniform trim used {serializations} serializations"
    );
    assert!(shards.len() <= MAX_SHARDS_PER_ACCOUNT);
    let cost: usize = shards
        .iter()
        .enumerate()
        .map(|(i, s)| shard_key("42", 1, i).len() + s.len())
        .sum();
    assert!(cost <= MAX_SINGLE_ACCOUNT_BUDGET);
    assert!(cost <= MAX_STORE_TOTAL_BUDGET);
    let joined: String = shards.concat();
    let decoded: RelationshipSnapshot = serde_json::from_str(&joined).expect("valid JSON");
    assert_eq!(decoded, kept);
    assert!(!kept.friends.is_empty());

    // Heavily skewed: first 3500 tiny entries, last 1000 large UTF-8 entries.
    let mut skewed = RelationshipSnapshot::default();
    for i in 0..2048 {
        skewed.friends.insert(format!("f_{i:04}"), "x".to_owned());
    }
    let big_val = "🦀".repeat(120);
    for i in 0..1200 {
        skewed
            .guilds
            .insert(format!("g_{i:04}"), format!("{big_val}_{i:04}"));
    }
    let skewed_len = serde_json::to_string(&skewed).unwrap().len();
    assert!(skewed_len > 520 * 1024, "expected >520 KiB skewed, got {skewed_len}");
    let (kept_s, shards_s, ser_s) =
        fit_snapshot_to_budget_counted("42", 1, &skewed, MAX_SINGLE_ACCOUNT_BUDGET);
    assert!(ser_s <= 10, "skewed trim used {ser_s} serializations");
    assert!(shards_s.len() <= MAX_SHARDS_PER_ACCOUNT);
    assert!(shards_s.iter().all(|s| s.len() <= MAX_SHARD_VALUE_BYTES));
    assert!(!kept_s.guilds.is_empty() || !kept_s.friends.is_empty());
}

#[test]
fn corrupt_meta_and_corrupt_account_shards_clear_zombie_keys() {
    // 1. Unparseable meta clears all zombie keys.
    let mut host = MockHost::for_plugin::<RelationshipNotifier>();
    host.store.insert(META_KEY.to_owned(), "{bad".to_owned());
    host.store.insert(shard_key("42", 1, 0), "stale0".to_owned());
    host.store.insert(shard_key("42", 1, 1), "stale1".to_owned());
    let mut plugin = RelationshipNotifier::default();
    {
        let mut cx = Cx::new(&mut host);
        plugin.enable(&mut cx).expect("enable on corrupt meta");
    }
    assert!(host.store.is_empty(), "corrupt meta must clear store");

    // 2. Wrong meta version (legacy v1) clears all zombie keys.
    host.store
        .insert(META_KEY.to_owned(), r#"{"v":1,"accounts":[]}"#.to_owned());
    host.store.insert("a:42:0".to_owned(), "legacy".to_owned());
    {
        let mut cx = Cx::new(&mut host);
        plugin.enable(&mut cx).expect("enable on v1 meta");
    }
    assert!(host.store.is_empty(), "wrong meta version must clear store");

    // 3. Valid v2 meta with one intact account and one corrupt account removes only corrupt shards.
    let mut snap_ok = RelationshipSnapshot::default();
    snap_ok.friends.insert("u1".to_owned(), "Alice".to_owned());
    let mut snap_bad = RelationshipSnapshot::default();
    snap_bad.friends.insert("u2".to_owned(), "Bob".to_owned());
    {
        let mut cx = Cx::new(&mut host);
        plugin.enable(&mut cx).expect("enable");
        plugin.sync_snapshot(&mut cx, "1", snap_ok.clone(), true);
        plugin.sync_snapshot(&mut cx, "2", snap_bad, true);
    }
    let bad_key = shard_key("2", 2, 0);
    assert!(host.store.contains_key(&bad_key));
    host.store.insert(bad_key.clone(), "{corrupt".to_owned());
    {
        let mut restarted = RelationshipNotifier::default();
        let mut cx = Cx::new(&mut host);
        restarted.enable(&mut cx).expect("restart partial corrupt");
        assert_eq!(restarted.snapshots.get("1"), Some(&snap_ok));
        assert!(!restarted.snapshots.contains_key("2"));
    }
    assert!(!host.store.contains_key(&bad_key));
    assert!(host.store.len() <= MAX_STORE_KEYS);
}

#[test]
fn shard_keys_are_namespace_separated_and_utf8_split_never_truncates() {
    let literal = shard_key("h0123456789abcdef", 1, 0);
    let hashed = shard_key("non-ascii-🦀-id", 1, 0);
    assert!(literal.starts_with("g:1:a:"));
    assert!(hashed.starts_with("g:1:h:"));
    assert_ne!(literal, hashed);

    let chunks = split_utf8_chunks("🦀a🎉b", 1);
    assert_eq!(chunks.concat(), "🦀a🎉b");
    let mut seen = BTreeSet::new();
    for ch in &chunks {
        assert!(!ch.is_empty());
        seen.insert(ch.as_str());
    }
    assert!(seen.contains("🦀") && seen.contains("🎉"));
}

#[test]
fn manually_removed_is_isolated_per_account() {
    let mut harness = TestHarness::<RelationshipNotifier>::new();
    harness.enable().expect("enable");

    // Account 2 connects with friend u1; Account 1 has NOT sent READY yet.
    harness.dispatch_gateway(&gw_for(
        "2",
        "READY",
        json!({
            "users": [{ "id": "u1", "username": "alice", "global_name": "Alice" }],
            "relationships": [{ "id": "u1", "user_id": "u1", "type": 1 }]
        }),
    ));
    // Account 1 blocks u1 before its READY arrives.
    harness.dispatch_gateway(&gw_for(
        "1",
        "RELATIONSHIP_ADD",
        json!({ "id": "u1", "type": 2 }),
    ));

    // Account 2 losing u1 must STILL notify because the block belongs to Account 1.
    harness.dispatch_gateway(&gw_for("2", "RELATIONSHIP_REMOVE", json!({ "id": "u1" })));
    assert_eq!(harness.host().toasts.len(), 1);
    assert_eq!(harness.host().toasts[0].0, "Friend Removed");

    // Account 1's own baseline + block suppresses Account 1's removal without affecting Account 2.
    harness.dispatch_gateway(&gw_for(
        "1",
        "READY",
        json!({
            "users": [{ "id": "u1", "username": "alice", "global_name": "Alice" }],
            "relationships": [{ "id": "u1", "user_id": "u1", "type": 1 }]
        }),
    ));
    harness.dispatch_gateway(&gw_for(
        "1",
        "RELATIONSHIP_ADD",
        json!({ "id": "u1", "type": 2 }),
    ));
    harness.dispatch_gateway(&gw_for("1", "READY", json!({ "relationships": [] })));
    assert_eq!(harness.host().toasts.len(), 1);
    harness.disable();
}
