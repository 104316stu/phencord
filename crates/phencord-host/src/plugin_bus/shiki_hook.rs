//! Cross-OS `syntax_highlight_dispatch` detour wired to
//! `phencord_themes::highlight`.
//!
//! Verified identical ABI & struct layouts on macOS `arm64` (`0x785a210`),
//! Windows `x86_64` PE (`0x0dd4af3a`), and Linux `x86_64` ELF (`0x1200daa8`).
//! Emits `tag == 1` truecolor RGB ANSI spans unconditionally accepted by
//! Discord's span resolver with no `"ansi"` gate.

use std::{
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::{
      Arc,
      LazyLock,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicUsize,
         Ordering,
      },
   },
};

use phencord_sigscan::Wave3HookSigs;
use phencord_themes::highlight::{
   HighlightSpan,
   HighlightTheme,
   MAX_HIGHLIGHT_BYTES,
   OwnedHighlightTheme,
   available_themes,
   highlight_code,
   normalize_language,
   theme_by_name,
};

use super::{
   retry::SyncOutcome,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
   wave3_policy::{
      DEFAULT_SHIKI_THEME_PRESET_ID,
      POLICY_SHIKI_CODEBLOCKS,
      is_policy_enabled,
      set_shiki_theme_preset_id as store_shiki_theme_preset_id,
      shiki_theme_preset_id,
   },
};
use crate::ui_tap;

pub(super) const MAX_LANG_BYTES: usize = 64;

const SPAN_TAG_ANSI: u8 = 1;
const ANSI_COLOR_RGB: u8 = 1;
const ANSI_COLOR_DEFAULT: u8 = 2;

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DiscordString {
   pub(super) cap: usize,
   pub(super) ptr: *mut u8,
   pub(super) len: usize,
}

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DiscordVec<T> {
   pub(super) cap: usize,
   pub(super) ptr: *mut T,
   pub(super) len: usize,
}

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct StyledSpanRaw {
   pub(super) start:         usize,
   pub(super) end:           usize,
   pub(super) tag:           u8,
   pub(super) bold:          u8,
   pub(super) italic:        u8,
   pub(super) underline:     u8,
   pub(super) strikethrough: u8,
   pub(super) fg:            [u8; 4],
   pub(super) bg:            [u8; 4],
   pub(super) _pad:          [u8; 11],
}

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HighlightResultRaw {
   pub(super) text:  DiscordString,
   pub(super) spans: DiscordVec<StyledSpanRaw>,
}

impl HighlightResultRaw {
   #[inline]
   pub(super) const fn none() -> Self {
      Self {
         text:  DiscordString {
            cap: usize::MAX,
            ptr: core::ptr::null_mut(),
            len: 0,
         },
         spans: DiscordVec {
            cap: 0,
            ptr: core::ptr::null_mut(),
            len: 0,
         },
      }
   }
}

const _: () = {
   assert!(core::mem::size_of::<DiscordString>() == 0x18);
   assert!(core::mem::align_of::<DiscordString>() == 8);
   assert!(core::mem::offset_of!(DiscordString, cap) == 0x00);
   assert!(core::mem::offset_of!(DiscordString, ptr) == 0x08);
   assert!(core::mem::offset_of!(DiscordString, len) == 0x10);

   assert!(core::mem::size_of::<DiscordVec<StyledSpanRaw>>() == 0x18);
   assert!(core::mem::align_of::<DiscordVec<StyledSpanRaw>>() == 8);
   assert!(core::mem::offset_of!(DiscordVec<StyledSpanRaw>, cap) == 0x00);
   assert!(core::mem::offset_of!(DiscordVec<StyledSpanRaw>, ptr) == 0x08);
   assert!(core::mem::offset_of!(DiscordVec<StyledSpanRaw>, len) == 0x10);

   assert!(core::mem::size_of::<StyledSpanRaw>() == 0x28);
   assert!(core::mem::align_of::<StyledSpanRaw>() == 8);
   assert!(core::mem::offset_of!(StyledSpanRaw, start) == 0x00);
   assert!(core::mem::offset_of!(StyledSpanRaw, end) == 0x08);
   assert!(core::mem::offset_of!(StyledSpanRaw, tag) == 0x10);
   assert!(core::mem::offset_of!(StyledSpanRaw, bold) == 0x11);
   assert!(core::mem::offset_of!(StyledSpanRaw, italic) == 0x12);
   assert!(core::mem::offset_of!(StyledSpanRaw, underline) == 0x13);
   assert!(core::mem::offset_of!(StyledSpanRaw, strikethrough) == 0x14);
   assert!(core::mem::offset_of!(StyledSpanRaw, fg) == 0x15);
   assert!(core::mem::offset_of!(StyledSpanRaw, bg) == 0x19);

   assert!(core::mem::size_of::<HighlightResultRaw>() == 0x30);
   assert!(core::mem::align_of::<HighlightResultRaw>() == 8);
   assert!(core::mem::offset_of!(HighlightResultRaw, text) == 0x00);
   assert!(core::mem::offset_of!(HighlightResultRaw, spans) == 0x18);
};

