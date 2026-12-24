//! The address of the image a menu was opened on.
//!
//! Discord's `Copy Image Link` row knows it: the closure of the row owns the
//! link as a `String`. Reading it there needs no knowledge of Discord's own
//! message and media structs.

/// Id of Discord's `Copy Link` row for the clicked image.
pub(super) const COPY_LINK_ROW: &str = "copy-native-link";

const RC_HEADER: usize = 16;
const MAX_CLOSURE: usize = 0x400;
const MAX_URL: usize = 2_048;
/// A hosted row wraps the closure of the app row it was made from.
const MAX_DEPTH: usize = 2;

/// Finds the first `https://` string a closure owns.
///
/// # Safety
/// `rc` and `vtable` must be the two halves of a live `Rc<dyn Fn>` whose
/// contents no other thread changes.
pub(super) unsafe fn owned_by_closure(rc: usize, vtable: usize) -> Option<String> {
   // SAFETY: the caller upholds the contract above.
   unsafe { search(rc, vtable, MAX_DEPTH) }
}

unsafe fn search(rc: usize, vtable: usize, depth: usize) -> Option<String> {
   let [_, size, align] = read_words::<3>(vtable)?;
   if size > MAX_CLOSURE || !matches!(align, 1 | 2 | 4 | 8 | 16) {
      return None;
   }
   let words = read_bytes(rc.checked_add(RC_HEADER)?, size)?
      .as_chunks::<8>()
      .0
      .iter()
      .map(|w| usize::from_ne_bytes(*w))
      .collect::<Vec<_>>();
   if let Some(url) = words.windows(3).find_map(|w| url_at(w[0], w[1], w[2])) {
      return Some(url);
   }
   let depth = depth.checked_sub(1)?;
   words
      .windows(2)
      .filter(|w| w[1].abs_diff(vtable) < 512 << 20 && w[1].is_multiple_of(8))
      // SAFETY: the contract of `owned_by_closure`; every address is checked
      // before it is read.
      .find_map(|w| unsafe { search(w[0], w[1], depth) })
}

/// The `String { cap, ptr, len }`, if it is one with a web address.
fn url_at(cap: usize, ptr: usize, len: usize) -> Option<String> {
   if len <= "https://".len() || len > MAX_URL || cap < len || cap > 1 << 20 {
      return None;
   }
   let text = String::from_utf8(read_bytes(ptr, len)?).ok()?;
   (text.starts_with("https://") && !text.contains(|c: char| c.is_control() || c == ' '))
      .then_some(text)
}

fn read_words<const N: usize>(at: usize) -> Option<[usize; N]> {
   let bytes = read_bytes(at, N * 8)?;
   let words = bytes.as_chunks::<8>().0;
   Some(std::array::from_fn(|i| usize::from_ne_bytes(words[i])))
}

/// Copies memory of this process, or returns `None` where there is none.
#[cfg(windows)]
fn read_bytes(at: usize, len: usize) -> Option<Vec<u8>> {
   #[link(name = "kernel32")]
   unsafe extern "system" {
      fn GetCurrentProcess() -> *mut std::ffi::c_void;
      fn ReadProcessMemory(
         process: *mut std::ffi::c_void,
         from: *const std::ffi::c_void,
         to: *mut std::ffi::c_void,
         len: usize,
         read: *mut usize,
      ) -> i32;
   }
   if at <= 0x10000 {
      return None;
   }
   let mut out = vec![0u8; len];
   let mut read = 0usize;
   // SAFETY: `out` has room for `len` bytes, and the call fails for an address
   // that cannot be read instead of raising an access violation.
   let ok = unsafe {
      ReadProcessMemory(
         GetCurrentProcess(),
         std::ptr::without_provenance(at),
         out.as_mut_ptr().cast(),
         len,
         &raw mut read,
      )
   };
   (ok != 0 && read == len).then_some(out)
}

#[cfg(not(windows))]
fn read_bytes(_at: usize, _len: usize) -> Option<Vec<u8>> {
   None
}
