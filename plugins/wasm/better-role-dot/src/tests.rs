//! Unit tests for `BetterRoleDot`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   DispatchPhase,
   Grant,
   GrantV2,
   MouseButton,
   SettingValue,
   TextContext,
   UiAncestorInfo,
   UiColor,
   UiMouseEvent,
   UiNodeSnapshot,
   UiOp,
   UiTextOp,
   UiTextSnapshot,
   testing::TestHarnessV2,
};

use crate::{
   BetterRoleDot,
   MAX_COLORS,
};

const MESSAGE: u64 = 130_000_000_000_000_001;
const PERSON: u64 = 110_000_000_000_000_002;
const TEAL: u32 = 0x4FD1_C5FF;

fn ancestor(name: &str, number: Option<u64>) -> UiAncestorInfo {
   UiAncestorInfo {
      id_name:       (!name.is_empty()).then(|| name.to_owned()),
      id_number:     number,
      automation_id: None,
      label:         None,
   }
}

/// The two elements Discord draws a dot with, somewhere in `around`. Tells what
/// the plugin does with the element around them.
fn dot(
   h: &mut TestHarnessV2<BetterRoleDot>,
   color: u32,
   around: &[(&str, Option<u64>)],
) -> Vec<UiOp> {
   let mut node = UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some("el".to_owned()),
      id_number:          Some(11_120_846_330_948_756_362),
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    Some(0x9797_9FFF),
      view_id:            None,
      nearest_id:         None,
      ancestors:          around
         .iter()
         .map(|&(name, id)| ancestor(name, id))
         .collect(),
   };
   assert!(h.dispatch_ui(&node).is_empty());
   let mut clicked = node.clone();
   (clicked.id_name, clicked.id_number) = (Some(around[0].0.to_owned()), around[0].1);
   clicked.ancestors.remove(0);
   clicked.matched_target_idx = if around[0].0 == "{}-{}" { 1 } else { 2 };
   node.ancestors.insert(0, ancestor("el", node.id_number));
   node.id_name = None;
   node.id_number = None;
   node.child_count = 0;
   node.background_rgba = Some(color);
   assert!(h.dispatch_ui(&node).is_empty());
   if usize::from(clicked.matched_target_idx) >= h.host().ui_targets.len() {
      return Vec::new();
   }
   h.dispatch_ui(&clicked)
}

fn copies(ops: &[UiOp]) -> Option<&str> {
   match ops {
      [] => None,
      [UiOp::AttachMouseDown(binding)] => binding.target_id.as_deref(),
      other => panic!("{other:?}"),
   }
}

fn text(
   h: &mut TestHarnessV2<BetterRoleDot>,
   context: TextContext,
   path: &[&str],
) -> Option<UiColor> {
   let ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text: "Mia".to_owned(),
      context,
      has_plain_color: true,
      id_path: path.iter().map(|&id| id.to_owned()).collect(),
      ancestor_divs: 3,
      runs: Vec::new(),
   });
   match ops[..] {
      [] => None,
      [UiTextOp::SetColor(ref color)] => Some(color.clone()),
      ref other => panic!("{other:?}"),
   }
}

const IN_CHAT: [(&str, Option<u64>); 6] = [
   ("{}-{}", Some(2_970_639_713_580_813_527)),
   ("", None),
   ("el", Some(9)),
   ("el", Some(6)),
   ("chat-visit-{}", Some(8)),
   ("msg", Some(MESSAGE)),
];
const IN_LIST: [(&str, Option<u64>); 2] = [("{}-{}", Some(7)), ("member", Some(PERSON))];
const ON_PROFILE: [(&str, Option<u64>); 4] = [
   ("el", Some(5)),
   ("profile-body", None),
   ("profile-popout", None),
   ("profile-loading", Some(PERSON)),
];

#[test]
fn manifest_matches_catalog() {
   let m = BetterRoleDot::manifest_v2();
   assert_eq!(m.base.id, "betterRoleDot");
   assert_eq!(m.base.name, "BetterRoleDot");
   assert_eq!(m.base.needs, vec![Grant::Notifications]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::UiTapText,
      GrantV2::UiTapMouse,
      GrantV2::ClipboardWrite
   ]);
   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, ["bothStyles", "copyRoleColorInProfilePopout"]);
}

