//! Unit tests for `copyEmojiMarkdown`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   MenuKind,
   MenuTarget,
   RestInterceptClass,
   RestInterceptEvent,
   SettingKind,
   SettingValue,
   ToastKind,
   Verdict,
   testing::TestHarnessV2,
};

use crate::{
   CachedEmoji,
   CopyEmojiMarkdown,
   MAX_EMOJIS_PER_MESSAGE,
   cache::{
      MAX_CACHED_GUILD_EMOJIS,
      MAX_CACHED_MESSAGES,
   },
   extract_custom_emojis_from_content,
   format_emoji_list,
   sanitize_custom_name,
   sanitize_unicode_emoji,
   truncate_utf8,
};

fn msg_target(message_id: &str) -> MenuTarget {
   MenuTarget {
      kind:       MenuKind::Message,
      guild_id:   Some("100000000000000001".to_owned()),
      channel_id: Some("200000000000000002".to_owned()),
      message_id: Some(message_id.to_owned()),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   }
}

fn picker_target(emoji_id: &str) -> MenuTarget {
   MenuTarget {
      kind:       MenuKind::ExpressionPicker,
      guild_id:   None,
      channel_id: None,
      message_id: Some(emoji_id.to_owned()),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   }
}

fn gw_event(name: &str, payload: &str) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_owned(),
      current_user_id: None,
   }
}

#[test]
fn manifest_matches_catalog() {
   let m = CopyEmojiMarkdown::manifest_v2();
   assert_eq!(m.base.id, "copyEmojiMarkdown");
   assert_eq!(m.base.name, "CopyEmojiMarkdown");
   assert_eq!(
      m.base.description,
      "Allows you to copy emojis as formatted string (<:blobcatcozy:1026533070955872337>)"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Emotes", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.settings.len(), 1);
   let s = &m.base.settings[0];
   assert_eq!(s.key, "copyUnicode");
   assert_eq!(s.label, "Copy Unicode");
   assert_eq!(
      s.description,
      "Copy the raw unicode character instead of :name: for default emojis (👽)"
   );
   assert_eq!(s.kind, SettingKind::Bool(true));
   assert!(!s.requires_restart);
   assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::Notifications]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ContextMenus,
      GrantV2::ClipboardWrite,
      GrantV2::DiscordRestIntercept,
   ]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::MENU_CONTRIBUTOR));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
}

#[test]
fn parses_custom_emojis_and_validates_inputs() {
   let mut found = Vec::new();
   extract_custom_emojis_from_content(
      "hi <:blobcatcozy:1026533070955872337> and <a:spin_cat:1026533070955872338> dup <:blobcatcozy:1026533070955872337> bad <:evil:123> <:bad-name:1026533070955872337> <a:unclosed:1026533070955872337",
      &mut found,
   );
   assert_eq!(found, vec![
      CachedEmoji::Custom {
         id:       "1026533070955872337".to_owned(),
         name:     "blobcatcozy".to_owned(),
         animated: false,
      },
      CachedEmoji::Custom {
         id:       "1026533070955872338".to_owned(),
         name:     "spin_cat".to_owned(),
         animated: true,
      },
   ]);
   assert_eq!(
      format_emoji_list(&found, true),
      "<:blobcatcozy:1026533070955872337> <a:spin_cat:1026533070955872338>"
   );
   assert!(sanitize_custom_name("bad-name").is_none());
   assert!(sanitize_custom_name("").is_none());
   assert!(sanitize_unicode_emoji("👽").is_some());
   assert!(sanitize_unicode_emoji("👽\n").is_none());
   assert!(sanitize_unicode_emoji("\u{202E}x").is_none());
   assert_eq!(truncate_utf8("👽👽", 5), "👽");
}

