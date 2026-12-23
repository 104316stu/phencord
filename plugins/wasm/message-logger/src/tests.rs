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
   state::{
      LoggedMessage,
      MAX_TOTAL_HISTORY_BYTES,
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
      "Temporarily logs edited messages of other users."
   );
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Chat", "Utility"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert!(manifest.dependencies.is_empty());
   assert_eq!(manifest.needs, vec![
      Grant::Gateway,
      Grant::IncomingMessage,
      Grant::DynamicTheme
   ]);
   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, [
      "logEdits",
      "inlineEdits",
      "ignoreBots",
      "ignoreUsers",
      "ignoreChannels",
      "ignoreGuilds"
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

   // Edit event -> inline edit history prepended.
   let m1_edit = json!({
       "id": "101", "channel_id": "1", "guild_id": "7",
       "author": { "id": "42", "username": "Alice" },
       "content": "hello rust",
       "edited_timestamp": "2026-05-01T12:00:00.000Z"
   });
   let out = dispatch_json(&mut harness, m1_edit).expect("edit history rendered");
   assert_eq!(
      out["content"],
      "\u{2060}hello world *(edited)*\u{2060}\nhello rust"
   );
   assert!(out.get("_phencord_message_logger").is_none());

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
      assert!(dispatch_json(&mut harness, edit).is_some());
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

   // Never writes private messages/DMs into LocalStore.
   assert!(harness.host().store.is_empty());

   // disable clears RAM cache and CSS cleanly.
   harness.disable();
   assert!(harness.plugin().state.entries.is_empty());
   assert!(harness.plugin().state.order.is_empty());
   assert!(harness.host().css.is_none());
}

#[test]
fn message_logger_never_changes_own_messages_or_unknown_account() {
   let mut harness = make_harness(None, Some("42"), true);
   assert!(dispatch_json(&mut harness, msg("900", "42", "own v1")).is_none());
   assert!(dispatch_json(&mut harness, msg("900", "42", "own v2")).is_none());
   assert!(harness.plugin().state.entries.is_empty());

   let mut unknown = make_harness(None, None, false);
   assert!(dispatch_json(&mut unknown, msg("901", "7", "a")).is_none());
   assert!(dispatch_json(&mut unknown, msg("901", "7", "b")).is_none());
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
   assert!(harness.plugin().state.entries.is_empty());
}

#[test]
fn message_logger_keeps_long_current_text_whole_and_survives_reparse() {
   let mut harness = make_harness(None, Some("42"), true);
   let old = "o".repeat(1900);
   let new = format!("{}END", "n".repeat(3990));
   assert!(dispatch_json(&mut harness, msg("902", "7", &old)).is_none());
   let edited = dispatch_json(&mut harness, msg("902", "7", &new)).expect("edited");
   let content = edited["content"].as_str().expect("string content");
   assert!(content.ends_with(&new));
   assert!(content.starts_with("\u{2060}o"));

   assert!(dispatch_json(&mut harness, msg("903", "7", "first\nline")).is_none());
   let out = dispatch_json(&mut harness, msg("903", "7", "second")).expect("edited");
   let rendered = out["content"].as_str().expect("string").to_owned();
   assert_eq!(rendered, "\u{2060}first\nline *(edited)*\u{2060}\nsecond");

   // Channel reload keeps history.
   let reload = dispatch_json(&mut harness, msg("903", "7", "second")).expect("reload");
   assert_eq!(reload["content"], rendered.as_str());

   // Cached copy with our own rendering does not duplicate history.
   let cached = dispatch_json(&mut harness, msg("903", "7", &rendered)).expect("cached");
   assert_eq!(cached["content"], rendered.as_str());
   assert_eq!(strip_rendered_history(&rendered), "second");
   assert_eq!(
      strip_rendered_history("~~old~~ *(edited)*\nsecond"),
      "second",
      "earlier releases"
   );
}

#[test]
fn message_logger_skips_empty_versions_and_keeps_one_history_embed() {
   let mut harness = make_harness(None, Some("42"), false);
   assert!(
      harness
         .host()
         .css
         .as_deref()
         .is_some_and(|css| css.contains("border-left"))
   );

   assert!(dispatch_json(&mut harness, msg("904", "7", "")).is_none());
   assert!(dispatch_json(&mut harness, msg("904", "7", "a caption")).is_none());
   let edited = dispatch_json(&mut harness, msg("904", "7", "better caption")).expect("embed");
   assert_eq!(edited["embeds"].as_array().map(Vec::len), Some(1));
   let again = dispatch_json(&mut harness, edited).expect("re-parse");
   assert_eq!(again["embeds"].as_array().map(Vec::len), Some(1));
   assert_eq!(again["content"], "better caption");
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
