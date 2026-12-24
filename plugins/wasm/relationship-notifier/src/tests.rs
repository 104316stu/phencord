//! Unit tests for `RelationshipNotifier` (`relationshipNotifier`).

use std::collections::HashSet;

use phencord_sdk::{
   Cx,
   GatewayEvent,
   Grant,
   testing::{
      MockHost,
      TestHarness,
   },
};
use serde_json::{
   Value,
   json,
};

use super::*;
use crate::store_codec::{
   MAX_SHARD_VALUE_BYTES,
   MAX_STORE_KEYS,
   MAX_STORE_TOTAL_BUDGET,
   META_KEY,
};

fn gw_event(name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: Some("42".to_owned()),
   }
}

/// What the last popup is about, and its text.
pub(crate) fn popup(host: &MockHost) -> (String, String) {
   let item = host.panel_items.get(POPUP_ITEM_ID).expect("no popup");
   let popup: Value = serde_json::from_str(&item.title).unwrap();
   let text = |key: &str| popup[key].as_str().unwrap().to_owned();
   assert_eq!(text("title"), POPUP_TITLE);
   (text("about"), text("body"))
}

#[test]
fn manifest_matches_native_spec_and_settings() {
   let manifest = RelationshipNotifier::manifest();
   assert_eq!(manifest.id, "relationshipNotifier");
   assert_eq!(manifest.name, "RelationshipNotifier");
   assert_eq!(
      manifest.description,
      "Notifies you when a friend, group chat, or server removes you."
   );
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Friends", "Notifications"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert_eq!(manifest.needs, vec![
      Grant::LocalStore,
      Grant::Notifications,
      Grant::Gateway,
      Grant::UiSurface
   ]);
   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "notices",
      "offlineRemovals",
      "friends",
      "friendRequestCancels",
      "servers",
      "groups",
   ]);
}

#[test]
fn relationship_notifier_diffs_snapshots_and_honors_all_settings() {
   let mut prev = RelationshipSnapshot::default();
   prev.friends.insert("u1".into(), "Alice".into());
   prev.friends.insert("u2".into(), "Bob".into());
   prev.incoming_requests.insert("u3".into(), "Charlie".into());
   prev.incoming_requests.insert("u4".into(), "Dana".into());
   prev.guilds.insert("g1".into(), "Rust Guild".into());
   prev.groups.insert("gr1".into(), "Weekend Squad".into());

   let mut current = RelationshipSnapshot::default();
   current.friends.insert("u2".into(), "Bob".into());
   current.friends.insert("u3".into(), "Charlie".into());

   let defaults = RelationshipNotifierSettings::default();
   let events = diff_relationship_snapshots(&prev, &current, &HashSet::new(), false, defaults);
   assert_eq!(events.len(), 4);
   assert!(
      events
         .iter()
         .any(|e| e.kind == RelationshipRemovalKind::FriendRemoved && e.id == "u1")
   );
   assert!(
      events
         .iter()
         .any(|e| e.kind == RelationshipRemovalKind::FriendRequestCancelled && e.id == "u4")
   );
   assert!(
      events
         .iter()
         .any(|e| e.kind == RelationshipRemovalKind::ServerRemoved && e.id == "g1")
   );
   assert!(
      events
         .iter()
         .any(|e| e.kind == RelationshipRemovalKind::GroupRemoved && e.id == "gr1")
   );

   // Manual removals are suppressed.
   let mut manual = HashSet::new();
   manual.insert("u1".to_owned());
   manual.insert("g1".to_owned());
   assert_eq!(
      diff_relationship_snapshots(&prev, &current, &manual, false, defaults).len(),
      2
   );

   // `offlineRemovals = false` suppresses offline diff completely.
   let no_offline = RelationshipNotifierSettings {
      offline_removals: false,
      ..defaults
   };
   assert!(
      diff_relationship_snapshots(&prev, &current, &HashSet::new(), true, no_offline).is_empty()
   );

   // Category toggles filter selectively.
   let filtered = RelationshipNotifierSettings {
      offline_removals: false,
      friends: false,
      servers: false,
      ..defaults
   };
   let events_filtered =
      diff_relationship_snapshots(&prev, &current, &HashSet::new(), false, filtered);
   assert_eq!(events_filtered.len(), 2);
   assert!(events_filtered.iter().all(|e| {
      matches!(
         e.kind,
         RelationshipRemovalKind::FriendRequestCancelled | RelationshipRemovalKind::GroupRemoved
      )
   }));

   // Stateful sync + manual removal + toast notifications.
   let mut plugin = RelationshipNotifier::default();
   let mut host = MockHost::for_plugin::<RelationshipNotifier>();
   host.set_bool("offlineRemovals", false);
   host.set_bool("friends", false);
   host.set_bool("servers", false);
   {
      let mut cx = Cx::new(&mut host);
      plugin.enable(&mut cx).expect("enable");
      assert!(plugin.sync_snapshot(&mut cx, "42", prev, false).is_empty());
      plugin.mark_manual_removal("42", "g1");
      let synced = plugin.sync_snapshot(&mut cx, "42", current, false);
      assert_eq!(synced.len(), 2);
      plugin.disable(&mut cx);
   }
   assert_eq!(popup(&host).0, "group");
   assert!(host.toasts.is_empty());
}

