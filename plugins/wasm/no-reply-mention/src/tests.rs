//! Unit tests for `NoReplyMention` (`noReplyMention`).

use phencord_sdk::{
   Grant,
   GrantV2,
   SettingKind,
   SettingValue,
   TextContext,
   Verdict,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};
use serde_json::{
   Value,
   json,
};

use super::*;

#[test]
fn manifest_matches_native_spec_and_settings() {
   let manifest = NoReplyMention::manifest_v2().base;
   assert_eq!(manifest.id, "noReplyMention");
   assert_eq!(manifest.name, "NoReplyMention");
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Chat", "Notifications"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert_eq!(manifest.needs, vec![
      Grant::OutgoingMessage,
      Grant::IncomingMessage
   ]);
   assert_eq!(NoReplyMention::manifest_v2().needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::UiTapText
   ]);
   // No made-up person or role to begin with.
   assert_eq!(NoReplyMentionSettings::default().user_list.len(), 0);
   for def in &manifest.settings[..2] {
      let SettingKind::String(spec) = &def.kind else {
         panic!("{def:?}");
      };
      assert_eq!(spec.default_val, "");
   }
   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec!["userList", "roleList", "shouldPingListed"]);
   assert!(
      manifest
         .settings
         .iter()
         .all(|s| s.key != "inverseShiftReply")
   );
}

