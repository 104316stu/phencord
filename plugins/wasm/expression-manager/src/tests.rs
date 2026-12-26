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
   KeybindEvent,
   MenuKind,
   MenuTarget,
   PluginV2,
   SettingKind,
   SettingValue,
   StoreSnapshotEntry,
   ToastKind,
   testing::MockHostV2,
};
use serde_json::json;

use super::{
   CONFIRM_DELETE_CHORD,
   DELETE_CONFIRM_WINDOW_MS,
   EXPR_CMD_PANEL_ID,
   ExpressionKind,
   ExpressionManager,
   ITEM_CLONE_EMOJI,
   ITEM_COPY_LINK,
   ITEM_DELETE_EMOJI,
   ITEM_DELETE_STICKER,
   ITEM_DOWNLOAD,
   ITEM_OPEN_IMAGE,
   ITEM_RENAME_EMOJI,
   ITEM_RENAME_STICKER,
   MAX_EMOJIS_PER_GUILD,
   MAX_STICKERS_PER_GUILD,
   build_clone_emoji_cmd,
   build_delete_emoji_cmd,
   build_delete_sticker_cmd,
   build_list_guild_emojis_cmd,
   build_list_guild_stickers_cmd,
   build_rename_emoji_cmd,
   build_rename_sticker_cmd,
   derive_clone_emoji_name,
   parse_channel_guild_id,
   truncate_utf8,
   validate_emoji_name,
   validate_expression_cdn_url,
   validate_sticker_name,
   validate_sticker_tags,
};

const GUILD_ID: &str = "111111111111111111";
const OTHER_GUILD_ID: &str = "444444444444444444";
const CHANNEL_ID: &str = "555555555555555555";
const EMOJI_ID: &str = "222222222222222222";
const STICKER_ID: &str = "333333333333333333";

fn target(
   kind: MenuKind,
   guild_id: Option<&str>,
   url: Option<&str>,
   message_id: Option<&str>,
) -> MenuTarget {
   MenuTarget {
      kind,
      guild_id: guild_id.map(str::to_owned),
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

fn sample_guild_payload(guild_id: &str) -> String {
   json!({
      "id": guild_id,
      "emojis": [{
         "id": EMOJI_ID,
         "name": "Cool_Pepe",
         "animated": false
      }],
      "stickers": [{
         "id": STICKER_ID,
         "name": "Wave",
         "tags": "👋",
         "format_type": 1
      }]
   })
   .to_string()
}

#[test]
fn manifest_and_settings_are_honest_and_allowlisted() {
   let m = ExpressionManager::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "expressionManager");
   assert_eq!(m.base.name, "ExpressionManager");
   assert!(!m.base.description.to_ascii_lowercase().contains("recents"));
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Emotes", "Servers"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::IncomingMessage,
      Grant::Notifications,
      Grant::Time
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ContextMenus,
      GrantV2::OpenUrl,
      GrantV2::ClipboardWrite,
      GrantV2::DownloadsWrite,
      GrantV2::DiscordRestWrite,
      GrantV2::SettingsPanelSnapshot,
      GrantV2::Keybind,
      GrantV2::Navigation,
      GrantV2::DiscordStoreRead,
   ]);
   assert_eq!(m.gateway_events, vec![
      "READY",
      "GUILD_CREATE",
      "GUILD_UPDATE",
      "GUILD_DELETE"
   ]);
   for ev in &m.gateway_events {
      assert!(ALLOWED_GATEWAY_EVENTS.contains(&ev.as_str()));
   }
   assert_eq!(
      m.hooks,
      ImplementedHooks::GATEWAY_EVENT
         | ImplementedHooks::INCOMING_MESSAGE
         | ImplementedHooks::MENU_CONTRIBUTOR
         | ImplementedHooks::ASYNC_CALLBACKS
         | ImplementedHooks::KEYBIND
   );

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "editAndDelete",
      "stickerCopyAndOpen",
      "cloneGuildId",
      "cloneEmojiName",
      "renameValue",
      "stickerTagsValue",
   ]);
   assert!(!keys.contains(&"recents"));
   assert_eq!(m.base.settings[0].kind, SettingKind::Bool(true));
   assert_eq!(m.base.settings[1].kind, SettingKind::Bool(true));
}

