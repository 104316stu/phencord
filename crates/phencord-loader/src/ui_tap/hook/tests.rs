use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

use super::{
    advance_reply_bar, element_key, inherited_scopes, learn, table, wrapper_depths, LOCAL,
    REPLY_NONE,
};
use crate::plugins::api::UiTarget;
use crate::plugins::UiPlugin;
use crate::ui_tap::table::{id_key, path_key, Hit, Learned, Table};
use crate::ui_tap::{GENERATION, TABLE};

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

/// Runs `advance_reply_bar` over a sequence of `(is_el, has_label, is_empty)` direct children of
/// `el#BODY` (starting at 1-based ordinal 1) and returns the flags per child.
fn run_body(children: &[(bool, bool, bool)]) -> Vec<bool> {
    let mut state = REPLY_NONE;
    children
        .iter()
        .enumerate()
        .map(|(i, &(is_el, has_label, empty))| {
            advance_reply_bar(&mut state, (i + 1) as u32, is_el, has_label, || empty)
        })
        .collect()
}

#[test]
fn reply_bar_picks_only_the_reply_author_across_cozy_compact_and_buttons() {
    // Cozy reply: bg, Jump To Reply (empty), 16x16 avatar, @Ally, excerpt, 40x40 avatar, header, btn.
    assert_eq!(
        run_body(&[
            (false, false, false),
            (true, true, true),
            (true, false, false),
            (true, true, false),
            (true, true, false),
            (true, false, false),
            (false, false, false),
            (true, true, false),
        ]),
        [false, false, false, true, false, false, false, false]
    );
    // Compact reply: bg, Jump To Reply (empty), @Ally, excerpt, compact line, button.
    assert_eq!(
        run_body(&[
            (false, false, false),
            (true, true, true),
            (true, true, false),
            (true, true, false),
            (false, false, false),
            (true, true, false),
        ]),
        [false, false, true, false, false, false]
    );
    // Cozy attachment-only reply (no Jump To Reply): bg, 16x16 avatar, Ally, "Click to see attachment".
    assert_eq!(
        run_body(&[
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (true, true, false),
        ]),
        [false, false, true, false]
    );
    // Normal cozy message with buttons: bg, 40x40 avatar, unnamed header wrapper, body, Click me, Docs.
    assert_eq!(
        run_body(&[
            (false, false, false),
            (true, false, false),
            (false, false, false),
            (false, false, false),
            (true, true, false),
            (true, true, false),
        ]),
        [false, false, false, false, false, false]
    );
    // Grouped message with empty text and two buttons (non-empty el at ordinal 2): never matches.
    assert_eq!(
        run_body(&[
            (false, false, false),
            (true, true, false),
            (true, true, false),
        ]),
        [false, false, false]
    );
    // Grouped message with text and a button: never matches.
    assert_eq!(
        run_body(&[
            (false, false, false),
            (false, false, false),
            (true, true, false),
        ]),
        [false, false, false]
    );
}
