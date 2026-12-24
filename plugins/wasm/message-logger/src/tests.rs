//! Unit tests for `MessageLogger` (`messageLogger`).

use phencord_sdk::{
   Grant,
   Plugin,
   SettingValue,
   Verdict,
   testing::{
      MockHost,
      TestHarness,
   },
};
use serde_json::{
   Value,
   json,
};

use super::{
   MESSAGE_LOGGER_MAX_EDITS_PER_MSG,
   MessageLogger,
   shown::versions_json,
   state::{
      EditHistoryEntry,
      LoggedMessage,
      MAX_TOTAL_HISTORY_BYTES,
      unix_seconds,
   },
   strip_rendered_history,
};

fn msg(id: &str, author: &str, content: &str) -> Value {
   json!({
       "id": id,
       "channel_id": "5",
       "author": { "id": author, "username": "u" },
       "content": content
   })
}

fn dispatch_json(harness: &mut TestHarness<MessageLogger>, value: Value) -> Option<Value> {
   match harness.dispatch_incoming(&value.to_string()) {
      Verdict::Modified(out) => Some(serde_json::from_str(&out).expect("valid json")),
      Verdict::Pass | Verdict::Block => None,
   }
}

fn make_harness(
   cap: Option<usize>,
   current_user: Option<&str>,
   inline: bool,
) -> TestHarness<MessageLogger> {
   let mut host = MockHost::for_plugin::<MessageLogger>();
   host.current_user_id = current_user.map(str::to_owned);
   host.set_bool("inlineEdits", inline);
   let plugin = cap.map_or_else(MessageLogger::default, MessageLogger::with_capacity);
   let mut harness = TestHarness::with_plugin(plugin, host);
   harness.enable().expect("enable messageLogger");
   harness
}

#[test]
fn manifest_matches_native_spec_and_grants() {
   let manifest = <MessageLogger as Plugin>::manifest();
   assert_eq!(manifest.id, "messageLogger");
   assert_eq!(manifest.name, "MessageLogger");
   assert_eq!(
      manifest.description,
      "Logs edited messages, also over restarts."
   );
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Chat", "Utility"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert!(manifest.dependencies.is_empty());
   assert_eq!(manifest.needs, vec![
      Grant::Gateway,
      Grant::IncomingMessage,
      Grant::LocalStore,
      Grant::Time,
      Grant::UiSurface
   ]);
   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, [
      "logEdits",
      "inlineEdits",
      "ignoreBots",
      "ignoreSelf",
      "ignoreUsers",
      "ignoreChannels",
      "ignoreGuilds",
      "keepHours",
      "maxEntries"
   ]);
}

