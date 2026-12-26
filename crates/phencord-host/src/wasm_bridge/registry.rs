//! Decoupled leaf snapshots, grant-to-HookCaps mapping, and shadow-exclusion
//! policy.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeSet,
      HashSet,
   },
   sync::{
      LazyLock,
      PoisonError,
      RwLock,
      atomic::{
         AtomicU32,
         AtomicU64,
         AtomicUsize,
         Ordering,
      },
   },
};

use phencord_sdk::{
   types::Grant,
   types_v2::GrantV2,
};
use phencord_wasm_host::{
   GrantSet,
   PluginHealth,
   WasmPluginHost,
};

use super::v2_policy_state;
use crate::plugins::api::HookCaps;

pub(super) static WASM_ACTIVE_CAPS: AtomicU32 = AtomicU32::new(0);
pub(super) static WASM_ACTIVE_GRANTS: AtomicU32 = AtomicU32::new(0);
pub(super) static WASM_ACTIVE_GRANTS_U64: AtomicU64 = AtomicU64::new(0);
/// ABI v2 grants of plugins that are chosen and do not run yet.
static STARTING_GRANTS: AtomicU64 = AtomicU64::new(0);
pub(super) static WASM_SHADOWED_COUNT: AtomicUsize = AtomicUsize::new(0);
pub(super) static WASM_ACTIVE_COUNT: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
static TEST_EXTRA_GRANTS_U64: AtomicU64 = AtomicU64::new(0);

/// Decoupled leaf snapshots so `is_shadowed()` and `is_plugin_active()` never
/// lock `BRIDGE`.
static SHADOWED_IDS: LazyLock<RwLock<HashSet<String>>> =
   LazyLock::new(|| RwLock::new(HashSet::new()));
static ACTIVE_IDS: LazyLock<RwLock<HashSet<String>>> =
   LazyLock::new(|| RwLock::new(HashSet::new()));
static UI_MOUSE_GRANT_IDS: LazyLock<RwLock<HashSet<String>>> =
   LazyLock::new(|| RwLock::new(HashSet::new()));
static DISCORD_REST_WRITE_IDS: LazyLock<RwLock<HashSet<String>>> =
   LazyLock::new(|| RwLock::new(HashSet::new()));
static MESSAGE_ACTIONS_GRANT_IDS: LazyLock<RwLock<HashSet<String>>> =
   LazyLock::new(|| RwLock::new(HashSet::new()));
static DISCORD_REST_READ_IDS: LazyLock<RwLock<HashSet<String>>> =
   LazyLock::new(|| RwLock::new(HashSet::new()));

pub(super) fn set_shadowed_snapshot(next: HashSet<String>) -> bool {
   let mut guard = SHADOWED_IDS.write().unwrap_or_else(PoisonError::into_inner);
   let changed = *guard != next;
   let len = next.len();
   *guard = next;
   WASM_SHADOWED_COUNT.store(len, Ordering::Release);
   changed
}

/// Publishes the plugins of `host` that run or are about to, and what they may
/// do.
pub(super) fn publish_plugins(host: Option<&WasmPluginHost>) {
   let mut active_set = HashSet::new();
   let mut ui_mouse_ids = HashSet::new();
   let mut rest_write_ids = HashSet::new();
   let mut message_actions_ids = HashSet::new();
   let mut rest_read_ids = HashSet::new();
   let mut gw_events = BTreeSet::new();
   let mut starting = GrantSet::EMPTY;
   let mut starting_rest_readers = BTreeSet::new();
   let grants = host.map_or(GrantSet::EMPTY, |host| {
      let mut combined = host.active_grants();
      for m in host.discovered_manifests() {
         if is_shadow_forbidden(&m.id) {
            continue;
         }
         // Discord's events wait for a plugin that is about to start.
         let is_starting = host.is_starting(&m.id);
         let is_active = host.is_active(&m.id) || is_starting;
         let needs_restart = matches!(host.plugin_health(&m.id), PluginHealth::NeedsRestart);
         if is_active {
            active_set.insert(crate::plugins::canonical_plugin_id(&m.id).to_owned());
         }
         // Preserve grants/caps while a plugin awaits lazy auto-restart
         // after a transient trap.
         if is_active || needs_restart {
            combined |= GrantSet::from_grants(&m.needs);
            if let Some(m2) = host.manifest_v2(&m.id) {
               combined |= GrantSet::from_grants_v2(&m2.needs_v2);
               if is_starting {
                  starting |= GrantSet::from_grants_v2(&m2.needs_v2);
                  if m2.needs_v2.contains(&GrantV2::DiscordRestIntercept) {
                     starting_rest_readers.insert(m.id.clone());
                  }
               }
               if m2.needs_v2.contains(&GrantV2::UiTapMouse) {
                  ui_mouse_ids.insert(m.id.clone());
               }
               if m2.needs_v2.contains(&GrantV2::DiscordRestWrite) {
                  rest_write_ids.insert(m.id.clone());
               }
               if m2.needs_v2.contains(&GrantV2::MessageActions) {
                  message_actions_ids.insert(m.id.clone());
               }
               if m2.needs_v2.contains(&GrantV2::DiscordRestRead) {
                  rest_read_ids.insert(m.id.clone());
               }
               if m.needs.contains(&Grant::Gateway) {
                  gw_events.extend(m2.gateway_events.iter().cloned());
               }
            }
         }
      }
      combined
   });
   v2_policy_state::set_active_gateway_events_mask(v2_policy_state::compute_gateway_events_mask(
      &gw_events,
   ));
   let track_channel = grants.contains(Grant::OutgoingMessage)
      || grants.contains(Grant::EditMessage)
      || grants.contains(Grant::IncomingMessage)
      || grants.contains_v2(GrantV2::Keybind)
      || grants.contains_v2(GrantV2::Navigation);
   crate::actions::set_active_channel_tracking(track_channel);
   publish_message_actions_grant_ids(message_actions_ids);
   publish_discord_rest_read_ids(rest_read_ids);
   publish_active_snapshot(active_set, ui_mouse_ids, rest_write_ids, grants);
   STARTING_GRANTS.store(starting.bits_u64(), Ordering::SeqCst);
   if !awaits_plugin_with(GrantV2::PresenceControl) {
      v2_policy_state::publish_held_back_activity();
   }
   crate::wasm_v2_io::state::set_awaited_rest_readers(starting_rest_readers);
}

