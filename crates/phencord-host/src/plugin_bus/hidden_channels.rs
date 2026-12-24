//! What `showHiddenChannels` changes in the channel list of a server. The hooks
//! are in `hidden_channels_hooks`.
//!
//! Discord's servers send a channel the account may not view without its name
//! and topic, and the client leaves it out of the list. With the plugin on, the
//! builder of the list alone is told that such a channel may be viewed, Discord
//! then draws it as "No Access" with a lock. The page of such a channel is a
//! closed one and stays until the user leaves it. Every other part of the
//! client still gets the real answer, so nothing is requested from hidden
//! channels.

use std::{
   sync::{
      Mutex,
      PoisonError,
      RwLock,
      atomic::{
         AtomicU32,
         AtomicU64,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use super::{
   hidden_channels_hooks::is_leaving,
   wave3_policy::{
      POLICY_SHOW_HIDDEN_CHANNELS,
      POLICY_SHOW_HIDDEN_VOICE,
      POLICY_SHOW_HIDDEN_VOICE_IN_USE,
      policy_bits,
   },
};

const CREATE_INSTANT_INVITE: u64 = 1 << 0;
const VIEW_CHANNEL: u64 = 1 << 10;
const SEND_MESSAGES: u64 = 1 << 11;
const READ_MESSAGE_HISTORY: u64 = 1 << 16;
const CONNECT: u64 = 1 << 20;

/// Rights Discord asks for one by one on the page and on the row of a channel.
/// Without the plugin neither can be reached while the channel is hidden, so
/// nothing there looks at `VIEW_CHANNEL` first: the message box would open and
/// the page would claim to show the start of the channel.
const PAGE_RIGHTS: u64 = CREATE_INSTANT_INVITE | SEND_MESSAGES | READ_MESSAGE_HISTORY | CONNECT;

/// Which hidden channels the list shows (setting `channelFilter`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HiddenChannelFilter {
   All,
   /// Voice and stage channels.
   Voice,
   /// Voice and stage channels somebody is connected to.
   VoiceInUse,
}

/// The filter in force, `None` while the plugin is off.
pub(super) fn active_filter() -> Option<HiddenChannelFilter> {
   let bits = policy_bits();
   if bits & POLICY_SHOW_HIDDEN_CHANNELS != 0 {
      Some(HiddenChannelFilter::All)
   } else if bits & POLICY_SHOW_HIDDEN_VOICE != 0 {
      Some(HiddenChannelFilter::Voice)
   } else if bits & POLICY_SHOW_HIDDEN_VOICE_IN_USE != 0 {
      Some(HiddenChannelFilter::VoiceInUse)
   } else {
      None
   }
}

/// The build of one channel list: which hidden channels it gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Listing {
   pub(super) filter:   HiddenChannelFilter,
   /// Voice channels somebody is connected to. `None` when that cannot be read
   /// on this platform, the filter then keeps the empty ones too.
   pub(super) occupied: Option<Vec<u64>>,
}

impl Listing {
   /// The rights in a server channel as the list builder sees them. A hidden
   /// category stays hidden, the builder adds it when it gets one of its
   /// channels.
   pub(super) fn access(&self, access: u64, kind: u16, channel_id: u64) -> u64 {
      if access & VIEW_CHANNEL != 0 {
         return access;
      }
      let shown = match kind {
         // Text, announcement, directory, forum and media channels.
         0 | 5 | 14 | 15 | 16 => self.filter == HiddenChannelFilter::All,
         // Voice and stage channels.
         2 | 13 => {
            self.filter != HiddenChannelFilter::VoiceInUse
               || self
                  .occupied
                  .as_ref()
                  .is_none_or(|ids| ids.contains(&channel_id))
         },
         _ => false,
      };
      if shown { access | VIEW_CHANNEL } else { access }
   }
}

/// The rights a channel page and row work with, and Discord when it decides
/// whether to leave the open channel.
pub(crate) fn page_access(access: u64) -> u64 {
   if access & VIEW_CHANNEL != 0 || active_filter().is_none() {
      access
   } else if is_leaving() {
      access | VIEW_CHANNEL
   } else {
      access & !PAGE_RIGHTS
   }
}

// ---------------------------------------------------------------------------
// Lists built before a change
// ---------------------------------------------------------------------------

/// Discord keeps a finished list until something changes in the server, at the
/// longest until the next full minute of its clock.
const LIST_LIFETIME: Duration = Duration::from_secs(61);
/// Lists and views remembered. A forgotten one is only built once more.
const MAX_REMEMBERED: usize = 64;

/// Counts how often the plugin was switched or its filter changed.
static GENERATION: AtomicU32 = AtomicU32::new(0);
/// When that last happened, `None` until the plugin is first switched on.
static LAST_CHANGE: RwLock<Option<Instant>> = RwLock::new(None);
/// The next time to ask Discord's cache with, see [`Rebuild::since`].
static STAMP: AtomicU64 = AtomicU64::new(1 << 40);

/// What Discord keeps a finished list under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ListKey {
   /// The address of Discord's `State`. Every signed-in account has its own,
   /// with its own finished lists.
   pub(super) state:    usize,
   pub(super) guild:    u64,
   pub(super) selected: Option<u64>,
   pub(super) flag:     u8,
}

