//! Unit tests for `favEmojiFirst` and `noServerEmojis` pure-safe helpers and
//! end-to-end `extern "C"` detours on synthetic `0x50`-byte `ScoredEmoji`
//! buffers with exact element-ownership (drop/keep) verification.

use std::{
   cmp::Ordering as CmpOrdering,
   collections::BTreeSet,
   ffi::c_void,
   mem::size_of,
   sync::{
      Mutex,
      PoisonError,
   },
};

use phencord_sigscan::Wave3HookSigs;

use super::{
   wave3_hooks::Wave3InstallSummary,
   wave3_policy::{
      DEFAULT_AVATAR_ZOOM_X100,
      EMOJI_FILTER_CURRENT_SERVER,
      EMOJI_FILTER_ONLY_UNICODE,
      FRIEND_SORT_DEFAULT,
      POLICY_FAV_EMOJI_FIRST,
      POLICY_NO_SERVER_EMOJIS,
      POLICY_NO_SERVER_EMOJIS_CURRENT,
      reset_policy_state,
      set_policy_state,
   },
   wave4_emoji_hooks::{
      RustString,
      RustVec,
      ScoredEmoji,
      install_mock_emoji_hooks_for_tests,
      invoke_frecency_detour_for_tests,
      invoke_sort_detour_for_tests,
      peek_captured_favorites_for_tests,
      run_incomplete_emoji_sync_for_tests,
   },
   wave4_emoji_ops::{
      EMOJI_KIND_CUSTOM_NO_GUILD,
      EMOJI_KIND_CUSTOM_SERVER,
      EMOJI_KIND_UNICODE,
      FAV_SCORE_BOOST,
      SCORED_EMOJI_SIZE,
      boost_score_if_favorite,
      can_attach_fav_first,
      can_attach_no_server,
      is_frecency_settings_present,
      is_option_vec_present,
      is_valid_str_header,
      is_valid_vec_header,
      matches_favorite_emoji,
      matches_favorite_name,
      should_capture_frecency_state,
      should_keep_emoji_kind,
      stable_partition_in_place,
      state_favorite_addrs,
   },
};

const TEST_FREC_OFF: u32 = 0x100;
const TEST_FAV_OFF: u32 = 0x168;

#[derive(Default)]
struct DropLedger {
   active_vec_ptr: usize,
   dropped_ids:    Vec<u64>,
   len_at_drop:    Option<usize>,
   drop_calls:     usize,
   last_limit:     Option<usize>,
   frec_calls:     usize,
}

static LEDGER: Mutex<DropLedger> = Mutex::new(DropLedger {
   active_vec_ptr: 0,
   dropped_ids:    Vec::new(),
   len_at_drop:    None,
   drop_calls:     0,
   last_limit:     None,
   frec_calls:     0,
});

extern "C" fn mock_frecency_lookup(
   sret: *mut c_void,
   _state: *const c_void,
   _mode: u64,
   _arg: u64,
) -> *mut c_void {
   let mut ledger = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
   ledger.frec_calls += 1;
   sret
}

unsafe extern "C" fn mock_drop_scored_slice(ptr: *mut ScoredEmoji, count: usize) {
   let mut ledger = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
   ledger.drop_calls += 1;
   if ledger.active_vec_ptr != 0 {
      // Confirm `vec.len` was shrunk strictly BEFORE `drop_slice` ran.
      // SAFETY: Test stored pointer to live stack-owned `RustVec<ScoredEmoji>`.
      let hdr = unsafe { (ledger.active_vec_ptr as *const RustVec<ScoredEmoji>).read_unaligned() };
      ledger.len_at_drop = Some(hdr.len);
   }
   // SAFETY: Detour passes `ptr` to `count` valid dropped `ScoredEmoji` items.
   let dropped = unsafe { std::slice::from_raw_parts(ptr, count) };
   for item in dropped {
      ledger.dropped_ids.push(item.custom_id);
   }
}

