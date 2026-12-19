//! Phase 2 Sunbird `@font-face` registration and `resolve_font` remapping.
//!
//! Pure validation, bounded reading, SHA-256 deduplication, and alias table
//! building live in [`load`] (`#![forbid(unsafe_code)]`). Process-local OS font
//! registration lives in [`register`]. Inline detours stay unattached until a
//! theme declares a non-empty family alias mapping.

mod load;
mod register;
#[cfg(test)] mod tests;

use std::{
   cell::Cell,
   collections::{
      HashMap,
      HashSet,
   },
   ffi::c_void,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::{
      LazyLock,
      Mutex,
      OnceLock,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicUsize,
         Ordering,
      },
   },
};

use phencord_common::{
   PhencordPaths,
   health::{
      self,
      HookState,
   },
};
#[cfg(not(all(target_os = "macos", target_arch = "x86_64")))]
use phencord_hook::InlineHook;
use phencord_sigscan::ThemeFontSigs;
use phencord_themes::{
   ThemeEngine,
   fonts::{
      FontFaceRule,
      MAX_FONT_BYTES,
   },
};

use crate::gpui::SharedString;

/// Size of `gpui::Font` (`0x30` = 48 bytes):
/// - `0x00..0x18`: `family: SharedString`
/// - `0x18..0x20`: `features: FontFeatures` (`Arc`)
/// - `0x20..0x28`: `fallbacks: Option<FontFallbacks>` (`Arc`)
/// - `0x28..0x2C`: `weight: FontWeight` (`f32`)
/// - `0x2C..0x2D`: `style: FontStyle` (`u8`)
const FONT_SIZE: usize = 0x30;
const SHARED_STRING_SIZE: usize = 0x18;
const ARC_DATA_OFF: usize = 0x10;
const MAX_FAMILY_LEN: usize = 4096;

type ResolveFontFn = unsafe extern "C-unwind" fn(*mut c_void, *const u8) -> usize;

/// 8-byte-aligned stack copy of `gpui::Font` (`0x30` bytes) so passing
/// `&copy.0` as `font: &Font` satisfies Rust/LLVM's `align 8` contract.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AlignedFont([u8; FONT_SIZE]);

thread_local! {
   static IN_RESOLVE_FONT: Cell<bool> = const { Cell::new(false) };
}

struct ResolveFontGuard;

impl ResolveFontGuard {
   fn enter() -> Option<Self> {
      IN_RESOLVE_FONT.with(|flag| {
         if flag.get() {
            None
         } else {
            flag.set(true);
            Some(Self)
         }
      })
   }
}

impl Drop for ResolveFontGuard {
   fn drop(&mut self) {
      IN_RESOLVE_FONT.with(|flag| flag.set(false));
   }
}

/// `SharedString` guaranteed to be inline (`tag <= 0x17`) or static
/// (`tag == 0x18`, process-lifetime leaked `&'static str`), never `Arc`.
#[derive(Clone, Copy)]
struct InternedSharedString(SharedString);

impl InternedSharedString {
   fn try_new(target: &str) -> Option<Self> {
      let ss = SharedString::try_from_interned(target)?;
      // SAFETY: `ss` is a valid initialized 24-byte `SharedString`; byte 0 is
      // its discriminant tag.
      let tag = unsafe { *(&raw const ss).cast::<u8>() };
      debug_assert!(
         tag <= SharedString::STATIC,
         "try_from_interned must yield inline or static SharedString"
      );
      Some(Self(ss))
   }

   fn as_bytes(&self) -> [u8; SHARED_STRING_SIZE] {
      let mut out = [0u8; SHARED_STRING_SIZE];
      // SAFETY: `SharedString` is a `#[repr(C, align(8))]` 24-byte union with
      // no uninitialized bytes written by `from_inline` or `from_static`.
      unsafe {
         std::ptr::copy_nonoverlapping(
            (&raw const self.0).cast::<u8>(),
            out.as_mut_ptr(),
            SHARED_STRING_SIZE,
         );
      }
      out
   }
}

// SAFETY: `InternedSharedString` is only constructed from
// `SharedString::try_from_interned`, which yields either inline UTF-8 bytes
// (`tag <= 0x17`) or a pointer to process-lifetime immutable `&'static str`
// bytes (`tag == 0x18`), never a refcounted `Arc` (`0x19`).
unsafe impl Send for InternedSharedString {}
// SAFETY: Same immutable inline/static representation invariant as `Send`.
unsafe impl Sync for InternedSharedString {}

