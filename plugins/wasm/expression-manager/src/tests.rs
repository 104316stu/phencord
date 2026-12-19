//! Unit tests for `ExpressionManager`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   ABI_VERSION_V2,
   ALLOWED_GATEWAY_EVENTS,
   CxV2,
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   MenuKind,
   MenuTarget,
   PluginV2,
   SettingKind,
   SettingValue,
   ToastKind,
   testing::MockHostV2,
};

use super::{
   ExpressionKind,
   ExpressionManager,
   ITEM_COPY_LINK,
   ITEM_DOWNLOAD,
   ITEM_OPEN_IMAGE,
   MAX_EMOJIS_PER_GUILD,
   MAX_STICKERS_PER_GUILD,
   truncate_utf8,
   validate_expression_cdn_url,
};

const GUILD_ID: &str = "111111111111111111";
const EMOJI_ID: &str = "222222222222222222";
const STICKER_ID: &str = "333333333333333333";

fn target(kind: MenuKind, url: Option<&str>, message_id: Option<&str>) -> MenuTarget {
   MenuTarget {
      kind,
      guild_id: Some(GUILD_ID.to_owned()),
      channel_id: None,
      message_id: message_id.map(str::to_owned),
      user_id: None,
      role_id: None,
      query_text: None,
      url: url.map(str::to_owned),
   }
}

fn gw(name: &str, payload: &str) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_owned(),
      current_user_id: None,
   }
}

#[test]
fn manifest_and_settings_match_catalog_and_allowlist() {
   let m = ExpressionManager::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "expressionManager");
   assert_eq!(m.base.name, "ExpressionManager");
   assert_eq!(
      m.base.description,
      "Clone Emotes & Stickers. Adds context menu options to quickly clone, edit, or delete them. Also adds Copy & Save options for stickers"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Emotes", "Servers"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::Notifications]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ContextMenus,
      GrantV2::OpenUrl,
      GrantV2::ClipboardWrite,
      GrantV2::DownloadsWrite,
   ]);
   assert_eq!(m.gateway_events, vec![
      "GUILD_CREATE",
      "GUILD_UPDATE",
      "GUILD_DELETE"
   ]);
   for ev in &m.gateway_events {
      assert!(ALLOWED_GATEWAY_EVENTS.contains(&ev.as_str()));
   }
   assert_eq!(
      m.hooks,
      ImplementedHooks::GATEWAY_EVENT | ImplementedHooks::MENU_CONTRIBUTOR
   );

   let s = &m.base.settings;
   assert_eq!(s.len(), 3);
   assert_eq!(s[0].key, "editAndDelete");
   assert_eq!(s[0].kind, SettingKind::Bool(true));
   assert!(!s[0].requires_restart);
   assert_eq!(s[1].key, "stickerCopyAndOpen");
   assert_eq!(s[1].kind, SettingKind::Bool(true));
   assert!(!s[1].requires_restart);
   assert_eq!(s[2].key, "recents");
   assert_eq!(s[2].kind, SettingKind::Bool(true));
   assert!(!s[2].requires_restart);
}

#[test]
fn url_validator_accepts_only_strict_discord_cdn_expressions() {
   let emoji = validate_expression_cdn_url(&format!(
      "https://cdn.discordapp.com/emojis/{EMOJI_ID}.webp?size=96&animated=true"
   ))
   .expect("valid emoji");
   assert_eq!(emoji.kind, ExpressionKind::Emoji);
   assert!(emoji.animated);
   assert_eq!(
      emoji.download_filename_hint(),
      format!("emoji_{EMOJI_ID}.webp")
   );

   let sticker = validate_expression_cdn_url(&format!(
      "https://CDN.DISCORDAPP.COM:443/stickers/{STICKER_ID}.png"
   ))
   .expect("valid sticker");
   assert_eq!(sticker.kind, ExpressionKind::Sticker);
   assert!(!sticker.animated);
   assert_eq!(
      sticker.url,
      format!("https://cdn.discordapp.com/stickers/{STICKER_ID}.png")
   );
   assert_eq!(
      sticker.download_filename_hint(),
      format!("sticker_{STICKER_ID}.png")
   );

   // Reject spoofed hosts, wrong schemes, traversal, bad ports, userinfo,
   // non-expression paths.
   for bad in [
      "aaa\u{20AC}\u{20AC}\u{20AC}".to_owned(),
      "http://evil.com/emoji.png".to_owned(),
      "https://".to_owned(),
      format!("http://cdn.discordapp.com/emojis/{EMOJI_ID}.png"),
      format!("https://evil.example/emojis/{EMOJI_ID}.png"),
      format!("https://cdn.discordapp.com.evil.example/emojis/{EMOJI_ID}.png"),
      format!("https://user@cdn.discordapp.com/emojis/{EMOJI_ID}.png"),
      format!("https://cdn.discordapp.com:8443/emojis/{EMOJI_ID}.png"),
      format!("https://cdn.discordapp.com/avatars/{EMOJI_ID}/hash.png"),
      format!("https://cdn.discordapp.com/emojis/../{EMOJI_ID}.png"),
      format!("https://cdn.discordapp.com/emojis/{EMOJI_ID}.svg"),
      "https://cdn.discordapp.com/emojis/12345.png".to_owned(),
      format!("https://cdn.discordapp.com/emojis/{EMOJI_ID}.png#frag"),
      format!("https://cdn.discordapp.com/emojis/{EMOJI_ID}.png\r\n"),
   ] {
      assert!(
         validate_expression_cdn_url(&bad).is_none(),
         "should reject {bad}"
      );
   }
}

