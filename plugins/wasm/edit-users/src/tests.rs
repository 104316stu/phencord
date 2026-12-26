//! Unit tests for `EditUsers`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use phencord_sdk::{
   CxV2,
   GatewayEvent,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   MenuKind,
   MenuTarget,
   NarratorUtterance,
   PluginV2,
   SettingReader,
   TextContext,
   ThemeToken,
   UiBadge,
   UiColor,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiMenuItem,
   UiNodeSnapshot,
   UiOp,
   UiPanelItem,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   Verdict,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use super::{
   EditUsers,
   cache::{
      GuildPayload,
      MAX_GUILD_MEMBERS,
      MAX_MEMBER_LIST_ITEMS,
      MAX_MEMBER_LIST_OPS,
      MAX_READY_GUILD_MEMBERS,
      MAX_READY_GUILDS,
      MAX_READY_USERS,
      MemberListUpdatePayload,
      ReadyPayload,
   },
   edit_users_targets,
   store::{
      EditUserCommand,
      MAX_OVERRIDES,
      MAX_SHARD_BYTES,
      MAX_TOTAL_STORE_BYTES,
      STORE_SHARDS,
      UserOverride,
      encode_sharded_overrides,
      encode_single_shard,
      parse_edituser_command,
      parse_hex_color,
      rewrite_display_text,
      sanitize_text,
      shard_for_user,
      shard_key,
   },
};

const ALICE_ID: &str = "111111111111111111";
const BOB_ID: &str = "222222222222222222";
const MSG_ID: &str = "130000000000000001";
const CHAN_ID: &str = "333333333333333333";

struct RecordingStoreHost {
   inner:            MockHostV2,
   set_calls:        Vec<String>,
   remove_calls:     Vec<String>,
   fail_next_set:    Option<HostError>,
   fail_next_remove: Option<HostError>,
}

impl RecordingStoreHost {
   fn new() -> Self {
      Self {
         inner:            MockHostV2::for_plugin::<EditUsers>(),
         set_calls:        Vec::new(),
         remove_calls:     Vec::new(),
         fail_next_set:    None,
         fail_next_remove: None,
      }
   }

   fn reset_counts(&mut self) {
      self.set_calls.clear();
      self.remove_calls.clear();
   }
}