#[test]
fn no_reply_mention_keeps_text_mentions_and_uses_the_lists() {
   let all = json!(["users", "roles", "everyone"]);
   let off = json!({ "parse": ["users", "roles", "everyone"], "replied_user": false });
   let reply_on = |mid: &str| {
      json!({
          "content": "hi <@77>",
          "message_reference": { "channel_id": "1", "guild_id": "9", "message_id": mid }
      })
      .to_string()
   };

   let mut harness = TestHarnessV2::<NoReplyMention>::new();
   harness.enable().expect("enable");

   let from_42 = json!({
       "id": "8800000000000000002",
       "channel_id": "1",
       "guild_id": "9",
       "author": { "id": "42" },
       "member": { "roles": ["500", null] },
       "mentions": [{ "id": "77", "member": { "roles": ["600"] } }]
   })
   .to_string();
   let from_88 = json!({
       "id": "8800000000000000003",
       "channel_id": "1",
       "author": { "id": "88" }
   })
   .to_string();
   assert_eq!(harness.dispatch_incoming(&from_42), Verdict::Pass);
   assert_eq!(harness.dispatch_incoming(&from_88), Verdict::Pass);

   let normal = json!({ "content": "hi" }).to_string();
   assert_eq!(harness.dispatch_outgoing(&normal), Verdict::Pass);

   // Default: author is not pinged, text mentions stay enabled.
   let Verdict::Modified(reply_out) = harness.dispatch_outgoing(&reply_on("8800000000000000002"))
   else {
      panic!("expected modified reply");
   };
   let reply_val: Value = serde_json::from_str(&reply_out).unwrap();
   assert_eq!(reply_val["allowed_mentions"], off);
   assert_eq!(reply_val["allowed_mentions"]["parse"], all);

   let mut reply_off = serde_json::from_str::<Value>(&reply_on("8800000000000000002")).unwrap();
   reply_off["allowed_mentions"] = off.clone();
   assert_eq!(
      harness.dispatch_outgoing(&reply_off.to_string()),
      Verdict::Pass
   );

   // "Only the two lists": listed author or author role keeps Discord's ping.
   for (key, list) in [("userList", "42, 1234"), ("roleList", "500")] {
      let mut host = MockHostV2::for_plugin::<NoReplyMention>();
      host.v1.set_string(key, list);
      host.v1.set_string("shouldPingListed", "true");
      let mut h = TestHarnessV2::<NoReplyMention>::with_host(host);
      h.enable().expect("enable");
      assert_eq!(h.dispatch_incoming(&from_42), Verdict::Pass);
      assert_eq!(h.dispatch_incoming(&from_88), Verdict::Pass);
      assert_eq!(
         h.dispatch_outgoing(&reply_on("8800000000000000002")),
         Verdict::Pass,
         "{key}"
      );
      let Verdict::Modified(other_out) = h.dispatch_outgoing(&reply_on("8800000000000000003"))
      else {
         panic!("expected modified reply for {key}");
      };
      assert_eq!(
         serde_json::from_str::<Value>(&other_out).unwrap()["allowed_mentions"],
         off,
         "{key}"
      );
   }

   // Role of someone mentioned in the message is not the author's role.
   let mut host_role = MockHostV2::for_plugin::<NoReplyMention>();
   host_role.v1.set_string("roleList", "600");
   let mut h_role = TestHarnessV2::<NoReplyMention>::with_host(host_role);
   h_role.enable().expect("enable");
   assert_eq!(h_role.dispatch_incoming(&from_42), Verdict::Pass);
   assert!(matches!(
      h_role.dispatch_outgoing(&reply_on("8800000000000000002")),
      Verdict::Modified(_)
   ));

   // "Everyone except the two lists": listed author is silenced, everybody else
   // is pinged.
   let mut host_exempt = MockHostV2::for_plugin::<NoReplyMention>();
   host_exempt.v1.set_string("userList", "42");
   host_exempt.v1.set_string("shouldPingListed", "false");
   let mut h_exempt = TestHarnessV2::<NoReplyMention>::with_host(host_exempt);
   h_exempt.enable().expect("enable");
   assert_eq!(h_exempt.dispatch_incoming(&from_42), Verdict::Pass);
   assert_eq!(h_exempt.dispatch_incoming(&from_88), Verdict::Pass);

   let Verdict::Modified(to_42) = h_exempt.dispatch_outgoing(&reply_on("8800000000000000002"))
   else {
      panic!("expected muted ping for listed user");
   };
   assert_eq!(
      serde_json::from_str::<Value>(&to_42).unwrap()["allowed_mentions"],
      off
   );
   for mid in ["8800000000000000003", "8800000000000000009"] {
      assert_eq!(h_exempt.dispatch_outgoing(&reply_on(mid)), Verdict::Pass);
   }

   // Existing reply-bar OFF stays OFF even with legacy `inverseShiftReply` set.
   let mut off_listed = serde_json::from_str::<Value>(&reply_on("8800000000000000003")).unwrap();
   off_listed["allowed_mentions"] = off.clone();
   assert_eq!(
      h_exempt.dispatch_outgoing(&off_listed.to_string()),
      Verdict::Pass
   );
   h_exempt.set_setting("inverseShiftReply", SettingValue::Bool(true));
   let mut shift_reply = serde_json::from_str::<Value>(&reply_on("8800000000000000002")).unwrap();
   shift_reply["allowed_mentions"] = off;
   assert_eq!(
      h_exempt.dispatch_outgoing(&shift_reply.to_string()),
      Verdict::Pass
   );

   // Turning the plugin off forgets seen messages.
   h_exempt.disable();
   assert_eq!(
      h_exempt.dispatch_outgoing(&reply_on("8800000000000000002")),
      Verdict::Pass
   );
}

