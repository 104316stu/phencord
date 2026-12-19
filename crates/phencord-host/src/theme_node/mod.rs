//! Phase 2 Sunbird `node` (`TaffyLayoutEngine::request_layout_inner` +
//! `Div` skip guard) and positional `svg` layout
//! (`Interactivity::request_layout::<Svg>`) hooks.
//!
//! Each surface attaches its inline hook(s) lazily only while the active
//! `ElementRules` use that surface. On platforms whose exact calling
//! conventions have not yet been verified (non-arm64 macOS, Windows, Linux),
//! hooks stay disabled with a one-time warning log. Any panic or hook-install
//! failure trips [`POISONED`], disables both surfaces for the rest of the run,
//! updates `phencord_common::health`, and forwards straight to the originals.

#![cfg_attr(
   not(all(target_os = "macos", target_arch = "aarch64")),
   allow(dead_code, unused_imports)
)]

mod resolved_style;
#[cfg(test)] mod tests;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   ffi::c_void,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::{
      Arc,
      Mutex,
      OnceLock,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicU64,
         AtomicUsize,
         Ordering,
      },
   },
};

use phencord_common::health::{
   self,
   HookState,
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use phencord_hook::InlineHook;
use phencord_sigscan::{
   ResolvedStyleOffsets,
   StyleOffsets,
   ThemeNodeSigs,
   UiTapSigs,
};
use phencord_themes::{
   ElementRules,
   PathNode,
};

use crate::{
   gpui::StyleMut,
   ui_tap::IdPath,
};

/// Maximum `size_of::<gpui::Style>()` accepted for stack-local copy (`0x278` B
/// on `2.0.101686`).
const MAX_STYLE_COPY: usize = 0x400;
/// 8-byte-aligned stack buffer matching `gpui::Style`'s alignment contract.
#[repr(C, align(8))]
struct AlignedStyleCopy([u8; MAX_STYLE_COPY]);
/// Inline stack capacity for `Window::element_id_stack` snapshots (leaves room
/// for one trailing leaf node).
const INLINE_PATH_SCRATCH: usize = 64;
const INLINE_MAX_ANCESTORS: usize = INLINE_PATH_SCRATCH - 1;

const ID_INTEGER: u8 = 1;
const ID_NAME: u8 = 2;
const ID_NAMED_INTEGER: u8 = 5;
const ID_NAMED_CHILD: u8 = 8;

type TaffyRequestLayoutFn = unsafe extern "C-unwind" fn(
   *mut c_void,
   usize,
   *const u8,
   *const usize,
   usize,
   f32,
   f32,
) -> usize;
type DivEmitLayoutFn = unsafe extern "C-unwind" fn(*mut c_void, *mut c_void) -> usize;
type DivChildrenLayoutFn = unsafe extern "C-unwind" fn(*mut c_void, *const c_void);
type SvgRequestLayoutFn =
   unsafe extern "C-unwind" fn(*mut c_void, *const c_void, *mut c_void, *mut u8) -> usize;

#[derive(Clone, Copy, Debug)]
struct NodeSyms {
   taffy_request_layout: Option<usize>,
   div_emit_layout:      Option<usize>,
   div_children_layout:  Option<usize>,
   resolved_style:       Option<ResolvedStyleOffsets>,
   svg_request_layout:   Option<usize>,
   style_offsets:        Option<StyleOffsets>,
   window_id_stack_off:  Option<usize>,
   element_id_off:       usize,
   style_off:            usize,
}

static SYMS: OnceLock<NodeSyms> = OnceLock::new();
static SYNC_LOCK: Mutex<()> = Mutex::new(());

static ACTIVE_NODE: AtomicBool = AtomicBool::new(false);
static ACTIVE_SVG: AtomicBool = AtomicBool::new(false);

static ORIG_TAFFY_REQUEST_LAYOUT: AtomicUsize = AtomicUsize::new(0);
static ORIG_DIV_EMIT_LAYOUT: AtomicUsize = AtomicUsize::new(0);
static ORIG_DIV_CHILDREN_LAYOUT: AtomicUsize = AtomicUsize::new(0);
static ORIG_SVG_REQUEST_LAYOUT: AtomicUsize = AtomicUsize::new(0);

static ATTACH_DEFERRED: AtomicBool = AtomicBool::new(false);
static POISONED: AtomicBool = AtomicBool::new(false);
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
static WARNED_UNSUPPORTED: AtomicBool = AtomicBool::new(false);

static RULES: RwLock<Option<Arc<ElementRules>>> = RwLock::new(None);
static RULES_GEN: AtomicU64 = AtomicU64::new(0);

thread_local! {
   static LOCAL_RULES: RefCell<(u64, Option<Arc<ElementRules>>)> = const { RefCell::new((0, None)) };
   static CURRENT_WINDOW: Cell<*mut c_void> = const { Cell::new(std::ptr::null_mut()) };
   static SKIP_DIV_TAFFY: Cell<bool> = const { Cell::new(false) };
}

/// RAII guard restoring the thread-local active `Window` pointer set by
/// [`enter_window`].
pub(crate) struct WindowGuard {
   prev: *mut c_void,
}

impl Drop for WindowGuard {
   fn drop(&mut self) {
      CURRENT_WINDOW.with(|cell| cell.set(self.prev));
   }
}

/// Records `window` as the active `gpui::Window` for the current `Div` layout
/// frame so `taffy_request_layout_detour` never subtracts a fixed offset from
/// stack-copied `TaffyLayoutEngine`s.
pub(crate) fn enter_window(window: *mut c_void) -> WindowGuard {
   let prev = CURRENT_WINDOW.with(|cell| cell.replace(window));
   WindowGuard { prev }
}

/// RAII guard preserving the enclosing `Div`'s `SKIP_DIV_TAFFY` state across
/// nested layouts and unwinds.
struct SkipGuard {
   prev: bool,
}

impl Drop for SkipGuard {
   fn drop(&mut self) {
      SKIP_DIV_TAFFY.with(|cell| cell.set(self.prev));
   }
}

/// Stores the resolved Phase 2 `node` / `svg` hook addresses and offsets.
/// Attaches zero hooks.
pub(crate) fn init(
   base: usize,
   node: &ThemeNodeSigs,
   tap: &UiTapSigs,
   style_offsets: Option<StyleOffsets>,
) {
   if base == 0 || !node.any_found() {
      log::info!("theme_node: node/svg layout hooks unavailable in this Discord build");
      return;
   }
   let at = |rva: u64| base.wrapping_add(rva as usize);
   let resolved_style = node.resolved_style.filter(|rs| {
      rs.size_bytes > 0 && rs.size_bytes <= MAX_STYLE_COPY && rs.fits_in(rs.size_bytes)
   });
   let style_offsets = style_offsets
      .filter(|o| o.fits_in(o.bytes) && tap.style_alloc_size.is_none_or(|sz| o.fits_in(sz)));
   let _ = SYMS.set(NodeSyms {
      taffy_request_layout: node.taffy_request_layout_rva.map(at),
      div_emit_layout: node.div_emit_layout_rva.map(at),
      div_children_layout: node.div_children_layout_rva.map(at),
      resolved_style,
      svg_request_layout: node.svg_request_layout_rva.map(at),
      style_offsets,
      window_id_stack_off: tap.window_id_stack_off.filter(|&off| off != 0),
      element_id_off: tap.element_id_off,
      style_off: tap.style_off,
   });
}

/// Returns `true` after the circuit breaker disabled `node` / `svg` hooks.
pub(crate) fn is_poisoned() -> bool {
   POISONED.load(Ordering::Acquire)
}

fn read_rules() -> Option<Arc<ElementRules>> {
   RULES.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Returns `true` when `ui_tap` should track the active `Window` for `node`
/// layout rules. Always `false` on unverified targets and once poisoned.
pub(crate) fn wants_div_window() -> bool {
   #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
   {
      false
   }
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   {
      !POISONED.load(Ordering::Acquire)
         && (ACTIVE_NODE.load(Ordering::Acquire)
            || (ATTACH_DEFERRED.load(Ordering::Acquire)
               && read_rules().is_some_and(|r| r.needs_node_hook())))
   }
}

fn store_rules(rules: Option<Arc<ElementRules>>) -> bool {
   let mut slot = RULES.write().unwrap_or_else(PoisonError::into_inner);
   let changed = slot.as_deref().map(|a| &a.rules) != rules.as_deref().map(|b| &b.rules);
   if changed {
      *slot = rules;
      RULES_GEN.fetch_add(1, Ordering::Release);
   }
   changed
}

fn clear_active_flags() -> bool {
   ACTIVE_NODE.swap(false, Ordering::AcqRel) | ACTIVE_SVG.swap(false, Ordering::AcqRel)
}

fn trip_breaker(reason: &str) -> bool {
   ATTACH_DEFERRED.store(false, Ordering::Release);
   if !POISONED.swap(true, Ordering::AcqRel) {
      log::error!("theme_node: disabling node/svg element rules: {reason}");
      health::set_subsystem("element_rules", HookState::Failed, reason.to_owned());
   }
   clear_active_flags()
}

/// Lazily attaches only the hook group(s) required by `rules`. Unused surfaces
/// attach zero hooks and clear their active flag. Returns `true` when an active
/// surface changed, rules changed while active, or a hook newly attached.
pub(crate) fn sync(rules: Option<Arc<ElementRules>>) -> bool {
   let _guard = SYNC_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   sync_locked(rules)
}

/// Returns `true` when node/svg hook installation is waiting for Discord's UI
/// thread.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn has_deferred() -> bool {
   ATTACH_DEFERRED.load(Ordering::Acquire)
}

/// Retries node/svg hook attachment deferred from off Discord's UI thread.
/// Returns `true` when a surface or active rule state changed.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub(crate) fn on_ui_thread() -> bool {
   on_ui_thread_with(sync_locked)
}

