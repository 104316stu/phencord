//! Focused regression tests for label deduplication, hosted-menu cap guards,
//! target staleness and locale independence, search-policy gating, RAII unwind
//! cleanup, and live ARM64 motion ABI.

use std::{
   collections::HashSet,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::{
      Arc,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
};

use super::{
   extras::{
      SEARCH_INCLUDE_NSFW_OFF,
      SEARCH_SORT_OFF,
      SearchQueryRestoreGuard,
      apply_search_query_policy,
   },
   layout::{
      AppMenuItemBuf,
      HOSTED_ITEM_SIZE,
      ROW_DATA_SIZE,
      build_app_api_menu_item,
      drop_owned_shared_string,
      release_local_action_rc,
   },
   pipeline2::{
      classify_hosted_menu,
      inject_into_hosted_menu,
   },
   register_contributor,
   registry,
   requested_hook_mask_for_tests,
   set_search_query_policy,
   targets::{
      AppMenuSummary,
      classify_app_menu,
      expire_expr_picker_for_tests,
      expire_guild_target_for_tests,
      inspect_app_items,
      parse_expression_snowflake_from_url,
      record_channel_target,
      record_expr_picker_meta,
      record_guild_target,
      record_msg_target,
      record_role_target,
      record_search_target,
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
      MenuTarget,
      SearchQueryPolicy,
      SearchSortMode,
   },
};

#[test]
fn pipeline1_label_dedup_skips_native_auto_id_items() {
   let _g = MenuTestGuard::new();
   registry::set_active_override_for_tests("dedup_p1", Some(true));

   register_contributor(
      "dedup_p1",
      &[MenuKind::SearchResult],
      Arc::new(|_| {
         vec![
            MenuItemSpec::new("phencord-copy-link", "Copy Message Link", None, |_| {}),
            MenuItemSpec::new("phencord-copy-msg-id", "  copy message id ", None, |_| {}),
            MenuItemSpec::new("phencord-copy-author-id", "COPY AUTHOR ID", None, |_| {}),
            MenuItemSpec::new("phencord-jump", "Jump to Message", None, |_| {}),
         ]
      }),
   );

   // Native SearchResult items have `id = None` (0xFF at +0xC8) and visible
   // labels at +0xB0.
   let mut native = [AppMenuItemBuf::zeroed(); 3];
   let labels = [
      SharedString::from_static("Copy Message Link"),
      SharedString::from_static("Copy Message ID"),
      SharedString::from_static("Copy Author ID"),
   ];
   // SAFETY: each `AppMenuItemBuf` is 8-byte aligned and `0x210` bytes.
   let sum = unsafe {
      for (slot, lbl) in native.iter_mut().zip(labels.iter()) {
         let p = slot.as_mut_ptr();
         p.cast::<u64>().write(2); // MenuItem::Action
         std::ptr::copy_nonoverlapping((lbl as *const SharedString).cast::<u8>(), p.add(0xB0), 24);
         *p.add(0xC8) = 0xFF; // id = None
      }
      inspect_app_items(native.as_ptr().cast::<u8>(), native.len())
   };
   assert!(!sum.has_named_item_ids);
   assert!(sum.existing_ids.is_empty());
   assert!(sum.existing_labels.contains("copy message link"));
   assert!(sum.existing_labels.contains("copy message id"));
   assert!(sum.existing_labels.contains("copy author id"));

   let target = MenuTarget::new(MenuKind::SearchResult);
   let prepared =
      registry::collect_prepared_items(&target, &sum.existing_ids, &sum.existing_labels);
   let ids: Vec<&str> = prepared.iter().map(|i| i.id.as_str()).collect();
   assert_eq!(ids, vec!["phencord-jump"]);
}

#[test]
fn pipeline2_deduplicates_native_labels_and_rejects_oversized_menus() {
   let _g = MenuTestGuard::new();
   registry::set_active_override_for_tests("dedup_p2", Some(true));

   register_contributor(
      "dedup_p2",
      &[MenuKind::User],
      Arc::new(|_| {
         vec![
            MenuItemSpec::new("phencord-copy-id", "Copy User ID", None, |_| {}),
            MenuItemSpec::new("phencord-view-raw", "View Raw", None, |_| {}),
         ]
      }),
   );

   // 1. Oversized menu (`len = 129 > 128`) must bail out immediately without
   //    appending.
   let mut big_menu = HostedMenuBuf::zeroed();
   let mid = SharedString::from_static("member-menu-777888");
   // SAFETY: `big_menu` is 8-byte aligned (`0xB0` bytes).
   unsafe {
      big_menu.as_mut_ptr().cast::<usize>().write(200);
      big_menu.as_mut_ptr().add(8).cast::<usize>().write(0x100000);
      big_menu.as_mut_ptr().add(0x10).cast::<usize>().write(129);
      std::ptr::copy_nonoverlapping(
         (&raw const mid).cast::<u8>(),
         big_menu.as_mut_ptr().add(0x58),
         24,
      );
      assert_eq!(inject_into_hosted_menu(big_menu.as_mut_ptr()), 0);
      assert_eq!(big_menu.as_ptr().add(0x10).cast::<usize>().read(), 129);
   }

   // 2. Native Pipeline 2 row with `id = ""` and label `"Copy User ID"`
   //    suppresses duplicate.
   let mut menu = HostedMenuBuf::zeroed();
   // SAFETY: `menu` and Discord-heap buffers follow exact
   // `Menu`/`HostedMenuItem`/`RowData` layouts.
   unsafe {
      let items_buf = test_discord_alloc(2 * HOSTED_ITEM_SIZE, 8);
      std::ptr::write_bytes(items_buf, 0, 2 * HOSTED_ITEM_SIZE);
      let native_row = test_discord_alloc(ROW_DATA_SIZE, 8);
      std::ptr::write_bytes(native_row, 0, ROW_DATA_SIZE);
      let native_lbl = SharedString::from_static("Copy User ID");
      *native_row.add(0x70) = 0xFF; // empty/no id
      std::ptr::copy_nonoverlapping(
         (&raw const native_lbl).cast::<u8>(),
         native_row.add(0x88),
         24,
      );
      *items_buf.add(0x30) = 0x1A; // Row
      items_buf.add(0x38).cast::<*mut u8>().write(native_row);

      menu.as_mut_ptr().cast::<usize>().write(2);
      menu.as_mut_ptr().add(8).cast::<*mut u8>().write(items_buf);
      menu.as_mut_ptr().add(0x10).cast::<usize>().write(1);
      std::ptr::copy_nonoverlapping(
         (&raw const mid).cast::<u8>(),
         menu.as_mut_ptr().add(0x58),
         24,
      );

      assert_eq!(inject_into_hosted_menu(menu.as_mut_ptr()), 1);
      assert_eq!(menu.as_ptr().add(0x10).cast::<usize>().read(), 2);

      let ptr = menu.as_ptr().add(8).cast::<*mut u8>().read();
      let cap = menu.as_ptr().cast::<usize>().read();
      let injected_row = ptr.add(HOSTED_ITEM_SIZE + 0x38).cast::<*mut u8>().read();
      drop_owned_shared_string(injected_row.add(0x70));
      drop_owned_shared_string(injected_row.add(0x88));
      release_local_action_rc(injected_row.add(0x100).cast::<*mut u8>().read());
      test_discord_dealloc(injected_row, ROW_DATA_SIZE, 8);
      test_discord_dealloc(native_row, ROW_DATA_SIZE, 8);
      test_discord_dealloc(ptr, cap * HOSTED_ITEM_SIZE, 8);
   }
   assert_eq!(LIVE_TEST_ALLOCS.load(Ordering::SeqCst), 0);
}

#[test]
fn member_menu_prefix_and_explicit_nsfw_flag_are_handled_accurately() {
   let _g = MenuTestGuard::new();

   // `member-menu-<uid>` must classify as `MenuKind::User` with parsed
   // `user_id` and cached `active_guild_id`.
   let _act_g = crate::actions::tests::ACTIONS_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   crate::actions::reset_active_channel_for_tests();
   let member = classify_hosted_menu("member-menu-777888", &HashSet::new()).expect("member menu");
   assert_eq!(member.kind, MenuKind::User);
   assert_eq!(member.user_id, Some(777888));
   assert_eq!(member.guild_id, None);
   assert_eq!(member.menu_id.as_deref(), Some("member-menu-777888"));

   crate::actions::record_active_location_for_tests(Some(1), Some(Some(987_654_321_098_765_432)));
   let member_in_guild =
      classify_hosted_menu("member-menu-777888", &HashSet::new()).expect("member menu");
   assert_eq!(member_in_guild.kind, MenuKind::User);
   assert_eq!(member_in_guild.user_id, Some(777888));
   assert_eq!(member_in_guild.guild_id, Some(987_654_321_098_765_432));

   // The same person in a voice channel of the channel list.
   let in_voice = classify_hosted_menu("vu-menu-777888", &HashSet::new()).expect("voice menu");
   assert_eq!(
      (in_voice.kind, in_voice.user_id),
      (MenuKind::User, Some(777888))
   );
   assert_eq!(in_voice.guild_id, Some(987_654_321_098_765_432));

   // `2.0.102170` calls the menus of members `user-menu-<uid>` as well. In
   // direct messages no server is open.
   let user_menu = || classify_hosted_menu("user-menu-777888", &HashSet::new()).expect("user menu");
   assert_eq!(user_menu().kind, MenuKind::User);
   assert_eq!(user_menu().user_id, Some(777888));
   assert_eq!(user_menu().guild_id, Some(987_654_321_098_765_432));
   crate::actions::reset_active_channel_for_tests();
   assert_eq!(user_menu().guild_id, None);

   // Explicit `orig_nsfw` (`0` = Some(false), `1` = Some(true)) must NOT be
   // overwritten; only `2` (`None`) accepts the plugin's default `include_nsfw`
   // policy.
   let policy_include = SearchQueryPolicy {
      include_nsfw: Some(true),
      sort:         SearchSortMode::Default,
   };
   let policy_exclude = SearchQueryPolicy {
      include_nsfw: Some(false),
      sort:         SearchSortMode::Default,
   };
   let mut query = [0u8; 0x160];
   // SAFETY: `query` has `0x160` bytes covering `+0x140..+0x148`.
   unsafe {
      query[SEARCH_INCLUDE_NSFW_OFF] = 0; // explicit Some(false)
      let saved0 = apply_search_query_policy(query.as_mut_ptr(), policy_include);
      assert_eq!(saved0.1, 0);
      assert_eq!(query[SEARCH_INCLUDE_NSFW_OFF], 0);

      query[SEARCH_INCLUDE_NSFW_OFF] = 1; // explicit Some(true)
      let saved1 = apply_search_query_policy(query.as_mut_ptr(), policy_exclude);
      assert_eq!(saved1.1, 1);
      assert_eq!(query[SEARCH_INCLUDE_NSFW_OFF], 1);

      query[SEARCH_INCLUDE_NSFW_OFF] = 2; // unset None
      let saved2 = apply_search_query_policy(query.as_mut_ptr(), policy_include);
      assert_eq!(saved2.1, 2);
      assert_eq!(query[SEARCH_INCLUDE_NSFW_OFF], 1);
   }
}

/// A search the way Discord keeps it, with every kind of value it has.
#[derive(Clone, Default)]
struct Search {
   text:     Option<&'static str>,
   /// By the place of their list in the query.
   ids:      Vec<(usize, Vec<u64>)>,
   texts:    Vec<(usize, Vec<&'static str>)>,
   pinned:   Vec<bool>,
   dates:    [Option<u64>; 2],
   everyone: Option<bool>,
   page:     u32,
}

impl Search {
   /// What Discord is asked for when it wants `sort`. Every request has a copy
   /// of the search of its own, and what is not set holds leftovers.
   fn asked(&self, sort: u8) -> u8 {
      static LEFTOVER: AtomicU64 = AtomicU64::new(0x5555);
      let leftover = LEFTOVER.fetch_add(0x1_0001, Ordering::Relaxed);
      let string = |text: &str| -> [u64; 3] {
         let text = Vec::leak(text.as_bytes().to_vec());
         [text.len() as u64, text.as_ptr() as u64, text.len() as u64]
      };
      let mut query = [0u64; 0x160 / 8];
      for (at, date) in [0x00, 0x10].into_iter().zip(self.dates) {
         let words = date.map_or([0x5555_5500, leftover], |id| [0x5555_5501, id]);
         query[at / 8..][..2].copy_from_slice(&words);
      }
      for (at, ids) in &self.ids {
         let ids = Vec::leak(ids.clone());
         let words = [ids.len() as u64 + 4, ids.as_ptr() as u64, ids.len() as u64];
         query[at / 8..][..3].copy_from_slice(&words);
      }
      for (at, texts) in &self.texts {
         let texts = Vec::leak(texts.iter().map(|text| string(text)).collect());
         let words = [
            texts.len() as u64,
            texts.as_ptr() as u64,
            texts.len() as u64,
         ];
         query[at / 8..][..3].copy_from_slice(&words);
      }
      let pinned = Vec::leak(self.pinned.clone());
      let words = [
         pinned.len() as u64,
         pinned.as_ptr() as u64,
         pinned.len() as u64,
      ];
      query[0xC8 / 8..][..3].copy_from_slice(&words);
      let text = match self.text {
         Some(text) => string(text),
         None => {
            [
               u64::MAX,
               string(&format!("old {leftover}"))[1],
               leftover % 5 + 4,
            ]
         },
      };
      query[0x128 / 8..][..3].copy_from_slice(&text);
      let query = query.as_mut_ptr().cast::<u8>();
      let policy = SearchQueryPolicy {
         include_nsfw: None,
         sort:         SearchSortMode::Oldest,
      };
      // SAFETY: `query` has `0x160` bytes, and what it points to is leaked.
      unsafe {
         query.add(0x140).cast::<u32>().write(self.page * 25);
         query.add(0x145).write(self.everyone.map_or(2, u8::from));
         query.add(SEARCH_SORT_OFF).write(sort);
         assert_eq!(apply_search_query_policy(query, policy).0, sort);
         query.add(SEARCH_SORT_OFF).read()
      }
   }
}

const NEWEST: u8 = 0;
const OLDEST: u8 = 1;
const RELEVANT: u8 = 2;

#[test]
fn an_order_picked_by_hand_stays_for_this_search() {
   let _g = MenuTestGuard::new();
   let search = Search {
      text: Some("cabin"),
      ids: vec![(0x20, vec![10, 11]), (0xB0, vec![30])],
      texts: vec![(0x80, vec!["link", "image"]), (0xF8, vec!["png"])],
      pinned: vec![true],
      dates: [Some(1), None],
      everyone: Some(true),
      ..Search::default()
   };
   let on_page = |page| {
      Search {
         page,
         ..search.clone()
      }
   };
   // Every page of a new search.
   for page in [0, 1, 0] {
      assert_eq!(on_page(page).asked(NEWEST), OLDEST);
   }
   assert_eq!(on_page(0).asked(RELEVANT), RELEVANT);
   // Back to the newest ones by hand, and through the pages.
   for page in [0, 1, 2, 399, 0] {
      assert_eq!(on_page(page).asked(NEWEST), NEWEST, "page {page}");
   }
}

#[test]
fn an_order_picked_by_hand_ends_when_another_search_begins() {
   let _g = MenuTestGuard::new();
   let from = |person| {
      Search {
         ids: vec![(0x20, vec![person])],
         ..Search::default()
      }
   };
   assert_eq!(from(10).asked(RELEVANT), RELEVANT);
   assert_eq!(from(20).asked(NEWEST), OLDEST);
   assert_eq!(from(10).asked(NEWEST), OLDEST);
}

/// A later Discord may keep a search in another way.
#[test]
fn what_cannot_be_a_search_is_not_followed() {
   let _g = MenuTestGuard::new();
   let policy = SearchQueryPolicy {
      include_nsfw: None,
      sort:         SearchSortMode::Oldest,
   };
   let is_not_followed = |mut query: [u8; 0x160]| {
      query[SEARCH_SORT_OFF] = NEWEST;
      // SAFETY: `query` has `0x160` bytes.
      unsafe { apply_search_query_policy(query.as_mut_ptr(), policy) };
      assert_eq!(query[SEARCH_SORT_OFF], OLDEST);
   };
   for fill in [0x01, 0x10, 0x55, 0xFF] {
      is_not_followed([fill; 0x160]);
   }
   // Where the lists are now: an address for the size of one, and addresses at
   // which nothing is.
   let text_nowhere = [5u64, 0x3333_0000_0000, 5];
   let address = text_nowhere.as_ptr() as u64;
   let id = 1_400_000_000_000_000_000;
   for list in [
      [address, address, 1],
      [5, 1, 5],
      [5, 8, 5],
      [8, 0xFFF8, 5],
      [1, id, 1],
   ] {
      let mut query = [0; 0x160];
      let words = list.into_iter().cycle();
      for (at, word) in query[0x20..].as_chunks_mut().0.iter_mut().zip(words) {
         *at = u64::to_ne_bytes(word);
      }
      is_not_followed(query);
   }
}

#[test]
fn an_order_picked_by_hand_is_not_for_another_search() {
   let _g = MenuTestGuard::new();
   let ids = |at: usize, ids: &[u64]| {
      Search {
         ids: vec![(at, ids.to_vec())],
         ..Search::default()
      }
   };
   let texts = |at: usize, texts: &[&'static str]| {
      Search {
         texts: vec![(at, texts.to_vec())],
         ..Search::default()
      }
   };
   let text = |text| {
      Search {
         text: Some(text),
         ..Search::default()
      }
   };
   let mut searches = vec![
      Search::default(),
      text("cabin"),
      text("tents"),
      Search {
         ids: vec![(0x20, vec![10])],
         ..text("cabin")
      },
      // Two values are not one that looks like both.
      texts(0x110, &["a", "bc"]),
      texts(0x110, &["ab", "c"]),
   ];
   // From, mentions, answers to, roles and in.
   for at in [0x20, 0x38, 0x50, 0x68, 0xB0] {
      searches.extend([ids(at, &[10]), ids(at, &[20]), ids(at, &[10, 20])]);
   }
   // Has, kind of author, link, kind and name of a file.
   for at in [0x80, 0x98, 0xE0, 0xF8, 0x110] {
      searches.extend([texts(at, &["link"]), texts(at, &["file"])]);
   }
   for (pinned, everyone, dates) in [
      (vec![true], None, [None; 2]),
      (vec![false], None, [None; 2]),
      (vec![], Some(true), [None; 2]),
      (vec![], Some(false), [None; 2]),
      (vec![], None, [Some(10), None]),
      (vec![], None, [Some(20), None]),
      (vec![], None, [None, Some(10)]),
   ] {
      searches.push(Search {
         pinned,
         dates,
         everyone,
         ..Search::default()
      });
   }
   for (i, picked) in searches.iter().enumerate() {
      for (k, other) in searches.iter().enumerate() {
         assert_eq!(picked.asked(RELEVANT), RELEVANT);
         let expected = if i == k { NEWEST } else { OLDEST };
         assert_eq!(other.asked(NEWEST), expected, "picked {i}, then {k}");
      }
   }
}

#[test]
fn inactive_search_policy_requests_zero_hooks_and_clears_fast_flag() {
   let _g = MenuTestGuard::new();

   // Default (inactive) policy must not set `has_search_policy()` or request
   // hooks.
   set_search_query_policy("betterSearch", Some(SearchQueryPolicy::default()));
   assert!(!registry::has_search_policy());
   assert_eq!(requested_hook_mask_for_tests(), 0);

   // Activating sets both; resetting back to default clears
   // `has_search_policy()`.
   set_search_query_policy(
      "betterSearch",
      Some(SearchQueryPolicy {
         include_nsfw: None,
         sort:         SearchSortMode::Oldest,
      }),
   );
   assert!(registry::has_search_policy());
   set_search_query_policy("betterSearch", Some(SearchQueryPolicy::default()));
   assert!(!registry::has_search_policy());
}

#[test]
fn targets_enforce_freshness_superseded_sequence_and_locale_independence() {
   let _g = MenuTestGuard::new();

   // 1. Expired guild capture does not leak a stale guild ID into a later Guild
   //    menu.
   record_guild_target(9001);
   expire_guild_target_for_tests();
   let guild_sum = AppMenuSummary {
      has_guild_action: true,
      has_named_item_ids: true,
      ..AppMenuSummary::default()
   };
   let guild_targets = classify_app_menu(&guild_sum, 4);
   assert_eq!(guild_targets.len(), 1);
   assert_eq!(guild_targets[0].guild_id, None);

   // 2. Role target superseded by a later Message target must NOT match as
   //    Role.
   record_role_target(4444);
   record_msg_target(1, 2, 3);
   assert!(classify_app_menu(&AppMenuSummary::default(), 1).is_empty());

   // 3. Non-English Role, SearchResult, and Channel menus classify cleanly
   //    without English strings.
   record_role_target(8888);
   let mut ru_role = AppMenuSummary::default();
   ru_role
      .existing_labels
      .insert("скопировать id роли".to_owned());
   let got_role = classify_app_menu(&ru_role, 1);
   assert_eq!(got_role.len(), 1);
   assert_eq!(got_role[0].kind, MenuKind::Role);
   assert_eq!(got_role[0].role_id, Some(8888));

   record_search_target(101, 202, 303, 404);
   let mut ja_search = AppMenuSummary::default();
   ja_search
      .existing_labels
      .insert("メッセージリンクをコピー".to_owned());
   let got_search = classify_app_menu(&ja_search, 3);
   assert_eq!(got_search.len(), 1);
   assert_eq!(got_search[0].kind, MenuKind::SearchResult);
   assert_eq!(got_search[0].message_id, Some(101));

   record_channel_target(7070);
   let mut de_chan = AppMenuSummary::default();
   de_chan
      .existing_labels
      .insert("als gelesen markieren".to_owned());
   let got_chan = classify_app_menu(&de_chan, 6);
   assert_eq!(got_chan.len(), 1);
   assert_eq!(got_chan[0].kind, MenuKind::Channel);
   assert_eq!(got_chan[0].channel_id, Some(7070));
}

#[test]
fn targets_leave_unverified_guild_and_media_url_none() {
   let _g = MenuTestGuard::new();

   // A guild menu capture must NOT leak into subsequent Role, Channel, or
   // Message targets because right-clicking a guild icon does not change the
   // active guild.
   record_guild_target(500);
   let guild = classify_app_menu(
      &AppMenuSummary {
         has_guild_action: true,
         has_named_item_ids: true,
         ..AppMenuSummary::default()
      },
      4,
   );
   assert_eq!(guild[0].kind, MenuKind::Guild);
   assert_eq!(guild[0].guild_id, Some(500));

   record_role_target(8888);
   let role = classify_app_menu(&AppMenuSummary::default(), 1);
   assert_eq!(role[0].kind, MenuKind::Role);
   assert_eq!(role[0].guild_id, None);

   record_channel_target(7070);
   let chan = classify_app_menu(&AppMenuSummary::default(), 6);
   assert_eq!(chan[0].kind, MenuKind::Channel);
   assert_eq!(chan[0].guild_id, None);

   record_msg_target(11, 22, 33);
   let img_sum = AppMenuSummary {
      has_msg_action: true,
      has_chat_image_action: true,
      has_named_item_ids: true,
      ..AppMenuSummary::default()
   };
   let targets = classify_app_menu(&img_sum, 2);
   assert_eq!(targets[0].kind, MenuKind::Message);
   assert_eq!(targets[0].guild_id, None);
   assert_eq!(targets[0].url, None);
   assert_eq!(targets[1].kind, MenuKind::ChatImage);
   assert_eq!(targets[1].guild_id, None);
   assert_eq!(targets[1].url, None);

   let mv = classify_hosted_menu("media-viewer-more", &HashSet::new()).unwrap();
   assert_eq!(mv.kind, MenuKind::MediaViewer);
   assert_eq!(mv.url, None);
   let mv_img = classify_hosted_menu("image-context", &HashSet::new()).unwrap();
   assert_eq!(mv_img.kind, MenuKind::MediaViewer);
   assert_eq!(mv_img.url, None);

   record_search_target(101, 202, 303, 404);
   let search = classify_app_menu(&AppMenuSummary::default(), 3);
   assert_eq!(search[0].kind, MenuKind::SearchResult);
   assert_eq!(search[0].guild_id, Some(303));
}

#[test]
fn raii_guards_release_allocations_and_restore_search_bytes_on_unwind() {
   let _g = MenuTestGuard::new();
   registry::set_active_override_for_tests("unwind_test", Some(true));

   // 1. `BuiltAppMenuItem` frees `Arc<str>` + `RcBox` + callback slot if `orig`
   //    unwinds.
   register_contributor(
      "unwind_test",
      &[MenuKind::Role],
      Arc::new(|_| {
         vec![MenuItemSpec::new(
            "phencord-unwind-id-exceeding-23-bytes",
            "Phencord Unwind Label Exceeding 23 Bytes",
            None,
            |_| {},
         )]
      }),
   );
   let mut target = MenuTarget::new(MenuKind::Role);
   target.role_id = Some(99);
   let prep = registry::collect_prepared_items(&target, &HashSet::new(), &HashSet::new());
   let res = panic::catch_unwind(AssertUnwindSafe(|| {
      let _built = build_app_api_menu_item(&prep[0]).expect("build item");
      assert_eq!(LIVE_TEST_ALLOCS.load(Ordering::SeqCst), 3);
      panic!("simulated C-unwind");
   }));
   assert!(res.is_err());
   assert_eq!(LIVE_TEST_ALLOCS.load(Ordering::SeqCst), 0);
   assert_eq!(registry::pending_slot_count(), 0);

   // 2. `SearchQueryRestoreGuard` restores original bytes if serializer
   //    unwinds.
   let mut query = [0u8; 0x160];
   query[SEARCH_SORT_OFF] = 0;
   query[SEARCH_INCLUDE_NSFW_OFF] = 2;
   let policy = SearchQueryPolicy {
      include_nsfw: Some(true),
      sort:         SearchSortMode::Oldest,
   };
   let res2 = panic::catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: `query` stays live until after `catch_unwind`.
      let _guard = unsafe {
         let saved = apply_search_query_policy(query.as_mut_ptr(), policy);
         SearchQueryRestoreGuard::new(query.as_mut_ptr(), saved)
      };
      assert_eq!(query[SEARCH_SORT_OFF], 1);
      assert_eq!(query[SEARCH_INCLUDE_NSFW_OFF], 1);
      panic!("simulated serializer unwind");
   }));
   assert!(res2.is_err());
   assert_eq!(query[SEARCH_SORT_OFF], 0);
   assert_eq!(query[SEARCH_INCLUDE_NSFW_OFF], 2);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn arm64_motion_detour_abi_matches_explicit_x0_out_and_s0_progress() {
   use std::sync::atomic::AtomicUsize;

   use phencord_hook::InlineHook;

   use crate::test_hooks::retry_busy;

   static ORIG_ENTER: AtomicUsize = AtomicUsize::new(0);
   static ORIG_EXIT: AtomicUsize = AtomicUsize::new(0);
   static SEEN_ENTER_APP: AtomicUsize = AtomicUsize::new(0);
   static SEEN_EXIT_PROGRESS_BITS: AtomicUsize = AtomicUsize::new(0);

   #[inline(never)]
   extern "C" fn fake_motion_enter(
      out: *mut u8,
      a1: usize,
      a2: usize,
      kind: u8,
      a4: u8,
      a5: u8,
      elem: *const u8,
      win: usize,
      app: usize,
   ) {
      SEEN_ENTER_APP.store(
         app ^ win ^ a1 ^ a2 ^ (a4 as usize) ^ (a5 as usize),
         Ordering::SeqCst,
      );
      // SAFETY: test buffers `out` and `elem` are 32-byte aligned arrays.
      unsafe {
         std::ptr::copy_nonoverlapping(elem, out, 32);
         *out = kind;
      }
   }

   #[inline(never)]
   extern "C" fn fake_motion_exit(
      out: *mut u8,
      a1: usize,
      a2: usize,
      kind: u8,
      progress: f32,
      b1: u8,
      b2: u8,
      elem: *const u8,
   ) {
      SEEN_EXIT_PROGRESS_BITS.store(
         (progress.to_bits() as usize) ^ a1 ^ a2 ^ (b1 as usize) ^ (b2 as usize),
         Ordering::SeqCst,
      );
      // SAFETY: test buffers `out` and `elem` are 32-byte aligned arrays.
      unsafe {
         std::ptr::copy_nonoverlapping(elem, out, 32);
         *out = kind;
      }
   }

   #[allow(clippy::too_many_arguments)]
   unsafe extern "C-unwind" fn enter_detour(
      out: *mut u8,
      a1: usize,
      a2: usize,
      kind: u8,
      a4: u8,
      a5: u8,
      elem: *const u8,
      win: usize,
      app: usize,
   ) {
      let eff = super::extras::effective_motion_kind(kind);
      type FnTy =
         unsafe extern "C-unwind" fn(*mut u8, usize, usize, u8, u8, u8, *const u8, usize, usize);
      // SAFETY: `ORIG_ENTER` holds the trampoline published by `attach_into`.
      unsafe {
         let orig: FnTy = std::mem::transmute(ORIG_ENTER.load(Ordering::Acquire));
         orig(out, a1, a2, eff, a4, a5, elem, win, app);
      }
   }

   #[allow(clippy::too_many_arguments)]
   unsafe extern "C-unwind" fn exit_detour(
      out: *mut u8,
      a1: usize,
      a2: usize,
      kind: u8,
      progress: f32,
      b1: u8,
      b2: u8,
      elem: *const u8,
   ) {
      let eff = super::extras::effective_motion_kind(kind);
      type FnTy = unsafe extern "C-unwind" fn(*mut u8, usize, usize, u8, f32, u8, u8, *const u8);
      // SAFETY: `ORIG_EXIT` holds the trampoline published by `attach_into`.
      unsafe {
         let orig: FnTy = std::mem::transmute(ORIG_EXIT.load(Ordering::Acquire));
         orig(out, a1, a2, eff, progress, b1, b2, elem);
      }
   }

   let _g = MenuTestGuard::new();
   super::set_motion_fade_disabled("betterSettings", true);

   // SAFETY: attaching temporary detours to local `#[inline(never)]` functions
   // for ABI proof.
   let _h_enter = retry_busy(|| unsafe {
      InlineHook::attach_into(
         fake_motion_enter as *const () as usize,
         enter_detour as *const () as usize,
         &ORIG_ENTER,
      )
   })
   .expect("attach fake_motion_enter");
   // SAFETY: attaching temporary detour to local `#[inline(never)]` function.
   let _h_exit = retry_busy(|| unsafe {
      InlineHook::attach_into(
         fake_motion_exit as *const () as usize,
         exit_detour as *const () as usize,
         &ORIG_EXIT,
      )
   })
   .expect("attach fake_motion_exit");

   let elem = [0x5Au8; 32];
   let mut out_enter = [0u8; 32];
   fake_motion_enter(
      out_enter.as_mut_ptr(),
      0x11,
      0x22,
      2,
      0x03,
      0x04,
      elem.as_ptr(),
      0x7777,
      0x8888,
   );
   assert_eq!(out_enter[0], 0);
   assert_eq!(&out_enter[1..], &elem[1..]);
   assert_eq!(
      SEEN_ENTER_APP.load(Ordering::SeqCst),
      0x8888 ^ 0x7777 ^ 0x11 ^ 0x22 ^ 0x03 ^ 0x04
   );

   let mut out_exit = [0u8; 32];
   let prog = 0.625f32;
   fake_motion_exit(
      out_exit.as_mut_ptr(),
      0x33,
      0x44,
      2,
      prog,
      0x05,
      0x06,
      elem.as_ptr(),
   );
   assert_eq!(out_exit[0], 0);
   assert_eq!(&out_exit[1..], &elem[1..]);
   assert_eq!(
      SEEN_EXIT_PROGRESS_BITS.load(Ordering::SeqCst),
      (prog.to_bits() as usize) ^ 0x33 ^ 0x44 ^ 0x05 ^ 0x06
   );
}

