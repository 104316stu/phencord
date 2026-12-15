use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

use super::frames::{enter_div, next_text_context, FrameMeta};
use super::reply::{advance_reply_bar, REPLY_NONE};
use super::{
    before_div_with, element_key, inherited_scopes, learn, table, text_ancestors, wrapper_depths,
    PopGuard, LOCAL, STACK,
};
use crate::plugins::api::UiTarget;
use crate::plugins::UiPlugin;
use crate::ui_tap::table::{id_key, path_key, Hit, Learned, Table};
use crate::ui_tap::{TapSyms, TextContext, GENERATION, TABLE};

#[test]
fn learned_containers_stay_while_the_plugins_do() {
    let _g = crate::ui_tap::refresh::tests::setup(Some(true), Some(true));
    let a = UiPlugin {
        index: 1,
        id: "a",
        targets: &[],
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
    LOCAL.with_borrow_mut(|l| l.learned.learn(7, &[Hit { slot: 0, target: 0 }]));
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
        index: 3,
        id: "around",
        targets: &[AROUND, BOX],
        text_scopes: &[],
    }];
    let t = Table::new(plugins, Arc::default());
    let (around, inner) = (Hit { slot: 0, target: 0 }, Hit { slot: 0, target: 1 });
    let mut l = Learned::default();
    let up = [Some(10), Some(20), Some(30), None];
    assert!(learn(&mut l, &t, &up, &[around, inner]));
    assert_eq!(l.get(10), Some(&[inner][..]));
    assert_eq!(l.get(20), Some(&[around][..]));
    assert_eq!(l.get(30), None);
    assert!(!learn(&mut l, &t, &up, &[around, inner]));
    // Without a grandparent only the parent is learned.
    let mut l = Learned::default();
    assert!(learn(
        &mut l,
        &t,
        &[Some(10), None, None, None],
        &[around, inner]
    ));
    assert_eq!((l.get(10), l.get(20)), (Some(&[inner][..]), None));
}

