//! Unit tests for `MessageLinkEmbeds` (`messageLinkEmbeds`).

use phencord_sdk::{
   GetMessageRoute,
   Grant,
   GrantV2,
   PluginV2,
   RestResponse,
   RestRoute,
   SettingValue,
   StoreQuery,
   StoreSnapshotEntry,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   Verdict,
   helpers::READ_BEFORE,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use super::MessageLinkEmbeds;

fn dispatch_json(harness: &mut TestHarnessV2<MessageLinkEmbeds>, msg: Value) -> Option<Value> {
   match harness.dispatch_incoming(&msg.to_string()) {
      Verdict::Modified(out) => Some(serde_json::from_str(&out).expect("valid json")),
      Verdict::Pass | Verdict::Block => None,
   }
}

#[test]
fn manifest_matches_native_spec_and_grants() {
   let v2 = <MessageLinkEmbeds as PluginV2>::manifest_v2();
   assert_eq!(v2.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::DiscordStoreRead,
      GrantV2::DiscordRestRead,
   ]);
   let manifest = v2.base;
   assert_eq!(manifest.id, "messageLinkEmbeds");
   assert_eq!(manifest.name, "MessageLinkEmbeds");
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Chat", "Appearance"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert!(manifest.dependencies.is_empty());
   assert_eq!(manifest.needs, vec![
      Grant::IncomingMessage,
      Grant::DynamicTheme
   ]);
   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, [
      "messageBackgroundColor",
      "listMode",
      "idList",
      "clearMessageCache"
   ]);
}

#[test]
fn message_link_embeds_renders_preview_and_clears_cache_on_token_change() {
   let mut harness = TestHarnessV2::<MessageLinkEmbeds>::new();
   harness.set_setting("automodEmbeds", SettingValue::String("always".to_owned()));
   harness.set_setting("messageBackgroundColor", SettingValue::Bool(true));
   harness.enable().expect("enable messageLinkEmbeds");

   assert!(
      harness
         .host()
         .v1
         .css
         .as_deref()
         .is_some_and(|css| css.contains("--phencord-mle-mode: \"always\""))
   );

   let target = json!({
       "id": "123456789012345678",
       "channel_id": "987654321098765432",
       "guild_id": "111111111111111111",
       "type": 0,
       "author": {
           "id": "420000000000000042",
           "username": "Bob",
           "discriminator": "0",
           "avatar": null
       },
       "content": "Pinned announcement",
       "timestamp": "2026-05-01T12:00:00.000Z",
       "embeds": []
   });
   assert!(dispatch_json(&mut harness, target).is_none());

   let linker = json!({
       "id": "123456789012345679",
       "channel_id": "987654321098765432",
       "guild_id": "111111111111111111",
       "author": { "id": "43", "username": "Carol" },
       "content": "See https://discord.com/channels/111111111111111111/987654321098765432/123456789012345678"
   });
   let out = dispatch_json(&mut harness, linker).expect("preview embed inserted");
   assert_eq!(out["embeds"][0]["type"], "rich");
   assert_eq!(
      out["embeds"][0]["description"],
      "Pinned announcement\n<#987654321098765432>"
   );
   assert_eq!(out["embeds"][0]["color"], 0x313338);

   // clearMessageCache clears ONCE on setting transition, not on every
   // subsequent message.
   harness.set_setting(
      "clearMessageCache",
      SettingValue::String("clear-1".to_owned()),
   );
   let target_b = json!({
       "id": "123456789012345681",
       "channel_id": "987654321098765432",
       "guild_id": "111111111111111111",
       "author": { "id": "42", "username": "Bob" },
       "content": "Still cached while token unchanged"
   });
   assert!(dispatch_json(&mut harness, target_b).is_none());
   let linker_b = json!({
       "id": "123456789012345682",
       "channel_id": "987654321098765432",
       "guild_id": "111111111111111111",
       "author": { "id": "43", "username": "Carol" },
       "content": "See https://discord.com/channels/111111111111111111/987654321098765432/123456789012345681"
   });
   let out_b = dispatch_json(&mut harness, linker_b).expect("preview embed inserted");
   assert_eq!(
      out_b["embeds"][0]["description"],
      "Still cached while token unchanged\n<#987654321098765432>"
   );

   // Link inside code span is ignored.
   let in_code = json!({
       "id": "123456789012345683",
       "channel_id": "987654321098765432",
       "guild_id": "111111111111111111",
       "content": "`https://discord.com/channels/111111111111111111/987654321098765432/123456789012345681`"
   });
   assert!(dispatch_json(&mut harness, in_code).is_none());

   harness.disable();
   assert!(harness.host().v1.css.is_none());
}