#[test]
fn relationship_removals_are_notified_one_by_one_up_to_a_limit() {
   let event = |i: usize| {
      RelationshipRemovalEvent {
         kind:    RelationshipRemovalKind::FriendRemoved,
         id:      i.to_string(),
         name:    Some(format!("friend{i}")),
         icon:    None,
         offline: true,
         title:   "Friend Removed".to_owned(),
         body:    format!("friend{i} removed you as a friend."),
      }
   };

   let three: Vec<_> = (1..=3).map(event).collect();
   assert_eq!(removal_notifications(&three), (&three[..], None));

   let mut seven: Vec<_> = (1..=7).map(event).collect();
   seven[5].name = None;
   let (shown, summary) = removal_notifications(&seven);
   assert_eq!(shown, &seven[..4]);
   assert_eq!(
      summary.as_deref(),
      Some("3 more removals: friend5, friend7"),
      "an id says nothing"
   );
}

#[test]
fn relationship_notifier_gateway_incremental_requires_baseline_and_filters_before_parse() {
   let mut harness = TestHarness::<RelationshipNotifier>::new();
   harness.enable().expect("enable");

   // Unrelated malformed event is ignored before JSON deserialization.
   harness.dispatch_gateway(&GatewayEvent {
      name:            "TYPING_START".to_owned(),
      payload_json:    "{not-json".to_owned(),
      current_user_id: Some("42".to_owned()),
   });

   // Incremental event before READY (no baseline) is ignored cleanly.
   harness.dispatch_gateway(&gw_event("RELATIONSHIP_REMOVE", json!({ "id": "u1" })));
   assert!(harness.host().toasts.is_empty());

   // READY establishes baseline using `users` lookup for user_id-only
   // relationships and groups.
   harness.dispatch_gateway(&gw_event(
      "READY",
      json!({
          "users": [
              { "id": "u1", "username": "alice_u", "global_name": "Alice" },
              { "id": "u2", "username": "bob" }
          ],
          "relationships": [
              { "id": "u1", "user_id": "u1", "type": 1 },
              { "id": "u2", "type": 1, "user": { "username": "Bob" } }
          ],
          "guilds": [{ "id": "g1", "properties": { "name": "Rust" } }],
          "private_channels": [{ "id": "gr1", "type": 3, "recipient_ids": ["u1", "u2"] }]
      }),
   ));
   assert!(harness.host().toasts.is_empty());

   // Blocking (type 2) is silent; removal notifies.
   harness.dispatch_gateway(&gw_event(
      "RELATIONSHIP_ADD",
      json!({ "id": "u2", "type": 2 }),
   ));
   assert!(harness.host().toasts.is_empty());

   harness.dispatch_gateway(&gw_event("RELATIONSHIP_REMOVE", json!({ "id": "u1" })));
   let alice = (
      "user".to_owned(),
      "Alice removed you as a friend.".to_owned(),
   );
   assert_eq!(popup(harness.host()), alice);

   // Unavailable guild delete is ignored; real delete notifies.
   harness.dispatch_gateway(&gw_event(
      "GUILD_DELETE",
      json!({ "id": "g1", "unavailable": true }),
   ));
   assert_eq!(popup(harness.host()), alice);
   harness.dispatch_gateway(&gw_event("GUILD_DELETE", json!({ "id": "g1" })));
   assert_eq!(popup(harness.host()).0, "guild");
   assert!(harness.host().toasts.is_empty());

   harness.disable();
}

