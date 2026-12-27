//! Where Discord tells of a stream and draws its pictures.

use std::{
   ffi::c_void,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

use super::{
   is_wanted,
   recorder::Shown,
   streams,
};
use crate::plugin_bus::{
   retry::SyncOutcome,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
};

/// A picture of Discord's as it lies in memory on `2.0.102170`.
const IN_POOL_OFF: usize = 0x00;
const SORT_OFF: usize = 0x18;
const HANDLE_OFF: usize = 0x20;
const SHARED_OFF: usize = 0x28;
const SHARED_HANDLE_OFF: usize = 0x10;
const SLICE_OFF: usize = 0x98;

/// The handle lies in the picture itself. In the sorts below it is behind a
/// counted reference.
const SORT_OWN: u64 = 2;

const MAX_ID_LEN: usize = 64;

static ORIG_ANNOUNCED: AtomicUsize = AtomicUsize::new(0);
static ORIG_PICTURE: AtomicUsize = AtomicUsize::new(0);

type AnnouncedFn =
   unsafe extern "C-unwind" fn(usize, usize, u64, *const [usize; 3], u8, *mut c_void) -> usize;
type PictureFn = unsafe extern "C-unwind" fn(
   *mut c_void,
   *const u8,
   usize,
   *const u8,
   *const c_void,
   *const [u32; 2],
   *mut c_void,
) -> *mut c_void;

/// Attaches the detours once the plugin is on.
///
/// # Safety
/// `sigs` must be the scan of the Discord loaded at `base_live`.
pub(in crate::plugin_bus) unsafe fn sync(
   base_live: usize,
   sigs: &Wave3HookSigs,
   attach_all: bool,
   outcome: &mut SyncOutcome,
   summary: &mut Wave3InstallSummary,
) {
   if !sigs.has_stream_clips() || !attach_all && !is_wanted() {
      return;
   }
   for (rva, detour, slot) in [
      (
         sigs.stream_announced_rva,
         detour_announced as *const () as usize,
         &ORIG_ANNOUNCED,
      ),
      (
         sigs.stream_picture_rva,
         detour_picture as *const () as usize,
         &ORIG_PICTURE,
      ),
   ] {
      // SAFETY: The detours have the arguments of their functions.
      unsafe {
         attach_if_needed(summary, true, base_live, rva, detour, slot, false, outcome);
      }
   }
}

/// # Safety
/// `at` and `len` must be a text of Discord's.
unsafe fn text<'a>(at: *const u8, len: usize) -> Option<&'a str> {
   if at.is_null() || len == 0 || len > MAX_ID_LEN {
      return None;
   }
   // SAFETY: See above.
   std::str::from_utf8(unsafe { std::slice::from_raw_parts(at, len) }).ok()
}

/// `(key, key, user_id, &String, is_screen, &app)`
unsafe extern "C-unwind" fn detour_announced(
   key: usize,
   more: usize,
   user: u64,
   id: *const [usize; 3],
   screen: u8,
   app: *mut c_void,
) -> usize {
   if screen != 0 && !id.is_null() {
      // SAFETY: Discord lends the id for this call.
      if let Some(id) = unsafe {
         let [_, at, len] = *id;
         text(at as *const u8, len)
      } {
         streams::announced(id, user);
      }
   }
   // SAFETY: Published by `attach_into` for `stream_announced`, which gets its
   // arguments unchanged.
   unsafe {
      let orig: AnnouncedFn = std::mem::transmute(ORIG_ANNOUNCED.load(Ordering::Acquire));
      orig(key, more, user, id, screen, app)
   }
}

/// # Safety
/// `picture` and `size` must be what Discord is about to draw.
unsafe fn shown(picture: *const u8, size: *const [u32; 2]) -> Option<Shown> {
   if picture.is_null() || size.is_null() {
      return None;
   }
   // SAFETY: All of it lies within the picture, see above.
   unsafe {
      let word = |off: usize| picture.add(off).cast::<usize>().read_unaligned();
      let number = |off: usize| picture.add(off).cast::<u32>().read_unaligned();
      if number(IN_POOL_OFF) != 1 {
         return None;
      }
      let handle = match word(SORT_OFF) as u64 {
         SORT_OWN => word(HANDLE_OFF),
         0 | 1 => {
            let shared = word(SHARED_OFF);
            if shared < 0x10000 {
               return None;
            }
            *((shared + SHARED_HANDLE_OFF) as *const usize)
         },
         _ => return None,
      };
      let [width, height] = *size;
      let is_picture = (16..=8192).contains(&width) && (16..=8192).contains(&height);
      (handle != 0 && is_picture).then_some(Shown {
         handle,
         slice: number(SLICE_OFF),
         size: (width, height),
      })
   }
}

/// `(sret; &str, &picture, &colours, &(width, height), &app)`
unsafe extern "C-unwind" fn detour_picture(
   out: *mut c_void,
   id: *const u8,
   id_len: usize,
   picture: *const u8,
   colours: *const c_void,
   size: *const [u32; 2],
   app: *mut c_void,
) -> *mut c_void {
   if is_wanted() {
      // SAFETY: Discord lends all of it for this call.
      if let Some(id) = unsafe { text(id, id_len) } {
         // SAFETY: As above.
         streams::picture(id, || unsafe { shown(picture, size) });
      }
   }
   // SAFETY: Published by `attach_into` for `stream_picture`, which gets its
   // arguments unchanged.
   unsafe {
      let orig: PictureFn = std::mem::transmute(ORIG_PICTURE.load(Ordering::Acquire));
      orig(out, id, id_len, picture, colours, size, app)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn read(sort: usize, handle: usize, shared: usize) -> Option<(usize, u32, (u32, u32))> {
      let mut picture = [0u8; 0xA0];
      let mut put = |off: usize, value: usize| {
         picture[off..off + 8].copy_from_slice(&value.to_le_bytes());
      };
      put(IN_POOL_OFF, 1);
      put(SORT_OFF, sort);
      put(HANDLE_OFF, handle);
      put(SHARED_OFF, shared);
      picture[SLICE_OFF] = 3;
      // SAFETY: Large enough for every offset.
      unsafe { shown(picture.as_ptr(), &[1280, 720]) }
         .map(|shown| (shown.handle, shown.slice, shown.size))
   }

   #[test]
   fn reads_both_sorts_of_pictures() {
      let shared = [1usize, 1, 0x44];
      let at = shared.as_ptr() as usize;
      assert_eq!(read(2, 0x33, 0), Some((0x33, 3, (1280, 720))));
      assert_eq!(read(0, 0, at), Some((0x44, 3, (1280, 720))));
      assert_eq!(read(1, 9, at), Some((0x44, 3, (1280, 720))));
   }

   #[test]
   fn leaves_unknown_pictures_alone() {
      assert_eq!(read(3, 0x33, 0), None);
      assert_eq!(read(usize::MAX, 0x33, 0), None);
      assert_eq!(read(2, 0, 0), None);
      assert_eq!(read(0, 0, 0), None);
   }
}