#[derive(Clone, Copy, Debug)]
struct FontSyms {
   window_resolve_font: Option<usize>,
   text_resolve_font:   Option<usize>,
}

static SYMS: OnceLock<FontSyms> = OnceLock::new();
static SYNC_LOCK: Mutex<()> = Mutex::new(());
static REGISTERED_SHA256: LazyLock<Mutex<HashSet<[u8; 32]>>> =
   LazyLock::new(|| Mutex::new(HashSet::new()));
static ALIAS_MAP: LazyLock<RwLock<HashMap<String, InternedSharedString>>> =
   LazyLock::new(|| RwLock::new(HashMap::new()));
static ALIAS_ACTIVE: AtomicBool = AtomicBool::new(false);
static ATTACH_DEFERRED: AtomicBool = AtomicBool::new(false);
static POISONED: AtomicBool = AtomicBool::new(false);
static WARNED_INTEL: AtomicBool = AtomicBool::new(false);
static ORIG_WINDOW_RESOLVE_FONT: AtomicUsize = AtomicUsize::new(0);
static ORIG_TEXT_RESOLVE_FONT: AtomicUsize = AtomicUsize::new(0);
static LAST_REGISTERED: AtomicUsize = AtomicUsize::new(0);
static LAST_DEDUP: AtomicUsize = AtomicUsize::new(0);

/// Stores resolved `resolve_font` target addresses. Attaches zero hooks.
pub(crate) fn init(base: usize, sigs: &ThemeFontSigs) {
   let at = |rva: u64| base.wrapping_add(rva as usize);
   let _ = SYMS.set(FontSyms {
      window_resolve_font: sigs.window_resolve_font_rva.map(at),
      text_resolve_font:   sigs.text_resolve_font_rva.map(at),
   });
}

/// Syncs `@font-face` declarations from the active theme mode.
///
/// Registers local font files once per SHA-256 digest and lazily attaches
/// `WindowTextSystem::resolve_font` / `TextSystem::resolve_font` detours only
/// when the resulting family alias map is non-empty (deferring inline patching
/// to [`on_ui_thread`] when called off the UI thread). Returns `true` when any
/// hook attached, a new font registered, or the effective alias map changed.
pub(crate) fn sync(paths: &PhencordPaths) -> bool {
   let _guard = SYNC_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   let rules = ThemeEngine::global().active_font_faces();
   sync_with(paths, &rules, SYMS.get().copied(), real_attach_one)
}

/// Returns `true` when `resolve_font` hook installation is waiting for
/// Discord's UI thread.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn has_deferred() -> bool {
   ATTACH_DEFERRED.load(Ordering::Acquire)
}

/// Finishes attaching `resolve_font` hooks deferred from a background thread.
/// Returns `true` when any hook newly attached.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub(crate) fn on_ui_thread() -> bool {
   on_ui_thread_with(
      SYMS.get().copied(),
      crate::native_input::off_ui_thread(),
      real_attach_one,
   )
}

#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
fn on_ui_thread_with(
   syms: Option<FontSyms>,
   off_ui: bool,
   attach_fn: impl FnMut(&str, usize, usize, &AtomicUsize) -> bool,
) -> bool {
   if !ATTACH_DEFERRED.load(Ordering::Acquire) {
      return false;
   }
   let _guard = SYNC_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   if !ATTACH_DEFERRED.swap(false, Ordering::AcqRel) {
      return false;
   }
   if POISONED.load(Ordering::Acquire) {
      ALIAS_ACTIVE.store(false, Ordering::Release);
      return false;
   }
   let (has_aliases, alias_count) = {
      let map = ALIAS_MAP.read().unwrap_or_else(PoisonError::into_inner);
      (!map.is_empty(), map.len())
   };
   if !has_aliases || cfg!(all(target_os = "macos", target_arch = "x86_64")) {
      ALIAS_ACTIVE.store(false, Ordering::Release);
      return false;
   }
   let Some(syms) = syms else {
      log::warn!("theme_fonts: init() not called; family aliasing stays inactive");
      return false;
   };
   if off_ui && needs_attach(&syms) {
      ATTACH_DEFERRED.store(true, Ordering::Release);
      return false;
   }
   let was_win = ORIG_WINDOW_RESOLVE_FONT.load(Ordering::Acquire) != 0;
   let was_text = ORIG_TEXT_RESOLVE_FONT.load(Ordering::Acquire) != 0;
   let was_live = ALIAS_ACTIVE.load(Ordering::Acquire);
   let (win_live, text_live) = attach_hooks_locked(syms, attach_fn);
   let any_live = win_live || text_live;
   ALIAS_ACTIVE.store(any_live, Ordering::Release);
   let newly_attached = (win_live && !was_win) || (text_live && !was_text);
   report_hook_health(
      LAST_REGISTERED.load(Ordering::Relaxed),
      LAST_DEDUP.load(Ordering::Relaxed),
      alias_count,
      win_live,
      text_live,
   );
   if any_live && (!was_live || newly_attached) {
      crate::ui_tap::request_refresh();
   }
   newly_attached || (any_live && !was_live)
}

