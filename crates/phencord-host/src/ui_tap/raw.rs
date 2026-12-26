//! Reading and changing Discord's live elements.
//!
//! Layouts verified on Discord Phoenix 2.0.101081 for Windows x64 and macOS
//! arm64, where they are identical. Offsets that move between builds come from
//! sigscan (`UiTapSigs`, `StyleOffsets`), the fixed ones below are part of what
//! `locate_ui_tap` checks before it reports a match.

use crate::gpui::RawAnyElement;

/// `Div::children`, a `SmallVec<[AnyElement; 2]>`. The word after the two
/// inline elements is the capacity, which holds the length while the elements
/// are inline; on the heap the first two words are `(ptr, len)`.
const CHILDREN_OFF: usize = 0x40;
const SMALLVEC_CAP_OFF: usize = 0x40;
const SMALLVEC_INLINE: usize = 2;
/// `AnyElement`: the frame arena's `Rc<Cell<bool>>` validity flag, the element
/// (`data`, `vtable`) and a word that is zero for every element seen so far.
const ANY_ELEMENT_SIZE: usize = 0x20;
const ANY_ELEMENT_EXTRA_OFF: usize = 0x18;

/// `ElementId` variants Phencord reads, and the `None` niche of
/// `Option<ElementId>` and `Option<SharedString>`.
const ID_VIEW: u8 = 0;
const ID_INTEGER: u8 = 1;
const ID_NAME: u8 = 2;
const ID_NAMED_INTEGER: u8 = 5;
const ID_NAMED_CHILD: u8 = 8;
const NONE_TAG: u8 = 0xFF;

/// `gpui::Display::None` in `StyleRefinement::display` (`Option<Display>`).
const DISPLAY_NONE: u8 = 3;
/// `Option<Fill>` discriminant at `StyleRefinement::background + 4`: `0 =
/// Some(Fill::Solid)`.
const FILL_SOLID_TAG: u32 = 0;
/// Tag of an unset `Option<Fill>`.
const FILL_NONE_TAG: u32 = 2;
/// Size of `Option<Fill>`.
const FILL_SIZE: usize = 0x48;

/// Size of an `ElementId`, and the `ArcInner` counts before the ids of a
/// `GlobalElementId` (`Arc<[ElementId]>`).
const ELEMENT_ID_SIZE: usize = 0x28;
const ARC_HEADER: usize = 16;
/// `Window::element_id_stack` inline `SmallVec<[ElementId; 32]>` capacity and
/// cap-field offset.
const ID_STACK_INLINE: usize = 32;
const ID_STACK_CAP_OFF: usize = ID_STACK_INLINE * ELEMENT_ID_SIZE;
/// Deepest id path Phencord reads; Discord's are about 30 ids deep.
const MAX_PATH: usize = 1024;

/// Reads a `SharedString` (inline, static or `Arc<str>`); `None` for the `0xff`
/// niche.
///
/// # Safety
/// `p` must point at a live `SharedString` or `Option<SharedString>` that
/// outlives `'a`.
pub(super) unsafe fn shared_str<'a>(p: *const u8) -> Option<&'a str> {
   // SAFETY: per the contract `p` is a `SharedString`: tag at 0, then inline
   // bytes or `(ptr, len)` at 8 and 16 (for `Arc<str>` the text starts 16 bytes
   // into the `ArcInner`).
   unsafe {
      let tag = *p;
      let (text, len) = match tag {
         0..=0x17 => (p.add(1), tag as usize),
         0x18 => {
            (
               p.add(8).cast::<*const u8>().read_unaligned(),
               p.add(16).cast::<usize>().read_unaligned(),
            )
         },
         0x19 => {
            let inner = p.add(8).cast::<*const u8>().read_unaligned();
            if inner.is_null() {
               return None;
            }
            (inner.add(16), p.add(16).cast::<usize>().read_unaligned())
         },
         _ => return None,
      };
      if len == 0 {
         return Some("");
      }
      if text.is_null() || len > 1 << 20 {
         return None;
      }
      std::str::from_utf8(std::slice::from_raw_parts(text, len)).ok()
   }
}

