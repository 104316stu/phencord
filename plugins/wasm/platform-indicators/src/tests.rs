use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   SettingKind,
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

fn gw(name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   }
}

fn told_to(account: &str, name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      current_user_id: Some(account.to_owned()),
      ..gw(name, payload)
   }
}

#[test]
fn manifest_matches_native_spec() {
   let v2 = PlatformIndicators::manifest_v2();
   assert_eq!(v2.needs_v2, vec![GrantV2::UiTapLayout, GrantV2::UiTapText]);
   assert!(v2.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(v2.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(v2.hooks.contains(ImplementedHooks::UI_TEXT));
   let manifest = v2.base;
   assert_eq!(manifest.id, "platformIndicators");
   assert_eq!(manifest.name, "PlatformIndicators");
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Appearance"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert!(manifest.dependencies.is_empty());
   assert_eq!(manifest.needs, vec![Grant::Gateway, Grant::IncomingMessage]);
   assert_eq!(manifest.settings.len(), 4);
   for (idx, key, label) in [
      (0, "list", "List"),
      (1, "badges", "Badges"),
      (2, "messages", "Messages"),
      (3, "colorMobileIndicator", "Color Mobile Indicator"),
   ] {
      let s = &manifest.settings[idx];
      assert_eq!(s.key, key);
      assert_eq!(s.label, label);
      assert_eq!(s.kind, SettingKind::Bool(true));
      assert!(!s.requires_restart);
   }
}

fn node(id_name: &str, id_number: Option<u64>, around: Vec<UiAncestorInfo>) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle: 0,
      matched_target_idx: 0,
      id_name: Some(id_name.to_owned()),
      id_number,
      automation_id: None,
      label: None,
      child_count: 4,
      background_rgba: None,
      view_id: None,
      nearest_id: None,
      ancestors: around,
   }
}

/// The icons an element gets, with their colors.
fn icons(h: &mut TestHarnessV2<PlatformIndicators>, node: &UiNodeSnapshot) -> Vec<(String, u32)> {
   match h.dispatch_ui(node).pop() {
      None => Vec::new(),
      Some(UiOp::PushElement(UiElement::Row(row))) => {
         row.children
            .into_iter()
            .filter(|child| !matches!(child, UiLeafElement::Text(space) if space.text.is_empty()))
            .map(|child| {
               match child {
                  UiLeafElement::Icon(UiIconSpec {
                     icon_name,
                     color: Some(UiColor::Rgba(color)),
                     ..
                  }) => (icon_name, color),
                  other => panic!("{other:?}"),
               }
            })
            .collect()
      },
      other => panic!("{other:?}"),
   }
}

