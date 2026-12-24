//! Cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) lazy detours of
//! `showHiddenChannels`. What they decide is in `hidden_channels`.
//! - `channel_list_update_rva` brings a list on screen up to date after a
//!   change in the client. Once after the plugin was switched it asks for the
//!   rows even if that change has nothing to do with them.
//! - `channel_list_memo_rva` hands out the finished rows of a server. Rows
//!   built before the plugin was switched are built anew.
//! - `channel_list_rows_rva` builds such rows and marks its thread meanwhile.
//! - `channel_access_rva` answers what the account may do in one channel. On a
//!   marked thread a hidden channel may be viewed.
//! - `channel_perms_rva`, shared with `FakeNitro`, answers the same for the
//!   rest of the client from a cache. The mark is lifted inside of it, or the
//!   cache would keep the changed answer for everybody.
//! - `leaves_channel_rva` answers after every change in the client whether the
//!   open channel has to be left, as one the account may not view would be. It
//!   marks its thread too, for a hidden channel that is open stays open.
//!
//! All arguments are forwarded verbatim. The functions with rows return three
//! machine words, which every supported ABI passes through a hidden pointer, so
//! `extern "C-unwind"` with a struct of that size matches them without a shim.
//!
//! The update runs after any change in the client, on any server. So that
//! nobody has to wait for one, `announce_games_rva` is called without a game
//! after the plugin was switched, which is a change of nothing.