unsafe extern "C" fn mock_sort_and_truncate(vec: *mut RustVec<ScoredEmoji>, limit: usize) {
   {
      let mut ledger = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
      ledger.last_limit = Some(limit);
   }
   if vec.is_null() {
      return;
   }
   // SAFETY: Test passes a valid synthetic `RustVec<ScoredEmoji>`.
   let mut hdr = unsafe { vec.read_unaligned() };
   if hdr.len == 0 || hdr.ptr.is_null() {
      return;
   }
   {
      // SAFETY: `hdr.ptr` covers `hdr.len` live `ScoredEmoji` items.
      let slice = unsafe { std::slice::from_raw_parts_mut(hdr.ptr, hdr.len) };
      // Mirror Discord's `0xc2ea180` comparator: `score DESC`, `name ASC`.
      slice.sort_by(|a, b| {
         let ord = b.score.total_cmp(&a.score);
         if ord != CmpOrdering::Equal {
            return ord;
         }
         // SAFETY: Test owns backing name strings for the duration of the test.
         let na = unsafe { std::slice::from_raw_parts(a.name.ptr, a.name.len) };
         let nb = unsafe { std::slice::from_raw_parts(b.name.ptr, b.name.len) };
         na.cmp(nb)
      });
   }
   if limit > 0 && hdr.len > limit {
      let old_len = hdr.len;
      hdr.len = limit;
      // SAFETY: Update `vec.len` before invoking `mock_drop_scored_slice`.
      unsafe {
         vec.write_unaligned(RustVec {
            cap: hdr.cap,
            ptr: hdr.ptr,
            len: limit,
         });
         mock_drop_scored_slice(hdr.ptr.add(limit), old_len - limit);
      }
   }
}

struct OwnedEmojiVec {
   _names: Vec<Vec<u8>>,
   items:  Vec<ScoredEmoji>,
   hdr:    RustVec<ScoredEmoji>,
}

impl OwnedEmojiVec {
   fn new(specs: &[(&str, f64, u64, u64)]) -> Self {
      let mut names: Vec<Vec<u8>> = specs.iter().map(|s| s.0.as_bytes().to_vec()).collect();
      let mut items = Vec::with_capacity(specs.len());
      for (i, &(_, score, kind, id)) in specs.iter().enumerate() {
         let buf = &mut names[i];
         // Put a distinct sentinel guild/ref value at `+0x28` so tests prove
         // custom snowflake matching reads `+0x40` (`custom_id`), not `+0x28`.
         let guild_or_ref = match kind {
            EMOJI_KIND_CUSTOM_SERVER => 999_000 + id,
            EMOJI_KIND_CUSTOM_NO_GUILD => 0xDEAD_BEEF_0000 + id,
            _ => 0x1000_0000 + id,
         };
         items.push(ScoredEmoji {
            name: RustString {
               cap: buf.len(),
               ptr: buf.as_mut_ptr(),
               len: buf.len(),
            },
            score,
            kind,
            guild_or_ref,
            meta: [kind, i as u64],
            custom_id: id,
            flag: (i & 1) as u8,
            _pad: [0; 7],
         });
      }
      let hdr = RustVec {
         cap: items.capacity(),
         ptr: items.as_mut_ptr(),
         len: items.len(),
      };
      Self {
         _names: names,
         items,
         hdr,
      }
   }

   fn kept_ids(&self) -> Vec<u64> {
      self.items[..self.hdr.len]
         .iter()
         .map(|e| e.custom_id)
         .collect()
   }

   fn kept_scores(&self) -> Vec<(u64, f64)> {
      self.items[..self.hdr.len]
         .iter()
         .map(|e| (e.custom_id, e.score))
         .collect()
   }
}

struct FakeState {
   _buf:       Vec<u64>,
   _fav_names: Vec<Vec<u8>>,
   _fav_strs:  Vec<RustString>,
}