fn clear_active() -> bool {
   ATTACH_DEFERRED.store(false, Ordering::Release);
   ALIAS_ACTIVE.swap(false, Ordering::AcqRel)
}

fn report_hook_health(reg: usize, dedup: usize, aliases: usize, win: bool, text: bool) {
   if win || text {
      health::set_subsystem(
         "theme_fonts",
         HookState::Active,
         format!("registered={reg} dedup={dedup} aliases={aliases} win={win} text={text}"),
      );
   } else {
      health::set_subsystem(
         "theme_fonts",
         HookState::Skipped,
         "resolve_font hooks unavailable for this Discord build",
      );
   }
}

fn alias_maps_equal(
   a: &HashMap<String, InternedSharedString>,
   b: &HashMap<String, InternedSharedString>,
) -> bool {
   a.len() == b.len()
      && a
         .iter()
         .all(|(k, v)| b.get(k).is_some_and(|w| v.as_bytes() == w.as_bytes()))
}

fn sync_with(
   paths: &PhencordPaths,
   rules: &[FontFaceRule],
   syms: Option<FontSyms>,
   attach_fn: impl FnMut(&str, usize, usize, &AtomicUsize) -> bool,
) -> bool {
   sync_with_inner(
      paths,
      rules,
      syms,
      &REGISTERED_SHA256,
      register::register_font_bytes,
      crate::native_input::off_ui_thread(),
      !cfg!(all(target_os = "macos", target_arch = "x86_64")),
      attach_fn,
   )
}

