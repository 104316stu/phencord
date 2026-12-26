//! The menu of a message with emoji or a sticker inside.

#![forbid(unsafe_code)]

use phencord_sdk::{
   DynamicMenuItem,
   MenuKind,
   MenuTarget,
   SettingValue,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use super::{
   EXPR_CMD_PANEL_ID,
   ExpressionManager,
   ITEM_CLONE_EMOJI,
   ITEM_COPY_LINK,
   ITEM_DOWNLOAD,
   ITEM_OPEN_IMAGE,
};

const GUILD: &str = "111111111111111111";
const SPIN: &str = "222222222222222221";
const OWL: &str = "222222222222222222";
const WAVE: &str = "333333333333333333";

fn message(id: &str) -> MenuTarget {
   MenuTarget {
      kind:       MenuKind::Message,
      guild_id:   Some(GUILD.to_owned()),
      channel_id: None,
      message_id: Some(id.to_owned()),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   }
}

fn enabled() -> TestHarnessV2<ExpressionManager> {
   let mut h = TestHarnessV2::<ExpressionManager>::new();
   h.enable().expect("enable");
   h
}

fn says(h: &mut TestHarnessV2<ExpressionManager>, msg: &Value) {
   h.dispatch_incoming(&msg.to_string());
}

fn ids(items: &[DynamicMenuItem]) -> Vec<&str> {
   items.iter().map(|i| i.item_id.as_str()).collect()
}

#[test]
fn one_emoji_in_a_message_gets_the_whole_menu_and_can_be_cloned() {
   const ID: &str = "444444444444444441";
   let mut h = enabled();
   assert!(h.host().menu_contributors.contains(&MenuKind::Message));
   says(
      &mut h,
      &json!({ "id": ID, "content": format!("look <a:spin:{SPIN}> <a:spin:{SPIN}>") }),
   );

   let items = h.dispatch_build_menu_items(&message(ID));
   assert_eq!(ids(&items), vec![
      ITEM_COPY_LINK,
      ITEM_OPEN_IMAGE,
      ITEM_DOWNLOAD,
      ITEM_CLONE_EMOJI
   ]);

   h.dispatch_menu_click(ITEM_CLONE_EMOJI, &message(ID));
   let cmd: Value = serde_json::from_str(&h.host().panel_snapshots[EXPR_CMD_PANEL_ID]).unwrap();
   assert_eq!(cmd["op"], "create_guild_emoji");
   assert_eq!(cmd["guild_id"], GUILD);
   assert_eq!(cmd["name"], "spin");
}

#[test]
fn several_emoji_are_cloned_one_by_one() {
   const ID: &str = "444444444444444442";
   let mut h = enabled();
   says(
      &mut h,
      &json!({ "id": ID, "content": format!("<:owl:{OWL}><a:spin:{SPIN}> <b> <::1>") }),
   );

   let items = h.dispatch_build_menu_items(&message(ID));
   let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
   assert_eq!(labels, vec![
      "Clone :owl: to Server",
      "Clone :spin: to Server"
   ]);

   h.dispatch_menu_click(&items[1].item_id, &message(ID));
   let cmd: Value = serde_json::from_str(&h.host().panel_snapshots[EXPR_CMD_PANEL_ID]).unwrap();
   assert_eq!(cmd["name"], "spin");

   h.set_setting("editAndDelete", SettingValue::Bool(false));
   assert!(h.dispatch_build_menu_items(&message(ID)).is_empty());
}

#[test]
fn a_sticker_beside_an_emoji_is_no_emoji() {
   const ID: &str = "444444444444444445";
   let mut h = enabled();
   says(
      &mut h,
      &json!({ "id": ID, "content": format!("<:owl:{OWL}>"), "sticker_items": [{ "id": WAVE, "name": "Wave", "format_type": 1 }] }),
   );
   let items = h.dispatch_build_menu_items(&message(ID));
   let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
   assert_eq!(labels, vec!["Clone :owl: to Server"]);
}

#[test]
fn an_emoji_that_was_edited_out_leaves_the_menu() {
   const ID: &str = "444444444444444446";
   let mut h = enabled();
   says(
      &mut h,
      &json!({ "id": ID, "content": format!("<:owl:{OWL}>") }),
   );
   assert!(!h.dispatch_build_menu_items(&message(ID)).is_empty());
   says(&mut h, &json!({ "id": ID, "content": "no owl" }));
   assert!(h.dispatch_build_menu_items(&message(ID)).is_empty());
}

#[test]
fn a_sticker_can_be_saved_and_plain_messages_get_nothing() {
   const STICKER: &str = "444444444444444443";
   const PLAIN: &str = "444444444444444444";
   let mut h = enabled();
   says(
      &mut h,
      &json!({ "id": STICKER, "content": "", "sticker_items": [{ "id": WAVE, "name": "Wave", "format_type": 1 }] }),
   );
   says(
      &mut h,
      &json!({ "id": PLAIN, "content": "a < b and :owl:" }),
   );
   assert_eq!(ids(&h.dispatch_build_menu_items(&message(STICKER))), vec![
      ITEM_COPY_LINK,
      ITEM_OPEN_IMAGE,
      ITEM_DOWNLOAD
   ]);
   assert!(h.dispatch_build_menu_items(&message(PLAIN)).is_empty());

   h.disable();
   assert!(h.dispatch_build_menu_items(&message(STICKER)).is_empty());
}

#[test]
fn partial_updates_keep_cached_emoji_and_stickers_until_edited_out() {
   const EMOJI_MSG: &str = "444444444444444447";
   const STICKER_MSG: &str = "444444444444444448";
   let mut h = enabled();

   // Emoji message gets a link preview update omitting `content`.
   says(
      &mut h,
      &json!({ "id": EMOJI_MSG, "content": format!("<:owl:{OWL}> https://example.com") }),
   );
   says(
      &mut h,
      &json!({ "id": EMOJI_MSG, "embeds": [{ "url": "https://example.com" }] }),
   );
   assert_eq!(
      ids(&h.dispatch_build_menu_items(&message(EMOJI_MSG))),
      vec![
         ITEM_COPY_LINK,
         ITEM_OPEN_IMAGE,
         ITEM_DOWNLOAD,
         ITEM_CLONE_EMOJI
      ]
   );

   // Sticker message gets a pin update omitting both fields, then a content
   // edit omitting `sticker_items`.
   says(
      &mut h,
      &json!({
         "id": STICKER_MSG,
         "content": "",
         "sticker_items": [{ "id": WAVE, "name": "Wave", "format_type": 1 }]
      }),
   );
   says(&mut h, &json!({ "id": STICKER_MSG, "pinned": true }));
   assert_eq!(
      ids(&h.dispatch_build_menu_items(&message(STICKER_MSG))),
      vec![ITEM_COPY_LINK, ITEM_OPEN_IMAGE, ITEM_DOWNLOAD]
   );
   says(
      &mut h,
      &json!({ "id": STICKER_MSG, "content": "added text" }),
   );
   assert_eq!(
      ids(&h.dispatch_build_menu_items(&message(STICKER_MSG))),
      vec![ITEM_COPY_LINK, ITEM_OPEN_IMAGE, ITEM_DOWNLOAD]
   );

   // Explicitly clearing content or sticker_items removes them.
   says(&mut h, &json!({ "id": EMOJI_MSG, "content": "plain" }));
   assert!(h.dispatch_build_menu_items(&message(EMOJI_MSG)).is_empty());
   says(&mut h, &json!({ "id": STICKER_MSG, "sticker_items": [] }));
   assert!(
      h.dispatch_build_menu_items(&message(STICKER_MSG))
         .is_empty()
   );
}