#[test]
fn url_validator_accepts_cdn_and_media_hosts_and_rejects_spoofs() {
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

   let media_sticker = validate_expression_cdn_url(&format!(
      "https://MEDIA.DISCORDAPP.NET:443/stickers/{STICKER_ID}.png"
   ))
   .expect("valid media sticker");
   assert_eq!(media_sticker.kind, ExpressionKind::Sticker);
   assert_eq!(
      media_sticker.url,
      format!("https://media.discordapp.net/stickers/{STICKER_ID}.png")
   );

   for bad in [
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
   ] {
      assert!(
         validate_expression_cdn_url(&bad).is_none(),
         "should reject {bad}"
      );
   }
   assert_eq!(truncate_utf8("€€€", 4), "€");
}

#[test]
fn command_builders_and_validators_enforce_strict_bounds() {
   assert_eq!(validate_emoji_name("Cool_1"), Some("Cool_1"));
   assert_eq!(validate_emoji_name("a"), None);
   assert_eq!(validate_emoji_name("bad-name"), None);
   assert_eq!(validate_emoji_name(&"a".repeat(33)), None);
   assert_eq!(
      derive_clone_emoji_name(Some("my-emoji name"), EMOJI_ID),
      "my_emoji_name"
   );
   assert_eq!(
      derive_clone_emoji_name(Some("!"), EMOJI_ID),
      "emoji_22222222"
   );
   assert_eq!(derive_clone_emoji_name(None, "éééééa"), "emoji_clone");

   assert_eq!(validate_sticker_name("Wave Hello"), Some("Wave Hello"));
   assert_eq!(validate_sticker_name("x"), None);
   assert_eq!(validate_sticker_name("bad\u{202E}name"), None);
   assert_eq!(validate_sticker_tags("🎉"), Some("🎉"));
   assert_eq!(validate_sticker_tags(""), None);

   assert!(build_list_guild_emojis_cmd(GUILD_ID).is_some());
   assert!(build_list_guild_emojis_cmd("../bad").is_none());
   assert!(build_list_guild_stickers_cmd(GUILD_ID).is_some());
   assert!(
      build_clone_emoji_cmd(
         GUILD_ID,
         "Cool_1",
         &format!("https://cdn.discordapp.com/emojis/{EMOJI_ID}.png")
      )
      .is_some()
   );
   assert!(build_rename_emoji_cmd(GUILD_ID, EMOJI_ID, "New_1").is_some());
   assert!(build_rename_sticker_cmd(GUILD_ID, STICKER_ID, "Wave", "👋").is_some());
   assert!(build_delete_emoji_cmd(GUILD_ID, EMOJI_ID, 0).is_none());
   assert!(build_delete_emoji_cmd(GUILD_ID, EMOJI_ID, 9).is_some());
   assert!(build_delete_sticker_cmd(GUILD_ID, STICKER_ID, 0).is_none());
   assert!(build_delete_sticker_cmd(GUILD_ID, STICKER_ID, 9).is_some());
   assert_eq!(
      parse_channel_guild_id(&format!(
         r#"{{"id":"{CHANNEL_ID}","guild_id":"{GUILD_ID}"}}"#
      )),
      Some(GUILD_ID.to_owned())
   );
   assert_eq!(
      parse_channel_guild_id(&format!(r#"{{"id":"{CHANNEL_ID}","guild_id":null}}"#)),
      None
   );
}

#[test]
fn copy_open_download_and_dynamic_guild_clone_work_with_dev_mode_off() {
   let mut host = MockHostV2::for_plugin::<ExpressionManager>();
   let mut plugin = ExpressionManager::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");
   assert_eq!(host.menu_contributors, vec![
      MenuKind::Message,
      MenuKind::ExpressionPicker
   ]);
   assert!(plugin.pending_visible_req.is_none());

   // ExpressionPicker menu with Dev Mode OFF (`message_id = None`, `url =
   // Some(...)`).
   let emoji_url = format!("https://cdn.discordapp.com/emojis/{EMOJI_ID}.webp?size=96");
   let picker = target(MenuKind::ExpressionPicker, None, Some(&emoji_url), None);
   let items = plugin.build_menu_items(&mut CxV2::new(&mut host), &picker);
   let ids: Vec<&str> = items.iter().map(|i| i.item_id.as_str()).collect();
   assert_eq!(ids, vec![
      ITEM_COPY_LINK,
      ITEM_OPEN_IMAGE,
      ITEM_DOWNLOAD,
      ITEM_CLONE_EMOJI,
   ]);
   // A message nobody has read yields no items.
   let msg_menu = target(MenuKind::Message, None, Some(&emoji_url), None);
   assert!(
      plugin
         .build_menu_items(&mut CxV2::new(&mut host), &msg_menu)
         .is_empty()
   );

   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_COPY_LINK, &picker);
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_OPEN_IMAGE, &picker);
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_DOWNLOAD, &picker);
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_CLONE_EMOJI, &picker);

   // Dynamic guild resolution runs on demand and targets the live guild.
   let vis_req = plugin.pending_visible_req.expect("visible channel request");
   plugin.on_visible_channel(&mut CxV2::new(&mut host), vis_req, Some(CHANNEL_ID));
   let store_req = plugin.pending_store_req.expect("store read request");
   plugin.on_store_response(
      &mut CxV2::new(&mut host),
      store_req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(format!(
            r#"{{"id":"{CHANNEL_ID}","guild_id":"{GUILD_ID}"}}"#
         )),
      }]),
   );
   assert_eq!(plugin.active_guild_id(), Some(GUILD_ID));
   let clone1: serde_json::Value =
      serde_json::from_str(host.panel_snapshots.get(EXPR_CMD_PANEL_ID).unwrap()).unwrap();
   assert_eq!(clone1["op"], "create_guild_emoji");
   assert_eq!(clone1["guild_id"], GUILD_ID);

   // Switching from GUILD_ID to OTHER_GUILD_ID must clone into OTHER_GUILD_ID
   // (never reuse stale cached active_guild_id).
   host.panel_snapshots.clear();
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_CLONE_EMOJI, &picker);
   let vis_req2 = plugin.pending_visible_req.expect("second visible request");
   plugin.on_visible_channel(&mut CxV2::new(&mut host), vis_req2, Some(CHANNEL_ID));
   let store_req2 = plugin.pending_store_req.expect("second store request");
   plugin.on_store_response(
      &mut CxV2::new(&mut host),
      store_req2,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(format!(
            r#"{{"id":"{CHANNEL_ID}","guild_id":"{OTHER_GUILD_ID}"}}"#
         )),
      }]),
   );
   let clone2: serde_json::Value =
      serde_json::from_str(host.panel_snapshots.get(EXPR_CMD_PANEL_ID).unwrap()).unwrap();
   assert_eq!(clone2["op"], "create_guild_emoji");
   assert_eq!(clone2["guild_id"], OTHER_GUILD_ID);

   // Switching to a DM clears active_guild_id and fails closed without cloning.
   host.panel_snapshots.clear();
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_CLONE_EMOJI, &picker);
   let vis_req3 = plugin.pending_visible_req.expect("third visible request");
   plugin.on_visible_channel(&mut CxV2::new(&mut host), vis_req3, None);
   assert_eq!(plugin.active_guild_id(), None);
   assert!(!host.panel_snapshots.contains_key(EXPR_CMD_PANEL_ID));

   assert_eq!(host.clipboard_writes, vec![emoji_url.clone()]);
   assert_eq!(host.open_urls, vec![emoji_url.clone()]);
   assert_eq!(host.saved_attachments.len(), 1);
   assert_eq!(host.saved_attachments[0].1, emoji_url);
   assert_eq!(
      host.saved_attachments[0].2.as_deref(),
      Some(format!("emoji_{EMOJI_ID}.webp").as_str())
   );
}

