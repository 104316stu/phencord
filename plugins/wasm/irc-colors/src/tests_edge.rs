//! Edge-case tests for `IrcColors`: `@`-name reply hashing, one-shot refreshes,
//! `MAX_AT_NAMES` cap, `TextContext` snapshot filtering, and
//! `applyColorOnlyInDms`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   Plugin,
   PluginV2,
   TextContext,
   UiColor,
   UiTextOp,
};
use serde_json::json;

use crate::{
   IrcColors,
   irc_color_for_user,
   irc_match::{
      DISPLAY_NAME_COMPONENT,
      NameIn,
      hash_name,
      match_ui_text_snapshot,
   },
   irc_reply_state::{
      GuildCreatePayload,
      MAX_AT_NAMES,
      ReadyPayload,
      ReplyAtState,
   },
   should_apply_irc_color,
   tests::{
      TestHostV2,
      default_settings,
      make_snap,
   },
};

#[test]
fn member_tail_guards_reject_status_and_non_display_name_nodes() {
   assert_eq!(
      match_ui_text_snapshot(&make_snap("Status", TextContext::MemberList, true, vec![
         "member-row-22",
         "el"
      ])),
      None
   );
   assert_eq!(
      match_ui_text_snapshot(&make_snap("Member", TextContext::MemberList, true, vec![
         "member-row-22",
         "other",
         "name"
      ])),
      None
   );
   assert_eq!(
      match_ui_text_snapshot(&make_snap(
         "Member 22",
         TextContext::MemberList,
         true,
         vec!["member-row-22", "mh.0", DISPLAY_NAME_COMPONENT, "name"]
      )),
      Some(NameIn::MemberList)
   );
   assert_eq!(
      match_ui_text_snapshot(&make_snap("Member 22", TextContext::Unknown, true, vec![
         "member-row-22",
         "a",
         "b",
         "c",
         "d",
         "e",
         DISPLAY_NAME_COMPONENT,
         "name"
      ])),
      None
   );
}

#[test]
fn reply_at_stripping_preserves_at_prefixed_names_and_enforces_cap() {
   let mut state = ReplyAtState::default();
   let settings = default_settings();
   let ch = Some(130_000_000_000_000_002);

   assert!(state.should_strip_reply_at("@home"));
   let ready: ReadyPayload = serde_json::from_value(json!({
       "user": {"global_name": "@self", "username": "me"},
       "users": [{"username": "@dm_friend"}],
       "private_channels": [{"recipients": [{"global_name": "@recip"}]}],
       "guilds": [{"members": [{"nick": "@home", "user": {"username": "home"}}]}]
   }))
   .unwrap();
   state.ingest_ready(&ready);
   for known in ["@self", "@dm_friend", "@recip", "@home"] {
      assert!(!state.should_strip_reply_at(known), "{known}");
   }
   assert!(state.should_strip_reply_at("@@home"));
   assert!(state.should_strip_reply_at("@Ally"));
   assert_eq!(
      irc_color_for_user(hash_name(NameIn::Reply(ch), "@home", false), &settings),
      irc_color_for_user(hash_name(NameIn::Chat(ch), "@home", false), &settings)
   );
   assert_eq!(
      irc_color_for_user(hash_name(NameIn::Reply(ch), "@@home", true), &settings),
      irc_color_for_user(hash_name(NameIn::Chat(ch), "@home", false), &settings)
   );

   state.clear();
   let gc: GuildCreatePayload = serde_json::from_value(json!({
       "members": [{"nick": "@guildnick", "user": {"global_name": "@guilduser"}}]
   }))
   .unwrap();
   state.ingest_guild_create(&gc);
   assert!(!state.should_strip_reply_at("@guildnick"));
   assert!(!state.should_strip_reply_at("@guilduser"));

   state.clear();
   for i in 0..MAX_AT_NAMES {
      assert!(state.record_at_name(&format!("@u{i}")));
   }
   assert!(!state.record_at_name("@overflow"));
   assert!(state.should_strip_reply_at("@overflow"));
}