#[test]
fn gateway_rest_menu_copy_unicode_toggle_and_reactions() {
   let mut h = TestHarnessV2::<CopyEmojiMarkdown>::new();
   h.enable().unwrap();
   assert_eq!(h.host().menu_contributors, vec![
      MenuKind::Message,
      MenuKind::ExpressionPicker
   ]);
   assert_eq!(h.host().rest_intercept_subs, vec![
      RestInterceptClass::ChannelMessages
   ]);

   h.dispatch_gateway(&gw_event(
        "READY",
        r#"{"guilds":[{"emojis":[{"id":"1026533070955872337","name":"blobcatcozy","animated":true}]}]}"#,
    ));

   let picker_items = h.dispatch_build_menu_items(&picker_target("1026533070955872337"));
   assert_eq!(picker_items.len(), 1);
   assert_eq!(
      picker_items[0].label,
      "Copy <a:blobcatcozy:1026533070955872337>"
   );
   h.dispatch_menu_click(
      &picker_items[0].item_id,
      &picker_target("1026533070955872337"),
   );
   assert_eq!(
      h.host().clipboard_writes.last().map(String::as_str),
      Some("<a:blobcatcozy:1026533070955872337>")
   );

   let mid = "300000000000000003";
   h.dispatch_gateway(&gw_event(
      "MESSAGE_CREATE",
      r#"{
            "id": "300000000000000003",
            "content": "hello <:wave_cat:1026533070955872339>",
            "reactions": [
                {"emoji": {"id": null, "name": "👽"}},
                {"emoji": {"id": "1026533070955872337", "name": null, "animated": null}}
            ]
        }"#,
   ));

   let items = h.dispatch_build_menu_items(&msg_target(mid));
   assert_eq!(items.len(), 4);
   assert_eq!(items[0].item_id, "phencord-cem-copy-all");
   assert_eq!(items[0].label, "Copy All Emojis (3)");
   assert!(items[0].sublabel.is_none());
   assert_eq!(items[1].label, "Copy <:wave_cat:1026533070955872339>");
   assert_eq!(items[2].label, "Copy 👽");
   assert_eq!(items[3].label, "Copy <a:blobcatcozy:1026533070955872337>");

   h.dispatch_menu_click("phencord-cem-copy-all", &msg_target(mid));
   assert_eq!(
      h.host().clipboard_writes.last().map(String::as_str),
      Some("<:wave_cat:1026533070955872339> 👽 <a:blobcatcozy:1026533070955872337>")
   );
   assert_eq!(
      h.host().typed_toasts.last().map(|(_, k)| *k),
      Some(ToastKind::Success)
   );

   // Toggle copyUnicode off -> default emoji formats as :alien:
   h.set_setting("copyUnicode", SettingValue::Bool(false));
   h.dispatch_menu_click("phencord-cem-copy-1", &msg_target(mid));
   assert_eq!(
      h.host().clipboard_writes.last().map(String::as_str),
      Some(":alien:")
   );

   // Add and remove reaction updates menu dynamically.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_ADD",
      r#"{"message_id":"300000000000000003","emoji":{"id":null,"name":"🔥"}}"#,
   ));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap().len(), 4);
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_REMOVE",
      r#"{"message_id":"300000000000000003","emoji":{"id":null,"name":"🔥"}}"#,
   ));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap().len(), 3);

   // REST intercept populates emojis and malformed input is ignored.
   let rest_mid = "400000000000000004";
   assert_eq!(
      h.dispatch_rest_intercept(&RestInterceptEvent {
         class:       RestInterceptClass::ChannelMessages,
         status_code: 200,
         channel_id:  Some("200000000000000002".to_owned()),
         guild_id:    None,
         body_json:   r#"[{"id":"400000000000000004","content":"<:test:1026533070955872340>"}]"#
            .to_owned(),
      }),
      Verdict::Pass
   );
   assert_eq!(h.plugin().cached_emojis(rest_mid).unwrap().len(), 1);
   h.dispatch_gateway(&gw_event(
      "MESSAGE_DELETE",
      r#"{"id":"400000000000000004"}"#,
   ));
   assert!(h.plugin().cached_emojis(rest_mid).is_none());

   h.dispatch_gateway(&gw_event("READY", "{broken"));
   h.dispatch_gateway(&gw_event("MESSAGE_CREATE", "null"));
   h.dispatch_rest_intercept(&RestInterceptEvent {
      class:       RestInterceptClass::ChannelMessages,
      status_code: 200,
      channel_id:  None,
      guild_id:    None,
      body_json:   "{invalid".to_owned(),
   });

   h.disable();
   assert_eq!(h.plugin().message_cache_len(), 0);
   assert_eq!(h.plugin().guild_emoji_cache_len(), 0);
   assert!(h.host().menu_contributors.is_empty());
   assert!(h.host().rest_intercept_subs.is_empty());
}

