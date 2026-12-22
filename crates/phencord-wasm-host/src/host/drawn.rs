//! What a plugin answered for the elements of the last frames. A frame that
//! goes on without the plugin repeats it, so that nothing flickers.

#![forbid(unsafe_code)]

use std::{
   collections::{
      HashMap,
      hash_map::RandomState,
   },
   hash::{
      BuildHasher,
      Hash,
   },
   mem,
};

use phencord_sdk::{
   types_v2::UiColor,
   types_v2_ui::{
      UiElement,
      UiLeafElement,
      UiMouseBinding,
      UiOp,
      UiTextOp,
   },
};

/// How many changed elements of a frame are remembered at least, as long as the
/// answers for them take no more than `MAX_BYTES`.
const MAX_ELEMENTS: usize = 1024;
const MAX_BYTES: usize = 1024 * 1024;

pub(super) struct Drawn<Op> {
   hasher: RandomState,
   newest: HashMap<u64, Vec<Op>>,
   /// What the answers in `newest` take.
   bytes:  usize,
   /// `newest` as it was when it became full.
   older:  HashMap<u64, Vec<Op>>,
}

impl<Op> Default for Drawn<Op> {
   fn default() -> Self {
      Self {
         hasher: RandomState::new(),
         newest: HashMap::new(),
         bytes:  0,
         older:  HashMap::new(),
      }
   }
}

impl<Op: Clone + HeapBytes> Drawn<Op> {
   pub(super) fn remember(&mut self, element: &impl Hash, ops: &[Op]) {
      let element = self.hasher.hash_one(element);
      if let Some(before) = self.newest.remove(&element) {
         self.bytes -= bytes_of(&before);
      }
      if ops.is_empty() {
         self.older.remove(&element);
         return;
      }
      let bytes = bytes_of(ops);
      if self.newest.len() >= MAX_ELEMENTS || self.bytes + bytes > MAX_BYTES {
         self.older = mem::take(&mut self.newest);
         self.bytes = 0;
      }
      self.bytes += bytes;
      self.newest.insert(element, ops.to_vec());
   }

   pub(super) fn repeat(&self, element: &impl Hash) -> Vec<Op> {
      let element = self.hasher.hash_one(element);
      let ops = self.newest.get(&element).or(self.older.get(&element));
      ops.cloned().unwrap_or_default()
   }
}

pub(super) trait HeapBytes {
   /// What the value takes besides itself.
   fn heap_bytes(&self) -> usize;
}

fn bytes_of<T: HeapBytes>(values: &[T]) -> usize {
   mem::size_of_val(values) + values.iter().map(T::heap_bytes).sum::<usize>()
}

impl HeapBytes for String {
   fn heap_bytes(&self) -> usize {
      self.len()
   }
}

impl<T: HeapBytes> HeapBytes for Option<T> {
   fn heap_bytes(&self) -> usize {
      self.as_ref().map_or(0, T::heap_bytes)
   }
}

impl HeapBytes for UiColor {
   fn heap_bytes(&self) -> usize {
      match self {
         Self::Rgba(_) => 0,
         Self::SemanticToken(token) => token.len(),
      }
   }
}

impl HeapBytes for UiMouseBinding {
   fn heap_bytes(&self) -> usize {
      self.action_id.len() + self.target_id.heap_bytes() + self.payload_json.heap_bytes()
   }
}

impl HeapBytes for UiLeafElement {
   fn heap_bytes(&self) -> usize {
      match self {
         Self::Text(text) => text.text.len() + text.color.heap_bytes() + text.tooltip.heap_bytes(),
         Self::Icon(icon) => {
            icon.icon_name.len() + icon.color.heap_bytes() + icon.tooltip.heap_bytes()
         },
         Self::IconButton(button) => {
            button.action_id.len()
               + button.icon_name.len()
               + button.color.heap_bytes()
               + button.tooltip.heap_bytes()
               + button.target_id.heap_bytes()
               + button.payload_json.heap_bytes()
         },
         Self::Button(button) => {
            button.action_id.len()
               + button.label.len()
               + button.tooltip.heap_bytes()
               + button.target_id.heap_bytes()
               + button.payload_json.heap_bytes()
         },
      }
   }
}

impl HeapBytes for UiElement {
   fn heap_bytes(&self) -> usize {
      match self {
         Self::Leaf(leaf) => leaf.heap_bytes(),
         Self::Row(items) | Self::Column(items) => bytes_of(&items.children),
      }
   }
}

impl HeapBytes for UiOp {
   fn heap_bytes(&self) -> usize {
      match self {
         Self::Hide | Self::RemoveChild(_) => 0,
         Self::PushElement(element) => element.heap_bytes(),
         Self::InsertElement(insert) => insert.element.heap_bytes(),
         Self::AttachClick(binding)
         | Self::AttachMouseDown(binding)
         | Self::AttachRightClick(binding) => binding.heap_bytes(),
      }
   }
}

