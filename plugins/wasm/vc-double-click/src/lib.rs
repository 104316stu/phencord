//! `vcDoubleClick` WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   VoiceDecision,
   VoiceEvent,
};

/// Default double-click window when the host does not supply an OS interval.
pub const DEFAULT_DOUBLE_CLICK_MS: u64 = 400;
const MIN_DOUBLE_CLICK_MS: u64 = 100;
const MAX_DOUBLE_CLICK_MS: u64 = 2_000;

/// Requires two clicks on the same voice channel within the OS double-click
/// window to join.
#[phencord_sdk::plugin(
    id = "vcDoubleClick",
    name = "VoiceChatDoubleClick",
    description = "Connects you to a voice channel only after two quick clicks",
    authors = ["aerosstube"],
    tags = ["Voice"],
    needs = [VoiceJoin, Time],
)]
#[derive(Default)]
pub struct VcDoubleClickPlugin {
   enabled:    bool,
   last_click: Option<(String, u64)>,
}

/// Clamps an optional OS double-click threshold to `100..=2000` ms (default
/// `400` ms).
pub fn clamp_double_click_ms(os_ms: Option<u64>) -> u64 {
   os_ms
      .unwrap_or(DEFAULT_DOUBLE_CLICK_MS)
      .clamp(MIN_DOUBLE_CLICK_MS, MAX_DOUBLE_CLICK_MS)
}