fn on_ui_thread_with(mut run_sync: impl FnMut(Option<Arc<ElementRules>>) -> bool) -> bool {
   if !ATTACH_DEFERRED.load(Ordering::Acquire) {
      return false;
   }
   let _guard = SYNC_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   if !ATTACH_DEFERRED.swap(false, Ordering::AcqRel) {
      return false;
   }
   run_sync(read_rules())
}

fn sync_locked(rules: Option<Arc<ElementRules>>) -> bool {
   #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
   {
      // `div_children_layout` (explicit `x0` out-param via `attach_into`) and
      // `taffy_request_layout` mixed GPR/float register packing are verified on
      // macOS arm64; keep unverified targets off until checked against live
      // builds.
      let changed = clear_active_flags();
      ATTACH_DEFERRED.store(false, Ordering::Release);
      store_rules(None);
      if rules.is_some() && !WARNED_UNSUPPORTED.swap(true, Ordering::AcqRel) {
         let msg = if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
            "theme_node: element rules are disabled on Intel macOS"
         } else {
            "theme_node: node/svg layout hooks are disabled on this platform until ABI verification"
         };
         log::warn!("{msg}");
      }
      changed
   }
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   sync_with(
      rules,
      SYMS.get().copied(),
      crate::native_input::off_ui_thread(),
      |_, addr, detour, orig_slot| {
         // SAFETY: `addr` is verified by sigscan; trampoline is published
         // strictly before patching the prologue.
         unsafe { InlineHook::attach_into(addr, detour, orig_slot) }
            .map(|hook| _ = hook.leak())
            .map_err(|err| err.to_string())
      },
   )
}

