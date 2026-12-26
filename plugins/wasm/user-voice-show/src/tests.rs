//! Unit tests for `UserVoiceShow` (`userVoiceShow`).

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   SettingValue,
   UiAncestorInfo,
   Verdict,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use super::*;

fn gw_event(name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: Some("42".to_owned()),
   }
}

fn channel_of<'h>(h: &'h TestHarnessV2<UserVoiceShow>, user: &str) -> Option<&'h str> {
   let presence = h.plugin().presence_for_user(user)?;
   Some(&presence.channel_name)
}

fn node(id_name: &str, id_number: u64, around: Vec<UiAncestorInfo>) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some(id_name.to_owned()),
      id_number:          Some(id_number),
      automation_id:      None,
      label:              None,
      child_count:        4,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          around,
   }
}

/// The channel an element gets behind a speaker.
fn drawn(h: &mut TestHarnessV2<UserVoiceShow>, node: &UiNodeSnapshot) -> Option<String> {
   let UiOp::PushElement(UiElement::Row(row)) = h.dispatch_ui(node).pop()? else {
      panic!("no row");
   };
   let [
      ..,
      UiLeafElement::Icon(speaker),
      UiLeafElement::Text(channel),
   ] = &row.children[..]
   else {
      panic!("{row:?}");
   };
   assert_eq!(speaker.icon_name, "VoiceNormal");
   Some(channel.text.clone())
}

fn in_member_list(h: &mut TestHarnessV2<UserVoiceShow>, user: u64) -> Option<String> {
   drawn(h, &node("member", user, Vec::new()))
}

fn on_profile(h: &mut TestHarnessV2<UserVoiceShow>, user: u64) -> Option<String> {
   let profile = UiAncestorInfo {
      id_name:       Some("profile-loading".to_owned()),
      id_number:     Some(user),
      automation_id: None,
      label:         None,
   };
   drawn(h, &node("el", 7, vec![profile]))
}

/// What the name of the author of `message` says in chat.
fn in_chat(h: &mut TestHarnessV2<UserVoiceShow>, message: &str, name: &str) -> String {
   let snap = UiTextSnapshot {
      matched_scope_idx: 0,
      text:              name.to_owned(),
      context:           TextContext::MessageAuthor,
      has_plain_color:   false,
      id_path:           vec!["msg".to_owned(), format!("message-author-{message}")],
      ancestor_divs:     14,
      runs:              Vec::new(),
   };
   match &h.dispatch_ui_text(&snap)[..] {
      [] => name.to_owned(),
      [UiTextOp::SetText(text)] => text.clone(),
      other => panic!("{other:?}"),
   }
}

#[test]
fn manifest_matches_native_spec_and_dependencies() {
   let v2 = UserVoiceShow::manifest_v2();
   assert_eq!(v2.needs_v2, vec![GrantV2::UiTapLayout, GrantV2::UiTapText]);
   assert!(v2.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(v2.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(v2.hooks.contains(ImplementedHooks::UI_TEXT));
   assert!(v2.gateway_events.contains(&"PASSIVE_UPDATE_V2".to_owned()));
   let manifest = v2.base;
   assert_eq!(manifest.id, "userVoiceShow");
   assert_eq!(manifest.name, "UserVoiceShow");
   assert!(!manifest.default_enabled);
   assert_eq!(manifest.tags, vec!["Voice", "Appearance", "Friends"]);
   assert!(manifest.dependencies.is_empty());
   assert_eq!(manifest.needs, vec![Grant::Gateway, Grant::IncomingMessage]);
   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "showInUserProfileModal",
      "showInMemberList",
      "showInMessages",
   ]);
}

