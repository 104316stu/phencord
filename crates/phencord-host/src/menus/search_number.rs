//! Tells one message search from another by what is searched for: the text and
//! every filter with its values. Nothing of that is kept, only a hash.

use std::{
   hash::{
      DefaultHasher,
      Hash,
      Hasher,
   },
   ops::Range,
};

use super::extras::SEARCH_MENTION_EVERYONE_OFF;

// `SearchQuery` as Discord `2.0.102043` writes it into the address of a
// request, the same on Windows x64 and macOS arm64.
/// `min_id` and `max_id`, the filters for dates.
const DATES: [usize; 2] = [0x00, 0x10];
/// `author_id`, `mentions`, `replied_to_user_id`, `mentions_role_id` and
/// `channel_id`.
const ID_LISTS: [usize; 5] = [0x20, 0x38, 0x50, 0x68, 0xB0];
/// `has`, `author_type`, `link_hostname`, `attachment_extension` and
/// `attachment_filename`.
const TEXT_LISTS: [usize; 5] = [0x80, 0x98, 0xE0, 0xF8, 0x110];
/// `pinned`, one byte for each value.
const PINNED: usize = 0xC8;
/// `content`, an `Option<String>`.
const TEXT: usize = 0x128;
/// Longer than the longest text Discord lets anybody search for, which the
/// filters are typed into as well.
const MAX_LEN: usize = 4_096;
/// More than a list of [`MAX_LEN`] ever has room for. Where a later Discord
/// keeps something else, an address read as this number is larger.
const MAX_CAP: usize = 0x10_0000;
/// Where a list can lie. An empty one has a small number here, and an id is far
/// above all addresses.
const ADDRESSES: Range<usize> = 0x1_0000..1 << 48;

/// `Vec<T>` or `String` as Discord lays it out.
#[repr(C)]
#[derive(Clone, Copy)]
struct RawVec<T> {
   cap: usize,
   ptr: *const T,
   len: usize,
}

impl<T> RawVec<T> {
   /// What it holds. Empty for the `None` of an `Option`, whose capacity is one
   /// that no list has, and for anything that cannot be a list.
   ///
   /// # Safety
   /// If this is a list, it must be alive for `'a`.
   unsafe fn items<'a>(self) -> &'a [T] {
      let Self { cap, ptr, len } = self;
      let is_list = cap <= MAX_CAP && len <= cap && len <= MAX_LEN;
      if !is_list || len == 0 || !ADDRESSES.contains(&ptr.addr()) || !ptr.is_aligned() {
         return &[];
      }
      // SAFETY: a live list has `len` values at `ptr`.
      unsafe { std::slice::from_raw_parts(ptr, len) }
   }
}

/// A number for what is searched for. It stays the same for every page and
/// order of the results.
///
/// # Safety
/// `query` must point to a live `SearchQuery`.
pub(super) unsafe fn search_number(query: *const u8) -> u64 {
   let mut hasher = DefaultHasher::new();
   // SAFETY: the caller guarantees the fields and lists named above.
   unsafe {
      for off in DATES {
         // `Option<u64>`, the value of a `None` means nothing.
         let is_some = query.add(off).read() & 1 == 1;
         let id = is_some.then(|| query.add(off + 8).cast::<u64>().read_unaligned());
         id.hash(&mut hasher);
      }
      for off in ID_LISTS {
         read_vec::<u64>(query, off).items().hash(&mut hasher);
      }
      for off in TEXT_LISTS {
         let texts = read_vec::<RawVec<u8>>(query, off).items();
         texts.len().hash(&mut hasher);
         for text in texts {
            text.items().hash(&mut hasher);
         }
      }
      read_vec::<u8>(query, PINNED).items().hash(&mut hasher);
      query
         .add(SEARCH_MENTION_EVERYONE_OFF)
         .read()
         .hash(&mut hasher);
      read_vec::<u8>(query, TEXT).items().hash(&mut hasher);
   }
   hasher.finish() | 1
}

/// # Safety
/// `query + off` must be readable for the three words of a list.
unsafe fn read_vec<T>(query: *const u8, off: usize) -> RawVec<T> {
   // SAFETY: upheld by the caller.
   unsafe { query.add(off).cast::<RawVec<T>>().read_unaligned() }
}