type HookSlot<'a> = (&'static str, usize, usize, &'a AtomicUsize);

fn sync_with(
   rules: Option<Arc<ElementRules>>,
   syms: Option<NodeSyms>,
   off_ui_thread: bool,
   mut attach: impl FnMut(&'static str, usize, usize, &AtomicUsize) -> Result<(), String>,
) -> bool {
   let (Some(active_rules), Some(syms)) =
      (rules.filter(|_| !POISONED.load(Ordering::Acquire)), syms)
   else {
      ATTACH_DEFERRED.store(false, Ordering::Release);
      let changed = clear_active_flags();
      store_rules(None);
      return changed;
   };
   let any_active = || ACTIVE_NODE.load(Ordering::Acquire) || ACTIVE_SVG.load(Ordering::Acquire);
   let was_active = any_active();
   let (want_node, want_svg) = (
      active_rules.needs_node_hook(),
      active_rules.needs_svg_layout_hook(),
   );
   let mut changed = (!want_node && ACTIVE_NODE.swap(false, Ordering::AcqRel))
      | (!want_svg && ACTIVE_SVG.swap(false, Ordering::AcqRel));
   // Publish rules before flipping either surface active flag to `true`.
   let rules_changed = store_rules(Some(active_rules));

   let (mut deferred, mut newly_attached) = (false, false);
   let mut attach_group = |flag: &AtomicBool, slots: &[HookSlot<'_>]| -> Result<bool, bool> {
      let mut ok = true;
      for &(name, addr, detour, orig_slot) in slots {
         if orig_slot.load(Ordering::Acquire) != 0 {
            continue;
         }
         if off_ui_thread {
            deferred = true;
            ok = false;
            continue;
         }
         if let Err(err) = attach(name, addr, detour, orig_slot) {
            let cleared = trip_breaker(&format!("{name} hook failed: {err}"));
            store_rules(None);
            return Err(cleared);
         }
         log::info!("theme_node: attached {name} hook");
         let attached = orig_slot.load(Ordering::Acquire) != 0;
         newly_attached |= attached;
         ok &= attached;
      }
      Ok(flag.swap(ok, Ordering::AcqRel) != ok)
   };

   let has_stack = syms.window_id_stack_off.is_some();
   let res = (|| {
      if want_node {
         if let Some(((e, c), t)) = syms
            .div_emit_layout
            .zip(syms.div_children_layout)
            .zip(syms.taffy_request_layout)
            .filter(|_| has_stack && syms.resolved_style.is_some())
         {
            let ed = div_emit_layout_detour as *const () as usize;
            let cd = div_children_layout_detour as *const () as usize;
            let td = taffy_request_layout_detour as *const () as usize;
            let slots = [
               ("div_emit_layout", e, ed, &ORIG_DIV_EMIT_LAYOUT),
               ("div_children_layout", c, cd, &ORIG_DIV_CHILDREN_LAYOUT),
               ("taffy_request_layout", t, td, &ORIG_TAFFY_REQUEST_LAYOUT),
            ];
            changed |= attach_group(&ACTIVE_NODE, &slots)?;
         } else {
            log::warn!("theme_node: node locators or resolved_style missing");
            changed |= ACTIVE_NODE.swap(false, Ordering::AcqRel);
         }
      }
      if want_svg {
         if let Some(a) = syms
            .svg_request_layout
            .filter(|_| has_stack && syms.style_offsets.is_some())
         {
            let sd = svg_request_layout_detour as *const () as usize;
            let slots = [("svg_request_layout", a, sd, &ORIG_SVG_REQUEST_LAYOUT)];
            changed |= attach_group(&ACTIVE_SVG, &slots)?;
         } else {
            log::warn!("theme_node: svg layout locator or offsets missing");
            changed |= ACTIVE_SVG.swap(false, Ordering::AcqRel);
         }
      }
      Ok(())
   })();
   if let Err(cleared) = res {
      return changed || cleared;
   }
   ATTACH_DEFERRED.store(deferred, Ordering::Release);
   if deferred {
      log::info!("theme_node: deferring node/svg hook attach until Discord's UI thread");
      crate::ui_tap::post_ui_thread();
   }
   changed || newly_attached || (rules_changed && (was_active || any_active()))
}

fn with_local_rules<R>(f: impl FnOnce(&ElementRules) -> R) -> Option<R> {
   let gen = RULES_GEN.load(Ordering::Acquire);
   LOCAL_RULES.with_borrow_mut(|cache| {
      if cache.0 != gen {
         *cache = (gen, read_rules());
      }
      cache.1.as_deref().map(f)
   })
}

/// # Safety
/// `p` must point at a live `SharedString` or `Option<SharedString>` outliving
/// `'a`.
unsafe fn read_shared_str<'a>(p: *const u8) -> Option<&'a str> {
   // SAFETY: tag at 0, inline bytes or `(ptr, len)` at 8/16 (`ArcInner` skips
   // the 16-byte header).
   unsafe {
      let read_ptr = |off| p.add(off).cast::<*const u8>().read_unaligned();
      let read_len = |off| p.add(off).cast::<usize>().read_unaligned();
      let (text, len) = match *p {
         0..=0x17 => (p.add(1), *p as usize),
         0x18 => (read_ptr(8), read_len(16)),
         0x19 => {
            let inner = read_ptr(8);
            if inner.is_null() {
               return None;
            }
            (inner.add(16), read_len(16))
         },
         _ => return None,
      };
      if len == 0 {
         return Some("");
      }
      if text.is_null() || len > 1 << 20 {
         return None;
      }
      std::str::from_utf8(std::slice::from_raw_parts(text, len)).ok()
   }
}

/// # Safety
/// `p` must point at a live `Option<ElementId>` outliving `'a`.
unsafe fn read_own_element_id<'a>(p: *const u8) -> Option<(&'a str, Option<u64>)> {
   // SAFETY: matches `ui_tap::raw::element_id` layout (`0x28` B).
   unsafe {
      let number = || p.add(8).cast::<u64>().read_unaligned();
      match *p {
         ID_NAME => Some((read_shared_str(p.add(8))?, None)),
         ID_NAMED_INTEGER => Some((read_shared_str(p.add(0x10))?, Some(number()))),
         ID_NAMED_CHILD => Some((read_shared_str(p.add(0x10))?, None)),
         ID_INTEGER => Some(("", Some(number()))),
         // `0xFF` is the `Option::None` niche; ignore unknown variants.
         _ => None,
      }
   }
}