#[test]
fn message_link_embeds_isolates_dms_and_untrusted_whitelist_guild_ids() {
   let mut harness = TestHarnessV2::<MessageLinkEmbeds>::new();
   harness.set_setting("listMode", SettingValue::String("whitelist".to_owned()));
   harness.set_setting(
      "idList",
      SettingValue::String("111111111111111111".to_owned()),
   );
   harness.enable().expect("enable messageLinkEmbeds");

   // Cache a private DM (guild_id = None) and a guild message from guild 222.
   let dm = json!({
       "id": "900000000000000001",
       "channel_id": "800000000000000001",
       "content": "super secret DM password",
       "author": { "id": "700000000000000001", "username": "Alice" }
   });
   assert!(dispatch_json(&mut harness, dm).is_none());

   let other_guild = json!({
       "id": "900000000000000002",
       "channel_id": "800000000000000002",
       "guild_id": "222222222222222222",
       "content": "private guild B message",
       "author": { "id": "700000000000000002", "username": "Bob" }
   });
   assert!(dispatch_json(&mut harness, other_guild).is_none());

   // Guild message linking to the private DM must NEVER leak DM content.
   let guild_attacker = json!({
       "id": "900000000000000003",
       "channel_id": "800000000000000003",
       "guild_id": "111111111111111111",
       "content": "https://discord.com/channels/@me/800000000000000001/900000000000000001"
   });
   assert!(dispatch_json(&mut harness, guild_attacker).is_none());

   // Forging whitelisted guild_id 111 in the URL for a message cached in guild
   // 222 must NEVER bypass guild isolation.
   let forged_link = json!({
       "id": "900000000000000004",
       "channel_id": "800000000000000003",
       "guild_id": "111111111111111111",
       "content": "https://discord.com/channels/111111111111111111/800000000000000002/900000000000000002"
   });
   assert!(dispatch_json(&mut harness, forged_link).is_none());

   let unverified_whitelist = json!({
       "id": "900000000000000005",
       "channel_id": "800000000000000099",
       "guild_id": "333333333333333333",
       "content": "https://discord.com/channels/111111111111111111/800000000000000098/900000000000000098"
   });
   assert!(dispatch_json(&mut harness, unverified_whitelist).is_none());

   // Deduplication + <=4 embeds cap when multiple cached messages in guild 111
   // are linked.
   for i in 1..=6u64 {
      let m = json!({
          "id": format!("91000000000000000{i}"),
          "channel_id": "810000000000000001",
          "guild_id": "111111111111111111",
          "content": format!("msg {i}"),
          "author": { "id": "700000000000000001", "username": "Alice" }
      });
      assert!(dispatch_json(&mut harness, m).is_none());
   }
   let multi = json!({
       "id": "920000000000000001",
       "channel_id": "810000000000000001",
       "guild_id": "111111111111111111",
       "content": concat!(
           "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000001 ",
           "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000001 ",
           "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000002 ",
           "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000003 ",
           "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000004 ",
           "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000005"
       )
   });
   let out = dispatch_json(&mut harness, multi).expect("multi embeds inserted");
   assert_eq!(out["embeds"].as_array().map(Vec::len), Some(4));
}