/// What a finished list was built with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BuiltWith {
   generation: u32,
   /// `None` when nobody could tell who is in voice: such a list has the empty
   /// channels, too.
   occupied:   Option<u64>,
}

/// The finished lists. Discord asks for them on several threads, which share
/// one cache.
static BUILT: Mutex<Vec<(ListKey, BuiltWith)>> = Mutex::new(Vec::new());

/// The views brought up to date since the change counted in the first field.
static UPDATED_VIEWS: Mutex<(u32, Vec<usize>)> = Mutex::new((0, Vec::new()));

/// Every finished list may be wrong from now on.
pub(super) fn lists_changed() {
   *LAST_CHANGE.write().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
   GENERATION.fetch_add(1, Ordering::AcqRel);
   super::hidden_channels_hooks::refresh_if_attached();
}

/// Whether a list from before the last change can still be around.
fn changed_lately() -> bool {
   let last = *LAST_CHANGE.read().unwrap_or_else(PoisonError::into_inner);
   last.is_some_and(|at| at.elapsed() < LIST_LIFETIME)
}

/// Whether the hooks have to look at a list request at all: not once every list
/// built before the last change is gone, unless people joining and leaving
/// voice channels change the lists.
pub(super) fn watches_lists() -> bool {
   changed_lately() || active_filter() == Some(HiddenChannelFilter::VoiceInUse)
}

/// Whether a list on screen has to ask for its rows although nothing changed
/// for Discord: once for every view after each change.
pub(super) fn view_outdated(view: usize) -> bool {
   if !changed_lately() {
      return false;
   }
   let generation = GENERATION.load(Ordering::Acquire);
   let mut updated = UPDATED_VIEWS.lock().unwrap_or_else(PoisonError::into_inner);
   if updated.0 != generation {
      *updated = (generation, Vec::new());
   }
   if updated.1.contains(&view) {
      return false;
   }
   if updated.1.len() < MAX_REMEMBERED {
      updated.1.push(view);
   }
   true
}

/// A list that has to be built anew.
pub(super) struct Rebuild {
   key:  ListKey,
   with: BuiltWith,
}

/// The list for `key` when it was not built since the last change.
pub(super) fn outdated(key: ListKey, occupied: Option<&[u64]>) -> Option<Rebuild> {
   let with = BuiltWith {
      generation: GENERATION.load(Ordering::Acquire),
      occupied:   occupied.map(fingerprint),
   };
   let built = BUILT.lock().unwrap_or_else(PoisonError::into_inner);
   (!built.contains(&(key, with))).then_some(Rebuild { key, with })
}

impl Rebuild {
   /// The time to ask Discord's cache with.
   ///
   /// The cache answers only with lists built at or before the time it is asked
   /// for. A time before all of them makes it build the list anew, with the
   /// real time, and keep the result as built back then, which later requests
   /// accept. Every such time is earlier than the previous one.
   pub(super) fn since(&self) -> u64 {
      STAMP.fetch_sub(1, Ordering::Relaxed)
   }

   /// The list is built, other threads may take it from the cache now.
   pub(super) fn done(self) {
      let mut built = BUILT.lock().unwrap_or_else(PoisonError::into_inner);
      if let Some((_, with)) = built.iter_mut().find(|(key, _)| *key == self.key) {
         *with = self.with;
         return;
      }
      if built.len() >= MAX_REMEMBERED {
         built.clear();
      }
      built.push((self.key, self.with));
   }
}

/// FNV-1a over the ids.
fn fingerprint(ids: &[u64]) -> u64 {
   ids.iter()
      .flat_map(|id| id.to_le_bytes())
      .fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
         (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
      })
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   set_last_change_for_tests(None);
   BUILT.lock().unwrap_or_else(PoisonError::into_inner).clear();
   *UPDATED_VIEWS.lock().unwrap_or_else(PoisonError::into_inner) = (0, Vec::new());
}

#[cfg(test)]
pub(super) fn set_last_change_for_tests(at: Option<Instant>) {
   *LAST_CHANGE.write().unwrap_or_else(PoisonError::into_inner) = at;
}