fn leaf_node(id: Option<&str>) -> PathNode<'_> {
   PathNode {
      id: id.filter(|n| !n.is_empty()),
      ..PathNode::default()
   }
}

/// Builds `[ancestors..., leaf]` from `Window::element_id_stack`, optionally
/// popping a trailing self-ID matching `own_id` before stripping pseudo tails.
///
/// # Safety
/// `window` must be null or point at a live `gpui::Window` with verified
/// `id_stack_off`.
unsafe fn with_layout_path<R>(
   window: *const c_void,
   id_stack_off: usize,
   own_id: Option<(&str, Option<u64>)>,
   f: impl FnOnce(&[PathNode<'_>]) -> R,
) -> R {
   // SAFETY: forwarded contract.
   let id_path = unsafe { IdPath::from_window_stack(window.cast(), id_stack_off) };
   let mut raw_len = id_path.map_or(0, IdPath::len);
   if let Some(path) = id_path {
      // SAFETY: `raw_len - 1 < path.len()` while `path` is live.
      if let Some((own_name, own_num)) = own_id {
         if raw_len > 0
            && unsafe { path.get(raw_len - 1) }
               .is_some_and(|el| el.name == own_name && el.number == own_num)
         {
            raw_len -= 1;
         }
      }
      let prefix = crate::gpui::THEME_PSEUDO_ID_PREFIX;
      // SAFETY: `raw_len - 1 < path.len()` while `path` is live.
      while raw_len > 0
         && unsafe { path.get(raw_len - 1) }.is_some_and(|el| el.name.starts_with(prefix))
      {
         raw_len -= 1;
      }
   }
   let leaf = leaf_node(own_id.map(|(name, _)| name));
   let mut inline = [PathNode::default(); INLINE_PATH_SCRATCH];
   let mut heap;
   let node_at = |i: usize| {
      // SAFETY: `i < raw_len <= path.len()` while `path` is live.
      let el = unsafe { id_path?.get(i) }?;
      (!el.name.is_empty()).then(|| leaf_node(Some(el.name)))
   };
   let slice = if raw_len <= INLINE_MAX_ANCESTORS {
      let mut n = 0;
      for node in (0..raw_len).filter_map(node_at) {
         inline[n] = node;
         n += 1;
      }
      inline[n] = leaf;
      &inline[..=n]
   } else {
      heap = Vec::with_capacity(raw_len + 1);
      heap.extend((0..raw_len).filter_map(node_at));
      heap.push(leaf);
      heap.as_slice()
   };
   f(slice)
}

#[inline]
fn surface_enabled(flag: &AtomicBool, ptr_ok: bool) -> bool {
   flag.load(Ordering::Relaxed) && !POISONED.load(Ordering::Relaxed) && ptr_ok
}

unsafe extern "C-unwind" fn div_emit_layout_detour(env: *mut c_void, window: *mut c_void) -> usize {
   // SAFETY: `ORIG_DIV_EMIT_LAYOUT` holds the trampoline published before
   // patching.
   let orig: DivEmitLayoutFn =
      unsafe { std::mem::transmute(ORIG_DIV_EMIT_LAYOUT.load(Ordering::Acquire)) };
   // Always restore `SKIP_DIV_TAFFY` on exit/unwind so a mid-frame
   // `ACTIVE_NODE` toggle can never leak `true` into the caller's `Div`.
   let prev = SKIP_DIV_TAFFY.with(|cell| {
      if surface_enabled(&ACTIVE_NODE, true) {
         cell.replace(false)
      } else {
         cell.get()
      }
   });
   let _skip = SkipGuard { prev };
   // SAFETY: unchanged pass-through call; `_skip` restores `prev` on exit or
   // unwind.
   unsafe { orig(env, window) }
}

unsafe extern "C-unwind" fn div_children_layout_detour(out: *mut c_void, ctx: *const c_void) {
   // SAFETY: `ORIG_DIV_CHILDREN_LAYOUT` holds the trampoline published before
   // patching.
   let orig: DivChildrenLayoutFn =
      unsafe { std::mem::transmute(ORIG_DIV_CHILDREN_LAYOUT.load(Ordering::Acquire)) };
   // SAFETY: children run with the enclosing `SKIP_DIV_TAFFY == false`.
   unsafe { orig(out, ctx) };
   // Set only after normal return so the immediately following `taffy` call for
   // this `Div` is skipped while children saw `false`.
   if surface_enabled(&ACTIVE_NODE, true) {
      SKIP_DIV_TAFFY.with(|cell| cell.set(true));
   }
}

unsafe extern "C-unwind" fn taffy_request_layout_detour(
   engine: *mut c_void,
   parent_id: usize,
   style: *const u8,
   children_ptr: *const usize,
   children_len: usize,
   rem_size: f32,
   scale_factor: f32,
) -> usize {
   // SAFETY: `ORIG_TAFFY_REQUEST_LAYOUT` holds the trampoline published before
   // patching.
   let orig: TaffyRequestLayoutFn =
      unsafe { std::mem::transmute(ORIG_TAFFY_REQUEST_LAYOUT.load(Ordering::Acquire)) };
   let mut style_copy = None;
   if surface_enabled(&ACTIVE_NODE, !style.is_null())
      && !SKIP_DIV_TAFFY.with(|cell| cell.replace(false))
   {
      let window = CURRENT_WINDOW.with(Cell::get);
      if !window.is_null() {
         style_copy = catch_unwind(AssertUnwindSafe(|| {
            let syms = SYMS.get()?;
            let (offs, id_stack_off) = (syms.resolved_style?, syms.window_id_stack_off?);
            let len = offs.size_bytes;
            if len == 0 || len > MAX_STYLE_COPY {
               return None;
            }
            // SAFETY: `window` is live inside `enter_window`; `style` holds
            // `len` readable bytes borrowed for this call.
            unsafe {
               with_layout_path(window, id_stack_off, None, |path| {
                  let matched = with_local_rules(|r| r.match_node_layout(path)).flatten()?;
                  let mut copy = AlignedStyleCopy([0u8; MAX_STYLE_COPY]);
                  std::ptr::copy_nonoverlapping(style, copy.0.as_mut_ptr(), len);
                  resolved_style::apply_resolved_style(&mut copy.0[..len], &offs, &matched)
                     .then_some(copy)
               })
            }
         }))
         .unwrap_or_else(|_| {
            trip_breaker("taffy_request_layout detour panicked");
            None
         });
      }
   }
   let style_ptr = style_copy.as_ref().map_or(style, |buf| buf.0.as_ptr());
   // SAFETY: `orig` borrows an 8-byte-aligned `&gpui::Style` without dropping
   // it; caller still owns and drops `*style`.
   unsafe {
      orig(
         engine,
         parent_id,
         style_ptr,
         children_ptr,
         children_len,
         rem_size,
         scale_factor,
      )
   }
}

unsafe extern "C-unwind" fn svg_request_layout_detour(
   window: *mut c_void,
   global_id: *const c_void,
   app: *mut c_void,
   svg: *mut u8,
) -> usize {
   // SAFETY: `ORIG_SVG_REQUEST_LAYOUT` holds the trampoline published before
   // patching.
   let orig: SvgRequestLayoutFn =
      unsafe { std::mem::transmute(ORIG_SVG_REQUEST_LAYOUT.load(Ordering::Acquire)) };
   if surface_enabled(&ACTIVE_SVG, !window.is_null() && !svg.is_null())
      && catch_unwind(AssertUnwindSafe(|| -> Option<()> {
         let syms = SYMS.get()?;
         let (style_offsets, id_stack_off) = (syms.style_offsets?, syms.window_id_stack_off?);
         // SAFETY: `svg` is a live `Svg` (`base_style` box at `+style_off`,
         // `element_id` at `+element_id_off`).
         let base_style = unsafe { svg.add(syms.style_off).cast::<*mut u8>().read_unaligned() };
         if base_style.is_null() {
            return None;
         }
         // SAFETY: `element_id_off` holds `Option<ElementId>` for `svg`.
         let own_id = unsafe { read_own_element_id(svg.add(syms.element_id_off)) };
         // SAFETY: `window` is live with verified `id_stack_off`.
         let matched = unsafe {
            with_layout_path(window, id_stack_off, own_id, |path| {
               with_local_rules(|rules| rules.match_svg_layout(path)).flatten()
            })
         }?;
         // SAFETY: `base_style` is uniquely borrowed before `orig` runs.
         unsafe { StyleMut::new(base_style, style_offsets) }.apply_element_style(&matched);
         Some(())
      }))
      .is_err()
   {
      trip_breaker("svg_request_layout detour panicked");
   }
   // SAFETY: forwards unchanged arguments (with mutated `base_style` if
   // matched).
   unsafe { orig(window, global_id, app, svg) }
}