#[allow(clippy::too_many_arguments)]
fn sync_with_inner(
   paths: &PhencordPaths,
   rules: &[FontFaceRule],
   syms: Option<FontSyms>,
   registered_sha256: &Mutex<HashSet<[u8; 32]>>,
   register_fn: impl FnMut(&[u8]) -> Result<bool, String>,
   defer_off_ui: bool,
   hooks_supported: bool,
   attach_fn: impl FnMut(&str, usize, usize, &AtomicUsize) -> bool,
) -> bool {
   if rules.is_empty() {
      LAST_REGISTERED.store(0, Ordering::Relaxed);
      LAST_DEDUP.store(0, Ordering::Relaxed);
      let was_active = clear_active();
      let had_aliases = {
         let mut slot = ALIAS_MAP.write().unwrap_or_else(PoisonError::into_inner);
         let had = !slot.is_empty();
         slot.clear();
         had
      };
      health::remove_subsystem("theme_fonts");
      return was_active || had_aliases;
   }

   let report = load::sync_rules(paths, rules, MAX_FONT_BYTES, registered_sha256, register_fn);
   LAST_REGISTERED.store(report.registered, Ordering::Relaxed);
   LAST_DEDUP.store(report.skipped_dedup, Ordering::Relaxed);
   let mut interned = HashMap::with_capacity(report.aliases.len());
   for (k, v) in &report.aliases {
      match InternedSharedString::try_new(v) {
         Some(ss) => {
            interned.insert(k.clone(), ss);
         },
         None => {
            log::warn!("theme_fonts: skipping alias '{k}' -> '{v}' (intern table full)");
         },
      }
   }
   let alias_count = interned.len();
   let has_aliases = alias_count > 0;
   let aliases_changed = {
      let mut slot = ALIAS_MAP.write().unwrap_or_else(PoisonError::into_inner);
      let changed = !alias_maps_equal(&slot, &interned);
      *slot = interned;
      changed
   };

   if !has_aliases {
      let was_active = clear_active();
      if report.registered > 0 || report.skipped_dedup > 0 {
         let detail = format!(
            "registered={} dedup={} aliases=0",
            report.registered, report.skipped_dedup
         );
         health::set_subsystem("theme_fonts", HookState::Active, detail);
      } else if report.skipped_unsupported > 0 {
         health::set_subsystem(
            "theme_fonts",
            HookState::Skipped,
            "local font registration awaits TextSystem::add_fonts",
         );
      } else if report.failed > 0 {
         let detail = format!("{} @font-face rule(s) failed", report.failed);
         health::set_subsystem("theme_fonts", HookState::Failed, detail);
      }
      return was_active || aliases_changed || report.registered > 0;
   }

   if POISONED.load(Ordering::Acquire) {
      return clear_active();
   }

   if !hooks_supported {
      clear_active();
      if !WARNED_INTEL.swap(true, Ordering::AcqRel) {
         log::warn!(
            "theme_fonts: resolve_font hooks are disabled on Intel macOS; local CoreText font \
             registration remains active"
         );
      }
      let detail = format!(
         "registered={} dedup={} hooks=disabled (Intel macOS)",
         report.registered, report.skipped_dedup
      );
      health::set_subsystem("theme_fonts", HookState::Skipped, detail);
      return report.registered > 0;
   }

   let Some(syms) = syms else {
      clear_active();
      log::warn!("theme_fonts: init() not called; family aliasing stays inactive");
      report_hook_health(0, 0, 0, false, false);
      return report.registered > 0;
   };

   if defer_off_ui && needs_attach(&syms) {
      ATTACH_DEFERRED.store(true, Ordering::Release);
      let any_live = ORIG_WINDOW_RESOLVE_FONT.load(Ordering::Acquire) != 0
         || ORIG_TEXT_RESOLVE_FONT.load(Ordering::Acquire) != 0;
      let was_active = ALIAS_ACTIVE.swap(any_live, Ordering::AcqRel);
      if !any_live {
         health::set_subsystem(
            "theme_fonts",
            HookState::Skipped,
            "awaiting UI thread to attach resolve_font hooks",
         );
      }
      crate::ui_tap::post_ui_thread();
      return report.registered > 0 || (any_live && aliases_changed) || was_active != any_live;
   }

   ATTACH_DEFERRED.store(false, Ordering::Release);
   let was_win = ORIG_WINDOW_RESOLVE_FONT.load(Ordering::Acquire) != 0;
   let was_text = ORIG_TEXT_RESOLVE_FONT.load(Ordering::Acquire) != 0;
   let (win_live, text_live) = attach_hooks_locked(syms, attach_fn);
   let any_live = win_live || text_live;
   let was_active = ALIAS_ACTIVE.swap(any_live, Ordering::AcqRel);
   let newly_attached = (win_live && !was_win) || (text_live && !was_text);
   report_hook_health(
      report.registered,
      report.skipped_dedup,
      alias_count,
      win_live,
      text_live,
   );
   newly_attached
      || was_active != any_live
      || (any_live && aliases_changed)
      || report.registered > 0
}

fn needs_attach(syms: &FontSyms) -> bool {
   (syms.window_resolve_font.is_some() && ORIG_WINDOW_RESOLVE_FONT.load(Ordering::Acquire) == 0)
      || (syms.text_resolve_font.is_some() && ORIG_TEXT_RESOLVE_FONT.load(Ordering::Acquire) == 0)
}

fn attach_hooks_locked(
   syms: FontSyms,
   mut attach_fn: impl FnMut(&str, usize, usize, &AtomicUsize) -> bool,
) -> (bool, bool) {
   let win_live = attach_one(
      "WindowTextSystem::resolve_font",
      syms.window_resolve_font,
      window_resolve_font_detour as *const () as usize,
      &ORIG_WINDOW_RESOLVE_FONT,
      &mut attach_fn,
   );
   let text_live = attach_one(
      "TextSystem::resolve_font",
      syms.text_resolve_font,
      text_resolve_font_detour as *const () as usize,
      &ORIG_TEXT_RESOLVE_FONT,
      &mut attach_fn,
   );
   (win_live, text_live)
}