impl FakeState {
   fn new(frec_tag: u64, fav_names: Option<&[&str]>) -> Self {
      let mut buf = vec![0u64; 0x40];
      buf[(TEST_FREC_OFF / 8) as usize] = frec_tag;

      let mut owned_names = Vec::new();
      let mut fav_strs = Vec::new();
      let fav_base = (TEST_FAV_OFF / 8) as usize;
      match fav_names {
         None => {
            buf[fav_base] = usize::MAX as u64;
         },
         Some(list) => {
            owned_names = list.iter().map(|s| s.as_bytes().to_vec()).collect();
            for name in &mut owned_names {
               fav_strs.push(RustString {
                  cap: name.len(),
                  ptr: name.as_mut_ptr(),
                  len: name.len(),
               });
            }
            buf[fav_base] = fav_strs.capacity() as u64;
            buf[fav_base + 1] = fav_strs.as_mut_ptr() as usize as u64;
            buf[fav_base + 2] = fav_strs.len() as u64;
         },
      }
      Self {
         _buf:       buf,
         _fav_names: owned_names,
         _fav_strs:  fav_strs,
      }
   }

   fn ptr(&self) -> *const c_void {
      self._buf.as_ptr().cast()
   }
}

fn reset_ledger(vec_ptr: usize) {
   let mut ledger = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
   *ledger = DropLedger {
      active_vec_ptr: vec_ptr,
      ..DropLedger::default()
   };
}

fn assert_exact_ownership(initial: &[u64], kept: &[u64], dropped: &[u64]) {
   let init_set: BTreeSet<u64> = initial.iter().copied().collect();
   let kept_set: BTreeSet<u64> = kept.iter().copied().collect();
   let drop_set: BTreeSet<u64> = dropped.iter().copied().collect();
   assert_eq!(kept_set.len(), kept.len(), "duplicate kept id");
   assert_eq!(drop_set.len(), dropped.len(), "duplicate dropped id");
   assert!(
      kept_set.is_disjoint(&drop_set),
      "element both kept and dropped"
   );
   let union: BTreeSet<u64> = kept_set.union(&drop_set).copied().collect();
   assert_eq!(union, init_set, "element leaked or invented");
}