/// An element id as plugins see it: `msg#123` is `name` `msg` with `number`
/// 123.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ElementId<'a> {
   pub(crate) name:   &'a str,
   pub(crate) number: Option<u64>,
}

/// Reads an `Option<ElementId>`.
///
/// # Safety
/// `p` must point at a live `Option<ElementId>` that outlives `'a`.
pub(super) unsafe fn element_id<'a>(p: *const u8) -> Option<ElementId<'a>> {
   // SAFETY: per the contract; `Integer` and `NamedInteger` keep the number at
   // 8, `Name` its string at 8, `NamedInteger` and `NamedChild` the name at
   // 0x10.
   unsafe {
      let number = || p.add(8).cast::<u64>().read_unaligned();
      match *p {
         ID_NAME => {
            Some(ElementId {
               name:   shared_str(p.add(8))?,
               number: None,
            })
         },
         ID_NAMED_INTEGER => {
            Some(ElementId {
               name:   shared_str(p.add(0x10))?,
               number: Some(number()),
            })
         },
         ID_NAMED_CHILD => {
            Some(ElementId {
               name:   shared_str(p.add(0x10))?,
               number: None,
            })
         },
         ID_INTEGER => {
            Some(ElementId {
               name:   "",
               number: Some(number()),
            })
         },
         NONE_TAG => None,
         _ => None,
      }
   }
}

/// A `GlobalElementId`: the ids from the window's root down to an element, its
/// own id last. Next to the ids of `Div`s it holds those of the components
/// around them (`embed-article-…`).
#[derive(Clone, Copy)]
pub(crate) struct IdPath {
   ids: *const u8,
   len: usize,
}

impl IdPath {
   /// # Safety
   /// `gid` must be null or point at a live `GlobalElementId`.
   pub(super) unsafe fn read(gid: *const u8) -> Option<Self> {
      if gid.is_null() {
         return None;
      }
      // SAFETY: per the contract `gid` is an `Arc<[ElementId]>`: `(ArcInner,
      // len)`.
      let (inner, len) = unsafe {
         (
            gid.cast::<*const u8>().read_unaligned(),
            gid.add(8).cast::<usize>().read_unaligned(),
         )
      };
      (!inner.is_null() && (1..=MAX_PATH).contains(&len)).then(|| {
         Self {
            ids: inner.wrapping_add(ARC_HEADER),
            len,
         }
      })
   }

   /// Reads `Window::element_id_stack` (`SmallVec<[ElementId; 32]>`) while a
   /// `Div` is laid out.
   ///
   /// # Safety
   /// `window` must be null or point at a live `gpui::Window` with `stack_off`
   /// verified by sigscan.
   pub(crate) unsafe fn from_window_stack(window: *const u8, stack_off: usize) -> Option<Self> {
      if window.is_null() || stack_off == 0 {
         return None;
      }
      // SAFETY: per the contract `window + stack_off` is `SmallVec<[ElementId;
      // 32]>`: inline buffer of `32 * 0x28 = 0x500` bytes (or `(ptr, len)` when
      // `cap > 32`) followed by `cap`.
      unsafe {
         let sv = window.add(stack_off);
         let cap = sv.add(ID_STACK_CAP_OFF).cast::<usize>().read_unaligned();
         let (ids, len) = if cap <= ID_STACK_INLINE {
            (sv, cap)
         } else {
            let ptr = sv.cast::<*const u8>().read_unaligned();
            let len = sv.add(8).cast::<usize>().read_unaligned();
            if len > cap {
               return None;
            }
            (ptr, len)
         };
         (!ids.is_null() && (1..=MAX_PATH).contains(&len)).then_some(Self { ids, len })
      }
   }

   pub(crate) fn len(self) -> usize {
      self.len
   }

   /// The path of the element around this one.
   pub(super) fn without_last(self) -> Self {
      Self {
         len: self.len.saturating_sub(1),
         ..self
      }
   }