impl HeapBytes for UiTextOp {
   fn heap_bytes(&self) -> usize {
      match self {
         Self::SetText(text) => text.len(),
         Self::SetColor(color) => color.heap_bytes(),
         Self::SetRunColor(run) => run.color.heap_bytes(),
      }
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::types_v2_ui::{
      DispatchPhase,
      MouseButton,
      TextRunColor,
      UiBoxSpec,
      UiButtonSpec,
      UiIconButtonSpec,
      UiIconSpec,
      UiInsert,
      UiTextSpec,
   };

   use super::*;

   impl HeapBytes for &str {
      fn heap_bytes(&self) -> usize {
         0
      }
   }

   #[test]
   fn elements_of_the_last_frames_are_repeated() {
      let mut drawn = Drawn::default();
      for element in 0..MAX_ELEMENTS {
         drawn.remember(&element, &["old"]);
      }
      // A full frame of other elements pushes the first ones out only when the
      // memory is full once more.
      for element in MAX_ELEMENTS..2 * MAX_ELEMENTS {
         drawn.remember(&element, &["new"]);
      }
      assert_eq!(drawn.repeat(&0usize), ["old"]);
      assert_eq!(drawn.repeat(&MAX_ELEMENTS), ["new"]);
      drawn.remember(&(2 * MAX_ELEMENTS), &["newest"]);
      assert_eq!(drawn.repeat(&0usize), Vec::<&str>::new());
      assert_eq!(drawn.repeat(&MAX_ELEMENTS), ["new"]);

      // The plugin left the element alone the last time.
      drawn.remember(&MAX_ELEMENTS, &[]);
      assert_eq!(drawn.repeat(&MAX_ELEMENTS), Vec::<&str>::new());
   }

   #[test]
   fn long_answers_take_the_place_of_others() {
      let mut drawn = Drawn::default();
      let long = |c: char| UiTextOp::SetText(c.to_string().repeat(200 * 1024));
      for element in 0..300 {
         drawn.remember(&element, &[long('x')]);
         let kept: usize = [&drawn.newest, &drawn.older]
            .into_iter()
            .flat_map(HashMap::values)
            .map(|ops| bytes_of(ops))
            .sum();
         assert!(kept <= 2 * MAX_BYTES, "{kept} bytes after {element}");
      }
      assert_eq!(drawn.repeat(&299), [long('x')]);
      assert_eq!(drawn.repeat(&0), []);

      // The same few elements again and again fit for good.
      let mut drawn = Drawn::default();
      for round in 0..100 {
         for element in 0..4 {
            let c = if round == 99 { 'y' } else { 'x' };
            drawn.remember(&element, &[long(c)]);
         }
      }
      for element in 0..4 {
         assert_eq!(drawn.repeat(&element), [long('y')]);
      }
      assert!(drawn.older.is_empty());
   }

   #[test]
   fn every_string_of_an_answer_counts() {
      const LONG: usize = 1000;
      let long = || "x".repeat(LONG);
      let token = || Some(UiColor::SemanticToken(long()));
      let binding = UiMouseBinding {
         action_id:    long(),
         button:       MouseButton::Left,
         phase:        DispatchPhase::Bubble,
         target_id:    Some(long()),
         payload_json: Some(long()),
      };
      let leaves = [
         (
            3,
            UiLeafElement::Text(UiTextSpec {
               text:         long(),
               color:        token(),
               font_size_px: None,
               bold:         false,
               tooltip:      Some(long()),
            }),
         ),
         (
            3,
            UiLeafElement::Icon(UiIconSpec {
               icon_name: long(),
               size_px:   None,
               color:     token(),
               tooltip:   Some(long()),
            }),
         ),
         (
            6,
            UiLeafElement::IconButton(UiIconButtonSpec {
               action_id:    long(),
               icon_name:    long(),
               tooltip:      Some(long()),
               target_id:    Some(long()),
               payload_json: Some(long()),
               color:        token(),
               active:       false,
            }),
         ),
         (
            5,
            UiLeafElement::Button(UiButtonSpec {
               action_id:    long(),
               label:        long(),
               tooltip:      Some(long()),
               target_id:    Some(long()),
               payload_json: Some(long()),
            }),
         ),
      ];
      for (strings, leaf) in leaves {
         let row = UiElement::Row(UiBoxSpec {
            gap_px:     None,
            padding_px: None,
            children:   vec![leaf.clone(); 2],
         });
         let insert = UiInsert {
            index:   0,
            element: row,
         };
         assert_eq!(
            UiOp::PushElement(UiElement::Leaf(leaf)).heap_bytes(),
            strings * LONG
         );
         assert_eq!(
            UiOp::InsertElement(insert).heap_bytes(),
            2 * (strings * LONG + mem::size_of::<UiLeafElement>())
         );
      }
      assert_eq!(UiOp::AttachClick(binding).heap_bytes(), 3 * LONG);
      let run = TextRunColor {
         run_index: 0,
         color:     UiColor::SemanticToken(long()),
      };
      assert_eq!(UiTextOp::SetRunColor(run).heap_bytes(), LONG);
   }
}
