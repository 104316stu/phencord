use super::*;

const AT: usize = 0x1000;
const KIND: usize = AT;
const FEATURE: usize = AT + 0x60;
const HANDLER: usize = AT + 0x80;
const NAME: usize = AT + 0x120;
const FEATURE_NAME: usize = AT + 0x140;
const YES: usize = AT + 0x160;
const NO: usize = AT + 0x170;
const OTHER: usize = AT + 0x180;

/// The part of Discord that is looked at.
struct Image(Vec<u8>);

impl Memory for Image {
   fn read<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
      let at = at.checked_sub(AT)?;
      self.0.get(at..at.checked_add(N)?)?.try_into().ok()
   }
}

impl Image {
   fn new() -> Self {
      let mut m = Self(vec![0; 0x1A0]);
      m.put(NAME, b"nitro_home");
      m.put(FEATURE_NAME, b"chat_feature_hooks");
      m.put(YES, &RETURNS_TRUE);
      m.put(NO, &RETURNS_FALSE);
      for (i, word) in [NAME, 10, 1, OTHER, OTHER, OTHER, YES, OTHER, OTHER, 0x3]
         .into_iter()
         .enumerate()
      {
         m.put_word(KIND + 8 * i, word);
      }
      m.put_word(FEATURE, FEATURE_NAME);
      m.put_word(FEATURE + 8, 18);
      m.put_word(HANDLER + 0x10, 1);
      for i in HANDLER_TYPE..PAGE_HANDLER_SLOTS {
         m.put_word(HANDLER + 8 * i, if i == HANDLER_ALWAYS { YES } else { NO });
      }
      m
   }

   fn put(&mut self, at: usize, bytes: &[u8]) {
      self.0[at - AT..][..bytes.len()].copy_from_slice(bytes);
   }

   fn put_word(&mut self, at: usize, word: usize) {
      self.put(at, &word.to_le_bytes());
   }
}

#[test]
fn takes_the_functions_of_the_nitro_page() {
   let kind = read_kind(&Image::new(), KIND, FEATURE).unwrap();
   assert_eq!((kind.feature, kind.is_enabled), (FEATURE, YES));
   assert_eq!((kind.kept, kind.title, kind.flags), (OTHER, OTHER, 3));
}

#[test]
fn anything_else_in_memory_is_no_page() {
   for (at, word) in [
      (KIND, OTHER),
      (KIND + 8, 9),
      (KIND + 0x18, 0),
      (KIND + 0x28, AT + 0x1000),
      (KIND + 0x30, NO),
      (KIND + 0x48, usize::MAX),
      (FEATURE, NAME),
      (FEATURE + 8, 0),
      (YES, 0),
   ] {
      let mut m = Image::new();
      m.put_word(at, word);
      assert!(read_kind(&m, KIND, FEATURE).is_none(), "{at:#x}");
   }
   assert!(read_kind(&Image::new(), 0, FEATURE).is_none());
   assert!(read_kind(&Image::new(), KIND, AT + 0x19C).is_none());
}

#[test]
fn a_handler_has_no_data_and_known_answers() {
   assert!(read_handler(&Image::new(), HANDLER).is_some());
   for (slot, word) in [
      (0, OTHER),
      (1, 8),
      (2, 8),
      (HANDLER_TYPE, 0),
      (HANDLER_GUILD, YES),
      (HANDLER_ALWAYS, NO),
      (HANDLER_BARE, YES),
      (16, usize::MAX),
   ] {
      let mut m = Image::new();
      m.put_word(HANDLER + 8 * slot, word);
      assert!(read_handler(&m, HANDLER).is_none(), "{slot}");
   }
}

#[test]
fn our_handler_differs_in_type_and_route() {
   let nitro = read_handler(&Image::new(), HANDLER).unwrap();
   let changed = |own: &Handler| -> Vec<usize> {
      (0..PAGE_HANDLER_SLOTS)
         .filter(|&i| own[i] != nitro[i])
         .collect()
   };
   let framed = own_handler(&nitro, 7, 9, false);
   assert_eq!(changed(&framed), [HANDLER_TYPE, HANDLER_ROUTE]);
   let bare = own_handler(&nitro, 7, 9, true);
   assert_eq!(changed(&bare), [HANDLER_TYPE, HANDLER_ROUTE, HANDLER_BARE]);
   assert_eq!(bare[HANDLER_BARE], YES);
}
