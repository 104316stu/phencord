//! The two detours of the UI tap and the per-thread stack of `Div`s being laid
//! out.

use std::{
   cell::RefCell,
   ffi::c_void,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::{
      Arc,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
   time::Instant,
};

mod frames;
mod own;
mod reply;
mod slots;
mod text_detour;
mod wasm_tap;
mod wasm_tap_text;

use frames::{
   FrameMeta,
   HasMeta,
   element_key,
   inherited_scopes,
   learn,
   resolve_child_index,
   wrapper_depths,
};
use phencord_themes::ElementRules;
use slots::ChildSlots;
pub(super) use text_detour::text_model_detour;
#[cfg(test)]
use text_detour::{
   after_text,
   text_ancestors,
};

use super::{
   ACTIVE,
   GENERATION,
   SYMS,
   TABLE,
   THEME_GENERATION,
   THEME_RULES,
   TapSyms,
   node::names_of,
   raw::IdPath,
   table::{
      Hit,
      Learned,
      MAX_PARENT_LEVELS,
      Names,
      Table,
   },
   text,
   theme_rules::{
      self,
      FrameSnap,
   },
};

pub(super) static ORIG_DIV_LAYOUT: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_TEXT_MODEL: AtomicUsize = AtomicUsize::new(0);

/// `Window::with_image_cache(window, &image_cache, &mut closure) -> LayoutId`
/// for a `Div`.
type DivLayoutFn = unsafe extern "C-unwind" fn(*mut c_void, *const c_void, *const usize) -> u64;
/// Text model builder `(model, &layout, &mut text, &mut runs, window)`.
type TextModelFn =
   unsafe extern "C-unwind" fn(*mut u8, *const c_void, *mut u8, *mut c_void, *mut c_void) -> usize;

/// Words of the closure `with_image_cache` gets: `&mut Div` and
/// `&Option<&GlobalElementId>` (the others are the children, the inspector id,
/// `cx` and the output slot).
const CLOSURE_DIV: usize = 0;
const CLOSURE_GLOBAL_ID: usize = 2;

/// A `Div` whose layout is in progress on this thread.
struct Frame {
   inter:     *mut u8,
   /// The `Div`'s `GlobalElementId`, live while its layout runs; `None` without
   /// an element id.
   path:      Option<IdPath>,
   /// Depth of `Window::element_id_stack` when this `Div` entered (`0` if
   /// unavailable). Never caches a raw pointer into the stack because
   /// `SmallVec` can spill or reallocate across `orig`.
   stack_len: usize,
   /// Identity across frames, for `ParentOf` (see [`element_key`]).
   key:       u64,
   meta:      FrameMeta,
   slots:     ChildSlots,
}

impl HasMeta for Frame {
   fn meta(&self) -> &FrameMeta {
      &self.meta
   }

   fn meta_mut(&mut self) -> &mut FrameMeta {
      &mut self.meta
   }
}

/// Snapshot of the global table and theme rules for this thread, plus what was
/// learned with the table.
#[derive(Default)]
struct Local {
   generation:   u64,
   table:        Option<Arc<Table>>,
   theme_gen:    u64,
   theme_rules:  Option<Arc<ElementRules>>,
   learned:      Learned,
   scratch:      Vec<Hit>,
   wasm_gen:     u64,
   wasm_table:   Option<Arc<crate::wasm_v2_io::WasmUiTable>>,
   wasm_learned: Learned,
   wasm_hits:    Vec<crate::wasm_v2_io::WasmUiHit>,
   wasm_scratch: Vec<crate::wasm_v2_io::WasmUiHit>,
}

thread_local! {
    static STACK: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
    static LOCAL: RefCell<Local> = RefCell::new(Local::default());
}

fn table() -> Option<Arc<Table>> {
   let generation = GENERATION.load(Ordering::Acquire);
   LOCAL.with_borrow_mut(|l| {
      if l.generation != generation {
         let table = TABLE
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
         // Learned hits name plugin slots and targets, which stay while the
         // plugins do.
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

fn theme_rules() -> Option<Arc<ElementRules>> {
   let generation = THEME_GENERATION.load(Ordering::Acquire);
   LOCAL.with_borrow_mut(|l| {
      if l.theme_gen != generation {
         l.theme_rules = THEME_RULES
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
         l.theme_gen = generation;
      }
      l.theme_rules.clone()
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
   // SAFETY: `ORIG_DIV_LAYOUT` holds the trampoline, published before the hook
   // went live.
   let orig: DivLayoutFn = unsafe { std::mem::transmute(ORIG_DIV_LAYOUT.load(Ordering::Acquire)) };
   if !ACTIVE.load(Ordering::Relaxed) || closure.is_null() {
      // SAFETY: unchanged call of the original.
      return unsafe { orig(window, image_cache, closure) };
   }
   let _win_guard = crate::theme_node::enter_window(window);
   // SAFETY: Discord calls this on its UI thread with a live window and the
   // closure described at `CLOSURE_DIV`, before the `Div` is laid out.
   let pushed =
      catch_unwind(AssertUnwindSafe(|| unsafe { before_div(window, closure) })).unwrap_or(false);
   let _pop = pushed.then_some(PopGuard);
   // SAFETY: unchanged call of the original.
   unsafe { orig(window, image_cache, closure) }
}

/// Matches the `Div` against the plugins, calls them, and pushes its frame.
/// Returns whether a frame was pushed.
unsafe fn before_div(window: *mut c_void, closure: *const usize) -> bool {
   let Some(syms) = SYMS.get() else {
      return false;
   };
   // SAFETY: forwarded contract with the verified live `TapSyms`.
   unsafe { before_div_with(window, closure, syms) }
}

/// Shows what a message said before, if `div` is the box of its text. That has
/// no id, but is the first thing inside the component with the id
/// `message-content-<message>`.
///
/// # Safety
/// `div` must be a live `Div` that is not laid out yet, and `window` the one it
/// is laid out in.
unsafe fn add_old_edits(div: *mut u8, window: *mut c_void, syms: &'static TapSyms) {
   let Some(off) = syms.window_id_stack_off else {
      return;
   };
   // SAFETY: `off` is verified for this Discord, and `window` is live.
   let Some(path) = (unsafe { IdPath::from_window_stack(window.cast(), off) }) else {
      return;
   };
   let depth = path.len();
   if STACK.with_borrow(|s| s.last().is_some_and(|f| f.stack_len == depth)) {
      return;
   }
   // SAFETY: the stack is not changed while it is read.
   let id = unsafe { path.get(depth - 1) };
   let Some(message) = id.and_then(text::message_of) else {
      return;
   };
   text::enter_message(message, depth);
   if let Some(elem) = crate::gpui::old_edits::build(message) {
      // SAFETY: `div` is live and not laid out yet; `elem` was built for this
      // frame.
      unsafe {
         crate::gpui::old_edits::wrap_children(div);
         super::raw::insert_child(div, 0, elem);
      }
   }
}

/// Keeps the buttons of Discord over a deleted message from being seen in the
/// frame in which they are found. From the next one on, `keepDeleted` takes
/// them out.
///
/// # Safety
/// The `Div`s of `frames` must be live.
unsafe fn hide_native_bar(frames: &[Frame], bar: Option<u64>, syms: &TapSyms) {
   if !crate::theme_paint::gray::any() || !crate::plugin_bus::keeps_deleted() {
      return;
   }
   let Some(at) = frames.iter().rposition(|f| Some(f.key) == bar) else {
      return;
   };
   let message = frames[..at].iter().rev().find_map(|f| {
      // SAFETY: per the contract.
      let (id, ..) = unsafe { names_of(f.inter, syms) };
      id.filter(|id| id.name == "msg").and_then(|id| id.number)
   });
   if message.is_some_and(crate::theme_paint::gray::is_marked) {
      // SAFETY: per the contract; the offset was verified by sigscan.
      unsafe { crate::gpui::live_div::make_unseen(frames[at].inter, syms.style_off) };
   }
}

/// Core of [`before_div`], taking `syms` explicitly so tests can replay real
/// `Div` byte buffers.
unsafe fn before_div_with(
   window: *mut c_void,
   closure: *const usize,
   syms: &'static TapSyms,
) -> bool {
   // SAFETY: per `div_layout_detour`, word `CLOSURE_DIV` is the `&mut Div`
   // about to be laid out.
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
   // Injected `::before` / `::after` pseudo-elements push a lightweight
   // non-counted frame so sibling ordinals stay intact, no rules or plugins
   // re-run, and `after_text` leaves the pseudo-element's own `color` (or
   // GPUI-inherited host color) untouched.
   if id.is_some_and(|i| i.name.starts_with(crate::gpui::THEME_PSEUDO_ID_PREFIX)) {
      STACK.with_borrow_mut(|s| {
         s.push(Frame {
            inter,
            path: None,
            stack_len: 0,
            key: 0,
            meta: FrameMeta::pseudo(),
            slots: ChildSlots::empty(),
         });
      });
      return true;
   }
   if id.is_some_and(|i| i.name.starts_with(crate::gpui::UI_ICON_ID_PREFIX)) {
      // SAFETY: `inter` is a live `Interactivity` of a decorative `Ui::Icon`
      // `Div` not yet laid out.
      unsafe { super::listen::strip_icon_interactivity(inter, syms) };
   }
   // SAFETY: `closure` is the layout closure of `div`; its id path lives as
   // long as the layout.
   let path = unsafe { global_id(closure) };
   if let Some(id) = id {
      // SAFETY: `div` is live and not laid out yet, in the live `window`.
      unsafe { own::add(id, path, div, window) };
   } else if crate::gpui::old_edits::is_any() {
      // SAFETY: as above.
      unsafe { add_old_edits(div, window, syms) };
   }
   let table = table();
   let has_wasm_ui = crate::wasm_v2_io::has_any_ui_hook();
   let wasm_table = has_wasm_ui.then(wasm_tap::wasm_table).flatten();
   let rules = (!super::element_rules_poisoned())
      .then(theme_rules)
      .flatten();
   if table.is_none() && rules.is_none() && wasm_table.is_none() {
      return false;
   }
   let is_workspace_root = id.is_some_and(|i| i.name == "workspace");
   STACK.with_borrow(|s| wasm_tap::reset_frame_ops_if_root(s.len(), is_workspace_root));
   let names = Names {
      id: id.map(|i| i.name),
      automation,
      label,
   };
   let (
      parent_key,
      parent_scopes,
      parent_within,
      parent_wasm_scopes,
      parent_wasm_within,
      parent_child_count,
      parent_text_color,
      mut meta,
      slots,
      outer_depth,
      has_anon_frame,
      up,
      frame_snaps,
   ) = STACK.with_borrow_mut(|s| {
      let outer = s
         .iter()
         .rev()
         .filter(|f| f.meta.counted)
         .find_map(|f| f.path)
         .map(IdPath::len);
      let outer_stack = s
         .iter()
         .rev()
         .find(|f| f.meta.counted)
         .map(|f| f.stack_len)
         .filter(|&n| n > 0);
      // Combine named-ancestor depth and immediate stack depth so wrapper
      // components already matched on an anonymous `Div` are not matched a
      // second time on a named child `Div`.
      let outer_depth = match (outer, outer_stack) {
         (Some(a), Some(b)) => Some(a.max(b)),
         (a, b) => a.or(b),
      };
      let has_anon_frame = s.iter().any(|f| f.meta.counted && f.path.is_none());
      // Keys of the `Div`s around, nearest first, for nested `ParentOf`s.
      let mut up = [None; MAX_PARENT_LEVELS];
      for (slot, f) in up.iter_mut().zip(s.iter().rev()) {
         *slot = Some(f.key);
      }
      if id.is_some_and(|i| i.name == frames::BAR_TEXT) {
         let around = s.iter().rev().map(|f| {
            // SAFETY: the `Div` of every frame is live while its layout runs.
            let (id, ..) = unsafe { names_of(f.inter, syms) };
            (f.key, f.meta.child_count, id.map(|i| i.name))
         });
         let bar = frames::message_bar(around);
         static FIRST: std::sync::Once = std::sync::Once::new();
         FIRST.call_once(|| log::info!("ui_tap: message bar found: {}", bar.is_some()));
         up = [bar; MAX_PARENT_LEVELS];
         // SAFETY: the `Div` of every frame is live while its layout runs.
         unsafe { hide_native_bar(s, bar, syms) };
      }
      let parent_key = s.last().map(|p| p.key);
      let parent_scopes = s.last().map(|p| p.meta.scopes);
      let parent_within = s.last().map(|p| p.meta.within);
      let parent_wasm_scopes = s.last().map(|p| p.meta.wasm_scopes);
      let parent_wasm_within = s.last().map(|p| p.meta.wasm_within);
      let parent_child_count = s.last().map_or(0, |p| p.meta.child_count);
      let parent_text_color = s.last().and_then(|p| p.meta.theme_text_color);
      let frame_snaps: Vec<FrameSnap> = if rules.is_some() {
         let mut snaps = Vec::with_capacity(s.len());
         let mut prev_child_count = 0u32;
         for f in s.iter().filter(|f| f.meta.counted) {
            let (ci, cc) = if snaps.is_empty() {
               (Some(1), None)
            } else {
               (
                  (f.meta.child_index > 0).then_some(f.meta.child_index),
                  (prev_child_count > 0).then_some(prev_child_count),
               )
            };
            snaps.push(FrameSnap {
               inter:       f.inter,
               path:        f.path,
               stack_len:   f.stack_len,
               child_index: ci,
               child_count: cc,
            });
            prev_child_count = f.meta.child_count;
         }
         snaps
      } else {
         Vec::new()
      };
      // SAFETY: `div` is a live `Div` not yet laid out (see `before_div`).
      let raw_children = unsafe { super::raw::children_len(div) };
      let parent_slot = s
         .last_mut()
         .and_then(|p| p.slots.next_slot_for(div as usize));
      let mut meta = frames::enter_div(s, id.map(|i| i.name), automation, label, || raw_children);
      meta.child_index = resolve_child_index(parent_slot, meta.ordinal);
      meta.child_count = u32::try_from(raw_children).unwrap_or(u32::MAX);
      let slots = if rules.is_some() && raw_children > 0 {
         // SAFETY: `div` is a live `Div` not yet laid out.
         unsafe { snapshot_child_slots(div, raw_children) }
      } else {
         ChildSlots::empty()
      };
      (
         parent_key,
         parent_scopes,
         parent_within,
         parent_wasm_scopes,
         parent_wasm_within,
         parent_child_count,
         parent_text_color,
         meta,
         slots,
         outer_depth,
         has_anon_frame,
         up,
         frame_snaps,
      )
   });
   let key = element_key(
      id.map(|i| (i.name, i.number)),
      parent_key.map(|k| (k, meta.ordinal)),
   );
   let need_live_stack = path.is_none() || (rules.is_some() && has_anon_frame);
   let live_stack = if need_live_stack {
      syms.window_id_stack_off.and_then(|off| {
         // SAFETY: `window` is a live `Window` and `off` is verified by
         // sigscan.
         unsafe { IdPath::from_window_stack(window.cast(), off) }
      })
   } else {
      None
   };
   let stack_len = path
      .map(IdPath::len)
      .or_else(|| live_stack.map(IdPath::len))
      .or(outer_depth)
      .unwrap_or(0);

   if let Some(ref rules) = rules {
      // SAFETY: `frame_snaps`, `path`, `live_stack`, `div`, and `inter` stay
      // live through `before_div_with`.
      let ctx = theme_rules::DivRuleCtx {
         frames: &frame_snaps,
         own_id: id.map(|i| i.name),
         own_path: path,
         live_stack,
         outer_depth,
         own_ordinal: meta.child_index,
         parent_child_count,
         parent_text_color,
      };
      meta.theme_text_color =
         unsafe { theme_rules::apply_div_rules(rules, syms, div, inter, &ctx) };
   }

   if let Some(ref table) = table {
      // The `Div` answers for itself and for the components between it and the
      // `Div` around it, whose ids sit in its path between the two
      // (`embed-article-…`, `RoleDot`, etc.).
      let each_name = |f: &mut dyn FnMut(Names<'_>)| {
         f(names);
         let (src, range) = match (path, live_stack, outer_depth) {
            (Some(p), _, o) => (Some(p), wrapper_depths(p.len(), o)),
            (None, Some(sp), Some(from)) if from < sp.len() => (Some(sp), from..sp.len()),
            _ => (None, 0..0),
         };
         if let Some(p) = src {
            for i in range {
               // SAFETY: the path/stack is live for the layout of `div` and
               // `i < len`.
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
      let (scopes, within) = LOCAL.with_borrow_mut(|l| {
         if let Some(learned) = l.learned.get(key) {
            hits.extend_from_slice(learned);
         }
         let mut scratch = std::mem::take(&mut l.scratch);
         scratch.clear();
         each_name(&mut |n| table.inner.find(n, &mut scratch));
         if !scratch.is_empty() && learn(&mut l.learned, table, &up, &scratch) {
            super::refresh::learned(Instant::now());
         }
         let mut own = 0;
         each_name(&mut |n| own |= table.scope_mask(n, &mut scratch));
         let around = path.into_iter().flat_map(|p| {
            // SAFETY: the path is live for the layout of `div` and every `i <
            // len`.
            (0..p.len().saturating_sub(1)).filter_map(move |i| unsafe { p.get(i) })
         });
         let inherited =
            inherited_scopes(table, parent_scopes, around.map(|a| a.name), &mut scratch);
         let within = if table.within.is_empty() {
            0
         } else {
            let mut own_within = 0;
            each_name(&mut |n| own_within |= table.within_mask(n, &mut scratch));
            let inherited_within = match parent_within {
               Some(mask) => mask,
               None => {
                  path
                     .or(live_stack)
                     .into_iter()
                     .flat_map(|p| {
                        let end = if path.is_some() {
                           p.len().saturating_sub(1)
                        } else {
                           p.len()
                        };
                        // SAFETY: the path/stack is live for the layout of
                        // `div` and `i < len`.
                        (0..end).filter_map(move |i| unsafe { p.get(i) })
                     })
                     .fold(0, |mask, a| {
                        mask
                           | table.within_mask(
                              Names {
                                 id: Some(a.name),
                                 ..Names::default()
                              },
                              &mut scratch,
                           )
                     })
               },
            };
            inherited_within | own_within
         };
         l.scratch = scratch;
         (inherited | own, within)
      });
      meta.scopes = scopes;
      meta.within = within;
      let mut wm = within;
      while wm != 0 {
         let bit = wm.trailing_zeros() as usize;
         if let Some(&hit) = table.within_hits.get(bit) {
            hits.push(hit);
         }
         wm &= wm - 1;
      }

      if !hits.is_empty() {
         hits.sort_unstable();
         hits.dedup();
         let (ancestors, outer) = ancestors();
         // SAFETY: `div`, `inter`, `ancestors`, `path`, and `live_stack` remain
         // live until `orig` runs.
         unsafe {
            wasm_tap::call_native_ui_plugins(
               table, syms, div, inter, path, live_stack, &ancestors, outer, &hits,
            );
         }
      }
   }
   if let Some(ref wtable) = wasm_table {
      let (wasm_scopes, wasm_within, hits, check_within_overflow) = LOCAL.with_borrow_mut(|l| {
         wasm_tap::eval_wasm_div(
            l,
            wtable,
            names,
            path,
            live_stack,
            outer_depth,
            key,
            &up,
            parent_wasm_scopes,
            parent_wasm_within,
         )
      });
      meta.wasm_scopes = wasm_scopes;
      meta.wasm_within = wasm_within;
      if !hits.is_empty() || check_within_overflow {
         let (ancestors, outer) = ancestors();
         // SAFETY: `div`, `inter`, `ancestors`, `path`, and `live_stack` remain
         // live until `orig` runs.
         unsafe {
            wasm_tap::call_wasm_ui_hits(
               wtable,
               syms,
               div,
               inter,
               path,
               live_stack,
               &ancestors,
               outer,
               hits,
               check_within_overflow,
            );
         }
      }
   }
   STACK.with_borrow_mut(|s| {
      s.push(Frame {
         inter,
         path,
         stack_len,
         key,
         meta,
         slots,
      })
   });
   true
}

/// Snapshots `AnyElement::data` addresses from `Div::children`
/// (`SmallVec<[AnyElement; 2]>` at `+0x40`, stride `0x20`, `data` at `+0x08`).
unsafe fn snapshot_child_slots(div: *mut u8, len: usize) -> ChildSlots {
   if len > slots::MAX_SNAPSHOT {
      return ChildSlots::empty();
   }
   // SAFETY: `div` is a live `Div` with `raw::children_len(div) == len`.
   let data = unsafe {
      let sv = div.add(0x40);
      let cap = sv.add(0x40).cast::<usize>().read_unaligned();
      if cap <= 2 && len <= 2 {
         sv
      } else if cap > 2 && len <= cap {
         sv.cast::<*const u8>().read_unaligned()
      } else {
         std::ptr::null()
      }
   };
   if data.is_null() {
      return ChildSlots::empty();
   }
   let mut out = ChildSlots::with_capacity(len);
   for i in 0..len {
      // SAFETY: `i < len`, `AnyElement` stride is `0x20`, `data` is at `+0x08`.
      out.push(unsafe { data.add(i * 0x20 + 0x08).cast::<usize>().read_unaligned() });
   }
   out
}

/// `GlobalElementId` of the `Div` the closure lays out, `None` when it has no
/// element id.
///
/// # Safety
/// `closure` must be the closure `with_image_cache` got for a `Div` (see
/// `CLOSURE_GLOBAL_ID`).
unsafe fn global_id(closure: *const usize) -> Option<IdPath> {
   // SAFETY: per the contract the word is `&Option<&GlobalElementId>`; null is
   // `None`.
   unsafe {
      let opt = *closure.add(CLOSURE_GLOBAL_ID) as *const *const u8;
      if opt.is_null() {
         return None;
      }
      IdPath::read(*opt)
   }
}

/// The `Div`s being laid out, nearest first, and the id path of the nearest one
/// with an id.
fn ancestors() -> (Vec<*mut u8>, Option<IdPath>) {
   STACK.with_borrow(|s| {
      (
         s.iter().rev().map(|f| f.inter).collect(),
         s.iter().rev().find_map(|f| f.path),
      )
   })
}

#[cfg(test)] mod tests;
#[cfg(test)] mod tests_div;
