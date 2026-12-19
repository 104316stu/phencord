//! Lock-free atomic fast-paths for WASM-owned voice, sound, call-idle, and
//! streamer-mode hooks.
//!
//! When no WASM plugin owns a given surface, every read on Discord's hot path
//! reduces to a single acquire atomic load (~1 ns) with zero locking or
//! allocation. Each multi-field policy is packed into a single `AtomicU64` so
//! concurrent updates and clears never produce torn reads.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicU8,
         AtomicU64,
         Ordering,
      },
   },
};

use phencord_sdk::types::{
   Grant,
   SoundPlayEvent,
   VoiceDecision,
   VoiceEvent,
   VoiceJoinCheck,
};

const POLICY_ACTIVE_BIT: u64 = 1u64 << 63;
const CALL_IDLE_DM_BIT: u64 = 1u64 << 0;
const CALL_IDLE_AFK_BIT: u64 = 1u64 << 1;

const VOL_BOOST_NONE: u64 = u64::MAX;

const STREAMER_REQ_NONE: u8 = 0;
const STREAMER_REQ_DISABLE: u8 = 1;
const STREAMER_REQ_ENABLE: u8 = 2;

/// Explicit static allowlist of ringtone names a WASM plugin may rewrite
/// `SoundCmd::SetRinging` to.
const ALLOWED_RINGTONE_REWRITES: &[&str] = &["call_ringing_beat", "call_ringing_snow_halation"];

/// Single `AtomicU64`: `0` = inactive; bit 63 = active, bit 0 = suppress DM,
/// bit 1 = suppress AFK.
static CALL_IDLE_PACKED: AtomicU64 = AtomicU64::new(0);
/// Single `AtomicU64`: `0` = inactive; bit 63 = active, bits 0..32 =
/// `f32::to_bits(scale)`.
static NOTIF_VOL_PACKED: AtomicU64 = AtomicU64::new(0);
/// Single `AtomicU64`: `u64::MAX` = inactive; otherwise
/// `f64::to_bits(multiplier)` in `1.0..=5.0`.
static VOL_BOOST_PACKED: AtomicU64 = AtomicU64::new(VOL_BOOST_NONE);

static STREAMER_MODE_REQ: AtomicU8 = AtomicU8::new(STREAMER_REQ_NONE);
static OS_DOUBLE_CLICK_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct VoicePolicyOwners {
   call_idle:                  BTreeMap<String, (bool, bool)>,
   /// Ordered by recency so removing the newest owner falls back to the
   /// previous one.
   notification_volume:        Vec<(String, f32)>,
   /// Ordered by recency so removing the newest owner falls back to the
   /// previous one.
   volume_boost:               Vec<(String, f64)>,
   /// Plugin ID that last requested enabling streamer mode.
   streamer_owner:             Option<String>,
   /// Pending UI-thread request `(requesting_plugin_id, enable)`.
   streamer_pending:           Option<(Option<String>, bool)>,
   /// `true` only when Phencord turned streamer mode on while it was previously
   /// off.
   streamer_switched_on_by_us: bool,
}

static POLICY_OWNERS: LazyLock<Mutex<VoicePolicyOwners>> =
   LazyLock::new(|| Mutex::new(VoicePolicyOwners::default()));

impl VoicePolicyOwners {
   fn sync_call_idle(&self) {
      if self.call_idle.is_empty() {
         CALL_IDLE_PACKED.store(0, Ordering::Release);
         return;
      }
      let mut packed = POLICY_ACTIVE_BIT;
      for &(dm, afk) in self.call_idle.values() {
         if dm {
            packed |= CALL_IDLE_DM_BIT;
         }
         if afk {
            packed |= CALL_IDLE_AFK_BIT;
         }
      }
      CALL_IDLE_PACKED.store(packed, Ordering::Release);
   }

   fn sync_notification_volume(&self) {
      if let Some(&(_, scale)) = self.notification_volume.last() {
         let packed = POLICY_ACTIVE_BIT | u64::from(scale.to_bits());
         NOTIF_VOL_PACKED.store(packed, Ordering::Release);
      } else {
         NOTIF_VOL_PACKED.store(0, Ordering::Release);
      }
   }

