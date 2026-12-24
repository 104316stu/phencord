//! Tests for icons, places and submenus of plugin rows.

use std::{
   collections::HashSet,
   sync::{
      Arc,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

use super::{
   arrange::{
      Entry::{
         Native,
         Ours,
      },
      RowInfo,
      arrange,
      leave_out,
   },
   image_url,
   layout::{
      self,
      AppActionFnVtable,
      HOSTED_ITEM_SIZE,
      HostedActionFnVtable,
      MAX_APP_ITEM_SIZE,
      MAX_HOSTED_ITEM_SIZE,
      ROW_DATA_SIZE,
      build_app_api_menu_item,
      drop_owned_shared_string,
      read_shared_str,
      release_local_action_rc,
      release_local_rc,
   },
   pipeline2::inject_into_hosted_menu,
   register_contributor,
   registry,
   submenu::{
      self,
      HostedSubmenuFnVtable,
      SubmenuFnVtable,
      submenu_drop,
   },
   targets::{
      AppMenuSummary,
      classify_app_menu,
      record_channel_target,
   },
   tests::{
      HostedMenuBuf,
      LIVE_TEST_ALLOCS,
      MenuTestGuard,
      test_discord_alloc,
      test_discord_dealloc,
   },
};
use crate::{
   gpui::SharedString,
   plugins::api::menus::{
      MenuItemSpec,
      MenuKind,
      MenuPlace,
      MenuTarget,
   },
};

fn row(id: &str, label: &str) -> RowInfo {
   RowInfo {
      id:        (!id.is_empty()).then(|| id.to_owned()),
      label:     Some(label.to_owned()),
      separator: false,
   }
}

fn line() -> RowInfo {
   RowInfo {
      separator: true,
      ..RowInfo::default()
   }
}

fn anchors(ids: &[&str]) -> Vec<String> {
   ids.iter().map(|&id| id.to_owned()).collect()
}

#[test]
fn rows_go_where_they_ask_to() {
   let rows = [
      row("reply", "reply"),
      row("copy-text", "copy text"),
      row("pin", "pin message"),
      line(),
      row("", "mute channel"),
      row("copy-image", "copy image"),
      line(),
      row("copy-id", "copy message id"),
   ];
   let places = [
      MenuPlace::End,
      MenuPlace::After(anchors(&["copy-text"])),
      MenuPlace::After(anchors(&["copy-text"])),
      MenuPlace::GroupEnd(anchors(&["missing", "=Mute Channel "])),
      MenuPlace::GroupEnd(anchors(&["copy-id"])),
      MenuPlace::GroupEnd(anchors(&["missing"])),
   ];
   assert_eq!(arrange(&rows, &places), [
      Native(0),
      Native(1),
      Ours(1),
      Ours(2),
      Native(2),
      Native(3),
      Native(4),
      Native(5),
      Ours(3),
      Ours(5),
      Native(6),
      Native(7),
      Ours(0),
      Ours(4),
   ]);
}

#[test]
fn rows_of_discord_can_be_left_out() {
   let rows = [
      row("reactions", "add reaction"),
      line(),
      row("edit", "edit message"),
      row("reply", "reply"),
      line(),
      row("copy-text", "copy text"),
      row("", "reply"),
      line(),
      row("delete", "delete message"),
   ];
   let order = || arrange(&rows, [&MenuPlace::Before(anchors(&["delete"]))]);
   assert_eq!(leave_out(order(), &rows, &[]), order());
   assert_eq!(
      leave_out(order(), &rows, &anchors(&["edit", "reply", "delete", "no"])),
      [
         Native(0),
         Native(1),
         Native(5),
         Native(6),
         Native(7),
         Ours(0)
      ]
   );
   let order = arrange(&rows, []);
   assert_eq!(
      leave_out(order, &rows, &anchors(&["reactions", "delete"])),
      [Native(2), Native(3), Native(4), Native(5), Native(6)]
   );
}

#[test]
fn channels_are_known_with_and_without_new_messages() {
   let _g = MenuTestGuard::new();
   let menu = |ids: &[&str]| {
      record_channel_target(70);
      let summary = AppMenuSummary {
         has_named_item_ids: !ids.is_empty(),
         existing_ids: ids.iter().map(|&id| id.to_owned()).collect(),
         ..AppMenuSummary::default()
      };
      let targets = classify_app_menu(&summary, 9);
      targets.first().and_then(|t| t.channel_id)
   };
   assert_eq!(menu(&[]), Some(70));
   assert_eq!(menu(&["mark-channel-unread"]), Some(70));
   assert_eq!(menu(&["mark-channel-unread", "report-call"]), Some(70));
   assert_eq!(menu(&["mark-channel-unread", "something-else"]), None);
}

#[test]
fn a_menu_without_groups_or_rows_takes_rows_at_the_end() {
   let lost = MenuPlace::After(anchors(&["missing"]));
   assert_eq!(arrange(&[], [&lost]), [Ours(0)]);
   assert_eq!(arrange(&[row("a", "a")], [&lost]), [Native(0), Ours(0)]);
   assert_eq!(arrange(&[row("a", "a")], []), [Native(0)]);
   let above = MenuPlace::Before(anchors(&["a"]));
   assert_eq!(arrange(&[row("a", "a")], [&above]), [Ours(0), Native(0)]);
}

fn search_image(clicked: &Arc<AtomicUsize>, place: MenuPlace) -> MenuItemSpec {
   let mut parent = MenuItemSpec::new("search-image", "Search Image", None, |_| {}).at(place);
   for (n, engine) in ["Google", "Yandex"].into_iter().enumerate() {
      let clicked = Arc::clone(clicked);
      parent.children.push(MenuItemSpec::new(
         format!("search-image-with-the-engine-{engine}"),
         engine,
         None,
         move |t| {
            assert_eq!(t.message_id, Some(7));
            clicked.store(n + 1, Ordering::SeqCst);
         },
      ));
   }
   parent
}

#[test]
fn a_submenu_gives_discord_new_rows_each_time_and_leaks_nothing() {
   let _g = MenuTestGuard::new();
   layout::set_layout_strides(
      Some(MAX_APP_ITEM_SIZE),
      Some(MAX_HOSTED_ITEM_SIZE),
      Some(0x80),
   );
   registry::set_active_override_for_tests("submenu", Some(true));
   let clicked = Arc::new(AtomicUsize::new(0));
   let of = Arc::clone(&clicked);
   register_contributor(
      "submenu",
      &[MenuKind::ChatImage],
      Arc::new(move |_| vec![search_image(&of, MenuPlace::End)]),
   );
   let mut target = MenuTarget::new(MenuKind::ChatImage);
   target.message_id = Some(7);
   let prepared = registry::collect_prepared_items(&target, &HashSet::new(), &HashSet::new());
   assert_eq!((prepared.len(), prepared[0].submenu), (1, true));
   assert_eq!(
      (submenu::live_count(), registry::pending_slot_count()),
      (1, 0)
   );

   let built = build_app_api_menu_item(&prepared[0]).expect("a submenu row");
   // SAFETY: the item is a `0x220`-byte `MenuItem::Submenu`, and what Discord
   // does with it is done here in the same order.
   unsafe {
      let base = built.buf.as_ptr();
      assert_eq!(base.cast::<u64>().read(), 1);
      assert_eq!(base.add(0x18).cast::<u64>().read(), 2);
      assert_eq!(read_shared_str(base.add(0xC0)), Some("Search Image"));
      assert_eq!(read_shared_str(base.add(0xD8)), Some("search-image"));
      assert_eq!(base.add(0x208).cast::<u64>().read(), u64::MAX);
      assert_eq!(*base.add(0x21F), 0xFF);
      let rc = base.add(8).cast::<*mut u8>().read();
      let vtable = base.add(0x10).cast::<*const SubmenuFnVtable>().read();
      *rc.cast::<usize>() += 1;
      drop(built);
      assert_eq!(submenu::live_count(), 1);

      for round in 1..=2 {
         let rows = ((*vtable).call)(rc.add(16), std::ptr::null_mut());
         assert_eq!(
            (rows.cap, rows.len, registry::pending_slot_count()),
            (2, 2, 2)
         );
         let second = rows.ptr.add(MAX_APP_ITEM_SIZE);
         assert_eq!(second.cast::<u64>().read(), 2);
         assert_eq!(read_shared_str(second.add(0xB0)), Some("Yandex"));
         let click = second.add(0x10).cast::<*mut u8>().read();
         let click_vt = second.add(0x18).cast::<*const AppActionFnVtable>().read();
         clicked.store(0, Ordering::SeqCst);
         ((*click_vt).call)(click.add(16), std::ptr::null_mut(), std::ptr::null_mut());
         assert_eq!(clicked.load(Ordering::SeqCst), 2, "round {round}");
         for item in [rows.ptr, second] {
            drop_owned_shared_string(item.add(0xB0));
            drop_owned_shared_string(item.add(0xC8));
            release_local_action_rc(item.add(0x10).cast::<*mut u8>().read());
         }
         test_discord_dealloc(rows.ptr, rows.cap * MAX_APP_ITEM_SIZE, 8);
         assert_eq!(registry::pending_slot_count(), 0);
      }
      release_local_rc(rc, submenu_drop);
   }
   assert_eq!(submenu::live_count(), 0);
   assert_eq!(LIVE_TEST_ALLOCS.load(Ordering::SeqCst), 0);
}

unsafe fn hosted_row(id: &'static str, label: &'static str) -> *mut u8 {
   // SAFETY: a fresh `RowData` with an id and a label.
   unsafe {
      let row = test_discord_alloc(ROW_DATA_SIZE, 8);
      std::ptr::write_bytes(row, 0, ROW_DATA_SIZE);
      for (at, text) in [(0x70, id), (0x88, label)] {
         let text = SharedString::from_static(text);
         std::ptr::copy_nonoverlapping((&raw const text).cast::<u8>(), row.add(at), 24);
      }
      row
   }
}

#[test]
fn hosted_menus_take_rows_between_their_own_and_old_ones_no_submenus() {
   let _g = MenuTestGuard::new();
   layout::set_layout_strides(Some(MAX_APP_ITEM_SIZE), Some(HOSTED_ITEM_SIZE), Some(0x80));
   registry::set_active_override_for_tests("flat", Some(true));
   register_contributor(
      "flat",
      &[MenuKind::MediaViewer],
      Arc::new(|_| {
         vec![
            search_image(&Arc::default(), MenuPlace::After(anchors(&["save-image"]))),
            MenuItemSpec::new("last", "Last", None, |_| {}),
         ]
      }),
   );
   let mut menu = HostedMenuBuf::zeroed();
   // SAFETY: `menu` and its items follow the hosted layouts, and all is freed
   // as Discord would.
   unsafe {
      let items = test_discord_alloc(3 * HOSTED_ITEM_SIZE, 8);
      std::ptr::write_bytes(items, 0, 3 * HOSTED_ITEM_SIZE);
      let native = [
         hosted_row("save-image", "Save Image"),
         hosted_row("share-image", "Share"),
      ];
      for (at, row) in [(0, native[0]), (2, native[1])] {
         *items.add(at * HOSTED_ITEM_SIZE + 0x30) = 0x1A;
         items
            .add(at * HOSTED_ITEM_SIZE + 0x38)
            .cast::<*mut u8>()
            .write(row);
      }
      *items.add(HOSTED_ITEM_SIZE + 0x30) = 0x1B;
      menu.as_mut_ptr().cast::<usize>().write(3);
      menu.as_mut_ptr().add(8).cast::<*mut u8>().write(items);
      menu.as_mut_ptr().add(0x10).cast::<usize>().write(3);
      let id = SharedString::from_static("image-context");
      std::ptr::copy_nonoverlapping(
         (&raw const id).cast::<u8>(),
         menu.as_mut_ptr().add(0x58),
         24,
      );
      assert_eq!(inject_into_hosted_menu(menu.as_mut_ptr()), 3);
      assert_eq!(inject_into_hosted_menu(menu.as_mut_ptr()), 0);

      let (cap, items, len) = (
         menu.as_ptr().cast::<usize>().read(),
         menu.as_ptr().add(8).cast::<*mut u8>().read(),
         menu.as_ptr().add(0x10).cast::<usize>().read(),
      );
      let mut labels = Vec::new();
      for at in 0..len {
         let item = items.add(at * HOSTED_ITEM_SIZE);
         if *item.add(0x30) != 0x1A {
            labels.push("-".to_owned());
            continue;
         }
         let row = item.add(0x38).cast::<*mut u8>().read();
         labels.push(read_shared_str(row.add(0x88)).unwrap_or("?").to_owned());
         drop_owned_shared_string(row.add(0x70));
         drop_owned_shared_string(row.add(0x88));
         release_local_action_rc(row.add(0x100).cast::<*mut u8>().read());
         test_discord_dealloc(row, ROW_DATA_SIZE, 8);
      }
      assert_eq!(labels, [
         "Save Image",
         "Search Image: Google",
         "Search Image: Yandex",
         "-",
         "Share",
         "Last",
      ]);
      test_discord_dealloc(items, cap * HOSTED_ITEM_SIZE, 8);
   }
   assert_eq!(registry::pending_slot_count(), 0);
   assert_eq!(LIVE_TEST_ALLOCS.load(Ordering::SeqCst), 0);
}

#[test]
fn hosted_submenus_open_a_menu_of_their_own() {
   let _g = MenuTestGuard::new();
   layout::set_layout_strides(
      Some(MAX_APP_ITEM_SIZE),
      Some(MAX_HOSTED_ITEM_SIZE),
      Some(0x80),
   );
   registry::set_active_override_for_tests("hosted", Some(true));
   let clicked = Arc::new(AtomicUsize::new(0));
   let of = Arc::clone(&clicked);
   register_contributor(
      "hosted",
      &[MenuKind::MediaViewer],
      Arc::new(move |_| vec![search_image(&of, MenuPlace::End)]),
   );
   let mut target = MenuTarget::new(MenuKind::MediaViewer);
   target.message_id = Some(7);
   let prepared = registry::collect_prepared_items(&target, &HashSet::new(), &HashSet::new());
   assert_eq!((prepared.len(), prepared[0].submenu), (1, true));
   let mut menu = HostedMenuBuf::zeroed();
   // SAFETY: `menu` follows the hosted layout, and all is freed as Discord
   // would.
   unsafe {
      assert!(layout::append_hosted_menu_item(
         menu.as_mut_ptr(),
         &prepared[0]
      ));
      let cap = menu.as_ptr().cast::<usize>().read();
      let item = menu.as_ptr().add(8).cast::<*mut u8>().read();
      let row = item.add(0x40).cast::<*mut u8>().read();
      assert_eq!((*item.add(0x18), *item.add(0x38)), (2, 0x1A));
      assert_eq!(read_shared_str(row.add(0x88)), Some("Search Image"));
      assert_eq!(row.add(0x100).cast::<usize>().read(), 0);
      let rc = item.add(0x20).cast::<*mut u8>().read();
      let vtable = item.add(0x28).cast::<*const HostedSubmenuFnVtable>().read();
      let null = std::ptr::null_mut();

      let opened = ((*vtable).call)(rc.add(16), null, null);
      let base = opened.as_ptr();
      assert_eq!(read_shared_str(base.add(0x58)), Some("phencord-submenu"));
      assert_eq!(
         (*base.add(0x70), base.add(0x20).cast::<usize>().read()),
         (0xFF, 8)
      );
      let (cap_in, items, len) = (
         base.cast::<usize>().read(),
         base.add(8).cast::<*mut u8>().read(),
         base.add(0x10).cast::<usize>().read(),
      );
      assert_eq!((cap_in, len, registry::pending_slot_count()), (2, 2, 2));
      for (at, label) in ["Google", "Yandex"].into_iter().enumerate() {
         let item = items.add(at * MAX_HOSTED_ITEM_SIZE);
         assert_eq!(item.add(0x20).cast::<usize>().read(), 0);
         let row = item.add(0x40).cast::<*mut u8>().read();
         assert_eq!(read_shared_str(row.add(0x88)), Some(label));
         let click = row.add(0x100).cast::<*mut u8>().read();
         let click_vt = row.add(0x108).cast::<*const HostedActionFnVtable>().read();
         ((*click_vt).call)(click.add(16), std::ptr::null(), null, null);
         assert_eq!(clicked.load(Ordering::SeqCst), at + 1);
         drop_owned_shared_string(row.add(0x70));
         drop_owned_shared_string(row.add(0x88));
         release_local_action_rc(click);
         test_discord_dealloc(row, ROW_DATA_SIZE, 8);
      }
      test_discord_dealloc(items, cap_in * MAX_HOSTED_ITEM_SIZE, 8);
      assert_eq!(registry::pending_slot_count(), 0);

      drop_owned_shared_string(row.add(0x70));
      drop_owned_shared_string(row.add(0x88));
      release_local_rc(rc, submenu_drop);
      test_discord_dealloc(row, ROW_DATA_SIZE, 8);
      test_discord_dealloc(item, cap * MAX_HOSTED_ITEM_SIZE, 8);
   }
   assert_eq!(submenu::live_count(), 0);
   assert_eq!(LIVE_TEST_ALLOCS.load(Ordering::SeqCst), 0);
}

#[cfg(windows)]
#[test]
fn the_link_of_the_image_is_read_from_the_closure_of_its_row() {
   #[repr(C)]
   struct Closure {
      count:  [usize; 2],
      window: [usize; 4],
      text:   [usize; 3],
      link:   [usize; 3],
   }
   #[repr(C)]
   struct Wrapper {
      count: [usize; 2],
      kind:  usize,
      inner: (usize, usize),
   }
   fn words(s: &str) -> [usize; 3] {
      [s.len(), s.as_ptr() as usize, s.len()]
   }
   static VTABLES: [[usize; 6]; 2] = [[0, size_of::<Closure>() - 16, 8, 0, 0, 0], [
      0,
      size_of::<Wrapper>() - 16,
      8,
      0,
      0,
      0,
   ]];
   let url = "https://cdn.discordapp.com/attachments/1/2/a.png?ex=1&is=2";
   let mut closure = Closure {
      count:  [1, 1],
      window: [3, 0xDEAD_0000, usize::MAX, 0x10],
      text:   words("not a link"),
      link:   words(url),
   };
   let [vt_closure, vt_wrapper] = [0, 1].map(|i| (&raw const VTABLES[i]) as usize);
   let at = (&raw const closure) as usize;
   // SAFETY: the closures and vtables live until the end of the test.
   let read = |rc, vt| unsafe { image_url::owned_by_closure(rc, vt) };
   assert_eq!(read(at, vt_closure).as_deref(), Some(url));
   let wrapper = Wrapper {
      count: [1, 1],
      kind:  1,
      inner: (at, vt_closure),
   };
   let outer = (&raw const wrapper) as usize;
   assert_eq!(read(outer, vt_wrapper).as_deref(), Some(url));
   assert_eq!(read(0x20_0000, 0x30_0000), None);
   closure.link = words("https://a b");
   assert_eq!(read((&raw const closure) as usize, vt_closure), None);
}
