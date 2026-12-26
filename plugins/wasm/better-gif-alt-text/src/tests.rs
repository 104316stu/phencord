//! Unit tests for `BetterGifAltText` (`betterGifAltText`).

use phencord_sdk::{
   Grant,
   GrantV2,
   TextContext,
   UiTextOp,
   UiTextSnapshot,
   Verdict,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use super::*;

#[test]
fn manifest_matches_native_spec() {
   let v2 = BetterGifAltText::manifest_v2();
   assert_eq!(v2.needs_v2, vec![GrantV2::UiTapText]);
   let manifest = v2.base;
   assert_eq!(manifest.id, "betterGifAltText");
   assert_eq!(manifest.name, "BetterGifAltText");
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec![
      "Media",
      "Accessibility",
      "Customisation"
   ]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert_eq!(manifest.needs, vec![Grant::IncomingMessage]);
   assert!(manifest.settings.is_empty());
}

#[test]
fn better_gif_alt_text_populates_readable_descriptions() {
   let mut harness = TestHarnessV2::<BetterGifAltText>::new();
   harness.enable().expect("enable");

   let payload = json!({
        "id": "1001",
        "attachments": [
            {
                "id": "a1",
                "filename": "happy_cat_dancing.gif",
                "content_type": "image/gif",
                "url": "https://cdn.discordapp.com/attachments/1/2/happy_cat_dancing.gif"
            },
            {
                "id": "a2",
                "filename": "existing.gif",
                "content_type": "image/gif",
                "description": "Custom alt text already provided"
            },
            {
                "id": "a3",
                "filename": "normal_photo.png",
                "content_type": "image/png"
            }
        ],
        "embeds": [
            {
                "type": "gifv",
                "url": "https://tenor.com/view/rickroll-roll-rick-never-gonna-give-you-up-gif-22954713",
                "video": { "url": "https://media.tenor.com/x/rickroll.mp4" },
                "thumbnail": { "url": "https://media.tenor.com/x/rickroll.png", "description": "GIF" }
            },
            {
                "type": "rich",
                "description": null,
                "image": { "url": "https://cdn.example.com/welcome_banner.gif" }
            }
        ]
    })
    .to_string();

   let Verdict::Modified(out) = harness.dispatch_incoming(&payload) else {
      panic!("expected modified message");
   };
   let msg: Value = serde_json::from_str(&out).unwrap();
   assert_eq!(
      msg["attachments"][0]["description"].as_str(),
      Some("GIF - happy cat dancing")
   );
   assert_eq!(
      msg["attachments"][1]["description"].as_str(),
      Some("Custom alt text already provided")
   );
   assert!(msg["attachments"][2].get("description").is_none());
   let alt = Some("GIF - rickroll roll rick never gonna give you up");
   assert_eq!(msg["embeds"][0]["video"]["description"].as_str(), alt);
   assert_eq!(msg["embeds"][0]["thumbnail"]["description"].as_str(), alt);
   assert!(msg["embeds"][0].get("description").is_none());
   assert!(msg["embeds"][1]["description"].is_null());
   assert!(msg["embeds"][1]["image"].get("description").is_none());

   // Messages without attachments or embeds pass untouched.
   assert_eq!(
      harness.dispatch_incoming(r#"{"id":"1003","content":"hello"}"#),
      Verdict::Pass
   );
   // Disabled plugin passes untouched.
   harness.disable();
   assert_eq!(harness.dispatch_incoming(&payload), Verdict::Pass);
}

#[test]
fn better_gif_alt_text_handles_multibyte_utf8_filenames_without_panicking() {
   assert_eq!(derive_gif_alt_text("🎉🎉"), Some("GIF - 🎉🎉".to_owned()));
   assert_eq!(derive_gif_alt_text("🦀"), Some("GIF - 🦀".to_owned()));
   assert_eq!(
      derive_gif_alt_text("https://cdn.discordapp.com/attachments/1/2/🎉🎉.GIF"),
      Some("GIF - 🎉🎉".to_owned())
   );
   assert_eq!(
      derive_gif_alt_text("https://cdn.discordapp.com/attachments/1/2/🎉_party.gifv"),
      Some("GIF - 🎉 party".to_owned())
   );

   let mut harness = TestHarnessV2::<BetterGifAltText>::new();
   harness.enable().expect("enable");
   let payload = json!({
       "id": "1002",
       "attachments": [
           {
               "id": "a_utf8",
               "filename": "🎉🎉",
               "content_type": "image/gif",
               "url": "https://cdn.discordapp.com/attachments/1/2/🎉🎉"
           }
       ]
   })
   .to_string();
   let Verdict::Modified(out) = harness.dispatch_incoming(&payload) else {
      panic!("expected modified message");
   };
   let msg: Value = serde_json::from_str(&out).unwrap();
   assert_eq!(
      msg["attachments"][0]["description"].as_str(),
      Some("GIF - 🎉🎉")
   );
}

#[test]
fn prefilter_skips_plain_messages_with_empty_arrays_and_keeps_escaped_urls() {
   assert!(!may_contain_gif(
      r#"{"id":"1","content":"hello world","attachments":[],"embeds":[]}"#
   ));
   assert!(may_contain_gif(
      r#"{"id":"2","attachments":[],"embeds":[{"type":"GIFV","url":"https://tenor.com\/view\/happy-cat-123"}]}"#
   ));
   assert!(may_contain_gif(
      r#"{"id":"3","attachments":[{"url":"https://giphy.com\/media\/wave.mp4"}]}"#
   ));
   assert!(may_contain_gif(
      r#"{"id":"4","attachments":[{"url":"https://klipy.com\/clip\/cheer"}]}"#
   ));
}

/// The line below a GIF, as Discord names it since 2.0.102043.
fn line(h: &mut TestHarnessV2<BetterGifAltText>, text: &str, row: &str) -> Option<String> {
   let ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text:              text.to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   true,
      id_path:           vec!["{}/reveal".to_owned(), "el".to_owned(), row.to_owned()],
      ancestor_divs:     9,
      runs:              Vec::new(),
   });
   match ops.as_slice() {
      [] => None,
      [UiTextOp::SetText(text)] => Some(text.clone()),
      other => panic!("expected one SetText, got {other:?}"),
   }
}