impl Plugin for VcDoubleClickPlugin {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      VcDoubleClickPlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.last_click = None;
      Ok(())
   }

   fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
      self.last_click = None;
   }

   fn on_voice_event(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      event: &VoiceEvent,
   ) -> VoiceDecision {
      let VoiceEvent::VoiceJoin(check) = event else {
         return VoiceDecision::Pass;
      };
      if !self.enabled {
         return VoiceDecision::AllowJoin(true);
      }

      let threshold_ms = clamp_double_click_ms(cx.voice().os_double_click_ms().ok().flatten());
      let now_ms = cx.time().now_ms().unwrap_or(check.now_ms);

      if let Some((ref prev_id, prev_ms)) = self.last_click {
         if prev_id == &check.channel_id {
            if let Some(delta) = now_ms.checked_sub(prev_ms) {
               if delta <= threshold_ms {
                  self.last_click = None;
                  return VoiceDecision::AllowJoin(true);
               }
            }
         }
      }

      self.last_click = Some((check.channel_id.clone(), now_ms));
      VoiceDecision::AllowJoin(false)
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::{
      Grant,
      Plugin,
      VoiceDecision,
      VoiceEvent,
      VoiceJoinCheck,
      testing::TestHarness,
   };

   use super::{
      DEFAULT_DOUBLE_CLICK_MS,
      VcDoubleClickPlugin,
      clamp_double_click_ms,
   };

   fn join_event(channel_id: &str, now_ms: u64) -> VoiceEvent {
      VoiceEvent::VoiceJoin(VoiceJoinCheck {
         channel_id: channel_id.to_owned(),
         now_ms,
      })
   }

   #[test]
   fn manifest_matches_native_spec_and_grants() {
      let manifest = <VcDoubleClickPlugin as Plugin>::manifest();
      assert_eq!(manifest.id, "vcDoubleClick");
      assert_eq!(manifest.name, "VoiceChatDoubleClick");
      assert_eq!(manifest.authors, vec!["aerosstube"]);
      assert_eq!(manifest.tags, vec!["Voice"]);
      assert!(!manifest.default_enabled);
      assert!(!manifest.requires_restart);
      assert!(manifest.dependencies.is_empty());
      assert_eq!(manifest.needs, vec![Grant::VoiceJoin, Grant::Time]);
      assert!(manifest.settings.is_empty());
   }

   #[test]
   fn double_click_allows_only_second_click_within_window_and_clears_state() {
      let mut harness = TestHarness::<VcDoubleClickPlugin>::new();
      harness.enable().expect("enable vcDoubleClick");
      harness.host_mut().now_ms = 1_000;

      assert_eq!(
         harness.dispatch_voice(&join_event("vc-1", 0)),
         VoiceDecision::AllowJoin(false)
      );
      harness.host_mut().advance_ms(DEFAULT_DOUBLE_CLICK_MS);
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-1", 0)),
         VoiceDecision::AllowJoin(true)
      );

      // Armed state was cleared, so a third rapid click blocks again.
      harness.host_mut().advance_ms(50);
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-1", 0)),
         VoiceDecision::AllowJoin(false)
      );
   }

   #[test]
   fn channel_switch_and_expired_window_rearm_gate() {
      let mut harness = TestHarness::<VcDoubleClickPlugin>::new();
      harness.enable().expect("enable vcDoubleClick");
      harness.host_mut().now_ms = 500;

      // Mirrors plugins/voice_audio/tests_media.rs sequence.
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-a", 0)),
         VoiceDecision::AllowJoin(false)
      );
      harness.host_mut().advance_ms(100);
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-b", 0)),
         VoiceDecision::AllowJoin(false)
      );
      harness.host_mut().advance_ms(150);
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-b", 0)),
         VoiceDecision::AllowJoin(true)
      );

      // Expired window requires a fresh pair of clicks.
      harness.host_mut().advance_ms(1_000);
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-b", 0)),
         VoiceDecision::AllowJoin(false)
      );
      harness.host_mut().advance_ms(401);
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-b", 0)),
         VoiceDecision::AllowJoin(false)
      );
      harness.host_mut().advance_ms(200);
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-b", 0)),
         VoiceDecision::AllowJoin(true)
      );
   }

   #[test]
   fn os_double_click_threshold_is_clamped_and_backwards_clock_rearms() {
      assert_eq!(clamp_double_click_ms(None), 400);
      assert_eq!(clamp_double_click_ms(Some(10)), 100);
      assert_eq!(clamp_double_click_ms(Some(650)), 650);
      assert_eq!(clamp_double_click_ms(Some(9_999)), 2_000);

      let mut harness = TestHarness::<VcDoubleClickPlugin>::new();
      harness.enable().expect("enable vcDoubleClick");
      harness.host_mut().os_double_click_ms = Some(10); // Clamped to 100 ms.
      harness.host_mut().now_ms = 1_000;
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-c", 0)),
         VoiceDecision::AllowJoin(false)
      );
      harness.host_mut().advance_ms(100);
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-c", 0)),
         VoiceDecision::AllowJoin(true)
      );

      harness.host_mut().os_double_click_ms = Some(5_000); // Clamped to 2000 ms.
      harness.host_mut().now_ms = 2_000;
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-d", 0)),
         VoiceDecision::AllowJoin(false)
      );
      harness.host_mut().advance_ms(2_000);
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-d", 0)),
         VoiceDecision::AllowJoin(true)
      );

      // Moving the clock backwards rearms safely instead of allowing.
      harness.host_mut().now_ms = 5_000;
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-e", 0)),
         VoiceDecision::AllowJoin(false)
      );
      harness.host_mut().now_ms = 4_900;
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-e", 0)),
         VoiceDecision::AllowJoin(false)
      );
      harness.host_mut().now_ms = 4_950;
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-e", 0)),
         VoiceDecision::AllowJoin(true)
      );
   }

   #[test]
   fn disable_clears_armed_state_and_non_join_events_pass() {
      let mut harness = TestHarness::<VcDoubleClickPlugin>::new();
      harness.enable().expect("enable vcDoubleClick");
      harness.host_mut().now_ms = 100;
      assert_eq!(
         harness.dispatch_voice(&VoiceEvent::VoiceVolume(120.0)),
         VoiceDecision::Pass
      );
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-x", 0)),
         VoiceDecision::AllowJoin(false)
      );
      harness.disable();
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-x", 0)),
         VoiceDecision::AllowJoin(true)
      );

      // Re-enabling starts clean without the previous armed click.
      harness.enable().expect("re-enable vcDoubleClick");
      harness.host_mut().now_ms = 150;
      assert_eq!(
         harness.dispatch_voice(&join_event("vc-x", 0)),
         VoiceDecision::AllowJoin(false)
      );
   }
}
