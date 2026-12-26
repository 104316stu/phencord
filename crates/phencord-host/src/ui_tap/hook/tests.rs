use std::sync::{
   Arc,
   PoisonError,
   atomic::Ordering,
};

use super::{
   LOCAL,
   element_key,
   frames::{
      FrameMeta,
      enter_div,
      keys_from_path,
      next_text_context,
   },
   inherited_scopes,
   learn,
   reply::{
      REPLY_NONE,
      advance_reply_bar,
   },
   table,
   wrapper_depths,
};
use crate::{
   plugins::{
      UiPlugin,
      api::UiTarget,
   },
   ui_tap::{
      GENERATION,
      TABLE,
      TextContext,
      table::{
         Hit,
         Learned,
         Table,
         id_key,
         path_key,
      },
   },
};

#[test]
fn learned_containers_stay_while_the_plugins_do() {
   let _g = crate::ui_tap::refresh::tests::setup_with_theme_lock(Some(true), Some(true));
   let a = UiPlugin {
      index:       1,
      id:          "a",
      targets:     &[],
      text_scopes: &[],
   };
   let b = UiPlugin {
      index: 2,
      id: "b",
      ..a
   };
   let publish = |plugins: Vec<UiPlugin>| {
      let new = Arc::new(Table::new(plugins, Arc::default()));
      *TABLE.write().unwrap_or_else(PoisonError::into_inner) = Some(new);
      GENERATION.fetch_add(1, Ordering::AcqRel);
      table();
   };
   let knows = || LOCAL.with_borrow(|l| l.learned.get(7).is_some());
   publish(vec![a]);
   LOCAL.with_borrow_mut(|l| {
      l.learned.learn(7, &[Hit {
         slot:   0,
         target: 0,
      }])
   });
   publish(vec![a]);
   assert!(knows(), "forgotten for a new config");
   publish(vec![a, b]);
   assert!(!knows(), "kept for other plugins");
}

#[test]
fn nested_parents_are_learned_at_their_level() {
   const BADGE: UiTarget = UiTarget::Id("mh-upper");
   const BOX: UiTarget = UiTarget::ParentOf(&BADGE);
   const AROUND: UiTarget = UiTarget::ParentOf(&BOX);
   let plugins = vec![UiPlugin {
      index:       3,
      id:          "around",
      targets:     &[AROUND, BOX],
      text_scopes: &[],
   }];
   let t = Table::new(plugins, Arc::default());
   let (around, inner) = (
      Hit {
         slot:   0,
         target: 0,
      },
      Hit {
         slot:   0,
         target: 1,
      },
   );
   let mut l = Learned::default();
   let up = [Some(10), Some(20), Some(30), None];
   assert!(learn(&mut l, &t, &up, &[around, inner]));
   assert_eq!(l.get(10), Some(&[inner][..]));
   assert_eq!(l.get(20), Some(&[around][..]));
   assert_eq!(l.get(30), None);
   assert!(!learn(&mut l, &t, &up, &[around, inner]));
   // Without a grandparent only the parent is learned.
   let mut l = Learned::default();
   assert!(learn(&mut l, &t, &[Some(10), None, None, None], &[
      around, inner
   ]));
   assert_eq!((l.get(10), l.get(20)), (Some(&[inner][..]), None));
}

#[test]
fn the_frame_around_a_picture_is_found_by_its_path() {
   // The picture of an attachment is laid out in a pass of its own.
   let around = [
      ("media-image-{}-{}-box", Some(7)),
      ("", Some(0)),
      ("el", Some(30)),
      ("el", Some(40)),
      ("el", Some(50)),
   ];
   assert_eq!(keys_from_path(around.into_iter()), [
      Some(id_key("media-image-{}-{}-box", Some(7))),
      Some(id_key("", Some(0))),
      Some(element_key(Some(("el", Some(30))), Some((1, 2)))),
      Some(element_key(Some(("el", Some(40))), None)),
   ]);
   assert_eq!(keys_from_path([("row", None)].into_iter()), [
      Some(id_key("row", None)),
      None,
      None,
      None
   ]);
}