impl SettingReader for RecordingStoreHost {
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

impl HostApi for RecordingStoreHost {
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
      self.set_calls.push(key.to_owned());
      if let Some(err) = self.fail_next_set.take() {
         return Err(err);
      }
      self.inner.store_set(key, value)
   }
   fn store_remove(&mut self, key: &str) -> Result<(), HostError> {
      self.remove_calls.push(key.to_owned());
      if let Some(err) = self.fail_next_remove.take() {
         return Err(err);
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
   fn set_call_idle_policy(&mut self, dm: bool, afk: bool) -> Result<(), HostError> {
      self.inner.set_call_idle_policy(dm, afk)
   }
   fn set_notification_volume_scale(&mut self, scale: Option<f32>) -> Result<(), HostError> {
      self.inner.set_notification_volume_scale(scale)
   }
   fn set_volume_boost(&mut self, multiplier: Option<f64>) -> Result<(), HostError> {
      self.inner.set_volume_boost(multiplier)
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      self.inner.os_double_click_ms()
   }
   fn request_streamer_mode(&mut self, enable: bool) -> Result<(), HostError> {
      self.inner.request_streamer_mode(enable)
   }
   fn narrator_speak(&mut self, utterance: &NarratorUtterance) -> Result<(), HostError> {
      self.inner.narrator_speak(utterance)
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

impl HostApiV2 for RecordingStoreHost {
   fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
      self.inner.set_ui_targets(targets)
   }
   fn set_ui_text_scopes(&mut self, scopes: &[UiTarget]) -> Result<(), HostError> {
      self.inner.set_ui_text_scopes(scopes)
   }
   fn register_menu_contributor(&mut self, kinds: &[MenuKind]) -> Result<(), HostError> {
      self.inner.register_menu_contributor(kinds)
   }
   fn unregister_menu_contributors(&mut self) -> Result<(), HostError> {
      self.inner.unregister_menu_contributors()
   }
   fn show_typed_toast(
      &mut self,
      body: &str,
      kind: phencord_sdk::ToastKind,
   ) -> Result<(), HostError> {
      self.inner.show_typed_toast(body, kind)
   }
}

#[test]
fn manifest_matches_catalog_and_least_privilege() {
   let m = EditUsers::manifest_v2();
   assert_eq!(m.base.id, "editUsers");
   assert_eq!(m.base.name, "EditUsers");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Appearance", "Customisation"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::OutgoingMessage,
      Grant::LocalStore,
      Grant::DynamicTheme,
      Grant::Notifications,
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::UiTapText,
      GrantV2::ContextMenus,
      GrantV2::ComposerWrite,
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::GATEWAY_EVENT
         | ImplementedHooks::OUTGOING_MESSAGE
         | ImplementedHooks::UI_LAYOUT
         | ImplementedHooks::UI_TEXT
         | ImplementedHooks::MENU_CONTRIBUTOR
   );
}

#[test]
fn hex_validation_sanitization_and_command_parsing() {
   assert_eq!(parse_hex_color("#ff5500"), Some(0xFF5500));
   assert_eq!(parse_hex_color("00aabb"), Some(0x00AABB));
   assert_eq!(parse_hex_color("#000000"), Some(0x000000));
   assert_eq!(parse_hex_color("#fff"), None);
   assert_eq!(parse_hex_color("#ff5500ff"), None);
   assert_eq!(parse_hex_color("red"), None);
   assert_eq!(parse_hex_color("#ggg000"), None);

   // Strips control and BiDi override characters and preserves UTF-8
   // boundaries.
   assert_eq!(
      sanitize_text("Al\u{202E}ice\0!", 64).as_deref(),
      Some("Alice!")
   );
   let long_emoji = "🔥".repeat(30);
   let clamped = sanitize_text(&long_emoji, 10).unwrap();
   assert!(clamped.len() <= 10);

   assert_eq!(parse_edituser_command("normal message"), None);
   assert_eq!(
      parse_edituser_command(&format!("/edituser set {ALICE_ID} Cool Alice #112233")),
      Some(EditUserCommand::Set {
         user_id: ALICE_ID.to_owned(),
         name:    "Cool Alice".to_owned(),
         color:   Some(0x112233),
      })
   );
   assert_eq!(
      parse_edituser_command(&format!("/edituser clear {ALICE_ID}")),
      Some(EditUserCommand::Clear {
         user_id: ALICE_ID.to_owned(),
      })
   );
   assert_eq!(
      parse_edituser_command("/edituser list"),
      Some(EditUserCommand::List)
   );
   assert!(matches!(
      parse_edituser_command("/edituser set bad-id Alice"),
      Some(EditUserCommand::Invalid(_))
   ));

   let ov = UserOverride {
      name:  Some("Ali".to_owned()),
      tag:   Some("VIP".to_owned()),
      color: Some(0xAA00FF),
   };
   assert_eq!(rewrite_display_text("Alice", &ov), "Ali [VIP]");
}

#[test]
fn sharded_store_bounds_enforced() {
   let mut map = BTreeMap::new();
   for i in 0..MAX_OVERRIDES {
      let id = format!("{:018}", 100_000_000_000_000_000u64 + i as u64);
      map.insert(id, UserOverride {
         name:  Some(format!("User{i}")),
         tag:   Some("TAG".to_owned()),
         color: Some(0x123456),
      });
   }
   let shards = encode_sharded_overrides(&map).unwrap();
   assert_eq!(shards.len(), STORE_SHARDS);
   let mut total = 0usize;
   for s in shards.iter().flatten() {
      assert!(s.len() <= MAX_SHARD_BYTES);
      total += s.len();
   }
   assert!(total <= MAX_TOTAL_STORE_BYTES);

   // 513th entry rejected.
   map.insert(BOB_ID.to_owned(), UserOverride::default());
   assert!(encode_sharded_overrides(&map).is_err());
}

#[test]
fn slash_commands_menus_persistence_and_ui_hooks() {
   let mut h = TestHarnessV2::<EditUsers>::new();
   h.enable().unwrap();
   assert_eq!(h.host().menu_contributors, vec![MenuKind::User]);
   assert!(!h.host().ui_targets.is_empty());
   assert!(!h.host().ui_text_scopes.is_empty());

   // Gateway caches Alice's username and message authorship.
   h.dispatch_gateway(&GatewayEvent {
        name: "MESSAGE_CREATE".to_owned(),
        payload_json: format!(
            r#"{{"id":"{MSG_ID}","author":{{"id":"{ALICE_ID}","username":"alice","global_name":"Alice"}}}}"#
        ),
        current_user_id: None,
    });

   // Slash command sets override, persists to LocalStore, emits local notice,
   // blocks send.
   let v = h.dispatch_outgoing(&format!(
      r#"{{"channel_id":"{CHAN_ID}","content":"/edituser set {ALICE_ID} Captain Alice #33cc99"}}"#
   ));
   assert_eq!(v, Verdict::Block);
   assert_eq!(h.plugin().override_count(), 1);
   assert!(
      h.host()
         .v1
         .store
         .contains_key(&shard_key(shard_for_user(ALICE_ID)))
   );
   assert!(!h.host().v1.local_notices.is_empty());

   // Only one non-overlapping message anchor is registered (no nested
   // message-header-).
   let targets = edit_users_targets();
   assert!(
      targets.contains(&UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         "username-badges-".to_owned()
      )))
   );
   assert!(
      !targets.contains(&UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         "message-header-".to_owned()
      )))
   );

   // Tag command merges with existing name + color.
   let v2 = h.dispatch_outgoing(&format!(
      r#"{{"channel_id":"{CHAN_ID}","content":"/edituser tag {ALICE_ID} MOD"}}"#
   ));
   assert_eq!(v2, Verdict::Block);

   // Non-command passes through immediately.
   assert_eq!(
      h.dispatch_outgoing(r#"{"content":"hello everyone"}"#),
      Verdict::Pass
   );

   // List command blocks and emits notice with formatted override.
   assert_eq!(
      h.dispatch_outgoing(r#"{"content":"/edituser list"}"#),
      Verdict::Block
   );

   // UiTapLayout injects custom name+tag label tinted with override color.
   let node = UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some(format!("username-badges-{MSG_ID}")),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        2,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   };
   let ops = h.dispatch_ui(&node);
   match ops.as_slice() {
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec)))] => {
         assert_eq!(spec.text, " (Captain Alice [MOD])");
         assert_eq!(spec.color, Some(UiColor::Rgba(0x33CC_99FF)));
      },
      other => panic!("unexpected ops: {other:?}"),
   }

   // UiTapText tints and rewrites matching author/reply/member text, never
   // message body (TextContext::Unknown).
   let snap = UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "Alice".to_owned(),
      context:           TextContext::MessageAuthor,
      has_plain_color:   true,
      id_path:           vec![format!("message-row-{MSG_ID}")],
      ancestor_divs:     2,
      runs:              Vec::new(),
   };
   assert_eq!(h.dispatch_ui_text(&snap), vec![
      UiTextOp::SetColor(UiColor::Rgba(0x33CC_99FF)),
      UiTextOp::SetText("Captain Alice [MOD]".to_owned()),
   ]);
   let reply_snap = UiTextSnapshot {
      context: TextContext::ReplyAuthor,
      ..snap.clone()
   };
   assert_eq!(h.dispatch_ui_text(&reply_snap), vec![
      UiTextOp::SetColor(UiColor::Rgba(0x33CC_99FF)),
      UiTextOp::SetText("Captain Alice [MOD]".to_owned()),
   ]);
   let member_snap = UiTextSnapshot {
      context: TextContext::MemberList,
      ..snap.clone()
   };
   assert_eq!(h.dispatch_ui_text(&member_snap), vec![
      UiTextOp::SetColor(UiColor::Rgba(0x33CC_99FF)),
      UiTextOp::SetText("Captain Alice [MOD]".to_owned()),
   ]);
   let body_snap = UiTextSnapshot {
      context: TextContext::Unknown,
      ..snap
   };
   assert!(h.dispatch_ui_text(&body_snap).is_empty());

   // Reload into a fresh plugin instance backed by the same persisted store.
   let saved_store = h.host().v1.store.clone();
   let mut h2 = TestHarnessV2::<EditUsers>::new();
   h2.host_mut().v1.store = saved_store;
   h2.enable().unwrap();
   assert_eq!(h2.plugin().override_count(), 1);
   assert_eq!(
      h2.plugin()
         .override_for(ALICE_ID)
         .and_then(|o| o.name.as_deref()),
      Some("Captain Alice")
   );

   // Context menu exposes Edit User + Reset User for overridden user, only Edit
   // User otherwise.
   let target_alice = MenuTarget {
      kind:       MenuKind::User,
      guild_id:   None,
      channel_id: Some(CHAN_ID.to_owned()),
      message_id: None,
      user_id:    Some(ALICE_ID.to_owned()),
      role_id:    None,
      query_text: None,
      url:        None,
   };
   let alice_items = h2.dispatch_build_menu_items(&target_alice);
   assert_eq!(alice_items.len(), 2);
   assert_eq!(alice_items[0].item_id, "phencord-edit-users-edit");
   assert_eq!(alice_items[1].item_id, "phencord-edit-users-reset");
   assert!(alice_items[1].danger);

   let target_bob = MenuTarget {
      user_id: Some(BOB_ID.to_owned()),
      ..target_alice.clone()
   };
   assert_eq!(h2.dispatch_build_menu_items(&target_bob).len(), 1);

   // Edit User starts the command, the name is typed by hand.
   h2.dispatch_menu_click("phencord-edit-users-edit", &target_bob);
   let command = format!("/edituser set {BOB_ID} ");
   assert_eq!(h2.host().composer_inserts, [(command.clone(), true)]);
   // Where that does not work the person is told what to type.
   h2.host_mut().grants_v2.remove(&GrantV2::ComposerWrite);
   h2.dispatch_menu_click("phencord-edit-users-edit", &target_bob);
   let (hint, _) = h2.host().typed_toasts.last().expect("a hint");
   assert!(hint.starts_with(&format!("Run {command}")), "{hint}");

   // Clicking Reset User clears override from memory and LocalStore.
   h2.dispatch_menu_click("phencord-edit-users-reset", &target_alice);
   assert_eq!(h2.plugin().override_count(), 0);
   assert!(h2.host().v1.store.is_empty());

   h2.disable();
   assert!(h2.host().menu_contributors.is_empty());
   assert!(h2.host().ui_targets.is_empty());
   assert!(h2.host().ui_text_scopes.is_empty());
   assert!(h2.host().v1.css.is_none());
}