#[test]
fn message_logger_tracks_edits_filters_and_lru() {
   let mut harness = make_harness(Some(2), Some("1"), true);
   harness.set_setting("ignoreBots", SettingValue::Bool(true));
   harness.set_setting("ignoreUsers", SettingValue::String("999".to_owned()));

   // Ignored bot message is skipped.
   let bot_msg = json!({
       "id": "10", "channel_id": "1",
       "author": { "id": "55", "username": "Bot", "bot": true },
       "content": "beep"
   });
   assert!(dispatch_json(&mut harness, bot_msg).is_none());

   // Ignored user is skipped.
   let ignored_user = json!({
       "id": "11", "channel_id": "1",
       "author": { "id": "999", "username": "Muted" },
       "content": "skip me"
   });
   assert!(dispatch_json(&mut harness, ignored_user).is_none());

   // Normal message seen first time -> cached, not modified.
   let m1 = json!({
       "id": "101", "channel_id": "1", "guild_id": "7",
       "author": { "id": "42", "username": "Alice" },
       "content": "hello world",
       "attachments": [{ "id": "a1", "url": "https://cdn.discordapp.com/attachments/1/a1/img.png" }]
   });
   assert!(dispatch_json(&mut harness, m1).is_none());

   // Edit event -> the host shows the old version, the text stays.
   let m1_edit = json!({
       "id": "101", "channel_id": "1", "guild_id": "7",
       "author": { "id": "42", "username": "Alice" },
       "content": "hello rust",
       "edited_timestamp": "2026-05-01T12:00:00.000Z"
   });
   assert!(dispatch_json(&mut harness, m1_edit).is_none());
   assert_eq!(told(&harness), (101, vec!["hello world".to_owned()]));

   // LRU eviction check (capacity = 2): insert 102 and 103 -> 101 evicted.
   let m2 = json!({ "id": "102", "channel_id": "1", "author": { "id": "42", "username": "A" }, "content": "two" });
   let m3 = json!({ "id": "103", "channel_id": "1", "author": { "id": "42", "username": "A" }, "content": "three" });
   assert!(dispatch_json(&mut harness, m2).is_none());
   assert!(dispatch_json(&mut harness, m3).is_none());
   assert_eq!(harness.plugin().state.entries.len(), 2);
   assert!(!harness.plugin().state.entries.contains_key("101"));

   // Per-message edits vec is strictly capped at
   // MESSAGE_LOGGER_MAX_EDITS_PER_MSG (32).
   for step in 1..=45 {
      let edit = json!({
          "id": "103",
          "channel_id": "1",
          "author": { "id": "42", "username": "A" },
          "content": format!("rev-{step}")
      });
      assert!(dispatch_json(&mut harness, edit).is_none());
   }
   let entry = harness
      .plugin()
      .state
      .entries
      .get("103")
      .expect("103 cached");
   assert_eq!(entry.edits.len(), MESSAGE_LOGGER_MAX_EDITS_PER_MSG);
   assert_eq!(
      entry.edits.last().map(|e| e.content.as_str()),
      Some("rev-44")
   );

   // Only messages with old versions are saved.
   let saved: String = harness.host().store.values().cloned().collect();
   assert!(saved.contains("hello world") && saved.contains("rev-44"));
   assert!(!saved.contains("two") && !saved.contains("beep"));

   // disable forgets everything.
   harness.disable();
   assert!(harness.plugin().state.entries.is_empty());
   assert!(harness.plugin().state.order.is_empty());
   assert!(harness.host().panel_items.is_empty());
}

/// What the host was told last.
fn told(harness: &TestHarness<MessageLogger>) -> (u64, Vec<String>) {
   let item = harness
      .host()
      .panel_items
      .get("messageLogger:edits")
      .expect("told the host");
   let v: Value = serde_json::from_str(&item.title).expect("valid json");
   (
      v["id"].as_str().and_then(|i| i.parse().ok()).expect("id"),
      serde_json::from_value(v["old"].clone()).expect("old"),
   )
}

#[test]
fn message_logger_never_changes_messages() {
   let mut harness = make_harness(None, Some("42"), true);
   assert!(dispatch_json(&mut harness, msg("900", "42", "own v1")).is_none());
   assert!(dispatch_json(&mut harness, msg("900", "42", "own v2")).is_none());
   assert_eq!(told(&harness), (900, vec!["own v1".to_owned()]));

   let mut unknown = make_harness(None, None, false);
   assert!(dispatch_json(&mut unknown, msg("901", "7", "a")).is_none());
   assert!(dispatch_json(&mut unknown, msg("901", "7", "b")).is_none());
   assert!(unknown.host().panel_items.is_empty(), "whose is it?");
}

#[test]
fn logger_leaves_every_signed_in_account_alone() {
   let mut host = MockHost::for_plugin::<MessageLogger>();
   host.own_accounts.insert("42".to_owned());
   host.own_accounts.insert("43".to_owned());
   host.set_bool("inlineEdits", true);
   let mut harness = TestHarness::with_plugin(MessageLogger::default(), host);
   harness.enable().expect("enable messageLogger");

   assert!(dispatch_json(&mut harness, msg("905", "43", "second v1")).is_none());
   assert!(dispatch_json(&mut harness, msg("905", "43", "second v2")).is_none());
   assert_eq!(told(&harness), (905, vec!["second v1".to_owned()]));
}