#[test]
fn message_link_embeds_show_history_targets_and_keep_known_guild() {
   let mut harness = TestHarnessV2::<MessageLinkEmbeds>::new();
   harness.enable().expect("enable messageLinkEmbeds");
   let link = |g: &str, c: &str, m: &str| format!("see https://discord.com/channels/{g}/{c}/{m}");
   let linker = |guild: &str, content: String| {
      json!({
          "id": "123456789012345690",
          "channel_id": "222222222222222222",
          "guild_id": guild,
          "author": { "id": "7", "username": "c" },
          "content": content
      })
   };

   // History page: no guild_id on the target.
   let history = json!({
       "id": "123456789012345601",
       "channel_id": "333333333333333333",
       "author": { "id": "8", "username": "b" },
       "content": "from history"
   });
   assert!(dispatch_json(&mut harness, history).is_none());
   let g = "111111111111111111";
   let same_guild = linker(g, link(g, "333333333333333333", "123456789012345601"));
   let out = dispatch_json(&mut harness, same_guild).expect("same-guild history preview");
   assert_eq!(
      out["embeds"][0]["description"],
      "from history\n<#333333333333333333>"
   );

   let other_guild = linker(
      "444444444444444444",
      link(g, "333333333333333333", "123456789012345601"),
   );
   assert!(dispatch_json(&mut harness, other_guild).is_none());

   // A live copy with guild_id, then a copy without it: the guild stays known.
   let mut live = json!({
       "id": "123456789012345602",
       "channel_id": "333333333333333333",
       "guild_id": g,
       "author": { "id": "8", "username": "b" },
       "content": "live text"
   });
   assert!(dispatch_json(&mut harness, live.clone()).is_none());
   live.as_object_mut().expect("object").remove("guild_id");
   assert!(dispatch_json(&mut harness, live).is_none());

   let cross = linker(
      "444444444444444444",
      link(g, "333333333333333333", "123456789012345602"),
   );
   let cross_out = dispatch_json(&mut harness, cross).expect("known guild preserved");
   assert_eq!(
      cross_out["embeds"][0]["description"],
      "live text\n<#333333333333333333>"
   );

   // Never loaded: no empty stub card.
   let unknown = linker(g, link(g, "333333333333333333", "123456789012345609"));
   assert!(dispatch_json(&mut harness, unknown).is_none());
}

#[test]
fn message_link_embeds_blacklist_and_existing_embeds_dedup() {
   let mut harness = TestHarnessV2::<MessageLinkEmbeds>::new();
   harness.set_setting("listMode", SettingValue::String("blacklist".to_owned()));
   harness.set_setting(
      "idList",
      SettingValue::String("555555555555555555".to_owned()),
   );
   harness.enable().expect("enable messageLinkEmbeds");

   let target = json!({
       "id": "930000000000000001",
       "channel_id": "830000000000000001",
       "guild_id": "111111111111111111",
       "author": { "id": "555555555555555555", "username": "Blocked" },
       "content": "should not preview"
   });
   assert!(dispatch_json(&mut harness, target).is_none());
   let linker = json!({
       "id": "930000000000000002",
       "channel_id": "830000000000000001",
       "guild_id": "111111111111111111",
       "content": "https://discord.com/channels/111111111111111111/830000000000000001/930000000000000001"
   });
   assert!(dispatch_json(&mut harness, linker).is_none());

   let allowed = json!({
       "id": "930000000000000003",
       "channel_id": "830000000000000001",
       "guild_id": "111111111111111111",
       "author": { "id": "777", "username": "Allowed" },
       "content": "ok"
   });
   assert!(dispatch_json(&mut harness, allowed).is_none());
   let already_embedded = json!({
       "id": "930000000000000004",
       "channel_id": "830000000000000001",
       "guild_id": "111111111111111111",
       "embeds": [{
           "url": "https://ptb.discord.com/channels/111111111111111111/830000000000000001/930000000000000003"
       }],
       "content": "https://discord.com/channels/111111111111111111/830000000000000001/930000000000000003"
   });
   assert!(dispatch_json(&mut harness, already_embedded).is_none());
}