#[test]
fn rename_and_two_step_delete_work_for_cached_guild_emoji_and_sticker() {
   let mut host = MockHostV2::for_plugin::<ExpressionManager>();
   host.v1.set_string("renameValue", "Updated_Name");
   let mut plugin = ExpressionManager::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");
   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw("GUILD_CREATE", &sample_guild_payload(GUILD_ID)),
   );

   // Emoji items include rename/delete/clone; sticker items exclude clone.
   let emoji_target = target(MenuKind::ExpressionPicker, None, None, Some(EMOJI_ID));
   let emoji_ids: Vec<String> = plugin
      .build_menu_items(&mut CxV2::new(&mut host), &emoji_target)
      .into_iter()
      .map(|i| i.item_id)
      .collect();
   assert!(emoji_ids.contains(&ITEM_CLONE_EMOJI.to_owned()));
   assert!(emoji_ids.contains(&ITEM_RENAME_EMOJI.to_owned()));
   assert!(emoji_ids.contains(&ITEM_DELETE_EMOJI.to_owned()));

   let sticker_target = target(MenuKind::ExpressionPicker, None, None, Some(STICKER_ID));
   let sticker_ids: Vec<String> = plugin
      .build_menu_items(&mut CxV2::new(&mut host), &sticker_target)
      .into_iter()
      .map(|i| i.item_id)
      .collect();
   assert!(!sticker_ids.contains(&ITEM_CLONE_EMOJI.to_owned()));
   assert!(sticker_ids.contains(&ITEM_RENAME_STICKER.to_owned()));
   assert!(sticker_ids.contains(&ITEM_DELETE_STICKER.to_owned()));

   // Rename emoji.
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_RENAME_EMOJI, &emoji_target);
   let rename_e: serde_json::Value =
      serde_json::from_str(host.panel_snapshots.get(EXPR_CMD_PANEL_ID).unwrap()).unwrap();
   assert_eq!(
      rename_e,
      json!({
         "op": "rename_guild_emoji",
         "guild_id": GUILD_ID,
         "emoji_id": EMOJI_ID,
         "name": "Updated_Name",
      })
   );

   // Rename sticker falls back to cached sticker `tags`.
   plugin.on_menu_click(
      &mut CxV2::new(&mut host),
      ITEM_RENAME_STICKER,
      &sticker_target,
   );
   let rename_s: serde_json::Value =
      serde_json::from_str(host.panel_snapshots.get(EXPR_CMD_PANEL_ID).unwrap()).unwrap();
   assert_eq!(
      rename_s,
      json!({
         "op": "rename_guild_sticker",
         "guild_id": GUILD_ID,
         "sticker_id": STICKER_ID,
         "name": "Updated_Name",
         "tags": "👋",
      })
   );

   // Arm delete emoji -> registers confirm keybind -> confirms with
   // GestureToken.
   host.v1.now_ms = 1_000;
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_DELETE_EMOJI, &emoji_target);
   assert_eq!(host.keybinds, vec![CONFIRM_DELETE_CHORD]);
   assert!(plugin.pending_delete().is_some());

   host.v1.now_ms = 1_500;
   plugin.on_keybind(&mut CxV2::new(&mut host), &KeybindEvent {
      chord:         CONFIRM_DELETE_CHORD,
      gesture_token: 42,
   });
   assert!(plugin.pending_delete().is_none());
   assert!(host.keybinds.is_empty());
   let del_e: serde_json::Value =
      serde_json::from_str(host.panel_snapshots.get(EXPR_CMD_PANEL_ID).unwrap()).unwrap();
   assert_eq!(
      del_e,
      json!({
         "op": "delete_guild_emoji",
         "guild_id": GUILD_ID,
         "emoji_id": EMOJI_ID,
         "gesture_token": 42,
      })
   );

   // Expired confirmation drops delete without publishing a command.
   host.panel_snapshots.clear();
   host.v1.now_ms = 2_000;
   plugin.on_menu_click(
      &mut CxV2::new(&mut host),
      ITEM_DELETE_STICKER,
      &sticker_target,
   );
   host.v1.now_ms = 2_000 + DELETE_CONFIRM_WINDOW_MS + 1;
   plugin.on_keybind(&mut CxV2::new(&mut host), &KeybindEvent {
      chord:         CONFIRM_DELETE_CHORD,
      gesture_token: 99,
   });
   assert!(!host.panel_snapshots.contains_key(EXPR_CMD_PANEL_ID));
   assert!(host.keybinds.is_empty());
   assert!(
      host
         .typed_toasts
         .last()
         .is_some_and(|(msg, kind)| *kind == ToastKind::Failure && msg.contains("expired"))
   );
   // Disabling `editAndDelete` while a delete is armed must disarm
   // `pending_delete`, unregister keybinds, and ignore subsequent chords.
   host.panel_snapshots.clear();
   host.v1.now_ms = 3_000;
   plugin.on_menu_click(
      &mut CxV2::new(&mut host),
      ITEM_DELETE_STICKER,
      &sticker_target,
   );
   assert!(plugin.pending_delete().is_some());
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "editAndDelete",
      &SettingValue::Bool(false),
   );
   assert!(plugin.pending_delete().is_none());
   assert!(host.keybinds.is_empty());
   host.v1.now_ms = 3_500;
   plugin.on_keybind(&mut CxV2::new(&mut host), &KeybindEvent {
      chord:         CONFIRM_DELETE_CHORD,
      gesture_token: 77,
   });
   assert!(!host.panel_snapshots.contains_key(EXPR_CMD_PANEL_ID));

   // Sticker tags > 64 bytes survive GUILD_CREATE decode and empty
   // stickerTagsValue rename fallback without truncation.
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "editAndDelete",
      &SettingValue::Bool(true),
   );
   let long_tags = "wave ".repeat(24).trim_end().to_owned(); // > 100 bytes
   assert!(long_tags.len() > 64 && long_tags.len() <= 800);
   let long_sticker_payload = json!({
      "id": GUILD_ID,
      "emojis": [],
      "stickers": [{
         "id": STICKER_ID,
         "name": "WaveLong",
         "tags": long_tags,
         "format_type": 1
      }]
   })
   .to_string();
   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw("GUILD_CREATE", &long_sticker_payload),
   );
   plugin.on_menu_click(
      &mut CxV2::new(&mut host),
      ITEM_RENAME_STICKER,
      &sticker_target,
   );
   let rename_long: serde_json::Value =
      serde_json::from_str(host.panel_snapshots.get(EXPR_CMD_PANEL_ID).unwrap()).unwrap();
   assert_eq!(rename_long["tags"], long_tags);
}