#[test]
fn the_channel_stands_in_the_member_list_on_the_profile_and_in_chat() {
   let mut h = TestHarnessV2::<UserVoiceShow>::new();
   h.enable().unwrap();
   h.dispatch_gateway(&gw_event(
      "READY",
      json!({ "guilds": [{ "id": "1",
         "channels": [{ "id": "7", "name": "Lobby" }, { "id": "8", "name": "Gaming" }],
         "voice_states": [{ "user_id": "101", "channel_id": "7" }]
      }] }),
   ));
   // The second one is by somebody who is not in voice.
   for (id, author) in [("1", "101"), ("2", "102")] {
      let message = json!({ "id": id, "author": { "id": author, "global_name": "Alice" } });
      // Changing the name there would change it all over Discord, for good.
      assert_eq!(h.dispatch_incoming(&message.to_string()), Verdict::Pass);
   }
   assert_eq!(in_member_list(&mut h, 101).as_deref(), Some("Lobby"));
   assert_eq!(on_profile(&mut h, 101).as_deref(), Some("Lobby"));
   assert_eq!(in_chat(&mut h, "1", "Alice"), "Alice (🔊 Lobby)");
   assert_eq!(in_member_list(&mut h, 102), None);
   assert_eq!(on_profile(&mut h, 102), None);
   assert_eq!(in_chat(&mut h, "2", "Bob"), "Bob");

   let mut refreshes = h.host().v1.refresh_requests;
   let mut tell = |h: &mut TestHarnessV2<UserVoiceShow>, name: &str, payload: Value, new: usize| {
      h.dispatch_gateway(&gw_event(name, payload));
      refreshes += new;
      assert_eq!(h.host().v1.refresh_requests, refreshes, "{name}");
   };
   let moves = |channel: Value| json!({ "guild_id": "1", "user_id": "101", "channel_id": channel });
   // Somebody who mutes themselves changes nothing here.
   tell(&mut h, "VOICE_STATE_UPDATE", moves(json!("7")), 0);
   tell(&mut h, "VOICE_STATE_UPDATE", moves(json!("8")), 1);
   assert_eq!(in_chat(&mut h, "1", "Alice"), "Alice (🔊 Gaming)");
   let renamed = json!({ "id": "8", "name": "Board games on Friday" });
   tell(&mut h, "CHANNEL_UPDATE", renamed.clone(), 1);
   tell(&mut h, "CHANNEL_UPDATE", renamed, 0);
   assert_eq!(
      in_chat(&mut h, "1", "Alice"),
      "Alice (🔊 Board games on Friday)"
   );
   assert_eq!(in_member_list(&mut h, 101).as_deref(), Some("Board games…"));

   tell(&mut h, "VOICE_STATE_UPDATE", moves(Value::Null), 1);
   assert_eq!(in_member_list(&mut h, 101), None);
   assert_eq!(in_chat(&mut h, "1", "Alice"), "Alice");
}

#[test]
fn settings_choose_the_places_and_nothing_stays_when_it_is_off() {
   let mut h = TestHarnessV2::<UserVoiceShow>::new();
   h.enable().unwrap();
   assert_eq!(h.host().ui_targets.len(), 2);
   // The line around the name on a profile, and not the name alone.
   assert_eq!(
      h.host().ui_targets[1],
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Id("profile-open-name".to_owned()),
         depth: 2,
      })
   );
   assert_eq!(h.host().ui_text_scopes.len(), 1);
   h.set_setting("showInUserProfileModal", SettingValue::Bool(false));
   assert_eq!(h.host().ui_targets, [UiTarget::Leaf(UiLeafTarget::Id(
      "member".to_owned()
   ))]);
   h.set_setting("showInMemberList", SettingValue::Bool(false));
   h.set_setting("showInMessages", SettingValue::Bool(false));
   assert!(h.host().ui_targets.is_empty() && h.host().ui_text_scopes.is_empty());

   h.set_setting("showInMemberList", SettingValue::Bool(true));
   h.set_setting("showInMessages", SettingValue::Bool(true));
   h.dispatch_gateway(&gw_event(
      "VOICE_STATE_UPDATE",
      json!({ "user_id": "101", "channel_id": "7" }),
   ));
   assert!(in_member_list(&mut h, 101).is_some());
   h.disable();
   assert!(h.host().ui_targets.is_empty() && h.host().ui_text_scopes.is_empty());
   assert_eq!(in_member_list(&mut h, 101), None);
}

#[test]
fn reads_the_channels_of_a_partial_ready() {
   let mut h = TestHarnessV2::<UserVoiceShow>::new();
   h.enable().unwrap();
   h.dispatch_gateway(&gw_event(
      "READY",
      json!({ "guilds": [{ "id": "1", "data_mode": "partial",
         "partial_updates": { "channels": [{ "id": "771", "name": "Partial Voice" }] }
      }] }),
   ));
   h.dispatch_gateway(&gw_event(
      "VOICE_STATE_UPDATE",
      json!({ "user_id": "99", "channel_id": "771", "guild_id": "1" }),
   ));
   assert_eq!(channel_of(&h, "99"), Some("Partial Voice"));
}

#[test]
fn remembers_no_more_people_than_the_cap() {
   let mut h = TestHarnessV2::<UserVoiceShow>::new();
   h.enable().unwrap();
   // Unrelated malformed event is ignored before parsing JSON.
   h.dispatch_gateway(&GatewayEvent {
      name:            "PRESENCE_UPDATE".to_owned(),
      payload_json:    "{not-json".to_owned(),
      current_user_id: None,
   });
   for user in 0..=MAX_VOICE_STATE_ENTRIES {
      h.dispatch_gateway(&gw_event(
         "VOICE_STATE_UPDATE",
         json!({ "user_id": user, "channel_id": "7" }),
      ));
   }
   assert_eq!(in_voice(&h).len(), MAX_VOICE_STATE_ENTRIES);
   assert_eq!(channel_of(&h, "0"), None, "came first");
   assert_eq!(channel_of(&h, "1"), Some("Voice"));
}