#[test]
fn message_link_embeds_rejects_oversized_ids() {
   let mut harness = TestHarnessV2::<MessageLinkEmbeds>::new();
   harness.enable().expect("enable messageLinkEmbeds");

   let huge = "9".repeat(128);
   let oversized_target = json!({
       "id": huge,
       "channel_id": "830000000000000001",
       "guild_id": "111111111111111111",
       "author": { "id": "777", "username": "Alice" },
       "content": "should not be cached"
   });
   assert!(dispatch_json(&mut harness, oversized_target).is_none());
   assert!(
      harness
         .plugin()
         .cache
         .get("830000000000000001", &huge)
         .is_none()
   );

   let oversized_meta = json!({
       "id": "930000000000000099",
       "channel_id": "830000000000000001",
       "guild_id": huge,
       "author": { "id": huge, "username": "Alice" },
       "content": "meta dropped"
   });
   assert!(dispatch_json(&mut harness, oversized_meta).is_none());
   let cached = harness
      .plugin()
      .cache
      .get("830000000000000001", "930000000000000099")
      .expect("valid id cached");
   assert!(cached.guild_id.is_none());
   assert!(cached.author_id.is_none());
}

const GUILD: &str = "111111111111111111";
const HERE: &str = "222222222222222222";
const THERE: &str = "333333333333333333";
const TARGET: &str = "123456789012345601";
const LINKER: u64 = 123_456_789_012_345_690;

/// A message from a history page, they name no guild.
fn linker(content: &str) -> Value {
   json!({
       "id": LINKER.to_string(),
       "channel_id": HERE,
       "author": { "id": "700000000000000007", "username": "c" },
       "content": content
   })
}

fn link(guild: &str, channel: &str) -> String {
   format!("see https://discord.com/channels/{guild}/{channel}/{TARGET}")
}

/// Draws the message with the link, returns the lines below it.
fn draw(h: &mut TestHarnessV2<MessageLinkEmbeds>) -> Vec<String> {
   let around = |name: &str, number| {
      UiAncestorInfo {
         id_name:       Some(name.to_owned()),
         id_number:     number,
         automation_id: None,
         label:         None,
      }
   };
   let ops = h.dispatch_ui(&UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("{}/reveal".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        5,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![
         around("chat-visit-{}", Some(3)),
         around("msg", Some(LINKER)),
      ],
   });
   ops.iter()
      .flat_map(|op| {
         let UiOp::InsertElement(insert) = op else {
            panic!("expected InsertElement, got {op:?}");
         };
         // Above the reactions.
         assert_eq!(insert.index, 4);
         let UiElement::Column(column) = &insert.element else {
            panic!("expected Column, got {op:?}");
         };
         column.children.iter().map(|line| {
            let UiLeafElement::Text(line) = line else {
               panic!("expected Text, got {line:?}");
            };
            line.text.clone()
         })
      })
      .collect()
}

fn answer_channel(h: &mut TestHarnessV2<MessageLinkEmbeds>, snapshot: Option<Value>) {
   let (req, queries) = h
      .host()
      .store_reads
      .last()
      .expect("asks for a channel")
      .clone();
   assert_eq!(queries, vec![StoreQuery::Channel(THERE.to_owned())]);
   h.dispatch_store_response(
      req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         snapshot.is_some(),
         snapshot_json: snapshot.map(|s| s.to_string()),
      }]),
   );
}

fn answer_message(h: &mut TestHarnessV2<MessageLinkEmbeds>, id: &str) {
   let (req, route) = h
      .host()
      .rest_requests
      .last()
      .expect("asks for a message")
      .clone();
   let expected = GetMessageRoute {
      channel_id: THERE.to_owned(),
      message_id: TARGET.to_owned(),
   };
   assert_eq!(route, RestRoute::GetMessage(expected));
   let body = json!({
       "id": id,
       "channel_id": THERE,
       "author": { "id": "800000000000000008", "username": "b", "global_name": "Bea" },
       "content": "from long ago"
   });
   let found = RestResponse {
      status_code: 200,
      body_json:   body.to_string(),
   };
   h.dispatch_rest_response(req, Ok(&found));
}