/// Fast lock-free check whether a plugin holding `grant` is chosen and does not
/// run yet. Nobody knows what it will do with the grant.
#[inline]
pub(crate) fn awaits_plugin_with(grant: GrantV2) -> bool {
   (STARTING_GRANTS.load(Ordering::SeqCst) & GrantSet::bit_v2(grant)) != 0
}

pub(super) fn publish_active_snapshot(
   active_set: HashSet<String>,
   ui_mouse_ids: HashSet<String>,
   rest_write_ids: HashSet<String>,
   grants: GrantSet,
) {
   #[cfg(test)]
   let grants =
      GrantSet::from_bits_u64(grants.bits_u64() | TEST_EXTRA_GRANTS_U64.load(Ordering::Acquire));
   let caps = grants_to_hook_caps(grants);
   let active_len = active_set.len();
   *ACTIVE_IDS.write().unwrap_or_else(PoisonError::into_inner) = active_set;
   *UI_MOUSE_GRANT_IDS
      .write()
      .unwrap_or_else(PoisonError::into_inner) = ui_mouse_ids;
   *DISCORD_REST_WRITE_IDS
      .write()
      .unwrap_or_else(PoisonError::into_inner) = rest_write_ids;
   WASM_ACTIVE_COUNT.store(active_len, Ordering::Release);
   WASM_ACTIVE_GRANTS.store(grants.bits(), Ordering::Release);
   WASM_ACTIVE_GRANTS_U64.store(grants.bits_u64(), Ordering::Release);
   WASM_ACTIVE_CAPS.store(caps.0, Ordering::Release);
}

/// Returns `true` for core, API, `required = true`, and `fakeNitro` plugin IDs
/// that `.wasm` plugins are strictly forbidden from shadowing or overriding.
pub(crate) fn is_shadow_forbidden(id: &str) -> bool {
   let cid = crate::plugins::canonical_plugin_id(id);
   if cid.starts_with("_core/")
      || cid.starts_with("_api/")
      || cid == crate::plugins::FAKENITRO_SPEC.id
   {
      return true;
   }
   crate::plugins::find_spec(cid).is_some_and(|spec| spec.required)
}

