use super::*;

/// A bit of Discord that has nothing in it.
struct Nothing;

impl Memory for Nothing {
   fn read<const N: usize>(&self, _: usize) -> Option<[u8; N]> {
      None
   }
}

#[test]
fn the_page_can_be_tried_in_steps() {
   assert_eq!(Mode::parse(Some("log")), Mode::Log);
   assert_eq!(Mode::parse(Some(" empty ")), Mode::Empty);
   assert_eq!(Mode::parse(Some("framed")), Mode::Full { framed: true });
   for value in [None, Some("full"), Some(""), Some("x")] {
      assert_eq!(Mode::parse(value), Mode::Full { framed: false });
   }
}

#[test]
fn without_all_addresses_there_is_no_page() {
   let sigs = PageSigs::default();
   assert!(prepare(&Nothing, 0x1000, &sigs, Mode::Log).is_none());
   let sigs = PageSigs {
      kind_rva: Some(0x100),
      feature_rva: Some(0x200),
      handler_rva: Some(0x300),
      ..sigs
   };
   assert!(prepare(&Nothing, 0x1000, &sigs, Mode::Log).is_none());
}

#[test]
fn nothing_leads_to_a_page_discord_does_not_know() {
   assert!(!is_available());
   assert!(!open());
}
