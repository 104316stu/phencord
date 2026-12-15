//! Real-`Div` byte-buffer tests for `before_div_with`: raw `SmallVec` children count wiring and
//! per-ordinal `element_key` separation for learned `ParentOf` containers.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

use super::{before_div_with, text_ancestors, PopGuard, LOCAL, STACK};
use crate::plugins::api::UiTarget;
use crate::plugins::UiPlugin;
use crate::ui_tap::table::{id_key, path_key, Table};
use crate::ui_tap::{TapSyms, GENERATION, TABLE};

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

fn make_div(name: Option<&str>, label: Option<&str>, children: usize) -> [u8; 0x100] {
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
}

fn enter(div: &mut [u8; 0x100]) -> PopGuard {
    let closure = [div.as_mut_ptr() as usize, 0, 0];
    // SAFETY: `div` holds a valid test `Div` + `Interactivity` and `closure` has null global id.
    let pushed = unsafe { before_div_with(ptr::null_mut::<c_void>(), closure.as_ptr(), &SYMS) };
    assert!(pushed);
    PopGuard
}

#[test]
fn before_div_and_text_ancestors_wire_raw_children_len_into_text_context() {
    let _g = crate::ui_tap::refresh::tests::setup(Some(true), Some(true));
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

/// Catches H11: `before_div_with` must pass `meta.ordinal` (not `0`) into `element_key` so a
/// `ParentOf` container learned under unnamed child ordinal 2 does not collide with ordinal 1.
#[test]
fn before_div_distinguishes_unnamed_siblings_by_ordinal_for_learned_containers() {
    const INNER: UiTarget = UiTarget::Id("target-child");
    const CONTAINER: UiTarget = UiTarget::ParentOf(&INNER);

    let _g = crate::ui_tap::refresh::tests::setup(Some(true), Some(true));
    let plugins = vec![UiPlugin {
        index: 1,
        id: "parent-of-test",
        targets: &[CONTAINER],
        text_scopes: &[],
    }];
    *TABLE.write().unwrap_or_else(PoisonError::into_inner) =
        Some(Arc::new(Table::new(plugins, Arc::default())));
    GENERATION.fetch_add(1, Ordering::AcqRel);
    STACK.with_borrow_mut(Vec::clear);
    LOCAL.with_borrow_mut(|l| l.learned = Default::default());

    let mut root = make_div(Some("root"), None, 2);
    let _g_root = enter(&mut root);
    let mut first = make_div(None, None, 0);
    drop(enter(&mut first));
    let mut second = make_div(None, None, 1);
    {
        let _g_second = enter(&mut second);
        let mut target = make_div(Some("target-child"), None, 0);
        drop(enter(&mut target));
    }
    drop(_g_root);

    let root_key = id_key("root", None);
    let (ord0, ord1, ord2) = LOCAL.with_borrow(|l| {
        (
            l.learned.get(path_key(root_key, 0)).is_some(),
            l.learned.get(path_key(root_key, 1)).is_some(),
            l.learned.get(path_key(root_key, 2)).is_some(),
        )
    });
    assert!(!ord0, "ordinal 0 must not be learned for child 2");
    assert!(!ord1, "unnamed sibling at ordinal 1 must not inherit ordinal 2's learned hit");
    assert!(ord2, "unnamed container at ordinal 2 must be learned under its own ordinal");
}