#[test]
fn gateway_cache_indexes_updates_evicts_and_respects_bounds() {
   let mut host = MockHostV2::for_plugin::<ExpressionManager>();
   let mut plugin = ExpressionManager::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");
   assert_eq!(host.menu_contributors, vec![
      MenuKind::ExpressionPicker,
      MenuKind::Message
   ]);

   let create_payload = format!(
      r#"{{"id":"{GUILD_ID}","emojis":[{{"id":"{EMOJI_ID}","name":"wave","animated":true}}],"stickers":[{{"id":"{STICKER_ID}","name":"cat","format_type":4}}]}}"#
   );
   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw("GUILD_CREATE", &create_payload),
   );
   assert_eq!(plugin.cached_guild_count(), 1);
   assert_eq!(plugin.cached_expression_count(), 2);

   let em = plugin.cached_expression(EMOJI_ID).expect("cached emoji");
   assert_eq!(em.ext, "gif");
   assert!(em.animated);
   let st = plugin
      .cached_expression(STICKER_ID)
      .expect("cached sticker");
   assert_eq!(st.ext, "gif");
   assert!(st.animated);

   // Outage GUILD_DELETE preserves cache; permanent delete removes guild.
   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw(
         "GUILD_DELETE",
         &format!(r#"{{"id":"{GUILD_ID}","unavailable":true}}"#),
      ),
   );
   assert_eq!(plugin.cached_expression_count(), 2);

   // Oversized emoji/sticker lists are bounded and drained safely.
   let mut big_emojis = Vec::new();
   for i in 0..(MAX_EMOJIS_PER_GUILD + 30) {
      big_emojis.push(format!(
         r#"{{"id":"{}","name":"e{i}","animated":false}}"#,
         400_000_000_000_000_000u64 + i as u64
      ));
   }
   let mut big_stickers = Vec::new();
   for i in 0..(MAX_STICKERS_PER_GUILD + 20) {
      big_stickers.push(format!(
         r#"{{"id":"{}","name":"s{i}","format_type":1}}"#,
         500_000_000_000_000_000u64 + i as u64
      ));
   }
   let big_payload = format!(
      r#"{{"id":"{GUILD_ID}","emojis":[{}],"stickers":[{}]}}"#,
      big_emojis.join(","),
      big_stickers.join(",")
   );
   plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("GUILD_UPDATE", &big_payload));
   assert_eq!(
      plugin.cached_expression_count(),
      MAX_EMOJIS_PER_GUILD + MAX_STICKERS_PER_GUILD
   );

   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw(
         "GUILD_DELETE",
         &format!(r#"{{"id":"{GUILD_ID}","unavailable":false}}"#),
      ),
   );
   assert_eq!(plugin.cached_guild_count(), 0);
   assert_eq!(plugin.cached_expression_count(), 0);

   // Disable clears cache and unregisters menu contributors.
   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw("GUILD_CREATE", &create_payload),
   );
   plugin.disable_v2(&mut CxV2::new(&mut host));
   assert!(!plugin.is_enabled());
   assert_eq!(plugin.cached_expression_count(), 0);
   assert!(host.menu_contributors.is_empty());
}

