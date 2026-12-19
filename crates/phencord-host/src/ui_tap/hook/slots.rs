#![forbid(unsafe_code)]
//! Snapshots of a parent `Div`'s child `AnyElement::data` pointers for
//! mixed-child `:nth-child` / `:last-child` / `:nth-last-child` tracking.

/// Offset of `Div` inside both `Drawable<Div>` and `Drawable<Stateful<Div>>`
/// (`0x110` B each, verified on macOS arm64, Windows PE x64, and Linux ELF
/// x64).
pub(super) const DRAWABLE_DIV_OFF: usize = 0x88;

/// Hard cap on child slots snapshotted per parent `Div`; larger containers fall
/// back gracefully to `FrameMeta::calls`.
pub(super) const MAX_SNAPSHOT: usize = 256;

/// Forward-scanning snapshot of a parent `Div`'s real (non-pseudo)
/// `AnyElement::data` addresses in DOM order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ChildSlots {
   data_ptrs: Vec<usize>,
   next_idx:  usize,
}

impl ChildSlots {
   pub(super) const fn empty() -> Self {
      Self {
         data_ptrs: Vec::new(),
         next_idx:  0,
      }
   }

   pub(super) fn with_capacity(cap: usize) -> Self {
      Self {
         data_ptrs: Vec::with_capacity(cap),
         next_idx:  0,
      }
   }

   #[cfg(test)]
   pub(super) fn from_ptrs(data_ptrs: Vec<usize>) -> Self {
      Self {
         data_ptrs,
         next_idx: 0,
      }
   }

   pub(super) fn push(&mut self, data_ptr: usize) {
      self.data_ptrs.push(data_ptr);
   }

   /// Scans forward from `next_idx` for a slot matching `div_ptr` directly or
   /// via `Drawable<Div>` / `Drawable<Stateful<Div>>` (`+DRAWABLE_DIV_OFF`).
   /// Advances `next_idx` past the match and returns the 1-based slot index.
   /// Leaves `next_idx` untouched when no slot matches.
   pub(super) fn next_slot_for(&mut self, div_ptr: usize) -> Option<usize> {
      if div_ptr == 0 || self.next_idx >= self.data_ptrs.len() {
         return None;
      }
      for idx in self.next_idx..self.data_ptrs.len() {
         let slot_data = self.data_ptrs[idx];
         if slot_data != 0
            && (slot_data == div_ptr || slot_data.checked_add(DRAWABLE_DIV_OFF) == Some(div_ptr))
         {
            self.next_idx = idx + 1;
            return Some(idx + 1);
         }
      }
      None
   }
}

#[cfg(test)]
mod tests {
   use super::{
      ChildSlots,
      DRAWABLE_DIV_OFF,
   };

   #[test]
   fn matches_mixed_svg_and_div_siblings_in_order() {
      let svg_data = 0x1000_usize;
      let div1_drawable = 0x2000_usize;
      let div2_stateful = 0x3000_usize;
      let mut slots = ChildSlots::from_ptrs(vec![svg_data, div1_drawable, div2_stateful]);

      // `svg` never calls `next_slot_for`; `div1` skips slot 0 and lands on 2.
      assert_eq!(
         slots.next_slot_for(div1_drawable + DRAWABLE_DIV_OFF),
         Some(2)
      );
      // `div2` (`Drawable<Stateful<Div>>`) lands on 3.
      assert_eq!(
         slots.next_slot_for(div2_stateful + DRAWABLE_DIV_OFF),
         Some(3)
      );
      // Cursor is now past the end.
      assert_eq!(slots.next_slot_for(div2_stateful + DRAWABLE_DIV_OFF), None);
   }

   #[test]
   fn direct_div_and_unmatched_wrapper_preserve_cursor() {
      let svg_data = 0x1000_usize;
      let wrapper_data = 0x2000_usize;
      let div_direct = 0x3000_usize;
      let mut slots = ChildSlots::from_ptrs(vec![svg_data, wrapper_data, div_direct]);

      // Inner `Div` rendered inside a component does not match and must not
      // advance `next_idx`.
      assert_eq!(slots.next_slot_for(0x9999), None);
      // Slot 0 still matches at 1-based ordinal 1 after the miss.
      assert_eq!(slots.next_slot_for(svg_data), Some(1));
      // A second miss must keep `next_idx` at slot 1.
      assert_eq!(slots.next_slot_for(0x8888), None);
      assert_eq!(slots.next_slot_for(wrapper_data), Some(2));
      // Direct `Div` at slot 2 still resolves to 1-based ordinal 3.
      assert_eq!(slots.next_slot_for(div_direct), Some(3));
   }

   #[test]
   fn rejects_zero_addresses_and_empty_snapshots() {
      let overflow_slot = usize::MAX - 0x10;
      let mut slots = ChildSlots::from_ptrs(vec![0, overflow_slot, 0x4000]);
      assert_eq!(slots.next_slot_for(0), None);
      assert_eq!(slots.next_slot_for(DRAWABLE_DIV_OFF), None);
      assert_eq!(
         slots.next_slot_for(overflow_slot.wrapping_add(DRAWABLE_DIV_OFF)),
         None
      );
      assert_eq!(slots.next_slot_for(0x4000), Some(3));

      let mut empty = ChildSlots::empty();
      assert_eq!(empty.next_slot_for(0x4000), None);
   }

   #[test]
   fn duplicate_addresses_consume_forward_once_each() {
      let addr = 0x5000_usize;
      let mut slots = ChildSlots::from_ptrs(vec![0x1000, addr, addr]);
      assert_eq!(slots.next_slot_for(addr), Some(2));
      assert_eq!(slots.next_slot_for(addr), Some(3));
      assert_eq!(slots.next_slot_for(addr), None);
   }
}