   /// Prefix of at most `len` ids from this live path.
   pub(super) fn prefix(self, len: usize) -> Self {
      Self {
         len: self.len.min(len),
         ..self
      }
   }

   /// The id at depth `i` (0 is the window's root).
   ///
   /// # Safety
   /// The `GlobalElementId` must still be live and `i < len`.
   pub(crate) unsafe fn get<'a>(self, i: usize) -> Option<ElementId<'a>> {
      // SAFETY: forwarded contract; the ids are consecutive `ElementId`s.
      unsafe { element_id(self.ids.add(i * ELEMENT_ID_SIZE)) }
   }

   /// Nearest `ElementId::View(EntityId)` (tag `0`, unaligned `u64` at `+4`) in
   /// this path.
   ///
   /// # Safety
   /// The `GlobalElementId` must still be live.
   pub(super) unsafe fn nearest_view_id(self) -> Option<u64> {
      for i in (0..self.len).rev() {
         // SAFETY: `i < self.len` and the `GlobalElementId` is live per the
         // contract.
         let entry = unsafe { self.ids.add(i * ELEMENT_ID_SIZE) };
         // SAFETY: each `ElementId` is `0x28` bytes; tag at `+0`, `EntityId`
         // (`u64`) at `+4`.
         if unsafe { *entry } == ID_VIEW {
            let entity_id = unsafe { entry.add(4).cast::<u64>().read_unaligned() };
            // `EntityId` is a slotmap key whose low 32-bit version is non-zero.
            if (entity_id as u32) != 0 {
               return Some(entity_id);
            }
         }
      }
      None
   }
}

/// The innermost view of Discord that is laid out on this thread now, for
/// [`crate::actions::notify_view`].
pub(crate) fn current_view() -> Option<u64> {
   let stack_off = super::SYMS.get()?.window_id_stack_off?;
   let window = crate::theme_node::current_window();
   // SAFETY: a window lives at least as long as its layout, and the scanner has
   // found its stack of ids at this offset.
   unsafe { IdPath::from_window_stack(window.cast(), stack_off)?.nearest_view_id() }
}

/// `(first element, length)` of a `Div`'s children.
///
/// # Safety
/// `div` must point at a live `Div`.
unsafe fn children(div: *mut u8) -> (*mut u8, usize) {
   // SAFETY: `div` is a live `Div`; its children `SmallVec` layout is described
   // above.
   unsafe {
      let sv = div.add(CHILDREN_OFF);
      let cap = sv.add(SMALLVEC_CAP_OFF).cast::<usize>().read_unaligned();
      if cap <= SMALLVEC_INLINE {
         (sv, cap)
      } else {
         (
            sv.cast::<*mut u8>().read_unaligned(),
            sv.add(8).cast::<usize>().read_unaligned(),
         )
      }
   }
}

/// # Safety
/// `div` must point at a live `Div` and `len` must not exceed its children's
/// capacity.
unsafe fn set_children_len(div: *mut u8, len: usize) {
   // SAFETY: same layout as in `children`.
   unsafe {
      let sv = div.add(CHILDREN_OFF);
      let cap_word = sv.add(SMALLVEC_CAP_OFF).cast::<usize>();
      if cap_word.read_unaligned() <= SMALLVEC_INLINE {
         cap_word.write_unaligned(len);
      } else {
         sv.add(8).cast::<usize>().write_unaligned(len);
      }
   }
}

/// Number of children of a `Div`.
///
/// # Safety
/// `div` must point at a live `Div`.
pub(super) unsafe fn children_len(div: *mut u8) -> usize {
   // SAFETY: forwarded contract.
   unsafe { children(div).1 }
}