#[test]
fn a_click_on_a_dot_copies_its_color() {
   let mut h = TestHarnessV2::<BetterRoleDot>::new();
   h.enable().unwrap();
   assert_eq!(copies(&dot(&mut h, TEAL, &IN_CHAT)), Some("#4fd1c5"));
   assert_eq!(copies(&dot(&mut h, TEAL, &IN_LIST)), Some("#4fd1c5"));
   assert_eq!(
      copies(&dot(&mut h, 0x4FD1_C500, &[("{}-{}", Some(3))])),
      None
   );

   // On a profile only when it is asked for.
   assert_eq!(copies(&dot(&mut h, TEAL, &ON_PROFILE)), None);
   h.set_setting("copyRoleColorInProfilePopout", SettingValue::Bool(true));
   assert_eq!(copies(&dot(&mut h, TEAL, &ON_PROFILE)), Some("#4fd1c5"));

   let mut click = UiMouseEvent {
      action_id:    "role-dot-copy".to_owned(),
      target_id:    Some("#4fd1c5".to_owned()),
      button:       MouseButton::Left,
      phase:        DispatchPhase::Bubble,
      shift:        false,
      ctrl:         false,
      alt:          false,
      meta:         false,
      payload_json: None,
      clicks:       1,
   };
   assert!(h.dispatch_ui_mouse_action(&click).stop_propagation);
   assert_eq!(h.host().clipboard_writes, ["#4fd1c5"]);
   assert_eq!(h.host().typed_toasts.len(), 1);
   click.action_id = "other".to_owned();
   assert!(!h.dispatch_ui_mouse_action(&click).stop_propagation);
   assert_eq!(h.host().clipboard_writes.len(), 1);
}

#[test]
fn names_take_the_color_of_the_dot_next_to_them() {
   let mut h = TestHarnessV2::<BetterRoleDot>::new();
   h.enable().unwrap();
   dot(&mut h, TEAL, &IN_CHAT);
   assert!(h.host().ui_text_scopes.is_empty());

   h.set_setting("bothStyles", SettingValue::Bool(true));
   assert_eq!(h.host().ui_text_scopes.len(), 2);
   dot(&mut h, TEAL, &IN_CHAT);
   dot(&mut h, 0xFFB3_7AFF, &IN_LIST);
   // The message this one answers has a dot too, and so may its words.
   let in_reply = [&IN_CHAT[..2], &IN_CHAT[3..]].concat();
   dot(&mut h, 0xB39B_FFFF, &in_reply);
   let mut in_words = IN_CHAT.to_vec();
   in_words.insert(2, ("message-content-1", None));
   dot(&mut h, 0xB39B_FFFF, &in_words);

   let author = format!("message-author-{MESSAGE}");
   let member = format!("mh.0.kmember-list-rows.k{PERSON}.kmb-{PERSON}.1.0.0");
   let rgba = |color| Some(UiColor::Rgba(color));
   assert_eq!(
      text(&mut h, TextContext::MessageAuthor, &["msg", &author]),
      rgba(TEAL)
   );
   assert_eq!(text(&mut h, TextContext::ReplyAuthor, &["msg", "el"]), None);
   assert_eq!(
      text(&mut h, TextContext::MemberList, &[
         "member-list",
         "member",
         &member
      ]),
      rgba(0xFFB3_7AFF)
   );
   // The words of the message and the status under a name stay.
   let content = format!("message-content-{MESSAGE}");
   assert_eq!(text(&mut h, TextContext::Unknown, &["msg", &content]), None);
   assert_eq!(
      text(&mut h, TextContext::MemberList, &[
         "member-list",
         "member",
         "el"
      ]),
      None
   );
   assert_eq!(
      text(&mut h, TextContext::MessageAuthor, &[
         "msg",
         "message-author-5"
      ]),
      None
   );

   for id in 0..(MAX_COLORS + 9) as u64 {
      dot(&mut h, TEAL, &[("", None), ("member", Some(PERSON + id))]);
   }
   assert_eq!(h.plugin().colors.map.len(), MAX_COLORS);
   h.disable();
   assert!(h.plugin().colors.map.is_empty());
   assert!(h.host().ui_targets.is_empty());
   assert!(h.host().ui_text_scopes.is_empty());
}