#[test]
fn sticker_copy_toggle_cache_limits_and_disable_cleanup() {
   let mut host = MockHostV2::for_plugin::<ExpressionManager>();
   let mut plugin = ExpressionManager::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   let mut emojis = Vec::new();
   for i in 0..(MAX_EMOJIS_PER_GUILD + 10) {
      emojis.push(format!(
         r#"{{"id":"{}","name":"e{i}"}}"#,
         700_000_000_000_000_000u64 + i as u64
      ));
   }
   let mut stickers = Vec::new();
   for i in 0..(MAX_STICKERS_PER_GUILD + 5) {
      stickers.push(format!(
         r#"{{"id":"{}","name":"s{i}","format_type":1}}"#,
         800_000_000_000_000_000u64 + i as u64
      ));
   }
   let huge = format!(
      r#"{{"id":"{GUILD_ID}","emojis":[{}],"stickers":[{}]}}"#,
      emojis.join(","),
      stickers.join(",")
   );
   plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("GUILD_CREATE", &huge));
   assert_eq!(
      plugin.cached_expression_count(),
      MAX_EMOJIS_PER_GUILD + MAX_STICKERS_PER_GUILD
   );

   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "stickerCopyAndOpen",
      &SettingValue::Bool(false),
   );
   let sticker_url = format!("https://cdn.discordapp.com/stickers/{STICKER_ID}.png");
   let st_target = target(MenuKind::ExpressionPicker, None, Some(&sticker_url), None);
   let ids: Vec<String> = plugin
      .build_menu_items(&mut CxV2::new(&mut host), &st_target)
      .into_iter()
      .map(|i| i.item_id)
      .collect();
   assert_eq!(ids, vec![ITEM_DOWNLOAD]);

   plugin.disable_v2(&mut CxV2::new(&mut host));
   assert!(!plugin.is_enabled());
   assert_eq!(plugin.cached_expression_count(), 0);
   assert!(plugin.pending_delete().is_none());
   assert!(host.menu_contributors.is_empty());
}

