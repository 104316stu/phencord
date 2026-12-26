//! Unit tests for `CopyFileContents` URL checks, row matching, UTF-8
//! validation, and clipboard flow.

#![forbid(unsafe_code)]

use phencord_sdk::{
   AttachmentPayload,
   Cx,
   CxV2,
   GetMessageRoute,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   Plugin,
   PluginV2,
   RestResponse,
   RestRoute,
   SettingReader,
   ToastKind,
   UiActionEvent,
   UiAncestorInfo,
   UiElement,
   UiIconButtonSpec,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
   testing::MockHost,
};
use serde_json::json;

use crate::{
   ACTION_COPY_FILE,
   CopyFileContents,
   MAX_COPY_FILE_BYTES,
   attachments::{
      AttachmentCache,
      MAX_ATTACHMENT_ID_BYTES,
      MAX_CACHE_TOTAL_BYTES,
      MAX_FILENAME_BYTES,
      MAX_PENDING_FETCH_BYTES,
      TextAttachmentMeta,
   },
   decode_copyable_text,
   is_valid_discord_cdn_url,
   match_attachment_for_row,
};

struct TestHostV2 {
   inner:      MockHost,
   ui_targets: Vec<UiTarget>,
   fetches:    Vec<(u64, String)>,
   copied:     Vec<String>,
   toasts:     Vec<(String, ToastKind)>,
   next_req:   u64,
   asked:      Vec<RestRoute>,
   cancelled:  Vec<u64>,
}

impl TestHostV2 {
   fn new() -> Self {
      Self {
         inner:      MockHost::for_plugin::<CopyFileContents>(),
         ui_targets: Vec::new(),
         fetches:    Vec::new(),
         copied:     Vec::new(),
         toasts:     Vec::new(),
         next_req:   1,
         asked:      Vec::new(),
         cancelled:  Vec::new(),
      }
   }
}

impl SettingReader for TestHostV2 {
   fn get_bool(&self, k: &str) -> Option<bool> {
      self.inner.get_bool(k)
   }
   fn get_string(&self, k: &str) -> Option<String> {
      self.inner.get_string(k)
   }
   fn get_number(&self, k: &str) -> Option<f64> {
      self.inner.get_number(k)
   }
}

impl HostApi for TestHostV2 {
   fn log(&mut self, l: phencord_sdk::LogLevel, m: &str) {
      self.inner.log(l, m);
   }
   fn now_ms(&mut self) -> Result<u64, HostError> {
      self.inner.now_ms()
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      self.inner.unix_ms()
   }
   fn store_get(&mut self, k: &str) -> Result<Option<String>, HostError> {
      self.inner.store_get(k)
   }
   fn store_set(&mut self, k: &str, v: &str) -> Result<(), HostError> {
      self.inner.store_set(k, v)
   }
   fn store_remove(&mut self, k: &str) -> Result<(), HostError> {
      self.inner.store_remove(k)
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      self.inner.store_clear()
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.current_user_id()
   }
   fn is_own_account(&mut self, u: &str) -> Result<bool, HostError> {
      self.inner.is_own_account(u)
   }
   fn is_foreign_user(&mut self, u: &str) -> Result<bool, HostError> {
      self.inner.is_foreign_user(u)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.active_channel_id()
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.active_guild_id()
   }
   fn emit_local_notice(&mut self, c: &str, b: &str) -> Result<(), HostError> {
      self.inner.emit_local_notice(c, b)
   }
   fn set_call_idle_policy(&mut self, d: bool, a: bool) -> Result<(), HostError> {
      self.inner.set_call_idle_policy(d, a)
   }
   fn set_notification_volume_scale(&mut self, s: Option<f32>) -> Result<(), HostError> {
      self.inner.set_notification_volume_scale(s)
   }
   fn set_volume_boost(&mut self, m: Option<f64>) -> Result<(), HostError> {
      self.inner.set_volume_boost(m)
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      self.inner.os_double_click_ms()
   }
   fn request_streamer_mode(&mut self, e: bool) -> Result<(), HostError> {
      self.inner.request_streamer_mode(e)
   }
   fn narrator_speak(&mut self, u: &phencord_sdk::NarratorUtterance) -> Result<(), HostError> {
      self.inner.narrator_speak(u)
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      self.inner.narrator_stop()
   }
   fn show_toast(&mut self, t: &str, b: &str) -> Result<(), HostError> {
      self.inner.show_toast(t, b)
   }
   fn upsert_badge(&mut self, b: &phencord_sdk::UiBadge) -> Result<(), HostError> {
      self.inner.upsert_badge(b)
   }
   fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.remove_badge(id)
   }
   fn upsert_panel_item(&mut self, i: &phencord_sdk::UiPanelItem) -> Result<(), HostError> {
      self.inner.upsert_panel_item(i)
   }
   fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.remove_panel_item(id)
   }
   fn register_menu_item(&mut self, i: &phencord_sdk::UiMenuItem) -> Result<(), HostError> {
      self.inner.register_menu_item(i)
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
   fn set_semantic_tokens(&mut self, t: &[phencord_sdk::ThemeToken]) -> Result<(), HostError> {
      self.inner.set_semantic_tokens(t)
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      self.inner.clear_semantic_tokens()
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      self.inner.request_refresh()
   }
}

