//! Tests of the embed plugins and the script they put into the player.

use phencord_common::PhencordConfig;
use serde_json::json;

use super::{
   BETTER_YOUTUBE_SPEC,
   FIX_SPOTIFY_SPEC,
   NOTHING,
   Options,
   extended,
   options,
   script::{
      page_script,
      volume,
   },
};
use crate::plugins::{
   apply_config,
   availability::{
      TargetPlatform,
      set_platform_for_tests,
   },
   init_at_boot,
   tests_lifecycle::{
      TestEnvGuard,
      base_config_matching_boot_fakenitro,
   },
};

const PLAYER: &[u8] = b"(function () {\n  post({discordEmbedDiag: 'play() rejected: '});\n})();";

fn config(spotify: bool, youtube: bool) -> PhencordConfig {
   let mut cfg = base_config_matching_boot_fakenitro();
   cfg.plugins.insert(FIX_SPOTIFY_SPEC.id.to_owned(), spotify);
   cfg.plugins
      .insert(BETTER_YOUTUBE_SPEC.id.to_owned(), youtube);
   cfg
}

#[test]
fn embed_volume_is_a_number_from_zero_to_one() {
   assert_eq!(volume(10.0), Some(0.1));
   assert_eq!(volume(7.979_579_710_406_447), Some(0.08));
   assert_eq!(volume(-5.0), Some(0.0));
   assert_eq!(volume(250.0), Some(1.0));
   assert_eq!(volume(f64::NAN), None);
   assert_eq!(volume(f64::INFINITY), None);
}

#[test]
fn embed_script_has_every_setting_filled_in() {
   let off = page_script(&NOTHING);
   assert!(off.contains("const volume = null;"));
   assert!(off.contains("const fixBlockedEmbeds = false;"));
   assert!(off.contains("const blockAds = false;"));
   let on = page_script(&Options {
      spotify_volume:     Some(0.08),
      fix_blocked_embeds: true,
      block_ads:          true,
   });
   assert!(on.contains("const volume = 0.08;"));
   assert!(on.contains("const fixBlockedEmbeds = true;"));
   assert!(on.contains("const blockAds = true;"));
   for text in [off, on] {
      assert!(!text.contains("__"), "a placeholder is left");
      assert!(text.is_ascii());
   }
}

#[test]
fn embed_plugins_follow_their_switches_and_settings() {
   let _env = TestEnvGuard::acquire();
   set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
   assert_eq!(options(), NOTHING);
   assert_eq!(extended(PLAYER), None, "nothing is on");

   init_at_boot(&config(true, false));
   assert_eq!(options(), Options {
      spotify_volume: Some(0.1),
      ..NOTHING
   });

   let mut cfg = config(true, true);
   cfg.set_plugin_setting(FIX_SPOTIFY_SPEC.id, "volume", json!(8));
   cfg.set_plugin_setting(BETTER_YOUTUBE_SPEC.id, "blockAds", json!(false));
   apply_config(&cfg);
   assert_eq!(options(), Options {
      spotify_volume:     Some(0.08),
      fix_blocked_embeds: true,
      block_ads:          false,
   });

   apply_config(&config(false, true));
   assert_eq!(options(), Options {
      spotify_volume:     None,
      fix_blocked_embeds: true,
      block_ads:          true,
   });
   apply_config(&config(false, false));
   assert_eq!(options(), NOTHING);
}

#[test]
fn embed_script_goes_behind_discords_own_and_nowhere_else() {
   let _env = TestEnvGuard::acquire();
   set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
   init_at_boot(&config(true, true));
   let text = extended(PLAYER).expect("the script of the player");
   assert!(text.as_bytes().starts_with(PLAYER));
   assert_eq!(text.as_bytes()[PLAYER.len()], b'\n');
   assert!(text.ends_with("})();\n"));
   let again = extended(PLAYER).unwrap();
   assert_eq!(text.as_ptr(), again.as_ptr(), "made only once");

   assert_eq!(extended(b"Object.defineProperty(window, 'ipc', {});"), None);
   assert_eq!(extended(b""), None);
   let long = [PLAYER, &[b' '; 0x1000]].concat();
   assert_eq!(extended(&long), None);
   let broken = [PLAYER, &[0xFF]].concat();
   assert_eq!(extended(&broken), None);
}