#[test]
fn caches_evict_at_capacity_and_cap_per_message() {
   let mut h = TestHarnessV2::<CopyEmojiMarkdown>::new();
   h.enable().unwrap();

   for i in 0..=(MAX_CACHED_MESSAGES + 5) {
      let id = format!("{:018}", 500_000_000_000_000_000u64 + i as u64);
      let payload = format!(r#"{{"id":"{id}","content":"<:e_{i}:1026533070955872337>"}}"#);
      h.dispatch_gateway(&gw_event("MESSAGE_CREATE", &payload));
   }
   assert_eq!(h.plugin().message_cache_len(), MAX_CACHED_MESSAGES);

   let mut guild_emojis = Vec::new();
   for chunk in 0..5 {
      guild_emojis.clear();
      for j in 0..450 {
         let eid = 700_000_000_000_000_000u64 + (chunk * 450 + j) as u64;
         guild_emojis.push(format!(
            r#"{{"id":"{eid}","name":"em_{j}","animated":false}}"#
         ));
      }
      let payload = format!(r#"{{"emojis":[{}]}}"#, guild_emojis.join(","));
      h.dispatch_gateway(&gw_event("GUILD_UPDATE", &payload));
   }
   assert_eq!(h.plugin().guild_emoji_cache_len(), MAX_CACHED_GUILD_EMOJIS);

   let mut many = Vec::new();
   for i in 0..25 {
      let eid = 800_000_000_000_000_000u64 + i as u64;
      many.push(format!("<:m_{i}:{eid}>"));
   }
   let mut extracted = Vec::new();
   extract_custom_emojis_from_content(&many.join(" "), &mut extracted);
   assert_eq!(extracted.len(), MAX_EMOJIS_PER_MESSAGE);
}

#[test]
fn reaction_remove_and_partial_update_keep_content_and_reactions_distinct() {
   let mut h = TestHarnessV2::<CopyEmojiMarkdown>::new();
   h.enable().unwrap();

   // `reactions: null` deserializes as None (not Some([])).
   let null_msg: crate::cache::MessagePayload =
      serde_json::from_str(r#"{"id":"900000000000000009","content":"hi","reactions":null}"#)
         .unwrap();
   assert!(null_msg.reactions.is_none());
   let empty_msg: crate::cache::MessagePayload =
      serde_json::from_str(r#"{"id":"900000000000000009","content":"hi","reactions":[]}"#).unwrap();
   assert_eq!(empty_msg.reactions.as_ref().map(Vec::len), Some(0));

   let mid = "900000000000000009";
   h.dispatch_gateway(&gw_event(
      "MESSAGE_CREATE",
      r#"{
            "id": "900000000000000009",
            "content": "hello <:shared:1026533070955872341>",
            "reactions": [
                {"emoji": {"id": "1026533070955872341", "name": "shared", "animated": false}},
                {"emoji": {"id": null, "name": "🔥"}}
            ]
        }"#,
   ));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap().len(), 2);

   // Removing the shared reaction must keep the identical emoji that lives in
   // `content`.
   h.dispatch_gateway(&gw_event(
        "MESSAGE_REACTION_REMOVE",
        r#"{"message_id":"900000000000000009","emoji":{"id":"1026533070955872341","name":"shared","animated":false}}"#,
    ));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap(), &[
      CachedEmoji::Custom {
         id:       "1026533070955872341".to_owned(),
         name:     "shared".to_owned(),
         animated: false,
      },
      CachedEmoji::Unicode {
         text: "🔥".to_owned(),
      },
   ]);

   // Editing content with `reactions` omitted preserves cached reactions.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_UPDATE",
      r#"{"id":"900000000000000009","content":"edited <:newone:1026533070955872342>"}"#,
   ));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap(), &[
      CachedEmoji::Custom {
         id:       "1026533070955872342".to_owned(),
         name:     "newone".to_owned(),
         animated: false,
      },
      CachedEmoji::Unicode {
         text: "🔥".to_owned(),
      },
   ]);

   // `reactions: null` on MESSAGE_UPDATE also preserves cached reactions.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_UPDATE",
      r#"{"id":"900000000000000009","content":"plain text","reactions":null}"#,
   ));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap(), &[
      CachedEmoji::Unicode {
         text: "🔥".to_owned(),
      }
   ]);

   // Explicit `reactions: []` clears cached reactions and drops the message
   // entry.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_UPDATE",
      r#"{"id":"900000000000000009","reactions":[]}"#,
   ));
   assert!(h.plugin().cached_emojis(mid).is_none());
}