#[test]
fn role_cache_bounds_100_role_spam_and_live_setting_changes_apply() {
   use crate::state::{
      MAX_ROLE_CACHE_BYTES,
      MAX_ROLE_TARGETS,
      MAX_ROLES_PER_MEMBER,
   };

   let mut harness = TestHarnessV2::<NoReplyMention>::new();
   harness.enable().expect("enable");

   // 5000 distinct members each carrying 120 roles, plus one oversized 400-role
   // member.
   let roles_120: Vec<String> = (1000..1120).map(|r| r.to_string()).collect();
   for i in 0..5000usize {
      let msg = json!({
          "id": format!("{}", 900_000 + i),
          "channel_id": "1",
          "guild_id": "777",
          "author": { "id": format!("{}", 10_000 + i) },
          "member": { "roles": roles_120 }
      })
      .to_string();
      assert_eq!(harness.dispatch_incoming(&msg), Verdict::Pass);
   }
   let roles_400: Vec<String> = (2000..2400).map(|r| r.to_string()).collect();
   let big_msg = json!({
       "id": "999999",
       "channel_id": "1",
       "guild_id": "777",
       "author": { "id": "55555" },
       "member": { "roles": roles_400 }
   })
   .to_string();
   assert_eq!(harness.dispatch_incoming(&big_msg), Verdict::Pass);

   let (count, bytes) = harness.plugin().targets.role_stats();
   assert!(
      count <= MAX_ROLE_TARGETS,
      "role entries exceeded cap: {count}"
   );
   assert!(
      bytes <= MAX_ROLE_CACHE_BYTES,
      "role bytes exceeded 2 MiB cap: {bytes}"
   );
   let (_author, big_roles) = harness.plugin().targets.lookup("999999", Some("777"));
   assert_eq!(big_roles.len(), MAX_ROLES_PER_MEMBER);

   // Live setting changes via `set_setting` take effect immediately without
   // re-enabling.
   let reply_big = json!({
       "content": "ping?",
       "message_reference": { "channel_id": "1", "guild_id": "777", "message_id": "999999" }
   })
   .to_string();
   assert!(matches!(
      harness.dispatch_outgoing(&reply_big),
      Verdict::Modified(_)
   ));
   harness.set_setting("userList", SettingValue::String("55555".to_owned()));
   assert_eq!(harness.dispatch_outgoing(&reply_big), Verdict::Pass);
   harness.set_setting("shouldPingListed", SettingValue::String("false".to_owned()));
   assert!(matches!(
      harness.dispatch_outgoing(&reply_big),
      Verdict::Modified(_)
   ));
   harness.disable();
}

const TO_MIA: &str = "8800000000000000002";

fn seen_mia(h: &mut TestHarnessV2<NoReplyMention>) {
   let msg = json!({
      "id": TO_MIA,
      "channel_id": "1",
      "guild_id": "9",
      "author": { "id": "42", "username": "mia.k", "global_name": "Mia" },
      "member": { "roles": ["500"], "nick": null }
   });
   assert_eq!(h.dispatch_incoming(&msg.to_string()), Verdict::Pass);
}

fn node(label: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some("el".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              Some(label.to_owned()),
      child_count:        3,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

fn read(h: &mut TestHarnessV2<NoReplyMention>, scope: u16, text: &str) -> Vec<UiTextOp> {
   h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: scope,
      text:              text.to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   false,
      id_path:           vec!["composer-area".to_owned(), "x::Toolbar".to_owned()],
      ancestor_divs:     9,
      runs:              Vec::new(),
   })
}

/// Lays the message box out with the line above it. Returns what the switch
/// says instead of `label`.
fn lay_out(h: &mut TestHarnessV2<NoReplyMention>, label: &str) -> Option<String> {
   for text in ["Replying to Mia", "Replying to ", "Mia"] {
      assert!(read(h, 0, text).is_empty());
   }
   let ops = h.dispatch_ui(&node(label));
   let [
      UiOp::RemoveChild(2),
      UiOp::RemoveChild(1),
      UiOp::PushElement(UiElement::Row(row)),
   ] = ops.as_slice()
   else {
      assert!(ops.is_empty(), "{ops:?}");
      return None;
   };
   match &row.children[1] {
      UiLeafElement::Text(text) => Some(text.text.clone()),
      other => panic!("{other:?}"),
   }
}

fn reply(mentions: Option<Value>) -> String {
   let mut msg = json!({
      "content": "hi",
      "message_reference": { "channel_id": "1", "guild_id": "9", "message_id": TO_MIA }
   });
   if let Some(mentions) = mentions {
      msg["allowed_mentions"] = mentions;
   }
   msg.to_string()
}