/// Inserts `elem` at `index` (clamped to the end) into the children of `div`.
///
/// # Safety
/// `div` must be a live `Div` that is about to be laid out (its children are
/// not borrowed), and `elem` must come from `gpui::build_ui` in the same frame.
pub(super) unsafe fn insert_child(div: *mut u8, index: usize, elem: RawAnyElement) -> bool {
   // SAFETY: forwarded contract; `push_child` lets Discord grow the vector, the
   // rotation then only moves whole initialised elements within its length.
   unsafe {
      let before = children(div).1;
      if !crate::gpui::push_child(div.add(CHILDREN_OFF).cast(), elem) {
         return false;
      }
      let (data, len) = children(div);
      if len != before + 1 {
         return false;
      }
      let elems = std::slice::from_raw_parts_mut(data.cast::<[u8; ANY_ELEMENT_SIZE]>(), len);
      elems[index.min(before)..].rotate_right(1);
   }
   true
}

/// Removes the child at `index` from `div`. Only the `AnyElement` handle is
/// dropped, which gives up its reference to the arena's validity flag; the
/// element itself belongs to the frame arena, which drops it when the frame
/// ends. Refuses elements that do not look like that.
///
/// # Safety
/// `div` must be a live `Div` that is about to be laid out (its children are
/// not borrowed).
pub(super) unsafe fn remove_child(div: *mut u8, index: usize) -> bool {
   // SAFETY: forwarded contract; `index < len` keeps every access inside the
   // children.
   unsafe {
      let (data, len) = children(div);
      if index >= len {
         return false;
      }
      let elem = data.add(index * ANY_ELEMENT_SIZE);
      let flag = elem.cast::<*mut usize>().read_unaligned();
      if elem
         .add(ANY_ELEMENT_EXTRA_OFF)
         .cast::<usize>()
         .read_unaligned()
         != 0
         || !is_validity_flag(flag)
      {
         return false;
      }
      std::ptr::copy(
         elem.add(ANY_ELEMENT_SIZE),
         elem,
         (len - index - 1) * ANY_ELEMENT_SIZE,
      );
      set_children_len(div, len - 1);
      super::alloc::rc_release_flag(flag);
   }
   true
}

/// The arena shares one live flag between all its elements: `strong` counts
/// them (more than one, the arena holds a reference too), one weak reference,
/// value `true`.
///
/// # Safety
/// `flag` must be null or readable for 17 bytes.
unsafe fn is_validity_flag(flag: *mut usize) -> bool {
   if flag.is_null() || !flag.is_aligned() {
      return false;
   }
   // SAFETY: per the contract.
   unsafe { *flag >= 2 && *flag.add(1) == 1 && *flag.add(2).cast::<u8>() == 1 }
}

/// Hides an element by setting `display: none` in its base style.
///
/// # Safety
/// `inter` must be the live `Interactivity` of a `Div` that is about to be laid
/// out, `style_off` and `display_off` the sigscan offsets of its base style box
/// and of `display` in it.
pub(super) unsafe fn hide(inter: *mut u8, style_off: usize, display_off: usize) -> bool {
   // SAFETY: per the contract `inter + style_off` holds `Box<StyleRefinement>`.
   unsafe {
      let style = inter.add(style_off).cast::<*mut u8>().read_unaligned();
      if style.is_null() {
         return false;
      }
      *style.add(display_off) = DISPLAY_NONE;
   }
   true
}

/// Tag of a length in points, the number follows at `+4`.
const POINTS_TAG: u32 = 0;

/// The width of an element, `None` when its base style does not give it in
/// points.
///
/// # Safety
/// As for [`hide`], with `size_off` as the sigscan offset of `size`.
pub(super) unsafe fn width(inter: *const u8, style_off: usize, size_off: usize) -> Option<f32> {
   // SAFETY: per the contract `inter + style_off` holds `Box<StyleRefinement>`,
   // and `size` starts with the `Option<Length>` of the width.
   unsafe {
      let style = inter.add(style_off).cast::<*const u8>().read_unaligned();
      if style.is_null() {
         return None;
      }
      let tag = style.add(size_off).cast::<u32>();
      (tag.read_unaligned() == POINTS_TAG).then(|| tag.add(1).cast::<f32>().read_unaligned())
   }
}