#[test]
fn what_earlier_releases_wrote_is_taken_out() {
   let mut harness = make_harness(None, Some("42"), true);
   assert!(dispatch_json(&mut harness, msg("903", "7", "first\nline")).is_none());
   assert!(dispatch_json(&mut harness, msg("903", "7", "second")).is_none());

   let written = "\u{2060}first\nline *(edited)*\u{2060}\nsecond";
   let cached = dispatch_json(&mut harness, msg("903", "7", written)).expect("cached");
   assert_eq!(cached["content"], "second");
   assert_eq!(told(&harness), (903, vec!["first\nline".to_owned()]));
   assert_eq!(
      strip_rendered_history("~~old~~ *(edited)*\nsecond"),
      "second",
      "still earlier"
   );

   let mut with_embeds = msg("903", "7", "second");
   with_embeds["embeds"] = json!([
      { "title": "Edit History", "color": 0xFAA61A, "description": "• first" },
      { "title": "Edit History", "color": 1 },
   ]);
   let out = dispatch_json(&mut harness, with_embeds).expect("cached");
   assert_eq!(out["embeds"].as_array().map(Vec::len), Some(1));
   assert_eq!(out["content"], "second");
}

#[test]
fn tells_since_when_each_version_was_there() {
   let mut harness = make_harness(None, Some("42"), true);
   let sent = |harness: &TestHarness<MessageLogger>| {
      let item = &harness.host().panel_items["messageLogger:edits"];
      let json = serde_json::from_str::<Value>(&item.title).expect("valid json");
      (json, item.subtitle.clone().expect("the text now"))
   };
   assert!(dispatch_json(&mut harness, msg("904", "7", "")).is_none());
   assert!(dispatch_json(&mut harness, edited("904", "a", 1)).is_none());
   assert!(harness.host().panel_items.is_empty(), "there was no text");
   assert!(dispatch_json(&mut harness, edited("904", "b", 2)).is_none());
   assert!(dispatch_json(&mut harness, edited("904", "c", 3)).is_none());
   let at = 1_798_106_400;
   let (json, now) = sent(&harness);
   assert_eq!(json["old"], json!(["a", "b"]));
   assert_eq!(json["since"], json!([at + 1, at + 2, at + 3]));
   assert_eq!(json["inline"], true);
   assert_eq!(now, "c");

   harness.set_setting("inlineEdits", SettingValue::Bool(false));
   assert_eq!(sent(&harness).0["inline"], false);
   let mut harness = restart(harness, 60);
   assert_eq!(sent(&harness).0["since"], json!([at + 1, at + 2, at + 3]));
   harness.disable();
}

#[test]
fn knows_unix_time() {
   for (second, unix) in [
      ("", None),
      ("?", Some(0)),
      ("2026-13-", Some(0)),
      ("1970-01-02T00:00:01", Some(86_401)),
      ("2000-02-29T00:00:00", Some(951_782_400)),
      ("2024-03-01T12:30:15", Some(1_709_296_215)),
      ("2026-12-31T23:59:59", Some(1_798_761_599)),
   ] {
      assert_eq!(unix_seconds(second), unix, "{second}");
   }
}

#[test]
fn reads_the_log_of_earlier_releases() {
   let read = |line| LoggedMessage::from_line("5".to_owned(), line).expect("a message");
   let old = read("2\t2026-12-24T10:00:01\tnow\ta\tb");
   assert!(old.own);
   let versions: Vec<_> = old.edits.iter().map(|e| e.content.as_str()).collect();
   assert_eq!(versions, ["a", "b"]);
   let sent: Value = serde_json::from_str(&versions_json(5, &old, true)).expect("valid json");
   assert_eq!(sent["since"], json!([0, 0, 1_798_106_401]));
   let again = read(&old.to_line());
   assert_eq!((again.own, again.edits.len()), (true, 2));
   assert_eq!(again.edits[1].since, "?");
   assert!(LoggedMessage::from_line("5".to_owned(), "9\t\ta").is_none());
}