impl HostApiV2 for TestHostV2 {
   fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
      self.ui_targets = targets.to_vec();
      Ok(())
   }
   fn rest_send(&mut self, route: &RestRoute) -> Result<u64, HostError> {
      self.asked.push(route.clone());
      Ok(self.asked.len() as u64)
   }
   fn cancel_request(&mut self, req_id: u64) -> Result<(), HostError> {
      self.cancelled.push(req_id);
      Ok(())
   }
   fn is_valid_attachment_url(&mut self, url: &str) -> bool {
      is_valid_discord_cdn_url(url)
   }
   fn fetch_attachment(&mut self, url: &str) -> Result<u64, HostError> {
      let id = self.next_req;
      self.next_req += 1;
      self.fetches.push((id, url.to_owned()));
      Ok(id)
   }
   fn copy_text(&mut self, text: &str) -> Result<bool, HostError> {
      self.copied.push(text.to_owned());
      Ok(true)
   }
   fn show_typed_toast(&mut self, body: &str, kind: ToastKind) -> Result<(), HostError> {
      self.toasts.push((body.to_owned(), kind));
      Ok(())
   }
}

fn icon_button(element: &UiElement) -> &UiIconButtonSpec {
   match element {
      UiElement::Row(row) => {
         assert_eq!(row.gap_px, Some(12.0), "as far apart as Discord's own");
         match row.children.as_slice() {
            [UiLeafElement::IconButton(spec), UiLeafElement::Text(_)] => spec,
            other => panic!("not one button, {other:?}"),
         }
      },
      other => panic!("not a row, {other:?}"),
   }
}

#[test]
fn copies_files_of_messages_from_before_it_was_on() {
   let message = 140_000_000_000_000_011u64;
   let mut host = TestHostV2::new();
   let mut plugin = CopyFileContents::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   // As Discord 2.0.102043 draws it, seen in a live window.
   let row = |part: &str| {
      UiNodeSnapshot {
         node_handle:        1,
         matched_target_idx: 0,
         id_name:            Some(format!("chat-row-{message}.3.0.0.0.0.{part}")),
         id_number:          None,
         automation_id:      None,
         label:              Some("Plaintext file preview controls".to_owned()),
         child_count:        6,
         background_rgba:    None,
         view_id:            None,
         nearest_id:         None,
         ancestors:          vec![UiAncestorInfo {
            id_name:       Some("msg".to_owned()),
            id_number:     Some(message),
            automation_id: Some(format!("chat-messages-130000000000000007-{message}")),
            label:         None,
         }],
      }
   };
   for other in ["ktext-1.0", "ktext-1.1.0", "r0", "1.1"] {
      let ops = plugin.on_ui(&mut CxV2::new(&mut host), &row(other));
      assert!(ops.is_empty(), "a button in {other}");
   }
   let ops = plugin.on_ui(&mut CxV2::new(&mut host), &row("ktext-1.1"));
   let [UiOp::InsertElement(ins)] = ops.as_slice() else {
      panic!("no button, {ops:?}");
   };
   assert_eq!(ins.index, 3, "the buttons of Discord come after it");
   let spec = icon_button(&ins.element);
   let click = UiActionEvent {
      action_id:    spec.action_id.clone(),
      target_id:    spec.target_id.clone(),
      payload_json: spec.payload_json.clone(),
   };
   plugin.handle_ui_action(&mut CxV2::new(&mut host), &click);
   assert_eq!(host.asked, vec![RestRoute::GetMessage(GetMessageRoute {
      channel_id: "130000000000000007".to_owned(),
      message_id: message.to_string(),
   })]);
   let file = |name: &str| {
      json!({
          "id": "150000000000000011", "filename": name, "content_type": "text/plain", "size": 64,
          "url": format!("https://cdn.discordapp.com/attachments/1/2/{name}")
      })
   };
   let answer = RestResponse {
      status_code: 200,
      body_json:   json!({
          "id": message.to_string(), "attachments": [file("one.txt"), file("two.txt")]
      })
      .to_string(),
   };
   plugin.on_rest_response(&mut CxV2::new(&mut host), 1, Ok(&answer));
   assert!(matches!(host.fetches.as_slice(), [(_, url)] if url.ends_with("/two.txt")));
   assert!(host.toasts.is_empty());

   // Nobody waits for the answer of a plugin that is off.
   plugin.apply_disable(&mut CxV2::new(&mut host));
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   plugin.handle_ui_action(&mut CxV2::new(&mut host), &click);
   plugin.apply_disable(&mut CxV2::new(&mut host));
   assert_eq!(host.cancelled, vec![2]);
}

