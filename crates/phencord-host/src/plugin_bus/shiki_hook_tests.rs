//! Unit tests for `shiki_hook` ABI layout, span conversion, theme state,
//! allocator ownership/rollback, and live `attach_sret_into` dispatch.

use std::{
   cell::Cell,
   sync::{
      PoisonError,
      atomic::Ordering,
   },
};

use phencord_themes::highlight::{
   MAX_HIGHLIGHT_BYTES,
   parse_vscode_theme_json,
   theme_by_name,
};

use super::{
   shiki_hook::{
      DiscordString,
      DiscordVec,
      HighlightResultRaw,
      ORIG_SYNTAX_HIGHLIGHT_DISPATCH,
      StyledSpanRaw,
      active_builtin_theme,
      build_styled_spans,
      clear_shiki_theme,
      detour_syntax_highlight_dispatch,
      set_shiki_custom_theme,
      set_shiki_theme_by_name,
      set_shiki_theme_preset_id,
      try_write_highlight_result,
   },
   wave3_policy::{
      DEFAULT_SHIKI_THEME_PRESET_ID,
      POLICY_SHIKI_CODEBLOCKS,
      reset_policy_state,
      set_policy_state,
      shiki_theme_preset_id,
   },
};
use crate::ui_tap::{
   AllocTestGuard as AllocGuard,
   dealloc_raw as dealloc_bytes,
};

struct StateGuard;

impl StateGuard {
   fn enter() -> Self {
      reset_policy_state();
      clear_shiki_theme();
      ORIG_SYNTAX_HIGHLIGHT_DISPATCH.store(0, Ordering::Release);
      Self
   }
}

impl Drop for StateGuard {
   fn drop(&mut self) {
      reset_policy_state();
      clear_shiki_theme();
      ORIG_SYNTAX_HIGHLIGHT_DISPATCH.store(0, Ordering::Release);
   }
}

thread_local! {
   static FALLBACK_CALLED: Cell<Option<(usize, u8)>> = const { Cell::new(None) };
}

unsafe extern "C" fn fake_orig_dispatch(
   sret: *mut HighlightResultRaw,
   _lang_ptr: *const u8,
   _lang_len: usize,
   _code_ptr: *const u8,
   code_len: usize,
   allow_ext: u8,
) -> *mut HighlightResultRaw {
   FALLBACK_CALLED.with(|c| c.set(Some((code_len, allow_ext))));
   // SAFETY: Caller passed a valid writable `HighlightResultRaw` slot.
   unsafe { sret.write_unaligned(HighlightResultRaw::none()) };
   sret
}

fn assert_valid_spans(code: &str, spans: &[StyledSpanRaw]) {
   assert!(!spans.is_empty());
   let mut prev_end = 0usize;
   for s in spans {
      assert_eq!(s.tag, 1);
      assert_eq!(s.strikethrough, 0);
      assert_eq!(s._pad, [0u8; 11]);
      assert!(s.start >= prev_end, "overlapping span: {s:?}");
      assert!(s.start < s.end && s.end <= code.len(), "bad range: {s:?}");
      assert!(code.is_char_boundary(s.start));
      assert!(code.is_char_boundary(s.end));
      assert!(matches!(s.fg, [1, _, _, _] | [2, 0, 0, 0]));
      assert!(matches!(s.bg, [1, _, _, _] | [2, 0, 0, 0]));
      assert!(s.bold <= 1 && s.italic <= 1 && s.underline <= 1);
      prev_end = s.end;
   }
}

