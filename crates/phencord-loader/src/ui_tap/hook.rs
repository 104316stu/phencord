//! The two detours of the UI tap and the per-thread stack of `Div`s being laid out.

use std::cell::RefCell;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use super::node::{names_of, UiNode};
use super::raw::IdPath;
use super::table::{id_key, path_key, Hit, Learned, Names, Table, MAX_PARENT_LEVELS};
use super::text::UiText;
use super::{TapSyms, ACTIVE, GENERATION, MAIN_WINDOW, SYMS, TABLE};

pub(super) static ORIG_DIV_LAYOUT: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_TEXT_MODEL: AtomicUsize = AtomicUsize::new(0);

/// `Window::with_image_cache(window, &image_cache, &mut closure) -> LayoutId` for a `Div`.
type DivLayoutFn = unsafe extern "C-unwind" fn(*mut c_void, *const c_void, *const usize) -> u64;
/// Text model builder `(model, &layout, &mut text, &mut runs, window)`.
type TextModelFn =
    unsafe extern "C-unwind" fn(*mut u8, *const c_void, *mut u8, *mut c_void, *mut c_void) -> usize;

/// Words of the closure `with_image_cache` gets: `&mut Div` and `&Option<&GlobalElementId>` (the
/// others are the children, the inspector id, `cx` and the output slot).
const CLOSURE_DIV: usize = 0;
const CLOSURE_GLOBAL_ID: usize = 2;

/// A `Div` whose layout is in progress on this thread.
struct Frame {
    inter: *mut u8,
    /// The `Div`'s `GlobalElementId`, live while its layout runs; `None` without an element id.
    path: Option<IdPath>,
    /// Identity across frames, for `ParentOf` (see [`element_key`]).
    key: u64,
    /// Child `Div`s laid out so far, the position of the next one.
    calls: u32,
    /// Plugins whose text scope includes this `Div`.
    scopes: u64,
}

/// Snapshot of the global table for this thread, plus what was learned with it.
#[derive(Default)]
struct Local {
    generation: u64,
    table: Option<Arc<Table>>,
    learned: Learned,
    scratch: Vec<Hit>,
}

thread_local! {
    static STACK: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
    static LOCAL: RefCell<Local> = RefCell::new(Local::default());
}

fn table() -> Option<Arc<Table>> {
    let generation = GENERATION.load(Ordering::Acquire);
    LOCAL.with_borrow_mut(|l| {
        if l.generation != generation || l.table.is_none() {
            let table = TABLE
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            // Learned hits name plugin slots and targets, which stay while the plugins do.
            let both = l.table.as_deref().zip(table.as_deref());
            if !both.is_some_and(|(old, new)| old.same_plugins(&new.plugins)) {
                l.learned.clear();
            }
            l.table = table;
            l.generation = generation;
        }
        l.table.clone()
    })
}

/// Pops the frame pushed for a `Div` once its layout returned (or unwound).
struct PopGuard;

impl Drop for PopGuard {
    fn drop(&mut self) {
        STACK.with_borrow_mut(|s| {
            s.pop();
        });
    }
}

pub(super) unsafe extern "C-unwind" fn div_layout_detour(
    window: *mut c_void,
    image_cache: *const c_void,
    closure: *const usize,
) -> u64 {
    // SAFETY: `ORIG_DIV_LAYOUT` holds the trampoline, published before the hook went live.
    let orig: DivLayoutFn = unsafe { std::mem::transmute(ORIG_DIV_LAYOUT.load(Ordering::Acquire)) };
    if !ACTIVE.load(Ordering::Relaxed) || closure.is_null() {
        // SAFETY: unchanged call of the original.
        return unsafe { orig(window, image_cache, closure) };
    }
    // SAFETY: Discord calls this on its UI thread with a live window and the closure described
    // at `CLOSURE_DIV`, before the `Div` is laid out.
    let pushed =
        catch_unwind(AssertUnwindSafe(|| unsafe { before_div(window, closure) })).unwrap_or(false);
    let _pop = pushed.then_some(PopGuard);
    // SAFETY: unchanged call of the original.
    unsafe { orig(window, image_cache, closure) }
}

