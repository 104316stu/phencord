//! Detour for what adds a script to a web view that is about to be built
//! (`FixSpotifyEmbeds`, `BetterYouTubeEmbeds`).
//!
//! `with_document_script(sret, builder, text: &'static str) -> sret` moves the
//! builder with one more script in it. Activities and other pages use it, too.
//! Only Discord's own script for the embed player is replaced by a longer one;
//! everything else passes through unchanged.

use std::{
   ffi::c_void,
   panic,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use super::{
   install_plugin_hooks::attach_once,
   retry::SyncOutcome,
};

static ORIG_DOCUMENT_SCRIPT: AtomicUsize = AtomicUsize::new(0);

type DocumentScriptFn =
   unsafe extern "C" fn(*mut c_void, *mut c_void, *const u8, usize) -> *mut c_void;

/// Attaches the detour and returns whether it is there.
///
/// # Safety
/// `rva` must be the validated entry of `with_document_script` in the image at
/// `base_live`.
pub(super) unsafe fn attach(base_live: usize, rva: Option<u64>, outcome: &mut SyncOutcome) -> bool {
   // SAFETY: Upheld by the caller. The Windows ABI passes the return slot as
   // the first argument, which the detour forwards like the others.
   unsafe {
      attach_once(
         base_live,
         rva,
         detour_document_script as *const () as usize,
         &ORIG_DOCUMENT_SCRIPT,
         false,
         outcome,
      )
   }
}

unsafe extern "C" fn detour_document_script(
   sret: *mut c_void,
   builder: *mut c_void,
   text: *const u8,
   len: usize,
) -> *mut c_void {
   // SAFETY: The trampoline is published before the target is patched, and its
   // type is that of the located function.
   let orig: DocumentScriptFn =
      unsafe { std::mem::transmute(ORIG_DOCUMENT_SCRIPT.load(Ordering::Acquire)) };
   let longer = if text.is_null() {
      None
   } else {
      panic::catch_unwind(|| {
         // SAFETY: Discord passes a `&'static str`.
         crate::plugins::embeds::extended(unsafe { std::slice::from_raw_parts(text, len) })
      })
      .ok()
      .flatten()
   };
   let (text, len) = longer.map_or((text, len), |t| {
      log::info!("embeds: extended the script of an embed player");
      (t.as_ptr(), t.len())
   });
   // SAFETY: Discord's own arguments, or a text that is never freed.
   unsafe { orig(sret, builder, text, len) }
}

#[cfg(test)]
mod tests {
   use std::sync::{
      Mutex,
      PoisonError,
   };

   use super::*;
   use crate::plugins::{
      api::THEME_TEST_LOCK,
      embeds::block_ads_for_tests,
   };

   type Seen = (usize, usize, Vec<u8>);
   static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

   unsafe extern "C" fn discord(
      sret: *mut c_void,
      builder: *mut c_void,
      text: *const u8,
      len: usize,
   ) -> *mut c_void {
      // SAFETY: The test passes static texts only.
      let text = unsafe { std::slice::from_raw_parts(text, len) }.to_vec();
      SEEN
         .lock()
         .unwrap()
         .push((sret as usize, builder as usize, text));
      sret
   }

   #[test]
   fn embed_script_detour_changes_only_the_text_of_the_player() {
      const PLAYER: &[u8] = b"post({discordEmbedDiag: 'play() rejected: '});";
      const OTHER: &[u8] = b"window.other = 1;";
      let _lock = THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      ORIG_DOCUMENT_SCRIPT.store(discord as *const () as usize, Ordering::Release);
      let add = |text: &'static [u8]| {
         // SAFETY: The stand-in never follows the first two pointers.
         let out = unsafe {
            detour_document_script(
               0x10 as *mut c_void,
               0x20 as *mut c_void,
               text.as_ptr(),
               text.len(),
            )
         };
         assert_eq!(out as usize, 0x10);
         let (sret, builder, text) = SEEN.lock().unwrap().pop().unwrap();
         assert_eq!((sret, builder), (0x10, 0x20));
         text
      };
      assert_eq!(add(PLAYER), PLAYER, "no plugin is on");

      block_ads_for_tests(true);
      let longer = add(PLAYER);
      assert!(longer.starts_with(PLAYER) && longer.len() > PLAYER.len());
      assert_eq!(add(OTHER), OTHER);
      block_ads_for_tests(false);
      ORIG_DOCUMENT_SCRIPT.store(0, Ordering::Release);
   }
}