#[test]
fn pass_roots_take_text_scopes_from_their_path() {
   let plugins = vec![UiPlugin {
      index:       1,
      id:          "member",
      targets:     &[],
      text_scopes: &[UiTarget::Id("member")],
   }];
   let t = Table::new(plugins, Arc::default());
   let mut scratch = Vec::new();
   let row = ["app", "member", "row"];
   assert_eq!(inherited_scopes(&t, None, row.into_iter(), &mut scratch), 1);
   assert_eq!(
      inherited_scopes(&t, None, ["app", "row"].into_iter(), &mut scratch),
      0
   );
   // Inside a frame only the parent's scopes count.
   assert_eq!(
      inherited_scopes(&t, Some(0), row.into_iter(), &mut scratch),
      0
   );
   assert_eq!(
      inherited_scopes(&t, Some(6), row.into_iter(), &mut scratch),
      6
   );
}

#[test]
fn element_key_prefers_the_id() {
   assert_eq!(
      element_key(Some(("msg", Some(4))), Some((9, 2))),
      id_key("msg", Some(4))
   );
   assert_eq!(element_key(None, Some((9, 2))), path_key(9, 2));
   assert_ne!(
      element_key(None, Some((9, 2))),
      element_key(None, Some((9, 3)))
   );
}

#[test]
fn wrappers_lie_between_the_outer_div_and_the_own_id() {
   assert_eq!(wrapper_depths(27, Some(25)), 25..26);
   assert!(wrapper_depths(26, Some(25)).is_empty());
   assert!(wrapper_depths(27, None).is_empty());
   assert!(wrapper_depths(3, Some(5)).is_empty());
}

/// Runs `advance_reply_bar` over a sequence of `(is_el, has_label,
/// child_count)` direct children of `el#BODY` (starting at 1-based ordinal 1)
/// and returns the flags per child.
fn run_body(children: &[(bool, bool, usize)]) -> Vec<bool> {
   let mut state = REPLY_NONE;
   children
      .iter()
      .enumerate()
      .map(|(i, &(is_el, has_label, count))| {
         advance_reply_bar(&mut state, (i + 1) as u32, is_el, has_label, || count)
      })
      .collect()
}

#[test]
fn reply_bar_picks_only_the_reply_author_across_cozy_compact_and_buttons() {
   // Cozy reply: bg, Jump To Reply (0), 16x16 avatar (6), @Ally (5), excerpt
   // (1), 40x40 avatar, header, btn (1).
   assert_eq!(
      run_body(&[
         (false, false, 0),
         (true, true, 0),
         (true, false, 6),
         (true, true, 5),
         (true, true, 1),
         (true, false, 6),
         (false, false, 1),
         (true, true, 1),
      ]),
      [false, false, false, true, false, false, false, false]
   );
   // Compact reply: bg, Jump To Reply (0), @Ally (5), excerpt (1), compact
   // line, button (1).
   assert_eq!(
      run_body(&[
         (false, false, 0),
         (true, true, 0),
         (true, true, 5),
         (true, true, 1),
         (false, false, 1),
         (true, true, 1),
      ]),
      [false, false, true, false, false, false]
   );
   // Cozy attachment-only reply (no spine): bg, 16x16 avatar (6), Erin (5),
   // Server Tag (5), "Click to see attachment" (1).
   assert_eq!(
      run_body(&[
         (false, false, 0),
         (true, false, 6),
         (true, true, 5),
         (true, true, 5),
         (true, true, 1),
      ]),
      [false, false, true, false, false]
   );
   // Compact attachment/embed/sticker-only reply (no spine, no avatar): bg,
   // Erin (5) at ordinal 2, Server Tag (5), "Click to see attachment" (1).
   assert_eq!(
      run_body(&[
         (false, false, 0),
         (true, true, 5),
         (true, true, 5),
         (true, true, 1),
      ]),
      [false, true, false, false]
   );
   // Normal cozy message with buttons: bg, 40x40 avatar, unnamed header
   // wrapper, body, Click me (1), Docs (2).
   assert_eq!(
      run_body(&[
         (false, false, 0),
         (true, false, 6),
         (false, false, 1),
         (false, false, 1),
         (true, true, 1),
         (true, true, 2),
      ]),
      [false, false, false, false, false, false]
   );
   // Grouped message with empty text and plain/link buttons (1 or 2 children at
   // ordinal 2): never matches, even if a 5-child element follows at ordinal 3
   // (a 1-child button must not act as a spine).
   assert_eq!(
      run_body(&[(false, false, 0), (true, true, 1), (true, true, 1)]),
      [false, false, false]
   );
   assert_eq!(
      run_body(&[(false, false, 0), (true, true, 1), (true, true, 5)]),
      [false, false, false]
   );
   assert_eq!(
      run_body(&[(false, false, 0), (true, true, 2), (true, true, 1)]),
      [false, false, false]
   );
   // Grouped message with text and a button: never matches.
   assert_eq!(
      run_body(&[(false, false, 0), (false, false, 1), (true, true, 1)]),
      [false, false, false]
   );
   // Spine followed by a 1-child placeholder (no 5-child author el): never
   // matches.
   assert_eq!(
      run_body(&[(false, false, 0), (true, true, 0), (true, true, 1)]),
      [false, false, false]
   );
   // Unlabelled avatar at ordinal 2 followed by a 1-child or 2-child labelled
   // button at ordinal 3 (not a 5-child reply author): never matches (catches
   // F1e).
   assert_eq!(
      run_body(&[(false, false, 0), (true, false, 6), (true, true, 1)]),
      [false, false, false]
   );
   assert_eq!(
      run_body(&[(false, false, 0), (true, false, 6), (true, true, 2)]),
      [false, false, false]
   );
}