/// Matches the `Div` against the plugins, calls them, and pushes its frame. Returns whether a
/// frame was pushed.
unsafe fn before_div(window: *mut c_void, closure: *const usize) -> bool {
    let Some(syms) = SYMS.get() else {
        return false;
    };
    // SAFETY: per `div_layout_detour`, word `CLOSURE_DIV` is the `&mut Div` about to be laid out.
    let div = unsafe { *closure.add(CLOSURE_DIV) } as *mut u8;
    if div.is_null() {
        return false;
    }
    // SAFETY: `div` is a live `Div`; the accessor returns its `Interactivity`.
    let inter = unsafe { (syms.div_interactivity)(div) };
    if inter.is_null() {
        return false;
    }
    // SAFETY: `inter` is live for the whole layout of `div`.
    let (id, automation, label) = unsafe { names_of(inter, syms) };
    // SAFETY: `closure` is the layout closure of `div`; its id path lives as long as the layout.
    let path = unsafe { global_id(closure) };
    if id.is_some_and(|id| id.name == "workspace") {
        MAIN_WINDOW.store(window as usize, Ordering::Release);
        #[cfg(target_os = "windows")]
        if crate::native_input::needs_ui_attach() {
            crate::native_input::ensure_ui_thread_hook();
        }
    }
    let Some(table) = table() else {
        return false;
    };
    let names = Names {
        id: id.map(|i| i.name),
        automation,
        label,
    };
    let (parent, outer, up) = STACK.with_borrow_mut(|s| {
        let outer = s.iter().rev().find_map(|f| f.path).map(IdPath::len);
        // Keys of the `Div`s around, nearest first, for nested `ParentOf`s.
        let mut up = [None; MAX_PARENT_LEVELS];
        for (slot, f) in up.iter_mut().zip(s.iter().rev()) {
            *slot = Some(f.key);
        }
        let parent = s.last_mut().map(|p| {
            p.calls += 1;
            (p.key, p.calls, p.scopes)
        });
        (parent, outer, up)
    });
    let key = element_key(id.map(|i| (i.name, i.number)), parent.map(|p| (p.0, p.1)));
    // The `Div` answers for itself and for the components between it and the `Div` around it,
    // whose ids sit in its path between the two (`embed-article-…` around an embed's box).
    let each_name = |f: &mut dyn FnMut(Names<'_>)| {
        f(names);
        if let Some(p) = path {
            for i in wrapper_depths(p.len(), outer) {
                // SAFETY: the path is live for the layout of `div` and `i < len`.
                if let Some(w) = unsafe { p.get(i) } {
                    f(Names {
                        id: Some(w.name),
                        ..Names::default()
                    });
                }
            }
        }
    };

    let mut hits = Vec::new();
    each_name(&mut |n| table.direct.find(n, &mut hits));
    let scopes = LOCAL.with_borrow_mut(|l| {
        if let Some(learned) = l.learned.get(key) {
            hits.extend_from_slice(learned);
        }
        let mut scratch = std::mem::take(&mut l.scratch);
        scratch.clear();
        each_name(&mut |n| table.inner.find(n, &mut scratch));
        if !scratch.is_empty() && learn(&mut l.learned, &table, &up, &scratch) {
            super::refresh::learned(Instant::now());
        }
        let mut own = 0;
        each_name(&mut |n| own |= table.scope_mask(n, &mut scratch));
        let around = path.into_iter().flat_map(|p| {
            // SAFETY: the path is live for the layout of `div` and every `i < len`.
            (0..p.len().saturating_sub(1)).filter_map(move |i| unsafe { p.get(i) })
        });
        let inherited = inherited_scopes(
            &table,
            parent.map(|p| p.2),
            around.map(|a| a.name),
            &mut scratch,
        );
        l.scratch = scratch;
        inherited | own
    });

    if !hits.is_empty() {
        hits.sort_unstable();
        hits.dedup();
        call_plugins(&table, syms, div, inter, path, &hits);
    }
    STACK.with_borrow_mut(|s| {
        s.push(Frame {
            inter,
            path,
            key,
            calls: 0,
            scopes,
        })
    });
    true
}

/// Teaches the containers `hits` name, each as many levels up as its `ParentOf`s say. Returns
/// whether something new was learned.
fn learn(learned: &mut Learned, table: &Table, up: &[Option<u64>], hits: &[Hit]) -> bool {
    let mut new = false;
    for (level, key) in up.iter().enumerate() {
        let Some(key) = *key else {
            break;
        };
        let at: Vec<Hit> = hits
            .iter()
            .copied()
            .filter(|&h| table.levels(h) == level + 1)
            .collect();
        if !at.is_empty() {
            new |= learned.learn(key, &at);
        }
    }
    new
}

/// Text scopes a `Div` gets from around it: its parent's. A list row is laid out in a pass of its
/// own, without frames around it, so a pass root takes them from the ids `around` it in its path.
fn inherited_scopes<'n>(
    table: &Table,
    parent: Option<u64>,
    around: impl Iterator<Item = &'n str>,
    scratch: &mut Vec<Hit>,
) -> u64 {
    match parent {
        Some(scopes) => scopes,
        None => around.fold(0, |mask, id| {
            let names = Names {
                id: Some(id),
                ..Names::default()
            };
            mask | table.scope_mask(names, scratch)
        }),
    }
}

