//! Sliding-window per-plugin circuit breaker and health reporting.

#![forbid(unsafe_code)]

use std::collections::VecDeque;

/// Number of traps within [`BREAKER_WINDOW_MS`] that trip a plugin permanently
/// until reset.
pub const BREAKER_MAX_TRAPS: usize = 3;
/// Sliding window duration in milliseconds for counting plugin traps.
pub const BREAKER_WINDOW_MS: u64 = 60_000;

/// Health state reported for a discovered WASM plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginHealth {
   Disabled,
   Active,
   NeedsRestart,
   Tripped { reason: String },
}

/// Outcome returned when a trap is recorded against a [`CircuitBreaker`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakerOutcome {
   NeedsRestart,
   Tripped,
}

/// Tracks plugin traps in a sliding time window and trips after repeated
/// failures.
#[derive(Clone, Debug)]
pub struct CircuitBreaker {
   traps:  VecDeque<u64>,
   health: PluginHealth,
}

impl Default for CircuitBreaker {
   fn default() -> Self {
      Self::new()
   }
}

impl CircuitBreaker {
   /// Creates a new breaker initialized to [`PluginHealth::Disabled`].
   pub fn new() -> Self {
      Self {
         traps:  VecDeque::new(),
         health: PluginHealth::Disabled,
      }
   }

   /// Marks the plugin as currently active after a successful `enable()`.
   pub fn mark_active(&mut self) {
      self.health = PluginHealth::Active;
   }

   /// Marks the plugin as cleanly disabled and clears prior trap history.
   pub fn mark_disabled(&mut self) {
      self.traps.clear();
      self.health = PluginHealth::Disabled;
   }

   /// Marks a failed `enable()` as disabled without erasing prior traps in the
   /// sliding window.
   pub fn mark_enable_failed(&mut self) {
      self.health = PluginHealth::Disabled;
   }

   /// Resets a tripped or restarting breaker back to
   /// [`PluginHealth::Disabled`].
   pub fn reset(&mut self) {
      self.traps.clear();
      self.health = PluginHealth::Disabled;
   }

   /// Records a runtime trap occurring at `now_ms`.
   pub fn record_trap(&mut self, now_ms: u64, reason: impl Into<String>) -> BreakerOutcome {
      self.prune_expired(now_ms);
      self.traps.push_back(now_ms);
      let reason = reason.into();
      if self.traps.len() >= BREAKER_MAX_TRAPS {
         self.health = PluginHealth::Tripped { reason };
         BreakerOutcome::Tripped
      } else {
         self.health = PluginHealth::NeedsRestart;
         BreakerOutcome::NeedsRestart
      }
   }

   /// Immediately trips the breaker after a trap during `instantiate`,
   /// `manifest`, or `enable`.
   pub fn record_enable_trap(&mut self, reason: impl Into<String>) -> BreakerOutcome {
      self.health = PluginHealth::Tripped {
         reason: reason.into(),
      };
      BreakerOutcome::Tripped
   }

   /// Returns `true` if the breaker is currently tripped.
   pub fn is_tripped(&self) -> bool {
      matches!(self.health, PluginHealth::Tripped { .. })
   }

   /// Returns `true` if the plugin trapped below the trip threshold and awaits
   /// restart.
   pub fn needs_restart(&self) -> bool {
      matches!(self.health, PluginHealth::NeedsRestart)
   }

   /// Returns the plugin's current health state.
   pub fn health(&self) -> &PluginHealth {
      &self.health
   }

   /// Returns the count of traps currently inside the sliding window at
   /// `now_ms`.
   pub fn traps_in_window(&mut self, now_ms: u64) -> usize {
      self.prune_expired(now_ms);
      self.traps.len()
   }

   fn prune_expired(&mut self, now_ms: u64) {
      while let Some(&oldest) = self.traps.front() {
         if now_ms.saturating_sub(oldest) >= BREAKER_WINDOW_MS {
            self.traps.pop_front();
         } else {
            break;
         }
      }
   }
}
