//! Tests of `mentionAvatars`: whose picture goes into which mention.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   ImplementedHooks,
   TextContext,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use super::*;

const M: &str = "200000000000000001";
const MIA: &str = "100000000000000001";
const LEO: &str = "100000000000000002";
const NORA: &str = "100000000000000003";
const OWLS: &str = "140000000000000001";
const GUILD: &str = "120000000000000001";

type Harness = TestHarnessV2<MentionAvatars>;

fn word(run: u32) -> String {
   format!("chat-row-{M}.2.0.0.0.r{run}")
}

fn started() -> Harness {
   let mut harness = Harness::new();
   harness.host_mut().v1.active_guild_id = Some(GUILD.to_owned());
   harness.enable().expect("enable");
   harness
}

fn hear(harness: &mut Harness, content: &str) {
   let message = json!({
      "id": M,
      "content": content,
      "author": { "id": NORA, "username": "nora", "global_name": "Nora", "avatar": "a_n0" },
      "mentions": [
         { "id": MIA, "username": "mia", "global_name": "Mia", "avatar": "aa11" },
         { "id": LEO, "username": "leo", "global_name": null, "avatar": null },
      ],
   });
   let verdict = harness.dispatch_incoming(&message.to_string());
   assert!(matches!(verdict, Verdict::Pass));
}

/// Discord writes `text` into the clickable `run` of the message.
fn write(harness: &mut Harness, text: &str, run: u32) -> Vec<UiTextOp> {
   harness.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text:              text.to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   false,
      id_path:           vec!["msg".to_owned(), word(run), "{}/word/{}/{}".to_owned()],
      ancestor_divs:     13,
      runs:              Vec::new(),
   })
}

/// What stands in front of the text of `run`.
fn picture(harness: &mut Harness, run: u32) -> Option<String> {
   let ops = harness.dispatch_ui(&UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some(word(run)),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        8,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   });
   let UiOp::InsertElement(UiInsert { index: 0, element }) = ops.into_iter().next()? else {
      panic!("not in front");
   };
   match element {
      UiElement::Leaf(UiLeafElement::Icon(icon)) => {
         assert_eq!(icon.size_px, Some(PICTURE_PX));
         Some(icon.icon_name)
      },
      UiElement::Leaf(UiLeafElement::Text(emoji)) => Some(emoji.text),
      other => panic!("{other:?}"),
   }
}

fn repaints(harness: &Harness) -> usize {
   harness.host().v1.refresh_requests
}

fn answer(harness: &mut Harness, request: u64, json: Option<Value>) {
   let entry = StoreSnapshotEntry {
      query_index:   0,
      found:         json.is_some(),
      snapshot_json: json.map(|json| json.to_string()),
   };
   harness.dispatch_store_response(request, Ok(&[entry]));
}

#[test]
fn a_picture_stands_in_front_of_the_name_from_the_next_frame_on() {
   let mut harness = started();
   hear(
      &mut harness,
      &format!("<@{MIA}> and <@!{LEO}>, see https://a.b"),
   );
   assert_eq!(picture(&mut harness, 0), None);
   assert!(write(&mut harness, "@Mia", 0).is_empty());
   assert_eq!(repaints(&harness), 1);
   assert_eq!(
      picture(&mut harness, 0).as_deref(),
      Some("avatar:100000000000000001/aa11")
   );

   write(&mut harness, "@leo", 2);
   // Somebody without a picture has the one Discord gives them.
   assert_eq!(
      picture(&mut harness, 2).as_deref(),
      Some("avatar:100000000000000002")
   );
   write(&mut harness, "https://a.b", 4);
   assert_eq!(picture(&mut harness, 4), None);

   // Drawn again nothing changes.
   assert_eq!(repaints(&harness), 2);
   write(&mut harness, "@Mia", 0);
   write(&mut harness, "@leo", 2);
   assert_eq!(repaints(&harness), 2);
}

#[test]
fn a_name_from_a_server_is_told_by_its_place() {
   let mut harness = started();
   hear(&mut harness, &format!("<@{MIA}> `<@{NORA}>` <@{LEO}>"));
   write(&mut harness, "@Queen of the Owls", 0);
   assert_eq!(picture(&mut harness, 0), None);
   assert_eq!(repaints(&harness), 0);
   // Now both are there and the first is told apart too.
   write(&mut harness, "@Leo the Great", 4);
   assert_eq!(
      picture(&mut harness, 4).as_deref(),
      Some("avatar:100000000000000002")
   );
   write(&mut harness, "@Queen of the Owls", 0);
   assert_eq!(
      picture(&mut harness, 0).as_deref(),
      Some("avatar:100000000000000001/aa11")
   );
}