#[test]
fn says_so_when_an_old_message_gives_no_file() {
   let message = 140_000_000_000_000_011u64;
   let gone = RestResponse {
      status_code: 404,
      body_json:   "{}".to_owned(),
   };
   let without_files = RestResponse {
      status_code: 200,
      body_json:   json!({ "id": message.to_string(), "attachments": [] }).to_string(),
   };
   for answer in [Err(HostError::Unavailable), Ok(&gone), Ok(&without_files)] {
      let mut host = TestHostV2::new();
      let mut plugin = CopyFileContents::default();
      plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
      plugin.handle_ui_action(&mut CxV2::new(&mut host), &UiActionEvent {
         action_id:    ACTION_COPY_FILE.to_owned(),
         target_id:    Some(message.to_string()),
         payload_json: Some("1@130000000000000007".to_owned()),
      });
      assert!(host.toasts.is_empty());
      plugin.on_rest_response(&mut CxV2::new(&mut host), 1, answer);
      assert!(matches!(host.toasts.as_slice(), [(_, ToastKind::Failure)]));
      assert!(host.fetches.is_empty());
   }
}

#[test]
fn button_fetches_validates_utf8_copies_and_toasts() {
   let m = <CopyFileContents as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "copyFileContents");
   assert_eq!(m.base.needs, vec![
      Grant::IncomingMessage,
      Grant::Notifications,
      Grant::UiSurface
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::AttachmentFetch,
      GrantV2::ClipboardWrite,
      GrantV2::DiscordRestRead
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::INCOMING_MESSAGE
         | ImplementedHooks::UI_LAYOUT
         | ImplementedHooks::UI_ACTION
         | ImplementedHooks::ASYNC_CALLBACKS
   );

   let mut host = TestHostV2::new();
   let mut plugin = CopyFileContents::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert_eq!(host.ui_targets.len(), 1);

   let img_only = json!({
       "id": "140000000000000010",
       "attachments": [{
           "id": "150000000000000010",
           "filename": "photo.png",
           "content_type": "image/png",
           "size": 1200,
           "url": "https://cdn.discordapp.com/attachments/1/10/photo.png"
       }]
   })
   .to_string();
   assert_eq!(
      plugin.on_incoming_message(&mut Cx::new(&mut host), &img_only),
      Verdict::Pass
   );
   assert!(plugin.cached_attachments(140000000000000010).is_none());

   let text_msg = json!({
        "id": "140000000000000011",
        "attachments": [
            {
                "id": "150000000000000011",
                "filename": "notes.txt",
                "content_type": "text/plain; charset=utf-8",
                "size": 64,
                "url": "https://cdn.discordapp.com/attachments/130000000000000002/150000000000000011/notes.txt"
            },
            {
                "id": "150000000000000012",
                "filename": "huge.log",
                "content_type": "text/plain",
                "size": (MAX_COPY_FILE_BYTES as u64) + 10,
                "url": "https://cdn.discordapp.com/attachments/130000000000000002/150000000000000012/huge.log"
            }
        ]
    })
    .to_string();
   plugin.on_incoming_message(&mut Cx::new(&mut host), &text_msg);
   let cached = plugin.cached_attachments(140000000000000011).unwrap();
   assert_eq!(cached.len(), 2);
   assert_eq!(
      match_attachment_for_row(cached, Some("chat-row-150000000000000012")).map(|(i, _)| i),
      Some(1)
   );
   assert_eq!(
      match_attachment_for_row(cached, Some("chat-row-140000000000000011-0")).map(|(i, _)| i),
      Some(0)
   );
   assert_eq!(
      match_attachment_for_row(
         cached,
         Some("chat-row-140000000000000011.3.0.0.0.0.ktext-0.1")
      )
      .map(|(i, _)| i),
      Some(0)
   );
   assert!(
      match_attachment_for_row(
         cached,
         Some("chat-row-140000000000000011.3.0.0.0.0.ktext-0.0")
      )
      .is_none()
   );
   assert!(
      match_attachment_for_row(
         cached,
         Some("chat-row-140000000000000011.2.0.0.kembed-0.1.0.r3")
      )
      .is_none()
   );
   assert!(
      match_attachment_for_row(cached, Some("chat-row-140000000000000011.1.0.0.0.r1")).is_none()
   );

   let btn = plugin
      .copy_button_for(
         140000000000000011,
         Some("chat-row-140000000000000011-0"),
         None,
      )
      .expect("copy button");
   let spec = icon_button(&btn);
   assert_eq!(
      (spec.icon_name.as_str(), spec.action_id.as_str()),
      ("Copy", ACTION_COPY_FILE)
   );

   plugin.handle_ui_action(&mut CxV2::new(&mut host), &UiActionEvent {
      action_id:    ACTION_COPY_FILE.to_owned(),
      target_id:    Some("140000000000000011".to_owned()),
      payload_json: Some("0".to_owned()),
   });
   let (req_id, url) = host.fetches.remove(0);
   assert!(url.ends_with("/notes.txt"));
   plugin.on_attachment_response(
      &mut CxV2::new(&mut host),
      req_id,
      Ok(&AttachmentPayload {
         content_type: Some("text/plain; charset=utf-8".to_owned()),
         bytes:        b"Lab text file\nsecond line\n".to_vec(),
      }),
   );
   assert_eq!(host.copied, vec!["Lab text file\nsecond line\n".to_owned()]);
   assert!(
      host
         .toasts
         .iter()
         .any(|(b, k)| b == "Copied notes.txt" && *k == ToastKind::Success)
   );

   // Oversized file rejected before network fetch.
   plugin.handle_ui_action(&mut CxV2::new(&mut host), &UiActionEvent {
      action_id:    ACTION_COPY_FILE.to_owned(),
      target_id:    Some("140000000000000011".to_owned()),
      payload_json: Some("1".to_owned()),
   });
   assert!(host.fetches.is_empty());
   assert!(host.toasts.iter().any(|(b, _)| b.contains("too large")));

   assert!(decode_copyable_text(&vec![b'a'; MAX_COPY_FILE_BYTES + 1]).is_err());
   assert!(decode_copyable_text(&[0xFF, 0xFE, 0xFD]).is_err());

   plugin.apply_disable(&mut CxV2::new(&mut host));
   assert!(plugin.cached_attachments(140000000000000011).is_none());
   assert!(host.ui_targets.is_empty());
}