/// What the name of the author of `message` says in chat.
fn name_in_chat(h: &mut TestHarnessV2<PlatformIndicators>, message: &str, name: &str) -> String {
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

const GREEN: u32 = 0x23A5_5AFF;
const YELLOW: u32 = 0xF0B2_32FF;
const RED: u32 = 0xF23F_43FF;

/// Person 101 at the computer and on the phone, 102 in a browser. Each wrote
/// one message.
fn start() -> TestHarnessV2<PlatformIndicators> {
   let mut h = TestHarnessV2::<PlatformIndicators>::new();
   h.enable().unwrap();
   h.dispatch_gateway(&gw(
      "READY",
      json!({ "presences": [
         { "user": { "id": "101" }, "client_status": { "desktop": "online", "mobile": "dnd" } },
         { "user": { "id": 102 }, "client_status": { "web": "idle" } }
      ] }),
   ));
   for (id, author) in [("1", "101"), ("2", "102"), ("3", "103")] {
      let message = json!({ "id": id, "author": { "id": author, "global_name": "Somebody" } });
      // Changing the name there would change it all over Discord, for good.
      assert_eq!(h.dispatch_incoming(&message.to_string()), Verdict::Pass);
   }
   h
}

#[test]
fn icons_stand_in_the_member_list_in_the_colors_of_the_status() {
   let mut h = start();
   let member = |id| node("member", Some(id), Vec::new());
   let icon = |name: &str, color| (name.to_owned(), color);
   assert_eq!(icons(&mut h, &member(101)), [
      icon("Screen", GREEN),
      icon("MobilePhone", RED)
   ]);
   assert_eq!(icons(&mut h, &member(102)), [icon("Browser", YELLOW)]);
   assert!(icons(&mut h, &member(103)).is_empty());

   h.set_setting("colorMobileIndicator", SettingValue::Bool(false));
   assert_eq!(icons(&mut h, &member(101)), [
      icon("Screen", GREEN),
      icon("MobilePhone", GREEN)
   ]);
}

#[test]
fn icons_stand_by_the_name_on_a_profile() {
   let mut h = start();
   let around = |id_name: &str, id_number| {
      UiAncestorInfo {
         id_name: Some(id_name.to_owned()),
         id_number,
         automation_id: None,
         label: None,
      }
   };
   let line = |person| {
      node("el", Some(7), vec![
         around("el", Some(8)),
         around("profile-loading", Some(person)),
      ])
   };
   assert_eq!(icons(&mut h, &line(102)), [("Browser".to_owned(), YELLOW)]);
   assert!(icons(&mut h, &line(103)).is_empty());
   assert!(icons(&mut h, &node("el", Some(102), Vec::new())).is_empty());
}

#[test]
fn signs_stand_after_names_in_chat_and_follow_the_person() {
   let mut h = start();
   assert_eq!(name_in_chat(&mut h, "1", "Alice"), "Alice 💻📱");
   assert_eq!(name_in_chat(&mut h, "2", "Bob"), "Bob 🌐");
   assert_eq!(name_in_chat(&mut h, "3", "Eve"), "Eve");
   assert_eq!(name_in_chat(&mut h, "4", "Alice"), "Alice");

   let refreshes = h.host().v1.refresh_requests;
   let now = |status: Value| {
      let presence = json!({ "user": { "id": "101" }, "client_status": status });
      gw("PRESENCE_UPDATE", presence)
   };
   // The same with another game.
   h.dispatch_gateway(&now(json!({ "desktop": "online", "mobile": "dnd" })));
   assert_eq!(h.host().v1.refresh_requests, refreshes);
   h.dispatch_gateway(&now(json!({ "mobile": "online" })));
   assert_eq!(h.host().v1.refresh_requests, refreshes + 1);
   assert_eq!(name_in_chat(&mut h, "1", "Alice"), "Alice 📱");
   h.dispatch_gateway(&now(json!({ "desktop": "offline" })));
   assert_eq!(name_in_chat(&mut h, "1", "Alice"), "Alice");
}

#[test]
fn settings_choose_the_places_and_nothing_stays_when_it_is_off() {
   let mut h = start();
   let member = UiTarget::Leaf(UiLeafTarget::Id("member".to_owned()));
   // The line around the name on a profile, and not the name alone.
   assert_eq!(h.host().ui_targets, [
      member.clone(),
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Id("profile-open-name".to_owned()),
         depth: 2,
      })
   ]);
   assert_eq!(h.host().ui_text_scopes.len(), 1);
   h.set_setting("badges", SettingValue::Bool(false));
   assert_eq!(h.host().ui_targets, [member]);
   h.set_setting("list", SettingValue::Bool(false));
   h.set_setting("messages", SettingValue::Bool(false));
   assert!(h.host().ui_targets.is_empty() && h.host().ui_text_scopes.is_empty());

   for key in ["badges", "list", "messages"] {
      h.set_setting(key, SettingValue::Bool(true));
   }
   h.disable();
   assert!(h.host().ui_targets.is_empty() && h.host().ui_text_scopes.is_empty());
   assert_eq!(h.plugin().cached_presence_count(), 0);
   assert_eq!(name_in_chat(&mut h, "1", "Alice"), "Alice");
}