#[test]
fn sharded_store_persists_large_snapshots_and_detects_offline_removals_after_restart() {
   let mut large = RelationshipSnapshot::default();
   let long_name = "🦀".repeat(25); // 100 UTF-8 bytes per name
   for i in 0..1000 {
      large
         .friends
         .insert(format!("user_{i:04}"), format!("{long_name}_{i:04}"));
   }
   let raw_size = serde_json::to_string(&large).unwrap().len();
   assert!(
      raw_size > MAX_SHARD_VALUE_BYTES,
      "fixture must span multiple shards (size={raw_size})"
   );

   let mut host = MockHost::for_plugin::<RelationshipNotifier>();
   {
      let mut plugin = RelationshipNotifier::default();
      let mut cx = Cx::new(&mut host);
      plugin.enable(&mut cx).expect("enable");
      assert!(
         plugin
            .sync_snapshot(&mut cx, "42", large.clone(), true)
            .is_empty()
      );
      plugin.disable(&mut cx);
   }

   // Verify all host-store invariants strictly hold.
   assert!(host.store.contains_key(META_KEY));
   assert!(host.store.len() <= MAX_STORE_KEYS);
   let total_bytes: usize = host.store.iter().map(|(k, v)| k.len() + v.len()).sum();
   assert!(total_bytes <= MAX_STORE_TOTAL_BUDGET);
   assert!(host.store.len() >= 3, "expected meta + at least 2 shards");
   for (k, v) in &host.store {
      assert!(k.len() <= 128);
      assert!(v.len() <= 64 * 1024);
   }

   // Restart with a fresh plugin instance; removing one friend offline emits 1
   // toast.
   let mut after_restart = large;
   after_restart.friends.remove("user_0500");
   {
      let mut plugin = RelationshipNotifier::default();
      let mut cx = Cx::new(&mut host);
      plugin.enable(&mut cx).expect("enable");
      let events = plugin.sync_snapshot(&mut cx, "42", after_restart, true);
      assert_eq!(events.len(), 1);
      assert_eq!(events[0].id, "user_0500");
      assert!(events[0].offline);
      assert_eq!(events[0].title, "Friend Removed");
      plugin.disable(&mut cx);
   }

   // Corrupt shard is dropped and cleaned up without leaving zombie keys on
   // reload.
   let gen2_key = crate::store_codec::shard_key("42", 2, 0);
   assert!(
      host.store.contains_key(&gen2_key),
      "expected v2 generation key {gen2_key}"
   );
   host.store.insert(gen2_key, "{corrupt".to_owned());
   let mut plugin = RelationshipNotifier::default();
   let mut cx = Cx::new(&mut host);
   plugin.enable(&mut cx).expect("enable after corruption");
   assert!(plugin.snapshots.is_empty());
   assert!(
      host.store.is_empty(),
      "expected zero zombie keys after corrupt reload"
   );
}

#[test]
fn live_setting_changes_toggle_notifications_immediately() {
   let mut harness = TestHarness::<RelationshipNotifier>::new();
   harness.enable().expect("enable");

   harness.dispatch_gateway(&gw_event(
      "READY",
      json!({
          "users": [{ "id": "u1", "username": "alice", "global_name": "Alice" }],
          "relationships": [{ "id": "u1", "user_id": "u1", "type": 1 }]
      }),
   ));
   assert!(harness.host().toasts.is_empty());

   // Disabling `friends` live suppresses the removal toast.
   harness.set_setting("friends", phencord_sdk::SettingValue::Bool(false));
   harness.dispatch_gateway(&gw_event("RELATIONSHIP_REMOVE", json!({ "id": "u1" })));
   assert!(harness.host().panel_items.is_empty());

   // Re-adding friend and re-enabling `friends` live restores notifications.
   harness.dispatch_gateway(&gw_event(
      "RELATIONSHIP_ADD",
      json!({ "id": "u1", "type": 1, "user": { "username": "Alice" } }),
   ));
   harness.set_setting("friends", phencord_sdk::SettingValue::Bool(true));
   harness.dispatch_gateway(&gw_event("RELATIONSHIP_REMOVE", json!({ "id": "u1" })));
   assert_eq!(harness.host_mut().panel_items.len(), 1);
   harness.host_mut().panel_items.clear();

   // Disabling `offlineRemovals` live suppresses offline READY removals.
   harness.dispatch_gateway(&gw_event(
      "RELATIONSHIP_ADD",
      json!({ "id": "u2", "type": 1, "user": { "username": "Bob" } }),
   ));
   harness.set_setting("offlineRemovals", phencord_sdk::SettingValue::Bool(false));
   harness.dispatch_gateway(&gw_event("READY", json!({ "relationships": [] })));
   assert!(harness.host().panel_items.is_empty());
   harness.disable();
}

#[test]
fn a_notice_is_shown_only_when_it_is_wanted() {
   for wanted in [false, true] {
      let mut harness = TestHarness::<RelationshipNotifier>::new();
      harness.host_mut().set_bool("notices", wanted);
      harness.enable().expect("enable");
      harness.dispatch_gateway(&gw_event(
         "READY",
         json!({ "guilds": [{ "id": "g1", "properties": { "name": "Rust" } }] }),
      ));
      harness.dispatch_gateway(&gw_event("GUILD_DELETE", json!({ "id": "g1" })));
      let item = &harness.host().panel_items[POPUP_ITEM_ID];
      let popup: Value = serde_json::from_str(&item.title).unwrap();
      assert_eq!(popup["notice"], json!(wanted));
   }
}