   fn sync_volume_boost(&self) {
      if let Some(&(_, mult)) = self.volume_boost.last() {
         VOL_BOOST_PACKED.store(mult.to_bits(), Ordering::Release);
      } else {
         VOL_BOOST_PACKED.store(VOL_BOOST_NONE, Ordering::Release);
      }
   }
}

/// Validates a plugin-requested ringtone name against
/// [`ALLOWED_RINGTONE_REWRITES`].
pub(crate) fn allowlisted_ringtone(name: &str) -> Option<&'static str> {
   ALLOWED_RINGTONE_REWRITES
      .iter()
      .copied()
      .find(|&allowed| allowed == name)
}

/// Returns `Some((suppress_dm_disconnect, suppress_afk_move))` when a WASM
/// plugin owns call-idle policy.
#[inline]
pub(crate) fn call_idle_policy() -> Option<(bool, bool)> {
   let packed = CALL_IDLE_PACKED.load(Ordering::Acquire);
   if (packed & POLICY_ACTIVE_BIT) == 0 {
      return None;
   }
   Some((
      (packed & CALL_IDLE_DM_BIT) != 0,
      (packed & CALL_IDLE_AFK_BIT) != 0,
   ))
}

/// Returns `Some(scale)` (`0.0..=1.0`) when a WASM plugin owns notification
/// volume scaling.
#[inline]
pub(crate) fn notification_volume_state() -> Option<f32> {
   let packed = NOTIF_VOL_PACKED.load(Ordering::Acquire);
   if (packed & POLICY_ACTIVE_BIT) == 0 {
      return None;
   }
   Some(f32::from_bits(packed as u32))
}

/// Returns `Some(multiplier)` (`1.0..=5.0`) when a WASM plugin owns a voice
/// volume boost policy.
#[allow(dead_code)]
#[inline]
pub(crate) fn volume_boost_multiplier() -> Option<f64> {
   let bits = VOL_BOOST_PACKED.load(Ordering::Acquire);
   (bits != VOL_BOOST_NONE).then(|| f64::from_bits(bits))
}

/// Updates or clears the call-idle suppression policy owned by `plugin_id`.
pub(crate) fn set_call_idle_policy(
   plugin_id: &str,
   suppress_dm_disconnect: bool,
   suppress_afk_move: bool,
) {
   let mut owners = POLICY_OWNERS.lock().unwrap_or_else(PoisonError::into_inner);
   if suppress_dm_disconnect || suppress_afk_move {
      owners.call_idle.insert(
         plugin_id.to_owned(),
         (suppress_dm_disconnect, suppress_afk_move),
      );
   } else {
      owners.call_idle.remove(plugin_id);
   }
   owners.sync_call_idle();
}

/// Updates or clears the notification volume scale (`0.0..=1.0`) owned by
/// `plugin_id`.
pub(crate) fn set_notification_volume_scale(plugin_id: &str, scale: Option<f32>) {
   let mut owners = POLICY_OWNERS.lock().unwrap_or_else(PoisonError::into_inner);
   owners.notification_volume.retain(|(id, _)| id != plugin_id);
   if let Some(raw) = scale.filter(|v| v.is_finite()) {
      owners
         .notification_volume
         .push((plugin_id.to_owned(), raw.clamp(0.0, 1.0)));
   }
   owners.sync_notification_volume();
}

/// Updates or clears the voice volume boost multiplier (`1.0..=5.0`) owned by
/// `plugin_id`.
pub(crate) fn set_volume_boost(plugin_id: &str, multiplier: Option<f64>) {
   let mut owners = POLICY_OWNERS.lock().unwrap_or_else(PoisonError::into_inner);
   owners.volume_boost.retain(|(id, _)| id != plugin_id);
   if let Some(raw) = multiplier.filter(|v| v.is_finite()) {
      owners
         .volume_boost
         .push((plugin_id.to_owned(), raw.clamp(1.0, 5.0)));
   }
   owners.sync_volume_boost();
}