#[test]
fn parse_expression_snowflake_accepts_only_strict_discord_cdn_urls() {
   assert_eq!(
      parse_expression_snowflake_from_url(
         "https://cdn.discordapp.com/emojis/123456789012345678.webp?size=96&quality=lossless"
      ),
      Some(123_456_789_012_345_678)
   );
   assert_eq!(
      parse_expression_snowflake_from_url(
         "https://MEDIA.DISCORDAPP.NET:443/stickers/987654321098765432.png?size=160"
      ),
      Some(987_654_321_098_765_432)
   );
   assert_eq!(
      parse_expression_snowflake_from_url(
         "https://cdn.discordapp.com/stickers/987654321098765432.json"
      ),
      Some(987_654_321_098_765_432)
   );

   for bad in [
      "http://cdn.discordapp.com/emojis/123456789012345678.png",
      "https://evil.example/emojis/123456789012345678.png",
      "https://cdn.discordapp.com.evil.example/emojis/123456789012345678.png",
      "https://user@cdn.discordapp.com/emojis/123456789012345678.png",
      "https://cdn.discordapp.com:8443/emojis/123456789012345678.png",
      "https://cdn.discordapp.com/attachments/123456789012345678/987654321098765432/a.png",
      "https://cdn.discordapp.com/emojis/../123456789012345678.png",
      "https://cdn.discordapp.com/emojis/123456789012345678.svg",
      "https://cdn.discordapp.com/emojis/123456789012345678.png#frag",
      "https://cdn.discordapp.com/emojis/12345.png",
      "https://cdn.discordapp.com/emojis/000000000000000000.png",
      "https://cdn.discordapp.com/emojis/sub/123456789012345678.png",
      "https://cdn.discordapp.com/emojis/123456789012345678.json",
   ] {
      assert_eq!(
         parse_expression_snowflake_from_url(bad),
         None,
         "expected None for {bad}"
      );
   }
}