fn push_meta(
   stack: &mut Vec<FrameMeta>,
   id: Option<&str>,
   label: Option<&str>,
   children: usize,
   scopes: u64,
) {
   let mut meta = enter_div(stack, id, None, label, || children);
   meta.scopes = scopes;
   stack.push(meta);
}

#[test]
fn frames_build_text_context_for_replies_buttons_and_slash_commands() {
   let mut s = Vec::new();
   // Cozy reply (`tree-replies-buttons.json`): el#BODY -> bg, Jump To Reply
   // (0), unlabelled avatar (6), @Ally (5), excerpt (1).
   push_meta(&mut s, Some("el"), None, 6, 1);
   push_meta(&mut s, None, None, 0, 1);
   s.pop();
   push_meta(&mut s, Some("el"), Some("Jump To Reply"), 0, 1);
   s.pop();
   push_meta(&mut s, Some("el"), None, 6, 1);
   assert!(
      !next_text_context(&mut s).is_reply_author,
      "avatar must not take the reply author slot"
   );
   s.pop();
   push_meta(&mut s, Some("el"), Some("@Ally"), 5, 1);
   assert_eq!(next_text_context(&mut s), TextContext {
      div_ordinal:             4,
      text_ordinal:            1,
      is_reply_author:         true,
      member_avatar_label_len: 0,
   });
   s.pop();
   push_meta(&mut s, Some("el"), Some("Does anyone know?"), 1, 1);
   assert_eq!(next_text_context(&mut s), TextContext {
      div_ordinal:             5,
      text_ordinal:            1,
      is_reply_author:         false,
      member_avatar_label_len: 0,
   });
   s.pop();
   s.pop();

   // Compact attachment-only reply (`tree-compact-attreply.json`): fresh row
   // resets counters.
   push_meta(&mut s, Some("el"), None, 5, 1);
   push_meta(&mut s, None, None, 0, 1);
   s.pop();
   push_meta(&mut s, Some("el"), Some("Erin"), 5, 1);
   assert_eq!(next_text_context(&mut s), TextContext {
      div_ordinal:             2,
      text_ordinal:            1,
      is_reply_author:         true,
      member_avatar_label_len: 0,
   });
   s.pop();
   push_meta(&mut s, Some("el"), Some("Server Tag: LAB"), 5, 1);
   assert!(!next_text_context(&mut s).is_reply_author);
   s.pop();
   push_meta(&mut s, Some("el"), Some("Click to see attachment"), 1, 1);
   assert!(!next_text_context(&mut s).is_reply_author);
   s.pop();
   s.pop();

   // Slash-command line (`tree-edge3.json`): invoker at ordinal 2, Server Tag
   // at 3, command at 4.
   push_meta(&mut s, Some("el"), None, 5, 1);
   push_meta(&mut s, None, None, 0, 1);
   s.pop();
   push_meta(&mut s, Some("el"), Some("Erin"), 5, 1);
   assert_eq!(next_text_context(&mut s).div_ordinal, 2);
   s.pop();
   push_meta(&mut s, Some("el"), Some("Server Tag: LAB"), 5, 1);
   assert_eq!(next_text_context(&mut s).div_ordinal, 3);
   s.pop();
   push_meta(&mut s, Some("el"), Some("roll"), 5, 1);
   assert_eq!(next_text_context(&mut s).div_ordinal, 4);
   s.pop();
   s.pop();
}