/// Fast-path gate avoiding the `RwLock` on every codeblock when using a
/// built-in theme.
static SHIKI_CUSTOM_ACTIVE: AtomicBool = AtomicBool::new(false);
static SHIKI_CUSTOM_THEME: LazyLock<RwLock<Option<Arc<OwnedHighlightTheme>>>> =
   LazyLock::new(|| RwLock::new(None));

pub(super) static ORIG_SYNTAX_HIGHLIGHT_DISPATCH: AtomicUsize = AtomicUsize::new(0);

type SyntaxHighlightDispatchFn = unsafe extern "C" fn(
   *mut HighlightResultRaw,
   *const u8,
   usize,
   *const u8,
   usize,
   u8,
) -> *mut HighlightResultRaw;

/// Selects a built-in Shiki `HighlightTheme` preset by numeric ID stored in
/// `wave3_policy` (out-of-range IDs fall back to `Dark Plus`) and clears any
/// custom theme override.
#[cfg_attr(not(test), allow(dead_code))]
pub fn set_shiki_theme_preset_id(preset_id: usize) {
   store_shiki_theme_preset_id(preset_id);
   set_shiki_custom_theme(None);
}

/// Selects a built-in Shiki theme by id, name, alias, or CDN URL stem and
/// clears any custom theme override.
#[cfg_attr(not(test), allow(dead_code))]
pub fn set_shiki_theme_by_name(name: &str) {
   let target = theme_by_name(name);
   let idx = available_themes()
      .iter()
      .position(|t| t.id == target.id)
      .unwrap_or(DEFAULT_SHIKI_THEME_PRESET_ID);
   set_shiki_theme_preset_id(idx);
}

/// Installs or clears a parsed custom VSCode/TextMate syntax theme override.
#[cfg_attr(not(test), allow(dead_code))]
pub fn set_shiki_custom_theme(theme: Option<OwnedHighlightTheme>) {
   let mut guard = SHIKI_CUSTOM_THEME
      .write()
      .unwrap_or_else(PoisonError::into_inner);
   match theme {
      Some(custom) => {
         *guard = Some(Arc::new(custom));
         SHIKI_CUSTOM_ACTIVE.store(true, Ordering::Release);
      },
      None => {
         *guard = None;
         SHIKI_CUSTOM_ACTIVE.store(false, Ordering::Release);
      },
   }
}

/// Restores the default built-in Shiki theme (`Dark Plus`) and clears any
/// custom theme override.
#[cfg_attr(not(test), allow(dead_code))]
pub fn clear_shiki_theme() {
   set_shiki_theme_preset_id(DEFAULT_SHIKI_THEME_PRESET_ID);
}

#[inline]
pub(super) fn active_builtin_theme() -> &'static HighlightTheme {
   let themes = available_themes();
   let idx = shiki_theme_preset_id();
   themes
      .get(idx)
      .copied()
      .unwrap_or_else(|| theme_by_name("dark-plus"))
}

#[inline]
fn active_custom_theme() -> Option<Arc<OwnedHighlightTheme>> {
   if !SHIKI_CUSTOM_ACTIVE.load(Ordering::Acquire) {
      return None;
   }
   SHIKI_CUSTOM_THEME
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
}

#[inline]
const fn encode_ansi_color(rgb: Option<[u8; 3]>) -> [u8; 4] {
   match rgb {
      Some([r, g, b]) => [ANSI_COLOR_RGB, r, g, b],
      None => [ANSI_COLOR_DEFAULT, 0, 0, 0],
   }
}

