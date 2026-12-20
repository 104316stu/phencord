//! Unit tests for `DirectFileDownload`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   ImplementedHooks,
   MenuKind,
   MenuTarget,
   OpenUrlRequest,
   RestResponse,
   ToastKind,
   UrlVerdict,
   testing::TestHarnessV2,
};
use serde_json::json;

use crate::{
   DirectFileDownload,
   ITEM_DIRECT_DOWNLOAD,
   MAX_MSG_CACHE,
   decode::{
      MAX_ATTACHMENTS_PER_MSG,
      filename_hint_from_url,
      parse_cached_attachments,
      sanitize_filename_hint,
   },
};

fn make_target(kind: MenuKind, url: Option<&str>, message_id: Option<&str>) -> MenuTarget {
   MenuTarget {
      kind,
      guild_id: None,
      channel_id: Some("100000000000000001".to_owned()),
      message_id: message_id.map(str::to_owned),
      user_id: None,
      role_id: None,
      query_text: None,
      url: url.map(str::to_owned),
   }
}

#[test]
fn manifest_matches_catalog_exactly() {
   let m = DirectFileDownload::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "directFileDownload.desktop");
   assert_eq!(m.base.name, "DirectFileDownload");
   assert_eq!(
      m.base.description,
      "Directly download files from Discord instead of opening them in the browser"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert!(m.base.tags.is_empty());
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![
      Grant::IncomingMessage,
      Grant::Notifications
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::DownloadsWrite,
      GrantV2::ContextMenus,
      GrantV2::OpenUrl,
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::INCOMING_MESSAGE
         | ImplementedHooks::MENU_CONTRIBUTOR
         | ImplementedHooks::URL_EVAL
         | ImplementedHooks::ASYNC_CALLBACKS
   );
}

#[test]
fn filename_sanitization_rejects_disallowed_ext_and_guards_reserved() {
   assert_eq!(
      sanitize_filename_hint("CON.png").as_deref(),
      Some("_CON.png")
   );
   assert_eq!(
      sanitize_filename_hint("my..cat photo.PNG").as_deref(),
      Some("my.cat_photo.png")
   );
   assert_eq!(sanitize_filename_hint("malware.exe"), None);
   assert_eq!(
      filename_hint_from_url("https://cdn.discordapp.com/attachments/1/2/clip.mp4?ex=1&is=2")
         .as_deref(),
      Some("clip.mp4")
   );
   let long = format!("{}.png", "a".repeat(200));
   let sanitized = sanitize_filename_hint(&long).unwrap();
   assert_eq!(sanitized.len(), 120);
   assert!(sanitized.ends_with(".png"));
}

#[test]
fn menu_download_uses_target_url_and_cached_message_attachments() {
   let mut h = TestHarnessV2::<DirectFileDownload>::new();
   h.enable().unwrap();
   assert_eq!(h.host().menu_contributors, vec![
      MenuKind::Message,
      MenuKind::ChatImage,
   ]);
   assert!(h.host().url_intercept);

   let img_url = "https://cdn.discordapp.com/attachments/1/2/pic.webp?ex=1";
   let target = make_target(MenuKind::ChatImage, Some(img_url), None);
   let items = h.dispatch_build_menu_items(&target);
   assert_eq!(items.len(), 1);
   assert_eq!(items[0].item_id, ITEM_DIRECT_DOWNLOAD);
   assert_eq!(items[0].label, "Direct Download");

   h.dispatch_menu_click(ITEM_DIRECT_DOWNLOAD, &target);
   assert_eq!(h.host().saved_attachments.len(), 1);
   let (req_id, url, hint) = h.host().saved_attachments[0].clone();
   assert_eq!(url, img_url);
   assert_eq!(hint.as_deref(), Some("pic.webp"));

   h.dispatch_rest_response(
      req_id,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   r#"{"saved":true}"#.to_owned(),
      }),
   );
   assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Success);

   // Cached message with 3 attachments queues the 3rd behind max concurrency 2.
   let msg_id = "200000000000000001";
   let incoming = json!({
       "id": msg_id,
       "attachments": [
           { "url": "https://cdn.discordapp.com/attachments/1/2/a.png", "filename": "a.png" },
           { "url": "https://media.discordapp.net/attachments/1/2/b.jpg", "filename": "b.jpg" },
           { "url": "https://cdn.discordapp.com/attachments/1/2/c.pdf", "filename": "c.pdf" },
           { "url": "https://evil.example/attachments/1/2/d.png", "filename": "d.png" }
       ]
   })
   .to_string();
   let _ = h.dispatch_incoming(&incoming);
   let msg_target = make_target(MenuKind::Message, None, Some(msg_id));
   let msg_items = h.dispatch_build_menu_items(&msg_target);
   assert_eq!(msg_items[0].label, "Direct Download (3)");

   h.dispatch_menu_click(ITEM_DIRECT_DOWNLOAD, &msg_target);
   assert_eq!(h.host().saved_attachments.len(), 3);
   let first_id = h.host().saved_attachments[1].0;
   h.dispatch_rest_response(
      first_id,
      Ok(&RestResponse {
         status_code: 0,
         body_json:   r#"{"saved":false}"#.to_owned(),
      }),
   );
   assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Failure);
   assert_eq!(h.host().saved_attachments.len(), 4);
   assert_eq!(h.host().saved_attachments[3].2.as_deref(), Some("c.pdf"));

   // Complete the remaining two in-flight downloads so the next ChatImage click
   // immediately dispatches cached attachments via message_id.
   let second_id = h.host().saved_attachments[2].0;
   let third_id = h.host().saved_attachments[3].0;
   h.dispatch_rest_response(
      second_id,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   r#"{"saved":true}"#.to_owned(),
      }),
   );
   h.dispatch_rest_response(
      third_id,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   r#"{"saved":true}"#.to_owned(),
      }),
   );

   // ChatImage with target.url == None resolves cached attachments via
   // message_id.
   let chat_cached_target = make_target(MenuKind::ChatImage, None, Some(msg_id));
   let chat_cached_items = h.dispatch_build_menu_items(&chat_cached_target);
   assert_eq!(chat_cached_items.len(), 1);
   assert_eq!(chat_cached_items[0].item_id, ITEM_DIRECT_DOWNLOAD);
   assert_eq!(chat_cached_items[0].label, "Direct Download (3)");
   h.dispatch_menu_click(ITEM_DIRECT_DOWNLOAD, &chat_cached_target);
   assert_eq!(h.host().saved_attachments.len(), 6);
   assert_eq!(h.host().saved_attachments[4].2.as_deref(), Some("a.png"));
   assert_eq!(h.host().saved_attachments[5].2.as_deref(), Some("b.jpg"));

   // MediaViewer is not registered and yields no items even when url is set.
   let viewer_target = make_target(MenuKind::MediaViewer, Some(img_url), None);
   assert!(h.dispatch_build_menu_items(&viewer_target).is_empty());
}