#[test]
fn a_known_name_needs_no_place() {
   let mut harness = started();
   // The first is behind a spoiler and not drawn, the last is only a link.
   hear(
      &mut harness,
      &format!("||<@{NORA}>|| <@{LEO}> <@{MIA}> @here [@fake](https://a.b)"),
   );
   write(&mut harness, "@fake", 9);
   write(&mut harness, "@Mia", 5);
   assert_eq!(
      picture(&mut harness, 5).as_deref(),
      Some("avatar:100000000000000001/aa11")
   );
   write(&mut harness, "@here", 7);
   assert_eq!(picture(&mut harness, 7), None);
   assert_eq!(picture(&mut harness, 9), None);
}

#[test]
fn names_from_the_server_settle_it() {
   let mut harness = started();
   // As many texts as mentions, one of them hidden and one only a link.
   hear(
      &mut harness,
      &format!("||<@{NORA}>|| <@{MIA}> <@{LEO}> [@fake](https://a.b)"),
   );
   write(&mut harness, "@Mia", 2);
   write(&mut harness, "@Leo the Great", 4);
   let of = |id: &str| StoreQuery::Member(GUILD.to_owned(), id.to_owned());
   let asked = vec![(1, vec![of(NORA), of(MIA), of(LEO)])];
   assert_eq!(harness.host().store_reads, asked);
   assert_eq!(picture(&mut harness, 4), None);

   let nick = |index: u16, nick: Value| {
      StoreSnapshotEntry {
         query_index:   index,
         found:         true,
         snapshot_json: Some(json!({ "nick": nick }).to_string()),
      }
   };
   let nicks = [
      nick(0, Value::Null),
      nick(1, Value::Null),
      nick(2, json!("Leo the Great")),
   ];
   harness.dispatch_store_response(1, Ok(&nicks));
   write(&mut harness, "@Leo the Great", 4);
   assert_eq!(
      picture(&mut harness, 4).as_deref(),
      Some("avatar:100000000000000002")
   );
   write(&mut harness, "@fake", 6);
   assert_eq!(picture(&mut harness, 6), None);

   let mut renamed = |id: &str, nick: &str, run: u32| {
      let before = repaints(&harness);
      harness.dispatch_gateway(&GatewayEvent {
         name:            "GUILD_MEMBER_UPDATE".to_owned(),
         payload_json:    json!({ "guild_id": GUILD, "nick": nick, "user": { "id": id } })
            .to_string(),
         current_user_id: None,
      });
      let drawn = repaints(&harness) > before;
      write(&mut harness, &format!("@{nick}"), run);
      (drawn, picture(&mut harness, run).is_some())
   };
   assert_eq!(renamed(LEO, "Leo the Second", 4), (true, true));
   assert_eq!(renamed(LEO, "Leo the Second", 4), (false, true));
   // Nobody asked for this one.
   assert_eq!(renamed("100000000000000008", "Zoe", 8), (false, false));
   assert_eq!(harness.host().store_reads, asked);
}