#[test]
fn enable_denied_without_context_menus_grant() {
   let mut host = MockHostV2::empty();
   let mut plugin = ExpressionManager::default();
   assert!(plugin.enable_v2(&mut CxV2::new(&mut host)).is_err());
   assert!(!plugin.is_enabled());
}

#[test]
fn superseded_clone_and_edit_disable_cancel_pending_requests() {
   let mut host = MockHostV2::for_plugin::<ExpressionManager>();
   let mut plugin = ExpressionManager::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   let url1 = format!("https://cdn.discordapp.com/emojis/{EMOJI_ID}.webp?size=96");
   let url2 = format!("https://cdn.discordapp.com/emojis/{STICKER_ID}.webp?size=96");
   let p1 = target(MenuKind::ExpressionPicker, None, Some(&url1), None);
   let p2 = target(MenuKind::ExpressionPicker, None, Some(&url2), None);

   // Emoji 1 resolves visible channel and queues store read `s1` for Guild A.
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_CLONE_EMOJI, &p1);
   let vis1 = plugin.pending_visible_req.expect("vis1");
   plugin.on_visible_channel(&mut CxV2::new(&mut host), vis1, Some(CHANNEL_ID));
   let s1 = plugin.pending_store_req.expect("s1");

   // Clicking Clone on Emoji 2 before `s1` resolves cancels `s1`.
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_CLONE_EMOJI, &p2);
   assert!(host.cancelled_requests.contains(&s1));
   assert_eq!(plugin.pending_store_req, None);
   let vis2 = plugin.pending_visible_req.expect("vis2");
   assert_ne!(vis2, vis1);

   // Stale `s1` response from Guild A is ignored.
   plugin.on_store_response(
      &mut CxV2::new(&mut host),
      s1,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(format!(
            r#"{{"id":"{CHANNEL_ID}","guild_id":"{GUILD_ID}"}}"#
         )),
      }]),
   );
   assert!(!host.panel_snapshots.contains_key(EXPR_CMD_PANEL_ID));

   // `vis2` -> `s2` clones Emoji 2 into Guild B.
   plugin.on_visible_channel(&mut CxV2::new(&mut host), vis2, Some(CHANNEL_ID));
   let s2 = plugin.pending_store_req.expect("s2");
   plugin.on_store_response(
      &mut CxV2::new(&mut host),
      s2,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(format!(
            r#"{{"id":"{CHANNEL_ID}","guild_id":"{OTHER_GUILD_ID}"}}"#
         )),
      }]),
   );
   let clone2: serde_json::Value =
      serde_json::from_str(host.panel_snapshots.get(EXPR_CMD_PANEL_ID).unwrap()).unwrap();
   assert_eq!(clone2["guild_id"], OTHER_GUILD_ID);
   assert_eq!(clone2["image_url"], url2);

   // Repeated click while `pending_visible_req` is live cancels it.
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_CLONE_EMOJI, &p1);
   let vis3 = plugin.pending_visible_req.expect("vis3");
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_CLONE_EMOJI, &p2);
   assert!(host.cancelled_requests.contains(&vis3));
   let vis4 = plugin.pending_visible_req.expect("vis4");
   assert_ne!(vis4, vis3);

   // Disabling `editAndDelete` cancels pending visible request and clears
   // clone.
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "editAndDelete",
      &SettingValue::Bool(false),
   );
   assert!(host.cancelled_requests.contains(&vis4));
   assert_eq!(plugin.pending_visible_req, None);
   assert_eq!(plugin.pending_clone, None);

   // Re-enabling `editAndDelete` and disabling the plugin cancels
   // `pending_store_req`.
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "editAndDelete",
      &SettingValue::Bool(true),
   );
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_CLONE_EMOJI, &p1);
   let vis5 = plugin.pending_visible_req.expect("vis5");
   plugin.on_visible_channel(&mut CxV2::new(&mut host), vis5, Some(CHANNEL_ID));
   let s3 = plugin.pending_store_req.expect("s3");
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "editAndDelete",
      &SettingValue::Bool(false),
   );
   assert!(host.cancelled_requests.contains(&s3));
   assert_eq!(plugin.pending_store_req, None);

   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "editAndDelete",
      &SettingValue::Bool(true),
   );
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_CLONE_EMOJI, &p1);
   let vis6 = plugin.pending_visible_req.expect("vis6");
   plugin.on_visible_channel(&mut CxV2::new(&mut host), vis6, Some(CHANNEL_ID));
   let s4 = plugin.pending_store_req.expect("s4");
   plugin.disable_v2(&mut CxV2::new(&mut host));
   assert!(host.cancelled_requests.contains(&s4));
   assert_eq!(plugin.pending_store_req, None);
   assert_eq!(plugin.pending_clone, None);
}