/// Clears every voice/sound/streamer-mode policy owned by `plugin_id` without
/// clobbering others.
pub(crate) fn clear_voice_policies_for(plugin_id: &str) {
   let mut owners = POLICY_OWNERS.lock().unwrap_or_else(PoisonError::into_inner);
   let dirty_idle = owners.call_idle.remove(plugin_id).is_some();
   let prev_notif_len = owners.notification_volume.len();
   owners.notification_volume.retain(|(id, _)| id != plugin_id);
   let prev_boost_len = owners.volume_boost.len();
   owners.volume_boost.retain(|(id, _)| id != plugin_id);

   if dirty_idle {
      owners.sync_call_idle();
   }
   if owners.notification_volume.len() != prev_notif_len {
      owners.sync_notification_volume();
   }
   if owners.volume_boost.len() != prev_boost_len {
      owners.sync_volume_boost();
   }

   let pending_owned = owners
      .streamer_pending
      .as_ref()
      .is_some_and(|(id, _)| id.as_deref() == Some(plugin_id));
   let active_owned = owners.streamer_owner.as_deref() == Some(plugin_id);
   if pending_owned || active_owned {
      if active_owned {
         owners.streamer_owner = None;
      }
      if owners.streamer_switched_on_by_us {
         owners.streamer_pending = Some((None, false));
         STREAMER_MODE_REQ.store(STREAMER_REQ_DISABLE, Ordering::Release);
      } else if pending_owned {
         owners.streamer_pending = None;
         STREAMER_MODE_REQ.store(STREAMER_REQ_NONE, Ordering::Release);
      }
   }
}

/// Queues a UI-thread streamer mode change owned by `plugin_id`.
pub(crate) fn request_streamer_mode(plugin_id: &str, enable: bool) {
   let mut owners = POLICY_OWNERS.lock().unwrap_or_else(PoisonError::into_inner);
   if enable {
      owners.streamer_owner = Some(plugin_id.to_owned());
      owners.streamer_pending = Some((Some(plugin_id.to_owned()), true));
      STREAMER_MODE_REQ.store(STREAMER_REQ_ENABLE, Ordering::Release);
   } else if owners.streamer_owner.as_deref() == Some(plugin_id) || owners.streamer_owner.is_none()
   {
      owners.streamer_pending = Some((Some(plugin_id.to_owned()), false));
      STREAMER_MODE_REQ.store(STREAMER_REQ_DISABLE, Ordering::Release);
   }
}

/// Applies any queued WASM streamer mode request on Discord's UI thread while
/// preserving manually enabled Streamer Mode (`switched_on_by_us` parity with
/// native plugin).
///
/// Returns `true` if a WASM request was consumed.
#[inline]
pub(crate) fn apply_streamer_mode_request(set: impl FnOnce(bool) -> bool) -> bool {
   if STREAMER_MODE_REQ.load(Ordering::Acquire) == STREAMER_REQ_NONE {
      return false;
   }
   let action = {
      let mut owners = POLICY_OWNERS.lock().unwrap_or_else(PoisonError::into_inner);
      let pending = owners.streamer_pending.take();
      STREAMER_MODE_REQ.store(STREAMER_REQ_NONE, Ordering::Release);
      match pending {
         Some((owner, true)) => {
            owners.streamer_owner = owner;
            Some(true)
         },
         Some((_, false)) => {
            owners.streamer_owner = None;
            let should_disable = owners.streamer_switched_on_by_us;
            owners.streamer_switched_on_by_us = false;
            should_disable.then_some(false)
         },
         None => return false,
      }
   };
   // Invoke Discord's getter/setter outside `POLICY_OWNERS` so re-entrant
   // callbacks cannot deadlock.
   match action {
      Some(true) => {
         let was_on = set(true);
         if !was_on {
            let mut owners = POLICY_OWNERS.lock().unwrap_or_else(PoisonError::into_inner);
            owners.streamer_switched_on_by_us = true;
            // If the owner was revoked while `set(true)` ran with no
            // replacement owner, queue restoring streamer mode back to OFF on
            // the next tick.
            if owners.streamer_owner.is_none() && owners.streamer_pending.is_none() {
               owners.streamer_pending = Some((None, false));
               STREAMER_MODE_REQ.store(STREAMER_REQ_DISABLE, Ordering::Release);
            }
         }
      },
      Some(false) => {
         let _ = set(false);
      },
      None => {},
   }
   true
}

/// Records the host OS double-click interval in milliseconds for
/// `host-voice::os-double-click-ms`.
pub(crate) fn set_os_double_click_ms(ms: u64) {
   if ms > 0 {
      OS_DOUBLE_CLICK_MS.store(ms, Ordering::Release);
   }
}