/// Adds `by` points to the bottom padding of an element. Returns what it was
/// before, zero for none; `None` when it is not given in points and stays.
///
/// # Safety
/// As for [`hide`], with `padding_off` as the sigscan offset of the four edges
/// of `padding`.
pub(super) unsafe fn add_bottom_padding(
   inter: *mut u8,
   style_off: usize,
   padding_off: usize,
   by: f32,
) -> Option<f32> {
   /// `None` of an `Option<DefiniteLength>`.
   const NONE: u32 = u32::MAX;
   const BOTTOM: usize = 2 * size_of::<(u32, f32)>();
   // SAFETY: per the contract `inter + style_off` holds `Box<StyleRefinement>`,
   // and top, right, bottom and left lie one after another in it.
   unsafe {
      let style = inter.add(style_off).cast::<*mut u8>().read_unaligned();
      if style.is_null() {
         return None;
      }
      let tag = style.add(padding_off + BOTTOM).cast::<u32>();
      let points = tag.add(1).cast::<f32>();
      let before = match tag.read_unaligned() {
         POINTS_TAG => points.read_unaligned(),
         NONE => 0.0,
         _ => return None,
      };
      tag.write_unaligned(POINTS_TAG);
      points.write_unaligned(before + by);
      Some(before)
   }
}

/// Reads a solid background fill (`Option<Fill>` tag `0` at `background_off +
/// 4`, `Hsla` at `background_off + 8`) from `Interactivity::base_style` as
/// `0x00RRGGBB`.
///
/// # Safety
/// `inter` must be a live `Interactivity`, `style_off` its `base_style` box
/// offset, and `background_off` the sigscan offset of
/// `StyleRefinement::background`.
pub(super) unsafe fn read_background(
   inter: *const u8,
   style_off: usize,
   background_off: usize,
) -> Option<u32> {
   // SAFETY: per the contract `inter + style_off` holds `Box<StyleRefinement>`.
   let style = unsafe { inter.add(style_off).cast::<*const u8>().read_unaligned() };
   if style.is_null() {
      return None;
   }
   // SAFETY: `Option<Fill>` stores its `u32` tag at `+4` (`0 = Solid`, `2 =
   // None`; `+0` is padding) and `Hsla` (`[f32; 4]`) at `+8`.
   let tag = unsafe { style.add(background_off + 4).cast::<u32>().read_unaligned() };
   if tag != FILL_SOLID_TAG {
      return None;
   }
   let hsla = unsafe {
      style
         .add(background_off + 8)
         .cast::<[f32; 4]>()
         .read_unaligned()
   };
   crate::theme_hook::hsla_to_rgb_u32(hsla)
}

/// Fills the background of an element with one colour, unless it has a gradient
/// or picture.
///
/// # Safety
/// As [`read_background`], and the element must not be laid out yet.
pub(super) unsafe fn fill_background(
   inter: *mut u8,
   style_off: usize,
   background_off: usize,
   hsla: [f32; 4],
) {
   // SAFETY: per the contract; `None` and a solid fill own nothing, so they
   // need no drop, and a zeroed `Option<Fill>` is `Some(Solid)`.
   unsafe {
      let style = inter.add(style_off).cast::<*mut u8>().read_unaligned();
      if style.is_null() {
         return;
      }
      let fill = style.add(background_off);
      let tag = fill.add(4).cast::<u32>().read_unaligned();
      if tag == FILL_SOLID_TAG || tag == FILL_NONE_TAG {
         std::ptr::write_bytes(fill, 0, FILL_SIZE);
         fill.add(8).cast::<[f32; 4]>().write_unaligned(hsla);
      }
   }
}

#[cfg(test)]
mod tests {
   use super::{
      ElementId,
      IdPath,
      POINTS_TAG,
      add_bottom_padding,
      element_id,
      shared_str,
      width,
   };

