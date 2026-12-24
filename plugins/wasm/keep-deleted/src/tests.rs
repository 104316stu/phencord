//! Unit tests for `KeepDeleted`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   DynamicMenuItem,
   GatewayEvent,
   MenuKind,
   MenuRowStyle,
   MenuTarget,
   UiActionEvent,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};

use crate::{
   KeepDeleted,
   MAX_DELETED,
};

fn row(id: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some(id.to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

fn delete(h: &mut TestHarnessV2<KeepDeleted>, payload: &str) {
   h.dispatch_gateway(&GatewayEvent {
      name:            "MESSAGE_DELETE".to_owned(),
      payload_json:    payload.to_owned(),
      current_user_id: None,
   });
}

#[test]
fn marks_only_deleted_rows() {
   let mut h = TestHarnessV2::<KeepDeleted>::new();
   h.enable().unwrap();
   delete(&mut h, r#"{"id":"100000000000000001","channel_id":"2"}"#);
   delete(&mut h, "[]");
   assert_eq!(
      h.dispatch_ui(&row("message-row-100000000000000001")).len(),
      1
   );
   assert_eq!(
      h.dispatch_ui(&row("message-row-100000000000000001-0"))
         .len(),
      1
   );
   assert!(
      h.dispatch_ui(&row("message-row-100000000000000002"))
         .is_empty()
   );
   assert!(h.dispatch_ui(&row("message-row-")).is_empty());
   let mut message = row("msg");
   message.automation_id = Some("chat-messages-2-100000000000000001".to_owned());
   assert_eq!(h.dispatch_ui(&message).len(), 1);
   message.automation_id = Some("chat-messages-100000000000000001-2".to_owned());
   assert!(h.dispatch_ui(&message).is_empty(), "the channel is not it");
   assert!(h.dispatch_ui(&row("chat-messages-section")).is_empty());
   let mut message = row("msg");
   message.id_number = Some(100000000000000001);
   assert_eq!(h.dispatch_ui(&message).len(), 1, "as on 2.0.102170");
   message.id_number = Some(100000000000000002);
   assert!(h.dispatch_ui(&message).is_empty());
   message = row("chat-item");
   message.id_number = Some(100000000000000001);
   assert!(h.dispatch_ui(&message).is_empty(), "not a message");
   h.disable();
   assert!(
      h.dispatch_ui(&row("message-row-100000000000000001"))
         .is_empty()
   );
   h.enable().unwrap();
   assert_eq!(
      h.dispatch_ui(&row("message-row-100000000000000001")).len(),
      1,
      "known again from the disk"
   );
}

#[test]
fn memory_is_bounded() {
   let mut h = TestHarnessV2::<KeepDeleted>::new();
   h.enable().unwrap();
   for id in 1..=(MAX_DELETED + 1) {
      delete(&mut h, &format!(r#"{{"id":"{id}"}}"#));
   }
   assert!(h.dispatch_ui(&row("message-row-1")).is_empty());
   assert_eq!(h.dispatch_ui(&row("message-row-2")).len(), 1);
}

#[test]
fn menus_toggle_and_clear() {
   let mut h = TestHarnessV2::<KeepDeleted>::new();
   h.enable().unwrap();
   for id in [7, 8] {
      delete(&mut h, &format!(r#"{{"id":"{id}","channel_id":"2"}}"#));
   }
   let target = |kind, message: Option<&str>, channel: &str| {
      MenuTarget {
         kind,
         guild_id: None,
         channel_id: Some(channel.to_owned()),
         message_id: message.map(str::to_owned),
         user_id: None,
         role_id: None,
         query_text: None,
         url: None,
      }
   };
   let message = target(MenuKind::Message, Some("7"), "2");
   assert_eq!(h.dispatch_build_menu_items(&message).len(), 2);
   let other = target(MenuKind::Message, Some("9"), "2");
   assert!(h.dispatch_build_menu_items(&other).is_empty());

   h.dispatch_menu_click("keepDeleted.toggle", &message);
   assert!(h.dispatch_ui(&row("message-row-7")).is_empty());
   h.dispatch_menu_click("keepDeleted.toggle", &message);
   assert_eq!(h.dispatch_ui(&row("message-row-7")).len(), 1);
   h.dispatch_menu_click("keepDeleted.clear", &message);
   assert_eq!(h.dispatch_ui(&row("message-row-7")), [UiOp::Hide]);
   assert_ne!(h.dispatch_ui(&row("message-row-8")), [UiOp::Hide]);

   assert!(
      h.dispatch_build_menu_items(&target(MenuKind::Channel, None, "3"))
         .is_empty()
   );
   let channel = target(MenuKind::Channel, None, "2");
   assert_eq!(h.dispatch_build_menu_items(&channel).len(), 1);
   h.dispatch_menu_click("keepDeleted.clearChannel", &channel);
   assert_eq!(h.dispatch_ui(&row("message-row-8")), [UiOp::Hide]);
   assert!(h.dispatch_build_menu_items(&channel).is_empty());
}

const CHANNEL: u64 = 900;
/// Sent on 24 December 2026.
const BASE: u64 = (1_798_120_800_000 - 1_420_070_400_000) << 22;

/// The first hundred are from different people, the others from one.
fn say(h: &mut TestHarnessV2<KeepDeleted>, n: u64, content: &str) {
   let user = n.min(100);
   let m = format!(
      r#"{{"id":"{}","channel_id":"{CHANNEL}","author":{{"id":"{user}","username":"u{n}","global_name":null,"avatar":"a_{user}"}},"content":"{content}"}}"#,
      BASE + n
   );
   h.dispatch_incoming(&m);
}

fn remove(h: &mut TestHarnessV2<KeepDeleted>, n: u64) {
   // The host's own event has no channel.
   delete(h, &format!(r#"{{"id":"{}"}}"#, BASE + n));
}

fn draw_row(h: &mut TestHarnessV2<KeepDeleted>, n: u64) -> Vec<UiOp> {
   let mut node = row("msg");
   if h.plugin().known.channel_of(BASE + n).is_some() {
      node.id_number = Some(BASE + n);
   } else {
      node.automation_id = Some(format!("chat-messages-{CHANNEL}-{}", BASE + n));
   }
   h.dispatch_ui(&node)
}

/// What the host is told about the messages drawn below one.
fn kinds(h: &mut TestHarnessV2<KeepDeleted>, n: u64) -> Vec<String> {
   let kind = |op| {
      let UiOp::PushElement(UiElement::Column(b)) = op else {
         return None;
      };
      let Some(UiLeafElement::Icon(icon)) = b.children.into_iter().next() else {
         panic!("no kind");
      };
      icon
         .icon_name
         .strip_prefix("KeepDeleted:lost:")
         .map(str::to_owned)
   };
   draw_row(h, n).into_iter().filter_map(kind).collect()
}

/// Draws a message; returns the texts below it and whether it is marked.
fn draw(h: &mut TestHarnessV2<KeepDeleted>, n: u64) -> (Vec<String>, bool) {
   let (mut texts, mut red) = (Vec::new(), false);
   for op in draw_row(h, n) {
      match op {
         UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(_))) => red = true,
         UiOp::PushElement(UiElement::Column(b)) => {
            texts.extend(b.children.into_iter().skip(1).map(|c| {
               match c {
                  UiLeafElement::Text(t) => t.text,
                  other => panic!("{other:?}"),
               }
            }));
         },
         UiOp::Hide => texts.push("hidden".to_owned()),
         other => panic!("{other:?}"),
      }
   }
   (texts, red)
}

fn started() -> TestHarnessV2<KeepDeleted> {
   let mut h = TestHarnessV2::<KeepDeleted>::new();
   h.host_mut().v1.unix_ms = 1_798_120_860_000;
   h.enable().unwrap();
   h
}

/// The same storage in a Discord that starts anew.
fn restart(h: &mut TestHarnessV2<KeepDeleted>, later_secs: u64) -> TestHarnessV2<KeepDeleted> {
   let mut next = TestHarnessV2::<KeepDeleted>::new();
   next.host_mut().v1.store = std::mem::take(&mut h.host_mut().v1.store);
   next.host_mut().v1.unix_ms = h.host().v1.unix_ms + later_secs * 1_000;
   next.enable().unwrap();
   next
}

fn none() -> (Vec<String>, bool) {
   (Vec::new(), false)
}

#[test]
fn deleted_messages_stand_where_they_were_after_a_restart() {
   let mut h = started();
   for n in 1..=5 {
      say(&mut h, n, &format!("text {n}\\nsecond\\\\line"));
   }
   remove(&mut h, 2);
   remove(&mut h, 3);
   assert_eq!(draw(&mut h, 2), (Vec::new(), true), "Discord still has it");
   assert_eq!(draw(&mut h, 1), none());

   let mut h = restart(&mut h, 60);
   for n in [1, 4, 5] {
      say(&mut h, n, "there");
   }
   let (texts, red) = draw(&mut h, 1);
   assert!(!red);
   assert_eq!(texts, [
      "u2",
      "14:00",
      "text 2\nsecond\\line",
      "u3",
      "14:00",
      "text 3\nsecond\\line"
   ]);
   assert_eq!(kinds(&mut h, 1), ["R:0:2:a_2", "R:1:3:a_3"]);
   assert_eq!((draw(&mut h, 4), draw(&mut h, 5)), (none(), none()));

   // Discord had one in its own cache after all.
   say(&mut h, 3, "text 3");
   assert_eq!(draw(&mut h, 3), (Vec::new(), true));
   assert_eq!(draw(&mut h, 1).0[0], "u2");
   assert_eq!(draw(&mut h, 1).0.len(), 3);
   // The same element, found by its other name.
   let mut node = row(&format!("message-row-{}", BASE + 1));
   node.automation_id = Some(format!("chat-messages-{CHANNEL}-{}", BASE + 1));
   assert_eq!(h.dispatch_ui(&node).len(), 1);
   node.matched_target_idx = 2;
   assert!(h.dispatch_ui(&node).is_empty(), "not drawn twice");

   let mut h = restart(&mut h, 25 * 3_600);
   say(&mut h, 1, "there");
   assert_eq!(draw(&mut h, 1), none(), "24 hours are over");
   assert!(h.host().v1.store.values().all(|v| !v.contains("text")));
   say(&mut h, 2, "text 2");
   assert_eq!(draw(&mut h, 2).0, ["hidden"], "Discord still had it");
   let h = restart(&mut h, 8 * 24 * 3_600);
   assert!(h.host().v1.store.is_empty());
}

#[test]
fn a_message_the_new_list_came_without_is_drawn_instead() {
   let mut h = started();
   for n in 1..=4 {
      say(&mut h, n, "x");
   }
   remove(&mut h, 2);
   remove(&mut h, 3);
   for _ in 0..10 {
      for n in 1..=4 {
         assert_eq!(draw(&mut h, n).0.len(), 0, "all are there");
      }
      for n in (1..=4).rev() {
         assert_eq!(draw(&mut h, n).0.len(), 0, "in any order");
      }
      // Scrolled: only a part is on screen.
      draw(&mut h, 1);
      draw(&mut h, 1);
      assert_eq!(draw(&mut h, 1), none());
      for n in 1..=4 {
         draw(&mut h, n);
      }
   }
   for _ in 0..3 {
      draw(&mut h, 1);
      draw(&mut h, 4);
   }
   assert_eq!(draw(&mut h, 1).0.len(), 6);
   // The last message has none after it that could tell.
   remove(&mut h, 4);
   draw(&mut h, 4);
   for _ in 0..8 {
      draw(&mut h, 1);
   }
   assert_eq!(draw(&mut h, 1).0.len(), 9);
}

#[test]
fn cleared_messages_stay_away_after_a_restart() {
   let mut h = started();
   for n in 1..=4 {
      say(&mut h, n, "secret");
   }
   remove(&mut h, 2);
   remove(&mut h, 3);
   let mut h = restart(&mut h, 1);
   say(&mut h, 1, "there");
   let target = MenuTarget {
      kind:       MenuKind::Message,
      guild_id:   None,
      channel_id: Some(CHANNEL.to_string()),
      message_id: Some((BASE + 1).to_string()),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   };
   let items = h.dispatch_build_menu_items(&target);
   assert_eq!(items.len(), 1);
   h.dispatch_menu_click(&items[0].item_id, &target);
   assert_eq!(draw(&mut h, 1), none());
   assert!(h.dispatch_build_menu_items(&target).is_empty());
   assert!(
      h.host().v1.store.values().all(|v| !v.contains("secret")),
      "the text is off the disk"
   );
   let mut h = restart(&mut h, 1);
   say(&mut h, 2, "secret");
   assert_eq!(draw(&mut h, 2).0, ["hidden"], "Discord still had it");
}

#[test]
fn a_large_log_is_read_bit_by_bit_and_never_logged() {
   let mut h = started();
   for n in 1..=1_500 {
      say(&mut h, n, &format!("private {}", "x".repeat(300)));
      remove(&mut h, n);
   }
   assert!(!h.plugin().unsaved);
   let bytes: usize = h.host().v1.store.values().map(String::len).sum();
   assert!(bytes < 460 * 1_024, "{bytes}");
   let mut h = restart(&mut h, 60);
   assert!(!h.plugin().log.is_ready());
   let timer = *h.host().active_timers.keys().next().expect("goes on");
   for _ in 0..70 {
      h.dispatch_timer(timer, 0);
   }
   assert!(h.plugin().log.is_ready() && h.host().active_timers.is_empty());
   say(&mut h, 0, "there");
   let (texts, _) = draw(&mut h, 0);
   assert_eq!(texts[0], "94 more deleted messages");
   assert!(texts.iter().any(|t| t == "u1495"));
   // Clearing many takes more than one call, also on disk.
   let target = MenuTarget {
      kind:       MenuKind::Channel,
      guild_id:   None,
      channel_id: Some(CHANNEL.to_string()),
      message_id: None,
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   };
   h.dispatch_menu_click("keepDeleted.clearChannel", &target);
   assert_eq!(draw(&mut h, 0), none(), "at once");
   let timer = *h.host().active_timers.keys().next().expect("goes on");
   for _ in 0..100 {
      h.dispatch_timer(timer, 0);
   }
   assert!(h.host().active_timers.is_empty());
   assert!(h.host().v1.store.values().all(|v| !v.contains("private")));
   assert!(h.host().v1.logs.iter().all(|(_, l)| !l.contains("private")));
}

#[test]
fn what_a_message_says_is_read_as_discord_shows_it() {
   let read = |json: &str| {
      let json = crate::kept::read(json)?.json?;
      crate::kept::text(&json, usize::MAX)
   };
   let text = read(
      r#"{"id":"1","channel_id":"2","author":{"id":"7","username":"u","global_name":"U"},"member":{"nick":"N"},
      "mentions":[{"id":"8","username":"x","global_name":"X"}],"attachments":[{"filename":"a.png"}],"sticker_items":[{"name":"s"}],
      "content":"a < b <@8> <@!9> <a:wave:10> <:no> <#5> <"}"#,
   )
   .expect("a text");
   assert_eq!(text.name, "N");
   assert_eq!(text.content, "a < b @X <@!9> :wave: <:no> <#5> <");
   assert_eq!(text.extra, "[a.png]\n[Sticker: s]");
   assert!(read(r#"{"id":"1","channel_id":"2","author":{"id":"7"},"content":null}"#).is_none());
   let hidden = r#"{"id":"1","channel_id":"2","author":{"id":"7"},"content":"x","flags":64}"#;
   assert!(crate::kept::read(hidden).is_none(), "ephemeral");
}

#[test]
fn messages_of_one_author_stand_together() {
   let mut h = started();
   for n in 101..=106 {
      say(&mut h, n, "x");
   }
   for n in [102, 103, 105] {
      remove(&mut h, n);
   }
   let mut h = restart(&mut h, 60);
   for n in [101, 104, 105, 106] {
      say(&mut h, n, "x");
   }
   assert_eq!(kinds(&mut h, 101), ["R", "R"], "the author is above");
   remove(&mut h, 101);
   assert_eq!(kinds(&mut h, 101), ["P", "P"], "the row is red already");
   // Without knowing who wrote the one above.
   let mut h = restart(&mut h, 60);
   say(&mut h, 1, "x");
   assert_eq!(kinds(&mut h, 1), ["R:0:100:a_100", "R", "R", "R"]);
}

#[test]
fn lines_of_the_first_version_are_read() {
   let mut h = TestHarnessV2::<KeepDeleted>::new();
   h.host_mut().v1.unix_ms = 1_798_120_860_000;
   let line = format!(
      "0\n{}\t1798120800\t{CHANNEL}\tR\tu2\t[a.png]\ta\\nb",
      BASE + 2
   );
   h.host_mut().v1.store.insert("log.0".to_owned(), line);
   h.enable().unwrap();
   say(&mut h, 1, "x");
   assert_eq!(draw(&mut h, 1).0, ["u2", "14:00", "a\nb\n[a.png]"]);
   assert_eq!(kinds(&mut h, 1), ["R:0:0:"]);
   page_came(&mut h);
   assert_eq!(draw(&mut h, 1), none(), "the host gives them back, too");
}

fn page_came(h: &mut TestHarnessV2<KeepDeleted>) {
   h.dispatch_gateway(&GatewayEvent {
      name:            "PHENCORD_MESSAGE_PAGE".to_owned(),
      payload_json:    format!(r#"{{"channel_id":"{CHANNEL}"}}"#),
      current_user_id: None,
   });
}

/// The host reads the same file in its tests.
#[test]
fn a_message_is_written_as_the_host_reads_it() {
   let mut h = started();
   h.dispatch_incoming(&format!(
      r#"{{"id":"{BASE}","channel_id":"{CHANNEL}","type":19,"flags":0,"pinned":false,"embeds":[],"components":[],"edited_timestamp":null,
      "author":{{"id":"7","username":"u","global_name":"U","avatar":"a_7","discriminator":"0","public_flags":0,"primary_guild":null}},
      "member":{{"nick":"N","roles":[]}},"mentions":[{{"id":"8","username":"x","global_name":"X","avatar":null,"member":{{}}}}],
      "attachments":[{{"filename":"a.png"}}],"message_reference":{{"message_id":"5"}},"referenced_message":null,"nonce":"9",
      "content":"a \"b\"\n\\ <@8>"}}"#
   ));
   remove(&mut h, 0);
   assert_eq!(
      h.host().v1.store["log.0"],
      include_str!("../testdata/log.txt")
   );
}

#[test]
fn messages_the_host_gave_back_are_marked_and_not_drawn_again() {
   let mut h = started();
   for n in 1..=4 {
      say(&mut h, n, "x");
   }
   remove(&mut h, 2);
   remove(&mut h, 3);
   let mut h = restart(&mut h, 60);
   say(&mut h, 1, "x");
   assert_eq!(draw(&mut h, 1).0.len(), 6, "from Discord's own cache");
   page_came(&mut h);
   assert_eq!(draw(&mut h, 1), none());
   for (n, look) in [(2, "R"), (3, "P"), (5, "R")] {
      let id = BASE + n;
      h.dispatch_incoming(&format!(
         r#"{{"id":"{id}","channel_id":"{CHANNEL}","author":{{"id":"{n}","username":"u"}},"content":"x","phencord_deleted":"{look}"}}"#
      ));
   }
   assert_eq!(draw(&mut h, 2), (Vec::new(), true));
   assert_eq!(draw(&mut h, 5), (Vec::new(), true), "not in the log yet");
   assert!(
      h.host().v1.store.values().all(|v| !v.contains("phencord")),
      "the mark is not saved"
   );
}

#[test]
fn long_parts_are_left_out_and_lines_stay_whole() {
   let read = |json: String| crate::kept::read(&json).unwrap().json.unwrap();
   let message = |rest: &str| {
      format!(r#"{{"id":"1","channel_id":"2","author":{{"id":"7","username":"u"}},{rest}}}"#)
   };
   let long = "x".repeat(9_000);
   let json = read(message(&format!(
      r#""content":"c","attachments":[{{"url":"{long}"}}],"embeds":[{{"title":"t"}}],"poll":{{"a":
      1}}"#
   )));
   assert_eq!(
      json,
      r#"{"author":{"id":"7","username":"u"},"content":"c","embeds":[{"title":"t"}]}"#
   );
   let json = read(message(&format!(
      r#""content":"{}","embeds":[{{}}]"#,
      "\\u0001".repeat(16_000)
   )));
   assert!(
      json.len() < 41_000 && !json.contains("embeds"),
      "{}",
      json.len()
   );
   assert!(json.bytes().all(|b| !b.is_ascii_control()));
}

#[test]
fn the_toolbar_of_a_deleted_message_only_clears_it() {
   let mut h = started();
   for n in [1, 2] {
      say(&mut h, n, "x");
   }
   remove(&mut h, 2);
   let bar = |n: u64| {
      let mut bar = row("bar");
      bar.matched_target_idx = 3;
      bar.ancestors = vec![UiAncestorInfo {
         id_name:       Some("msg".to_owned()),
         id_number:     Some(BASE + n),
         automation_id: None,
         label:         None,
      }];
      bar
   };
   assert!(h.dispatch_ui(&bar(1)).is_empty());
   let ops = h.dispatch_ui(&bar(2));
   let [
      UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(only))),
      UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(button))),
   ] = &ops[..]
   else {
      panic!("{ops:?}");
   };
   assert_eq!(only.icon_name, "KeepDeleted:only");
   assert_eq!(button.tooltip.as_deref(), Some("Clear history"));
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    button.action_id.clone(),
      target_id:    button.target_id.clone(),
      payload_json: None,
   });
   assert!(h.dispatch_ui(&bar(2)).is_empty());
   assert_eq!(draw(&mut h, 2).0, ["hidden"]);
}

#[test]
fn the_menu_of_a_deleted_message_loses_what_does_nothing() {
   let mut h = started();
   say(&mut h, 1, "x");
   remove(&mut h, 1);
   let target = MenuTarget {
      kind:       MenuKind::Message,
      guild_id:   None,
      channel_id: Some(CHANNEL.to_string()),
      message_id: Some((BASE + 1).to_string()),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   };
   let items = h.dispatch_build_menu_items(&target);
   let without = |item: &DynamicMenuItem| MenuRowStyle::decode(item.sublabel.as_deref()).without;
   let all: Vec<String> = items.iter().flat_map(without).collect();
   assert_eq!(all.len(), 10);
   assert!(all.iter().any(|id| id == "reply") && all.iter().all(|id| id != "copy-text"));
}

#[test]
fn whom_the_user_ignores_is_not_read() {
   let read = |field: &str| {
      let json =
         format!(r#"{{"id":"1","channel_id":"2","author":{{"id":"7"}},"content":"x"{field}}}"#);
      crate::kept::read(&json).is_some()
   };
   assert!(read(""));
   assert!(!read(r#","phencord_ignored":true"#));
}
