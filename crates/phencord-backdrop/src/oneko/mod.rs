//! Native click-through `oneko` cat sprite overlay subsystem.
//!
//! Disabled mode is zero-cost: no tick timer runs and no background threads
//! remain alive when `enabled == false`.

pub mod fsm;
pub mod sprites;
mod z_order;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod linux;
#[cfg(target_os = "macos")] mod macos;
#[cfg(target_os = "windows")] mod windows;

#[cfg(test)] mod tests;

/// Minimum allowed cat chase speed in logical pixels per tick.
pub const MIN_SPEED: f32 = 1.0;
/// Maximum allowed cat chase speed in logical pixels per tick.
pub const MAX_SPEED: f32 = 100.0;
/// Default cat chase speed in logical pixels per tick.
pub const DEFAULT_SPEED: f32 = 10.0;

/// Runtime configuration for the click-through `oneko` overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnekoConfig {
   /// Whether the cat overlay is shown and chasing the cursor.
   pub enabled: bool,
   /// Movement speed in logical pixels per 100ms tick (`1.0..=100.0`).
   pub speed:   f32,
}

impl Default for OnekoConfig {
   fn default() -> Self {
      Self {
         enabled: false,
         speed:   DEFAULT_SPEED,
      }
   }
}

/// Sanitizes an arbitrary speed value into `MIN_SPEED..=MAX_SPEED`, replacing
/// `NaN` or infinite inputs with `DEFAULT_SPEED`.
#[inline]
pub fn clamp_speed(speed: f32) -> f32 {
   if !speed.is_finite() {
      DEFAULT_SPEED
   } else {
      speed.clamp(MIN_SPEED, MAX_SPEED)
   }
}

impl OnekoConfig {
   /// Returns a copy of this configuration with `speed` safely clamped.
   #[inline]
   pub fn sanitized(self) -> Self {
      Self {
         enabled: self.enabled,
         speed:   clamp_speed(self.speed),
      }
   }
}

/// Applies or updates the `oneko` overlay configuration.
///
/// Idempotent: calling with `enabled == false` cleanly stops the tick timer
/// and hides/releases the overlay window with zero idle CPU and zero
/// background threads.
pub fn set_config(cfg: OnekoConfig) {
   let clean = cfg.sanitized();
   #[cfg(target_os = "macos")]
   macos::set_config(clean);
   #[cfg(target_os = "windows")]
   windows::set_config(clean);
   #[cfg(not(any(target_os = "macos", target_os = "windows")))]
   linux::set_config(clean);
}

/// Cleanly stops the `oneko` overlay and releases all OS window resources.
pub fn shutdown() {
   #[cfg(target_os = "macos")]
   macos::shutdown();
   #[cfg(target_os = "windows")]
   windows::shutdown();
   #[cfg(not(any(target_os = "macos", target_os = "windows")))]
   linux::shutdown();
}

/// Returns `true` while the `oneko` overlay subsystem is active.
pub fn is_active() -> bool {
   #[cfg(target_os = "macos")]
   {
      macos::is_active()
   }
   #[cfg(target_os = "windows")]
   {
      windows::is_active()
   }
   #[cfg(not(any(target_os = "macos", target_os = "windows")))]
   {
      linux::is_active()
   }
}
