//! Pure-safe unit tests for Wave 3 policy flags, clamping, URL scheme guards,
//! friend-request sorting, zoom pan math, and empty-signature hook install.

#![forbid(unsafe_code)]

use std::sync::PoisonError;

use phencord_sigscan::Wave3HookSigs;

use super::{
   wave3_hooks::{
      Wave3InstallSummary,
      install_wave3_hooks,
      should_bypass_suspicious_download,
   },
   wave3_policy::{
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_ASC,
      FRIEND_SORT_DEFAULT,
      FRIEND_SORT_DESC,
      MAX_AVATAR_ZOOM_X100,
      MIN_AVATAR_ZOOM_X100,
      POLICY_ALWAYS_TRUST,
      POLICY_BETTER_FOLDERS_CLOSE_OTHERS,
      POLICY_BETTER_GIF_PICKER,
      POLICY_BETTER_UPLOAD_BUTTON,
      POLICY_COLOR_SIGHTED,
      POLICY_IMAGE_ZOOM,
      POLICY_NO_BLOCKED_MESSAGES,
      POLICY_NO_PROFILE_THEMES,
      POLICY_PICTURE_IN_PICTURE,
      POLICY_REVEAL_ALL_SPOILERS,
      POLICY_SHIKI_CODEBLOCKS,
      POLICY_SHOW_HIDDEN_MOD_VIEW,
      POLICY_SHOW_HIDDEN_TIMEOUT_PERM,
      POLICY_SORT_FRIEND_REQUESTS,
      POLICY_UNLOCKED_AVATAR_ZOOM,
      POLICY_VOICE_MESSAGES,
      avatar_zoom_f32_to_x100,
      avatar_zoom_max,
      clamp_avatar_zoom,
      clamp_friend_sort_mode,
      clamp_zoom_x100,
      compute_avatar_zoom_pan,
      friend_sort_mode,
      is_http_or_https_url,
      is_policy_enabled,
      policy_bits,
      reset_policy_state,
      set_policy_state,
      sort_friend_request_entries,
   },
};

fn make_entry(since: Option<u64>, user_id: u64, kind: u8) -> [u8; 32] {
   let mut out = [0u8; 32];
   match since {
      Some(ts) => {
         out[0..8].copy_from_slice(&1u64.to_ne_bytes());
         out[8..16].copy_from_slice(&ts.to_ne_bytes());
      },
      None => {
         out[0..8].copy_from_slice(&0u64.to_ne_bytes());
      },
   }
   out[16..24].copy_from_slice(&user_id.to_ne_bytes());
   out[24] = kind;
   out
}

fn entry_user_id(entry: &[u8; 32]) -> u64 {
   u64::from_ne_bytes([
      entry[16], entry[17], entry[18], entry[19], entry[20], entry[21], entry[22], entry[23],
   ])
}

#[test]
fn policy_bits_are_distinct_and_cover_low_16_bits() {
   let all = [
      POLICY_ALWAYS_TRUST,
      POLICY_BETTER_GIF_PICKER,
      POLICY_PICTURE_IN_PICTURE,
      POLICY_VOICE_MESSAGES,
      POLICY_REVEAL_ALL_SPOILERS,
      POLICY_UNLOCKED_AVATAR_ZOOM,
      POLICY_COLOR_SIGHTED,
      POLICY_NO_PROFILE_THEMES,
      POLICY_NO_BLOCKED_MESSAGES,
      POLICY_SORT_FRIEND_REQUESTS,
      POLICY_BETTER_FOLDERS_CLOSE_OTHERS,
      POLICY_SHOW_HIDDEN_TIMEOUT_PERM,
      POLICY_SHOW_HIDDEN_MOD_VIEW,
      POLICY_SHIKI_CODEBLOCKS,
      POLICY_IMAGE_ZOOM,
      POLICY_BETTER_UPLOAD_BUTTON,
   ];
   let mut union = 0u32;
   for bit in all {
      assert_eq!(bit.count_ones(), 1, "expected single bit for {bit:#x}");
      assert_eq!(union & bit, 0, "duplicate bit {bit:#x}");
      union |= bit;
   }
   assert_eq!(union, 0xFFFF);
}