#[test]
fn expr_picker_metadata_populates_url_and_id_without_dev_mode_and_guards_staleness() {
   let _g = MenuTestGuard::new();
   let _act_g = crate::actions::tests::ACTIONS_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   crate::actions::reset_active_channel_for_tests();
   let guild_id = 987_654_321_098_765_432u64;
   let no_dev_ids = HashSet::new();
   let emoji_url = "https://cdn.discordapp.com/emojis/123456789012345678.webp?size=96";

   // No metadata captured yet -> empty target.
   let empty = classify_hosted_menu("expression-picker", &no_dev_ids).expect("expr menu");
   assert_eq!(empty.kind, MenuKind::ExpressionPicker);
   assert_eq!(empty.guild_id, None);
   assert_eq!(empty.message_id, None);
   assert_eq!(empty.url, None);

   // Active guild ID is inherited by `expression-picker` targets.
   crate::actions::record_active_location_for_tests(Some(1), Some(Some(guild_id)));

   // Dev Mode OFF: URL populates both `url` and parsed snowflake `message_id`.
   record_expr_picker_meta(false, 0, None, Some(emoji_url.to_owned()));
   let off = classify_hosted_menu("expression-picker", &no_dev_ids).expect("expr menu");
   assert_eq!(off.guild_id, Some(guild_id));
   assert_eq!(off.message_id, Some(123_456_789_012_345_678));
   assert_eq!(off.url.as_deref(), Some(emoji_url));

   // Dev Mode ON with matching ID attaches URL; conflicting ID drops stale URL.
   let matching: HashSet<String> = ["devmode-copy-id-123456789012345678".to_owned()]
      .into_iter()
      .collect();
   let matched = classify_hosted_menu("expression-picker", &matching).expect("expr menu");
   assert_eq!(matched.guild_id, Some(guild_id));
   assert_eq!(matched.message_id, Some(123_456_789_012_345_678));
   assert_eq!(matched.url.as_deref(), Some(emoji_url));

   let conflicting: HashSet<String> = ["devmode-copy-id-999999999999999999".to_owned()]
      .into_iter()
      .collect();
   let mismatch = classify_hosted_menu("expression-picker", &conflicting).expect("expr menu");
   assert_eq!(mismatch.message_id, Some(999_999_999_999_999_999));
   assert_eq!(mismatch.url, None);

   // Dev Mode ON with unparsed meta URL (`meta_id == None`) must NOT pair
   // the unverified URL with the Dev Mode snowflake.
   record_expr_picker_meta(
      false,
      0,
      None,
      Some("https://example.invalid/unverified.png".to_owned()),
   );
   let unverified = classify_hosted_menu("expression-picker", &matching).expect("expr menu");
   assert_eq!(unverified.message_id, Some(123_456_789_012_345_678));
   assert_eq!(unverified.url, None);

   // Restore valid emoji URL before testing expiry.
   record_expr_picker_meta(false, 0, None, Some(emoji_url.to_owned()));
   // Expired metadata is ignored completely; cleared active location drops
   // guild.
   expire_expr_picker_for_tests();
   crate::actions::reset_active_channel_for_tests();
   let stale = classify_hosted_menu("expression-picker", &no_dev_ids).expect("expr menu");
   assert_eq!(stale.guild_id, None);
   assert_eq!(stale.message_id, None);
   assert_eq!(stale.url, None);
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
#[test]
fn read_opt_rust_string_respects_option_string_niches_and_bounds() {
   use super::pipeline2::read_opt_rust_string;

   #[repr(C)]
   struct RawOptString {
      cap: usize,
      ptr: *const u8,
      len: usize,
   }

   let sample = b"https://cdn.discordapp.com/emojis/123456789012345678.gif";
   let some_val = RawOptString {
      cap: sample.len(),
      ptr: sample.as_ptr(),
      len: sample.len(),
   };
   let none_max = RawOptString {
      cap: usize::MAX,
      ptr: sample.as_ptr(),
      len: sample.len(),
   };
   let none_niche2 = RawOptString {
      cap: usize::MAX - 1,
      ptr: sample.as_ptr(),
      len: sample.len(),
   };
   let bad_len = RawOptString {
      cap: 4,
      ptr: sample.as_ptr(),
      len: 8,
   };
   let empty = RawOptString {
      cap: 0,
      ptr: sample.as_ptr(),
      len: 0,
   };

   // SAFETY: all `RawOptString` values live on stack with valid UTF-8 backing
   // buffer `sample`.
   unsafe {
      assert_eq!(
         read_opt_rust_string((&raw const some_val).cast()),
         Some("https://cdn.discordapp.com/emojis/123456789012345678.gif")
      );
      assert_eq!(read_opt_rust_string((&raw const none_max).cast()), None);
      assert_eq!(read_opt_rust_string((&raw const none_niche2).cast()), None);
      assert_eq!(read_opt_rust_string((&raw const bad_len).cast()), None);
      assert_eq!(read_opt_rust_string((&raw const empty).cast()), None);
      assert_eq!(read_opt_rust_string(std::ptr::null()), None);
   }
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
#[test]
fn expr_picker_menu_detour_forwards_args_and_captures_metadata() {
   use std::sync::atomic::AtomicUsize;

   use phencord_hook::InlineHook;

   use super::{
      pipeline2::{
         expr_picker_menu_detour,
         orig_expr_picker_menu_slot,
      },
      targets::fresh_expr_picker_meta,
   };
   use crate::test_hooks::retry_busy;

   #[repr(C)]
   struct RawOptString {
      cap: usize,
      ptr: *const u8,
      len: usize,
   }

   #[repr(C, align(8))]
   struct ExprTargetBuf([u8; 0x68]);

   #[repr(C)]
   #[derive(Clone, Copy)]
   struct FakeExprMenu([u8; 0xB0]);

   struct ResetOrigSlot(&'static AtomicUsize);
   impl Drop for ResetOrigSlot {
      fn drop(&mut self) {
         self.0.store(0, Ordering::Release);
      }
   }

   static SEEN_TARGET: AtomicUsize = AtomicUsize::new(0);
   static SEEN_IMAGE_URL: AtomicUsize = AtomicUsize::new(0);
   static SEEN_CB_DATA: AtomicUsize = AtomicUsize::new(0);
   static SEEN_CB_VTABLE: AtomicUsize = AtomicUsize::new(0);

   #[inline(never)]
   extern "C" fn fake_expr_picker_menu(
      target: *const u8,
      image_url: *const u8,
      cb_data: usize,
      cb_vtable: usize,
   ) -> FakeExprMenu {
      let t = std::hint::black_box(target as usize);
      let u = std::hint::black_box(image_url as usize);
      let d = std::hint::black_box(cb_data);
      let v = std::hint::black_box(cb_vtable);
      SEEN_TARGET.store(t, Ordering::SeqCst);
      SEEN_IMAGE_URL.store(u, Ordering::SeqCst);
      SEEN_CB_DATA.store(d, Ordering::SeqCst);
      SEEN_CB_VTABLE.store(v, Ordering::SeqCst);
      let mut out = [0u8; 0xB0];
      out[0] = 0xA5;
      out[0xAF] = 0x5A;
      std::hint::black_box(FakeExprMenu(out))
   }

   let _g = MenuTestGuard::new();
   let slot = orig_expr_picker_menu_slot();
   slot.store(0, Ordering::Release);
   // Declared before `_hook` so `_hook` detaches before `slot` is cleared.
   let _reset_slot = ResetOrigSlot(slot);

   // SAFETY: attaching the real `expr_picker_menu_detour` to a local
   // `#[inline(never)]` `0xB0`-byte `sret` function to verify ABI forwarding
   // (`x8` on arm64, `rcx`/`[rsp+0x28]`/`rax` on Win64, `rdi`/`r8`/`rax` on
   // Linux x64) and metadata capture.
   let _hook = retry_busy(|| unsafe {
      InlineHook::attach_sret_into(
         fake_expr_picker_menu as *const () as usize,
         expr_picker_menu_detour as *const () as usize,
         slot,
      )
   })
   .expect("attach expr_picker_menu_detour");

   let id_bytes = b"123456789012345678";
   let decoy_bytes = b"https://cdn.discordapp.com/emojis/999999999999999999.png";
   let sticker_url = "https://cdn.discordapp.com/stickers/123456789012345678.webp?size=160";
   let emoji_url = "https://cdn.discordapp.com/emojis/223456789012345678.gif";

   let id_some = RawOptString {
      cap: id_bytes.len(),
      ptr: id_bytes.as_ptr(),
      len: id_bytes.len(),
   };
   let decoy_some = RawOptString {
      cap: decoy_bytes.len(),
      ptr: decoy_bytes.as_ptr(),
      len: decoy_bytes.len(),
   };
   let sticker_opt = RawOptString {
      cap: sticker_url.len(),
      ptr: sticker_url.as_ptr(),
      len: sticker_url.len(),
   };
   let emoji_opt = RawOptString {
      cap: emoji_url.len(),
      ptr: emoji_url.as_ptr(),
      len: emoji_url.len(),
   };

   let mut target = ExprTargetBuf([0u8; 0x68]);
   // SAFETY: `target` is 8-byte aligned and `0x68` bytes, matching
   // `ExprTarget` offsets (`+0x18`, `+0x48` decoy, `+0x60`, `+0x61`).
   unsafe {
      std::ptr::copy_nonoverlapping(
         (&raw const id_some).cast::<u8>(),
         target.0.as_mut_ptr().add(0x18),
         std::mem::size_of::<RawOptString>(),
      );
      std::ptr::copy_nonoverlapping(
         (&raw const decoy_some).cast::<u8>(),
         target.0.as_mut_ptr().add(0x48),
         std::mem::size_of::<RawOptString>(),
      );
      target.0[0x60] = 1; // is_sticker = true
      target.0[0x61] = 0; // fav_state = favorite
   }

   let cb_data = 0x1122_3344_5566_7788usize;
   let cb_vtable = 0xDEAD_BEEF_CAFE_BABEusize;
   // With no `ExpressionPicker` contributor active, detour must forward args
   // without recording metadata.
   let out0 = fake_expr_picker_menu(
      target.0.as_ptr(),
      (&raw const sticker_opt).cast(),
      cb_data,
      cb_vtable,
   );
   assert_eq!(out0.0[0], 0xA5);
   assert!(fresh_expr_picker_meta().is_none());

   // Register an active `ExpressionPicker` contributor so metadata capture
   // runs.
   registry::set_active_override_for_tests("expr_detour_test", Some(true));
   register_contributor(
      "expr_detour_test",
      &[MenuKind::ExpressionPicker],
      Arc::new(|_| Vec::new()),
   );

   let out1 = fake_expr_picker_menu(
      target.0.as_ptr(),
      (&raw const sticker_opt).cast(),
      cb_data,
      cb_vtable,
   );
   assert_eq!(out1.0[0], 0xA5);
   assert_eq!(out1.0[0xAF], 0x5A);
   assert_eq!(
      SEEN_TARGET.load(Ordering::SeqCst),
      target.0.as_ptr() as usize
   );
   assert_eq!(
      SEEN_IMAGE_URL.load(Ordering::SeqCst),
      (&raw const sticker_opt) as usize
   );
   assert_eq!(SEEN_CB_DATA.load(Ordering::SeqCst), cb_data);
   assert_eq!(SEEN_CB_VTABLE.load(Ordering::SeqCst), cb_vtable);

   let meta1 = fresh_expr_picker_meta().expect("captured sticker meta");
   assert!(meta1.is_sticker);
   assert_eq!(meta1.fav_state, 0);
   assert_eq!(meta1.id, Some(123_456_789_012_345_678));
   // Must read arg 3 (`image_url`), never the decoy at `target + 0x48`.
   assert_eq!(meta1.url.as_deref(), Some(sticker_url));

   // Second call: `target + 0x18` is `None` (`cap = usize::MAX`), so ID falls
   // back to parsing arg 3 `image_url`, while `target + 0x48` stays ignored.
   let id_none = RawOptString {
      cap: usize::MAX,
      ptr: decoy_bytes.as_ptr(),
      len: decoy_bytes.len(),
   };
   // SAFETY: `target` stays live and 8-byte aligned.
   unsafe {
      std::ptr::copy_nonoverlapping(
         (&raw const id_none).cast::<u8>(),
         target.0.as_mut_ptr().add(0x18),
         std::mem::size_of::<RawOptString>(),
      );
      target.0[0x60] = 0; // is_sticker = false
      target.0[0x61] = 1; // fav_state = unfavorite
   }

   let cb_data2 = 0x0102_0304_0506_0708usize;
   let cb_vtable2 = 0xFEDC_BA98_7654_3210usize;
   let out2 = fake_expr_picker_menu(
      target.0.as_ptr(),
      (&raw const emoji_opt).cast(),
      cb_data2,
      cb_vtable2,
   );
   assert_eq!(out2.0[0], 0xA5);
   assert_eq!(out2.0[0xAF], 0x5A);
   assert_eq!(
      SEEN_TARGET.load(Ordering::SeqCst),
      target.0.as_ptr() as usize
   );
   assert_eq!(
      SEEN_IMAGE_URL.load(Ordering::SeqCst),
      (&raw const emoji_opt) as usize
   );
   assert_eq!(SEEN_CB_DATA.load(Ordering::SeqCst), cb_data2);
   assert_eq!(SEEN_CB_VTABLE.load(Ordering::SeqCst), cb_vtable2);

   let meta2 = fresh_expr_picker_meta().expect("captured emoji meta");
   assert!(!meta2.is_sticker);
   assert_eq!(meta2.fav_state, 1);
   assert_eq!(meta2.id, Some(223_456_789_012_345_678));
   assert_eq!(meta2.url.as_deref(), Some(emoji_url));

   let classified = classify_hosted_menu("expression-picker", &HashSet::new()).expect("expr menu");
   assert_eq!(classified.message_id, Some(223_456_789_012_345_678));
   assert_eq!(classified.url.as_deref(), Some(emoji_url));

   // Right-clicking an ID-less Unicode emoji (`id = None`, `image_url = None`)
   // must clear prior custom emoji metadata so it never leaks.
   let _out3 = fake_expr_picker_menu(target.0.as_ptr(), std::ptr::null(), cb_data2, cb_vtable2);
   assert!(fresh_expr_picker_meta().is_none());
   let unicode = classify_hosted_menu("expression-picker", &HashSet::new()).expect("expr menu");
   assert_eq!(unicode.message_id, None);
   assert_eq!(unicode.url, None);
}
