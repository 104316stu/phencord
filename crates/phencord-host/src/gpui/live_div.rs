//! Changes to elements of Discord that are about to be laid out.

use super::{
   RawAnyElement,
   builder::{
      Builder,
      style_live_div,
   },
   style::{
      OVERFLOW_HIDDEN,
      POSITION_ABSOLUTE,
      StyleMut,
      gpui_frac,
      gpui_px,
   },
   symbols::SYMBOLS,
};

/// Hides a `Div` of Discord with all that is in it. Discord still lays it out:
/// it may ask a text in it for its size, as it does to select text, and panics
/// if that has none.
///
/// # Safety
/// `div` must be a live `Div` that is not laid out yet.
pub(crate) unsafe fn hide(div: *mut u8) -> bool {
   // SAFETY: forwarded contract.
   unsafe {
      style_live_div(div.cast(), |s| {
         // Takes no room, and no gap beside it either.
         s.position(POSITION_ABSOLUTE);
         s.size(gpui_frac(1.0), gpui_px(0.0));
         s.min_height(gpui_px(0.0));
         s.margin(0.0, 0.0, 0.0, 0.0);
         s.padding(0.0, 0.0, 0.0, 0.0);
         s.border_widths(0.0, 0.0, 0.0, 0.0);
         s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
         s.opacity(0.0);
      })
   }
}

/// Makes a `Div` that is being laid out unseen in this frame, with all that is
/// in it: the opacity is only read when it is painted.
///
/// # Safety
/// `inter` must be the `Interactivity` of a live `Div`, and `style_off` the
/// offset of the box with the base style in it.
pub(crate) unsafe fn make_unseen(inter: *mut u8, style_off: usize) {
   let Some(offsets) = SYMBOLS.get().and_then(|symbols| symbols.style) else {
      return;
   };
   // SAFETY: per the contract, the box holds the style those offsets are for.
   unsafe {
      let style = inter.add(style_off).cast::<*mut u8>().read_unaligned();
      if !style.is_null() {
         StyleMut::new(style, offsets).opacity(0.0);
      }
   }
}

/// Gives a `Div` of Discord the style of a new one: no frame, shadow, colour
/// or padding. What it had is in the returned element, which has to be put
/// into the frame and can be removed again, so that Discord frees it.
///
/// # Safety
/// `div` must be a live `Div` that is not laid out yet, `inter_of` what gives
/// the `Interactivity` of a `Div`, and `style_off` the offset of the box with
/// the base style in that.
pub(crate) unsafe fn take_style(
   div: *mut u8,
   inter_of: unsafe extern "C" fn(*mut u8) -> *mut u8,
   style_off: usize,
) -> Option<RawAnyElement> {
   let b = Builder::new(SYMBOLS.get()?);
   let mut new = b.raw_div();
   // SAFETY: per the contract; both are whole `Div`s, so that each of them has
   // a box of its own at `style_off`.
   unsafe {
      let (theirs, ours) = (inter_of(div), inter_of((&raw mut new).cast()));
      if theirs.is_null() || ours.is_null() {
         return None;
      }
      let theirs = theirs.add(style_off).cast::<*mut u8>();
      let ours = ours.add(style_off).cast::<*mut u8>();
      let (old, plain) = (theirs.read_unaligned(), ours.read_unaligned());
      if old.is_null() || plain.is_null() {
         return None;
      }
      theirs.write_unaligned(plain);
      ours.write_unaligned(old);
   }
   Some(b.div_into_any(new))
}