#[test]
fn the_switch_says_off_until_somebody_clicks_it() {
   let off = json!({ "parse": ["users", "roles", "everyone"], "replied_user": false });
   let mut h = TestHarnessV2::<NoReplyMention>::new();
   h.enable().expect("enable");
   seen_mia(&mut h);

   assert_eq!(lay_out(&mut h, "Mention ON").as_deref(), Some("OFF"));
   assert_eq!(read(&mut h, 1, HINTS[0]), [UiTextOp::SetText(
      HINTS[1].to_owned()
   )]);
   let Verdict::Modified(sent) = h.dispatch_outgoing(&reply(None)) else {
      panic!("a ping");
   };
   let sent: Value = serde_json::from_str(&sent).unwrap();
   assert_eq!(sent["allowed_mentions"], off);

   // With the mouse over it it has a part more and is laid out alone.
   lay_out(&mut h, "Mention ON");
   let mut hovered = node("Mention ON");
   hovered.child_count = 4;
   assert_eq!(h.dispatch_ui(&hovered)[..2], [
      UiOp::RemoveChild(3),
      UiOp::RemoveChild(2)
   ]);

   // A click turns it off for Discord and on for the person.
   assert_eq!(lay_out(&mut h, "Mention OFF").as_deref(), Some("ON"));
   assert_eq!(read(&mut h, 1, HINTS[1]), [UiTextOp::SetText(
      HINTS[0].to_owned()
   )]);
   let Verdict::Modified(sent) = h.dispatch_outgoing(&reply(Some(off.clone()))) else {
      panic!("no ping");
   };
   let sent: Value = serde_json::from_str(&sent).unwrap();
   assert!(sent.get("allowed_mentions").is_none());

   // A reply without the line above the box comes from another plugin.
   for _ in 0..2 {
      assert_eq!(
         h.dispatch_outgoing(&reply(Some(off.clone()))),
         Verdict::Pass
      );
   }
   lay_out(&mut h, "Mention OFF");
   read(&mut h, 0, "Somebody else");
   assert_eq!(
      h.dispatch_outgoing(&reply(Some(off.clone()))),
      Verdict::Pass
   );
   assert!(read(&mut h, 1, HINTS[0]).is_empty());

   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(h.host().ui_text_scopes.is_empty());
}

#[test]
fn the_switch_stays_for_people_who_get_a_ping() {
   for key in ["userList", "roleList"] {
      let mut host = MockHostV2::for_plugin::<NoReplyMention>();
      host
         .v1
         .set_string(key, if key == "userList" { "42" } else { "500" });
      let mut h = TestHarnessV2::<NoReplyMention>::with_host(host);
      h.enable().expect("enable");
      seen_mia(&mut h);
      assert_eq!(lay_out(&mut h, "Mention ON"), None, "{key}");
      assert_eq!(h.dispatch_outgoing(&reply(None)), Verdict::Pass);
      // Turned off by hand it stays off.
      assert_eq!(lay_out(&mut h, "Mention OFF"), None, "{key}");
      let off = json!({ "parse": [], "replied_user": false });
      assert_eq!(h.dispatch_outgoing(&reply(Some(off))), Verdict::Pass);
   }
}

/// Discord writes the name a person has on the server above the message box.
#[test]
fn a_person_is_known_by_the_name_on_the_server() {
   let mut host = MockHostV2::for_plugin::<NoReplyMention>();
   host.v1.set_string("userList", "42");
   let mut h = TestHarnessV2::<NoReplyMention>::with_host(host);
   h.enable().expect("enable");
   let msg = json!({
      "id": TO_MIA,
      "channel_id": "1",
      "guild_id": "9",
      "author": { "id": "42", "username": "mia.k", "global_name": "Mia" },
      "member": { "roles": [], "nick": "Night Owl" }
   });
   h.dispatch_incoming(&msg.to_string());
   read(&mut h, 0, "Night Owl");
   let switch = h.dispatch_ui(&node("Mention ON"));
   assert!(switch.is_empty(), "Mia gets a ping, {switch:?}");
}