#[test]
fn message_logger_ignores_channel_guild_and_embed_only_updates() {
   let mut harness = make_harness(None, Some("42"), true);
   harness.set_setting("ignoreChannels", SettingValue::String("77".to_owned()));
   harness.set_setting("ignoreGuilds", SettingValue::String("88".to_owned()));

   assert!(
      dispatch_json(
         &mut harness,
         json!({ "id": "1", "channel_id": "77", "author": { "id": "7" }, "content": "a" })
      )
      .is_none()
   );
   assert!(dispatch_json(
        &mut harness,
        json!({ "id": "2", "channel_id": "5", "guild_id": "88", "author": { "id": "7" }, "content": "a" })
    )
    .is_none());

   assert!(dispatch_json(&mut harness, msg("3", "7", "initial")).is_none());
   let embed_only = json!({ "id": "3", "channel_id": "5", "author": { "id": "7" }, "embeds": [] });
   assert!(dispatch_json(&mut harness, embed_only).is_none());
   assert_eq!(harness.plugin().state.entries["3"].edits.len(), 0);
}

#[test]
fn message_logger_enforces_aggregate_byte_cap_with_fifo_eviction() {
   let mut harness = make_harness(None, Some("42"), true);
   let payload_for = |i: usize, rev: usize| {
      let mut s = format!("m{i:03}-r{rev:02}-");
      s.push_str(&"x".repeat(4096 - s.len()));
      s
   };

   // 200 distinct messages × 32 edits of 4 KiB (~26 MiB raw) must stay <= 4
   // MiB.
   for i in 0..200 {
      let id = format!("msg-{i:03}");
      assert!(dispatch_json(&mut harness, msg(&id, "7", &payload_for(i, 0))).is_none());
      for rev in 1..=32 {
         let _ = dispatch_json(&mut harness, msg(&id, "7", &payload_for(i, rev)));
         assert!(
            harness.plugin().state.total_bytes() <= MAX_TOTAL_HISTORY_BYTES,
            "exceeded 4 MiB cap at msg {i} rev {rev}: {}",
            harness.plugin().state.total_bytes()
         );
      }
   }

   let state = &harness.plugin().state;
   let exact: usize = state.entries.values().map(LoggedMessage::byte_size).sum();
   assert_eq!(state.total_bytes(), exact);
   assert!(state.total_bytes() <= MAX_TOTAL_HISTORY_BYTES);
   assert_eq!(state.entries.len(), state.order.len());
   // Oldest entries were evicted deterministically (FIFO), newest remain.
   assert!(!state.entries.contains_key("msg-000"));
   assert!(!state.entries.contains_key("msg-050"));
   assert!(state.entries.contains_key("msg-199"));
   assert_eq!(state.order.back().map(String::as_str), Some("msg-199"));
   assert_eq!(
      state.entries["msg-199"].edits.len(),
      MESSAGE_LOGGER_MAX_EDITS_PER_MSG
   );

   // Oversized IDs (> 64 bytes) are rejected cleanly.
   let huge_id = "9".repeat(128);
   assert!(dispatch_json(&mut harness, msg(&huge_id, "7", "nope")).is_none());
   assert!(!harness.plugin().state.entries.contains_key(&huge_id));

   harness.disable();
   assert_eq!(harness.plugin().state.total_bytes(), 0);
}

/// The same storage in a Discord that starts anew.
fn restart(mut harness: TestHarness<MessageLogger>, later_secs: u64) -> TestHarness<MessageLogger> {
   let mut host = MockHost::for_plugin::<MessageLogger>();
   host.current_user_id = Some("42".to_owned());
   host.store = std::mem::take(&mut harness.host_mut().store);
   host.unix_ms = harness.host().unix_ms + later_secs * 1_000;
   let mut next = TestHarness::with_plugin(MessageLogger::default(), host);
   next.enable().expect("enable messageLogger");
   next
}