#[test]
fn servers_tell_who_is_online_in_them() {
   let mut h = TestHarnessV2::<PlatformIndicators>::new();
   h.enable().unwrap();
   h.dispatch_gateway(&gw(
      "READY",
      json!({ "relationships": [{ "id": "9", "type": 1 }] }),
   ));
   let presence =
      |id: &str, status: Value| json!({ "user": { "id": id }, "client_status": status });
   let phone = json!({ "mobile": "idle" });
   h.dispatch_gateway(&gw(
      "GUILD_CREATE",
      json!({ "id": "1", "presences": [presence("5", phone.clone()), presence("9", phone.clone())] }),
   ));
   assert!(h.plugin().platforms_for_user("5").is_some());
   assert_eq!(h.plugin().platforms_for_user("9"), None, "a friend");

   let listed = |id: &str, status: Value| json!({ "member": { "user": { "id": id }, "presence": presence(id, status) } });
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_LIST_UPDATE",
      json!({ "guild_id": "1", "ops": [
         { "op": "SYNC", "items": [
            { "group": { "id": "online" } }, listed("5", json!({})), listed("6", phone.clone())
         ] },
         { "op": "INSERT", "item": listed("7", phone) },
         { "op": "DELETE", "index": 3 }
      ] }),
   ));
   assert_eq!(h.plugin().platforms_for_user("5"), None, "gone by now");
   assert!(h.plugin().platforms_for_user("6").is_some());
   assert!(h.plugin().platforms_for_user("7").is_some());
}

#[test]
fn bounds_presence_cache_and_ignores_disabled_state() {
   let mut harness = TestHarnessV2::<PlatformIndicators>::new();
   harness.dispatch_gateway(&gw(
      "PRESENCE_UPDATE",
      json!({ "user": { "id": "1" }, "client_status": { "desktop": "online" } }),
   ));
   assert_eq!(harness.plugin().cached_presence_count(), 0);

   harness.enable().expect("enable");
   for idx in 0..(MAX_CACHE_ENTRIES + 32) {
      harness.dispatch_gateway(&gw(
         "PRESENCE_UPDATE",
         json!({ "user": { "id": idx.to_string() }, "client_status": { "desktop": "online" } }),
      ));
   }
   assert_eq!(harness.plugin().cached_presence_count(), MAX_CACHE_ENTRIES);
}

#[test]
fn ready_skips_offline_presences_and_clears_stale_entries_on_reconnect() {
   let mut harness = TestHarnessV2::<PlatformIndicators>::new();
   harness.enable().expect("enable");

   harness.dispatch_gateway(&gw(
      "READY",
      json!({
          "presences": [
              { "user": { "id": "1" }, "client_status": {} },
              { "user": { "id": "2" }, "client_status": { "desktop": "offline" } },
              { "user": { "id": "3" }, "client_status": { "desktop": "online" } }
          ]
      }),
   ));
   assert_eq!(harness.plugin().cached_presence_count(), 1);
   assert!(harness.plugin().platforms_for_user("1").is_none());
   assert!(harness.plugin().platforms_for_user("2").is_none());
   assert!(harness.plugin().platforms_for_user("3").is_some());

   // Reconnect READY replaces stale entries from previous session.
   harness.dispatch_gateway(&gw(
      "READY",
      json!({
          "presences": [
              { "user": { "id": "4" }, "client_status": { "web": "online" } }
          ]
      }),
   ));
   assert_eq!(harness.plugin().cached_presence_count(), 1);
   assert!(harness.plugin().platforms_for_user("3").is_none());
   assert!(harness.plugin().platforms_for_user("4").is_some());

   // Malformed READY does not discard valid cached state.
   harness.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    "{bad-json".to_owned(),
      current_user_id: None,
   });
   assert_eq!(harness.plugin().cached_presence_count(), 1);
   assert!(harness.plugin().platforms_for_user("4").is_some());
}