#[test]
fn switching_from_silenced_to_whitelisted_reply_resets_tooltip_hint() {
   let mut host = MockHostV2::for_plugin::<NoReplyMention>();
   host.v1.set_string("userList", "42");
   let mut h = TestHarnessV2::<NoReplyMention>::with_host(host);
   h.enable().expect("enable");
   seen_mia(&mut h);
   let bob = json!({
      "id": "8800000000000000003",
      "channel_id": "1",
      "guild_id": "9",
      "author": { "id": "88", "username": "bob", "global_name": "Bob" },
      "member": { "roles": [] }
   });
   assert_eq!(h.dispatch_incoming(&bob.to_string()), Verdict::Pass);

   // Replying to Bob flips the switch and inverts its tooltip.
   assert!(read(&mut h, 0, "Bob").is_empty());
   assert!(!h.dispatch_ui(&node("Mention ON")).is_empty());
   assert_eq!(read(&mut h, 1, HINTS[0]), [UiTextOp::SetText(
      HINTS[1].to_owned()
   )]);

   // Switching to whitelisted Mia leaves the switch unflipped and keeps the
   // original tooltip untouched.
   assert_eq!(lay_out(&mut h, "Mention ON"), None);
   assert!(read(&mut h, 1, HINTS[0]).is_empty());
}

#[test]
fn same_display_name_in_another_server_does_not_invert_the_switch() {
   let off = json!({ "parse": ["users", "roles", "everyone"], "replied_user": false });

   // Two different users named "Mia" in guilds 9 and 10, only user 42 is
   // whitelisted.
   let mut host = MockHostV2::for_plugin::<NoReplyMention>();
   host.v1.set_string("userList", "42");
   let mut h = TestHarnessV2::<NoReplyMention>::with_host(host);
   h.enable().expect("enable");
   seen_mia(&mut h);
   let other_mia_id = "8800000000000000010";
   let other_mia = json!({
      "id": other_mia_id,
      "channel_id": "2",
      "guild_id": "10",
      "author": { "id": "99", "username": "mia.other", "global_name": "Mia" },
      "member": { "roles": [] }
   });
   assert_eq!(h.dispatch_incoming(&other_mia.to_string()), Verdict::Pass);

   // In guild 9, Mia is user 42 (whitelisted): switch stays unflipped.
   h.host_mut().v1.active_guild_id = Some("9".to_owned());
   assert_eq!(lay_out(&mut h, "Mention ON"), None);

   // In guild 10, Mia is user 99 (silenced): switch flips to OFF, and clicking
   // it to ON pings even if guild 9's Mia posts again before sending.
   h.host_mut().v1.active_guild_id = Some("10".to_owned());
   assert_eq!(lay_out(&mut h, "Mention OFF").as_deref(), Some("ON"));
   seen_mia(&mut h);
   let reply_10 = json!({
      "content": "hi",
      "message_reference": { "channel_id": "2", "guild_id": "10", "message_id": other_mia_id },
      "allowed_mentions": off
   })
   .to_string();
   let Verdict::Modified(sent) = h.dispatch_outgoing(&reply_10) else {
      panic!("expected manual @ ON click in guild 10 to restore ping");
   };
   let sent: Value = serde_json::from_str(&sent).unwrap();
   assert!(sent.get("allowed_mentions").is_none());

   // Same user in two servers with a listed role only in guild 9.
   let mut role_host = MockHostV2::for_plugin::<NoReplyMention>();
   role_host.v1.set_string("roleList", "500");
   let mut rh = TestHarnessV2::<NoReplyMention>::with_host(role_host);
   rh.enable().expect("enable");
   seen_mia(&mut rh);
   let mia_guild_10 = json!({
      "id": "8800000000000000011",
      "channel_id": "2",
      "guild_id": "10",
      "author": { "id": "42", "username": "mia.k", "global_name": "Mia" },
      "member": { "roles": [] }
   });
   assert_eq!(
      rh.dispatch_incoming(&mia_guild_10.to_string()),
      Verdict::Pass
   );

   rh.host_mut().v1.active_guild_id = Some("9".to_owned());
   assert_eq!(lay_out(&mut rh, "Mention ON"), None);
   rh.host_mut().v1.active_guild_id = Some("10".to_owned());
   assert_eq!(lay_out(&mut rh, "Mention ON").as_deref(), Some("OFF"));
}