#[test]
fn raw_abi_sizes_and_field_offsets_match_triple_os_spec() {
   assert_eq!(core::mem::size_of::<DiscordString>(), 0x18);
   assert_eq!(core::mem::size_of::<DiscordVec<StyledSpanRaw>>(), 0x18);
   assert_eq!(core::mem::size_of::<StyledSpanRaw>(), 0x28);
   assert_eq!(core::mem::size_of::<HighlightResultRaw>(), 0x30);

   assert_eq!(core::mem::offset_of!(StyledSpanRaw, start), 0x00);
   assert_eq!(core::mem::offset_of!(StyledSpanRaw, end), 0x08);
   assert_eq!(core::mem::offset_of!(StyledSpanRaw, tag), 0x10);
   assert_eq!(core::mem::offset_of!(StyledSpanRaw, bold), 0x11);
   assert_eq!(core::mem::offset_of!(StyledSpanRaw, italic), 0x12);
   assert_eq!(core::mem::offset_of!(StyledSpanRaw, underline), 0x13);
   assert_eq!(core::mem::offset_of!(StyledSpanRaw, strikethrough), 0x14);
   assert_eq!(core::mem::offset_of!(StyledSpanRaw, fg), 0x15);
   assert_eq!(core::mem::offset_of!(StyledSpanRaw, bg), 0x19);
   assert_eq!(core::mem::offset_of!(HighlightResultRaw, text), 0x00);
   assert_eq!(core::mem::offset_of!(HighlightResultRaw, spans), 0x18);
   assert_eq!(HighlightResultRaw::none().text.cap, usize::MAX);
}

#[test]
fn build_styled_spans_covers_rust_json_multiline_html_and_flags() {
   let dark_plus = theme_by_name("dark-plus");

   let rust_code = "// note\nfn main() { let x = 42; }";
   let rust_spans = build_styled_spans("rust", rust_code, dark_plus).expect("rust spans");
   assert_valid_spans(rust_code, &rust_spans);
   assert!(
      rust_spans.iter().any(|s| s.italic == 1),
      "expected italic comment span in Dark Plus"
   );

   let diff_code = "@@ -1 +1 @@\n-old\n+new\n";
   let diff_spans = build_styled_spans("diff", diff_code, dark_plus).expect("diff spans");
   assert_valid_spans(diff_code, &diff_spans);
   assert!(
      diff_spans.iter().any(|s| s.bold == 1),
      "expected bold diff header span"
   );
   assert!(
      diff_spans.iter().any(|s| s.bg[0] == 1),
      "expected truecolor bg span on diff lines"
   );

   let json_code = r#"{"ok": true, "count": 7}"#;
   let json_spans = build_styled_spans("json", json_code, dark_plus).expect("json spans");
   assert_valid_spans(json_code, &json_spans);
   assert!(json_spans.iter().any(|s| s.fg == [1, 0x9C, 0xDC, 0xFE]));

   let html_code = "<div\n  class=\"hero\"\n>Hello</div>";
   let html_spans = build_styled_spans("html", html_code, dark_plus).expect("html spans");
   assert_valid_spans(html_code, &html_spans);
   assert!(
      html_spans.iter().any(|s| s.fg[0] == 1),
      "expected colored spans for multiline HTML"
   );
}

#[test]
fn build_styled_spans_skips_ansi_empty_oversized_and_unknown_langs() {
   let dark_plus = theme_by_name("dark-plus");
   assert!(build_styled_spans("ansi", "\x1b[31mred\x1b[0m", dark_plus).is_none());
   assert!(build_styled_spans("ANSI", "hi", dark_plus).is_none());
   assert!(build_styled_spans(" ansi ", "hi", dark_plus).is_none());
   assert!(build_styled_spans("rust", "", dark_plus).is_none());
   assert!(build_styled_spans("", "let x = 1;", dark_plus).is_none());
   assert!(build_styled_spans("unknown-lang-xyz", "hello world", dark_plus).is_none());
   assert!(build_styled_spans(&"a".repeat(65), "let x = 1;", dark_plus).is_none());
   let huge = "a".repeat(MAX_HIGHLIGHT_BYTES + 1);
   assert!(build_styled_spans("rust", &huge, dark_plus).is_none());
}