#[test]
fn on_ui_text_remembers_at_names_refreshes_once_and_honors_dm_encoding() {
   let mut host = TestHostV2::new();
   let mut plugin = IrcColors::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let color_of = |ops: Vec<UiTextOp>| {
      match ops.into_iter().next() {
         Some(UiTextOp::SetColor(UiColor::Rgba(v))) => Some(v),
         _ => None,
      }
   };

   let ally_header = color_of(plugin.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap("Ally", TextContext::MessageAuthor, true, vec![
         "message-row-100",
      ]),
   ));
   assert_eq!(host.inner.refresh_requests, 0);

   let ally_reply = color_of(plugin.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap("@Ally", TextContext::ReplyAuthor, true, vec![
         "message-row-101",
      ]),
   ));
   assert_eq!(ally_reply, ally_header);
   assert_eq!(host.inner.refresh_requests, 0, "reply must not refresh");
   assert!(
      plugin.should_strip_reply_at("@Ally"),
      "reply must never insert @Ally"
   );

   let home_header = color_of(plugin.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap("@home", TextContext::MessageAuthor, true, vec![
         "message-row-102",
      ]),
   ));
   assert_eq!(host.inner.refresh_requests, 1);
   let _ = plugin.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap("@home", TextContext::MessageAuthor, true, vec![
         "message-row-102",
      ]),
   );
   assert_eq!(
      host.inner.refresh_requests, 1,
      "second render must not re-request refresh"
   );

   let quiet_home_reply = color_of(plugin.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap("@home", TextContext::ReplyAuthor, true, vec![
         "message-row-103",
      ]),
   ));
   let ping_home_reply = color_of(plugin.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap("@@home", TextContext::ReplyAuthor, true, vec![
         "message-row-104",
      ]),
   ));
   assert_eq!(quiet_home_reply, home_header);
   assert_eq!(ping_home_reply, home_header);

   // MemberList learns `@mem` and triggers one refresh.
   let _ = plugin.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap("@mem", TextContext::MemberList, true, vec!["member-row-22"]),
   );
   assert_eq!(host.inner.refresh_requests, 2);

   // `applyColorOnlyInDms` works across `chat-rows#<id>` and `chat-rows-<id>`
   // encodings.
   plugin.on_gateway_event(&mut Cx::new(&mut host), &GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    json!({
          "users": [{"username": "@ready_user"}],
          "private_channels": [{"id": "170000000000000001", "type": 1}]
      })
      .to_string(),
      current_user_id: None,
   });
   assert!(!plugin.should_strip_reply_at("@ready_user"));

   host.inner.set_bool("applyColorOnlyInDms", true);
   let dm_hash = plugin.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap("Ally", TextContext::MessageAuthor, true, vec![
         "chat-rows#170000000000000001",
         "message-row-105",
      ]),
   );
   let guild_hash = plugin.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap("Ally", TextContext::MessageAuthor, true, vec![
         "chat-rows#130000000000000002",
         "message-row-106",
      ]),
   );
   assert!(!dm_hash.is_empty());
   assert!(guild_hash.is_empty());

   // Discord itself names the channel in the automation id of a message.
   let mut in_message = |message: &str, name: &str, context| {
      let path = vec!["msg", message, name];
      let snap = make_snap("Ally", context, true, path);
      !plugin
         .on_ui_text(&mut CxV2::new(&mut host), &snap)
         .is_empty()
   };
   let dm = "chat-messages-170000000000000001-150000000000000105";
   let guild = "chat-messages-130000000000000002-150000000000000106";
   let author = "message-author-150000000000000105";
   assert!(in_message(dm, author, TextContext::MessageAuthor));
   assert!(in_message(dm, "reply-name-1", TextContext::ReplyAuthor));
   assert!(!in_message(guild, author, TextContext::MessageAuthor));

   // Setting filters.
   let mut s = default_settings();
   s.member_list_colors = false;
   assert!(!should_apply_irc_color(false, false, true, &s));
   s.apply_color_only_in_dms = true;
   assert!(!should_apply_irc_color(false, false, false, &s));
   assert!(should_apply_irc_color(true, false, false, &s));
   s.apply_color_only_to_users_without_color = true;
   assert!(!should_apply_irc_color(true, true, false, &s));

   plugin.apply_disable(&mut CxV2::new(&mut host));
   assert!(plugin.should_strip_reply_at("@ready_user"));
}