#[test]
fn hardens_urls_row_matching_and_omitted_size() {
   let mut host = TestHostV2::new();
   let mut plugin = CopyFileContents::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   for bad_url in [
      "https://evil.example.com/attachments/1/2/evil.txt",
      "http://cdn.discordapp.com/attachments/1/2/a.txt",
      "https://user@cdn.discordapp.com/attachments/1/2/a.txt",
      "https://cdn.discordapp.com:8443/attachments/1/2/a.txt",
      "https://cdn.discordapp.com./attachments/1/2/a.txt",
      "https://media.discordapp.net./attachments/1/2/a.txt",
   ] {
      assert!(!is_valid_discord_cdn_url(bad_url), "{bad_url}");
   }

   let missing_size = json!({
        "id": "140000000000000022",
        "attachments": [{
            "id": "150000000000000022",
            "filename": "nosize.txt",
            "content_type": "text/plain",
            "url": "https://cdn.discordapp.com/attachments/130000000000000002/150000000000000022/nosize.txt"
        }]
    })
    .to_string();
   plugin.on_incoming_message(&mut Cx::new(&mut host), &missing_size);
   let cached = plugin.cached_attachments(140000000000000022).unwrap();
   assert_eq!(cached[0].size, None);
   assert!(match_attachment_for_row(cached, None).is_none());
   assert!(match_attachment_for_row(cached, Some("chat-row-unrelated-0")).is_none());

   plugin.handle_ui_action(&mut CxV2::new(&mut host), &UiActionEvent {
      action_id:    ACTION_COPY_FILE.to_owned(),
      target_id:    Some("140000000000000022".to_owned()),
      payload_json: Some("0".to_owned()),
   });
   assert!(host.fetches.is_empty());
   assert!(host.toasts.iter().any(|(b, _)| b.contains("unknown size")));
}