#[test]
fn pass_roots_take_text_scopes_from_their_path() {
    let plugins = vec![UiPlugin {
        index: 1,
        id: "member",
        targets: &[],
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

/// Runs `advance_reply_bar` over a sequence of `(is_el, has_label, child_count)` direct children
/// of `el#BODY` (starting at 1-based ordinal 1) and returns the flags per child.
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
    // Cozy reply: bg, Jump To Reply (0), 16x16 avatar (6), @Ally (5), excerpt (1), 40x40 avatar, header, btn (1).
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
    // Compact reply: bg, Jump To Reply (0), @Ally (5), excerpt (1), compact line, button (1).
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
    // Cozy attachment-only reply (no spine): bg, 16x16 avatar (6), Erin (5), Server Tag (5), "Click to see attachment" (1).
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
    // Compact attachment/embed/sticker-only reply (no spine, no avatar): bg, Erin (5) at ordinal 2,
    // Server Tag (5), "Click to see attachment" (1).
    assert_eq!(
        run_body(&[
            (false, false, 0),
            (true, true, 5),
            (true, true, 5),
            (true, true, 1),
        ]),
        [false, true, false, false]
    );
    // Normal cozy message with buttons: bg, 40x40 avatar, unnamed header wrapper, body, Click me (1), Docs (2).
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
    // Grouped message with empty text and plain/link buttons (1 or 2 children at ordinal 2): never matches,
    // even if a 5-child element follows at ordinal 3 (a 1-child button must not act as a spine).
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
    // Spine followed by a 1-child placeholder (no 5-child author el): never matches.
    assert_eq!(
        run_body(&[(false, false, 0), (true, true, 0), (true, true, 1)]),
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
    let mut meta = enter_div(stack, id, label, || children);
    meta.scopes = scopes;
    stack.push(meta);
}

#[test]
fn frames_build_text_context_for_replies_buttons_and_slash_commands() {
    let mut s = Vec::new();
    // Cozy reply (`tree-replies-buttons.json`): el#BODY -> bg, Jump To Reply (0), unlabelled avatar (6), @Ally (5), excerpt (1).
    push_meta(&mut s, Some("el"), None, 6, 1);
    push_meta(&mut s, None, None, 0, 1);
    s.pop();
    push_meta(&mut s, Some("el"), Some("Jump To Reply"), 0, 1);
    s.pop();
    push_meta(&mut s, Some("el"), None, 6, 1);
    assert!(!next_text_context(&mut s).is_reply_author, "avatar must not take the reply author slot");
    s.pop();
    push_meta(&mut s, Some("el"), Some("@Ally"), 5, 1);
    assert_eq!(
        next_text_context(&mut s),
        TextContext {
            div_ordinal: 4,
            text_ordinal: 1,
            is_reply_author: true,
            member_avatar_label_len: 0,
        }
    );
    s.pop();
    push_meta(&mut s, Some("el"), Some("Does anyone know?"), 1, 1);
    assert_eq!(
        next_text_context(&mut s),
        TextContext {
            div_ordinal: 5,
            text_ordinal: 1,
            is_reply_author: false,
            member_avatar_label_len: 0,
        }
    );
    s.pop();
    s.pop();

    // Compact attachment-only reply (`tree-compact-attreply.json`): fresh row resets counters.
    push_meta(&mut s, Some("el"), None, 5, 1);
    push_meta(&mut s, None, None, 0, 1);
    s.pop();
    push_meta(&mut s, Some("el"), Some("Erin"), 5, 1);
    assert_eq!(
        next_text_context(&mut s),
        TextContext {
            div_ordinal: 2,
            text_ordinal: 1,
            is_reply_author: true,
            member_avatar_label_len: 0,
        }
    );
    s.pop();
    push_meta(&mut s, Some("el"), Some("Server Tag: LAB"), 5, 1);
    assert!(!next_text_context(&mut s).is_reply_author);
    s.pop();
    push_meta(&mut s, Some("el"), Some("Click to see attachment"), 1, 1);
    assert!(!next_text_context(&mut s).is_reply_author);
    s.pop();
    s.pop();

    // Slash-command line (`tree-edge3.json`): invoker at ordinal 2, Server Tag at 3, command at 4.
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
    // Member row (`tree-members.json`): member -> {}/play -> member-avatar-1 (len 17), then texts.
    push_meta(&mut s, Some("member"), Some("helperbot, Online APPbot App"), 3, 1);
    push_meta(&mut s, Some("{}/play"), None, 1, 1);
    push_meta(&mut s, Some("member-avatar-1"), Some("helperbot, Online"), 1, 1);
    s.pop();
    s.pop();
    assert_eq!(
        next_text_context(&mut s),
        TextContext {
            div_ordinal: 0,
            text_ordinal: 1,
            is_reply_author: false,
            member_avatar_label_len: 17,
        }
    );
    assert_eq!(
        next_text_context(&mut s),
        TextContext {
            div_ordinal: 0,
            text_ordinal: 2,
            is_reply_author: false,
            member_avatar_label_len: 17,
        }
    );
    // Nested DisplayName/name (3 frames below member): own text_ordinal starts at 1 (not member's
    // count) and still sees member's avatar length within the 4-frame lookup window.
    push_meta(&mut s, Some("mh.0.kmember-list-rows"), Some("Member 22"), 1, 1);
    push_meta(&mut s, None, None, 1, 1);
    push_meta(&mut s, Some("name"), Some("Member 22"), 1, 1);
    assert_eq!(
        next_text_context(&mut s),
        TextContext {
            div_ordinal: 1,
            text_ordinal: 1,
            is_reply_author: false,
            member_avatar_label_len: 17,
        }
    );
    s.pop();
    s.pop();
    s.pop();
    // Returning to `member` continues its own text counter untouched by nested Div texts.
    assert_eq!(next_text_context(&mut s).text_ordinal, 3);
    s.pop();

    // Next member row starts with clean counters and its own avatar label length.
    push_meta(&mut s, Some("member"), Some("dave Dave"), 2, 1);
    push_meta(&mut s, Some("member-avatar-2"), Some("dave"), 1, 1);
    s.pop();
    assert_eq!(
        next_text_context(&mut s),
        TextContext {
            div_ordinal: 0,
            text_ordinal: 1,
            is_reply_author: false,
            member_avatar_label_len: 4,
        }
    );
    s.pop();
}

#[test]
fn before_div_and_text_ancestors_wire_raw_children_len_into_text_context() {
    let _g = crate::ui_tap::refresh::tests::setup(Some(true), Some(true));
    unsafe extern "C" fn embedded_inter(div: *mut u8) -> *mut u8 {
        // SAFETY: test `Div` buffers store their fake `Interactivity` at `+0x90`.
        unsafe { div.add(0x90) }
    }
    static SYMS: TapSyms = TapSyms {
        div_layout: 0,
        text_model: None,
        div_interactivity: embedded_inter,
        element_id_off: 0,
        style_off: 0,
        automation_id_off: Some(0x28),
        display_off: None,
    };
    let plugins = vec![UiPlugin {
        index: 1,
        id: "irc",
        targets: &[],
        text_scopes: &[UiTarget::Id("el"), UiTarget::Id("member")],
    }];
    *TABLE.write().unwrap_or_else(PoisonError::into_inner) =
        Some(Arc::new(Table::new(plugins, Arc::default())));
    GENERATION.fetch_add(1, Ordering::AcqRel);
    STACK.with_borrow_mut(Vec::clear);

    let make_div = |name: Option<&str>, label: Option<&str>, children: usize| {
        let mut buf = [0u8; 0x100];
        // SmallVec<[AnyElement; 2]> at +0x40: inline cap at +0x80 (<= 2), or heap len at +0x48 with cap > 2.
        // SAFETY: `buf` is 0x100 bytes; all writes stay inside `+0x40..+0xf0`.
        unsafe {
            if children <= 2 {
                buf.as_mut_ptr().add(0x80).cast::<usize>().write_unaligned(children);
            } else {
                buf.as_mut_ptr().add(0x80).cast::<usize>().write_unaligned(8);
                buf.as_mut_ptr().add(0x48).cast::<usize>().write_unaligned(children);
            }
            let inter = buf.as_mut_ptr().add(0x90);
            *inter = 0xff;
            *inter.add(0x28) = 0xff;
            *inter.add(0x40) = 0xff;
            if let Some(n) = name {
                let words = inter.cast::<u64>();
                words.write_unaligned(2); // ElementId::Name
                words.add(1).write_unaligned(0x18);
                words.add(2).write_unaligned(n.as_ptr() as u64);
                words.add(3).write_unaligned(n.len() as u64);
            }
            if let Some(l) = label {
                let words = inter.add(0x40).cast::<u64>();
                words.write_unaligned(0x18);
                words.add(1).write_unaligned(l.as_ptr() as u64);
                words.add(2).write_unaligned(l.len() as u64);
            }
        }
        buf
    };
    let enter = |div: &mut [u8; 0x100]| -> PopGuard {
        let closure = [div.as_mut_ptr() as usize, 0, 0];
        // SAFETY: `div` holds a valid test `Div` + `Interactivity` and `closure` has null global id.
        let pushed = unsafe { before_div_with(ptr::null_mut::<c_void>(), closure.as_ptr(), &SYMS) };
        assert!(pushed);
        PopGuard
    };

    // Compact attachment reply: 5-child author at ordinal 2 matches, 1-child button does not.
    let mut body = make_div(Some("el"), None, 5);
    let _g_body = enter(&mut body);
    let mut bg = make_div(None, None, 0);
    drop(enter(&mut bg));
    let mut erin = make_div(Some("el"), Some("Erin"), 5);
    {
        let _g_erin = enter(&mut erin);
        let (_, _, ctx) = text_ancestors();
        assert!(ctx.is_reply_author && ctx.div_ordinal == 2 && ctx.text_ordinal == 1);
    }
    drop(_g_body);

    // Grouped empty-content button (1 child at ordinal 2) must NOT be flagged as reply author.
    let mut body2 = make_div(Some("el"), None, 2);
    let _g_body2 = enter(&mut body2);
    let mut bg2 = make_div(None, None, 0);
    drop(enter(&mut bg2));
    let mut btn = make_div(Some("el"), Some("EmptyBtn1"), 1);
    {
        let _g_btn = enter(&mut btn);
        let (_, _, ctx) = text_ancestors();
        assert!(!ctx.is_reply_author && ctx.div_ordinal == 2);
    }
    drop(_g_body2);

    // Compact text reply: 0-child spine at ordinal 2 followed by 5-child author at ordinal 3.
    let mut body3 = make_div(Some("el"), None, 3);
    let _g_body3 = enter(&mut body3);
    let mut bg3 = make_div(None, None, 0);
    drop(enter(&mut bg3));
    let mut spine = make_div(Some("el"), Some("Jump To Reply"), 0);
    drop(enter(&mut spine));
    let mut ally = make_div(Some("el"), Some("@Ally"), 5);
    {
        let _g_ally = enter(&mut ally);
        let (_, _, ctx) = text_ancestors();
        assert!(ctx.is_reply_author && ctx.div_ordinal == 3);
    }
    drop(_g_body3);
}