#[test]
fn theme_state_switches_builtin_and_custom_with_underline() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _state = StateGuard::enter();
   let _alloc = AllocGuard::install();

   assert_eq!(active_builtin_theme().id, "dark-plus");
   set_shiki_theme_by_name("dracula");
   assert_eq!(active_builtin_theme().id, "dracula");

   let custom = parse_vscode_theme_json(
      r##"{
         "name": "Custom Test",
         "tokenColors": [
            {
               "scope": "keyword",
               "settings": { "foreground": "#112233", "fontStyle": "bold underline" }
            }
         ]
      }"##,
   )
   .expect("parse custom theme");
   set_shiki_custom_theme(Some(custom));
   set_policy_state(POLICY_SHIKI_CODEBLOCKS, 200, 0);

   let lang = "rust";
   let code = "let x = 1;";
   let mut out = HighlightResultRaw::none();
   // SAFETY: Valid pointers to stack variables and live `out` slot.
   let ok = unsafe {
      try_write_highlight_result(
         &mut out,
         lang.as_ptr(),
         lang.len(),
         code.as_ptr(),
         code.len(),
      )
   };
   assert!(ok);
   assert_eq!(out.text.len, code.len());
   assert!(out.spans.len > 0);
   // SAFETY: Allocated by `AllocGuard` via `try_write_highlight_result`.
   let spans = unsafe { core::slice::from_raw_parts(out.spans.ptr, out.spans.len) };
   assert!(
      spans
         .iter()
         .any(|s| { s.fg == [1, 0x11, 0x22, 0x33] && s.bold == 1 && s.underline == 1 })
   );
   // SAFETY: Freeing mock Discord allocations with exact original layouts.
   unsafe {
      dealloc_bytes(out.text.ptr, out.text.cap, 1);
      dealloc_bytes(
         out.spans.ptr.cast(),
         out.spans.cap * core::mem::size_of::<StyledSpanRaw>(),
         core::mem::align_of::<StyledSpanRaw>(),
      );
   }

   set_shiki_theme_by_name("nord");
   assert_eq!(active_builtin_theme().id, "nord");
   clear_shiki_theme();
   assert_eq!(active_builtin_theme().id, "dark-plus");
   assert_eq!(shiki_theme_preset_id(), DEFAULT_SHIKI_THEME_PRESET_ID);
}

#[test]
fn theme_preset_id_switches_runtime_colors_clears_custom_and_clamps() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _state = StateGuard::enter();
   let _alloc = AllocGuard::install();

   let dracula_idx = phencord_themes::highlight::available_themes()
      .iter()
      .position(|t| t.id == "dracula")
      .expect("dracula preset");
   let custom = parse_vscode_theme_json(
      r##"{
         "name": "Override",
         "tokenColors": [
            { "scope": "keyword", "settings": { "foreground": "#010203" } }
         ]
      }"##,
   )
   .expect("parse custom theme");
   set_shiki_custom_theme(Some(custom));
   set_shiki_theme_preset_id(dracula_idx);
   assert_eq!(shiki_theme_preset_id(), dracula_idx);
   assert_eq!(active_builtin_theme().id, "dracula");

   set_policy_state(POLICY_SHIKI_CODEBLOCKS, 200, 0);
   let lang = "rust";
   let code = "let x = 1;";
   let mut out = HighlightResultRaw::none();
   // SAFETY: Valid pointers to stack inputs and live output slot.
   let ok = unsafe {
      try_write_highlight_result(
         &mut out,
         lang.as_ptr(),
         lang.len(),
         code.as_ptr(),
         code.len(),
      )
   };
   assert!(ok);
   // SAFETY: Allocated by `AllocGuard` via `try_write_highlight_result`.
   unsafe {
      let spans = core::slice::from_raw_parts(out.spans.ptr, out.spans.len);
      assert!(spans.iter().any(|s| s.fg == [1, 0xFF, 0x79, 0xC6]));
      dealloc_bytes(out.text.ptr, out.text.cap, 1);
      dealloc_bytes(
         out.spans.ptr.cast(),
         out.spans.cap * core::mem::size_of::<StyledSpanRaw>(),
         core::mem::align_of::<StyledSpanRaw>(),
      );
   }

   set_shiki_theme_preset_id(usize::MAX);
   assert_eq!(shiki_theme_preset_id(), DEFAULT_SHIKI_THEME_PRESET_ID);
   assert_eq!(active_builtin_theme().id, "dark-plus");
}