fn gifs(id: &str, links: &[&str]) -> String {
   let embeds: Vec<Value> = links
      .iter()
      .map(|url| json!({ "type": "gifv", "url": url, "video": { "url": "https://media.tenor.com/a/123456789.mp4" } }))
      .collect();
   json!({ "id": id, "embeds": embeds }).to_string()
}

const CAT: &str = "https://tenor.com/view/cat-sleeping-tired-gif-123456";
const FOX: &str = "https://giphy.com/gifs/fox-jumping-snow-abc123XYZ";

#[test]
fn writes_the_description_below_a_gif() {
   let mut h = TestHarnessV2::<BetterGifAltText>::new();
   h.enable().expect("enable");
   h.dispatch_incoming(&gifs("1001", &[CAT]));
   let cat = Some("GIF - cat sleeping tired".to_owned());
   assert_eq!(line(&mut h, "GIF", "chat-row-1001.2.0.0.1"), cat);
   assert_eq!(line(&mut h, "GIF", "chat-row-1001.2.0.0.1"), cat);
   // Another message, another text of this one, and the text of the message.
   assert_eq!(line(&mut h, "GIF", "chat-row-1002.2.0.0.1"), None);
   assert_eq!(line(&mut h, "Tenor", "chat-row-1001.2.0.0.1"), None);
   assert_eq!(line(&mut h, "GIF", "message-content-1001"), None);

   // The preview was removed.
   h.dispatch_incoming(&json!({ "id": "1001", "content": "gif", "embeds": [] }).to_string());
   assert_eq!(line(&mut h, "GIF", "chat-row-1001.2.0.0.1"), None);

   h.dispatch_incoming(&gifs("1001", &[CAT]));
   h.disable();
   assert_eq!(line(&mut h, "GIF", "chat-row-1001.2.0.0.1"), None);
}

#[test]
fn tells_the_gifs_of_one_message_apart() {
   let mut h = TestHarnessV2::<BetterGifAltText>::new();
   h.enable().expect("enable");
   h.dispatch_incoming(&gifs("1001", &[
      CAT,
      "https://tenor.com/view/987654321",
      FOX,
   ]));
   let said: Vec<_> = ["2", "9", "10"]
      .map(|part| line(&mut h, "GIF", &format!("chat-row-1001.{part}.0.0.1")))
      .into();
   assert_eq!(said, [
      Some("GIF - cat sleeping tired".to_owned()),
      None,
      Some("GIF - fox jumping snow".to_owned()),
   ]);
   // A line too many leaves the rest as they are.
   assert_eq!(line(&mut h, "GIF", "chat-row-1001.1.0.0.1"), None);
   let first = line(&mut h, "GIF", "chat-row-1001.2.0.0.1");
   assert_eq!(first.as_deref(), Some("GIF - cat sleeping tired"));

   // The lower one is drawn first.
   h.dispatch_incoming(&gifs("1002", &[CAT, FOX]));
   line(&mut h, "GIF", "chat-row-1002.3.0.0.1");
   let first = line(&mut h, "GIF", "chat-row-1002.2.0.0.1");
   assert_eq!(first.as_deref(), Some("GIF - cat sleeping tired"));
   let second = line(&mut h, "GIF", "chat-row-1002.3.0.0.1");
   assert_eq!(second.as_deref(), Some("GIF - fox jumping snow"));
}

