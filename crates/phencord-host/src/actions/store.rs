//! Hook-depth safety guard, macOS current-user layout verification,
//! canary-guarded `CacheReadGuard`, and read-guarded `StoreView` execution.

use std::{
   cell::Cell,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::atomic::{
      AtomicU8,
      AtomicU64,
      Ordering,
   },
};

use phencord_sigscan::ActionSigs;

use super::{
   abi::{
      self,
      OutBuf,
   },
   app::{
      self,
      ResolvedActions,
   },
   jobs,
   store_addrs::{
      self,
      ResolvedStoreActions,
   },
   store_read,
};
use crate::plugins::api::actions::{
   StoreChannel,
   StoreGuild,
   StoreMember,
   StoreReadState,
   StoreRelationship,
   StoreRole,
   StoreUser,
   StoreView,
   StoreVoiceState,
};

/// `Arc<Client>` lives at `shared + 0x20` on both Windows x64 and macOS arm64.
pub(super) const SHARED_CLIENT_SLOT_OFF: usize = 0x20;
/// `CacheLock` sits at `store_arc + 0x10`; `State` sits immediately after at
/// `lock + 0x10`.
const STORE_LOCK_OFF: usize = 0x10;
const LOCK_TO_STATE_OFF: usize = 0x10;

/// macOS current-user verification state: `0 = Pending`, `1 = Verified`, `2 =
/// Disabled`.
const MAC_PENDING: u8 = 0;
const MAC_VERIFIED: u8 = 1;
const MAC_DISABLED: u8 = 2;
static MAC_STATE: AtomicU8 = AtomicU8::new(MAC_PENDING);

