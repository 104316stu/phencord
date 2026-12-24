//! Text-model builder detour and ancestor dispatch (split from `hook.rs` to
//! stay within the 500-code-line limit).

use std::{
   ffi::c_void,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::atomic::{
      AtomicBool,
      Ordering,
   },
};

use super::{
   ACTIVE,
   ORIG_TEXT_MODEL,
   STACK,
   SYMS,
   TextModelFn,
   frames,
   table,
   wasm_tap,
   wasm_tap_text,
};
use crate::ui_tap::{
   raw::IdPath,
   text::{
      self,
      BuilderArgs,
      TextContext,
      find_runs,
   },
};

pub(in crate::ui_tap) unsafe extern "C-unwind" fn text_model_detour(
   model: *mut u8,
   layout: *const c_void,
   text: *mut u8,
   runs: *mut c_void,
   window: *mut c_void,
) -> usize {
   // SAFETY: `ORIG_TEXT_MODEL` holds the trampoline, published before the hook
   // went live.
   let orig: TextModelFn = unsafe { std::mem::transmute(ORIG_TEXT_MODEL.load(Ordering::Acquire)) };
   let can_read =
      ACTIVE.load(Ordering::Relaxed) && !model.is_null() && !text.is_null() && !runs.is_null();
   let for_scopes = can_read && is_wanted();
   let for_edits = can_read && crate::gpui::old_edits::is_any();
   let wanted = for_scopes || for_edits;
   // SAFETY: the arguments of the call below.
   let args = wanted.then(|| unsafe { BuilderArgs::read(text, runs.cast()) });
   // SAFETY: unchanged call of the original.
   let ret = unsafe { orig(model, layout, text, runs, window) };
   if let Some(args) = args {
      // SAFETY: the original just built `model`; nothing else uses it before
      // this returns.
      let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
         match find_runs(model, &args) {
            Some(found) => {
               if for_edits {
                  color_old_edits(found, window);
               }
               if for_scopes {
                  after_text(found);
               }
            },
            None if for_scopes => warn_unknown_model(),
            None => {},
         }
      }));
   }
   ret
}

/// Whether [`after_text`] has something to do for the text being laid out. Most
/// texts concern nobody.
fn is_wanted() -> bool {
   if crate::gpui::old_edits::is_any() {
      return true;
   }
   let by_frame = STACK.with_borrow(|s| {
      s.last().is_some_and(|f| {
         f.meta.scopes != 0 || f.meta.wasm_scopes != 0 || f.meta.theme_text_color.is_some()
      })
   });
   by_frame
      || (crate::wasm_v2_io::has_ui_text_scopes()
         && wasm_tap::wasm_table().is_some_and(|t| t.scopes_overflow))
}

/// Colours the old versions of a message, if the text has any.
///
/// # Safety
/// As for [`after_text`], for the live `window`.
unsafe fn color_old_edits(model: *mut u8, window: *mut c_void) {
   let id_stack_off = SYMS.get().and_then(|syms| syms.window_id_stack_off);
   // SAFETY: `model` is the text model the original just built.
   unsafe {
      text::dim_old_edits(model);
      text::note_edited(model, window, id_stack_off);
   }
}

fn warn_unknown_model() {
   static WARNED: AtomicBool = AtomicBool::new(false);
   if !WARNED.swap(true, Ordering::Relaxed) {
      log::warn!("ui_tap: this Discord builds texts in an unknown way, plugins cannot change them");
   }
}

/// Enclosing `Div`s for a text being laid out, its id path, and the layout
/// context captured from the top frame (advancing its direct text count once
/// per text).
pub(super) fn text_ancestors() -> (Vec<*mut u8>, Option<IdPath>, TextContext) {
   STACK.with_borrow_mut(|s| {
      let ctx = frames::next_text_context(s);
      (
         s.iter().rev().map(|f| f.inter).collect(),
         s.iter().rev().find_map(|f| f.path),
         ctx,
      )
   })
}

/// # Safety
/// `model` must come from [`find_runs`] on the text model the original just
/// built.
pub(super) unsafe fn after_text(model: *mut u8) {
   let (mask, theme_color, wasm_mask) = STACK.with_borrow(|s| {
      s.last().map_or((0, None, 0), |f| {
         (f.meta.scopes, f.meta.theme_text_color, f.meta.wasm_scopes)
      })
   });
   if let Some(color) = theme_color.filter(|_| {
      !super::super::element_rules_poisoned() && !crate::theme_paint::paint_glyph_handled()
   }) {
      // SAFETY: `model` is the text model the original just built.
      unsafe { super::super::text::apply_text_color(model, color.to_hsla_f32()) };
   }
   let wasm_table_opt = if wasm_mask != 0 || crate::wasm_v2_io::has_ui_text_scopes() {
      wasm_tap::wasm_table()
   } else {
      None
   };
   let wasm_overflow = wasm_table_opt.as_ref().is_some_and(|t| t.scopes_overflow);
   if mask == 0 && wasm_mask == 0 && !wasm_overflow {
      return;
   }
   let Some(syms) = SYMS.get() else {
      return;
   };
   let (ancestors, path, text_ctx) = text_ancestors();
   // SAFETY: `model` and `ancestors` remain live until this detour returns.
   unsafe {
      wasm_tap_text::dispatch_after_text(
         model,
         syms,
         &ancestors,
         path,
         text_ctx,
         mask,
         (mask != 0).then(table).flatten(),
         wasm_mask,
         wasm_table_opt,
      );
   }
}