#[test]
fn detour_allocates_exact_buffers_and_rolls_back_on_second_alloc_failure() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _state = StateGuard::enter();
   let alloc = AllocGuard::install();

   ORIG_SYNTAX_HIGHLIGHT_DISPATCH
      .store(fake_orig_dispatch as *const () as usize, Ordering::Release);
   FALLBACK_CALLED.with(|c| c.set(None));

   let lang = "rust";
   let code = "fn answer() -> u32 { 42 }";

   // Disabled policy -> forwards immediately with zero allocations.
   let mut out = HighlightResultRaw::none();
   // SAFETY: Valid pointers and initialized fake trampoline.
   let ret = unsafe {
      detour_syntax_highlight_dispatch(
         &mut out,
         lang.as_ptr(),
         lang.len(),
         code.as_ptr(),
         code.len(),
         1,
      )
   };
   assert_eq!(ret, &mut out as *mut _);
   assert_eq!(FALLBACK_CALLED.with(Cell::get), Some((code.len(), 1)));
   assert_eq!(alloc.stats(), (0, 0, 0, 0));

   // Enabled policy, happy path -> allocates text (align 1) and spans (align
   // 8).
   set_policy_state(POLICY_SHIKI_CODEBLOCKS, 200, 0);
   FALLBACK_CALLED.with(|c| c.set(None));
   let mut out = HighlightResultRaw::none();
   // SAFETY: Valid pointers and initialized fake trampoline.
   let ret = unsafe {
      detour_syntax_highlight_dispatch(
         &mut out,
         lang.as_ptr(),
         lang.len(),
         code.as_ptr(),
         code.len(),
         1,
      )
   };
   assert_eq!(ret, &mut out as *mut _);
   assert_eq!(FALLBACK_CALLED.with(Cell::get), None);
   assert_eq!(out.text.len, code.len());
   assert_eq!(out.text.cap, code.len());
   assert_eq!(out.spans.len, out.spans.cap);
   assert_eq!(alloc.stats(), (2, 0, 2, 0));
   // SAFETY: Reading freshly populated Discord-owned allocations before
   // freeing.
   unsafe {
      let text_bytes = core::slice::from_raw_parts(out.text.ptr, out.text.len);
      assert_eq!(text_bytes, code.as_bytes());
      let spans = core::slice::from_raw_parts(out.spans.ptr, out.spans.len);
      assert_valid_spans(code, spans);
      dealloc_bytes(out.text.ptr, out.text.cap, 1);
      dealloc_bytes(
         out.spans.ptr.cast(),
         out.spans.cap * core::mem::size_of::<StyledSpanRaw>(),
         core::mem::align_of::<StyledSpanRaw>(),
      );
   }
   assert_eq!(alloc.stats(), (2, 2, 0, 0));

   // Fail the 2nd allocation (spans) -> 1st allocation (text) MUST be freed
   // and call MUST fall back to `orig`.
   let alloc_fail = AllocGuard::install();
   alloc_fail.fail_alloc_at(Some(1));
   FALLBACK_CALLED.with(|c| c.set(None));
   let mut out = HighlightResultRaw::none();
   // SAFETY: Valid pointers and initialized fake trampoline.
   let ret = unsafe {
      detour_syntax_highlight_dispatch(
         &mut out,
         lang.as_ptr(),
         lang.len(),
         code.as_ptr(),
         code.len(),
         1,
      )
   };
   assert_eq!(ret, &mut out as *mut _);
   assert_eq!(FALLBACK_CALLED.with(Cell::get), Some((code.len(), 1)));
   assert_eq!(out.text.cap, usize::MAX);
   assert_eq!(alloc_fail.stats(), (1, 1, 0, 0));
}