#[test]
fn flips_switch_via_reply_bar_ids_without_screen_reader_labels() {
   use phencord_sdk::UiAncestorInfo;

   let off = json!({ "parse": ["users", "roles", "everyone"], "replied_user": false });
   let mut h = TestHarnessV2::<NoReplyMention>::new();
   h.enable().expect("enable");
   seen_mia(&mut h);

   let read_path = |h: &mut TestHarnessV2<NoReplyMention>, path: &[&str], text: &str| {
      h.dispatch_ui_text(&UiTextSnapshot {
         matched_scope_idx: 0,
         text:              text.to_owned(),
         context:           TextContext::Unknown,
         has_plain_color:   false,
         id_path:           path.iter().map(|&s| s.to_owned()).collect(),
         ancestor_divs:     6,
         runs:              Vec::new(),
      })
   };
   let icon_node = |labeled_parent: bool| {
      UiNodeSnapshot {
         node_handle:        0,
         matched_target_idx: TARGET_MENTION_ICON,
         id_name:            Some(REPLY_MENTION_ICON.to_owned()),
         id_number:          None,
         automation_id:      None,
         label:              None,
         child_count:        1,
         background_rgba:    None,
         view_id:            None,
         nearest_id:         None,
         ancestors:          if labeled_parent {
            vec![UiAncestorInfo {
               id_name:       Some("el".to_owned()),
               id_number:     None,
               automation_id: None,
               label:         Some("Mention ON".to_owned()),
            }]
         } else {
            vec![UiAncestorInfo {
               id_name:       Some(REPLY_MENTION_WRAP.to_owned()),
               id_number:     None,
               automation_id: Some("reply-bar:mention".to_owned()),
               label:         None,
            }]
         },
      }
   };
   let icon_color = |ops: &[UiOp]| {
      match ops {
         [UiOp::RemoveChild(0), UiOp::PushElement(UiElement::Row(row))] => {
            match &row.children[0] {
               UiLeafElement::Icon(ic) => ic.color.clone(),
               other => panic!("{other:?}"),
            }
         },
         other => panic!("expected icon replacement, got {other:?}"),
      }
   };

   // Reply bar without `Toolbar` or `"Mention ON"` label identifies Mia via
   // `reply-name`, flips `"ON"` -> `"OFF"` (muted), and swaps the `@` icon to
   // muted.
   assert!(
      read_path(
         &mut h,
         &["composer-area", "reply-bar", "reply-label", "reply-name"],
         "Mia"
      )
      .is_empty()
   );
   assert_eq!(
      icon_color(&h.dispatch_ui(&icon_node(false))),
      Some(UiColor::SemanticToken("muted".to_owned()))
   );
   assert_eq!(
      read_path(
         &mut h,
         &["composer-area", "reply-bar", "reply-mention-wrap"],
         "ON"
      ),
      vec![
         UiTextOp::SetText("OFF".to_owned()),
         UiTextOp::SetColor(UiColor::SemanticToken("muted".to_owned())),
      ]
   );
   assert_eq!(read(&mut h, 1, HINTS[0]), vec![UiTextOp::SetText(
      HINTS[1].to_owned()
   )]);

   // Clicking toggles Discord to `"OFF"`, which plugin flips to `"ON"` (link),
   // triggers a refresh, recolors `@` to link, and restores the ping on send.
   let refreshes_before = h.host().v1.refresh_requests;
   assert_eq!(
      read_path(
         &mut h,
         &["composer-area", "reply-bar", "reply-mention-wrap"],
         "OFF"
      ),
      vec![
         UiTextOp::SetText("ON".to_owned()),
         UiTextOp::SetColor(UiColor::SemanticToken("link".to_owned())),
      ]
   );
   assert!(h.host().v1.refresh_requests > refreshes_before);
   assert_eq!(
      icon_color(&h.dispatch_ui(&icon_node(false))),
      Some(UiColor::SemanticToken("link".to_owned()))
   );
   let Verdict::Modified(sent) = h.dispatch_outgoing(&reply(Some(off.clone()))) else {
      panic!("expected manual @ ON click to restore ping");
   };
   let sent: Value = serde_json::from_str(&sent).unwrap();
   assert!(sent.get("allowed_mentions").is_none());

   // Screen-reader parent already labeled `"Mention ON"` skips the icon
   // fallback.
   assert!(h.dispatch_ui(&icon_node(true)).is_empty());

   // Whitelisted user stays untouched without screen reader too, and every
   // reply-bar name container (`reply-name`, `reply-bar-name`,
   // `reply-bar-styled-name`) independently identifies the author on a fresh
   // plugin instance for both whitelisting and manual @ ON ping restoration.
   for name_id in ["reply-name", "reply-bar-name", "reply-bar-styled-name"] {
      let mut h2 = TestHarnessV2::<NoReplyMention>::new();
      h2.set_setting("userList", SettingValue::String("42".to_owned()));
      h2.enable().unwrap();
      seen_mia(&mut h2);
      assert!(
         read_path(
            &mut h2,
            &["composer-area", "reply-bar", "reply-label", name_id],
            "Mia"
         )
         .is_empty()
      );
      assert!(h2.dispatch_ui(&icon_node(false)).is_empty());
      assert!(
         read_path(
            &mut h2,
            &["composer-area", "reply-bar", "reply-mention-wrap"],
            "ON"
         )
         .is_empty()
      );
      // Un-whitelisted role-colored author still restores the ping after click.
      h2.set_setting("userList", SettingValue::String(String::new()));
      assert!(
         read_path(
            &mut h2,
            &["composer-area", "reply-bar", "reply-label", name_id],
            "Mia"
         )
         .is_empty()
      );
      assert_eq!(
         read_path(
            &mut h2,
            &["composer-area", "reply-bar", "reply-mention-wrap"],
            "OFF"
         ),
         vec![
            UiTextOp::SetText("ON".to_owned()),
            UiTextOp::SetColor(UiColor::SemanticToken("link".to_owned())),
         ]
      );
      let Verdict::Modified(sent) = h2.dispatch_outgoing(&reply(Some(off.clone()))) else {
         panic!("expected manual @ ON click to restore ping for {name_id}");
      };
      let sent: Value = serde_json::from_str(&sent).unwrap();
      assert!(sent.get("allowed_mentions").is_none());
   }
}