#[test]
fn menu_items_and_actions_copy_open_download_and_respect_sticker_setting() {
   let mut host = MockHostV2::for_plugin::<ExpressionManager>();
   let mut plugin = ExpressionManager::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   let payload = format!(
      r#"{{"id":"{GUILD_ID}","emojis":[{{"id":"{EMOJI_ID}","name":"blob","animated":true}}],"stickers":[{{"id":"{STICKER_ID}","name":"hi","format_type":1}}]}}"#
   );
   plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("GUILD_CREATE", &payload));

   // Resolve via cache snowflake on ExpressionPicker without explicit URL.
   let picker_emoji = target(MenuKind::ExpressionPicker, None, Some(EMOJI_ID));
   let items = plugin.build_menu_items(&mut CxV2::new(&mut host), &picker_emoji);
   let ids: Vec<&str> = items.iter().map(|i| i.item_id.as_str()).collect();
   assert_eq!(ids, vec![ITEM_COPY_LINK, ITEM_OPEN_IMAGE, ITEM_DOWNLOAD]);

   let expected_emoji_url = format!("https://cdn.discordapp.com/emojis/{EMOJI_ID}.gif");
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_COPY_LINK, &picker_emoji);
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_OPEN_IMAGE, &picker_emoji);
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_DOWNLOAD, &picker_emoji);

   assert_eq!(host.clipboard_writes, vec![expected_emoji_url.clone()]);
   assert_eq!(host.open_urls, vec![expected_emoji_url.clone()]);
   assert_eq!(host.saved_attachments.len(), 1);
   assert_eq!(host.saved_attachments[0].1, expected_emoji_url);
   assert_eq!(
      host.saved_attachments[0].2.as_deref(),
      Some(format!("emoji_{EMOJI_ID}.gif").as_str())
   );
   assert_eq!(host.typed_toasts.len(), 3);
   assert!(
      host
         .typed_toasts
         .iter()
         .all(|(_, k)| *k == ToastKind::Success)
   );

   // Disabling stickerCopyAndOpen hides Copy/Open on stickers and blocks
   // spoofed clicks.
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "stickerCopyAndOpen",
      &SettingValue::Bool(false),
   );
   let sticker_url = format!("https://cdn.discordapp.com/stickers/{STICKER_ID}.png");
   let msg_sticker = target(MenuKind::Message, Some(&sticker_url), None);
   let s_items = plugin.build_menu_items(&mut CxV2::new(&mut host), &msg_sticker);
   assert_eq!(s_items.len(), 1);
   assert_eq!(s_items[0].item_id, ITEM_DOWNLOAD);

   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_COPY_LINK, &msg_sticker);
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_OPEN_IMAGE, &msg_sticker);
   assert_eq!(host.clipboard_writes.len(), 1);
   assert_eq!(host.open_urls.len(), 1);

   // Non-expression and unsafe URLs on Message context menu yield nothing and
   // block clicks.
   for bad_url in [
      "https://evil.example/emojis/222222222222222222.png",
      "http://evil.com/emoji.png",
   ] {
      let bad_msg = target(MenuKind::Message, Some(bad_url), None);
      assert!(
         plugin
            .build_menu_items(&mut CxV2::new(&mut host), &bad_msg)
            .is_empty()
      );
      let clips_before = host.clipboard_writes.len();
      let opens_before = host.open_urls.len();
      let saves_before = host.saved_attachments.len();
      let toasts_before = host.typed_toasts.len();
      plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_COPY_LINK, &bad_msg);
      plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_OPEN_IMAGE, &bad_msg);
      plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_DOWNLOAD, &bad_msg);
      assert_eq!(host.clipboard_writes.len(), clips_before);
      assert_eq!(host.open_urls.len(), opens_before);
      assert_eq!(host.saved_attachments.len(), saves_before);
      assert_eq!(host.typed_toasts.len(), toasts_before);
   }

   // UTF-8 truncation helper never splits multibyte chars.
   assert_eq!(truncate_utf8("éé", 3), "é");
}