/// Maps active WASM capability grants into Discord `plugin_bus` [`HookCaps`].
///
/// `Grant::UiSurface` deliberately maps to [`HookCaps::NONE`] because WASM UI
/// descriptors are pure data and must not attach heavy GPUI `ui_tap` layout
/// detours.
pub(crate) fn grants_to_hook_caps(grants: GrantSet) -> HookCaps {
   let mut caps = HookCaps::NONE;
   if grants.contains(Grant::Gateway) {
      caps = caps.union(HookCaps::GATEWAY);
   }
   if grants.contains(Grant::OutgoingMessage) {
      caps = caps.union(HookCaps::OUTGOING_MESSAGE);
   }
   if grants.contains(Grant::EditMessage) {
      caps = caps.union(HookCaps::EDIT_MESSAGE);
   }
   if grants.contains(Grant::IncomingMessage) {
      caps = caps.union(HookCaps::INCOMING_MESSAGE);
   }
   if grants.contains(Grant::DynamicTheme) {
      caps = caps.union(HookCaps::DYNAMIC_THEME);
   }
   if grants.contains(Grant::Notifications) {
      caps = caps.union(HookCaps::NOTIFICATIONS);
   }
   if grants.contains(Grant::LocalStore) {
      caps = caps.union(HookCaps::LOCAL_STORE);
   }
   if grants.contains(Grant::Sound) {
      caps = caps.union(HookCaps::SOUND);
   }
   if grants.contains(Grant::VoiceVolume) {
      caps = caps.union(HookCaps::VOICE_VOLUME);
   }
   if grants.contains(Grant::VoiceCallIdle) {
      caps = caps.union(HookCaps::CALL_IDLE);
   }
   if grants.contains(Grant::VoiceJoin) {
      caps = caps.union(HookCaps::VOICE_JOIN);
   }
   if grants.contains(Grant::StreamerMode) {
      caps = caps.union(HookCaps::STREAMER_MODE);
   }
   if grants.contains_v2(GrantV2::OpenUrl) {
      caps = caps.union(HookCaps::OPEN_URL);
   }
   if grants.contains_v2(GrantV2::TypingPolicy) {
      caps = caps.union(HookCaps::TYPING);
   }
   if grants.contains_v2(GrantV2::MessageAlertPolicy) {
      caps = caps.union(HookCaps::MESSAGE_ALERT);
   }
   if grants.contains_v2(GrantV2::PresenceControl) {
      caps = caps.union(HookCaps::PRESENCE);
   }
   if grants.contains_v2(GrantV2::SystemBadge) {
      caps = caps.union(HookCaps::SYSTEM_BADGE);
   }
   if grants.contains_v2(GrantV2::ClientExperiments) {
      caps = caps.union(HookCaps::EXPERIMENTS);
   }
   if grants.contains_v2(GrantV2::RpcIpc) {
      caps = caps.union(HookCaps::RPC_IPC);
   }
   caps
}

/// Returns a cloned snapshot of shadowed canonical plugin IDs without touching
/// `BRIDGE`.
pub(crate) fn shadowed_ids_snapshot() -> HashSet<String> {
   if WASM_SHADOWED_COUNT.load(Ordering::Acquire) == 0 {
      return HashSet::new();
   }
   SHADOWED_IDS.read().map(|s| s.clone()).unwrap_or_default()
}

/// Lock-free-when-empty check whether `id` is shadowed by a discovered
/// non-forbidden `.wasm` plugin.
#[inline]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn is_shadowed(id: &str) -> bool {
   if WASM_SHADOWED_COUNT.load(Ordering::Acquire) == 0 {
      return false;
   }
   let cid = crate::plugins::canonical_plugin_id(id);
   if is_shadow_forbidden(cid) {
      return false;
   }
   SHADOWED_IDS
      .read()
      .map(|s| s.contains(cid))
      .unwrap_or(false)
}

/// Lock-free-when-empty check whether a WASM plugin with canonical ID `id` is
/// currently active.
#[inline]
pub(crate) fn is_plugin_active(id: &str) -> bool {
   if WASM_ACTIVE_COUNT.load(Ordering::Acquire) == 0 {
      return false;
   }
   let cid = crate::plugins::canonical_plugin_id(id);
   ACTIVE_IDS.read().map(|s| s.contains(cid)).unwrap_or(false)
}

/// Returns the number of plugin IDs currently shadowed by discovered `.wasm`
/// files.
#[inline]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn shadowed_count() -> usize {
   WASM_SHADOWED_COUNT.load(Ordering::Acquire)
}

/// Returns the union of [`HookCaps`] required by all currently active (or
/// restarting) WASM plugins and active ABI v2 policies.
#[inline]
pub(crate) fn active_hook_caps() -> HookCaps {
   HookCaps(WASM_ACTIVE_CAPS.load(Ordering::Acquire))
      .union(super::v2_policy_state::active_policy_hook_caps())
}

/// Fast lock-free check whether any currently active (or restarting) WASM
/// plugin holds `grant`.
#[inline]
pub(crate) fn has_active_grant(grant: Grant) -> bool {
   (WASM_ACTIVE_GRANTS.load(Ordering::Acquire) & GrantSet::bit(grant)) != 0
}

/// Fast lock-free check whether any currently active (or restarting) WASM
/// plugin holds ABI v2 `grant`.
#[allow(dead_code)]
#[inline]
pub(crate) fn has_active_grant_v2(grant: GrantV2) -> bool {
   (WASM_ACTIVE_GRANTS_U64.load(Ordering::Acquire) & GrantSet::bit_v2(grant)) != 0
}

