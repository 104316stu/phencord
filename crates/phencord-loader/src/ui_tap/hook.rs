//! The two detours of the UI tap and the per-thread stack of `Div`s being laid out.

use std::cell::RefCell;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

mod reply;

use reply::{advance_reply_bar, REPLY_NONE};

use super::node::{names_of, UiNode};
use super::raw::IdPath;
use super::table::{id_key, path_key, Hit, Learned, Names, Table, MAX_PARENT_LEVELS};
use super::text::{TextContext, UiText};
use super::{TapSyms, ACTIVE, GENERATION, SYMS, TABLE};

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
    /// 1-based ordinal of this `Div` among its parent `Div`'s children (`0` for a pass root).
    ordinal: u32,
    /// Direct texts laid out inside this `Div` so far.
    texts: u32,
    /// Byte length of the `member-avatar-*` label seen inside this `member` `Div`.
    member_avatar_label_len: u16,
    /// Reply-bar state tracked on `el#BODY` (`REPLY_*`).
    reply_bar: u8,
    /// Whether this `Div` is the reply author `el` inside `el#BODY`.
    reply_author: bool,
    /// Whether this `Div`'s own element id name is `"el"`.
    is_el: bool,
    /// Whether this `Div`'s own element id name is `"member"`.
    is_member: bool,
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
        #[cfg(target_os = "windows")]
        if crate::native_input::needs_ui_attach() {
            crate::native_input::ensure_ui_thread_hook();
        }
        super::refresh::saw_main_window(window as usize);
    }
    let Some(table) = table() else {
        return false;
    };
    let names = Names {
        id: id.map(|i| i.name),
        automation,
        label,
    };
    let is_el = id.is_some_and(|i| i.name == "el");
    let is_member = id.is_some_and(|i| i.name == "member");
    let mut reply_author = false;
    let (parent, outer, up) = STACK.with_borrow_mut(|s| {
        let outer = s.iter().rev().find_map(|f| f.path).map(IdPath::len);
        // Keys of the `Div`s around, nearest first, for nested `ParentOf`s.
        let mut up = [None; MAX_PARENT_LEVELS];
        for (slot, f) in up.iter_mut().zip(s.iter().rev()) {
            *slot = Some(f.key);
        }
        let parent = s.last_mut().map(|p| {
            p.calls += 1;
            if p.scopes != 0 && p.is_el {
                reply_author = advance_reply_bar(
                    &mut p.reply_bar,
                    p.calls,
                    is_el,
                    label.is_some(),
                    // SAFETY: `div` is a live `Div` not yet laid out (see `before_div`).
                    || unsafe { super::raw::children_len(div) == 0 },
                );
            }
            (p.key, p.calls, p.scopes)
        });
        if parent.is_some_and(|p| p.2 != 0)
            && id.is_some_and(|i| i.name.starts_with("member-avatar-"))
        {
            if let Some(lbl) = label {
                if let Some(member) = s.iter_mut().rev().take(3).find(|f| f.is_member) {
                    member.member_avatar_label_len = u16::try_from(lbl.len()).unwrap_or(0);
                }
            }
        }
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
    let ordinal = parent.map_or(0, |p| p.1);
    STACK.with_borrow_mut(|s| {
        s.push(Frame {
            inter,
            path,
            key,
            calls: 0,
            ordinal,
            texts: 0,
            member_avatar_label_len: 0,
            reply_bar: REPLY_NONE,
            reply_author,
            is_el,
            is_member,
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

/// Enclosing `Div`s for a text being laid out, its id path, and the layout context captured from
/// the top frame (advancing its direct text count once per text).
fn text_ancestors() -> (Vec<*mut u8>, Option<IdPath>, TextContext) {
    STACK.with_borrow_mut(|s| {
        let top = s.last_mut().map(|f| {
            f.texts = f.texts.saturating_add(1);
            (f.ordinal, f.texts, f.reply_author)
        });
        let ctx = match top {
            Some((div_ordinal, text_ordinal, is_reply_author)) => {
                let member_avatar_label_len = s
                    .iter()
                    .rev()
                    .take(4)
                    .find(|f| f.is_member)
                    .map_or(0, |f| usize::from(f.member_avatar_label_len));
                TextContext {
                    div_ordinal,
                    text_ordinal,
                    is_reply_author,
                    member_avatar_label_len,
                }
            }
            None => TextContext::default(),
        };
        (
            s.iter().rev().map(|f| f.inter).collect(),
            s.iter().rev().find_map(|f| f.path),
            ctx,
        )
    })
}

unsafe fn after_text(model: *mut u8) {
    let mask = STACK.with_borrow(|s| s.last().map_or(0, |f| f.scopes));
    if mask == 0 {
        return;
    }
    let (Some(syms), Some(table)) = (SYMS.get(), table()) else {
        return;
    };
    let (ancestors, path, text_ctx) = text_ancestors();
    for (slot, plugin) in table.plugins.iter().enumerate() {
        if slot >= u64::BITS as usize || mask & (1 << slot) == 0 {
            continue;
        }
        // SAFETY: `model` is the text model the original just built, owned by Discord's caller
        // and not used by anybody else until this detour returns.
        let mut text = unsafe { UiText::new(model, syms, &ancestors, path, text_ctx) };
        let result = catch_unwind(AssertUnwindSafe(|| {
            crate::plugins::call_on_ui_text(plugin.index, &mut text, &table.config);
        }));
        if result.is_err() {
            log::warn!("ui_tap: plugin #{} panicked in on_ui_text", plugin.index);
        }
    }
}

#[cfg(test)]
mod tests;