#[test]
fn single_shard_writes_and_rollback_keep_store_consistent() {
   let alice_shard = shard_for_user(ALICE_ID);
   let mut other_id = String::new();
   for candidate in 200_000_000_000_000_000u64..200_000_000_000_001_000u64 {
      let s = candidate.to_string();
      if shard_for_user(&s) != alice_shard {
         other_id = s;
         break;
      }
   }
   let other_shard = shard_for_user(&other_id);
   assert_ne!(alice_shard, other_shard);

   let mut host = RecordingStoreHost::new();
   let mut plugin = EditUsers::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).unwrap();

   // Add Alice -> strictly 1 store_set on Alice's shard only.
   assert_eq!(
      plugin.on_outgoing_message_v2(
         &mut CxV2::new(&mut host),
         &format!(
            r#"{{"channel_id":"{CHAN_ID}","content":"/edituser set {ALICE_ID} Alice #112233"}}"#
         ),
      ),
      Verdict::Block
   );
   assert_eq!(host.set_calls, vec![shard_key(alice_shard)]);
   assert!(host.remove_calls.is_empty());
   host.reset_counts();

   // Add second user in another shard -> strictly 1 store_set; Alice's shard
   // untouched.
   assert_eq!(
      plugin.on_outgoing_message_v2(
         &mut CxV2::new(&mut host),
         &format!(
            r#"{{"channel_id":"{CHAN_ID}","content":"/edituser set {other_id} Other #445566"}}"#
         ),
      ),
      Verdict::Block
   );
   assert_eq!(host.set_calls, vec![shard_key(other_shard)]);
   assert!(host.remove_calls.is_empty());
   let snapshot_before_fail = host.inner.v1.store.clone();
   host.reset_counts();

   // Failing store_set during update rolls back RAM and leaves LocalStore
   // untouched.
   host.fail_next_set = Some(HostError::LimitExceeded);
   assert_eq!(
      plugin.on_outgoing_message_v2(
         &mut CxV2::new(&mut host),
         &format!(r#"{{"channel_id":"{CHAN_ID}","content":"/edituser set {ALICE_ID} Evil"}}"#),
      ),
      Verdict::Block
   );
   assert_eq!(host.set_calls, vec![shard_key(alice_shard)]);
   assert_eq!(
      plugin
         .override_for(ALICE_ID)
         .and_then(|o| o.name.as_deref()),
      Some("Alice")
   );
   assert_eq!(host.inner.v1.store, snapshot_before_fail);
   host.reset_counts();

   // Failing store_set during new-user add rolls back completely.
   host.fail_next_set = Some(HostError::LimitExceeded);
   assert_eq!(
      plugin.on_outgoing_message_v2(
         &mut CxV2::new(&mut host),
         &format!(r#"{{"channel_id":"{CHAN_ID}","content":"/edituser set {BOB_ID} Bob"}}"#),
      ),
      Verdict::Block
   );
   assert!(plugin.override_for(BOB_ID).is_none());
   assert_eq!(plugin.override_count(), 2);
   assert_eq!(host.inner.v1.store, snapshot_before_fail);
   host.reset_counts();

   // Failing store_remove during clear rolls back RAM and leaves LocalStore
   // untouched.
   host.fail_next_remove = Some(HostError::LimitExceeded);
   assert_eq!(
      plugin.on_outgoing_message_v2(
         &mut CxV2::new(&mut host),
         &format!(r#"{{"channel_id":"{CHAN_ID}","content":"/edituser clear {ALICE_ID}"}}"#),
      ),
      Verdict::Block
   );
   assert_eq!(host.remove_calls, vec![shard_key(alice_shard)]);
   assert_eq!(
      plugin
         .override_for(ALICE_ID)
         .and_then(|o| o.name.as_deref()),
      Some("Alice")
   );
   assert_eq!(host.inner.v1.store, snapshot_before_fail);
   host.reset_counts();

   // Successful clear removes strictly Alice's shard (1 call) and keeps Other
   // intact on reload.
   assert_eq!(
      plugin.on_outgoing_message_v2(
         &mut CxV2::new(&mut host),
         &format!(r#"{{"channel_id":"{CHAN_ID}","content":"/edituser clear {ALICE_ID}"}}"#),
      ),
      Verdict::Block
   );
   assert!(host.set_calls.is_empty());
   assert_eq!(host.remove_calls, vec![shard_key(alice_shard)]);

   let mut h_reload = TestHarnessV2::<EditUsers>::new();
   h_reload.host_mut().v1.store = host.inner.v1.store.clone();
   h_reload.enable().unwrap();
   assert_eq!(h_reload.plugin().override_count(), 1);
   assert!(h_reload.plugin().override_for(ALICE_ID).is_none());
   assert_eq!(
      h_reload
         .plugin()
         .override_for(&other_id)
         .and_then(|o| o.name.as_deref()),
      Some("Other")
   );

   // Pre-persist total budget rejection blocks exceeding 128 KiB.
   let mut map = BTreeMap::new();
   map.insert(ALICE_ID.to_owned(), UserOverride {
      name:  Some("Alice".to_owned()),
      tag:   None,
      color: None,
   });
   let mut full = [0usize; STORE_SHARDS];
   let other_slot = (alice_shard + 1) % STORE_SHARDS;
   full[other_slot] = MAX_TOTAL_STORE_BYTES;
   assert!(encode_single_shard(alice_shard, &map, &full).is_err());
}

#[test]
fn gateway_deserialization_is_bounded_and_drains_excess() {
   let users_json: String = (0..(MAX_READY_USERS + 20))
      .map(|i| {
         format!(
            r#"{{"id":"{}","username":"u{i}"}}"#,
            100_000_000_000_000_000u64 + i as u64
         )
      })
      .collect::<Vec<_>>()
      .join(",");
   let guild_members_json: String = (0..(MAX_READY_GUILD_MEMBERS + 15))
      .map(|i| {
         format!(
            r#"{{"user_id":"{}","nick":"n{i}"}}"#,
            200_000_000_000_000_000u64 + i as u64
         )
      })
      .collect::<Vec<_>>()
      .join(",");
   let guilds_json: String = (0..(MAX_READY_GUILDS + 10))
      .map(|i| {
         if i == 0 {
            format!(r#"{{"members":[{guild_members_json}]}}"#)
         } else {
            r#"{"members":[]}"#.to_owned()
         }
      })
      .collect::<Vec<_>>()
      .join(",");
   let ready_raw = format!(r#"{{"users":[{users_json}],"guilds":[{guilds_json}]}}"#);
   let ready: ReadyPayload = serde_json::from_str(&ready_raw).unwrap();
   assert_eq!(ready.users.len(), MAX_READY_USERS);
   assert_eq!(ready.guilds.len(), MAX_READY_GUILDS);
   assert_eq!(ready.guilds[0].members.len(), MAX_READY_GUILD_MEMBERS);

   let big_members: String = (0..(MAX_GUILD_MEMBERS + 25))
      .map(|i| {
         format!(
            r#"{{"user_id":"{}"}}"#,
            300_000_000_000_000_000u64 + i as u64
         )
      })
      .collect::<Vec<_>>()
      .join(",");
   let guild: GuildPayload =
      serde_json::from_str(&format!(r#"{{"members":[{big_members}]}}"#)).unwrap();
   assert_eq!(guild.members.len(), MAX_GUILD_MEMBERS);

   let big_items: String = (0..(MAX_MEMBER_LIST_ITEMS + 20))
      .map(|i| {
         format!(
            r#"{{"member":{{"user_id":"{}"}}}}"#,
            400_000_000_000_000_000u64 + i as u64
         )
      })
      .collect::<Vec<_>>()
      .join(",");
   let big_ops: String = (0..(MAX_MEMBER_LIST_OPS + 12))
      .map(|i| {
         if i == 0 {
            format!(r#"{{"items":[{big_items}]}}"#)
         } else {
            r#"{"items":[]}"#.to_owned()
         }
      })
      .collect::<Vec<_>>()
      .join(",");
   let list: MemberListUpdatePayload =
      serde_json::from_str(&format!(r#"{{"ops":[{big_ops}]}}"#)).unwrap();
   assert_eq!(list.ops.len(), MAX_MEMBER_LIST_OPS);
   assert_eq!(list.ops[0].items.len(), MAX_MEMBER_LIST_ITEMS);
}