fn attach_one(
   label: &str,
   target: Option<usize>,
   detour: usize,
   slot: &AtomicUsize,
   attach_fn: &mut impl FnMut(&str, usize, usize, &AtomicUsize) -> bool,
) -> bool {
   if slot.load(Ordering::Acquire) != 0 {
      return true;
   }
   let Some(addr) = target else {
      return false;
   };
   attach_fn(label, addr, detour, slot)
}

#[cfg(not(all(target_os = "macos", target_arch = "x86_64")))]
fn real_attach_one(label: &str, addr: usize, detour: usize, slot: &AtomicUsize) -> bool {
   // SAFETY: `addr` is the verified `resolve_font` entry point from sigscan,
   // and `InlineHook::attach_into` publishes the trampoline into `slot` with
   // `Ordering::Release` strictly before patching the prologue.
   match unsafe { InlineHook::attach_into(addr, detour, slot) } {
      Ok(h) => {
         let _ = h.leak();
         log::info!("theme_fonts: attached {label} hook");
         true
      },
      Err(err) => {
         log::warn!("theme_fonts: {label} hook failed: {err}");
         false
      },
   }
}

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
fn real_attach_one(_label: &str, _addr: usize, _detour: usize, _slot: &AtomicUsize) -> bool {
   false
}

/// Reads a `gpui::SharedString` at `ptr` (24 bytes: inline `<= 0x17`, static
/// `0x18`, or `Arc<str>` `0x19`) into a bounded UTF-8 slice.
///
/// # Safety
/// `ptr` must be null or point at a live 24-byte `SharedString` whose backing
/// buffer (for static/`Arc`) stays readable for `'a`.
unsafe fn read_shared_string_slice<'a>(ptr: *const u8) -> Option<&'a str> {
   if ptr.is_null() {
      return None;
   }
   // SAFETY: Per contract `ptr` points at a 24-byte `SharedString`.
   let tag = unsafe { *ptr };
   let (data_ptr, len) = if tag <= SharedString::MAX_INLINE as u8 {
      // SAFETY: Inline UTF-8 payload occupies `ptr[1..=tag]`.
      (unsafe { ptr.add(1) }, tag as usize)
   } else if tag == SharedString::STATIC {
      // SAFETY: Static variant stores `(ptr, len)` at offsets `+8` and `+16`.
      let p = unsafe { ptr.add(8).cast::<*const u8>().read_unaligned() };
      let l = unsafe { ptr.add(16).cast::<usize>().read_unaligned() };
      (p, l)
   } else if tag == SharedString::ARC {
      // SAFETY: `Arc<str>` variant stores `(arc_inner, len)` at `+8` and `+16`;
      // string bytes start at `arc_inner + 0x10`.
      let arc = unsafe { ptr.add(8).cast::<*const u8>().read_unaligned() };
      let l = unsafe { ptr.add(16).cast::<usize>().read_unaligned() };
      if arc.is_null() || (arc as usize).checked_add(ARC_DATA_OFF).is_none() {
         return None;
      }
      (unsafe { arc.add(ARC_DATA_OFF) }, l)
   } else {
      return None;
   };

   if len == 0 {
      return Some("");
   }
   if len > MAX_FAMILY_LEN || data_ptr.is_null() || (data_ptr as usize).checked_add(len).is_none() {
      return None;
   }
   // SAFETY: `data_ptr` is non-null, does not wrap, and per contract points at
   // `len` live bytes valid for `'a`.
   std::str::from_utf8(unsafe { std::slice::from_raw_parts(data_ptr, len) }).ok()
}

/// Looks up a font family in `aliases` without heap allocation for ASCII names
/// up to 128 bytes or Unicode names matched char-by-char.
fn lookup_alias<'a>(
   aliases: &'a HashMap<String, InternedSharedString>,
   family: &str,
) -> Option<&'a InternedSharedString> {
   let trimmed = family.trim();
   if trimmed.is_empty() || aliases.is_empty() {
      return None;
   }
   if trimmed.is_ascii() && trimmed.len() <= 128 {
      let mut buf = [0u8; 128];
      for (dst, &b) in buf.iter_mut().zip(trimmed.as_bytes()) {
         *dst = b.to_ascii_lowercase();
      }
      let key = std::str::from_utf8(&buf[..trimmed.len()]).ok()?;
      return aliases.get(key);
   }
   aliases
      .iter()
      .find(|(k, _)| trimmed.chars().flat_map(char::to_lowercase).eq(k.chars()))
      .map(|(_, v)| v)
}