   fn set_len(buf: &mut [u8], off: usize, tag: u32, val: f32) {
      buf[off..off + 4].copy_from_slice(&tag.to_ne_bytes());
      buf[off + 4..off + 8].copy_from_slice(&val.to_ne_bytes());
   }

   fn get_len(buf: &[u8], off: usize) -> (u32, f32) {
      let tag = u32::from_ne_bytes(buf[off..off + 4].try_into().unwrap());
      let val = f32::from_ne_bytes(buf[off + 4..off + 8].try_into().unwrap());
      (tag, val)
   }

   #[test]
   fn width_reads_points_and_rejects_null_or_other_tags() {
      const STYLE_OFF: usize = 8;
      const SIZE_OFF: usize = 16;

      let null_inter = [0u8; 32];
      // SAFETY: `null_inter` has a null `base_style` pointer at `STYLE_OFF`.
      assert_eq!(
         unsafe { width(null_inter.as_ptr(), STYLE_OFF, SIZE_OFF) },
         None
      );

      let mut style = [0u8; 64];
      let mut inter = [0u8; 32];
      inter[STYLE_OFF..STYLE_OFF + 8].copy_from_slice(&(style.as_ptr() as usize).to_ne_bytes());

      set_len(&mut style, SIZE_OFF, POINTS_TAG, 72.0);
      // SAFETY: `inter + STYLE_OFF` points to live `style` containing `size`.
      assert_eq!(
         unsafe { width(inter.as_ptr(), STYLE_OFF, SIZE_OFF) },
         Some(72.0)
      );

      for other_tag in [1u32, 2, u32::MAX] {
         set_len(&mut style, SIZE_OFF, other_tag, 0.5);
         // SAFETY: as above.
         assert_eq!(
            unsafe { width(inter.as_ptr(), STYLE_OFF, SIZE_OFF) },
            None,
            "tag={other_tag}"
         );
      }
   }

   #[test]
   fn add_bottom_padding_updates_none_and_points_only() {
      const STYLE_OFF: usize = 8;
      const PADDING_OFF: usize = 16;
      const BOTTOM_OFF: usize = PADDING_OFF + 16;

      let mut null_inter = [0u8; 32];
      // SAFETY: `null_inter` has a null `base_style` pointer at `STYLE_OFF`.
      assert_eq!(
         unsafe { add_bottom_padding(null_inter.as_mut_ptr(), STYLE_OFF, PADDING_OFF, 12.0) },
         None
      );

      let mut style = [0u8; 64];
      // Put distinct markers on top/right/left edges to prove only bottom
      // moves.
      set_len(&mut style, PADDING_OFF, POINTS_TAG, 1.0);
      set_len(&mut style, PADDING_OFF + 8, POINTS_TAG, 2.0);
      set_len(&mut style, PADDING_OFF + 24, POINTS_TAG, 4.0);
      let mut inter = [0u8; 32];
      inter[STYLE_OFF..STYLE_OFF + 8].copy_from_slice(&(style.as_mut_ptr() as usize).to_ne_bytes());

      // `None` (`u32::MAX`) becomes `POINTS_TAG` with `0 + by`.
      set_len(&mut style, BOTTOM_OFF, u32::MAX, 99.0);
      // SAFETY: `inter + STYLE_OFF` points to live `style` with 4 padding
      // edges.
      assert_eq!(
         unsafe { add_bottom_padding(inter.as_mut_ptr(), STYLE_OFF, PADDING_OFF, 16.0) },
         Some(0.0)
      );
      assert_eq!(get_len(&style, BOTTOM_OFF), (POINTS_TAG, 16.0));

      // Existing `POINTS_TAG` adds `by` and returns the previous value.
      assert_eq!(
         unsafe { add_bottom_padding(inter.as_mut_ptr(), STYLE_OFF, PADDING_OFF, 12.0) },
         Some(16.0)
      );
      assert_eq!(get_len(&style, BOTTOM_OFF), (POINTS_TAG, 28.0));

      // Non-points tag (e.g. fraction = 1) returns `None` and stays untouched.
      set_len(&mut style, BOTTOM_OFF, 1, 0.25);
      assert_eq!(
         unsafe { add_bottom_padding(inter.as_mut_ptr(), STYLE_OFF, PADDING_OFF, 12.0) },
         None
      );
      assert_eq!(get_len(&style, BOTTOM_OFF), (1, 0.25));

      // Neighboring edges are untouched throughout.
      assert_eq!(get_len(&style, PADDING_OFF), (POINTS_TAG, 1.0));
      assert_eq!(get_len(&style, PADDING_OFF + 8), (POINTS_TAG, 2.0));
      assert_eq!(get_len(&style, PADDING_OFF + 24), (POINTS_TAG, 4.0));
   }