#[test]
fn set_policy_state_clamps_and_reset_restores_defaults() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   reset_policy_state();

   assert_eq!(policy_bits(), 0);
   assert!(!is_policy_enabled(0));
   assert!(!is_policy_enabled(POLICY_ALWAYS_TRUST));
   assert!((avatar_zoom_max() - 2.0).abs() < 1.0e-6);
   assert_eq!(friend_sort_mode(), FRIEND_SORT_DEFAULT);

   let mask =
      POLICY_REVEAL_ALL_SPOILERS | POLICY_UNLOCKED_AVATAR_ZOOM | POLICY_SORT_FRIEND_REQUESTS;
   set_policy_state(mask, 0, 9);
   assert!(is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS));
   assert!(is_policy_enabled(mask));
   assert!(!is_policy_enabled(POLICY_VOICE_MESSAGES));
   assert!((avatar_zoom_max() - 1.0).abs() < 1.0e-6);
   assert_eq!(friend_sort_mode(), FRIEND_SORT_DESC);

   set_policy_state(POLICY_PICTURE_IN_PICTURE, 9999, 1);
   assert!((avatar_zoom_max() - 16.0).abs() < 1.0e-6);
   assert_eq!(friend_sort_mode(), FRIEND_SORT_ASC);

   reset_policy_state();
   assert_eq!(policy_bits(), 0);
   assert!((avatar_zoom_max() - (DEFAULT_AVATAR_ZOOM_X100 as f32 / 100.0)).abs() < 1.0e-6);
   assert_eq!(friend_sort_mode(), FRIEND_SORT_DEFAULT);
}

#[test]
fn zoom_and_sort_clamping_handle_edge_values() {
   assert_eq!(clamp_zoom_x100(0), MIN_AVATAR_ZOOM_X100);
   assert_eq!(clamp_zoom_x100(99), MIN_AVATAR_ZOOM_X100);
   assert_eq!(clamp_zoom_x100(100), 100);
   assert_eq!(clamp_zoom_x100(450), 450);
   assert_eq!(clamp_zoom_x100(1600), 1600);
   assert_eq!(clamp_zoom_x100(9999), MAX_AVATAR_ZOOM_X100);

   assert_eq!(avatar_zoom_f32_to_x100(f32::NAN), MIN_AVATAR_ZOOM_X100);
   assert_eq!(
      avatar_zoom_f32_to_x100(f32::NEG_INFINITY),
      MIN_AVATAR_ZOOM_X100
   );
   assert_eq!(avatar_zoom_f32_to_x100(0.0), MIN_AVATAR_ZOOM_X100);
   assert_eq!(avatar_zoom_f32_to_x100(3.5), 350);
   assert_eq!(avatar_zoom_f32_to_x100(9999.0), MAX_AVATAR_ZOOM_X100);
   assert_eq!(avatar_zoom_f32_to_x100(f32::INFINITY), MAX_AVATAR_ZOOM_X100);

   assert!((clamp_avatar_zoom(f32::NAN, 4.0) - 1.0).abs() < 1.0e-6);
   assert!((clamp_avatar_zoom(0.0, 4.0) - 1.0).abs() < 1.0e-6);
   assert!((clamp_avatar_zoom(3.25, 4.0) - 3.25).abs() < 1.0e-6);
   assert!((clamp_avatar_zoom(99.0, 4.0) - 4.0).abs() < 1.0e-6);

   assert_eq!(clamp_friend_sort_mode(0), FRIEND_SORT_DEFAULT);
   assert_eq!(clamp_friend_sort_mode(1), FRIEND_SORT_ASC);
   assert_eq!(clamp_friend_sort_mode(2), FRIEND_SORT_DESC);
   assert_eq!(clamp_friend_sort_mode(3), FRIEND_SORT_DESC);
   assert_eq!(clamp_friend_sort_mode(u8::MAX), FRIEND_SORT_DESC);
}

#[test]
fn always_trust_url_guard_allows_only_http_and_https() {
   assert!(is_http_or_https_url(
      "https://github.com/org/repo/releases/download/v1/a.zip"
   ));
   assert!(is_http_or_https_url("HTTPS://example.com/file"));
   assert!(is_http_or_https_url("http://example.com/file"));
   assert!(!is_http_or_https_url("file:///etc/passwd"));
   assert!(!is_http_or_https_url("javascript:alert(1)"));
   assert!(!is_http_or_https_url("data:text/html,hi"));
   assert!(!is_http_or_https_url("smb://host/share"));
   assert!(!is_http_or_https_url(""));
}

