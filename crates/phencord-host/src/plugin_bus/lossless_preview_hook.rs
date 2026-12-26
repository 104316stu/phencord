//! `sret` detour on the function that turns the address of a lossless preview
//! into the one of a compressed preview (`fixImagesQuality`). Discord asks it
//! for every picture right before the request. The answer "no other address"
//! keeps the lossless one, at the size the picture has on screen.

use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};

use phencord_sigscan::Wave3HookSigs;

use super::{
   retry::SyncOutcome,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
   wave3_policy::{
      POLICY_LOSSLESS_PREVIEWS,
      is_policy_enabled,
   },
};

const LOSSLESS: &[u8] = b"quality=lossless";
const MAX_URL_LEN: usize = 8192;
/// First word of an `Option<String>` that is `None`.
const NONE: usize = usize::MAX;

static ORIG_LOSSY_PREVIEW: AtomicUsize = AtomicUsize::new(0);

type LossyPreviewFn = unsafe extern "C" fn(*mut [usize; 3], *const u8, usize) -> *mut [usize; 3];

/// Attaches the detour while `fixImagesQuality` is on.
///
/// # Safety
/// `sigs.lossy_preview_rva`, when present, must be the validated function in
/// the image loaded at `base_live`.
pub(super) unsafe fn install_lossless_preview_hook(
   summary: &mut Wave3InstallSummary,
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
   only_active: bool,
) {
   // SAFETY: Upheld by the caller, the detour takes the same arguments.
   unsafe {
      attach_if_needed(
         summary,
         !only_active || is_policy_enabled(POLICY_LOSSLESS_PREVIEWS),
         base_live,
         sigs.lossy_preview_rva,
         detour_lossy_preview as *const () as usize,
         &ORIG_LOSSY_PREVIEW,
         true,
         outcome,
      );
   }
}

fn asks_for_lossless(url: &[u8]) -> bool {
   url.windows(LOSSLESS.len()).any(|part| part == LOSSLESS)
}

unsafe extern "C" fn detour_lossy_preview(
   out: *mut [usize; 3],
   url: *const u8,
   len: usize,
) -> *mut [usize; 3] {
   let tramp = ORIG_LOSSY_PREVIEW.load(Ordering::Acquire);
   if tramp == 0 {
      return out;
   }
   if !out.is_null()
      && !url.is_null()
      && len <= MAX_URL_LEN
      && is_policy_enabled(POLICY_LOSSLESS_PREVIEWS)
      // SAFETY: Discord hands over a live address of this length.
      && asks_for_lossless(unsafe { std::slice::from_raw_parts(url, len) })
   {
      // SAFETY: `out` is the caller's place for an `Option<String>`.
      unsafe { out.cast::<usize>().write(NONE) };
      return out;
   }
   // SAFETY: Published by `attach_sret_into` for this function.
   let orig: LossyPreviewFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(out, url, len) }
}

#[cfg(test)]
mod tests {
   use std::sync::PoisonError;

   use super::{
      super::wave3_policy::{
         reset_policy_state,
         set_policy_state,
      },
      *,
   };

   unsafe extern "C" fn compress(
      out: *mut [usize; 3],
      _url: *const u8,
      len: usize,
   ) -> *mut [usize; 3] {
      // SAFETY: The test passes a place of its own.
      unsafe { out.write([len, 1, len]) };
      out
   }

   struct Reset;

   impl Drop for Reset {
      fn drop(&mut self) {
         ORIG_LOSSY_PREVIEW.store(0, Ordering::Release);
         reset_policy_state();
      }
   }

   #[test]
   fn a_lossless_preview_stays_lossless_only_while_the_plugin_is_on() {
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let _reset = Reset;
      reset_policy_state();
      ORIG_LOSSY_PREVIEW.store(compress as *const () as usize, Ordering::Release);
      let is_compressed = |query: &str| {
         let url = format!("https://media.discordapp.net/attachments/1/2/a.png?{query}");
         let mut out = [7usize; 3];
         // SAFETY: Both the place and the address live for the call.
         let ret = unsafe { detour_lossy_preview(&raw mut out, url.as_ptr(), url.len()) };
         assert_eq!(ret, &raw mut out);
         match out[0] {
            NONE => false,
            cap => {
               assert_eq!(cap, url.len());
               true
            },
         }
      };
      let lossless = "format=webp&quality=lossless&width=364&height=350";

      assert!(is_compressed(lossless), "the plugin is off");
      set_policy_state(POLICY_LOSSLESS_PREVIEWS, 200, 0);
      assert!(!is_compressed(lossless));
      assert!(is_compressed("format=webp&width=364&height=350"));
      reset_policy_state();
      assert!(is_compressed(lossless));
   }
}