#[test]
fn asks_discord_for_a_message_it_does_not_know() {
   let mut h = TestHarnessV2::<MessageLinkEmbeds>::new();
   h.enable().expect("enable messageLinkEmbeds");
   assert!(dispatch_json(&mut h, linker(&link(GUILD, THERE))).is_none());
   assert!(h.host().store_reads.is_empty());

   // Nothing is asked for before the message is on the screen, and nothing
   // twice.
   assert!(draw(&mut h).is_empty());
   assert!(draw(&mut h).is_empty());
   assert_eq!(h.host().store_reads.len(), 1);
   let rust = json!({ "id": THERE, "guild_id": GUILD, "name": "rust" });
   answer_channel(&mut h, Some(rust));
   assert!(draw(&mut h).is_empty());
   assert!(draw(&mut h).is_empty());
   assert_eq!(h.host().rest_requests.len(), 1);
   answer_message(&mut h, TARGET);
   assert_eq!(draw(&mut h), ["Bea in #rust", "from long ago"]);

   // From now on Discord draws the preview itself.
   let out = dispatch_json(&mut h, linker(&link(GUILD, THERE))).expect("a preview");
   assert_eq!(out["embeds"][0]["author"]["name"], "Bea");
   assert_eq!(out["embeds"][0].get("footer"), None);
   assert!(draw(&mut h).is_empty());

   // The link is gone after an edit.
   h.set_setting("clearMessageCache", SettingValue::String("x".to_owned()));
   assert!(dispatch_json(&mut h, linker(&link(GUILD, THERE))).is_none());
   assert!(dispatch_json(&mut h, linker("no link")).is_none());
   assert!(draw(&mut h).is_empty());
   assert_eq!(h.host().rest_requests.len(), 1);
   h.disable();
   assert!(h.host().ui_targets.is_empty());
}

#[test]
fn every_answer_draws_the_message_again() {
   let mut h = TestHarnessV2::<MessageLinkEmbeds>::new();
   h.enable().expect("enable messageLinkEmbeds");
   assert!(dispatch_json(&mut h, linker(&link(GUILD, THERE))).is_none());
   draw(&mut h);
   let drawn = h.host().v1.refresh_requests;
   let rust = json!({ "id": THERE, "guild_id": GUILD, "name": "rust" });
   answer_channel(&mut h, Some(rust));
   assert_eq!(h.host().v1.refresh_requests, drawn + 1);
   draw(&mut h);
   answer_message(&mut h, TARGET);
   assert_eq!(h.host().v1.refresh_requests, drawn + 2);
}

#[test]
fn draws_the_preview_itself_below_a_message_that_is_open_already() {
   let mut h = TestHarnessV2::<MessageLinkEmbeds>::new();
   h.enable().expect("enable messageLinkEmbeds");
   let mut before = |message: Value| {
      let fields = message.to_string().split_off(1);
      let verdict = h.dispatch_incoming(&format!("{READ_BEFORE}{fields}"));
      assert!(matches!(verdict, Verdict::Pass));
   };
   before(json!({
       "id": TARGET,
       "channel_id": THERE,
       "guild_id": GUILD,
       "author": { "id": "800000000000000008", "username": "b", "global_name": "Bea" },
       "content": "from this morning"
   }));
   before(linker(&link(GUILD, THERE)));
   assert!(draw(&mut h).is_empty());
   answer_channel(
      &mut h,
      Some(json!({ "id": THERE, "guild_id": GUILD, "name": "rust" })),
   );
   assert_eq!(draw(&mut h), ["Bea in #rust", "from this morning"]);
   assert!(h.host().rest_requests.is_empty());
}

#[test]
fn asks_for_nothing_where_the_link_does_not_lead() {
   let other = json!({ "id": THERE, "guild_id": "444444444444444444", "name": "rust" });
   let direct = json!({ "id": THERE, "guild_id": null, "name": null });
   for snapshot in [None, Some(other), Some(direct)] {
      let mut h = TestHarnessV2::<MessageLinkEmbeds>::new();
      h.enable().expect("enable messageLinkEmbeds");
      assert!(dispatch_json(&mut h, linker(&link(GUILD, THERE))).is_none());
      assert!(draw(&mut h).is_empty());
      answer_channel(&mut h, snapshot);
      assert!(draw(&mut h).is_empty());
      assert!(h.host().rest_requests.is_empty());
      assert_eq!(h.host().store_reads.len(), 1);
   }
}