#[test]
fn pure_emoji_ops_cover_filtering_partition_boost_and_bounds() {
   assert_eq!(size_of::<ScoredEmoji>(), SCORED_EMOJI_SIZE);
   assert!(should_keep_emoji_kind(
      EMOJI_KIND_UNICODE,
      EMOJI_FILTER_ONLY_UNICODE
   ));
   assert!(!should_keep_emoji_kind(
      EMOJI_KIND_CUSTOM_NO_GUILD,
      EMOJI_FILTER_ONLY_UNICODE
   ));
   assert!(!should_keep_emoji_kind(
      EMOJI_KIND_CUSTOM_SERVER,
      EMOJI_FILTER_ONLY_UNICODE
   ));
   assert!(should_keep_emoji_kind(
      EMOJI_KIND_UNICODE,
      EMOJI_FILTER_CURRENT_SERVER
   ));
   assert!(should_keep_emoji_kind(
      EMOJI_KIND_CUSTOM_NO_GUILD,
      EMOJI_FILTER_CURRENT_SERVER
   ));
   assert!(!should_keep_emoji_kind(
      EMOJI_KIND_CUSTOM_SERVER,
      EMOJI_FILTER_CURRENT_SERVER
   ));

   let mut vals = vec![(1, false), (2, true), (3, false), (4, true), (5, true)];
   let kept = stable_partition_in_place(&mut vals, |x| x.1);
   assert_eq!(kept, 3);
   assert_eq!(vals.iter().map(|x| x.0).collect::<Vec<_>>(), vec![
      2, 4, 5, 1, 3
   ]);

   let mut score = -5.0;
   assert!(boost_score_if_favorite(&mut score, true));
   assert!((score - (FAV_SCORE_BOOST - 5.0)).abs() < 1.0e-6);
   assert!(!boost_score_if_favorite(&mut score, true));
   let mut nan_score = f64::NAN;
   assert!(!boost_score_if_favorite(&mut nan_score, true));
   assert!(!boost_score_if_favorite(&mut score, false));
   assert!(matches_favorite_name(b"fire", &[b"heart", b"fire"]));
   assert!(!matches_favorite_name(b"", &[b""]));
   assert!(!matches_favorite_name(b"Fire", &[b"fire"]));
   let favs = vec![b"fire".to_vec(), b"50".to_vec(), b"40".to_vec()];
   assert!(matches_favorite_emoji(
      b"fire",
      EMOJI_KIND_UNICODE,
      0,
      &favs
   ));
   assert!(!matches_favorite_emoji(
      b"other",
      EMOJI_KIND_UNICODE,
      40,
      &favs
   ));
   assert!(matches_favorite_emoji(
      b"fav_srv",
      EMOJI_KIND_CUSTOM_SERVER,
      50,
      &favs
   ));
   assert!(matches_favorite_emoji(
      b"",
      EMOJI_KIND_CUSTOM_NO_GUILD,
      50,
      &favs
   ));
   assert!(!matches_favorite_emoji(
      b"",
      EMOJI_KIND_CUSTOM_SERVER,
      0,
      &favs
   ));

   assert!(is_frecency_settings_present(0));
   assert!(!is_frecency_settings_present(u64::MAX - 1));
   assert!(is_option_vec_present(4));
   assert!(!is_option_vec_present(usize::MAX));
   assert!(is_valid_vec_header(8, 0x20000, 4, 16, 8, 0x50));
   assert!(!is_valid_vec_header(8, 0x20000, 0, 16, 8, 0x50));
   assert!(!is_valid_vec_header(3, 0x20000, 4, 16, 8, 0x50));
   assert!(!is_valid_vec_header(8, 0x20004, 4, 16, 8, 0x50));
   assert!(!is_valid_vec_header(8, 0x100, 4, 16, 8, 0x50));
   assert!(is_valid_str_header(10, 0x20001, 5, 64));
   assert!(!is_valid_str_header(10, 0x20001, 11, 64));
   assert_eq!(state_favorite_addrs(0x20000, None, Some(0x10)), None);
   assert_eq!(state_favorite_addrs(0x20000, Some(0x10), None), None);
   assert_eq!(
      state_favorite_addrs(0x20000, Some(TEST_FREC_OFF), Some(TEST_FAV_OFF)),
      Some((0x20100, 0x20168))
   );
   assert_eq!(
      state_favorite_addrs(usize::MAX - 7, Some(0x10), Some(0x20)),
      None
   );
   assert!(should_capture_frecency_state(true, 0, true));
   assert!(!should_capture_frecency_state(false, 0, true));
   assert!(!should_capture_frecency_state(true, 1, true));
   assert!(!should_capture_frecency_state(true, 0, false));
   assert!(!can_attach_no_server(Some(1), None));
   assert!(can_attach_no_server(Some(1), Some(2)));
   assert!(!can_attach_fav_first(Some(1), Some(2), Some(0), None));
   assert!(can_attach_fav_first(Some(1), Some(2), Some(0), Some(0x68)));
}