/// Identity of an element across frames: its id, or for elements without one the key of its
/// parent and its position among the parent's children laid out so far.
fn element_key(id: Option<(&str, Option<u64>)>, parent: Option<(u64, u32)>) -> u64 {
    match (id, parent) {
        (Some((name, number)), _) => id_key(name, number),
        (None, Some((parent_key, ordinal))) => path_key(parent_key, ordinal),
        (None, None) => path_key(0, 0),
    }
}

/// Depths in a `Div`'s id path of the components between it and the nearest `Div` with an id
/// around it, whose path is `outer` ids long; none without such a `Div`.
fn wrapper_depths(len: usize, outer: Option<usize>) -> std::ops::Range<usize> {
    match outer {
        Some(from) if from < len => from..len - 1,
        _ => 0..0,
    }
}

/// `GlobalElementId` of the `Div` the closure lays out, `None` when it has no element id.
///
/// # Safety
/// `closure` must be the closure `with_image_cache` got for a `Div` (see `CLOSURE_GLOBAL_ID`).
unsafe fn global_id(closure: *const usize) -> Option<IdPath> {
    // SAFETY: per the contract the word is `&Option<&GlobalElementId>`; null is `None`.
    unsafe {
        let opt = *closure.add(CLOSURE_GLOBAL_ID) as *const *const u8;
        if opt.is_null() {
            return None;
        }
        IdPath::read(*opt)
    }
}

/// The `Div`s being laid out, nearest first, and the id path of the nearest one with an id.
fn ancestors() -> (Vec<*mut u8>, Option<IdPath>) {
    STACK.with_borrow(|s| {
        (
            s.iter().rev().map(|f| f.inter).collect(),
            s.iter().rev().find_map(|f| f.path),
        )
    })
}

fn call_plugins(
    table: &Table,
    syms: &'static TapSyms,
    div: *mut u8,
    inter: *mut u8,
    path: Option<IdPath>,
    hits: &[Hit],
) {
    let (ancestors, outer) = ancestors();
    // Without its own id, the `Div`'s path names everything around it.
    let around = path.map(IdPath::without_last).or(outer);
    for &hit in hits {
        let plugin = table.plugins[hit.slot];
        // SAFETY: `div` and `inter` stay live and unborrowed until the original lays `div` out,
        // which happens after this call; `ancestors` and `around` describe what is around it.
        let mut node = unsafe {
            UiNode::new(
                div,
                inter,
                table.target(hit),
                plugin.index,
                syms,
                &ancestors,
                around,
            )
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            crate::plugins::call_on_ui(plugin.index, &mut node, &table.config);
        }));
        if result.is_err() {
            log::warn!("ui_tap: plugin #{} panicked in on_ui", plugin.index);
        }
    }
}

pub(super) unsafe extern "C-unwind" fn text_model_detour(
    model: *mut u8,
    layout: *const c_void,
    text: *mut u8,
    runs: *mut c_void,
    window: *mut c_void,
) -> usize {
    // SAFETY: `ORIG_TEXT_MODEL` holds the trampoline, published before the hook went live.
    let orig: TextModelFn = unsafe { std::mem::transmute(ORIG_TEXT_MODEL.load(Ordering::Acquire)) };
    // SAFETY: unchanged call of the original.
    let ret = unsafe { orig(model, layout, text, runs, window) };
    if ACTIVE.load(Ordering::Relaxed) && !model.is_null() {
        // SAFETY: the original just built `model`; nothing else uses it before this returns.
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe { after_text(model) }));
    }
    ret
}

unsafe fn after_text(model: *mut u8) {
    let mask = STACK.with_borrow(|s| s.last().map_or(0, |f| f.scopes));
    if mask == 0 {
        return;
    }
    let (Some(syms), Some(table)) = (SYMS.get(), table()) else {
        return;
    };
    let (ancestors, path) = ancestors();
    for (slot, plugin) in table.plugins.iter().enumerate() {
        if slot >= u64::BITS as usize || mask & (1 << slot) == 0 {
            continue;
        }
        // SAFETY: `model` is the text model the original just built, owned by Discord's caller
        // and not used by anybody else until this detour returns.
        let mut text = unsafe { UiText::new(model, syms, &ancestors, path) };
        let result = catch_unwind(AssertUnwindSafe(|| {
            crate::plugins::call_on_ui_text(plugin.index, &mut text, &table.config);
        }));
        if result.is_err() {
            log::warn!("ui_tap: plugin #{} panicked in on_ui_text", plugin.index);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, PoisonError};

    use super::{element_key, inherited_scopes, learn, table, wrapper_depths, LOCAL};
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
}