#[test]
fn people_with_the_same_name_are_told_apart_by_their_place() {
   let mut harness = started();
   let alex = |id: &str, avatar: &str| json!({ "id": id, "username": id, "global_name": "Alex", "avatar": avatar });
   let message = json!({
      "id": M,
      "content": format!("<@{MIA}> meet <@{LEO}>"),
      "author": alex(NORA, "cc33"),
      "mentions": [alex(MIA, "aa11"), alex(LEO, "bb22")],
   });
   harness.dispatch_incoming(&message.to_string());
   let both = |harness: &mut Harness| {
      for run in [1, 3, 1] {
         write(harness, "@Alex", run);
      }
      [1, 3].map(|run| picture(harness, run))
   };
   let theirs = [
      "avatar:100000000000000001/aa11",
      "avatar:100000000000000002/bb22",
   ];
   assert_eq!(both(&mut harness), theirs.map(|name| Some(name.to_owned())));

   // Neither has another name on the server.
   let none = [0, 1].map(|query_index| {
      StoreSnapshotEntry {
         query_index,
         found: true,
         snapshot_json: Some(r#"{ "nick": null }"#.to_owned()),
      }
   });
   harness.dispatch_store_response(1, Ok(&none));
   assert_eq!(both(&mut harness), theirs.map(|name| Some(name.to_owned())));
}

#[test]
fn the_store_is_asked_for_no_more_than_it_takes_at_once() {
   let mut harness = started();
   let crowd = (0..20).map(|n| format!("<@{}>", 300_000_000_000_000_000_u64 + n));
   hear(&mut harness, &crowd.collect::<String>());
   for run in 1..4 {
      write(&mut harness, "@Somebody", run);
   }
   let reads = harness.host().store_reads.iter();
   let asked = reads.map(|(_, queries)| queries.len()).collect::<Vec<_>>();
   assert_eq!(asked, [16, 4]);
}

#[test]
fn roles_show_their_icon_unless_it_is_switched_off() {
   let mut harness = started();
   hear(&mut harness, &format!("<@&{OWLS}>"));
   write(&mut harness, "@Owls", 0);
   write(&mut harness, "@Owls", 0);
   assert_eq!(picture(&mut harness, 0), None);
   // The server of the open chat is asked once.
   assert_eq!(harness.host().store_reads, vec![(1, vec![
      StoreQuery::GuildRoles(GUILD.to_owned())
   ])]);
   answer(
      &mut harness,
      1,
      Some(json!([
         { "id": "140000000000000009", "name": "Plain", "icon": null, "unicode_emoji": null },
         { "id": OWLS, "name": "Owls", "icon": "0af9", "unicode_emoji": null },
      ])),
   );
   assert_eq!(repaints(&harness), 1);
   write(&mut harness, "@Owls", 0);
   assert_eq!(
      picture(&mut harness, 0).as_deref(),
      Some("role-icon:140000000000000001/0af9")
   );

   harness.set_setting("showRoleIcons", SettingValue::Bool(false));
   assert_eq!(repaints(&harness), 3);
   write(&mut harness, "@Owls", 0);
   assert_eq!(picture(&mut harness, 0), None);
   harness.set_setting("showRoleIcons", SettingValue::Bool(true));

   let mut change = |icon: Value, emoji: Value| {
      harness.dispatch_gateway(&GatewayEvent {
         name:            "GUILD_ROLE_UPDATE".to_owned(),
         payload_json:    json!({
            "guild_id": GUILD,
            "role": { "id": OWLS, "name": "Owls", "icon": icon, "unicode_emoji": emoji },
         })
         .to_string(),
         current_user_id: None,
      });
      write(&mut harness, "@Owls", 0);
      picture(&mut harness, 0)
   };
   assert_eq!(change(Value::Null, json!("🦉")).as_deref(), Some("🦉"));
   assert_eq!(change(Value::Null, Value::Null), None);
}

#[test]
fn the_store_is_asked_once_for_somebody_nobody_has_seen() {
   let stranger = "100000000000000009";
   let mut harness = started();
   hear(&mut harness, &format!("<@{stranger}> <@{MIA}>"));
   write(&mut harness, "@Mia", 2);
   write(&mut harness, "@Somebody", 0);
   write(&mut harness, "@Somebody", 0);
   let of = |id: &str| StoreQuery::Member(GUILD.to_owned(), id.to_owned());
   assert_eq!(harness.host().store_reads, vec![
      (1, vec![of(stranger), of(MIA)]),
      (2, vec![StoreQuery::User(stranger.to_owned())]),
   ]);
   answer(
      &mut harness,
      2,
      Some(json!({ "username": "somebody", "avatar": "bb22" })),
   );
   write(&mut harness, "@Somebody", 0);
   assert_eq!(
      picture(&mut harness, 0).as_deref(),
      Some("avatar:100000000000000009/bb22")
   );

   // Nobody knows this one either.
   let unknown = "100000000000000010";
   hear(&mut harness, &format!("<@{unknown}>"));
   write(&mut harness, "@unknown-user", 0);
   answer(&mut harness, 3, None);
   answer(&mut harness, 4, None);
   write(&mut harness, "@unknown-user", 0);
   assert_eq!(picture(&mut harness, 0), None);
   assert_eq!(harness.host().store_reads.len(), 4);
}

#[test]
fn the_at_sign_goes_from_people_only() {
   let mut harness = started();
   hear(&mut harness, &format!("<@{MIA}> <@&{OWLS}> @everyone"));
   assert!(write(&mut harness, "@Mia", 0).is_empty());
   harness.set_setting("showAtSymbol", SettingValue::Bool(false));
   let without = |name: &str| vec![UiTextOp::SetText(name.to_owned())];
   assert_eq!(write(&mut harness, "@Mia", 0), without("Mia"));
   assert!(write(&mut harness, "@everyone", 4).is_empty());
   assert!(write(&mut harness, "@Owls", 2).is_empty());
   assert!(picture(&mut harness, 0).is_some());
}

#[test]
fn a_message_read_late_and_a_new_picture_are_drawn() {
   let mut harness = started();
   write(&mut harness, "@Mia", 0);
   assert_eq!(repaints(&harness), 0);
   hear(&mut harness, &format!("<@{MIA}>"));
   assert_eq!(repaints(&harness), 1);
   write(&mut harness, "@Mia", 0);

   let changed = json!({
      "id": "200000000000000002",
      "content": "new hat",
      "author": { "id": MIA, "username": "mia", "global_name": "Mia", "avatar": "cc33" },
   });
   harness.dispatch_incoming(&changed.to_string());
   write(&mut harness, "@Mia", 0);
   assert_eq!(repaints(&harness), 3);
   assert_eq!(
      picture(&mut harness, 0).as_deref(),
      Some("avatar:100000000000000001/cc33")
   );
}

#[test]
fn switched_off_it_forgets_everything() {
   let mut harness = started();
   assert_eq!(harness.host().ui_targets, vec![words()]);
   assert_eq!(harness.host().ui_text_scopes, vec![words()]);
   hear(&mut harness, &format!("<@{MIA}>"));
   write(&mut harness, "@Mia", 0);
   assert!(picture(&mut harness, 0).is_some());
   harness.disable();
   assert!(harness.host().ui_targets.is_empty());
   assert!(harness.host().ui_text_scopes.is_empty());
   write(&mut harness, "@Mia", 0);
   assert_eq!(picture(&mut harness, 0), None);
}

#[test]
fn it_asks_for_what_the_host_calls_it_with() {
   let manifest = MentionAvatars::manifest_v2();
   assert_eq!(
      manifest.hooks,
      ImplementedHooks::GATEWAY_EVENT
         | ImplementedHooks::INCOMING_MESSAGE
         | ImplementedHooks::UI_LAYOUT
         | ImplementedHooks::UI_TEXT
         | ImplementedHooks::ASYNC_CALLBACKS
   );
   assert_eq!(manifest.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::UiTapText,
      GrantV2::DiscordStoreRead,
   ]);
}