#[test]
fn frames_build_text_context_for_member_rows_and_nested_divs() {
   let mut s = Vec::new();
   // Member row (`tree-members.json`): member -> {}/play -> member-avatar-1
   // (len 17), then texts.
   push_meta(
      &mut s,
      Some("member"),
      Some("helperbot, Online APPbot App"),
      3,
      1,
   );
   push_meta(&mut s, Some("{}/play"), None, 1, 1);
   push_meta(
      &mut s,
      Some("member-avatar-1"),
      Some("helperbot, Online"),
      1,
      1,
   );
   s.pop();
   s.pop();
   assert_eq!(next_text_context(&mut s), TextContext {
      div_ordinal:             0,
      text_ordinal:            1,
      is_reply_author:         false,
      member_avatar_label_len: 17,
   });
   assert_eq!(next_text_context(&mut s), TextContext {
      div_ordinal:             0,
      text_ordinal:            2,
      is_reply_author:         false,
      member_avatar_label_len: 17,
   });
   // Nested DisplayName/name (3 frames below member): own text_ordinal starts
   // at 1 (not member's count) and still sees member's avatar length within the
   // 4-frame lookup window.
   push_meta(
      &mut s,
      Some("mh.0.kmember-list-rows"),
      Some("Member 22"),
      1,
      1,
   );
   push_meta(&mut s, None, None, 1, 1);
   push_meta(&mut s, Some("name"), Some("Member 22"), 1, 1);
   assert_eq!(next_text_context(&mut s), TextContext {
      div_ordinal:             1,
      text_ordinal:            1,
      is_reply_author:         false,
      member_avatar_label_len: 17,
   });
   s.pop();
   s.pop();
   s.pop();
   // Returning to `member` continues its own text counter untouched by nested
   // Div texts.
   assert_eq!(next_text_context(&mut s).text_ordinal, 3);
   s.pop();

   // Next member row starts with clean counters and its own avatar label
   // length.
   push_meta(&mut s, Some("member"), Some("dave Dave"), 2, 1);
   push_meta(&mut s, Some("member-avatar-2"), Some("dave"), 1, 1);
   s.pop();
   assert_eq!(next_text_context(&mut s), TextContext {
      div_ordinal:             0,
      text_ordinal:            1,
      is_reply_author:         false,
      member_avatar_label_len: 4,
   });
   s.pop();

   // Next member row with automation-only `member-avatar-` anchor records
   // avatar label length cleanly.
   let mut row = enter_div(&mut s, None, Some("member-row-2-0"), Some("eve Eve"), || 2);
   row.scopes = 1;
   s.push(row);
   let mut avatar = enter_div(&mut s, None, Some("member-avatar-2"), Some("eve"), || 1);
   avatar.scopes = 1;
   s.push(avatar);
   s.pop();
   assert_eq!(next_text_context(&mut s), TextContext {
      div_ordinal:             0,
      text_ordinal:            1,
      is_reply_author:         false,
      member_avatar_label_len: 3,
   });
   s.pop();

   // Non-`el` parent (e.g. `member` or unnamed container) must never run the
   // reply-bar state machine even when a 5-child labelled `el` sits at child
   // ordinal 2 (catches H10).
   for non_el in [Some("member"), None] {
      push_meta(&mut s, non_el, None, 2, 1);
      push_meta(&mut s, None, None, 0, 1);
      s.pop();
      push_meta(&mut s, Some("el"), Some("Erin"), 5, 1);
      assert!(
         !next_text_context(&mut s).is_reply_author,
         "reply-bar state only tracks `el` parents (got parent={non_el:?})"
      );
      s.pop();
      s.pop();
   }
}

#[test]
fn the_message_bar_is_found_however_it_is_wrapped() {
   use super::frames::message_bar;

   let (el, visit) = (Some("el"), Some("chat-visit-{}"));
   let direct = [(1, 8, el), (2, 9, el), (3, 2, visit)];
   assert_eq!(message_bar(direct.into_iter()), Some(1));
   let wrapped = [
      (0, 3, el),
      (1, 8, el),
      (9, 1, el),
      (2, 9, el),
      (3, 2, visit),
   ];
   assert_eq!(message_bar(wrapped.into_iter()), Some(1));
   // Never the column of the message, which stays without the mouse.
   let small = [(1, 3, el), (2, 9, el), (3, 2, visit)];
   assert_eq!(message_bar(small.into_iter()), None);
   assert_eq!(message_bar([(2, 9, el)].into_iter()), None);
   assert_eq!(message_bar(std::iter::empty()), None);
}