#[inline]
const fn to_styled_span_raw(span: HighlightSpan) -> StyledSpanRaw {
   StyledSpanRaw {
      start:         span.start,
      end:           span.end,
      tag:           SPAN_TAG_ANSI,
      bold:          span.bold as u8,
      italic:        span.italic as u8,
      underline:     span.underline as u8,
      strikethrough: 0,
      fg:            encode_ansi_color(span.fg),
      bg:            encode_ansi_color(span.bg),
      _pad:          [0u8; 11],
   }
}

#[inline]
fn should_highlight(lang: &str, code: &str) -> bool {
   if lang.is_empty()
      || lang.len() > MAX_LANG_BYTES
      || code.is_empty()
      || code.len() > MAX_HIGHLIGHT_BYTES
   {
      return false;
   }
   if lang.trim().eq_ignore_ascii_case("ansi") {
      return false;
   }
   normalize_language(lang).is_some()
}

fn convert_spans(code_len: usize, spans: Vec<HighlightSpan>) -> Option<Vec<StyledSpanRaw>> {
   let mut out = Vec::with_capacity(spans.len());
   let mut prev_end = 0usize;
   for span in spans {
      if span.start < prev_end || span.start >= span.end || span.end > code_len {
         return None;
      }
      prev_end = span.end;
      out.push(to_styled_span_raw(span));
   }
   (!out.is_empty()).then_some(out)
}

/// Pure-safe helper converting `highlight_code(lang, code, theme)` output into
/// Discord's `tag == 1` `StyledSpanRaw` entries, returning `None` when Discord
/// should keep its native renderer.
#[cfg(test)]
pub(super) fn build_styled_spans(
   lang: &str,
   code: &str,
   theme: &HighlightTheme,
) -> Option<Vec<StyledSpanRaw>> {
   if !should_highlight(lang, code) {
      return None;
   }
   convert_spans(code.len(), highlight_code(lang, code, theme))
}

fn build_styled_spans_active(lang: &str, code: &str) -> Option<Vec<StyledSpanRaw>> {
   if !should_highlight(lang, code) {
      return None;
   }
   let spans = if let Some(custom) = active_custom_theme() {
      custom.highlight_code(lang, code)
   } else {
      highlight_code(lang, code, active_builtin_theme())
   };
   convert_spans(code.len(), spans)
}

/// Attempts to highlight `(lang_ptr, lang_len)` / `(code_ptr, code_len)` with
/// the active Shiki theme and write a Discord-owned `HighlightResultRaw` into
/// `sret`. Returns `false` (freeing any partial allocation) to fall back.
///
/// # Safety
/// - `sret` must point to a writable `HighlightResultRaw` slot.
/// - Non-null `lang_ptr`/`code_ptr` must be readable for `lang_len`/`code_len`
///   bytes.
pub(super) unsafe fn try_write_highlight_result(
   sret: *mut HighlightResultRaw,
   lang_ptr: *const u8,
   lang_len: usize,
   code_ptr: *const u8,
   code_len: usize,
) -> bool {
   if sret.is_null()
      || lang_ptr.is_null()
      || code_ptr.is_null()
      || lang_len == 0
      || lang_len > MAX_LANG_BYTES
      || code_len == 0
      || code_len > MAX_HIGHLIGHT_BYTES
   {
      return false;
   }
   // SAFETY: Both pointers are non-null with bounded lengths; caller guarantees
   // readability for the duration of the detour.
   let (lang_bytes, code_bytes) = unsafe {
      (
         core::slice::from_raw_parts(lang_ptr, lang_len),
         core::slice::from_raw_parts(code_ptr, code_len),
      )
   };
   let (Ok(lang), Ok(code)) = (
      core::str::from_utf8(lang_bytes),
      core::str::from_utf8(code_bytes),
   ) else {
      return false;
   };
   let Some(spans) = build_styled_spans_active(lang, code) else {
      return false;
   };
   let Some(spans_bytes) = spans
      .len()
      .checked_mul(core::mem::size_of::<StyledSpanRaw>())
   else {
      return false;
   };
   let Some(text_ptr) = ui_tap::alloc_raw(code.len(), 1) else {
      return false;
   };
   let Some(spans_ptr) = ui_tap::alloc_raw(spans_bytes, core::mem::align_of::<StyledSpanRaw>())
   else {
      // SAFETY: `text_ptr` was just allocated with `(code.len(), 1)` and has
      // not been handed to Discord.
      unsafe { ui_tap::dealloc_raw(text_ptr, code.len(), 1) };
      return false;
   };
   let spans_typed = spans_ptr.cast::<StyledSpanRaw>();
   // SAFETY: `text_ptr` owns `code.len()` writable bytes and `spans_typed` owns
   // `spans.len()` aligned writable `StyledSpanRaw` entries; `sret` is a valid
   // caller-owned output slot.
   unsafe {
      core::ptr::copy_nonoverlapping(code.as_ptr(), text_ptr, code.len());
      core::ptr::copy_nonoverlapping(spans.as_ptr(), spans_typed, spans.len());
      sret.write_unaligned(HighlightResultRaw {
         text:  DiscordString {
            cap: code.len(),
            ptr: text_ptr,
            len: code.len(),
         },
         spans: DiscordVec {
            cap: spans.len(),
            ptr: spans_typed,
            len: spans.len(),
         },
      });
   }
   true
}

