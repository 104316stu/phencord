#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   ImplementedHooks,
   SettingKind,
   SettingValue,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   Verdict,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};
use serde_json::json;

use super::*;

/// What Discord hands over for every message it reads, new, loaded or edited.
fn hear(h: &mut TestHarnessV2<ImageFilename>, message: serde_json::Value) {
   assert_eq!(h.dispatch_incoming(&message.to_string()), Verdict::Pass);
}

/// The box around the pictures of `msg_id` or, with [`TARGET_MESSAGE`], the
/// message itself, as Discord 2.0.102043 draws them in a live window.
fn media_node(target_idx: u16, msg_id: u64) -> UiNodeSnapshot {
   let named = |name: &str, number: u64| {
      UiAncestorInfo {
         id_name:       Some(name.to_owned()),
         id_number:     Some(number),
         automation_id: None,
         label:         None,
      }
   };
   let around = [
      named("el", 7),
      named("chat-visit-{}", 6),
      named("msg", msg_id),
   ];
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: target_idx,
      id_name:            Some("el".to_owned()),
      id_number:          Some(8),
      automation_id:      None,
      label:              None,
      child_count:        6,
      background_rgba:    None,
      view_id:            Some(1),
      nearest_id:         None,
      ancestors:          around[usize::from(target_idx)..].to_vec(),
   }
}

fn lines(element: &UiElement) -> Vec<&str> {
   let UiElement::Column(column) = element else {
      panic!("not one below the other, {element:?}");
   };
   column
      .children
      .iter()
      .map(|leaf| {
         match leaf {
            UiLeafElement::Text(text) => text.text.as_str(),
            other => panic!("not a text, {other:?}"),
         }
      })
      .collect()
}

fn make_harness(show_full_url: bool) -> TestHarnessV2<ImageFilename> {
   let mut host = MockHostV2::for_plugin::<ImageFilename>();
   host
      .v1
      .settings
      .insert("showFullUrl".to_owned(), SettingValue::Bool(show_full_url));
   let mut h = TestHarnessV2::with_host(host);
   h.enable().expect("enable");
   h
}

#[test]
fn manifest_matches_catalog_parity() {
   let m = ImageFilename::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "imageFilename");
   assert_eq!(m.base.name, "ImageFilename");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Media", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![Grant::IncomingMessage]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::INCOMING_MESSAGE | ImplementedHooks::UI_LAYOUT
   );
   assert_eq!(m.base.settings.len(), 1);
   let s = &m.base.settings[0];
   assert_eq!(s.key, "showFullUrl");
   assert_eq!(s.label, "Show Full Url");
   assert_eq!(
      s.description,
      "Show the full link instead of the file name. GIFs always show the link."
   );
   assert_eq!(s.kind, SettingKind::Bool(false));
   assert!(!s.requires_restart);
}

#[test]
fn enable_and_disable_manage_targets_and_cache() {
   let mut h = make_harness(false);
   assert_eq!(h.host().ui_targets.len(), 2);
   hear(
      &mut h,
      json!({
          "id": "100",
          "attachments": [{
              "id": "1",
              "filename": "photo.png",
              "url": "https://cdn.discordapp.com/attachments/1/1/photo.png",
              "content_type": "image/png"
          }]
      }),
   );
   assert_eq!(h.plugin().cached_count(), 1);

   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert_eq!(h.plugin().cached_count(), 0);
}

#[test]
fn keeps_images_and_gifs_and_follows_every_edit() {
   let mut h = make_harness(false);
   hear(
      &mut h,
      json!({
          "id": "500",
          "attachments": [
              {
                  "id": "11",
                  "filename": "sunset.png",
                  "url": "https://cdn.discordapp.com/attachments/1/11/sunset.png",
                  "content_type": "image/png",
                  "width": 1920,
                  "height": 1080
              },
              {
                  "id": "12",
                  "filename": "report.pdf",
                  "url": "https://cdn.discordapp.com/attachments/1/12/report.pdf",
                  "content_type": "application/pdf"
              }
          ],
          "embeds": [
              {
                  "type": "gifv",
                  "url": "https://tenor.com/view/cat-gif-123",
                  "video": { "url": "https://media.tenor.com/cat.mp4", "width": 498, "height": 320 }
              }
          ]
      }),
   );

   let cached = h.plugin().cached_media(500).expect("cached");
   assert_eq!(cached.len(), 2);
   assert_eq!(cached[0].filename, "sunset.png");
   assert!(!cached[0].is_gif);
   assert_eq!(cached[0].width, Some(1920));
   assert_eq!(cached[0].height, Some(1080));
   assert!(cached[1].is_gif);
   assert!(cached[1].is_embed);

   // An edit replaces the pictures.
   hear(
      &mut h,
      json!({
          "id": "500",
          "attachments": [{
              "id": "99",
              "filename": "updated.webp",
              "url": "https://cdn.discordapp.com/attachments/1/99/updated.webp",
              "content_type": "image/webp"
          }],
          "embeds": []
      }),
   );
   let updated = h.plugin().cached_media(500).expect("updated");
   assert_eq!(updated.len(), 1);
   assert_eq!(updated[0].filename, "updated.webp");

   // Without pictures there is nothing left to say.
   hear(
      &mut h,
      json!({ "id": "500", "attachments": [], "embeds": [] }),
   );
   assert!(h.plugin().cached_media(500).is_none());

   assert_eq!(h.dispatch_incoming("{invalid"), Verdict::Pass);
}