#[test]
fn a_fetched_message_obeys_the_list_and_has_to_be_the_right_one() {
   let mut h = TestHarnessV2::<MessageLinkEmbeds>::new();
   h.enable().expect("enable messageLinkEmbeds");
   assert!(dispatch_json(&mut h, linker(&link(GUILD, THERE))).is_none());
   draw(&mut h);
   let rust = json!({ "id": THERE, "guild_id": GUILD, "name": "rust" });
   answer_channel(&mut h, Some(rust));
   draw(&mut h);
   answer_message(&mut h, "123456789012345602");
   assert!(draw(&mut h).is_empty());

   h.set_setting("clearMessageCache", SettingValue::String("x".to_owned()));
   draw(&mut h);
   answer_message(&mut h, TARGET);
   assert_eq!(draw(&mut h).len(), 2);
   let author = SettingValue::String("800000000000000008".to_owned());
   h.set_setting("idList", author);
   assert!(draw(&mut h).is_empty());
}

#[test]
fn a_history_page_previews_links_into_its_own_channel() {
   let mut h = TestHarnessV2::<MessageLinkEmbeds>::new();
   h.enable().expect("enable messageLinkEmbeds");
   let target = json!({ "id": TARGET, "channel_id": HERE, "content": "above" });
   assert!(dispatch_json(&mut h, target).is_none());
   let out = dispatch_json(&mut h, linker(&link(GUILD, HERE))).expect("a preview");
   let text = format!("above\n<#{HERE}>");
   assert_eq!(out["embeds"][0]["description"], text);
}

#[test]
fn guild_history_message_never_embeds_or_fetches_a_dm_link() {
   // Cached DM message must never leak into a guild history message (no
   // guild_id).
   let mut h = TestHarnessV2::<MessageLinkEmbeds>::new();
   h.enable().expect("enable messageLinkEmbeds");
   let dm_msg = json!({
      "id": TARGET,
      "channel_id": THERE,
      "author": { "id": "800000000000000008", "username": "Bea" },
      "content": "private dm secret"
   });
   assert!(dispatch_json(&mut h, dm_msg).is_none());
   assert!(dispatch_json(&mut h, linker(&link("@me", THERE))).is_none());

   // Drawing checks the source channel first and stops once Discord confirms it
   // is a guild.
   assert!(draw(&mut h).is_empty());
   let (req, queries) = h.host().store_reads[0].clone();
   assert_eq!(queries, vec![StoreQuery::Channel(HERE.to_owned())]);
   h.dispatch_store_response(
      req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(
            json!({ "id": HERE, "guild_id": GUILD, "name": "general" }).to_string(),
         ),
      }]),
   );
   assert!(draw(&mut h).is_empty());
   assert_eq!(h.host().store_reads.len(), 1);
   assert!(h.host().rest_requests.is_empty());

   // A second history message in the same confirmed guild channel does not even
   // queue.
   assert!(dispatch_json(&mut h, linker(&link("@me", THERE))).is_none());
   assert!(draw(&mut h).is_empty());
   assert_eq!(h.host().store_reads.len(), 1);

   // Real DM history message linking to a DM still renders once both DM
   // channels confirm.
   let mut dm_h = TestHarnessV2::<MessageLinkEmbeds>::new();
   dm_h.enable().expect("enable messageLinkEmbeds");
   assert!(dispatch_json(&mut dm_h, linker(&link("@me", THERE))).is_none());
   assert!(draw(&mut dm_h).is_empty());
   let (src_req, src_q) = dm_h.host().store_reads[0].clone();
   assert_eq!(src_q, vec![StoreQuery::Channel(HERE.to_owned())]);
   dm_h.dispatch_store_response(
      src_req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(json!({ "id": HERE, "guild_id": null }).to_string()),
      }]),
   );
   assert!(draw(&mut dm_h).is_empty());
   answer_channel(&mut dm_h, Some(json!({ "id": THERE, "guild_id": null })));
   assert!(draw(&mut dm_h).is_empty());
   answer_message(&mut dm_h, TARGET);
   assert_eq!(draw(&mut dm_h), ["Bea", "from long ago"]);

   // Even after THERE is confirmed as a DM and TARGET is cached, a guild
   // history message (no guild_id) linking to @me/THERE/TARGET must not embed.
   let guild_ch = "555555555555555555";
   let guild_hist = json!({
      "id": (LINKER + 1).to_string(),
      "channel_id": guild_ch,
      "author": { "id": "700000000000000007", "username": "c" },
      "content": link("@me", THERE)
   });
   assert!(dispatch_json(&mut dm_h, guild_hist).is_none());

   // Same-channel history target must not embed when source.guild_id
   // contradicts the link.
   let mut mismatch_h = TestHarnessV2::<MessageLinkEmbeds>::new();
   mismatch_h.enable().expect("enable messageLinkEmbeds");
   assert!(
      dispatch_json(
         &mut mismatch_h,
         json!({ "id": TARGET, "channel_id": HERE, "content": "above" })
      )
      .is_none()
   );
   let forged = json!({
      "id": LINKER.to_string(),
      "channel_id": HERE,
      "guild_id": "444444444444444444",
      "content": link(GUILD, HERE)
   });
   assert!(dispatch_json(&mut mismatch_h, forged).is_none());
}