#[test]
fn reaction_count_keeps_emoji_until_last_reactor_removes() {
   let mut h = TestHarnessV2::<CopyEmojiMarkdown>::new();
   h.enable().unwrap();

   let mid = "910000000000000001";
   let add_fire = r#"{"message_id":"910000000000000001","emoji":{"id":null,"name":"🔥"}}"#;
   for _ in 0..3 {
      h.dispatch_gateway(&gw_event("MESSAGE_REACTION_ADD", add_fire));
   }
   assert_eq!(h.plugin().cached_emojis(mid).unwrap().len(), 1);

   // 1 of 3 removes: emoji stays available.
   h.dispatch_gateway(&gw_event("MESSAGE_REACTION_REMOVE", add_fire));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap(), &[
      CachedEmoji::Unicode {
         text: "🔥".to_owned(),
      }
   ]);

   // 2 of 3 removes: emoji stays available.
   h.dispatch_gateway(&gw_event("MESSAGE_REACTION_REMOVE", add_fire));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap(), &[
      CachedEmoji::Unicode {
         text: "🔥".to_owned(),
      }
   ]);

   // 3 of 3 removes: count reaches 0, emoji evicted.
   h.dispatch_gateway(&gw_event("MESSAGE_REACTION_REMOVE", add_fire));
   assert!(h.plugin().cached_emojis(mid).is_none());

   // MESSAGE_REACTION_REMOVE_EMOJI evicts immediately regardless of count.
   for _ in 0..3 {
      h.dispatch_gateway(&gw_event("MESSAGE_REACTION_ADD", add_fire));
   }
   h.dispatch_gateway(&gw_event("MESSAGE_REACTION_REMOVE_EMOJI", add_fire));
   assert!(h.plugin().cached_emojis(mid).is_none());

   // MESSAGE_REACTION_REMOVE_ALL clears all reactions immediately while keeping
   // content emojis.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_CREATE",
      r#"{
          "id": "910000000000000002",
          "content": "hello <:keep:1026533070955872341>",
          "reactions": [
              {"emoji": {"id": null, "name": "🔥"}, "count": 5},
              {"emoji": {"id": null, "name": "👽"}, "count": 2}
          ]
      }"#,
   ));
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_REMOVE",
      r#"{"message_id":"910000000000000002","emoji":{"id":null,"name":"🔥"}}"#,
   ));
   assert_eq!(
      h.plugin()
         .cached_emojis("910000000000000002")
         .unwrap()
         .len(),
      3
   );
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_REMOVE_ALL",
      r#"{"message_id":"910000000000000002"}"#,
   ));
   assert_eq!(h.plugin().cached_emojis("910000000000000002").unwrap(), &[
      CachedEmoji::Custom {
         id:       "1026533070955872341".to_owned(),
         name:     "keep".to_owned(),
         animated: false,
      }
   ]);
}