   fn shared(tag: u8, ptr: *const u8, len: usize) -> [u64; 3] {
      [u64::from(tag), ptr as u64, len as u64]
   }

   #[test]
   fn reads_shared_strings() {
      let mut inline = [0u8; 24];
      inline[0] = 3;
      inline[1..4].copy_from_slice(b"msg");
      let text = "channel-header";
      let stat = shared(0x18, text.as_ptr(), text.len());
      let mut arc = [0u8; 16 + 8];
      arc[16..].copy_from_slice(b"workspac");
      let arc_ss = shared(0x19, arc.as_ptr(), 8);
      // SAFETY: all three point at valid `SharedString` images that outlive the
      // reads.
      unsafe {
         assert_eq!(shared_str(inline.as_ptr()), Some("msg"));
         assert_eq!(shared_str(stat.as_ptr().cast()), Some("channel-header"));
         assert_eq!(shared_str(arc_ss.as_ptr().cast()), Some("workspac"));
         assert_eq!(shared_str([0xFFu8; 24].as_ptr()), None);
      }
   }

   #[test]
   fn reads_element_ids() {
      let name = "msg";
      let mut named_int = [0u64; 5];
      named_int[0] = 5;
      named_int[1] = 1_300_000_000_000_000_002;
      named_int[2..5].copy_from_slice(&shared(0x18, name.as_ptr(), name.len()));
      let mut plain = [0u64; 5];
      plain[0] = 2;
      plain[1..4].copy_from_slice(&shared(0x18, "tb-pins".as_ptr(), 7));
      // SAFETY: both arrays are valid `ElementId` images.
      unsafe {
         assert_eq!(
            element_id(named_int.as_ptr().cast()),
            Some(ElementId {
               name:   "msg",
               number: Some(1_300_000_000_000_000_002),
            })
         );
         assert_eq!(
            element_id(plain.as_ptr().cast()),
            Some(ElementId {
               name:   "tb-pins",
               number: None,
            })
         );
         assert_eq!(element_id([0xFFu8; 40].as_ptr()), None);
      }
   }

   #[test]
   fn reads_id_paths() {
      // `ArcInner<[ElementId]>`: two counts, then `msg#7` and `tb-pins`.
      let mut inner = [0u64; 2 + 2 * 5];
      inner[2] = 5;
      inner[3] = 7;
      inner[4..7].copy_from_slice(&shared(0x18, "msg".as_ptr(), 3));
      inner[7] = 2;
      inner[8..11].copy_from_slice(&shared(0x18, "tb-pins".as_ptr(), 7));
      let gid = [inner.as_ptr() as u64, 2];
      let empty = [inner.as_ptr() as u64, 0];
      // SAFETY: `gid` is a valid `Arc<[ElementId]>` image over `inner`.
      unsafe {
         let path = IdPath::read(gid.as_ptr().cast()).expect("path");
         assert_eq!(path.len(), 2);
         assert_eq!(
            path.get(0).map(|i| (i.name, i.number)),
            Some(("msg", Some(7)))
         );
         assert_eq!(path.get(1).map(|i| i.name), Some("tb-pins"));
         assert_eq!(path.without_last().len(), 1);
         assert!(IdPath::read(std::ptr::null()).is_none());
         assert!(IdPath::read(empty.as_ptr().cast()).is_none());
      }
   }
}