#[test]
fn a_member_answer_before_the_user_does_not_hide_their_picture() {
   let stranger = "100000000000000009";
   let mut harness = started();
   hear(&mut harness, &format!("<@{stranger}> <@{MIA}>"));

   // First draw the unknown mention before @Mia so look_up waits for all runs
   // and only Member queries are sent so far.
   write(&mut harness, "@Somebody", 0);
   let of = |id: &str| StoreQuery::Member(GUILD.to_owned(), id.to_owned());
   assert_eq!(harness.host().store_reads, vec![(1, vec![
      of(stranger),
      of(MIA),
   ])]);

   // The member answer arrives first with no server nickname, while User is
   // still unknown.
   let none = [0, 1].map(|query_index| {
      StoreSnapshotEntry {
         query_index,
         found: true,
         snapshot_json: Some(r#"{ "nick": null }"#.to_owned()),
      }
   });
   harness.dispatch_store_response(1, Ok(&none));

   // Once @Mia draws too, @Somebody must still resolve and ask for User.
   write(&mut harness, "@Mia", 2);
   write(&mut harness, "@Somebody", 0);
   assert_eq!(harness.host().store_reads, vec![
      (1, vec![of(stranger), of(MIA)]),
      (2, vec![StoreQuery::User(stranger.to_owned())]),
   ]);
   answer(
      &mut harness,
      2,
      Some(json!({ "username": "somebody", "global_name": "Somebody", "avatar": "bb22" })),
   );
   write(&mut harness, "@Somebody", 0);
   assert_eq!(
      picture(&mut harness, 0).as_deref(),
      Some("avatar:100000000000000009/bb22")
   );

   // Once both user and member records are known, a mismatched link text is
   // still rejected.
   hear(
      &mut harness,
      &format!("||<@{stranger}>|| [@fake](https://a.b)"),
   );
   write(&mut harness, "@fake", 6);
   assert_eq!(picture(&mut harness, 6), None);
}