#[test]
fn detours_passthrough_filter_boost_and_preserve_ownership() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   reset_policy_state();

   let _hooks = install_mock_emoji_hooks_for_tests(
      mock_sort_and_truncate,
      mock_frecency_lookup,
      Some(mock_drop_scored_slice),
      Some(TEST_FREC_OFF),
      Some(TEST_FAV_OFF),
   );
   let state = FakeState::new(1, Some(&["fav_uni", "50"]));
   let specs = [
      ("srv_hi", 9.0, EMOJI_KIND_CUSTOM_SERVER, 10),
      ("uni_mid", 5.0, EMOJI_KIND_UNICODE, 20),
      ("local_hi", 8.0, EMOJI_KIND_CUSTOM_NO_GUILD, 30),
      ("fav_uni", 1.0, EMOJI_KIND_UNICODE, 40),
      ("fav_srv", 2.0, EMOJI_KIND_CUSTOM_SERVER, 50),
      ("uni_lo", 3.0, EMOJI_KIND_UNICODE, 60),
   ];
   let all_ids: Vec<u64> = specs.iter().map(|s| s.3).collect();

   // 1. Policy OFF: exact passthrough sorted by original score DESC.
   let mut off_vec = OwnedEmojiVec::new(&specs);
   reset_ledger(&raw mut off_vec.hdr as usize);
   invoke_frecency_detour_for_tests(std::ptr::null_mut(), state.ptr(), 0, 0);
   assert!(peek_captured_favorites_for_tests().is_empty());
   invoke_sort_detour_for_tests(&raw mut off_vec.hdr, 0);
   assert_eq!(off_vec.kept_ids(), vec![10, 30, 20, 60, 50, 40]);
   assert_eq!(
      LEDGER
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .drop_calls,
      0
   );

   // 2. `noServerEmojis` (`onlyUnicode`): drops kinds 0 and 1 before sort,
   // updates `vec.len` prior to calling `drop_slice`, preserves exact
   // ownership.
   set_policy_state(
      POLICY_NO_SERVER_EMOJIS,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   let mut uni_vec = OwnedEmojiVec::new(&specs);
   reset_ledger(&raw mut uni_vec.hdr as usize);
   invoke_sort_detour_for_tests(&raw mut uni_vec.hdr, 0);
   assert_eq!(uni_vec.kept_ids(), vec![20, 60, 40]);
   {
      let ledger = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
      assert_eq!(ledger.drop_calls, 1);
      assert_eq!(ledger.len_at_drop, Some(3));
      assert_eq!(ledger.dropped_ids, vec![10, 30, 50]);
      assert_exact_ownership(&all_ids, &uni_vec.kept_ids(), &ledger.dropped_ids);
   }

   // 3. `noServerEmojis` (`currentServer`): keeps kinds 0 and 2, drops kind 1.
   set_policy_state(
      POLICY_NO_SERVER_EMOJIS | POLICY_NO_SERVER_EMOJIS_CURRENT,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   let mut cur_vec = OwnedEmojiVec::new(&specs);
   reset_ledger(&raw mut cur_vec.hdr as usize);
   invoke_sort_detour_for_tests(&raw mut cur_vec.hdr, 0);
   assert_eq!(cur_vec.kept_ids(), vec![30, 20, 60, 40]);
   {
      let ledger = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
      assert_eq!(ledger.dropped_ids, vec![10, 50]);
      assert_exact_ownership(&all_ids, &cur_vec.kept_ids(), &ledger.dropped_ids);
   }

   // 4. `favEmojiFirst` alone: boosts favorites ahead of higher-frecency items,
   // survives `limit = 2`, matches custom emoji snowflake `"50"` at `+0x40`,
   // and clears TLS snapshot immediately after use.
   set_policy_state(
      POLICY_FAV_EMOJI_FIRST,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   let mut fav_vec = OwnedEmojiVec::new(&specs);
   reset_ledger(&raw mut fav_vec.hdr as usize);
   invoke_frecency_detour_for_tests(std::ptr::null_mut(), state.ptr(), 0, 0);
   assert_eq!(peek_captured_favorites_for_tests(), vec![
      b"fav_uni".to_vec(),
      b"50".to_vec(),
   ]);
   invoke_sort_detour_for_tests(&raw mut fav_vec.hdr, 2);
   assert!(peek_captured_favorites_for_tests().is_empty());
   assert_eq!(fav_vec.kept_ids(), vec![50, 40]);
   assert_eq!(fav_vec.kept_scores(), vec![
      (50, 2.0 + FAV_SCORE_BOOST),
      (40, 1.0 + FAV_SCORE_BOOST),
   ]);
   {
      let ledger = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
      assert_exact_ownership(&all_ids, &fav_vec.kept_ids(), &ledger.dropped_ids);
   }

   // Second call without `frecency_lookup` must NOT reuse stale favorites.
   let mut stale_vec = OwnedEmojiVec::new(&specs);
   reset_ledger(&raw mut stale_vec.hdr as usize);
   invoke_sort_detour_for_tests(&raw mut stale_vec.hdr, 2);
   assert_eq!(stale_vec.kept_ids(), vec![10, 30]);

   // Snapshot remains valid even if `State` is mutated and dropped before
   // `sort_and_truncate_emojis`, and custom snowflake matches even when
   // `elem.name` header is invalid.
   {
      let mut ephemeral = FakeState::new(1, Some(&["50"]));
      invoke_frecency_detour_for_tests(std::ptr::null_mut(), ephemeral.ptr(), 0, 0);
      ephemeral._fav_names[0].fill(b'X');
      drop(ephemeral);
   }
   let mut post_drop_vec = OwnedEmojiVec::new(&specs);
   post_drop_vec.items[4].name.len = 0; // invalid name header on custom id 50
   reset_ledger(&raw mut post_drop_vec.hdr as usize);
   invoke_sort_detour_for_tests(&raw mut post_drop_vec.hdr, 1);
   assert_eq!(post_drop_vec.kept_ids(), vec![50]);
   assert_eq!(post_drop_vec.kept_scores(), vec![(
      50,
      2.0 + FAV_SCORE_BOOST
   )]);

   // Full-filter (`new_len == 0`): all custom server emojis dropped safely.
   set_policy_state(
      POLICY_NO_SERVER_EMOJIS,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   let only_server_specs = [
      ("srv_a", 4.0, EMOJI_KIND_CUSTOM_SERVER, 100),
      ("srv_b", 2.0, EMOJI_KIND_CUSTOM_NO_GUILD, 200),
   ];
   let mut all_drop_vec = OwnedEmojiVec::new(&only_server_specs);
   reset_ledger(&raw mut all_drop_vec.hdr as usize);
   invoke_sort_detour_for_tests(&raw mut all_drop_vec.hdr, 0);
   assert_eq!(all_drop_vec.hdr.len, 0);
   {
      let ledger = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
      assert_eq!(ledger.drop_calls, 1);
      assert_eq!(ledger.len_at_drop, Some(0));
      assert_exact_ownership(&[100, 200], &all_drop_vec.kept_ids(), &ledger.dropped_ids);
   }

   // 5. Combined `favEmojiFirst` + `noServerEmojis` (`onlyUnicode`):
   // `fav_srv` is dropped cleanly without leak, `fav_uni` sorts first.
   set_policy_state(
      POLICY_FAV_EMOJI_FIRST | POLICY_NO_SERVER_EMOJIS,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   let mut both_vec = OwnedEmojiVec::new(&specs);
   reset_ledger(&raw mut both_vec.hdr as usize);
   invoke_frecency_detour_for_tests(std::ptr::null_mut(), state.ptr(), 0, 0);
   invoke_sort_detour_for_tests(&raw mut both_vec.hdr, 2);
   assert_eq!(both_vec.kept_ids(), vec![40, 20]);
   {
      let ledger = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
      assert_exact_ownership(&all_ids, &both_vec.kept_ids(), &ledger.dropped_ids);
   }

   reset_policy_state();
}

#[test]
fn missing_drop_fn_offsets_niche_none_and_non_zero_mode_fail_closed() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let specs = [
      ("srv", 9.0, EMOJI_KIND_CUSTOM_SERVER, 1),
      ("fav_uni", 1.0, EMOJI_KIND_UNICODE, 2),
   ];

   // Missing `drop_fn` must NOT shrink `vec.len` (prevents leaking `name`).
   set_policy_state(
      POLICY_NO_SERVER_EMOJIS,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   {
      let _h = install_mock_emoji_hooks_for_tests(
         mock_sort_and_truncate,
         mock_frecency_lookup,
         None,
         Some(TEST_FREC_OFF),
         Some(TEST_FAV_OFF),
      );
      let mut v = OwnedEmojiVec::new(&specs);
      reset_ledger(&raw mut v.hdr as usize);
      invoke_sort_detour_for_tests(&raw mut v.hdr, 0);
      assert_eq!(v.kept_ids(), vec![1, 2]);
   }

   // Missing sigscan offsets, `mode != 0`, `frec_tag == -2`, and `fav == None`
   // all pass through safely without boosting.
   set_policy_state(
      POLICY_FAV_EMOJI_FIRST,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   let valid_state = FakeState::new(1, Some(&["fav_uni"]));
   let no_frec_state = FakeState::new(u64::MAX - 1, Some(&["fav_uni"]));
   let no_fav_state = FakeState::new(1, None);

   {
      let _h = install_mock_emoji_hooks_for_tests(
         mock_sort_and_truncate,
         mock_frecency_lookup,
         Some(mock_drop_scored_slice),
         None,
         None,
      );
      let mut v = OwnedEmojiVec::new(&specs);
      invoke_frecency_detour_for_tests(std::ptr::null_mut(), valid_state.ptr(), 0, 0);
      invoke_sort_detour_for_tests(&raw mut v.hdr, 0);
      assert_eq!(v.kept_ids(), vec![1, 2]);
   }

   {
      let _h = install_mock_emoji_hooks_for_tests(
         mock_sort_and_truncate,
         mock_frecency_lookup,
         Some(mock_drop_scored_slice),
         Some(TEST_FREC_OFF),
         Some(TEST_FAV_OFF),
      );
      let mut v_mode = OwnedEmojiVec::new(&specs);
      invoke_frecency_detour_for_tests(std::ptr::null_mut(), valid_state.ptr(), 1, 0);
      assert!(peek_captured_favorites_for_tests().is_empty());
      invoke_sort_detour_for_tests(&raw mut v_mode.hdr, 0);
      assert_eq!(v_mode.kept_ids(), vec![1, 2]);

      // A `mode == 0` call with missing frecency/favorites clears any prior
      // TLS snapshot instead of leaking stale favorites across calls.
      invoke_frecency_detour_for_tests(std::ptr::null_mut(), valid_state.ptr(), 0, 0);
      assert_eq!(peek_captured_favorites_for_tests(), vec![
         b"fav_uni".to_vec()
      ]);
      invoke_frecency_detour_for_tests(std::ptr::null_mut(), no_frec_state.ptr(), 0, 0);
      assert!(peek_captured_favorites_for_tests().is_empty());
      let mut v_frec = OwnedEmojiVec::new(&specs);
      invoke_sort_detour_for_tests(&raw mut v_frec.hdr, 0);
      assert_eq!(v_frec.kept_ids(), vec![1, 2]);

      invoke_frecency_detour_for_tests(std::ptr::null_mut(), valid_state.ptr(), 0, 0);
      invoke_frecency_detour_for_tests(std::ptr::null_mut(), no_fav_state.ptr(), 0, 0);
      assert!(peek_captured_favorites_for_tests().is_empty());
      let mut v_fav = OwnedEmojiVec::new(&specs);
      invoke_sort_detour_for_tests(&raw mut v_fav.hdr, 0);
      assert_eq!(v_fav.kept_ids(), vec![1, 2]);

      // Null `state` on `mode == 0` also clears stale favorites.
      invoke_frecency_detour_for_tests(std::ptr::null_mut(), valid_state.ptr(), 0, 0);
      invoke_frecency_detour_for_tests(std::ptr::null_mut(), std::ptr::null(), 0, 0);
      assert!(peek_captured_favorites_for_tests().is_empty());

      // Disabling `POLICY_FAV_EMOJI_FIRST` then calling `mode == 0` clears any
      // previously snapshotted TLS favorites without allocating.
      invoke_frecency_detour_for_tests(std::ptr::null_mut(), valid_state.ptr(), 0, 0);
      assert_eq!(peek_captured_favorites_for_tests(), vec![
         b"fav_uni".to_vec()
      ]);
      reset_policy_state();
      invoke_frecency_detour_for_tests(std::ptr::null_mut(), valid_state.ptr(), 0, 0);
      assert!(peek_captured_favorites_for_tests().is_empty());
      let mut v_disabled = OwnedEmojiVec::new(&specs);
      invoke_sort_detour_for_tests(&raw mut v_disabled.hdr, 0);
      assert_eq!(v_disabled.kept_ids(), vec![1, 2]);

      // Null vec must pass through without panic.
      invoke_sort_detour_for_tests(std::ptr::null_mut(), 0);
   }

   // Incomplete sigs skip cleanly without touching `base_live`.
   let partial_no_drop = Wave3HookSigs {
      emoji_sort_truncate_rva: Some(0x8000),
      ..Wave3HookSigs::default()
   };
   assert_eq!(
      run_incomplete_emoji_sync_for_tests(&partial_no_drop, true),
      Wave3InstallSummary {
         installed: 0,
         skipped:   2,
         failed:    0,
      }
   );

   reset_policy_state();
}