#[test]
fn partial_message_update_keeps_cached_author_and_content_for_link_previews() {
   let mut h = TestHarnessV2::<MessageLinkEmbeds>::new();
   h.enable().expect("enable messageLinkEmbeds");
   let original = json!({
      "id": TARGET,
      "channel_id": HERE,
      "guild_id": GUILD,
      "author": { "id": "800000000000000008", "username": "Bob" },
      "content": "Original text",
      "timestamp": "2026-05-01T12:00:00.000Z"
   });
   assert!(dispatch_json(&mut h, original).is_none());

   // Embed-unfurl update omits content, author, timestamp, and guild_id.
   let unfurl = json!({
      "id": TARGET,
      "channel_id": HERE,
      "embeds": [{ "url": "https://example.com", "title": "Example" }]
   });
   assert!(dispatch_json(&mut h, unfurl).is_none());

   let ref_msg = json!({
      "id": LINKER.to_string(),
      "channel_id": HERE,
      "guild_id": GUILD,
      "content": link(GUILD, HERE)
   });
   let out = dispatch_json(&mut h, ref_msg.clone()).expect("preview keeps original data");
   assert_eq!(out["embeds"][0]["author"]["name"], "Bob");
   assert_eq!(
      out["embeds"][0]["description"],
      format!("Original text\n<#{HERE}>")
   );
   assert_eq!(out["embeds"][0]["timestamp"], "2026-05-01T12:00:00.000Z");

   // Content-only edit updates content while keeping author, guild_id, and
   // timestamp.
   let edit = json!({
      "id": TARGET,
      "channel_id": HERE,
      "content": "Edited text"
   });
   assert!(dispatch_json(&mut h, edit).is_none());
   let out2 = dispatch_json(&mut h, ref_msg).expect("preview shows edited content with author");
   assert_eq!(out2["embeds"][0]["author"]["name"], "Bob");
   assert_eq!(
      out2["embeds"][0]["description"],
      format!("Edited text\n<#{HERE}>")
   );
   assert_eq!(out2["embeds"][0]["timestamp"], "2026-05-01T12:00:00.000Z");

   // An embed-only update for an unseen message must not create an empty stub.
   let unseen_id = "123456789012345677";
   let unseen_unfurl = json!({
      "id": unseen_id,
      "channel_id": THERE,
      "embeds": [{ "url": "https://example.com" }]
   });
   assert!(dispatch_json(&mut h, unseen_unfurl).is_none());
   assert!(h.plugin().cache.get(THERE, unseen_id).is_none());
}