fn edited(id: &str, content: &str, second: u32) -> Value {
   let mut m = msg(id, "7", content);
   m["edited_timestamp"] = json!(format!("2026-12-24T10:00:{second:02}.123000+00:00"));
   m
}

#[test]
fn edits_are_back_after_a_restart() {
   let mut harness = make_harness(None, Some("42"), true);
   harness.host_mut().unix_ms = 1_800_000_000_000;
   assert!(dispatch_json(&mut harness, msg("950", "7", "a\\n\tb\nc")).is_none());
   assert!(dispatch_json(&mut harness, edited("950", "second", 1)).is_none());

   let mut harness = restart(harness, 3_600);
   // Discord's cache may still have the first version.
   assert!(dispatch_json(&mut harness, msg("950", "7", "a\\n\tb\nc")).is_none());
   assert!(dispatch_json(&mut harness, edited("950", "second", 1)).is_none());
   assert_eq!(told(&harness), (950, vec!["a\\n\tb\nc".to_owned()]));
   // Edited while Discord was closed.
   assert!(dispatch_json(&mut harness, edited("950", "third", 5)).is_none());
   assert_eq!(told(&harness).1, ["a\\n\tb\nc", "second"]);

   let mut harness = restart(harness, 25 * 3_600);
   assert!(harness.host().store.is_empty(), "24 hours are over");
   assert!(dispatch_json(&mut harness, edited("950", "third", 5)).is_none());
   assert!(harness.host().panel_items.is_empty());
}

#[test]
fn saved_edits_stay_within_the_storage_of_a_plugin() {
   let mut harness = make_harness(None, Some("42"), true);
   for id in 1..=80 {
      for rev in 0..=8 {
         let text = format!("{id}-{rev}-{}", "\\\"".repeat(1_500));
         let _ = dispatch_json(&mut harness, msg(&id.to_string(), "7", &text));
      }
      let store = &harness.host().store;
      assert!(store.values().all(|v| v.len() < 64 * 1_024));
      let file = serde_json::to_string(store).expect("json").len();
      assert!(file < 1_024 * 1_024, "the file has {file} bytes");
   }
   assert!(!harness.plugin().unsaved);
   let mut harness = restart(harness, 0);
   for _ in 0..80 {
      harness.tick(0);
   }
   assert!(harness.plugin().log.is_ready());
   assert!(harness.plugin().log.get(80).is_some());
   assert!(harness.plugin().log.get(1).is_none(), "the oldest go first");
}

#[test]
fn only_the_newest_entries_are_kept() {
   let mut harness = make_harness(None, Some("42"), true);
   for id in 1..=300 {
      for text in ["one", "two"] {
         let _ = dispatch_json(&mut harness, msg(&id.to_string(), "7", text));
      }
   }
   let mut host = MockHost::for_plugin::<MessageLogger>();
   host.set_number("maxEntries", 40.0);
   host.store = std::mem::take(&mut harness.host_mut().store);
   let mut harness = TestHarness::with_plugin(MessageLogger::default(), host);
   harness.enable().expect("enable messageLogger");
   let kept: Vec<u64> = (1..=300)
      .filter(|&id| harness.plugin().log.get(id).is_some())
      .collect();
   assert_eq!(kept, (261..=300).collect::<Vec<u64>>());
   harness.disable();
   let left: usize = harness
      .host()
      .store
      .values()
      .map(|v| v.lines().count() - 1)
      .sum();
   assert_eq!(left, 40, "also on disk");
}