#[test]
fn external_animated_reaction_remove_matches_partial_gateway_payloads() {
   let mut h = TestHarnessV2::<CopyEmojiMarkdown>::new();
   h.enable().unwrap();

   let mid = "920000000000000001";
   let ext_id = "987654321098765432";
   let expected = [CachedEmoji::Custom {
      id:       ext_id.to_owned(),
      name:     "ext_spin".to_owned(),
      animated: true,
   }];

   // External animated emoji is NOT in guild_emojis cache.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_CREATE",
      &format!(
         r#"{{"id":"{mid}","reactions":[{{"emoji":{{"id":"{ext_id}","name":"ext_spin","animated":true}},"count":2}}]}}"#
      ),
   ));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap(), &expected);

   // Partial add omitting `animated` increments count without duplicating.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_ADD",
      &format!(r#"{{"message_id":"{mid}","emoji":{{"id":"{ext_id}","name":"ext_spin"}}}}"#),
   ));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap(), &expected);

   // Partial remove omitting `animated` decrements 3 -> 2.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_REMOVE",
      &format!(r#"{{"message_id":"{mid}","emoji":{{"id":"{ext_id}","name":"ext_spin"}}}}"#),
   ));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap(), &expected);

   // Different snowflake ID does not decrement or evict.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_REMOVE",
      &format!(
         r#"{{"message_id":"{mid}","emoji":{{"id":"987654321098765433","name":"ext_spin"}}}}"#
      ),
   ));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap(), &expected);

   // Partial remove omitting `name` and `animated` decrements 2 -> 1.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_REMOVE",
      &format!(r#"{{"message_id":"{mid}","emoji":{{"id":"{ext_id}"}}}}"#),
   ));
   assert_eq!(h.plugin().cached_emojis(mid).unwrap(), &expected);

   // Final partial remove omitting `name` and `animated` decrements 1 -> 0 and
   // evicts.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_REMOVE",
      &format!(
         r#"{{"message_id":"{mid}","emoji":{{"id":"{ext_id}","name":null,"animated":null}}}}"#
      ),
   ));
   assert!(h.plugin().cached_emojis(mid).is_none());

   // MESSAGE_REACTION_REMOVE_EMOJI evicts with omitted `animated`.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_CREATE",
      &format!(
         r#"{{"id":"{mid}","reactions":[{{"emoji":{{"id":"{ext_id}","name":"ext_spin","animated":true}},"count":3}}]}}"#
      ),
   ));
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_REMOVE_EMOJI",
      &format!(r#"{{"message_id":"{mid}","emoji":{{"id":"{ext_id}","name":"ext_spin"}}}}"#),
   ));
   assert!(h.plugin().cached_emojis(mid).is_none());

   // MESSAGE_REACTION_REMOVE_EMOJI evicts with omitted `name` and `animated`.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_CREATE",
      &format!(
         r#"{{"id":"{mid}","reactions":[{{"emoji":{{"id":"{ext_id}","name":"ext_spin","animated":true}},"count":3}}]}}"#
      ),
   ));
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_REMOVE_EMOJI",
      &format!(r#"{{"message_id":"{mid}","emoji":{{"id":"{ext_id}"}}}}"#),
   ));
   assert!(h.plugin().cached_emojis(mid).is_none());

   // Invalid custom id must not fall back to matching a Unicode emoji by name.
   let unicode_mid = "920000000000000002";
   h.dispatch_gateway(&gw_event(
      "MESSAGE_CREATE",
      &format!(
         r#"{{"id":"{unicode_mid}","reactions":[{{"emoji":{{"id":null,"name":"🔥"}},"count":1}}]}}"#
      ),
   ));
   h.dispatch_gateway(&gw_event(
      "MESSAGE_REACTION_REMOVE",
      &format!(r#"{{"message_id":"{unicode_mid}","emoji":{{"id":"invalid","name":"🔥"}}}}"#),
   ));
   assert_eq!(h.plugin().cached_emojis(unicode_mid).unwrap(), &[
      CachedEmoji::Unicode {
         text: "🔥".to_owned(),
      }
   ]);
}