#[test]
fn detour_handles_invalid_utf8_and_missing_trampoline() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _state = StateGuard::enter();
   let alloc = AllocGuard::install();

   set_policy_state(POLICY_SHIKI_CODEBLOCKS, 200, 0);
   ORIG_SYNTAX_HIGHLIGHT_DISPATCH
      .store(fake_orig_dispatch as *const () as usize, Ordering::Release);
   FALLBACK_CALLED.with(|c| c.set(None));

   let bad_utf8 = [0xFFu8, 0xFE];
   let lang = b"rust";
   let mut out = HighlightResultRaw::none();
   // SAFETY: Valid pointers to stack byte slices.
   unsafe {
      detour_syntax_highlight_dispatch(
         &mut out,
         lang.as_ptr(),
         lang.len(),
         bad_utf8.as_ptr(),
         bad_utf8.len(),
         0,
      );
   }
   assert_eq!(FALLBACK_CALLED.with(Cell::get), Some((2, 0)));
   assert_eq!(alloc.stats(), (0, 0, 0, 0));

   // No trampoline and skipped language -> writes `Option::None` sentinel.
   ORIG_SYNTAX_HIGHLIGHT_DISPATCH.store(0, Ordering::Release);
   let mut out = HighlightResultRaw {
      text:  DiscordString {
         cap: 123,
         ptr: core::ptr::null_mut(),
         len: 0,
      },
      spans: DiscordVec {
         cap: 0,
         ptr: core::ptr::null_mut(),
         len: 0,
      },
   };
   let ansi = b"ansi";
   let code = b"hi";
   // SAFETY: Valid pointers to stack byte slices.
   unsafe {
      detour_syntax_highlight_dispatch(
         &mut out,
         ansi.as_ptr(),
         ansi.len(),
         code.as_ptr(),
         code.len(),
         0,
      );
   }
   assert_eq!(out.text.cap, usize::MAX);
}

#[inline(never)]
extern "C" fn sample_by_value_dispatch(
   lang_ptr: *const u8,
   lang_len: usize,
   code_ptr: *const u8,
   code_len: usize,
   allow_ext: u8,
) -> HighlightResultRaw {
   let a = core::hint::black_box(lang_len);
   let b = core::hint::black_box(code_len);
   let c = core::hint::black_box(usize::from(allow_ext));
   let _ = core::hint::black_box(lang_ptr);
   let _ = core::hint::black_box(code_ptr);
   let mut out = HighlightResultRaw::none();
   out.text.len = a;
   out.spans.len = b;
   out.spans.cap = c;
   out
}