#[test]
fn url_eval_intercepts_only_discord_cdn_attachments_and_disable_cleans_up() {
   let mut h = TestHarnessV2::<DirectFileDownload>::new();
   h.enable().unwrap();

   // Non-CDN and non-attachment URLs pass untouched.
   assert_eq!(
      h.dispatch_open_url(&OpenUrlRequest {
         url:    "https://example.com/attachments/1/2/a.png".to_owned(),
         scheme: "https".to_owned(),
         host:   Some("example.com".to_owned()),
      }),
      UrlVerdict::Pass
   );
   assert_eq!(
      h.dispatch_open_url(&OpenUrlRequest {
         url:    "https://cdn.discordapp.com/avatars/1/hash.png".to_owned(),
         scheme: "https".to_owned(),
         host:   Some("cdn.discordapp.com".to_owned()),
      }),
      UrlVerdict::Pass
   );

   // Real attachment URL blocks browser open and saves directly.
   let att_url = "https://cdn.discordapp.com/attachments/10/20/archive.zip?ex=99";
   assert_eq!(
      h.dispatch_open_url(&OpenUrlRequest {
         url:    att_url.to_owned(),
         scheme: "https".to_owned(),
         host:   Some("cdn.discordapp.com".to_owned()),
      }),
      UrlVerdict::Block
   );
   assert_eq!(h.host().saved_attachments.len(), 1);
   let req_id = h.host().saved_attachments[0].0;

   // Cache eviction respects MAX_MSG_CACHE.
   for i in 0..(MAX_MSG_CACHE as u64 + 10) {
      let mid = format!("{}", 300_000_000_000_000_000u64 + i);
      let _ = h.dispatch_incoming(
         &json!({
             "id": mid,
             "attachments": [{ "url": "https://cdn.discordapp.com/attachments/1/2/x.png" }]
         })
         .to_string(),
      );
   }
   assert!(
      h.dispatch_build_menu_items(&make_target(
         MenuKind::Message,
         None,
         Some("300000000000000000"),
      ))
      .is_empty()
   );

   h.disable();
   assert!(h.host().cancelled_requests.contains(&req_id));
   assert!(h.host().menu_contributors.is_empty());
   assert!(!h.host().url_intercept);
}

#[test]
fn attachment_array_skips_nulls_and_drains_past_cap() {
   let payload = json!({
        "id": "200000000000000009",
        "attachments": [
            null,
            { "url": "https://cdn.discordapp.com/attachments/1/2/first.png", "filename": "first.png" },
            null,
            { "url": "https://cdn.discordapp.com/attachments/1/2/second.jpg", "filename": "second.jpg" },
            null
        ]
    })
    .to_string();
   let (_, items) = parse_cached_attachments(&payload, |_| true).unwrap();
   assert_eq!(items.len(), 2);
   assert_eq!(items[0].filename_hint, "first.png");
   assert_eq!(items[1].filename_hint, "second.jpg");

   let mut raw_atts = vec![serde_json::Value::Null];
   for i in 0..(MAX_ATTACHMENTS_PER_MSG + 6) {
      if i % 4 == 0 {
         raw_atts.push(serde_json::Value::Null);
      }
      raw_atts.push(json!({
          "url": format!("https://cdn.discordapp.com/attachments/1/2/f{i}.png"),
          "filename": format!("f{i}.png")
      }));
   }
   raw_atts.push(serde_json::Value::Null);
   let capped_payload = json!({
       "id": "200000000000000010",
       "attachments": raw_atts
   })
   .to_string();
   let (_, capped) = parse_cached_attachments(&capped_payload, |_| true).unwrap();
   assert_eq!(capped.len(), MAX_ATTACHMENTS_PER_MSG);
   assert_eq!(capped[0].filename_hint, "f0.png");
   assert_eq!(
      capped[MAX_ATTACHMENTS_PER_MSG - 1].filename_hint,
      format!("f{}.png", MAX_ATTACHMENTS_PER_MSG - 1)
   );
}