#[test]
fn ready_event_seeds_guilds_emojis_and_stickers_with_bounds() {
   use super::{
      cache::MAX_CACHED_GUILDS,
      decode::parse_ready_guild_expressions,
   };

   let mut host = MockHostV2::for_plugin::<ExpressionManager>();
   host.v1.set_string("renameValue", "Ready_Name");
   let mut plugin = ExpressionManager::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   let unavail_guild_id = "666666666666666666";
   let unavail_emoji_id = "777777777777777777";
   let ready_payload = json!({
      "guilds": [
         null,
         {
            "id": unavail_guild_id,
            "unavailable": true,
            "emojis": [{
               "id": unavail_emoji_id,
               "name": "Hidden",
               "animated": false
            }]
         },
         {
            "id": GUILD_ID,
            "emojis": [{
               "id": EMOJI_ID,
               "name": "Ready_Pepe",
               "animated": true
            }],
            "stickers": []
         },
         {
            "properties": { "id": OTHER_GUILD_ID },
            "emojis": [],
            "stickers": [{
               "id": STICKER_ID,
               "name": "ReadyWave",
               "tags": "wave",
               "format_type": 1
            }]
         }
      ]
   })
   .to_string();

   plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("READY", &ready_payload));
   assert_eq!(plugin.cached_guild_count(), 2);
   assert_eq!(plugin.cached_expression_count(), 2);
   assert!(plugin.cached_expression(unavail_emoji_id).is_none());

   // Unavailable guild emoji does not gain Rename/Delete menu items.
   let unavail_target = target(
      MenuKind::ExpressionPicker,
      None,
      None,
      Some(unavail_emoji_id),
   );
   assert!(
      plugin
         .build_menu_items(&mut CxV2::new(&mut host), &unavail_target)
         .is_empty()
   );

   // Emoji from first READY guild resolves immediately (both message_id-only
   // and URL targets) and exposes Rename + Delete.
   let emoji_url = format!("https://cdn.discordapp.com/emojis/{EMOJI_ID}.gif");
   for emoji_target in [
      target(MenuKind::ExpressionPicker, None, None, Some(EMOJI_ID)),
      target(
         MenuKind::ExpressionPicker,
         None,
         Some(&emoji_url),
         Some(EMOJI_ID),
      ),
   ] {
      let ids: Vec<String> = plugin
         .build_menu_items(&mut CxV2::new(&mut host), &emoji_target)
         .into_iter()
         .map(|i| i.item_id)
         .collect();
      assert!(ids.contains(&ITEM_CLONE_EMOJI.to_owned()));
      assert!(ids.contains(&ITEM_RENAME_EMOJI.to_owned()));
      assert!(ids.contains(&ITEM_DELETE_EMOJI.to_owned()));
   }

   // Sticker from second READY guild resolves immediately (both message_id-only
   // and URL targets) and exposes Rename + Delete.
   let sticker_url = format!("https://cdn.discordapp.com/stickers/{STICKER_ID}.png");
   for sticker_target in [
      target(MenuKind::ExpressionPicker, None, None, Some(STICKER_ID)),
      target(
         MenuKind::ExpressionPicker,
         None,
         Some(&sticker_url),
         Some(STICKER_ID),
      ),
   ] {
      let ids: Vec<String> = plugin
         .build_menu_items(&mut CxV2::new(&mut host), &sticker_target)
         .into_iter()
         .map(|i| i.item_id)
         .collect();
      assert!(ids.contains(&ITEM_RENAME_STICKER.to_owned()));
      assert!(ids.contains(&ITEM_DELETE_STICKER.to_owned()));
   }

   // Rename and Delete actions target the guild IDs seeded from READY.
   let emoji_target = target(MenuKind::ExpressionPicker, None, None, Some(EMOJI_ID));
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_RENAME_EMOJI, &emoji_target);
   let rename_e: serde_json::Value =
      serde_json::from_str(host.panel_snapshots.get(EXPR_CMD_PANEL_ID).unwrap()).unwrap();
   assert_eq!(
      rename_e,
      json!({
         "op": "rename_guild_emoji",
         "guild_id": GUILD_ID,
         "emoji_id": EMOJI_ID,
         "name": "Ready_Name",
      })
   );

   let sticker_target = target(MenuKind::ExpressionPicker, None, None, Some(STICKER_ID));
   plugin.on_menu_click(
      &mut CxV2::new(&mut host),
      ITEM_RENAME_STICKER,
      &sticker_target,
   );
   let rename_s: serde_json::Value =
      serde_json::from_str(host.panel_snapshots.get(EXPR_CMD_PANEL_ID).unwrap()).unwrap();
   assert_eq!(
      rename_s,
      json!({
         "op": "rename_guild_sticker",
         "guild_id": OTHER_GUILD_ID,
         "sticker_id": STICKER_ID,
         "name": "Ready_Name",
         "tags": "wave",
      })
   );

   host.v1.now_ms = 5_000;
   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_DELETE_EMOJI, &emoji_target);
   let pending = plugin.pending_delete().expect("armed delete from READY");
   assert_eq!(pending.guild_id, GUILD_ID);
   assert_eq!(pending.id, EMOJI_ID);
   assert_eq!(pending.kind, ExpressionKind::Emoji);

   // Malformed READY leaves existing cache intact.
   plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("READY", "{not valid json"));
   assert_eq!(plugin.cached_guild_count(), 2);
   assert_eq!(plugin.cached_expression_count(), 2);

   // Guild count in READY decoder and cache is capped at MAX_CACHED_GUILDS.
   let many_guilds: Vec<String> = (0..(MAX_CACHED_GUILDS + 10))
      .map(|i| {
         format!(
            r#"{{"id":"{}","emojis":[{{"id":"{}","name":"e{i}"}}]}}"#,
            900_000_000_000_000_000u64 + i as u64,
            910_000_000_000_000_000u64 + i as u64
         )
      })
      .collect();
   let huge_ready = format!(r#"{{"guilds":[{}]}}"#, many_guilds.join(","));
   assert_eq!(
      parse_ready_guild_expressions(&huge_ready).len(),
      MAX_CACHED_GUILDS
   );
   plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("READY", &huge_ready));
   assert_eq!(plugin.cached_guild_count(), MAX_CACHED_GUILDS);
   assert_eq!(plugin.cached_expression_count(), MAX_CACHED_GUILDS);
}