#[test]
fn ui_renders_filename_or_full_url_and_always_full_url_for_gifs() {
   let mut h = make_harness(false);
   hear(
      &mut h,
      json!({
          "id": "700",
          "attachments": [
              {
                  "id": "10",
                  "filename": "cat.png",
                  "url": "https://cdn.discordapp.com/attachments/1/10/cat.png",
                  "content_type": "image/png",
                  "width": 800,
                  "height": 600
              },
              {
                  "id": "11",
                  "filename": "dog.png",
                  "url": "https://cdn.discordapp.com/attachments/1/11/dog.png",
                  "content_type": "image/png"
              },
              {
                  "id": "20",
                  "filename": "loop.gif",
                  "url": "https://cdn.discordapp.com/attachments/1/20/loop.gif",
                  "content_type": "image/gif"
              }
          ]
      }),
   );

   // Under all pictures of the message, GIFs with their link.
   let under = |h: &mut TestHarnessV2<ImageFilename>, id| {
      let ops = h.dispatch_ui(&media_node(TARGET_ATTACHMENTS, id));
      match ops.as_slice() {
         [] => Vec::new(),
         [UiOp::PushElement(element)] => lines(element).into_iter().map(str::to_owned).collect(),
         other => panic!("expected one caption, got {other:?}"),
      }
   };
   let gif = "https://cdn.discordapp.com/attachments/1/20/loop.gif";
   assert_eq!(under(&mut h, 700), ["cat.png (800x600), dog.png", gif]);
   assert!(
      h.dispatch_ui(&media_node(TARGET_MESSAGE, 700)).is_empty(),
      "a second caption"
   );

   h.set_setting("showFullUrl", SettingValue::Bool(true));
   assert_eq!(under(&mut h, 700), [
      "https://cdn.discordapp.com/attachments/1/10/cat.png (800x600)",
      "https://cdn.discordapp.com/attachments/1/11/dog.png",
      gif
   ]);
   assert!(under(&mut h, 9999).is_empty());
}

#[test]
fn pictures_behind_links_get_their_caption_above_the_reactions() {
   let mut h = make_harness(false);
   hear(
      &mut h,
      json!({
          "id": "700",
          "embeds": [{
              "type": "image",
              "url": "https://example.com/a.png",
              "thumbnail": { "url": "https://example.com/a.png", "width": 400, "height": 200 }
          }]
      }),
   );
   let ops = h.dispatch_ui(&media_node(TARGET_MESSAGE, 700));
   let [UiOp::InsertElement(ins)] = ops.as_slice() else {
      panic!("no caption, {ops:?}");
   };
   assert_eq!(
      (ins.index, lines(&ins.element)),
      (5, vec!["a.png (400x200)"])
   );

   // An own embed has a box with the same name inside the message.
   let mut inner = media_node(TARGET_MESSAGE, 700);
   inner.ancestors = media_node(TARGET_ATTACHMENTS, 700).ancestors;
   assert!(h.dispatch_ui(&inner).is_empty());
}

#[test]
fn sanitizes_traversal_bidi_controls_and_utf8_boundaries() {
   assert_eq!(
      sanitize_filename("../../etc/\u{202E}photo\n\x00.png"),
      "photo.png"
   );
   assert_eq!(
      sanitize_filename("C:\\Users\\test\\\u{2066}cat.jpg\r"),
      "cat.jpg"
   );
   assert_eq!(sanitize_url("javascript:alert(1)"), "");
   assert_eq!(
      sanitize_url("https://cdn.discordapp.com/\u{202E}a.png\n"),
      "https://cdn.discordapp.com/a.png"
   );

   let long_utf8 = format!("{}.png", "猫".repeat(80));
   let cleaned = sanitize_filename(&long_utf8);
   assert!(cleaned.len() <= 128);
   assert!(std::str::from_utf8(cleaned.as_bytes()).is_ok());

   let entry = MediaEntry {
      id:       Some(1),
      filename: "a".repeat(250),
      url:      format!("https://example.com/{}.png", "x".repeat(300)),
      is_gif:   false,
      is_embed: false,
      width:    Some(100),
      height:   Some(200),
   };
   let label = format_media_label(&entry, true);
   assert!(label.len() <= MAX_LABEL_BYTES);
   assert!(label.ends_with(" (100x200)"), "the size is cut off");
}