#[test]
fn compute_avatar_zoom_pan_clamps_zoom_and_rejects_non_finite() {
   let out = compute_avatar_zoom_pan(8.0, 4.0, 200.0, 100.0, 200.0, 100.0, 999.0, -999.0)
      .expect("finite inputs");
   // clamped = 4.0, dx = 600 -> [-300, 300], dy = 300 -> [150, -150]
   assert_eq!(out, [150.0, -150.0, -300.0, 300.0, 300.0, -150.0, 4.0]);
   assert!(compute_avatar_zoom_pan(3.0, 4.0, f32::NAN, 100.0, 200.0, 100.0, 0.0, 0.0).is_none());
   assert!(
      compute_avatar_zoom_pan(3.0, 4.0, 200.0, 100.0, 200.0, 100.0, f32::INFINITY, 0.0).is_none()
   );
}

#[test]
fn sort_friend_request_entries_sorts_stably_with_missing_timestamps_last() {
   let base = [
      make_entry(Some(200), 1, 1),
      make_entry(None, 2, 1),
      make_entry(Some(100), 3, 1),
      make_entry(Some(200), 4, 0),
      make_entry(None, 5, 1),
      make_entry(Some(300), 6, 1),
   ];

   let mut unchanged = base;
   sort_friend_request_entries(&mut unchanged, FRIEND_SORT_DEFAULT);
   assert_eq!(
      unchanged.iter().map(entry_user_id).collect::<Vec<_>>(),
      vec![1, 2, 3, 4, 5, 6]
   );

   let mut asc = base;
   sort_friend_request_entries(&mut asc, FRIEND_SORT_ASC);
   assert_eq!(asc.iter().map(entry_user_id).collect::<Vec<_>>(), vec![
      3, 1, 4, 6, 2, 5
   ]);

   let mut desc = base;
   sort_friend_request_entries(&mut desc, FRIEND_SORT_DESC);
   assert_eq!(desc.iter().map(entry_user_id).collect::<Vec<_>>(), vec![
      6, 1, 4, 3, 2, 5
   ]);
}

#[test]
fn color_sighted_status_geom_maps_only_non_typing_shapes_1_to_4() {
   use super::wave3_hooks_part3::map_avatar_status_geom_args;
   for status in 1..=4 {
      assert_eq!(map_avatar_status_geom_args(true, status, 1, 0), (0, 0, 0));
      assert_eq!(
         map_avatar_status_geom_args(false, status, 1, 0),
         (status, 1, 0)
      );
      assert_eq!(
         map_avatar_status_geom_args(true, status, 0, 1),
         (status, 0, 1)
      );
   }
   assert_eq!(map_avatar_status_geom_args(true, 0, 1, 0), (0, 1, 0));
   assert_eq!(map_avatar_status_geom_args(true, 5, 0, 0), (5, 0, 0));
}

#[test]
fn suspicious_download_bypass_requires_always_trust_file_policy_bit() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   reset_policy_state();

   assert_eq!(policy_bits(), 0);
   assert!(!should_bypass_suspicious_download(
      "https://example.com/setup.exe"
   ));
   assert!(!should_bypass_suspicious_download(
      "http://example.com/setup.exe"
   ));

   set_policy_state(POLICY_ALWAYS_TRUST, 200, 0);
   assert!(should_bypass_suspicious_download(
      "https://example.com/setup.exe"
   ));
   assert!(should_bypass_suspicious_download(
      "http://example.com/setup.exe"
   ));
   assert!(!should_bypass_suspicious_download("file:///etc/passwd"));
   assert!(!should_bypass_suspicious_download("javascript:alert(1)"));

   reset_policy_state();
   assert!(!should_bypass_suspicious_download(
      "https://example.com/setup.exe"
   ));
}

#[test]
fn install_wave3_hooks_with_default_sigs_is_safe_noop() {
   let summary = install_wave3_hooks(0, &Wave3HookSigs::default());
   assert_eq!(summary.installed, 0);
   assert_eq!(summary.failed, 0);
   assert_eq!(summary, Wave3InstallSummary {
      installed: 0,
      skipped:   summary.skipped,
      failed:    0,
   });
   assert!(summary.skipped > 0);
}