/// Discord shows a link to a file as a picture, without "GIF" below it.
#[test]
fn a_gif_file_behind_a_link_takes_no_line() {
   let mut h = TestHarnessV2::<BetterGifAltText>::new();
   h.enable().expect("enable");
   let mut msg: Value = serde_json::from_str(&gifs("1001", &[CAT])).unwrap();
   let picture = json!({ "type": "image", "url": "https://example.com/a-red-fox.gif" });
   msg["embeds"].as_array_mut().unwrap().insert(0, picture);
   h.dispatch_incoming(&msg.to_string());
   let only = line(&mut h, "GIF", "chat-row-1001.3.0.0.1");
   assert_eq!(only.as_deref(), Some("GIF - cat sleeping tired"));
}

#[test]
fn forgets_old_messages() {
   let mut h = TestHarnessV2::<BetterGifAltText>::new();
   h.enable().expect("enable");
   for id in 0..=captions::MAX_MESSAGES {
      h.dispatch_incoming(&gifs(&(id + 1).to_string(), &[CAT]));
   }
   assert_eq!(line(&mut h, "GIF", "chat-row-1.2.0.0.1"), None);
   assert!(line(&mut h, "GIF", "chat-row-2.2.0.0.1").is_some());
}

#[test]
fn editing_out_all_gifs_without_mentioning_gif_clears_cached_captions() {
   let mut h = TestHarnessV2::<BetterGifAltText>::new();
   h.enable().expect("enable");
   h.dispatch_incoming(&gifs("1001", &[CAT]));
   let cat = Some("GIF - cat sleeping tired".to_owned());
   assert_eq!(line(&mut h, "GIF", "chat-row-1001.2.0.0.1"), cat);

   // Partial update without embeds keeps the cached caption.
   h.dispatch_incoming(&json!({ "id": "1001", "pinned": true }).to_string());
   assert_eq!(line(&mut h, "GIF", "chat-row-1001.2.0.0.1"), cat);
   // Null embeds also keeps the cached caption.
   h.dispatch_incoming(&json!({ "id": "1001", "embeds": null }).to_string());
   assert_eq!(line(&mut h, "GIF", "chat-row-1001.2.0.0.1"), cat);

   // Plain text edit with empty embeds and no "gif" keyword clears it.
   h.dispatch_incoming(&json!({ "id": "1001", "content": "never mind", "embeds": [] }).to_string());
   assert_eq!(line(&mut h, "GIF", "chat-row-1001.2.0.0.1"), None);
}

fn line_path(h: &mut TestHarnessV2<BetterGifAltText>, text: &str, path: &[&str]) -> Option<String> {
   let ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text:              text.to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   true,
      id_path:           path.iter().map(|&s| s.to_owned()).collect(),
      ancestor_divs:     9,
      runs:              Vec::new(),
   });
   match ops.as_slice() {
      [] => None,
      [UiTextOp::SetText(text)] => Some(text.clone()),
      other => panic!("expected one SetText, got {other:?}"),
   }
}

#[test]
fn writes_the_description_below_a_gif_without_chat_row_id() {
   let mut h = TestHarnessV2::<BetterGifAltText>::new();
   h.enable().expect("enable");
   h.dispatch_incoming(&gifs("1001", &[CAT]));
   let cat = Some("GIF - cat sleeping tired".to_owned());

   // Normal mode without screen reader emits `msg-<id>` and `{}/reveal` without
   // `chat-row-<id>.<place>`.
   let normal = ["chat-rows", "msg", "msg-1001", "{}/reveal", "el", "el"];
   assert_eq!(line_path(&mut h, "GIF", &normal), cat);
   // Also works if `chat-messages-<ch>-<id>` is present without `chat-row-`.
   let with_auto = [
      "chat-rows",
      "msg",
      "chat-messages-13-1001",
      "{}/reveal",
      "el",
   ];
   assert_eq!(line_path(&mut h, "GIF", &with_auto), cat);

   // Never rewrites message text bodies, author/time nodes, or nodes outside
   // `{}/reveal`.
   assert_eq!(
      line_path(&mut h, "GIF", &[
         "msg",
         "msg-1001",
         "{}/reveal",
         "message-content-1001",
         "el"
      ]),
      None
   );
   assert_eq!(
      line_path(&mut h, "GIF", &[
         "msg",
         "msg-1001",
         "{}/reveal",
         "one-text",
         "el"
      ]),
      None
   );
   assert_eq!(line_path(&mut h, "GIF", &["msg", "msg-1001", "el"]), None);
   assert_eq!(line_path(&mut h, "Tenor", &normal), None);

   // Distinct multi-GIF messages without `chat-row-` stay untouched rather than
   // assigning the wrong caption, while `chat-row-` still handles them.
   h.dispatch_incoming(&gifs("1002", &[CAT, FOX]));
   assert_eq!(
      line_path(&mut h, "GIF", &["msg", "msg-1002", "{}/reveal", "el"]),
      None
   );
   assert_eq!(
      line(&mut h, "GIF", "chat-row-1002.2.0.0.1"),
      Some("GIF - cat sleeping tired".to_owned())
   );
}