#[test]
fn caps_filename_id_total_cache_bytes_and_falls_back_to_node_chat_row_id() {
   let mut host = TestHostV2::new();
   let mut plugin = CopyFileContents::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let long_name = format!("{}.txt", "a".repeat(MAX_FILENAME_BYTES + 100));
   let long_id = "9".repeat(MAX_ATTACHMENT_ID_BYTES + 10);
   let oversized_meta = json!({
        "id": "140000000000000033",
        "attachments": [{
            "id": long_id,
            "filename": long_name,
            "content_type": "text/plain",
            "size": 32,
            "url": "https://cdn.discordapp.com/attachments/130000000000000002/150000000000000033/file.txt"
        }]
    })
    .to_string();
   plugin.on_incoming_message(&mut Cx::new(&mut host), &oversized_meta);
   let cached = plugin.cached_attachments(140000000000000033).unwrap();
   assert!(cached[0].filename.len() <= MAX_FILENAME_BYTES);
   assert!(cached[0].id.is_empty());

   // Node `id_name` fallback works when ancestors lack a message snowflake.
   let node = UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("chat-row-140000000000000033.3.0.0.0.0.ktext-0.1".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   };
   let ops = plugin.on_ui(&mut CxV2::new(&mut host), &node);
   assert!(matches!(ops.as_slice(), [UiOp::InsertElement(ins)] if ins.index == 0));

   // Total cache bytes and pending fetch bytes are strictly bounded.
   let mut cache = AttachmentCache::default();
   let big_url = format!(
      "https://cdn.discordapp.com/attachments/1/2/{}.txt",
      "u".repeat(1_900)
   );
   for i in 0..200u64 {
      let items: Vec<TextAttachmentMeta> = (0..1)
         .map(|idx| {
            TextAttachmentMeta {
               att_index: idx,
               id:        "1".repeat(64),
               filename:  "f".repeat(MAX_FILENAME_BYTES),
               url:       big_url.clone(),
               size:      Some(1),
            }
         })
         .collect();
      cache.record(140_000_000_000_000_000 + i, items);
      assert!(cache.total_bytes() <= MAX_CACHE_TOTAL_BYTES);
   }
   assert!(cache.get(140_000_000_000_000_000).is_none());

   for req_id in 1..=20u64 {
      let _ = cache.insert_pending(req_id, "x".repeat(MAX_FILENAME_BYTES + 50));
   }
   assert!(cache.pending_bytes() <= MAX_PENDING_FETCH_BYTES);
   assert_eq!(cache.pending_fetches.len(), 16);
}

#[test]
fn repeat_clicks_on_an_old_message_reuse_cache_and_dedupe_rest_requests() {
   let message = 140_000_000_000_000_055u64;
   let mut host = TestHostV2::new();
   let mut plugin = CopyFileContents::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let click = UiActionEvent {
      action_id:    ACTION_COPY_FILE.to_owned(),
      target_id:    Some(message.to_string()),
      payload_json: Some("1@130000000000000007".to_owned()),
   };

   // Double-click while the first GetMessage is still in flight asks only once.
   plugin.handle_ui_action(&mut CxV2::new(&mut host), &click);
   plugin.handle_ui_action(&mut CxV2::new(&mut host), &click);
   assert_eq!(host.asked.len(), 1);

   let file = |name: &str| {
      json!({
          "id": "150000000000000055",
          "filename": name,
          "content_type": "text/plain",
          "size": 64,
          "url": format!("https://cdn.discordapp.com/attachments/1/2/{name}")
      })
   };
   let answer = RestResponse {
      status_code: 200,
      body_json:   json!({
          "id": message.to_string(),
          "attachments": [file("one.txt"), file("two.txt")]
      })
      .to_string(),
   };
   let before_refresh = host.inner.refresh_requests;
   plugin.on_rest_response(&mut CxV2::new(&mut host), 1, Ok(&answer));
   assert_eq!(host.fetches.len(), 1);
   assert!(host.inner.refresh_requests > before_refresh);

   // Clicking the same stale button payload again uses the local cache with no
   // second GetMessage REST call.
   plugin.handle_ui_action(&mut CxV2::new(&mut host), &click);
   assert_eq!(host.asked.len(), 1);
   assert_eq!(host.fetches.len(), 2);
   assert!(host.fetches[1].1.ends_with("/two.txt"));
}