#[test]
fn gateway_decoder_skips_null_entries_and_unexpected_seq_map_fields() {
   let mut host = MockHostV2::for_plugin::<ExpressionManager>();
   let mut plugin = ExpressionManager::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   let payload = format!(
      r#"{{"id":"{GUILD_ID}","unavailable":{{"nested":[1,2]}},"emojis":[null,{{"id":"{EMOJI_ID}","name":["x"],"animated":{{"a":1}}}}],"stickers":[null,{{"id":"{STICKER_ID}","name":{{"bad":true}},"format_type":[3]}}]}}"#
   );
   plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("GUILD_CREATE", &payload));
   assert_eq!(plugin.cached_guild_count(), 1);
   assert_eq!(plugin.cached_expression_count(), 2);

   let em = plugin.cached_expression(EMOJI_ID).expect("emoji kept");
   assert_eq!(em.name, None);
   assert!(!em.animated);
   let st = plugin.cached_expression(STICKER_ID).expect("sticker kept");
   assert_eq!(st.name, None);
   assert_eq!(st.ext, "png");
   assert!(!st.animated);

   // Unexpected negative/float scalars in bool/format fields also fall back
   // safely.
   let scalar_payload = format!(
      r#"{{"id":"{GUILD_ID}","unavailable":-1,"emojis":[{{"id":"{EMOJI_ID}","name":"ok","animated":1.5}}],"stickers":[{{"id":"{STICKER_ID}","name":"st","format_type":-2}}]}}"#
   );
   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw("GUILD_UPDATE", &scalar_payload),
   );
   let em2 = plugin.cached_expression(EMOJI_ID).expect("emoji updated");
   assert_eq!(em2.name.as_deref(), Some("ok"));
   assert!(!em2.animated);
   let st2 = plugin
      .cached_expression(STICKER_ID)
      .expect("sticker updated");
   assert_eq!(st2.ext, "png");
}

#[test]
fn cache_eviction_and_delete_preserve_shared_id_owned_by_newer_guild() {
   let mut host = MockHostV2::for_plugin::<ExpressionManager>();
   let mut plugin = ExpressionManager::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   let g1 = "600000000000000001";
   let g2 = "600000000000000002";
   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw(
         "GUILD_CREATE",
         &format!(
            r#"{{"id":"{g1}","emojis":[{{"id":"{EMOJI_ID}","name":"old","animated":false}}]}}"#
         ),
      ),
   );
   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw(
         "GUILD_CREATE",
         &format!(
            r#"{{"id":"{g2}","emojis":[{{"id":"{EMOJI_ID}","name":"new","animated":true}}]}}"#
         ),
      ),
   );
   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw(
         "GUILD_DELETE",
         &format!(r#"{{"id":"{g1}","unavailable":false}}"#),
      ),
   );
   let kept = plugin
      .cached_expression(EMOJI_ID)
      .expect("newer guild owns id");
   assert_eq!(kept.name.as_deref(), Some("new"));
   assert!(kept.animated);

   // Setting updates while disabled are ignored; re-enable reloads persisted
   // settings.
   plugin.disable_v2(&mut CxV2::new(&mut host));
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "stickerCopyAndOpen",
      &SettingValue::Bool(false),
   );
   assert!(plugin.sticker_copy_and_open);
   host.v1.set_bool("stickerCopyAndOpen", false);
   plugin
      .enable_v2(&mut CxV2::new(&mut host))
      .expect("re-enable");
   assert!(!plugin.sticker_copy_and_open);
}

#[test]
fn lottie_properties_id_and_guild_fifo_eviction() {
   let mut host = MockHostV2::for_plugin::<ExpressionManager>();
   let mut plugin = ExpressionManager::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   // Nested `properties.id` and Lottie sticker (`format_type: 3` -> `.json`).
   let first_gid = 600_000_000_000_000_000u64;
   let first_sid = 700_000_000_000_000_000u64;
   let nested = format!(
      r#"{{"properties":{{"id":"{first_gid}"}},"stickers":[{{"id":"{first_sid}","name":"lottie","format_type":3}}]}}"#
   );
   plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("GUILD_CREATE", &nested));
   let lottie = plugin
      .cached_expression(&first_sid.to_string())
      .expect("lottie sticker");
   assert_eq!(lottie.ext, "json");
   assert!(lottie.animated);

   // Inserting 64 more guilds evicts the oldest guild (MAX_CACHED_GUILDS = 64).
   for i in 1..=64u64 {
      let gid = first_gid + i;
      let eid = 800_000_000_000_000_000u64 + i;
      let ev = format!(r#"{{"id":"{gid}","emojis":[{{"id":"{eid}","name":"g{i}"}}]}}"#);
      plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("GUILD_CREATE", &ev));
   }
   assert_eq!(plugin.cached_guild_count(), 64);
   assert!(plugin.cached_expression(&first_sid.to_string()).is_none());
}

#[test]
fn enable_denied_without_context_menus_grant() {
   let mut host = MockHostV2::empty();
   let mut plugin = ExpressionManager::default();
   assert!(plugin.enable_v2(&mut CxV2::new(&mut host)).is_err());
   assert!(!plugin.is_enabled());
}