/// Returns the recorded OS double-click interval in milliseconds, if known.
#[inline]
pub(crate) fn os_double_click_ms() -> Option<u64> {
   let ms = OS_DOUBLE_CLICK_MS.load(Ordering::Acquire);
   (ms > 0).then_some(ms)
}

/// Fast-path check whether any active WASM plugin holds `Grant::Sound`.
#[inline]
pub(crate) fn has_sound_grant() -> bool {
   super::has_active_grant(Grant::Sound)
}

/// Dispatches `VoiceEvent::SoundPlay` to active WASM plugins holding
/// [`Grant::Sound`].
///
/// Ringtone rewrites are strictly validated against
/// [`ALLOWED_RINGTONE_REWRITES`]; unknown names are discarded so untrusted
/// plugins can never inject arbitrary asset strings.
pub(crate) fn process_sound_play(
   name: &str,
   vol: f32,
   channel_id: Option<&str>,
   msg_id: Option<&str>,
) -> Option<(Option<&'static str>, f32, bool)> {
   if !has_sound_grant() {
      return None;
   }
   let clamped_vol = if vol.is_finite() {
      vol.clamp(0.0, 1.0)
   } else {
      0.0
   };
   let event = VoiceEvent::SoundPlay(SoundPlayEvent {
      name:        name.to_owned(),
      volume:      clamped_vol,
      is_ringtone: name.starts_with("call_ringing"),
      channel_id:  channel_id.map(str::to_owned),
      message_id:  msg_id.map(str::to_owned),
   });
   match super::dispatch_voice_event(&event) {
      VoiceDecision::Sound(dec) => {
         let rename = dec.rename_to.as_deref().and_then(allowlisted_ringtone);
         let eff_vol = if dec.mute {
            0.0
         } else if dec.volume.is_finite() {
            dec.volume.clamp(0.0, 1.0)
         } else {
            clamped_vol
         };
         Some((rename, eff_vol, dec.mute))
      },
      _ => None,
   }
}

/// Dispatches `VoiceEvent::VoiceVolume` to active WASM plugins holding
/// [`Grant::VoiceVolume`], falling back to a pushed `set_volume_boost`
/// multiplier when no pull-hook decision overrides `vol`.
pub(crate) fn apply_volume_booster(vol: f32) -> Option<f32> {
   if super::has_active_grant(Grant::VoiceVolume) {
      let event = VoiceEvent::VoiceVolume(vol);
      if let VoiceDecision::Volume(next) = super::dispatch_voice_event(&event) {
         if next.is_finite() {
            return Some(next.clamp(0.0, 1000.0));
         }
      }
   }
   let mult = volume_boost_multiplier()? as f32;
   let boosted = if vol <= 100.0 {
      vol.max(0.0)
   } else {
      (100.0 + (vol - 100.0) * (2.0 * mult - 1.0)).clamp(0.0, 1000.0)
   };
   Some(boosted)
}

/// Dispatches `VoiceEvent::VoiceJoin` to active WASM plugins holding
/// [`Grant::VoiceJoin`].
pub(crate) fn should_join_voice_channel_click(channel_id: &str) -> Option<bool> {
   if !super::has_active_grant(Grant::VoiceJoin) {
      return None;
   }
   let event = VoiceEvent::VoiceJoin(VoiceJoinCheck {
      channel_id: channel_id.to_owned(),
      now_ms:     super::host_impl::monotonic_now_ms(),
   });
   match super::dispatch_voice_event(&event) {
      VoiceDecision::AllowJoin(allow) => Some(allow),
      _ => None,
   }
}

/// Clears all voice policy atomics, owner maps, streamer mode requests, and
/// double-click cache.
#[cfg(test)]
pub(crate) fn reset_for_tests() {
   {
      let mut owners = POLICY_OWNERS.lock().unwrap_or_else(PoisonError::into_inner);
      *owners = VoicePolicyOwners::default();
   }
   CALL_IDLE_PACKED.store(0, Ordering::Release);
   NOTIF_VOL_PACKED.store(0, Ordering::Release);
   VOL_BOOST_PACKED.store(VOL_BOOST_NONE, Ordering::Release);
   STREAMER_MODE_REQ.store(STREAMER_REQ_NONE, Ordering::Release);
   OS_DOUBLE_CLICK_MS.store(0, Ordering::Release);
}
