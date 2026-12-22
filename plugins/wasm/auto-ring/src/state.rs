//! Pure call tracking and ring scheduling for `AutoRing`.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use serde::Deserialize;

/// Pause after a ring ends, so Discord's own state settles first.
pub const RE_RING_DELAY_MS: u64 = 2_000;
/// Discord lets a ring run for longer than this. One that ends sooner was
/// declined, or cancelled with "Stop Ringing".
pub const EARLY_END_MS: u64 = 15_000;
pub const RETRY_BASE_MS: u64 = 30_000;
pub const RETRY_MAX_MS: u64 = 120_000;
pub const MAX_FAILURES: u32 = 5;
const MAX_CALLS: usize = 32;
/// A group DM has at most 10 members.
const MAX_MEMBERS: usize = 10;

#[derive(Deserialize)]
pub struct CallPayload {
   pub channel_id:   String,
   #[serde(default)]
   pub ringing:      Option<Vec<String>>,
   #[serde(default)]
   pub voice_states: Option<Vec<VoiceStatePayload>>,
}

#[derive(Deserialize)]
pub struct VoiceStatePayload {
   pub user_id:    String,
   #[serde(default)]
   pub channel_id: Option<String>,
   #[serde(default)]
   pub guild_id:   Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
   Joined,
   TimedOut,
   EndedEarly,
   Refused,
}

#[derive(Debug, Default)]
struct Call {
   /// Who is being rung, and since when.
   ringing: BTreeMap<String, u64>,
   members: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug)]
struct Target {
   started_ms:    u64,
   last_ring_ms:  Option<u64>,
   ring_ended_ms: Option<u64>,
   hold_until_ms: u64,
   failures:      u32,
}

/// What is known about private calls, and whom to keep ringing in the one the
/// user is in.
#[derive(Debug, Default)]
pub struct RingState {
   calls:     BTreeMap<String, Call>,
   own_call:  Option<String>,
   targets:   BTreeMap<String, Target>,
   /// People not to pick up again by themselves for the rest of the call.
   dismissed: BTreeSet<String>,
}

impl RingState {
   pub fn own_call(&self) -> Option<&str> {
      self.own_call.as_deref()
   }

   pub fn has_targets(&self) -> bool {
      !self.targets.is_empty()
   }

   pub fn is_target(&self, user_id: &str) -> bool {
      self.targets.contains_key(user_id)
   }

   /// Whether `user_id` can be rung: the user is in a private call that
   /// `user_id` is not in.
   pub fn can_target(&self, user_id: &str) -> bool {
      self.own_call.is_some()
         && !self
            .own()
            .is_some_and(|call| call.members.contains(user_id))
   }

   fn own(&self) -> Option<&Call> {
      self.calls.get(self.own_call.as_deref()?)
   }

   fn call_mut(&mut self, channel_id: &str) -> Option<&mut Call> {
      if !self.calls.contains_key(channel_id) && self.calls.len() >= MAX_CALLS {
         let own = self.own_call.as_deref();
         let oldest = self
            .calls
            .keys()
            .find(|id| Some(id.as_str()) != own)?
            .clone();
         self.calls.remove(&oldest);
      }
      Some(self.calls.entry(channel_id.to_owned()).or_default())
   }

   fn leave_own_call(&mut self) {
      self.own_call = None;
      self.targets.clear();
      self.dismissed.clear();
   }

   /// Applies the voice state of the signed-in user.
   pub fn on_own_voice(&mut self, state: &VoiceStatePayload) {
      let channel = state
         .channel_id
         .as_ref()
         .filter(|_| state.guild_id.is_none());
      if self.own_call.as_ref() != channel {
         self.leave_own_call();
         self.own_call = channel.cloned();
      }
   }

   /// Applies the voice state of somebody else. Returns `true` if a person
   /// being rung joined.
   pub fn on_other_voice(&mut self, state: &VoiceStatePayload) -> bool {
      let user = &state.user_id;
      for call in self.calls.values_mut() {
         call.members.remove(user);
      }
      let Some(channel) = state
         .channel_id
         .as_deref()
         .filter(|_| state.guild_id.is_none())
      else {
         return false;
      };
      if let Some(call) = self.call_mut(channel) {
         if call.members.len() < MAX_MEMBERS {
            call.members.insert(user.clone());
         }
         call.ringing.remove(user);
      }
      self.own_call.as_deref() == Some(channel) && self.targets.remove(user).is_some()
   }

