//! Reversible in-memory patch for the `leyline`/`mana-html` `gpui_backend.rs`
//! screen-reader check so Discord keeps labeled (`automation_id` /
//! accessibility label) wrapper boxes while UI plugins or theme element rules
//! are active.
//!
//! Callers in [`super`] hold `ATTACH_LOCK` and defer to Discord's UI thread on
//! Windows before calling [`sync`].

use std::sync::{
   Mutex,
   PoisonError,
};

use phencord_hook::HookError;
use phencord_sigscan::CodePatch;

struct Site {
   base_live:    usize,
   patch:        CodePatch,
   applied:      bool,
   disabled:     bool,
   logged_error: bool,
}

static SITE: Mutex<Option<Site>> = Mutex::new(None);

/// Registers the scanner-verified patch site for this Discord image. Patches
/// nothing until [`sync`] is called with `want = true`.
pub(super) fn init(base_live: usize, patch: Option<CodePatch>) {
   let mut slot = SITE.lock().unwrap_or_else(PoisonError::into_inner);
   let Some(patch) = patch else {
      *slot = None;
      log::info!("ui_tap: keep_boxes patch not found in this Discord build");
      return;
   };
   if base_live == 0
      || patch.orig_bytes.is_empty()
      || patch.orig_bytes.len() != patch.patch_bytes.len()
      || patch.orig_bytes == patch.patch_bytes
   {
      *slot = None;
      log::warn!("ui_tap: ignoring invalid keep_boxes patch metadata");
      return;
   }
   *slot = Some(Site {
      base_live,
      patch,
      applied: false,
      disabled: false,
      logged_error: false,
   });
}

/// Whether the live binary needs to be written to match `want`.
pub(super) fn needs_sync(want: bool) -> bool {
   SITE
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .as_ref()
      .is_some_and(|site| !site.disabled && site.applied != want)
}

/// Applies (`want = true`) or restores (`want = false`) the keep-boxes patch.
/// Returns `true` iff the patch state changed, so the caller can request a full
/// window re-layout.
pub(super) fn sync(want: bool) -> bool {
   let mut guard = SITE.lock().unwrap_or_else(PoisonError::into_inner);
   let Some(site) = guard.as_mut() else {
      return false;
   };
   if site.disabled || site.applied == want {
      return false;
   }
   let (expected, next) = if want {
      (&site.patch.orig_bytes, &site.patch.patch_bytes)
   } else {
      (&site.patch.patch_bytes, &site.patch.orig_bytes)
   };
   let rva = site.patch.rva;
   let addr = site.base_live.wrapping_add(rva as usize);
   // SAFETY: `addr` is the scanner-validated instruction address inside the
   // live Discord image (or a test buffer under `#[cfg(test)]`), readable for
   // `expected.len()` bytes.
   let live = unsafe { std::slice::from_raw_parts(addr as *const u8, expected.len()) };
   if live != expected.as_slice() {
      site.disabled = true;
      log_error_once(site, || {
         log::warn!(
            "ui_tap: keep_boxes bytes mismatch at rva={rva:#x} (want={want}), leaving code untouched",
         );
      });
      return false;
   }
   // SAFETY: Live bytes matched `expected`, `ATTACH_LOCK` serializes all
   // callers, Windows callers defer to Discord's UI thread before entering
   // `sync`, and `patch_bytes` handles page protection and icache flushing.
   match unsafe { write_code(addr, next) } {
      Ok(()) => {
         site.applied = want;
         site.logged_error = false;
         log::info!(
            "ui_tap: {} keep_boxes at rva={rva:#x}",
            if want { "applied" } else { "restored" },
         );
         true
      },
      Err(err @ HookError::Busy { .. }) => {
         log_error_once(site, || {
            log::warn!("ui_tap: keep_boxes busy at rva={rva:#x} (want={want}): {err}",);
         });
         false
      },
      Err(err) => {
         site.disabled = true;
         log_error_once(site, || {
            log::warn!("ui_tap: keep_boxes write failed at rva={rva:#x} (want={want}): {err}",);
         });
         false
      },
   }
}

fn log_error_once(site: &mut Site, emit: impl FnOnce()) {
   if !site.logged_error {
      site.logged_error = true;
      #[cfg(test)]
      test_hooks::count_error_log();
      emit();
   }
}

/// # Safety
/// Caller must uphold `phencord_hook::patch_bytes`'s contract for `addr` and
/// `next`.
unsafe fn write_code(addr: usize, next: &[u8]) -> Result<(), HookError> {
   #[cfg(test)]
   if let Some(res) = test_hooks::fake_write(addr, next) {
      return res;
   }
   // SAFETY: Forwarded contract.
   unsafe { phencord_hook::patch_bytes(addr, next).map(|_| ()) }
}

#[cfg(test)]
pub(super) mod test_hooks {
   use std::cell::{
      Cell,
      RefCell,
   };

   use super::*;

   type WriterFn = Box<dyn FnMut(usize, &[u8]) -> Result<(), HookError>>;

   thread_local! {
      static WRITER: RefCell<Option<WriterFn>> = const { RefCell::new(None) };
      static WRITES: Cell<u32> = const { Cell::new(0) };
      static ERROR_LOGS: Cell<u32> = const { Cell::new(0) };
   }

   pub(super) fn count_error_log() {
      ERROR_LOGS.set(ERROR_LOGS.get() + 1);
   }

   pub(super) fn fake_write(addr: usize, next: &[u8]) -> Option<Result<(), HookError>> {
      WRITER.with_borrow_mut(|slot| {
         let writer = slot.as_mut()?;
         WRITES.set(WRITES.get() + 1);
         Some(writer(addr, next))
      })
   }

   /// Clears `SITE` and test counters before each `ui_tap` test.
   pub(crate) fn reset() {
      *SITE.lock().unwrap_or_else(PoisonError::into_inner) = None;
      WRITER.set(None);
      WRITES.set(0);
      ERROR_LOGS.set(0);
   }

   /// Registers `buf` as the live instruction bytes with a writer that copies
   /// directly into `buf` and counts every write.
   pub(crate) fn install_buffer(buf: &mut [u8], orig: &[u8], patched: &[u8]) {
      let base = buf.as_mut_ptr() as usize;
      let len = buf.len();
      init(
         base,
         Some(CodePatch {
            rva:         0,
            orig_bytes:  orig.to_vec(),
            patch_bytes: patched.to_vec(),
         }),
      );
      WRITES.set(0);
      ERROR_LOGS.set(0);
      WRITER.set(Some(Box::new(move |addr, next| {
         assert_eq!(addr, base, "unexpected patch address");
         assert!(next.len() <= len, "patch larger than buffer");
         // SAFETY: `base..base + len` is the caller's live mutable slice for
         // the duration of the test; `reset()` clears `SITE` before `buf`
         // drops.
         unsafe {
            std::ptr::copy_nonoverlapping(next.as_ptr(), addr as *mut u8, next.len());
         }
         Ok(())
      })));
   }

   /// Replaces the test writer with one that returns `err` on every call.
   pub(crate) fn fail_writes(mut make_err: impl FnMut(usize) -> HookError + 'static) {
      WRITER.set(Some(Box::new(move |addr, _next| Err(make_err(addr)))));
   }

   pub(crate) fn writes() -> u32 {
      WRITES.get()
   }

   pub(crate) fn error_logs() -> u32 {
      ERROR_LOGS.get()
   }

   pub(crate) fn is_applied() -> bool {
      SITE
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .as_ref()
         .is_some_and(|s| s.applied)
   }
}
