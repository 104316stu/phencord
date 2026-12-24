//! `showHiddenChannels` with its detours in front of functions that build a
//! channel list the way Discord does.

use std::{
   cell::{
      Cell,
      RefCell,
   },
   ffi::c_void,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::{
      MutexGuard,
      PoisonError,
      atomic::Ordering,
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_sigscan::{
   CHANNEL_FLAGS_OFF,
   CHANNEL_GUILD_OFF,
   CHANNEL_ID_OFF,
   CHANNEL_KIND_OFF,
   Wave3HookSigs,
};

use super::{
   hidden_channels::{
      HiddenChannelFilter,
      ListKey,
      Listing,
      Rebuild,
      active_filter,
      outdated,
      reset_for_tests,
      set_last_change_for_tests,
      watches_lists,
   },
   hidden_channels_hooks::{
      RawListKey,
      TestTrampolines,
      ThreeWords,
      set_announce_games_for_tests,
      sync_hidden_channel_hooks,
      with_detours_for_tests,
   },
   retry::SyncOutcome,
   wave3_hooks::Wave3InstallSummary,
   wave3_policy::{
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
      POLICY_ALWAYS_ANIMATE,
      POLICY_SHOW_HIDDEN_CHANNELS,
      POLICY_SHOW_HIDDEN_VOICE,
      POLICY_SHOW_HIDDEN_VOICE_IN_USE,
      reset_policy_state,
      set_policy_state,
   },
};
use crate::{
   actions::tests::{
      ACTIONS_TEST_LOCK,
      EnvGuard,
   },
   plugins::fakenitro::channel_perms_hook,
};

const VIEW: u64 = 1 << 10;
const CONNECT: u64 = 1 << 20;
const GUILD: u64 = 700;
/// Discord's clock, in milliseconds.
const NOW: u64 = 1_798_000_000_000;
/// Earlier than any list Discord may have built.
const LONG_AGO: u64 = 1_500_000_000_000;

/// Where a [`Channel`] of these tests keeps what the account may do there.
const RIGHTS_AT: usize = 0x100;

/// A channel record as far as the detours read it.
#[repr(align(8))]
struct Channel([u8; 0x140]);

impl Channel {
   fn new(id: u64, kind: u16, rights: u64) -> Self {
      let mut record = Self([0xAA; 0x140]);
      record.put(CHANNEL_GUILD_OFF, &1u64.to_ne_bytes());
      record.put(CHANNEL_ID_OFF, &id.to_ne_bytes());
      record.put(CHANNEL_FLAGS_OFF, &(1u32 << 17).to_ne_bytes());
      record.put(CHANNEL_KIND_OFF, &kind.to_ne_bytes());
      record.put(RIGHTS_AT, &rights.to_ne_bytes());
      record
   }

   fn put(&mut self, at: usize, bytes: &[u8]) {
      self.0[at..at + bytes.len()].copy_from_slice(bytes);
   }

   fn id(&self) -> u64 {
      u64::from_ne_bytes(
         self.0[CHANNEL_ID_OFF..CHANNEL_ID_OFF + 8]
            .try_into()
            .unwrap(),
      )
   }
}

thread_local! {
   static DETOURS: Cell<Option<TestTrampolines>> = const { Cell::new(None) };
   static CHANNELS: RefCell<Vec<Channel>> = const { RefCell::new(Vec::new()) };
   /// Channels the last list was built with.
   static LISTED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
   /// Hidden channels that were open to the rest of the client meanwhile.
   static LEAKED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
   /// The time the last list was asked for with.
   static ASKED_AT: Cell<u64> = const { Cell::new(0) };
   static PANICS: Cell<bool> = const { Cell::new(false) };
   static PERMS_PANIC: Cell<bool> = const { Cell::new(false) };
   /// Runs once in the middle of the next build.
   static DURING_BUILD: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
   /// Views told to go on, and whether they had to build their list anew.
   static UPDATED: RefCell<Vec<(usize, bool)>> = const { RefCell::new(Vec::new()) };
}

fn detours() -> TestTrampolines {
   DETOURS.get().expect("called through `Discord`")
}

fn rights_now(channel: &Channel) -> u64 {
   // SAFETY: The detour reads the record at the offsets `Channel::new` fills,
   // and passes both arguments to `access` below.
   unsafe { (detours().access)(std::ptr::null(), channel.0.as_ptr()) }
}

/// What the rest of the client is told about `channel`.
fn rights_elsewhere(channel: &Channel) -> u64 {
   let (detour, _) = channel_perms_hook();
   // SAFETY: The detour of this very signature, in front of `perms` below. It
   // passes both arguments on and reads none.
   unsafe {
      let detour: unsafe extern "C-unwind" fn(*const u8, u64) -> u64 = std::mem::transmute(detour);
      detour(channel.0.as_ptr(), channel.id())
   }
}

/// Discord keeps this answer for everybody.
unsafe extern "C-unwind" fn perms(channel: *const u8, _: u64) -> u64 {
   assert!(!PERMS_PANIC.get(), "the answer for everybody fails");
   // SAFETY: Called with the records of `rights_elsewhere` only.
   unsafe { (detours().access)(std::ptr::null(), channel) }
}

unsafe extern "C-unwind" fn access(_: *const c_void, channel: *const u8) -> u64 {
   // SAFETY: Called with the records of `rights_now` only.
   unsafe { *channel.add(RIGHTS_AT).cast::<u64>() }
}

unsafe extern "C-unwind" fn rows(
   _: *const c_void,
   guild: u64,
   selected_tag: usize,
   selected_id: usize,
   now: usize,
   flag: usize,
) -> ThreeWords {
   assert_eq!((guild, now as u64, flag), (GUILD, NOW, 1));
   CHANNELS.with_borrow(|channels| {
      for channel in channels {
         // Discord asks for the rights the rest of the client sees in between.
         let cached = rights_elsewhere(channel);
         let listed = rights_now(channel);
         LISTED.with_borrow_mut(|ids| ids.extend((listed & VIEW != 0).then(|| channel.id())));
         let hidden = channel.0[RIGHTS_AT + 1] & (VIEW >> 8) as u8 == 0;
         LEAKED.with_borrow_mut(|ids| {
            ids.extend((hidden && cached & VIEW != 0).then(|| channel.id()));
         });
      }
   });
   if let Some(during) = DURING_BUILD.take() {
      during();
   }
   assert!(!PANICS.get(), "the build of the list fails");
   ThreeWords([selected_tag, selected_id, 3])
}

unsafe extern "C-unwind" fn list(
   state: *const c_void,
   guild: u64,
   key: *const RawListKey,
   now: u64,
   depends_on: usize,
   guild_ref: usize,
   build: usize,
   refresh: usize,
) -> ThreeWords {
   assert_eq!((depends_on, guild_ref, build, refresh), (11, 12, 13, 14));
   ASKED_AT.set(now);
   LISTED.with_borrow_mut(Vec::clear);
   LEAKED.with_borrow_mut(Vec::clear);
   // SAFETY: `key` is the one of `Discord::open`. The real time goes into the
   // build whatever the cache was asked with.
   unsafe {
      let selected = ((*key).selected_tag as usize, (*key).selected_id as usize);
      (detours().rows)(state, guild, selected.0, selected.1, NOW as usize, 1)
   }
}

unsafe extern "C-unwind" fn update(view: *mut c_void, client: *const c_void, force: u32) {
   assert_eq!((client as usize, force & !1), (0xC11E, 0));
   UPDATED.with_borrow_mut(|views| views.push((view as usize, force == 1)));
}

/// Whether the page of `channel` has to be left, as Discord decides it.
unsafe extern "C-unwind" fn leaves(channel: *const c_void, guild: u64, cx: *const c_void) -> u32 {
   assert_eq!((guild, cx as usize), (GUILD, 0xC0));
   // SAFETY: Called with the record of `Discord::leaves` only.
   let may_view = rights_elsewhere(unsafe { &*channel.cast::<Channel>() }) & VIEW != 0;
   assert!(!PANICS.get(), "the question fails");
   u32::from(!may_view)
}

/// Holds the policy and the detours of one test.
struct Discord {
   /// The account whose list is asked for.
   account: Cell<usize>,
   /// What an unset `selected_id` holds, never the same.
   garbage: Cell<u64>,
   _lock:   MutexGuard<'static, ()>,
}

impl Discord {
   fn run(channels: Vec<Channel>, test: impl FnOnce(&Self)) {
      let lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      reset_policy_state();
      reset_for_tests();
      let (_, perms_slot) = channel_perms_hook();
      perms_slot.store(perms as *const () as usize, Ordering::Release);
      let discord = Self {
         account: Cell::new(0),
         garbage: Cell::new(0xDEAD),
         _lock:   lock,
      };
      CHANNELS.set(channels);
      let orig = TestTrampolines {
         list,
         rows,
         access,
         update,
         leaves,
      };
      with_detours_for_tests(orig, |detours| {
         DETOURS.set(Some(detours));
         test(&discord);
      });
   }

   fn policy(&self, bits: u32) {
      set_policy_state(bits, DEFAULT_AVATAR_ZOOM_X100, FRIEND_SORT_DEFAULT);
   }

   /// Asks for the list as the list view does, with `selected` open.
   fn open(&self, selected: Option<u64>) -> Vec<u64> {
      self.garbage.set(self.garbage.get() + 1);
      let key = RawListKey {
         selected_tag: u64::from(selected.is_some()),
         selected_id:  selected.unwrap_or(self.garbage.get()),
         flag:         1,
      };
      let words = (key.selected_tag as usize, key.selected_id as usize);
      let state = self.account.get() as *const c_void;
      // SAFETY: The arguments `list` and `rows` above expect. No filter reads
      // the `State` at such an address.
      let answer = unsafe { (detours().list)(state, GUILD, &raw const key, NOW, 11, 12, 13, 14) };
      assert_eq!(answer, ThreeWords([words.0, words.1, 3]));
      LISTED.with_borrow(Clone::clone)
   }

   fn asked_at(&self) -> u64 {
      ASKED_AT.get()
   }

   /// Something changed in the client. Says whether the list view `view` had to
   /// build its list anew for it.
   fn change(&self, view: usize, affected: bool) -> bool {
      // SAFETY: `update` above reads none of the pointers.
      unsafe {
         (detours().update)(
            view as *mut c_void,
            0xC11E as *const c_void,
            affected.into(),
         );
      }
      let (updated, anew) = UPDATED.with_borrow_mut(Vec::pop).unwrap();
      assert_eq!(updated, view);
      anew
   }

   /// Whether Discord leaves the page of `channel` after a change in the
   /// client.
   fn leaves(&self, channel: &Channel) -> bool {
      let channel: *const Channel = channel;
      // SAFETY: The arguments `leaves` above expects.
      unsafe { (detours().leaves)(channel.cast(), GUILD, 0xC0 as *const c_void) == 1 }
   }
}

/// The time another thread asks for the list without an open channel with.
fn asked_on_another_thread() -> u64 {
   let detours = detours();
   std::thread::spawn(move || {
      DETOURS.set(Some(detours));
      let key = RawListKey {
         selected_tag: 0,
         selected_id:  0,
         flag:         1,
      };
      // SAFETY: The arguments `list` and `rows` above expect.
      unsafe { (detours.list)(std::ptr::null(), GUILD, &raw const key, NOW, 11, 12, 13, 14) };
      ASKED_AT.get()
   })
   .join()
   .unwrap()
}

impl Drop for Discord {
   fn drop(&mut self) {
      DETOURS.set(None);
      CHANNELS.with_borrow_mut(Vec::clear);
      PANICS.set(false);
      PERMS_PANIC.set(false);
      DURING_BUILD.set(None);
      set_announce_games_for_tests(0);
      let (_, perms_slot) = channel_perms_hook();
      perms_slot.store(0, Ordering::Release);
      reset_policy_state();
      reset_for_tests();
   }
}

/// One channel of every kind, hidden, with its kind for an id, and one the
/// account may see.
fn server() -> Vec<Channel> {
   let mut channels: Vec<Channel> = [0, 2, 4, 5, 10, 11, 12, 13, 14, 15, 16]
      .into_iter()
      .map(|kind| Channel::new(u64::from(kind), kind, CONNECT))
      .collect();
   channels.push(Channel::new(100, 0, VIEW));
   channels
}

#[test]
fn every_hidden_channel_is_listed_and_stays_hidden_elsewhere() {
   Discord::run(server(), |discord| {
      assert_eq!(discord.open(None), [100], "the plugin is off");

      discord.policy(POLICY_SHOW_HIDDEN_CHANNELS);
      // Categories come with their channels, threads belong to a channel.
      assert_eq!(discord.open(None), [0, 2, 5, 13, 14, 15, 16, 100]);
      assert_eq!(LEAKED.with_borrow(Clone::clone), [0u64; 0]);
      let hidden = Channel::new(1, 0, CONNECT);
      assert_eq!(rights_now(&hidden), CONNECT, "outside of the list");

      discord.policy(0);
      assert_eq!(discord.open(None), [100]);
   });
}

#[test]
fn channels_nobody_may_open_are_not_listed() {
   let mut deleted = Channel::new(1, 0, 0);
   deleted.put(CHANNEL_FLAGS_OFF, &((1u32 << 17) | (1 << 9)).to_ne_bytes());
   let mut without_server = Channel::new(2, 0, 0);
   without_server.put(CHANNEL_GUILD_OFF, &0u64.to_ne_bytes());
   Discord::run(vec![deleted, without_server], |discord| {
      discord.policy(POLICY_SHOW_HIDDEN_CHANNELS);
      assert_eq!(discord.open(None), [0u64; 0]);
   });
}

#[test]
fn filter_picks_the_kinds_of_channels() {
   Discord::run(server(), |discord| {
      for (bits, filter, listed) in [
         (POLICY_SHOW_HIDDEN_CHANNELS, HiddenChannelFilter::All, vec![
            0, 2, 5, 13, 14, 15, 16, 100,
         ]),
         (POLICY_SHOW_HIDDEN_VOICE, HiddenChannelFilter::Voice, vec![
            2, 13, 100,
         ]),
         // Nobody can tell here who is connected, so the empty ones stay.
         (
            POLICY_SHOW_HIDDEN_VOICE_IN_USE,
            HiddenChannelFilter::VoiceInUse,
            vec![2, 13, 100],
         ),
      ] {
         discord.policy(bits);
         assert_eq!(active_filter(), Some(filter));
         assert_eq!(discord.open(None), listed, "{filter:?}");
      }
      discord.policy(POLICY_ALWAYS_ANIMATE);
      assert_eq!(active_filter(), None);
   });

   let in_use = |occupied: &[u64]| {
      let listing = Listing {
         filter:   HiddenChannelFilter::VoiceInUse,
         occupied: Some(occupied.to_vec()),
      };
      [(0, 1), (2, 2), (13, 3)].map(|(kind, id)| listing.access(CONNECT, kind, id) & VIEW != 0)
   };
   assert_eq!(in_use(&[1, 3]), [false, false, true]);
   assert_eq!(in_use(&[2]), [false, true, false]);
   assert_eq!(in_use(&[]), [false; 3]);
}

#[test]
fn list_is_built_anew_once_after_every_change() {
   Discord::run(server(), |discord| {
      discord.open(None);
      assert_eq!(discord.asked_at(), NOW, "the plugin was never on");

      let mut last = u64::MAX;
      let mut built_anew = |selected| {
         discord.open(selected);
         let at = discord.asked_at();
         assert!(at < last && at < LONG_AGO, "{at} after {last}");
         last = at;
         discord.open(selected);
         assert_eq!(discord.asked_at(), NOW, "the new list is right");
      };
      for bits in [
         POLICY_SHOW_HIDDEN_CHANNELS,
         POLICY_SHOW_HIDDEN_VOICE,
         0,
         POLICY_SHOW_HIDDEN_CHANNELS,
      ] {
         discord.policy(bits);
         // Every open channel has a list of its own.
         built_anew(None);
         built_anew(Some(5));
         built_anew(Some(7));
      }

      discord.policy(POLICY_SHOW_HIDDEN_CHANNELS | POLICY_ALWAYS_ANIMATE);
      discord.open(None);
      assert_eq!(discord.asked_at(), NOW, "another plugin was switched");
   });
}

#[test]
fn every_account_has_lists_of_its_own() {
   Discord::run(server(), |discord| {
      discord.policy(POLICY_SHOW_HIDDEN_CHANNELS);
      for account in [1, 2] {
         discord.account.set(account);
         discord.open(None);
         assert!(discord.asked_at() < LONG_AGO, "account {account}");
         discord.open(None);
         assert_eq!(discord.asked_at(), NOW, "account {account} again");
      }
   });
}

#[test]
fn list_is_built_anew_when_people_join_or_leave() {
   Discord::run(Vec::new(), |discord| {
      discord.policy(POLICY_SHOW_HIDDEN_VOICE_IN_USE);
      let key = ListKey {
         state:    0,
         guild:    GUILD,
         selected: None,
         flag:     1,
      };
      let build = |occupied: Option<&[u64]>| outdated(key, occupied).map(Rebuild::done).is_some();
      // As long as nobody can tell, the empty channels are in it, too.
      for occupied in [None, Some(&[][..]), Some(&[2]), Some(&[2, 13]), Some(&[13])] {
         assert!(build(occupied), "{occupied:?}");
         assert!(!build(occupied), "{occupied:?} again");
      }
   });
}

#[test]
fn discord_goes_over_its_lists_right_after_a_change() {
   Discord::run(Vec::new(), |discord| {
      let _actions = ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let env = EnvGuard::full();
      let asked = || {
         env.drain();
         env.take_calls().len()
      };
      discord.policy(POLICY_SHOW_HIDDEN_CHANNELS);
      assert_eq!(asked(), 0, "nobody knows how to ask");
      set_announce_games_for_tests(0x4000);
      for bits in [POLICY_SHOW_HIDDEN_VOICE, 0, POLICY_SHOW_HIDDEN_CHANNELS] {
         discord.policy(bits);
         assert_eq!(asked(), 1, "{bits:#x}");
         discord.policy(bits | POLICY_ALWAYS_ANIMATE);
         assert_eq!(asked(), 0, "another plugin was switched");
      }
   });
}

#[test]
fn threads_share_the_new_list_once_it_is_built() {
   Discord::run(server(), |discord| {
      discord.policy(POLICY_SHOW_HIDDEN_CHANNELS);
      DURING_BUILD.set(Some(Box::new(|| {
         let at = asked_on_another_thread();
         assert!(
            at < LONG_AGO,
            "it would get the list from before the change"
         );
      })));
      discord.open(None);
      assert!(DURING_BUILD.take().is_none());
      assert_eq!(asked_on_another_thread(), NOW);
   });
}

#[test]
fn list_whose_build_failed_is_built_again() {
   Discord::run(server(), |discord| {
      discord.policy(POLICY_SHOW_HIDDEN_CHANNELS);
      PANICS.set(true);
      assert!(catch_unwind(AssertUnwindSafe(|| discord.open(None))).is_err());
      PANICS.set(false);
      discord.open(None);
      assert!(discord.asked_at() < LONG_AGO);
   });
}

#[test]
fn views_ask_for_their_rows_once_after_every_change() {
   const LEFT: usize = 0x1000;
   const RIGHT: usize = 0x2000;
   Discord::run(Vec::new(), |discord| {
      assert!(!discord.change(LEFT, false), "the plugin was never on");
      for bits in [POLICY_SHOW_HIDDEN_CHANNELS, POLICY_SHOW_HIDDEN_VOICE, 0] {
         discord.policy(bits);
         for view in [LEFT, RIGHT] {
            assert!(discord.change(view, false), "first change after {bits:#x}");
            assert!(!discord.change(view, false), "the list is right again");
            assert!(discord.change(view, true), "a change of this very list");
         }
      }

      discord.policy(POLICY_SHOW_HIDDEN_CHANNELS);
      set_last_change_for_tests(Instant::now().checked_sub(Duration::from_secs(62)));
      assert!(!discord.change(LEFT, false), "a minute later all are new");
   });
}

#[test]
fn lists_are_left_alone_once_the_old_ones_are_gone() {
   Discord::run(server(), |discord| {
      assert!(!watches_lists());
      discord.policy(POLICY_SHOW_HIDDEN_CHANNELS);
      assert!(watches_lists());
      let long_ago = Instant::now().checked_sub(Duration::from_secs(62));
      set_last_change_for_tests(long_ago);
      assert!(!watches_lists());
      discord.open(None);
      assert_eq!(discord.asked_at(), NOW);

      // Somebody may join or leave a voice channel at any time.
      discord.policy(POLICY_SHOW_HIDDEN_VOICE_IN_USE);
      set_last_change_for_tests(long_ago);
      assert!(watches_lists());
   });
}

#[test]
fn failure_in_discord_does_not_open_channels_to_the_rest() {
   Discord::run(server(), |discord| {
      let hidden = Channel::new(1, 0, CONNECT);
      discord.policy(POLICY_SHOW_HIDDEN_CHANNELS);
      PANICS.set(true);
      let built = catch_unwind(AssertUnwindSafe(|| discord.open(None)));
      assert!(built.is_err());
      assert_eq!(rights_now(&hidden), CONNECT);
      let left = catch_unwind(AssertUnwindSafe(|| discord.leaves(&hidden)));
      assert!(left.is_err());
      assert_eq!(rights_elsewhere(&hidden), 0);

      PANICS.set(false);
      PERMS_PANIC.set(true);
      let built = catch_unwind(AssertUnwindSafe(|| discord.open(None)));
      assert!(built.is_err(), "Discord has to notice the failure itself");
      assert_eq!(rights_now(&hidden), CONNECT);
   });
}

#[test]
fn page_of_a_hidden_channel_is_closed_while_the_plugin_is_on() {
   // Invite, send, read history, connect, and what the page does not ask for.
   let closed = 1 | (1 << 11) | (1 << 16) | CONNECT;
   let other = (1 << 13) | (1 << 14);
   let rights = |granted| rights_elsewhere(&Channel::new(1, 0, granted));
   Discord::run(Vec::new(), |discord| {
      assert_eq!(rights(closed | other), closed | other);
      discord.policy(POLICY_SHOW_HIDDEN_VOICE);
      assert_eq!(rights(closed | other), other);
      assert_eq!(
         rights(closed | other | VIEW),
         closed | other | VIEW,
         "a channel the account may see"
      );
   });
}

#[test]
fn page_of_a_hidden_channel_stays_open_while_the_plugin_is_on() {
   Discord::run(Vec::new(), |discord| {
      let hidden = Channel::new(1, 0, CONNECT);
      let visible = Channel::new(2, 0, VIEW);
      for (bits, leaves) in [
         (0, true),
         (POLICY_SHOW_HIDDEN_CHANNELS, false),
         (POLICY_SHOW_HIDDEN_VOICE, false),
         (POLICY_ALWAYS_ANIMATE, true),
      ] {
         discord.policy(bits);
         assert_eq!(discord.leaves(&hidden), leaves, "{bits:#x}");
         assert!(!discord.leaves(&visible), "{bits:#x}");
         assert_eq!(rights_elsewhere(&hidden) & VIEW, 0, "{bits:#x}");
      }
   });
}

#[test]
fn hooks_are_attached_together_or_not_at_all() {
   // Without a validated `channel_perms` the cached rights would leak.
   let sigs = Wave3HookSigs {
      channel_list_memo_rva: Some(0x1000),
      channel_list_rows_rva: Some(0x2000),
      channel_access_rva: Some(0x3000),
      ..Default::default()
   };
   Discord::run(Vec::new(), |discord| {
      let sync = || {
         let mut summary = Wave3InstallSummary::default();
         // SAFETY: No address is touched unless all four are known, and
         // `channel_perms` is not registered in tests.
         unsafe {
            sync_hidden_channel_hooks(
               0x1_0000_0000,
               &sigs,
               false,
               &mut SyncOutcome::default(),
               &mut summary,
            );
         }
         (summary.installed, summary.skipped)
      };
      assert_eq!(sync(), (0, 0), "the plugin is off");
      discord.policy(POLICY_SHOW_HIDDEN_CHANNELS);
      assert_eq!(sync(), (0, 1));
   });
}