#[test]
fn own_edits_go_to_the_host_and_are_back_after_a_restart() {
   let mut harness = make_harness(None, Some("42"), true);
   for (id, last) in [("700", 3), ("701", 1)] {
      for rev in 0..=last {
         let m = msg(id, "42", &format!(" *{id}* v{rev}"));
         assert_eq!(harness.dispatch_incoming(&m.to_string()), Verdict::Pass);
      }
   }
   assert_eq!(told(&harness), (701, vec!["*701* v0".to_owned()]));
   harness.disable();
   assert!(harness.host().panel_items.is_empty(), "off takes them away");

   let mut harness = restart(harness, 60);
   assert_eq!(harness.plugin().shown.len(), 2, "all of them");
   assert_eq!(told(&harness), (701, vec!["*701* v0".to_owned()]));
   let m = msg("701", "42", " *701* v2").to_string();
   assert_eq!(harness.dispatch_incoming(&m), Verdict::Pass);
   assert_eq!(told(&harness).1, ["*701* v0", "*701* v1"]);

   for (key, off) in [("logEdits", false), ("ignoreSelf", true)] {
      harness.set_setting(key, SettingValue::Bool(off));
      assert!(harness.host().panel_items.is_empty(), "{key}");
      harness.dispatch_incoming(&msg("701", "42", key).to_string());
      harness.tick(0);
      assert!(harness.host().panel_items.is_empty(), "{key}");
      harness.set_setting(key, SettingValue::Bool(!off));
      assert_eq!(harness.plugin().shown.len(), 2, "{key}");
   }
}

#[test]
fn versions_fit_into_what_the_host_takes() {
   let entry = |content: String| {
      EditHistoryEntry {
         content,
         since: "2026-12-24T10:00:01".to_owned(),
      }
   };
   let message = |edits: &[EditHistoryEntry]| {
      LoggedMessage {
         id:             "5".to_owned(),
         latest_content: "now".to_owned(),
         edited_at:      String::new(),
         own:            true,
         edits:          edits.to_vec(),
      }
   };
   let long: Vec<_> = (0..32)
      .map(|i| entry(format!("{i} {}", "\"\\\n🎉".repeat(400))))
      .collect();
   for edits in [&long[..], &long[..1]] {
      let sent = versions_json(u64::MAX, &message(edits), false);
      assert!(sent.len() <= 2 * 1_024, "{}", sent.len());
      let v: Value = serde_json::from_str(&sent).expect("valid json");
      let newest = v["old"].as_array().and_then(|o| o.last()).cloned();
      let start = if edits.len() == 1 { "0 " } else { "31 " };
      assert!(newest.is_some_and(|n| n.as_str().is_some_and(|n| n.starts_with(start))));
   }
   let few = [entry("a".to_owned()), entry(" b ".to_owned())];
   assert_eq!(
      versions_json(5, &message(&few), true),
      r#"{"id":"5","inline":true,"old":["a","b"],"since":[1798106401,1798106401,null]}"#
   );
}

#[test]
fn only_the_newest_messages_go_to_the_host() {
   let mut harness = make_harness(None, Some("42"), true);
   for id in 1_000..1_550 {
      for text in ["one", "two"] {
         harness.dispatch_incoming(&msg(&id.to_string(), "42", text).to_string());
      }
   }
   let mut harness = restart(harness, 60);
   assert_eq!(harness.plugin().shown.len(), 20, "some at once");
   for _ in 0..40 {
      harness.tick(0);
   }
   let mut shown: Vec<u64> = harness.plugin().shown.iter().copied().collect();
   shown.sort_unstable();
   assert_eq!(shown, (1_050..1_550).collect::<Vec<u64>>());
   // The host forgets the first one now, and gets it again when it is read.
   for text in ["one", "two"] {
      harness.dispatch_incoming(&msg("2000", "42", text).to_string());
   }
   assert!(!harness.plugin().shown.contains(&1_050));
   harness.dispatch_incoming(&msg("1050", "42", "two").to_string());
   assert_eq!(told(&harness), (1_050, vec!["one".to_owned()]));
}