/// If `font`'s family at offset `0x00` matches an entry in `aliases`, returns a
/// 48-byte stack copy with bytes `0x00..0x18` replaced by the pre-interned
/// `SharedString` and bytes `0x18..0x30` preserved verbatim. Never mutates
/// `*font`.
///
/// # Safety
/// `font` must be null or point at a live 48-byte `gpui::Font` struct.
unsafe fn rewrite_font_copy(
   font: *const u8,
   aliases: &HashMap<String, InternedSharedString>,
) -> Option<AlignedFont> {
   if font.is_null() {
      return None;
   }
   // SAFETY: Per contract `font` begins with `family: SharedString` (24 bytes).
   let family = unsafe { read_shared_string_slice(font) }?;
   let replacement = lookup_alias(aliases, family)?;

   let mut copy = AlignedFont([0u8; FONT_SIZE]);
   // SAFETY: Per contract `font` is readable for `FONT_SIZE` (48) bytes.
   unsafe {
      std::ptr::copy_nonoverlapping(font, copy.0.as_mut_ptr(), FONT_SIZE);
   }
   copy.0[..SHARED_STRING_SIZE].copy_from_slice(&replacement.as_bytes());
   Some(copy)
}

fn poison_detour() {
   if !POISONED.swap(true, Ordering::AcqRel) {
      ALIAS_ACTIVE.store(false, Ordering::Release);
      log::error!("theme_fonts: resolve_font detour panicked; disabling font aliasing");
      health::set_subsystem(
         "theme_fonts",
         HookState::Failed,
         "resolve_font detour panicked; disabled",
      );
   }
}

unsafe fn call_with_remap(orig: ResolveFontFn, this: *mut c_void, font: *const u8) -> usize {
   if !ALIAS_ACTIVE.load(Ordering::Acquire) || POISONED.load(Ordering::Acquire) || font.is_null() {
      // SAFETY: Fast-path pass-through to original function with unchanged
      // args.
      return unsafe { orig(this, font) };
   }

   let Some(_depth) = ResolveFontGuard::enter() else {
      // SAFETY: Already inside `resolve_font` on this thread; pass straight
      // through to avoid double-remapping or ping-pong (`a -> b -> c`).
      return unsafe { orig(this, font) };
   };

   let remapped = catch_unwind(AssertUnwindSafe(|| {
      let map = ALIAS_MAP.read().unwrap_or_else(PoisonError::into_inner);
      // SAFETY: `font` is non-null and live for the duration of `orig`.
      unsafe { rewrite_font_copy(font, &map) }
   }));

   match remapped {
      Ok(Some(copy)) => {
         // SAFETY: `copy` is an 8-byte-aligned 48-byte `Font` copy living on
         // the stack across `orig` with an inline/static `SharedString` at
         // offset `0x00`; the original `*font` buffer is never mutated.
         unsafe { orig(this, copy.0.as_ptr()) }
      },
      Ok(None) => {
         // SAFETY: Unmatched family; pass caller's `font` through unchanged.
         unsafe { orig(this, font) }
      },
      Err(_) => {
         poison_detour();
         // SAFETY: Safe fallback to original function after disabling aliasing.
         unsafe { orig(this, font) }
      },
   }
}

unsafe extern "C-unwind" fn window_resolve_font_detour(
   this: *mut c_void,
   font: *const u8,
) -> usize {
   // SAFETY: `ORIG_WINDOW_RESOLVE_FONT` holds the trampoline published before
   // the hook was patched.
   let orig: ResolveFontFn =
      unsafe { std::mem::transmute(ORIG_WINDOW_RESOLVE_FONT.load(Ordering::Acquire)) };
   // SAFETY: Forwarded detour contract.
   unsafe { call_with_remap(orig, this, font) }
}

unsafe extern "C-unwind" fn text_resolve_font_detour(this: *mut c_void, font: *const u8) -> usize {
   // SAFETY: `ORIG_TEXT_RESOLVE_FONT` holds the trampoline published before the
   // hook was patched.
   let orig: ResolveFontFn =
      unsafe { std::mem::transmute(ORIG_TEXT_RESOLVE_FONT.load(Ordering::Acquire)) };
   // SAFETY: Forwarded detour contract.
   unsafe { call_with_remap(orig, this, font) }
}