/// Lazily installs the cross-OS `syntax_highlight_dispatch` detour when
/// `enabled` is true and the trampoline slot is still empty.
///
/// # Safety
/// Every `Some(rva)` in `sigs` must point to the validated
/// `syntax_highlight_dispatch` entry in the image loaded at `base_live`.
pub(super) unsafe fn install_shiki_hook(
   summary: &mut Wave3InstallSummary,
   enabled: bool,
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
) {
   if !enabled || ORIG_SYNTAX_HIGHLIGHT_DISPATCH.load(Ordering::Acquire) != 0 {
      return;
   }
   if !ui_tap::has_allocator() {
      if sigs.syntax_highlight_dispatch_rva.is_some() {
         summary.skipped += 1;
         log::warn!(
            "shiki_hook: Discord allocator unavailable, skipping syntax_highlight_dispatch hook"
         );
      }
      return;
   }
   // SAFETY: `attach_sret_into` exposes the hidden `0x30`-byte `sret` slot as
   // arg 0 on ARM64 (`x8` <-> `x0` thunk), SysV x86_64 (`rdi`), and Win64
   // (`rcx`), matching `detour_syntax_highlight_dispatch`.
   unsafe {
      attach_if_needed(
         summary,
         true,
         base_live,
         sigs.syntax_highlight_dispatch_rva,
         detour_syntax_highlight_dispatch as *const () as usize,
         &ORIG_SYNTAX_HIGHLIGHT_DISPATCH,
         true,
         outcome,
      );
   }
}

pub(super) unsafe extern "C" fn detour_syntax_highlight_dispatch(
   sret: *mut HighlightResultRaw,
   lang_ptr: *const u8,
   lang_len: usize,
   code_ptr: *const u8,
   code_len: usize,
   allow_ext: u8,
) -> *mut HighlightResultRaw {
   if !sret.is_null() && is_policy_enabled(POLICY_SHIKI_CODEBLOCKS) {
      let wrote = panic::catch_unwind(AssertUnwindSafe(|| {
         // SAFETY: Caller supplies valid `sret` and borrowed input buffers for
         // the duration of `syntax_highlight_dispatch`.
         unsafe { try_write_highlight_result(sret, lang_ptr, lang_len, code_ptr, code_len) }
      }))
      .unwrap_or(false);
      if wrote {
         return sret;
      }
   }

   let tramp = ORIG_SYNTAX_HIGHLIGHT_DISPATCH.load(Ordering::Acquire);
   if tramp == 0 {
      if !sret.is_null() {
         // SAFETY: Avoid leaving caller's `Option<HighlightResult>` output slot
         // uninitialized if invoked without a trampoline.
         unsafe { sret.write_unaligned(HighlightResultRaw::none()) };
      }
      return sret;
   }
   // SAFETY: Published by `attach_sret_into` for `syntax_highlight_dispatch`.
   let orig: SyntaxHighlightDispatchFn = unsafe { core::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(sret, lang_ptr, lang_len, code_ptr, code_len, allow_ext) };
   sret
}