#[test]
fn people_online_at_sign_in_come_with_ready_supplemental() {
   let mut harness = TestHarnessV2::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   harness.dispatch_gateway(&gw("READY", json!({ "guilds": [] })));
   harness.dispatch_gateway(&gw(
      "READY_SUPPLEMENTAL",
      json!({
          "merged_members": [[], []],
          "merged_presences": {
              "friends": [
                  { "user_id": "201", "status": "idle", "client_status": { "mobile": "idle" } },
                  { "user_id": "202", "status": "offline", "client_status": {} }
              ],
              "guilds": [
                  [{ "user_id": "203", "status": "dnd", "client_status": { "web": "dnd" } }],
                  null
              ]
          }
      }),
   ));
   let platforms = |mobile, web| {
      UserClientPlatforms {
         desktop: None,
         mobile,
         web,
      }
   };
   let plugin = harness.plugin();
   assert_eq!(
      plugin.platforms_for_user("201"),
      Some(&platforms(Some(Status::Idle), None))
   );
   assert_eq!(plugin.platforms_for_user("202"), None);
   assert_eq!(
      plugin.platforms_for_user("203"),
      Some(&platforms(None, Some(Status::DoNotDisturb)))
   );

   // The next sign-in begins anew.
   harness.dispatch_gateway(&gw("READY", json!({})));
   harness.dispatch_gateway(&gw(
      "READY_SUPPLEMENTAL",
      json!({ "merged_presences": null }),
   ));
   assert_eq!(harness.plugin().cached_presence_count(), 0);
}

#[test]
fn sign_in_of_another_account_forgets_nobody() {
   let mut harness = TestHarnessV2::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   let online = |user: &str| {
      json!({ "merged_presences": { "guilds": [], "friends": [
         { "user_id": user, "client_status": { "mobile": "online" } }
      ] } })
   };
   for (account, friend) in [("1", "11"), ("2", "22")] {
      harness.dispatch_gateway(&told_to(account, "READY", json!({})));
      harness.dispatch_gateway(&told_to(account, "READY_SUPPLEMENTAL", online(friend)));
   }
   assert!(harness.plugin().platforms_for_user("11").is_some());
   assert!(harness.plugin().platforms_for_user("22").is_some());

   // The first one connects anew, its friend is offline by now.
   harness.dispatch_gateway(&told_to("1", "READY", json!({})));
   assert!(harness.plugin().platforms_for_user("11").is_none());
   assert!(harness.plugin().platforms_for_user("22").is_some());
}

#[test]
fn newest_word_about_somebody_counts_for_all_accounts() {
   let mut harness = TestHarnessV2::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   let phone = json!({ "merged_presences": { "friends": [
      { "user_id": "9", "client_status": { "mobile": "online" } }
   ] } });
   for account in ["1", "2"] {
      harness.dispatch_gateway(&told_to(account, "READY", json!({})));
      harness.dispatch_gateway(&told_to(account, "READY_SUPPLEMENTAL", phone.clone()));
   }
   // Discord tells only the second account, whose friend this is.
   let now = |status: Value| {
      let presence = json!({ "user": { "id": "9" }, "client_status": status });
      told_to("2", "PRESENCE_UPDATE", presence)
   };
   harness.dispatch_gateway(&now(json!({ "desktop": "online" })));
   let platforms = harness.plugin().platforms_for_user("9").expect("online");
   assert!(platforms.desktop.is_some() && platforms.mobile.is_none());
   harness.dispatch_gateway(&now(json!({})));
   assert_eq!(harness.plugin().platforms_for_user("9"), None);
}

#[test]
fn friends_are_forgotten_last() {
   let mut harness = TestHarnessV2::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   let presence =
      |n: usize| json!({ "user_id": n.to_string(), "client_status": { "mobile": "online" } });
   // The second friend is also in a server of the user.
   let servers: Value = (2..MAX_CACHE_ENTRIES + 100).map(presence).collect();
   harness.dispatch_gateway(&gw(
      "READY_SUPPLEMENTAL",
      json!({ "merged_presences": { "friends": [presence(1), presence(2)], "guilds": [servers] } }),
   ));
   for n in 0..100 {
      harness.dispatch_gateway(&gw("PRESENCE_UPDATE", presence(100_000 + n)));
   }
   let plugin = harness.plugin();
   assert_eq!(plugin.cached_presence_count(), MAX_CACHE_ENTRIES);
   for friend in ["1", "2"] {
      assert!(plugin.platforms_for_user(friend).is_some(), "{friend}");
   }
   assert_eq!(plugin.platforms_for_user("3"), None);
}