#[test]
fn live_attach_sret_into_matches_by_value_abi() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _state = StateGuard::enter();
   let alloc = AllocGuard::install();

   let rust_lang = "rust";
   let ansi_lang = "ansi";
   let code = "let x = 42;";

   // SAFETY: Attaching temporary `sret` detour to a local `#[inline(never)]`
   // function with exact triple-OS `HighlightResultRaw` by-value C ABI.
   let _hook = crate::test_hooks::retry_busy(|| unsafe {
      phencord_hook::InlineHook::attach_sret_into(
         sample_by_value_dispatch as *const () as usize,
         detour_syntax_highlight_dispatch as *const () as usize,
         &ORIG_SYNTAX_HIGHLIGHT_DISPATCH,
      )
   })
   .expect("attach_sret_into");

   // Disabled -> passes all 5 args through to `sample_by_value_dispatch`.
   let plain = sample_by_value_dispatch(
      rust_lang.as_ptr(),
      rust_lang.len(),
      code.as_ptr(),
      code.len(),
      1,
   );
   assert_eq!(plain.text.cap, usize::MAX);
   assert_eq!(plain.text.len, rust_lang.len());
   assert_eq!(plain.spans.len, code.len());
   assert_eq!(plain.spans.cap, 1);

   // Enabled + "ansi" -> still forwards unchanged to original.
   set_policy_state(POLICY_SHIKI_CODEBLOCKS, 200, 0);
   let ansi_res = sample_by_value_dispatch(
      ansi_lang.as_ptr(),
      ansi_lang.len(),
      code.as_ptr(),
      code.len(),
      1,
   );
   assert_eq!(ansi_res.text.cap, usize::MAX);
   assert_eq!(ansi_res.text.len, ansi_lang.len());
   assert_eq!(ansi_res.spans.len, code.len());
   assert_eq!(ansi_res.spans.cap, 1);

   // Enabled + "rust" -> returns Shiki-highlighted `tag == 1` result via sret.
   let res = sample_by_value_dispatch(
      rust_lang.as_ptr(),
      rust_lang.len(),
      code.as_ptr(),
      code.len(),
      1,
   );
   assert_ne!(res.text.cap, usize::MAX);
   assert_eq!(res.text.len, code.len());
   assert!(res.spans.len > 0);
   // SAFETY: Buffers allocated by `AllocGuard` via
   // `detour_syntax_highlight_dispatch`.
   unsafe {
      assert_eq!(
         core::slice::from_raw_parts(res.text.ptr, res.text.len),
         code.as_bytes()
      );
      assert_valid_spans(
         code,
         core::slice::from_raw_parts(res.spans.ptr, res.spans.len),
      );
      dealloc_bytes(res.text.ptr, res.text.cap, 1);
      dealloc_bytes(
         res.spans.ptr.cast(),
         res.spans.cap * core::mem::size_of::<StyledSpanRaw>(),
         core::mem::align_of::<StyledSpanRaw>(),
      );
   }
   assert_eq!(alloc.stats(), (2, 2, 0, 0));
}

#[test]
fn install_shiki_hook_skips_without_allocator_and_syncs_from_plugin_bus() {
   struct AllocResetGuard;
   impl Drop for AllocResetGuard {
      fn drop(&mut self) {
         // SAFETY: Clears dummy test addresses on exit.
         unsafe { crate::plugin_bus::set_discord_allocator(0, 0) };
      }
   }

   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _state = StateGuard::enter();
   let _alloc_reset = AllocResetGuard;
   // SAFETY: Ensure both allocator registries start empty without installing
   // `AllocTestGuard`.
   unsafe { crate::plugin_bus::set_discord_allocator(0, 0) };
   assert!(!crate::ui_tap::has_allocator());

   let sigs = phencord_sigscan::Wave3HookSigs {
      syntax_highlight_dispatch_rva: Some(sample_by_value_dispatch as *const () as usize as u64),
      ..phencord_sigscan::Wave3HookSigs::default()
   };
   let mut summary = super::wave3_hooks::Wave3InstallSummary::default();
   let mut outcome = super::retry::SyncOutcome::default();
   // SAFETY: Early return on missing allocator never attaches `sigs` target.
   unsafe {
      super::shiki_hook::install_shiki_hook(&mut summary, true, 0, &sigs, &mut outcome);
   }
   assert_eq!(summary.installed, 0);
   assert_eq!(summary.failed, 0);
   assert_eq!(summary.skipped, 1);
   assert_eq!(ORIG_SYNTAX_HIGHLIGHT_DISPATCH.load(Ordering::Acquire), 0);

   // Populating via `plugin_bus::set_discord_allocator` must satisfy
   // `ui_tap::has_allocator()` without running `ui_tap::init`.
   // SAFETY: Non-zero dummy addresses are never called and are cleared by
   // `_alloc_reset` on drop.
   unsafe { crate::plugin_bus::set_discord_allocator(0x1000, 0x2000) };
   assert!(crate::ui_tap::has_allocator());
}