   /// Applies `CALL_CREATE` or `CALL_UPDATE`. Returns the people whose ring
   /// ended too soon to have timed out; they are not rung again.
   pub fn on_call(&mut self, payload: &CallPayload, now_ms: u64) -> Vec<String> {
      let Some(ringing) = &payload.ringing else {
         return Vec::new();
      };
      let ringing: BTreeSet<String> = ringing.iter().take(MAX_MEMBERS).cloned().collect();
      let Some(call) = self.call_mut(&payload.channel_id) else {
         return Vec::new();
      };
      let ended: Vec<String> = call
         .ringing
         .keys()
         .filter(|id| !ringing.contains(*id))
         .cloned()
         .collect();
      let begun: Vec<String> = ringing
         .iter()
         .filter(|id| !call.ringing.contains_key(*id))
         .cloned()
         .collect();
      call.ringing.retain(|id, _| ringing.contains(id));
      call
         .ringing
         .extend(begun.iter().map(|id| (id.clone(), now_ms)));
      if self.own_call.as_deref() != Some(payload.channel_id.as_str()) {
         return Vec::new();
      }
      for user in &begun {
         if let Some(target) = self.targets.get_mut(user) {
            target.last_ring_ms = Some(now_ms);
            target.ring_ended_ms = None;
         }
      }
      let mut early = Vec::new();
      for user in ended {
         let Some(target) = self.targets.get_mut(&user) else {
            continue;
         };
         if target
            .last_ring_ms
            .is_some_and(|at| now_ms.saturating_sub(at) < EARLY_END_MS)
         {
            self.dismiss(&user);
            early.push(user);
         } else {
            target.ring_ended_ms = Some(now_ms);
         }
      }
      early
   }

   pub fn on_call_deleted(&mut self, channel_id: &str) {
      self.calls.remove(channel_id);
      if self.own_call.as_deref() == Some(channel_id) {
         self.targets.clear();
         self.dismissed.clear();
      }
   }

   /// Starts ringing `user_id` in the current call.
   pub fn start(&mut self, user_id: &str, now_ms: u64) {
      let ringing_since = self
         .own()
         .and_then(|call| call.ringing.get(user_id).copied());
      self.dismissed.remove(user_id);
      self.targets.insert(user_id.to_owned(), Target {
         started_ms:    now_ms,
         last_ring_ms:  ringing_since,
         ring_ended_ms: None,
         hold_until_ms: 0,
         failures:      0,
      });
   }

   /// Stops ringing `user_id` until the user asks again or the call ends.
   pub fn dismiss(&mut self, user_id: &str) {
      if self.targets.remove(user_id).is_some() && self.dismissed.len() < MAX_MEMBERS {
         self.dismissed.insert(user_id.to_owned());
      }
   }

   /// Picks up everyone being rung while nobody else is in the call: then the
   /// ring is the user's own. Returns how many were added.
   pub fn adopt_own_rings(&mut self, now_ms: u64) -> usize {
      let Some(call) = self.own().filter(|call| call.members.is_empty()) else {
         return 0;
      };
      let new: Vec<String> = call
         .ringing
         .keys()
         .filter(|id| !self.targets.contains_key(*id) && !self.dismissed.contains(*id))
         .cloned()
         .collect();
      for user in &new {
         self.start(user, now_ms);
      }
      new.len()
   }

   /// Drops the people rung for longer than `max_ms`.
   pub fn expire(&mut self, now_ms: u64, max_ms: u64) -> usize {
      let old: Vec<String> = self
         .targets
         .iter()
         .filter(|(_, t)| now_ms.saturating_sub(t.started_ms) >= max_ms)
         .map(|(id, _)| id.clone())
         .collect();
      for user in &old {
         self.dismiss(user);
      }
      old.len()
   }

   /// People whose ring ended and who may be rung again now.
   pub fn due(&self, now_ms: u64, min_gap_ms: u64) -> Vec<String> {
      let ringing = self.own().map(|call| &call.ringing);
      self
         .targets
         .iter()
         .filter(|(id, t)| {
            !ringing.is_some_and(|r| r.contains_key(*id))
               && now_ms >= t.hold_until_ms
               && t
                  .ring_ended_ms
                  .is_none_or(|at| now_ms.saturating_sub(at) >= RE_RING_DELAY_MS)
               && t
                  .last_ring_ms
                  .is_none_or(|at| now_ms.saturating_sub(at) >= min_gap_ms)
         })
         .map(|(id, _)| id.clone())
         .collect()
   }

   pub fn on_ring_sent(&mut self, user_id: &str, now_ms: u64) {
      if let Some(target) = self.targets.get_mut(user_id) {
         target.last_ring_ms = Some(now_ms);
         target.ring_ended_ms = None;
      }
   }

   pub fn on_ring_accepted(&mut self, user_id: &str) {
      if let Some(target) = self.targets.get_mut(user_id) {
         target.failures = 0;
      }
   }

   /// Waits before the next try. Returns `true` if it was the last one.
   pub fn on_ring_failed(&mut self, user_id: &str, now_ms: u64, retry_after_ms: u64) -> bool {
      let Some(target) = self.targets.get_mut(user_id) else {
         return false;
      };
      target.failures += 1;
      if target.failures >= MAX_FAILURES {
         self.dismiss(user_id);
         return true;
      }
      let wait = RETRY_BASE_MS
         .saturating_mul(u64::from(target.failures))
         .min(RETRY_MAX_MS)
         .max(retry_after_ms);
      target.hold_until_ms = now_ms.saturating_add(wait);
      false
   }
}

/// `retry_after` seconds of a 429 body, in milliseconds.
pub fn retry_after_ms(body_json: &str) -> u64 {
   serde_json::from_str::<serde_json::Value>(body_json)
      .ok()
      .and_then(|v| v.get("retry_after")?.as_f64())
      .filter(|s| s.is_finite() && *s > 0.0)
      .map_or(0, |s| (s.min(3_600.0) * 1_000.0).ceil() as u64)
}