#[test]
fn cache_evicts_oldest_messages_and_caps_media_per_message() {
   let mut h = make_harness(false);

   // Insert > MAX_CACHED_MESSAGES messages and verify FIFO eviction.
   for i in 1..=(MAX_CACHED_MESSAGES as u64 + 8) {
      hear(
         &mut h,
         json!({
             "id": i.to_string(),
             "attachments": [{
                 "id": "1",
                 "filename": "img.png",
                 "url": "https://cdn.discordapp.com/attachments/1/1/img.png",
                 "content_type": "image/png"
             }]
         }),
      );
   }
   assert_eq!(h.plugin().cached_count(), MAX_CACHED_MESSAGES);
   assert!(h.plugin().cached_media(1).is_none());
   assert!(
      h.plugin()
         .cached_media(MAX_CACHED_MESSAGES as u64 + 8)
         .is_some()
   );

   // Cap media entries per message.
   let atts: Vec<_> = (0..(MAX_MEDIA_PER_MSG + 10))
      .map(|i| {
         json!({
             "id": (i + 1).to_string(),
             "filename": format!("p{i}.png"),
             "url": format!("https://cdn.discordapp.com/attachments/1/{i}/p{i}.png"),
             "content_type": "image/png"
         })
      })
      .collect();
   hear(&mut h, json!({ "id": "90000", "attachments": atts }));
   assert_eq!(
      h.plugin().cached_media(90000).expect("capped").len(),
      MAX_MEDIA_PER_MSG
   );
}

#[test]
fn partial_updates_keep_attachments_and_embeds_that_were_omitted() {
   let mut h = make_harness(false);
   hear(
      &mut h,
      json!({
          "id": "501",
          "attachments": [{
              "id": "10",
              "filename": "photo.png",
              "url": "https://cdn.discordapp.com/attachments/1/10/photo.png",
              "content_type": "image/png"
          }]
      }),
   );
   let attachment_caption = |h: &mut TestHarnessV2<ImageFilename>| {
      match h
         .dispatch_ui(&media_node(TARGET_ATTACHMENTS, 501))
         .as_slice()
      {
         [] => Vec::new(),
         [UiOp::PushElement(el)] => lines(el).into_iter().map(str::to_owned).collect(),
         other => panic!("unexpected ops: {other:?}"),
      }
   };
   let embed_caption = |h: &mut TestHarnessV2<ImageFilename>| {
      match h.dispatch_ui(&media_node(TARGET_MESSAGE, 501)).as_slice() {
         [] => Vec::new(),
         [UiOp::InsertElement(ins)] => lines(&ins.element).into_iter().map(str::to_owned).collect(),
         other => panic!("unexpected ops: {other:?}"),
      }
   };
   assert_eq!(attachment_caption(&mut h), ["photo.png"]);

   // Link preview unfurl sends only embeds; uploaded attachment caption stays.
   hear(
      &mut h,
      json!({
          "id": "501",
          "embeds": [{
              "type": "image",
              "url": "https://example.com/preview.png",
              "thumbnail": { "url": "https://example.com/preview.png" }
          }]
      }),
   );
   assert_eq!(attachment_caption(&mut h), ["photo.png"]);
   assert_eq!(embed_caption(&mut h), ["preview.png"]);

   // Flag/pin update omits both attachments and embeds; both captions stay.
   hear(&mut h, json!({ "id": "501", "pinned": true }));
   assert_eq!(attachment_caption(&mut h), ["photo.png"]);
   assert_eq!(embed_caption(&mut h), ["preview.png"]);

   // Clearing only attachments keeps the embed caption.
   hear(&mut h, json!({ "id": "501", "attachments": [] }));
   assert!(attachment_caption(&mut h).is_empty());
   assert_eq!(embed_caption(&mut h), ["preview.png"]);

   // Clearing embeds too leaves nothing cached.
   hear(&mut h, json!({ "id": "501", "embeds": [] }));
   assert!(embed_caption(&mut h).is_empty());
   assert!(h.plugin().cached_media(501).is_none());
}