use std::{
   cell::{
      Cell,
      RefCell,
   },
   ffi::c_void,
   sync::{
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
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
   TARGETS,
   hidden_channels::{
      HiddenChannelFilter,
      ListKey,
      Listing,
      Rebuild,
      active_filter,
      outdated,
      view_outdated,
      watches_lists,
   },
   retry::SyncOutcome,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
};

/// A channel the server is about to delete, nobody may do anything there.
const FLAG_SCHEDULED_FOR_DELETION: u32 = 1 << 9;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ThreeWords(pub(super) [usize; 3]);

/// The key of a finished list as the list view passes it. `selected_id` is not
/// set while `selected_tag` is 0.
#[repr(C)]
pub(super) struct RawListKey {
   pub(super) selected_tag: u64,
   pub(super) selected_id:  u64,
   pub(super) flag:         u8,
}

pub(super) type ListFn = unsafe extern "C-unwind" fn(
   *const c_void,
   u64,
   *const RawListKey,
   u64,
   usize,
   usize,
   usize,
   usize,
) -> ThreeWords;
pub(super) type RowsFn =
   unsafe extern "C-unwind" fn(*const c_void, u64, usize, usize, usize, usize) -> ThreeWords;
pub(super) type AccessFn = unsafe extern "C-unwind" fn(*const c_void, *const u8) -> u64;
pub(super) type UpdateFn = unsafe extern "C-unwind" fn(*mut c_void, *const c_void, u32);
pub(super) type LeavesFn = unsafe extern "C-unwind" fn(*const c_void, u64, *const c_void) -> u32;

static ORIG_LIST: AtomicUsize = AtomicUsize::new(0);
static ORIG_ROWS: AtomicUsize = AtomicUsize::new(0);
static ORIG_ACCESS: AtomicUsize = AtomicUsize::new(0);
static ORIG_LEAVES: AtomicUsize = AtomicUsize::new(0);
static ORIG_UPDATE: AtomicUsize = AtomicUsize::new(0);
/// Live address of `announce_games_rva` once [`ORIG_UPDATE`] is set.
static ANNOUNCE_GAMES: AtomicUsize = AtomicUsize::new(0);

thread_local! {
   /// The list this thread is building.
   static LISTING: RefCell<Option<Listing>> = const { RefCell::new(None) };
   /// Whether this thread is finding out if the open channel has to be left.
   static LEAVING: Cell<bool> = const { Cell::new(false) };
}

/// Replaces `LISTING` for one call of Discord's code and puts the previous
/// value back at its end, also when it unwinds.
struct ListingScope(Option<Listing>);

impl ListingScope {
   fn enter(listing: Option<Listing>) -> Self {
      Self(LISTING.replace(listing))
   }
}

impl Drop for ListingScope {
   fn drop(&mut self) {
      LISTING.set(self.0.take());
   }
}

/// The same for `LEAVING`.
struct LeavingScope(bool);

impl LeavingScope {
   fn enter() -> Self {
      Self(LEAVING.replace(true))
   }
}

impl Drop for LeavingScope {
   fn drop(&mut self) {
      LEAVING.set(self.0);
   }
}

pub(super) fn is_leaving() -> bool {
   LEAVING.get()
}

/// Runs `ask`, whose answer Discord keeps for the whole client, as if no list
/// was being built.
pub(crate) fn outside_listing(ask: impl FnOnce() -> u64) -> u64 {
   let listing = LISTING.try_with(|listing| listing.borrow().is_some());
   let _scope = listing.unwrap_or(false).then(|| ListingScope::enter(None));
   ask()
}

/// Has Discord bring its lists up to date now. Without the addresses for that
/// they follow with the next change in the client.
pub(super) fn refresh_if_attached() {
   let announce_games = ANNOUNCE_GAMES.load(Ordering::Acquire);
   if announce_games != 0 {
      // SAFETY: Set from the scanner's address for the running image.
      unsafe {
         crate::actions::refresh_lists(announce_games);
      }
   }
}

/// Lazily attaches the detours while the plugin is on (or `attach_all`), those
/// that ask for new lists last. Attaches none unless the first four are known.
///
/// # Safety
/// Every `Some(rva)` in `sigs` and in the registered `FakeNitroSigs` must point
/// to the matching validated Discord Phoenix function entry in the image loaded
/// at `base_live`.
pub(super) unsafe fn sync_hidden_channel_hooks(
   base_live: usize,
   sigs: &Wave3HookSigs,
   attach_all: bool,
   outcome: &mut SyncOutcome,
   summary: &mut Wave3InstallSummary,
) {
   if !attach_all && active_filter().is_none() {
      return;
   }
   let channel_perms_rva = TARGETS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .as_ref()
      .and_then(|t| t.sigs.channel_perms_rva);
   let (Some(list), Some(rows), Some(access), Some(perms)) = (
      sigs.channel_list_memo_rva,
      sigs.channel_list_rows_rva,
      sigs.channel_access_rva,
      channel_perms_rva,
   ) else {
      summary.skipped += 1;
      return;
   };
   let (perms_detour, perms_slot) = crate::plugins::fakenitro::channel_perms_hook();
   for (rva, detour, slot) in [
      (perms, perms_detour, perms_slot),
      (
         access,
         detour_channel_access as *const () as usize,
         &ORIG_ACCESS,
      ),
      (rows, detour_channel_rows as *const () as usize, &ORIG_ROWS),
      (list, detour_channel_list as *const () as usize, &ORIG_LIST),
   ] {
      // SAFETY: The caller guarantees the entries. The detours have the ABI
      // described at the top of this file, their trampolines are published
      // before patching.
      unsafe {
         attach_if_needed(
            summary,
            true,
            base_live,
            Some(rva),
            detour,
            slot,
            false,
            outcome,
         );
      }
      if slot.load(Ordering::Acquire) == 0 {
         return;
      }
   }
   // SAFETY: As above.
   unsafe {
      attach_if_needed(
         summary,
         true,
         base_live,
         sigs.leaves_channel_rva,
         detour_leaves_channel as *const () as usize,
         &ORIG_LEAVES,
         false,
         outcome,
      );
   }
   if ORIG_UPDATE.load(Ordering::Acquire) != 0 {
      return;
   }
   // SAFETY: As above.
   unsafe {
      attach_if_needed(
         summary,
         true,
         base_live,
         sigs.channel_list_update_rva,
         detour_list_update as *const () as usize,
         &ORIG_UPDATE,
         false,
         outcome,
      );
   }
   if ORIG_UPDATE.load(Ordering::Acquire) == 0 {
      return;
   }
   if let Some(rva) = sigs.announce_games_rva {
      ANNOUNCE_GAMES.store(base_live.wrapping_add(rva as usize), Ordering::Release);
      refresh_if_attached();
   }
}

/// The trampoline of a detour that is running.
fn trampoline(slot: &AtomicUsize) -> usize {
   let addr = slot.load(Ordering::Acquire);
   assert_ne!(addr, 0, "a trampoline is published before its hook");
   addr
}

/// Voice channels with people in them, when the filter asks for that.
///
/// # Safety
/// `state` must be the `State` Discord borrows for the running call.
unsafe fn occupied_channels(
   state: *const c_void,
   guild: u64,
   filter: HiddenChannelFilter,
) -> Option<Vec<u64>> {
   if filter != HiddenChannelFilter::VoiceInUse {
      return None;
   }
   // SAFETY: Forwarded from the caller.
   unsafe { crate::actions::occupied_voice_channels(state as usize, guild) }
}

unsafe extern "C-unwind" fn detour_list_update(
   view: *mut c_void,
   client: *const c_void,
   force: u32,
) {
   let force = force | u32::from(view_outdated(view as usize));
   // SAFETY: Published by `InlineHook::attach_into` for this function.
   let orig: UpdateFn = unsafe { std::mem::transmute(trampoline(&ORIG_UPDATE)) };
   // SAFETY: Discord's own arguments, the last one is a flag.
   unsafe { orig(view, client, force) }
}

unsafe extern "C-unwind" fn detour_channel_list(
   state: *const c_void,
   guild: u64,
   key: *const RawListKey,
   now: u64,
   depends_on: usize,
   guild_ref: usize,
   build: usize,
   refresh: usize,
) -> ThreeWords {
   let rebuild = if watches_lists() && !key.is_null() {
      // SAFETY: Discord passes its live `State` and a key on its stack.
      // `selected_id` is read only when it is set.
      unsafe {
         let occupied = active_filter().and_then(|filter| occupied_channels(state, guild, filter));
         let key = ListKey {
            state: state as usize,
            guild,
            selected: ((*key).selected_tag == 1).then(|| (*key).selected_id),
            flag: (*key).flag,
         };
         outdated(key, occupied.as_deref())
      }
   } else {
      None
   };
   // SAFETY: Published by `InlineHook::attach_into` for this function.
   let orig: ListFn = unsafe { std::mem::transmute(trampoline(&ORIG_LIST)) };
   // SAFETY: Discord's own arguments. Only the time its cache is searched with
   // may be an earlier one, see `Rebuild::since`.
   let list = unsafe {
      orig(
         state,
         guild,
         key,
         rebuild.as_ref().map_or(now, Rebuild::since),
         depends_on,
         guild_ref,
         build,
         refresh,
      )
   };
   if let Some(rebuild) = rebuild {
      rebuild.done();
   }
   list
}

unsafe extern "C-unwind" fn detour_channel_rows(
   state: *const c_void,
   guild: u64,
   selected_tag: usize,
   selected_id: usize,
   now: usize,
   flag: usize,
) -> ThreeWords {
   let _scope = active_filter().map(|filter| {
      ListingScope::enter(Some(Listing {
         filter,
         // SAFETY: Discord passes its live `State`.
         occupied: unsafe { occupied_channels(state, guild, filter) },
      }))
   });
   // SAFETY: Published by `InlineHook::attach_into` for this function.
   let orig: RowsFn = unsafe { std::mem::transmute(trampoline(&ORIG_ROWS)) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(state, guild, selected_tag, selected_id, now, flag) }
}

unsafe extern "C-unwind" fn detour_channel_access(
   context: *const c_void,
   channel: *const u8,
) -> u64 {
   // SAFETY: Published by `InlineHook::attach_into` for this function.
   let orig: AccessFn = unsafe { std::mem::transmute(trampoline(&ORIG_ACCESS)) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   let access = unsafe { orig(context, channel) };
   LISTING
      .try_with(|listing| {
         let listing = listing.borrow();
         let Some(listing) = listing.as_ref() else {
            return access;
         };
         // SAFETY: `channel` is the channel record Discord just answered for.
         // The scanner found this layout in that very function.
         let (guild_tag, flags, kind, id) = unsafe {
            (
               *channel.add(CHANNEL_GUILD_OFF).cast::<u64>(),
               *channel.add(CHANNEL_FLAGS_OFF).cast::<u32>(),
               *channel.add(CHANNEL_KIND_OFF).cast::<u16>(),
               *channel.add(CHANNEL_ID_OFF).cast::<u64>(),
            )
         };
         if guild_tag != 1 || flags & FLAG_SCHEDULED_FOR_DELETION != 0 {
            return access;
         }
         listing.access(access, kind, id)
      })
      .unwrap_or(access)
}

unsafe extern "C-unwind" fn detour_leaves_channel(
   view: *const c_void,
   guild: u64,
   cx: *const c_void,
) -> u32 {
   let _scope = LeavingScope::enter();
   // SAFETY: Published by `InlineHook::attach_into` for this function.
   let orig: LeavesFn = unsafe { std::mem::transmute(trampoline(&ORIG_LEAVES)) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(view, guild, cx) }
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(super) struct TestTrampolines {
   pub(super) list:   ListFn,
   pub(super) rows:   RowsFn,
   pub(super) access: AccessFn,
   pub(super) update: UpdateFn,
   pub(super) leaves: LeavesFn,
}

#[cfg(test)]
pub(super) fn set_announce_games_for_tests(addr: usize) {
   ANNOUNCE_GAMES.store(addr, Ordering::Release);
}

/// Runs `f` with the detours in front of the given functions.
#[cfg(test)]
pub(super) fn with_detours_for_tests<R>(
   orig: TestTrampolines,
   f: impl FnOnce(TestTrampolines) -> R,
) -> R {
   struct Restore([usize; 5]);
   impl Drop for Restore {
      fn drop(&mut self) {
         for (slot, addr) in [
            &ORIG_LIST,
            &ORIG_ROWS,
            &ORIG_ACCESS,
            &ORIG_UPDATE,
            &ORIG_LEAVES,
         ]
         .into_iter()
         .zip(self.0)
         {
            slot.store(addr, Ordering::Release);
         }
      }
   }
   let _restore = Restore([
      ORIG_LIST.swap(orig.list as *const () as usize, Ordering::AcqRel),
      ORIG_ROWS.swap(orig.rows as *const () as usize, Ordering::AcqRel),
      ORIG_ACCESS.swap(orig.access as *const () as usize, Ordering::AcqRel),
      ORIG_UPDATE.swap(orig.update as *const () as usize, Ordering::AcqRel),
      ORIG_LEAVES.swap(orig.leaves as *const () as usize, Ordering::AcqRel),
   ]);
   f(TestTrampolines {
      list:   detour_channel_list,
      rows:   detour_channel_rows,
      access: detour_channel_access,
      update: detour_list_update,
      leaves: detour_leaves_channel,
   })
}