/// Lock-free-when-empty check whether `id` is an active (or restarting) WASM
/// plugin holding `GrantV2::UiTapMouse`.
#[inline]
pub(super) fn plugin_has_ui_mouse_grant(id: &str) -> bool {
   if !has_active_grant_v2(GrantV2::UiTapMouse) {
      return false;
   }
   UI_MOUSE_GRANT_IDS
      .read()
      .map(|s| s.contains(id))
      .unwrap_or(false)
}

/// Lock-free-when-empty check whether `id` is an active (or restarting) WASM
/// plugin holding `GrantV2::DiscordRestWrite`.
#[inline]
pub(super) fn plugin_has_discord_rest_write_grant(id: &str) -> bool {
   if !has_active_grant_v2(GrantV2::DiscordRestWrite) {
      return false;
   }
   DISCORD_REST_WRITE_IDS
      .read()
      .map(|s| s.contains(id))
      .unwrap_or(false)
}

pub(super) fn publish_message_actions_grant_ids(ids: HashSet<String>) {
   *MESSAGE_ACTIONS_GRANT_IDS
      .write()
      .unwrap_or_else(PoisonError::into_inner) = ids;
}

/// Lock-free-when-empty check whether `id` is an active (or restarting) WASM
/// plugin holding `GrantV2::MessageActions`.
#[inline]
pub(super) fn plugin_has_message_actions_grant(id: &str) -> bool {
   if !has_active_grant_v2(GrantV2::MessageActions) {
      return false;
   }
   MESSAGE_ACTIONS_GRANT_IDS
      .read()
      .map(|s| s.contains(id))
      .unwrap_or(false)
}

pub(super) fn publish_discord_rest_read_ids(ids: HashSet<String>) {
   *DISCORD_REST_READ_IDS
      .write()
      .unwrap_or_else(PoisonError::into_inner) = ids;
}

/// Whether `id` is an active (or restarting) WASM plugin holding
/// `GrantV2::DiscordRestRead`.
pub(super) fn plugin_has_discord_rest_read_grant(id: &str) -> bool {
   DISCORD_REST_READ_IDS
      .read()
      .map(|s| s.contains(id))
      .unwrap_or(false)
}

#[cfg(test)]
pub(super) fn set_discord_rest_write_for_tests(id: &str, granted: bool) {
   let bit = GrantSet::bit_v2(GrantV2::DiscordRestWrite);
   let mut ids = DISCORD_REST_WRITE_IDS
      .write()
      .unwrap_or_else(PoisonError::into_inner);
   if granted {
      ids.insert(id.to_owned());
      TEST_EXTRA_GRANTS_U64.fetch_or(bit, Ordering::Release);
      WASM_ACTIVE_GRANTS_U64.fetch_or(bit, Ordering::Release);
   } else {
      ids.remove(id);
      if ids.is_empty() {
         TEST_EXTRA_GRANTS_U64.fetch_and(!bit, Ordering::Release);
         WASM_ACTIVE_GRANTS_U64.fetch_and(!bit, Ordering::Release);
      }
   }
}
#[cfg(test)]
pub(crate) fn set_active_grants_for_tests(grants: GrantSet) {
   TEST_EXTRA_GRANTS_U64.store(grants.bits_u64(), Ordering::Release);
   let caps = grants_to_hook_caps(grants);
   WASM_ACTIVE_GRANTS.store(grants.bits(), Ordering::Release);
   WASM_ACTIVE_GRANTS_U64.store(grants.bits_u64(), Ordering::Release);
   WASM_ACTIVE_CAPS.store(caps.0, Ordering::Release);
}

#[cfg(test)]
pub(super) fn reset_snapshots_for_tests() {
   TEST_EXTRA_GRANTS_U64.store(0, Ordering::Release);
   SHADOWED_IDS
      .write()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
   ACTIVE_IDS
      .write()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
   UI_MOUSE_GRANT_IDS
      .write()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
   DISCORD_REST_WRITE_IDS
      .write()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
   MESSAGE_ACTIONS_GRANT_IDS
      .write()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
   DISCORD_REST_READ_IDS
      .write()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
   WASM_ACTIVE_CAPS.store(0, Ordering::Release);
   WASM_ACTIVE_GRANTS.store(0, Ordering::Release);
   WASM_ACTIVE_GRANTS_U64.store(0, Ordering::Release);
   STARTING_GRANTS.store(0, Ordering::SeqCst);
   WASM_SHADOWED_COUNT.store(0, Ordering::Release);
   WASM_ACTIVE_COUNT.store(0, Ordering::Release);
}