#[test]
fn flips_two_child_switch_without_screen_reader_and_keeps_ping_after_unhover() {
   let off = json!({ "parse": ["users", "roles", "everyone"], "replied_user": false });
   let mut h = TestHarnessV2::<NoReplyMention>::new();
   h.enable().expect("enable");
   seen_mia(&mut h);
   for text in ["Replying to Mia", "Replying to ", "Mia"] {
      assert!(read(&mut h, 0, text).is_empty());
   }

   let switch_node = |label: &str, child_count: u32| {
      UiNodeSnapshot {
         child_count,
         ..node(label)
      }
   };

   // At rest without a screen reader, Discord puts only the `@` icon and the
   // `"ON"` / `"OFF"` text in `"Mention ON"` (`child_count == 2`).
   assert!(h.dispatch_ui(&switch_node("Mention ON", 1)).is_empty());
   let ops_rest = h.dispatch_ui(&switch_node("Mention ON", 2));
   assert!(matches!(ops_rest.as_slice(), [
      UiOp::RemoveChild(1),
      UiOp::RemoveChild(0),
      UiOp::PushElement(UiElement::Row(_)),
   ]));

   // User hovers (`child_count == 3`), clicks `@ OFF -> @ ON`, then moves the
   // cursor into the composer (`child_count` drops back to `2` on `"Mention
   // OFF"`): `self.turned` must stay true so sending restores the ping.
   assert!(!h.dispatch_ui(&switch_node("Mention OFF", 3)).is_empty());
   let ops_unhovered = h.dispatch_ui(&switch_node("Mention OFF", 2));
   assert!(matches!(ops_unhovered.as_slice(), [
      UiOp::RemoveChild(1),
      UiOp::RemoveChild(0),
      UiOp::PushElement(UiElement::Row(_)),
   ]));
   let reply_off = json!({
      "content": "ping after unhover",
      "message_reference": { "channel_id": "1", "guild_id": "9", "message_id": TO_MIA },
      "allowed_mentions": off
   })
   .to_string();
   let Verdict::Modified(sent) = h.dispatch_outgoing(&reply_off) else {
      panic!("expected clicked @ ON to restore ping after hover closes");
   };
   let sent: Value = serde_json::from_str(&sent).unwrap();
   assert!(sent.get("allowed_mentions").is_none());
}