/// What `account` hears at sign-in when user 9 is a friend of it.
fn signs_in_as_friend(account: &str, online: Value) -> [GatewayEvent; 2] {
   let friends = json!({ "relationships": [{ "id": "9", "type": 1 }] });
   let online = json!({ "merged_presences": { "friends": online } });
   [
      told_to(account, "READY", friends),
      told_to(account, "READY_SUPPLEMENTAL", online),
   ]
}

/// The same when user 9 was on the phone in a server of `account` once.
fn signs_in_with_old_word(account: &str) -> [GatewayEvent; 2] {
   let phone = json!({ "user_id": "9", "client_status": { "mobile": "online" } });
   let online = json!({ "merged_presences": { "guilds": [[phone]] } });
   [
      told_to(account, "READY", json!({})),
      told_to(account, "READY_SUPPLEMENTAL", online),
   ]
}

#[test]
fn account_of_a_friend_knows_them_best() {
   for (friend, other) in [("1", "2"), ("2", "1")] {
      let mut harness = TestHarnessV2::<PlatformIndicators>::new();
      harness.enable().expect("enable");
      for event in signs_in_with_old_word(other) {
         harness.dispatch_gateway(&event);
      }
      let platforms = harness.plugin().platforms_for_user("9").expect("online");
      assert!(platforms.mobile.is_some(), "nobody knows better yet");

      for event in signs_in_as_friend(friend, json!([])) {
         harness.dispatch_gateway(&event);
      }
      assert_eq!(harness.plugin().platforms_for_user("9"), None, "{friend}");

      let desktop = json!([{ "user_id": "9", "client_status": { "desktop": "online" } }]);
      for event in signs_in_as_friend(friend, desktop) {
         harness.dispatch_gateway(&event);
      }
      let platforms = harness.plugin().platforms_for_user("9").expect("online");
      assert!(
         platforms.desktop.is_some() && platforms.mobile.is_none(),
         "{friend}"
      );
   }
}

#[test]
fn servers_do_not_bring_a_friend_back() {
   let mut harness = TestHarnessV2::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   let phone = |user: &str| json!({ "user_id": user, "client_status": { "mobile": "online" } });
   harness.dispatch_gateway(&gw(
      "READY",
      json!({ "relationships": [{ "id": "9", "type": 1 }, { "id": "8", "type": 2 }] }),
   ));
   harness.dispatch_gateway(&gw(
      "READY_SUPPLEMENTAL",
      json!({ "merged_presences": { "friends": [], "guilds": [[phone("9"), phone("8")]] } }),
   ));
   assert_eq!(harness.plugin().platforms_for_user("9"), None);
   assert!(
      harness.plugin().platforms_for_user("8").is_some(),
      "no friend"
   );
}

#[test]
fn friend_comes_online_for_an_account_that_does_not_hear_of_it() {
   let mut harness = TestHarnessV2::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   for event in signs_in_as_friend("1", json!([])) {
      harness.dispatch_gateway(&event);
   }
   harness.dispatch_gateway(&told_to("2", "READY", json!({})));
   harness.dispatch_gateway(&told_to(
      "2",
      "PRESENCE_UPDATE",
      json!({ "user": { "id": "9" }, "client_status": { "web": "online" } }),
   ));
   assert!(harness.plugin().platforms_for_user("9").is_some());

   // Nobody is a friend any more once the plugin starts anew.
   harness.disable();
   harness.enable().expect("enable");
   for event in signs_in_with_old_word("2") {
      harness.dispatch_gateway(&event);
   }
   assert!(harness.plugin().platforms_for_user("9").is_some());
}

#[test]
fn a_presence_without_a_person_belongs_to_the_member_around_it() {
   let mut h = TestHarnessV2::<PlatformIndicators>::new();
   h.enable().unwrap();
   let member =
      json!({ "user": { "id": "5" }, "presence": { "client_status": { "web": "online" } } });
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_LIST_UPDATE",
      json!({ "guild_id": "1", "ops": [{ "op": "INSERT", "item": { "member": member } }] }),
   ));
   assert!(h.plugin().platforms_for_user("5").is_some());
}