/// Diagnostic counters for hook-deferral and synchronous hook-refusal checks.
static DEFERRED_FROM_HOOK: AtomicU64 = AtomicU64::new(0);
static REFUSED_IN_HOOK: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Re-entrancy depth of active Discord hooks (`on_ui`, `on_ui_text`, `on_ui_action`,
    /// `on_gateway_event`, message hooks, presence hook) on the current thread. Non-zero forbids
    /// taking Discord's `State` read guard synchronously on this thread (a waiting writer would
    /// deadlock).
    static HOOK_DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// RAII scope marking the current thread as inside a Discord hook callback.
pub(crate) struct HookScopeGuard {
   _not_send: std::marker::PhantomData<*mut ()>,
}

/// Marks the current thread as executing inside a Discord hook until the
/// returned guard drops.
#[must_use]
pub(crate) fn enter_hook_scope() -> HookScopeGuard {
   HOOK_DEPTH.with(|d| d.set(d.get().saturating_add(1)));
   HookScopeGuard {
      _not_send: std::marker::PhantomData,
   }
}

impl Drop for HookScopeGuard {
   fn drop(&mut self) {
      HOOK_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
   }
}

/// Returns `true` when the current thread is inside any Discord hook callback.
pub(super) fn in_hook_scope() -> bool {
   HOOK_DEPTH.with(|d| d.get() > 0)
}

#[allow(dead_code)]
pub(crate) fn deferred_from_hook_count() -> u64 {
   DEFERRED_FROM_HOOK.load(Ordering::Acquire)
}

#[allow(dead_code)]
pub(crate) fn refused_in_hook_count() -> u64 {
   REFUSED_IN_HOOK.load(Ordering::Acquire)
}

/// Initializes live store/REST/ops addresses from sigscan at loader bootstrap.
///
/// # Safety
/// Every RVA in `sigs` must come from a `ScanReport` of the current process
/// image at `base_live`.
pub(super) unsafe fn init(base_live: usize, sigs: &ActionSigs) {
   store_addrs::store_from_sigs(base_live, sigs);
   MAC_STATE.store(MAC_PENDING, Ordering::Release);
}

pub(super) fn store_addrs() -> Option<ResolvedStoreActions> {
   store_addrs::store_addrs()
}

/// Validates macOS `State` layout once against `READY.user.id` before allowing
/// any store getter. On non-macOS (`enforce == false`) always allows reads. On
/// macOS (`enforce == true`), stays fail-closed until `READY` supplies a user
/// id, and permanently disables getters on mismatch.
pub(super) fn validate_current_user_gate(
   enforce: bool,
   state: &AtomicU8,
   ready_uid: Option<u64>,
   read_store_uid: impl FnOnce() -> Option<u64>,
) -> bool {
   if !enforce {
      return true;
   }
   match state.load(Ordering::Acquire) {
      MAC_VERIFIED => return true,
      MAC_DISABLED => return false,
      _ => {},
   }
   let Some(expected) = ready_uid.filter(|&id| id != 0) else {
      return false;
   };
   let actual = read_store_uid();
   if actual == Some(expected) {
      state.store(MAC_VERIFIED, Ordering::Release);
      log::info!("actions::store: verified macOS current_user entry against READY id {expected}");
      true
   } else {
      state.store(MAC_DISABLED, Ordering::Release);
      log::error!(
         "actions::store: macOS current_user mismatch (ready={expected}, store={actual:?}); disabling store getters for this session"
      );
      false
   }
}

/// RAII guard for Discord's 32-byte `CacheReadGuard` (with 16-byte headroom and
/// canary), guaranteeing `read_unlock` runs even on panic or canary failure.
pub(super) struct StoreReadGuard {
   raw:       OutBuf<0x30>,
   unlock_fn: usize,
}

impl StoreReadGuard {
   /// Acquires Discord's `State` read guard via `CacheLock::read(out 0x20,
   /// lock, &Location)`.
   ///
   /// # Safety
   /// Caller must NOT hold Discord's `State` lock on this thread (never inside
   /// a hook); `lock_ptr`, `loc`, `lock_fn`, and `unlock_fn` must be verified
   /// live pointers.
   pub(super) unsafe fn acquire(
      lock_ptr: usize,
      loc: usize,
      lock_fn: usize,
      unlock_fn: usize,
   ) -> Option<Self> {
      let mut raw = OutBuf::<0x30>::new();
      // SAFETY: `lock_fn` is `CacheLock::read(out 0x20, lock, loc)` verified by
      // sigscan.
      unsafe { abi::call_sret_2(lock_fn, raw.as_mut_ptr(), lock_ptr, loc) };
      let guard = Self { raw, unlock_fn };
      if !guard.raw.check_canary("CacheLock::read") {
         drop(guard);
         return None;
      }
      Some(guard)
   }
}

impl Drop for StoreReadGuard {
   fn drop(&mut self) {
      // SAFETY: `unlock_fn` is `drop_in_place::<CacheReadGuard>(&mut guard)`
      // matching `acquire`.
      unsafe {
         let unlock: unsafe extern "C" fn(*mut u8) = std::mem::transmute(self.unlock_fn);
         unlock(self.raw.as_mut_ptr());
      }
   }
}

/// Internal backing for [`StoreView`], supporting live Discord `State` and
/// unit-test mocks.
pub(crate) enum StoreBackend<'a> {
   Live(LiveStoreRef<'a>),
   #[cfg(test)]
   Mock(&'a super::tests_store::MockStore),
}

pub(crate) struct LiveStoreRef<'a> {
   state_ptr: usize,
   addrs:     &'a ResolvedStoreActions,
}

impl StoreBackend<'_> {
   pub(crate) fn current_user(&self) -> Option<StoreUser> {
      match self {
         // SAFETY: `StoreView` borrows a live `State` while `StoreReadGuard` is
         // held.
         Self::Live(l) => unsafe { store_read::read_current_user(l.state_ptr, l.addrs) },
         #[cfg(test)]
         Self::Mock(m) => m.current_user.clone(),
      }
   }

   pub(crate) fn user(&self, id: u64) -> Option<StoreUser> {
      match self {
         // SAFETY: `StoreView` borrows a live `State` while `StoreReadGuard` is
         // held.
         Self::Live(l) => unsafe { store_read::read_user(l.state_ptr, l.addrs, id) },
         #[cfg(test)]
         Self::Mock(m) => m.users.get(&id).cloned(),
      }
   }

   pub(crate) fn channel(&self, id: u64) -> Option<StoreChannel> {
      match self {
         // SAFETY: `StoreView` borrows a live `State` while `StoreReadGuard` is
         // held.
         Self::Live(l) => unsafe { store_read::read_channel(l.state_ptr, l.addrs, id) },
         #[cfg(test)]
         Self::Mock(m) => m.channels.get(&id).cloned(),
      }
   }

   pub(crate) fn guild(&self, id: u64) -> Option<StoreGuild> {
      match self {
         // SAFETY: `StoreView` borrows a live `State` while `StoreReadGuard` is
         // held.
         Self::Live(l) => unsafe { store_read::read_guild(l.state_ptr, l.addrs, id) },
         #[cfg(test)]
         Self::Mock(m) => m.guilds.get(&id).cloned(),
      }
   }

   pub(crate) fn guild_ids(&self) -> Vec<u64> {
      match self {
         // SAFETY: `StoreView` borrows a live `State` while `StoreReadGuard` is
         // held.
         Self::Live(l) => unsafe { store_read::read_guild_ids(l.state_ptr, l.addrs) },
         #[cfg(test)]
         Self::Mock(m) => m.guilds.keys().copied().collect(),
      }
   }

   pub(crate) fn member(&self, guild_id: u64, user_id: u64) -> Option<StoreMember> {
      match self {
         // SAFETY: `StoreView` borrows a live `State` while `StoreReadGuard` is
         // held.
         Self::Live(l) => unsafe {
            store_read::read_member(l.state_ptr, l.addrs, guild_id, user_id)
         },
         #[cfg(test)]
         Self::Mock(m) => m.members.get(&(guild_id, user_id)).cloned(),
      }
   }

   pub(crate) fn roles(&self, guild_id: u64) -> Vec<StoreRole> {
      match self {
         // SAFETY: `StoreView` borrows a live `State` while `StoreReadGuard` is
         // held.
         Self::Live(l) => unsafe { store_read::read_roles(l.state_ptr, l.addrs, guild_id) },
         #[cfg(test)]
         Self::Mock(m) => m.roles.get(&guild_id).cloned().unwrap_or_default(),
      }
   }

   pub(crate) fn relationships(&self) -> Vec<StoreRelationship> {
      match self {
         // SAFETY: `StoreView` borrows a live `State` while `StoreReadGuard` is
         // held.
         Self::Live(l) => unsafe { store_read::read_relationships(l.state_ptr, l.addrs) },
         #[cfg(test)]
         Self::Mock(m) => m.relationships.clone(),
      }
   }

   pub(crate) fn read_state(&self, channel_id: u64) -> Option<StoreReadState> {
      match self {
         // SAFETY: `StoreView` borrows a live `State` while `StoreReadGuard` is
         // held.
         Self::Live(l) => unsafe { store_read::read_read_state(l.state_ptr, l.addrs, channel_id) },
         #[cfg(test)]
         Self::Mock(m) => m.read_states.get(&channel_id).cloned(),
      }
   }

   pub(crate) fn voice_states(&self, guild_id: u64) -> Vec<StoreVoiceState> {
      match self {
         // SAFETY: `StoreView` borrows a live `State` while `StoreReadGuard` is
         // held.
         Self::Live(l) => unsafe { store_read::read_voice_states(l.state_ptr, l.addrs, guild_id) },
         #[cfg(test)]
         Self::Mock(m) => m.voice_states.get(&guild_id).cloned().unwrap_or_default(),
      }
   }

   pub(crate) fn voice_guilds_of(&self, user_id: u64) -> Vec<u64> {
      match self {
         // SAFETY: `StoreView` borrows a live `State` while `StoreReadGuard` is
         // held.
         Self::Live(l) => unsafe {
            store_read::read_voice_guilds_of(l.state_ptr, l.addrs, user_id)
         },
         #[cfg(test)]
         Self::Mock(m) => m.voice_guilds.get(&user_id).cloned().unwrap_or_default(),
      }
   }
}