#[test]
fn people_in_voice_at_sign_in_come_with_ready_supplemental() {
   let mut h = TestHarnessV2::<UserVoiceShow>::new();
   h.enable().unwrap();
   h.dispatch_gateway(&gw_event(
      "READY",
      json!({ "guilds": [{ "id": "1", "channels": [
          { "id": "771", "name": "Lobby" },
          { "id": "772", "name": "___hidden___" }
      ] }] }),
   ));
   assert!(in_voice(&h).is_empty());
   h.dispatch_gateway(&gw_event(
      "READY_SUPPLEMENTAL",
      json!({
          "guilds": [{ "id": "1", "voice_states": [
              { "user_id": "99", "channel_id": "771" },
              { "user_id": "98", "channel_id": "772" }
          ] }],
          "merged_presences": { "friends": [], "guilds": [[]] }
      }),
   ));
   assert_eq!(channel_of(&h, "99"), Some("Lobby"));
   assert_eq!(channel_of(&h, "98"), Some("No Access"));
}

fn told_to(account: &str, name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      current_user_id: Some(account.to_owned()),
      ..gw_event(name, payload)
   }
}

fn in_voice(harness: &TestHarnessV2<UserVoiceShow>) -> Vec<&str> {
   harness
      .plugin()
      .presence
      .keys()
      .map(String::as_str)
      .collect()
}

#[test]
fn people_who_left_are_not_in_voice_any_more() {
   let mut harness = TestHarnessV2::<UserVoiceShow>::new();
   harness.enable().expect("enable");
   let states = |users: &[&str]| -> Value {
      let state = |user: &&str| json!({ "user_id": user, "channel_id": "771" });
      users.iter().map(state).collect()
   };
   let ready = json!({ "guilds": [{ "id": "1" }, { "id": "2" }] });
   harness.dispatch_gateway(&told_to("42", "READY", ready.clone()));
   harness.dispatch_gateway(&told_to(
      "42",
      "READY_SUPPLEMENTAL",
      json!({ "guilds": [
         { "id": "1", "voice_states": states(&["10", "11", "12", "13"]) },
         { "id": "2", "voice_states": states(&["20", "21"]) }
      ] }),
   ));
   harness.dispatch_gateway(&told_to(
      "43",
      "READY_SUPPLEMENTAL",
      json!({ "guilds": [{ "id": "3", "voice_states": states(&["30"]) }] }),
   ));
   assert_eq!(in_voice(&harness), [
      "10", "11", "12", "13", "20", "21", "30"
   ]);

   // Servers that are not open report several people at once.
   harness.dispatch_gateway(&told_to(
      "42",
      "VOICE_STATE_UPDATE_BATCH",
      json!({ "voice_states": [
         { "guild_id": "1", "user_id": "10", "channel_id": null },
         { "guild_id": "2", "user_id": "22", "channel_id": "771" }
      ] }),
   ));
   harness.dispatch_gateway(&told_to(
      "42",
      "PASSIVE_UPDATE_V2",
      json!({ "guild_id": "1", "updated_voice_states": states(&["14"]),
         "removed_voice_states": ["11"], "updated_channels": [], "updated_members": [] }),
   ));
   assert_eq!(in_voice(&harness), [
      "12", "13", "14", "20", "21", "22", "30"
   ]);

   // Whoever went over to another server is still in voice there.
   harness.dispatch_gateway(&told_to(
      "42",
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": "2", "user_id": "12", "channel_id": "772" }),
   ));
   harness.dispatch_gateway(&told_to(
      "42",
      "PASSIVE_UPDATE_V2",
      json!({ "guild_id": "1", "removed_voice_states": ["12", "13"] }),
   ));
   assert_eq!(in_voice(&harness), ["12", "14", "20", "21", "22", "30"]);

   // The other account is in this server, too, and stays there.
   harness.dispatch_gateway(&told_to(
      "43",
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": "2", "user_id": "23", "channel_id": "771" }),
   ));
   harness.dispatch_gateway(&told_to("42", "GUILD_DELETE", json!({ "id": "2" })));
   assert_eq!(in_voice(&harness), ["14", "23", "30"]);

   // One account connects anew, meanwhile everybody left.
   harness.dispatch_gateway(&told_to("42", "READY", ready));
   assert_eq!(in_voice(&harness), ["23", "30"]);
}

#[test]
fn many_text_channels_do_not_push_out_the_names_of_voice_channels() {
   let mut harness = TestHarnessV2::<UserVoiceShow>::new();
   harness.enable().expect("enable");
   let guilds: Vec<Value> = (0..200)
      .map(|guild| {
         let channel = |n: u64| {
            let (kind, name) = if n < 10 { (2, "voice") } else { (0, "text") };
            json!({ "id": guild * 100 + n, "type": kind, "name": format!("{name} {n}") })
         };
         json!({ "id": guild, "channels": (0..50).map(channel).collect::<Value>() })
      })
      .collect();
   harness.dispatch_gateway(&gw_event("READY", json!({ "guilds": guilds })));
   harness.dispatch_gateway(&gw_event(
      "READY_SUPPLEMENTAL",
      json!({ "guilds": [{ "id": "0", "voice_states": [{ "user_id": "99", "channel_id": "7" }] }] }),
   ));
   assert_eq!(channel_of(&harness, "99"), Some("voice 7"));
}