/// The dot and the name were laid out before its circle.
#[test]
fn a_new_color_is_drawn_at_once_and_a_known_one_is_left_alone() {
   let mut h = TestHarnessV2::<BetterRoleDot>::new();
   h.enable().unwrap();
   h.set_setting("bothStyles", SettingValue::Bool(true));
   let mut drawn = h.host().v1.refresh_requests;
   for (color, is_new) in [
      (TEAL, true),
      (TEAL, false),
      (0xFFB3_7AFF, true),
      (0xFFB3_7AFF, false),
   ] {
      dot(&mut h, color, &IN_CHAT);
      let now = h.host().v1.refresh_requests;
      assert_eq!(now > drawn, is_new, "{color:08x}");
      drawn = now;
   }
}

fn layout_node(h: &mut TestHarnessV2<BetterRoleDot>, name: &str, number: Option<u64>) {
   assert!(
      h.dispatch_ui(&UiNodeSnapshot {
         node_handle:        1,
         matched_target_idx: 2,
         id_name:            Some(name.to_owned()),
         id_number:          number,
         automation_id:      None,
         label:              None,
         child_count:        0,
         background_rgba:    None,
         view_id:            None,
         nearest_id:         None,
         ancestors:          Vec::new(),
      })
      .is_empty()
   );
}

#[test]
fn member_colors_stay_on_their_server_and_clear_when_a_role_is_removed() {
   const SERVER_A: u64 = 200_000_000_000_000_001;
   const SERVER_B: u64 = 200_000_000_000_000_002;
   const OTHER: u64 = 110_000_000_000_000_003;
   const PEACH: u32 = 0xFFB3_7AFF;

   let mut h = TestHarnessV2::<BetterRoleDot>::new();
   h.enable().unwrap();
   h.set_setting("bothStyles", SettingValue::Bool(true));

   let member = format!("mh.0.kmember-list-rows.k{PERSON}.kmb-{PERSON}.1.0.0");
   let member_color = |h: &mut TestHarnessV2<BetterRoleDot>| {
      text(h, TextContext::MemberList, &[
         "member-list",
         "member",
         &member,
      ])
   };

   // Server A: person has a teal role dot.
   layout_node(&mut h, "channel-list-box", Some(SERVER_A));
   layout_node(&mut h, "member", Some(PERSON));
   dot(&mut h, TEAL, &IN_LIST);
   layout_node(&mut h, "member", Some(OTHER));
   assert_eq!(member_color(&mut h), Some(UiColor::Rgba(TEAL)));

   // Steady state: person still has their dot, so no extra refresh happens.
   let refreshes = h.host().v1.refresh_requests;
   layout_node(&mut h, "member", Some(PERSON));
   dot(&mut h, TEAL, &IN_LIST);
   layout_node(&mut h, "member", Some(OTHER));
   assert_eq!(h.host().v1.refresh_requests, refreshes);
   assert_eq!(member_color(&mut h), Some(UiColor::Rgba(TEAL)));

   // Server B: no dot on this server, so Server A's teal must not bleed over.
   layout_node(&mut h, "channel-list-box", Some(SERVER_B));
   assert_eq!(member_color(&mut h), None);

   // Server B gives the same person a different color without overwriting
   // Server A.
   layout_node(&mut h, "member", Some(PERSON));
   dot(&mut h, PEACH, &IN_LIST);
   assert_eq!(member_color(&mut h), Some(UiColor::Rgba(PEACH)));

   // Group DM: no server roles, so member names stay uncolored.
   layout_node(&mut h, "dm-list-box", None);
   assert_eq!(member_color(&mut h), None);

   // Back on Server A, teal is still there until the role is removed.
   layout_node(&mut h, "channel-list-box", Some(SERVER_A));
   assert_eq!(member_color(&mut h), Some(UiColor::Rgba(TEAL)));

   // The role goes. Discord lays out only this row, first the dot and then the
   // name, and the dot does not come.
   let refreshes = h.host().v1.refresh_requests;
   layout_node(&mut h, "member", Some(PERSON));
   assert_eq!(member_color(&mut h), None);
   assert_eq!(member_color(&mut h), None);
   assert_eq!(h.host().v1.refresh_requests, refreshes);

   // The other server is not concerned.
   layout_node(&mut h, "channel-list-box", Some(SERVER_B));
   assert_eq!(member_color(&mut h), Some(UiColor::Rgba(PEACH)));
}
