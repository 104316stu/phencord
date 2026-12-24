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
   for (value, mode) in [
      (Some("off"), None),
      (Some("log"), Some(Mode::Log)),
      (Some(" empty "), Some(Mode::Empty)),
      (Some("framed"), Some(Mode::Full { framed: true })),
      (Some("full"), Some(Mode::Full { framed: false })),
      (None, Some(Mode::Full { framed: false })),
   ] {
      assert_eq!(Mode::parse(value), mode);
   }
}

#[test]
fn only_the_open_page_is_drawn_with_the_workspace() {
   assert_eq!(drawn_with([0, 0]), None);
   VIEW.store(packed([7, 9]), Ordering::Relaxed);
   WORKSPACE.store(packed([u32::MAX, 3]), Ordering::Relaxed);
   assert_eq!(drawn_with([7, 9]), Some([u32::MAX, 3]));
   assert_eq!(drawn_with([9, 7]), None);
   VIEW.store(0, Ordering::Relaxed);
   assert_eq!(drawn_with([7, 9]), None);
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

#[test]
fn asks_for_the_whole_window_only_if_the_workspace_is_not_enough() {
   let redraw = Redraw::new();
   assert_eq!(redraw.done(5), None);
   assert!(!redraw.ask(0));
   assert!(!redraw.ask(100), "the frame may still come");
   assert_eq!(redraw.done(120), Some(119));
   assert!(!redraw.ask(1000), "it came, however long ago");
   assert!(redraw.ask(1000 + Redraw::PATIENCE + 1));
   assert!(redraw.done(1200).is_some());
   assert!(redraw.ask(2000), "it stays that way");
}