/// Executes `f(&StoreView)` under Discord's read guard, refusing
/// unconditionally if called from inside a hook or if macOS layout validation
/// fails. Always releases the guard before returning.
pub(super) fn execute_read_under_guard<R>(
   f: impl FnOnce(&StoreView<'_>) -> R,
   app_ptr: usize,
   core: &ResolvedActions,
   st: &ResolvedStoreActions,
) -> Option<R> {
   if in_hook_scope() {
      REFUSED_IN_HOOK.fetch_add(1, Ordering::Relaxed);
      log::error!("actions::read refused synchronously inside a Discord hook");
      return None;
   }
   #[cfg(test)]
   if super::tests_store::has_mock_store() {
      return super::tests_store::run_mock_store_read(f);
   }
   let (Some(store_off), Some(lock_fn), Some(unlock_fn), Some(loc)) = (
      st.client_store_off,
      st.read_lock,
      st.read_unlock,
      core.location,
   ) else {
      return None;
   };
   if cfg!(target_os = "macos") && MAC_STATE.load(Ordering::Acquire) == MAC_DISABLED {
      return None;
   }

   // SAFETY: Running on Discord's UI thread inside `with_app_update` outside
   // any hook; `first_account_shared -> *client -> *(client + store_off)` is
   // Discord's `Arc<CacheLock<State>>`.
   unsafe {
      let shared = app::first_account_shared(app_ptr, core)?;
      let client_arc = *((shared + SHARED_CLIENT_SLOT_OFF) as *const usize);
      if client_arc < 0x10000 {
         return None;
      }
      let store_arc = *((client_arc + store_off) as *const usize);
      if store_arc < 0x10000 {
         return None;
      }
      let lock_ptr = store_arc + STORE_LOCK_OFF;
      let state_ptr = lock_ptr + LOCK_TO_STATE_OFF;

      let guard = StoreReadGuard::acquire(lock_ptr, loc, lock_fn, unlock_fn)?;
      let ready_uid = crate::plugins::account_of_state(state_ptr);
      let allowed =
         validate_current_user_gate(cfg!(target_os = "macos"), &MAC_STATE, ready_uid, || {
            store_read::read_current_user(state_ptr, st).map(|u| u.id)
         });
      if !allowed {
         drop(guard);
         return None;
      }
      let view = StoreView::new(StoreBackend::Live(LiveStoreRef {
         state_ptr,
         addrs: st,
      }));
      let out = panic::catch_unwind(AssertUnwindSafe(|| f(&view)));
      drop(guard);
      match out {
         Ok(val) => Some(val),
         Err(_) => {
            log::error!("actions::read: panic inside plugin reader (read guard released)");
            None
         },
      }
   }
}

/// Voice channels of a server somebody is connected to, in ascending order.
/// `None` where the layout of `State` is not known or not yet verified.
///
/// # Safety
/// `state_ptr` must be null or the `State` Discord itself borrows for the call
/// the current hook sits in.
pub(crate) unsafe fn occupied_voice_channels(state_ptr: usize, guild_id: u64) -> Option<Vec<u64>> {
   let addrs = store_addrs()?;
   addrs.guilds_off?;
   if state_ptr < 0x10000 {
      return None;
   }
   // SAFETY: Discord's borrow of `State` outlives this call.
   let mut ids: Vec<u64> = unsafe {
      let ready_uid = crate::plugins::account_of_state(state_ptr);
      let allowed =
         validate_current_user_gate(cfg!(target_os = "macos"), &MAC_STATE, ready_uid, || {
            store_read::read_current_user(state_ptr, &addrs).map(|u| u.id)
         });
      if !allowed {
         return None;
      }
      store_read::read_voice_states(state_ptr, &addrs, guild_id)
   }
   .into_iter()
   .map(|state| state.channel_id)
   .collect();
   ids.sort_unstable();
   ids.dedup();
   Some(ids)
}

/// Looks up `channel_id`'s owning guild ID (`Some(Some(gid))` for guild
/// channels, `Some(None)` for DMs or uncached channels, or `None` when the
/// store is unavailable) while already inside `app::with_app_update`.
pub(super) fn lookup_channel_guild_in_update(
   app_ptr: usize,
   core: &ResolvedActions,
   channel_id: u64,
) -> Option<Option<u64>> {
   if in_hook_scope() || channel_id == 0 {
      return None;
   }
   let st = store_addrs()?;
   if !st.has_store_read(core) {
      return None;
   }
   execute_read_under_guard(
      move |view| view.channel(channel_id).and_then(|c| c.guild_id),
      app_ptr,
      core,
      &st,
   )
}

/// Schedules a read-guarded store snapshot on Discord's UI thread (never runs
/// inside a hook), then passes the owned result to `cb` outside both the read
/// guard and the App update wrapper. Returns `true` iff queued.
pub(crate) fn read<R: Send + 'static>(
   f: impl FnOnce(&StoreView<'_>) -> R + Send + 'static,
   cb: impl FnOnce(Option<R>) + Send + 'static,
) -> bool {
   if in_hook_scope() {
      DEFERRED_FROM_HOOK.fetch_add(1, Ordering::Relaxed);
   }
   let Some(core) = app::addrs_if_ready() else {
      return false;
   };
   let Some(st) = store_addrs() else {
      app::warn_once(
         app::WARN_STORE_READ,
         "actions::read skipped (store addresses not initialized)",
      );
      return false;
   };
   if !st.has_store_read(&core) {
      app::warn_once(
         app::WARN_STORE_READ,
         "actions::read skipped (missing scanner addresses)",
      );
      return false;
   }
   jobs::enqueue(Box::new(move || {
      let Some(cur_st) = store_addrs() else {
         cb(None);
         return;
      };
      let res = app::with_app_update(|app_ptr, a| execute_read_under_guard(f, app_ptr, a, &cur_st))
         .flatten();
      // `StoreReadGuard` and `with_app_update` are both released before `cb`
      // runs.
      cb(res);
   }))
}

#[cfg(test)]
pub(super) fn reset_store_state_for_tests() {
   MAC_STATE.store(MAC_PENDING, Ordering::Release);
   DEFERRED_FROM_HOOK.store(0, Ordering::Release);
   REFUSED_IN_HOOK.store(0, Ordering::Release);
}
