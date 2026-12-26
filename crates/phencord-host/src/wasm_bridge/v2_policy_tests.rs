//! Unit tests for Stage 0C-1 ABI v2 policy state, timers, loopback overlay
//! framing, `get_setting_string` JSON serialization, gateway-event bitmask,
//! typed music RPC, and dual-dir built-in/user discovery.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   fs,
   path::PathBuf,
   sync::{
      Arc,
      Mutex,
      RwLock,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_sdk::{
   types::{
      ABI_VERSION,
      Grant,
      HostError,
      PluginManifest,
   },
   types_v2::{
      ALLOWED_GATEWAY_EVENTS,
      UrlConfirmPolicy,
      UrlVerdict,
   },
   types_v2_system::{
      AutoDndPolicy,
      ClientUiPolicyPatch,
      CustomIdlePolicy,
      CustomRpcSnapshot,
      LocalOverlayRequest,
      LocalOverlayTransport,
      MessageAlertPolicy,
      MusicRpcSnapshot,
      NavRoute,
      NavigateStatus,
      PresenceFilterPolicy,
      RpcButton,
      SearchQueryPolicy,
      ShowAllButtonsConfig,
      SuperReactionConfig,
      UserStatus,
   },
};
use phencord_wasm_host::{
   HostBackend,
   MANIFEST_SECTION_NAME,
   MockHostBackend,
   PluginSource,
   WasmPluginHost,
};
use serde_json::json;

use super::{
   host_impl::LoaderHostBackend,
   is_shadow_forbidden,
   pre_scan_for_boot,
   reload_from_disk,
   reset_for_tests,
   ui_snapshot,
   v2_backend_policy,
   v2_overlay,
   v2_policy_state,
   v2_timers,
};
use crate::plugins::api::HookCaps;

static V2_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempHome(PathBuf);

impl TempHome {
   fn new(label: &str) -> Self {
      let seq = V2_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
      let dir = std::env::temp_dir().join(format!(
         "phencord-v2-policy-{label}-{}-{seq}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&dir);
      let paths = PhencordPaths::from_root(dir.clone());
      fs::create_dir_all(paths.builtin_plugins_dir()).expect("create builtin dir");
      fs::create_dir_all(&paths.plugins_dir).expect("create user plugins dir");
      Self(dir)
   }

   fn paths(&self) -> PhencordPaths {
      PhencordPaths::from_root(self.0.clone())
   }
}

impl Drop for TempHome {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
   }
}

struct TestGuard {
   _lock: std::sync::MutexGuard<'static, ()>,
}

impl TestGuard {
   fn acquire() -> Self {
      let lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      crate::plugins::reset_for_tests();
      reset_for_tests();
      let _ = v2_backend_policy::take_restored_statuses_for_tests();
      Self { _lock: lock }
   }
}

impl Drop for TestGuard {
   fn drop(&mut self) {
      let _ = v2_backend_policy::take_restored_statuses_for_tests();
      crate::plugins::reset_for_tests();
      reset_for_tests();
   }
}

fn push_uleb128(out: &mut Vec<u8>, mut value: usize) {
   loop {
      let mut byte = (value & 0x7F) as u8;
      value >>= 7;
      if value != 0 {
         byte |= 0x80;
      }
      out.push(byte);
      if value == 0 {
         break;
      }
   }
}

fn encode_manifest_wasm(id: &str, name: &str, needs: Vec<Grant>) -> Vec<u8> {
   let manifest = PluginManifest {
      abi_version: ABI_VERSION,
      id: id.to_owned(),
      name: name.to_owned(),
      version: "0.2.0".to_owned(),
      description: "Stage 0C-1 test".to_owned(),
      authors: vec!["tester".to_owned()],
      tags: vec!["Utility".to_owned()],
      default_enabled: false,
      requires_restart: false,
      dependencies: Vec::new(),
      needs,
      settings: Vec::new(),
   };
   let json = serde_json::to_vec(&manifest).expect("serialize manifest");
   let sec = MANIFEST_SECTION_NAME.as_bytes();
   let mut payload = Vec::new();
   push_uleb128(&mut payload, sec.len());
   payload.extend_from_slice(sec);
   payload.extend_from_slice(&json);
   let mut wasm = vec![0x00, b'a', b's', b'm', 0x0D, 0x00, 0x01, 0x00, 0x00];
   push_uleb128(&mut wasm, payload.len());
   wasm.extend_from_slice(&payload);
   wasm
}

#[test]
fn url_policies_validate_and_never_downgrade_blocked_schemes() {
   let _g = TestGuard::acquire();
   let backend = LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))));

   assert!(!v2_policy_state::is_url_intercept_active());
   assert!(!v2_policy_state::should_skip_url_confirm(
      "https://example.com"
   ));
   assert_eq!(
      super::evaluate_open_url("https://example.com"),
      UrlVerdict::Pass
   );

   backend
      .set_url_intercept_enabled("openInApp", true)
      .unwrap();
   assert!(v2_policy_state::is_url_intercept_active());
   assert!(v2_policy_state::active_policy_hook_caps().contains(HookCaps::OPEN_URL));

   backend
      .set_url_confirm_policy(
         "alwaysTrust",
         Some(&UrlConfirmPolicy {
            trusted_domains:        vec!["example.com".to_owned()],
            trust_all_public_https: false,
         }),
      )
      .unwrap();
   assert!(v2_policy_state::should_skip_url_confirm(
      "https://example.com/path"
   ));
   assert!(!v2_policy_state::should_skip_url_confirm(
      "https://other.com/path"
   ));
   assert!(!v2_policy_state::should_skip_url_confirm(
      "file:///etc/passwd"
   ));
   assert!(!v2_policy_state::should_skip_url_confirm(
      "javascript:alert(1)"
   ));
   assert!(!v2_policy_state::should_skip_url_confirm(
      "https://127.0.0.1/secret"
   ));

   // Even trust_all_public_https never downgrades private IPs or blocked
   // schemes.
   backend
      .set_url_confirm_policy(
         "alwaysTrust",
         Some(&UrlConfirmPolicy {
            trusted_domains:        Vec::new(),
            trust_all_public_https: true,
         }),
      )
      .unwrap();
   // Setting url_confirm_policy alone (`domain = true, file = false`) must NOT
   // raise `CLIENT_GATES`; only `POLICY_ALWAYS_TRUST` (`file = true`) does.
   assert!(!v2_policy_state::active_policy_hook_caps().contains(HookCaps::CLIENT_GATES));
   assert!(v2_policy_state::should_skip_url_confirm(
      "https://rust-lang.org"
   ));
   assert!(!v2_policy_state::should_skip_url_confirm(
      "https://192.168.1.1/"
   ));
   assert!(!v2_policy_state::should_skip_url_confirm(
      "smb://evil/share"
   ));

   backend.revoke_plugin_v2_resources("openInApp");
   assert!(!v2_policy_state::is_url_intercept_active());
   assert!(!v2_policy_state::active_policy_hook_caps().contains(HookCaps::CLIENT_GATES));
   assert!(v2_policy_state::should_skip_url_confirm(
      "https://rust-lang.org"
   ));
   backend.revoke_plugin_v2_resources("alwaysTrust");
   assert!(!v2_policy_state::should_skip_url_confirm(
      "https://rust-lang.org"
   ));

   super::v2_policy_wave3::set_wave3_client_policy("alwaysTrust", 1 << 0, None, None).unwrap();
   assert!(v2_policy_state::active_policy_hook_caps().contains(HookCaps::CLIENT_GATES));
   backend.revoke_plugin_v2_resources("alwaysTrust");
   assert!(!v2_policy_state::active_policy_hook_caps().contains(HookCaps::CLIENT_GATES));
}

#[test]
fn typing_message_alert_presence_autodnd_and_idle_policies_and_revoke() {
   let _g = TestGuard::acquire();
   let backend = LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))));

   // Typing policy with excluded channel & guild IDs.
   let excl = vec![
      "11111111111111111".to_owned(),
      "22222222222222222".to_owned(),
   ];
   backend
      .set_typing_suppression("silentTyping", true, &excl)
      .unwrap();
   assert!(v2_policy_state::should_suppress_typing(
      "33333333333333333",
      None
   ));
   assert!(!v2_policy_state::should_suppress_typing(
      "11111111111111111",
      None
   ));
   assert!(!v2_policy_state::should_suppress_typing(
      "33333333333333333",
      Some("22222222222222222")
   ));
   assert!(v2_policy_state::active_policy_hook_caps().contains(HookCaps::TYPING));

   // Global onePingPerDM enables MESSAGE_ALERT tracking without blindly muting
   // the first ping.
   backend
      .set_message_alert_mute(
         "onePingPerDM",
         Some(&MessageAlertPolicy {
            enabled:           true,
            channel_to_affect: String::new(),
            allow_mentions:    true,
            allow_everyone:    false,
         }),
      )
      .unwrap();
   assert!(v2_policy_state::is_message_alert_active());
   assert!(!v2_policy_state::should_mute_message_alert(
      444_444_444_444_444_444
   ));
   assert!(
      v2_policy_state::message_alert_policy_for(444_444_444_444_444_444)
         .is_some_and(|p| p.allow_mentions)
   );
   // Channel-specific mute targets exact snowflake.
   backend
      .set_message_alert_mute(
         "chanMute",
         Some(&MessageAlertPolicy {
            enabled:           true,
            channel_to_affect: "55555555555555555".to_owned(),
            allow_mentions:    false,
            allow_everyone:    false,
         }),
      )
      .unwrap();
   assert!(v2_policy_state::should_mute_message_alert(
      55_555_555_555_555_555
   ));
   assert!(!v2_policy_state::should_mute_message_alert(
      66_666_666_666_666_666
   ));

   // Presence filter: whitelist mode keeps listed items & never hides Custom
   // Status (kind 4).
   backend
      .set_presence_filter(
         "ignoreActivities",
         Some(&PresenceFilterPolicy {
            hide_all_games:   false,
            ignore_playing:   false,
            ignore_streaming: true,
            ignore_listening: false,
            ignore_watching:  false,
            ignore_competing: false,
            ignored_app_ids:  vec!["999".to_owned()],
            ignored_names:    vec!["allowed game".to_owned()],
            whitelist_mode:   true,
         }),
      )
      .unwrap();
   assert!(v2_policy_state::should_filter_outbound_activity(
      1, "OBS", None
   ));
   assert!(!v2_policy_state::should_filter_outbound_activity(
      0,
      "Allowed Game",
      None
   ));
   assert!(!v2_policy_state::should_filter_outbound_activity(
      0,
      "Other",
      Some(999)
   ));
   assert!(v2_policy_state::should_filter_outbound_activity(
      0,
      "Other",
      Some(888)
   ));
   assert!(!v2_policy_state::should_filter_outbound_activity(
      4,
      "Custom Status",
      None
   ));

   // Auto-DND policy honors exclude_invisible and target_status, and the
   // status comes back when the plugin goes off during a game.
   backend
      .set_auto_dnd_policy(
         "autoDnd",
         Some(&AutoDndPolicy {
            enabled:           true,
            exclude_invisible: true,
            target_status:     UserStatus::Dnd,
         }),
      )
      .unwrap();
   assert_eq!(v2_policy_state::auto_dnd_status_override(true, 3), None);
   assert_eq!(v2_policy_state::auto_dnd_status_override(true, 0), Some(2));
   assert_eq!(
      v2_policy_state::auto_dnd_on_presence_game(true, 0, false),
      Some(UserStatus::Dnd)
   );
   assert_eq!(
      v2_policy_state::auto_dnd_on_presence_game(false, 2, false),
      Some(UserStatus::Online)
   );
   assert_eq!(
      v2_policy_state::auto_dnd_on_presence_game(true, 1, false),
      Some(UserStatus::Dnd)
   );

   // Custom idle policy: timeout & disable_auto_idle override.
   backend
      .set_custom_idle_policy(
         "customIdle",
         Some(&CustomIdlePolicy {
            disable_auto_idle: false,
            timeout_ms:        120_000,
         }),
      )
      .unwrap();
   assert_eq!(
      v2_policy_state::active_custom_idle_timeout_ms(),
      Some(Some(120_000))
   );
   backend
      .set_custom_idle_policy(
         "neverIdle",
         Some(&CustomIdlePolicy {
            disable_auto_idle: true,
            timeout_ms:        0,
         }),
      )
      .unwrap();
   assert_eq!(v2_policy_state::active_custom_idle_timeout_ms(), Some(None));

   // Revoking all clears every atomic and triggers status restoration.
   for id in [
      "silentTyping",
      "onePingPerDM",
      "chanMute",
      "ignoreActivities",
      "autoDnd",
      "customIdle",
      "neverIdle",
   ] {
      backend.revoke_plugin_v2_resources(id);
   }
   assert!(!v2_policy_state::should_suppress_typing(
      "33333333333333333",
      None
   ));
   assert!(!v2_policy_state::is_message_alert_active());
   assert!(!v2_policy_state::should_filter_outbound_activity(
      1, "OBS", None
   ));
   assert_eq!(v2_policy_state::auto_dnd_status_override(true, 0), None);
   assert_eq!(v2_policy_state::active_custom_idle_timeout_ms(), None);
   assert_eq!(v2_backend_policy::take_restored_statuses_for_tests(), vec![
      ("autoDnd".to_owned(), UserStatus::Idle)
   ]);
}

#[test]
fn auto_dnd_gives_the_status_back_after_discord_was_closed_during_a_game() {
   let presence =
      |has_game, status| v2_policy_state::auto_dnd_on_presence_game(has_game, status, false);
   const ONLINE: u8 = 0;
   const IDLE: u8 = 1;
   const DND: u8 = 2;
   const INVISIBLE: u8 = 3;
   const UNKNOWN: u8 = 4;
   let _g = TestGuard::acquire();
   let home = TempHome::new("auto-dnd");
   let paths = home.paths();
   let start_with = |target_status| {
      let policy = AutoDndPolicy {
         enabled: true,
         exclude_invisible: true,
         target_status,
      };
      reset_for_tests();
      v2_policy_state::set_auto_dnd_paths(&paths);
      v2_policy_state::set_auto_dnd_policy("autoDnd", Some(&policy));
   };
   let start = || start_with(UserStatus::Dnd);
   // The disk is written on another thread a little later.
   let wait_for_disk = |status: Option<UserStatus>| {
      let until = Instant::now() + Duration::from_secs(10);
      while v2_policy_state::kept(&paths, "autoDnd") != status {
         assert!(Instant::now() < until, "{status:?} is not on the disk");
         std::thread::sleep(Duration::from_millis(20));
      }
   };
   let closed_during_a_game = || {
      start();
      assert_eq!(presence(true, IDLE), Some(UserStatus::Dnd));
      wait_for_disk(Some(UserStatus::Idle));
      start();
   };

   closed_during_a_game();
   assert_eq!(presence(false, UNKNOWN), None, "not signed in yet");
   assert_eq!(presence(false, DND), Some(UserStatus::Idle));
   assert_eq!(presence(false, DND), None, "a status picked by hand stays");
   wait_for_disk(None);
   start();
   assert_eq!(presence(false, DND), None);

   closed_during_a_game();
   assert_eq!(presence(true, DND), None, "the game still runs");
   assert_eq!(presence(false, DND), Some(UserStatus::Idle));

   closed_during_a_game();
   assert_eq!(presence(false, ONLINE), None, "changed on another device");
   assert_eq!(presence(false, DND), None);
   wait_for_disk(None);

   closed_during_a_game();
   assert_eq!(presence(true, ONLINE), Some(UserStatus::Dnd));
   wait_for_disk(Some(UserStatus::Online));
   assert_eq!(presence(false, DND), Some(UserStatus::Online));
   wait_for_disk(None);

   // The game was to make invisible by then, and they have chosen that
   // themselves on another device.
   closed_during_a_game();
   start_with(UserStatus::Invisible);
   assert_eq!(presence(false, INVISIBLE), None, "nobody becomes visible");
   wait_for_disk(None);
}

#[test]
fn auto_dnd_leaves_nothing_behind_when_it_changes_or_goes_off_during_a_game() {
   use v2_policy_state::set_auto_dnd_policy as set;

   let presence =
      |has_game, status| v2_policy_state::auto_dnd_on_presence_game(has_game, status, false);
   const ID: &str = "autoDnd";
   const ONLINE: u8 = 0;
   const IDLE: u8 = 1;
   const DND: u8 = 2;
   const INVISIBLE: u8 = 3;
   let _g = TestGuard::acquire();
   let home = TempHome::new("auto-dnd-off");
   let paths = home.paths();
   LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))))
      .set_paths(&paths);
   let wait_for_disk = |status: Option<UserStatus>| {
      let until = Instant::now() + Duration::from_secs(10);
      while v2_policy_state::kept(&paths, ID) != status {
         assert!(Instant::now() < until, "{status:?} is not on the disk");
         std::thread::sleep(Duration::from_millis(20));
      }
   };
   let policy = |exclude_invisible| {
      AutoDndPolicy {
         enabled: true,
         exclude_invisible,
         target_status: UserStatus::Dnd,
      }
   };

   set(ID, Some(&policy(true)));
   assert_eq!(presence(true, INVISIBLE), None, "nobody may see them");
   assert_eq!(presence(false, INVISIBLE), None);

   assert_eq!(presence(true, IDLE), Some(UserStatus::Dnd));
   wait_for_disk(Some(UserStatus::Idle));
   set(ID, Some(&policy(false)));
   assert_eq!(presence(false, DND), Some(UserStatus::Idle));
   wait_for_disk(None);
   assert_eq!(presence(false, DND), None, "picked by hand after the game");

   assert_eq!(presence(true, IDLE), Some(UserStatus::Dnd));
   wait_for_disk(Some(UserStatus::Idle));
   let effects = v2_policy_state::revoke_plugin(ID);
   assert_eq!(effects.restore_status, Some(UserStatus::Idle));
   wait_for_disk(None);
   set(ID, Some(&policy(true)));
   assert_eq!(presence(true, IDLE), Some(UserStatus::Dnd), "on again");

   // Another one picked during the game.
   wait_for_disk(Some(UserStatus::Idle));
   assert_eq!(presence(true, DND), None);
   assert_eq!(presence(true, ONLINE), None);
   wait_for_disk(None);
}

/// The status `AutoDNDWhilePlaying` gives and takes back, by its codes.
struct Playing;

impl Playing {
   const DND: u8 = 2;
   const ID: &'static str = "autoDnd";
   const IDLE: u8 = 1;
   const INVISIBLE: u8 = 3;
   const ONLINE: u8 = 0;

   fn choose(target_status: UserStatus) {
      let policy = AutoDndPolicy {
         enabled: true,
         exclude_invisible: true,
         target_status,
      };
      v2_policy_state::set_auto_dnd_policy(Self::ID, Some(&policy));
   }

   /// What Discord says, while somebody uses the computer.
   fn says(has_game: bool, status: u8) -> Option<UserStatus> {
      v2_policy_state::auto_dnd_on_presence_game(has_game, status, false)
   }

   /// The same after nobody has touched it for a while.
   fn says_inactive(has_game: bool, status: u8) -> Option<UserStatus> {
      v2_policy_state::auto_dnd_on_presence_game(has_game, status, true)
   }

   /// What others see of it, after Discord has said it.
   fn seen(has_game: bool, status: u8) -> u8 {
      let _ = Self::says(has_game, status);
      v2_policy_state::auto_dnd_status_override(has_game, status).unwrap_or(status)
   }

   /// Begins a game online, and Discord has taken Do Not Disturb over.
   fn begin() {
      reset_for_tests();
      Self::choose(UserStatus::Dnd);
      assert_eq!(Self::says(true, Self::ONLINE), Some(UserStatus::Dnd));
      // It has not heard of the new one yet.
      assert_eq!(Self::says(true, Self::ONLINE), None);
      assert_eq!(Self::says(true, Self::DND), None);
   }

   fn comes_back_with_the_plugin_off() -> Option<UserStatus> {
      v2_policy_state::revoke_plugin(Self::ID).restore_status
   }
}

#[test]
fn a_status_picked_during_a_game_stays_after_it() {
   let _g = TestGuard::acquire();
   Playing::begin();
   assert_eq!(
      Playing::says(false, Playing::DND),
      Some(UserStatus::Online),
      "nobody has picked one"
   );
   assert_eq!(Playing::says(false, Playing::DND), None);

   Playing::begin();
   assert_eq!(Playing::says(true, Playing::IDLE), None);
   assert_eq!(Playing::says(false, Playing::IDLE), None);
   assert_eq!(
      Playing::says(true, Playing::IDLE),
      Some(UserStatus::Dnd),
      "the next game"
   );
   assert_eq!(Playing::says(false, Playing::DND), Some(UserStatus::Idle));

   Playing::begin();
   assert_eq!(Playing::says(false, Playing::IDLE), None, "at its very end");

   Playing::begin();
   assert_eq!(Playing::says(true, Playing::ONLINE), None);
   assert_eq!(Playing::says(true, Playing::DND), None);
   assert_eq!(
      Playing::says(false, Playing::DND),
      None,
      "by hand this time"
   );

   Playing::begin();
   assert_eq!(Playing::says(true, Playing::IDLE), None);
   assert_eq!(Playing::comes_back_with_the_plugin_off(), None);
}

#[test]
fn others_see_the_status_picked_during_a_game() {
   let _g = TestGuard::acquire();
   Playing::begin();
   assert_eq!(Playing::seen(true, Playing::DND), Playing::DND);
   for picked in [
      Playing::ONLINE,
      Playing::IDLE,
      Playing::DND,
      Playing::ONLINE,
   ] {
      assert_eq!(Playing::seen(true, picked), picked);
   }
   // Invisible for a while, then online again, all by hand.
   Playing::begin();
   for (has_game, picked) in [(false, Playing::INVISIBLE), (true, Playing::ONLINE)] {
      assert_eq!(Playing::seen(has_game, picked), picked);
   }
   // The next game begins from there.
   assert_eq!(Playing::seen(false, Playing::ONLINE), Playing::ONLINE);
   assert_eq!(Playing::seen(true, Playing::ONLINE), Playing::DND);

   reset_for_tests();
   Playing::choose(UserStatus::Invisible);
   assert_eq!(Playing::seen(true, Playing::ONLINE), Playing::INVISIBLE);
   assert_eq!(Playing::seen(true, Playing::DND), Playing::DND);
   assert_eq!(Playing::seen(true, Playing::ONLINE), Playing::ONLINE);

   // Of two accounts nobody knows which one has picked it.
   reset_for_tests();
   Playing::choose(UserStatus::Invisible);
   for account in [1, 2] {
      crate::plugins::note_ready_account(account, account as u64 * 10);
   }
   for status in [
      Playing::ONLINE,
      Playing::DND,
      Playing::INVISIBLE,
      Playing::ONLINE,
   ] {
      let has_game = status != Playing::INVISIBLE;
      assert_eq!(Playing::seen(has_game, status), Playing::INVISIBLE);
   }
}

#[test]
fn a_status_nobody_has_picked_is_not_taken_for_one() {
   const UNKNOWN: u8 = 4;
   let _g = TestGuard::acquire();
   // The status of the setting from before, and none while Discord connects.
   Playing::begin();
   Playing::choose(UserStatus::Idle);
   assert_eq!(Playing::says(true, Playing::DND), None);
   assert_eq!(Playing::says(false, UNKNOWN), None);
   assert_eq!(Playing::says(false, Playing::DND), Some(UserStatus::Online));

   // Somebody who is online turns idle without a hand on the mouse.
   let begin_online = || {
      reset_for_tests();
      Playing::choose(UserStatus::Online);
      let set = Playing::says(true, Playing::DND);
      assert_eq!(set, Some(UserStatus::Online));
      assert_eq!(Playing::says(true, Playing::ONLINE), None);
      assert_eq!(Playing::says_inactive(true, Playing::IDLE), None);
   };
   begin_online();
   assert_eq!(Playing::says(false, Playing::ONLINE), Some(UserStatus::Dnd));
   begin_online();
   let back = Playing::says_inactive(false, Playing::IDLE);
   assert_eq!(back, Some(UserStatus::Dnd));
   begin_online();
   assert_eq!(Playing::says(true, Playing::IDLE), None, "picked by hand");
   assert_eq!(Playing::says(false, Playing::IDLE), None);
}

/// Discord leaves the game out as soon as somebody is invisible.
#[test]
fn somebody_who_turns_invisible_during_a_game_stays_so() {
   let _g = TestGuard::acquire();
   Playing::begin();
   assert_eq!(Playing::says(false, Playing::INVISIBLE), None);
   assert_eq!(Playing::says(false, Playing::INVISIBLE), None);
   assert_eq!(Playing::comes_back_with_the_plugin_off(), None);

   // Seen again during the same game, by their own choice.
   Playing::begin();
   assert_eq!(Playing::says(false, Playing::INVISIBLE), None);
   assert_eq!(Playing::says(true, Playing::ONLINE), None);
   assert_eq!(Playing::says(false, Playing::ONLINE), None);

   // Before Discord has taken the status of the game over.
   reset_for_tests();
   Playing::choose(UserStatus::Dnd);
   assert_eq!(Playing::says(true, Playing::ONLINE), Some(UserStatus::Dnd));
   assert_eq!(Playing::says(false, Playing::INVISIBLE), None);
   assert_eq!(Playing::says(false, Playing::DND), None);
}

#[test]
fn a_game_that_makes_invisible_never_shows_the_account() {
   let _g = TestGuard::acquire();
   Playing::choose(UserStatus::Invisible);
   let shown = v2_policy_state::auto_dnd_status_override;
   // Discord itself keeps the old status, or it would not tell when the game is
   // over.
   for _ in 0..2 {
      assert_eq!(Playing::says(true, Playing::ONLINE), None);
      assert_eq!(shown(true, Playing::ONLINE), Some(Playing::INVISIBLE));
   }
   assert_eq!(Playing::says(false, Playing::ONLINE), None);
   assert_eq!(shown(false, Playing::ONLINE), None);
   assert_eq!(Playing::comes_back_with_the_plugin_off(), None);
}

/// Discord says the status of every account, but not whose it is.
#[test]
fn the_status_of_another_account_is_not_taken_for_a_choice() {
   let _g = TestGuard::acquire();
   let begin = || {
      Playing::begin();
      for account in [1, 2] {
         crate::plugins::note_ready_account(account, account as u64 * 10);
      }
   };
   begin();
   assert_eq!(Playing::says(true, Playing::IDLE), None);
   assert_eq!(
      Playing::says(false, Playing::IDLE),
      Some(UserStatus::Online)
   );
   // Whoever it is that turned invisible, nobody becomes visible for it.
   begin();
   assert_eq!(Playing::says(false, Playing::INVISIBLE), None);
   assert_eq!(Playing::says(false, Playing::DND), None);
}

#[test]
fn client_ui_policies_experiments_input_badge_panels_and_rpc_lifecycle() {
   let _g = TestGuard::acquire();
   let backend = LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))));

   let patches = [
      ClientUiPolicyPatch::NoMosaic(true),
      ClientUiPolicyPatch::ShowAllMessageButtons(Some(ShowAllButtonsConfig {
         no_delete_safety: true,
         hide_reactions:   true,
      })),
      ClientUiPolicyPatch::LoadingQuote(Some("Stage 0C-1 live quote".to_owned())),
      ClientUiPolicyPatch::MotionFadeDisabled(true),
      ClientUiPolicyPatch::SearchQueryPolicy(Some(SearchQueryPolicy {
         strip_default_filters: true,
         preserve_user_filters: true,
         include_nsfw:          Some(false),
         default_sort:          Some(1),
      })),
      ClientUiPolicyPatch::NoUnblockToJump(true),
      ClientUiPolicyPatch::NoMaskedUrlPaste(true),
      ClientUiPolicyPatch::QuickReactionCount(Some(99)), // clamped to 42
      ClientUiPolicyPatch::SuperReactionPolicy(Some(SuperReactionConfig {
         disable_super_reaction_by_default: true,
         unlimited_super_reaction_playing:  false,
         super_reaction_playing_limit:      12,
      })),
      ClientUiPolicyPatch::TypingAnimationDisabled(true),
      ClientUiPolicyPatch::AlwaysExpandRoles(true),
   ];
   for p in &patches {
      backend.set_client_ui_policy("uiSuite", p).unwrap();
   }

   let caps = v2_policy_state::active_policy_hook_caps();
   assert!(caps.contains(HookCaps::NO_MOSAIC));
   assert!(caps.contains(HookCaps::CLIENT_GATES));
   assert!(caps.contains(HookCaps::LOADING_QUOTES));
   assert!(caps.contains(HookCaps::EXPAND_ROLES));
   assert!(caps.contains(HookCaps::TYPING_ANIMATION));

   assert!(v2_policy_state::is_no_mosaic_active());
   assert!(v2_policy_state::show_all_message_buttons_policy().is_some_and(|c| c.hide_reactions));
   assert_eq!(
      v2_policy_state::active_loading_quote_static(),
      Some("Stage 0C-1 live quote")
   );
   assert!(v2_policy_state::is_motion_fade_disabled());
   assert_eq!(
      v2_policy_state::search_query_policy().and_then(|c| c.default_sort),
      Some(1)
   );
   assert!(v2_policy_state::is_no_unblock_to_jump_active());
   assert!(v2_policy_state::is_no_masked_url_paste_active());
   assert_eq!(v2_policy_state::quick_reaction_count(), Some(42));
   assert_eq!(
      v2_policy_state::super_reaction_policy().map(|c| c.super_reaction_playing_limit),
      Some(12)
   );
   assert!(v2_policy_state::is_typing_animation_disabled());
   assert!(v2_policy_state::is_always_expand_roles_active());

   // Experiments, input policy, system badge.
   backend.set_experiments_enabled("exp", true).unwrap();
   backend
      .set_input_policy("noF1", Some(true), Some(true))
      .unwrap();
   backend
      .set_system_badge_suppressed("noBadge", true)
      .unwrap();
   assert!(v2_policy_state::is_experiments_enabled());
   assert!(v2_policy_state::is_no_f1_active());
   assert!(v2_policy_state::is_no_middle_click_paste_active());
   assert!(v2_policy_state::should_suppress_system_badge());

   // Panel snapshots enforce JSON validity and per-plugin cap (4 panels).
   assert_eq!(
      backend.publish_panel_snapshot("panels", "bad", "not-json"),
      Err(HostError::InvalidArgument)
   );
   for i in 0..4 {
      backend
         .publish_panel_snapshot("panels", &format!("p{i}"), r#"{"ok":true}"#)
         .unwrap();
   }
   assert_eq!(
      backend.publish_panel_snapshot("panels", "p4", r#"{"ok":true}"#),
      Err(HostError::LimitExceeded)
   );
   assert_eq!(
      v2_policy_state::get_panel_snapshot("panels", "p2").as_deref(),
      Some(r#"{"ok":true}"#)
   );
   backend.clear_panel_snapshot("panels", "p2").unwrap();
   assert_eq!(v2_policy_state::get_panel_snapshot("panels", "p2"), None);

   // Custom RPC & Music RPC snapshots + ListenBrainz SSRF check.
   backend
      .update_custom_rpc(
         "rpc1",
         Some(&CustomRpcSnapshot {
            app_id:             "123456789012345678".to_owned(),
            app_name:           "Phencord".to_owned(),
            activity_type:      0,
            details:            Some("Testing".to_owned()),
            state:              None,
            large_image_key:    None,
            large_image_text:   None,
            small_image_key:    None,
            small_image_text:   None,
            start_timestamp_ms: None,
            end_timestamp_ms:   None,
            buttons:            vec![RpcButton {
               label: "Site".to_owned(),
               url:   "https://example.com".to_owned(),
            }],
         }),
      )
      .unwrap();
   backend
      .update_music_rpc(
         "music1",
         Some(&MusicRpcSnapshot {
            provider:             "listenbrainz-compatible".to_owned(),
            username:             "alice".to_owned(),
            api_base:             Some("https://lb.example.com/".to_owned()),
            api_key:              None,
            share_username:       true,
            clickable_links:      true,
            status_display_type:  1,
            name_format:          2,
            missing_art:          0,
            show_logo:            false,
            show_album_cover:     true,
            app_name:             "Music".to_owned(),
            activity_type:        2,
            hide_when_paused:     true,
            show_timestamps:      false,
            use_listening_status: true,
         }),
      )
      .unwrap();
   assert_eq!(
      backend
         .validate_listenbrainz_base("https://lb.example.com/")
         .unwrap(),
      Some("https://lb.example.com".to_owned())
   );
   assert_eq!(
      backend.validate_listenbrainz_base("http://127.0.0.1:8080"),
      Err(HostError::InvalidArgument)
   );
   assert!(v2_policy_state::rpc_snapshots_for_tests().0.is_some());
   assert!(v2_policy_state::rpc_snapshots_for_tests().1.is_some());

   // Typed Music RPC activity builds without PhencordConfig.
   let typed = crate::rpc_ipc::MusicTypedConfig {
      provider:             "lastfm".to_owned(),
      username:             "alice".to_owned(),
      api_base:             None,
      share_username:       true,
      clickable_links:      false,
      status_display_type:  1,
      name_format:          2,
      missing_art:          0,
      show_logo:            true,
      show_album_cover:     false,
      app_name:             "Music".to_owned(),
      activity_type:        0,
      hide_when_paused:     true,
      show_timestamps:      false,
      use_listening_status: true,
   };
   let track = crate::plugins::permissions_rpc_dev::MusicTrackInfo {
      title: "Resonance".to_owned(),
      artist: "HOME".to_owned(),
      album: "Odyssey".to_owned(),
      ..Default::default()
   };
   let act = crate::rpc_ipc::music_activity_from_typed(&typed, &track, true).expect("activity");
   assert_eq!(act["name"], "HOME - Resonance");
   assert_eq!(act["type"], 2);
   assert_eq!(act["assets"]["small_image"], "lastfm-small");
   assert!(crate::rpc_ipc::music_activity_from_typed(&typed, &track, false).is_none());

   // System helpers + loopback overlay single-wrap & validation.
   assert_eq!(backend.copy_text("p1", "hello"), Ok(true));
   assert_eq!(
      backend.navigate("p1", &NavRoute::DmChannel("123456789012345678".to_owned())),
      Ok(NavigateStatus::Navigated)
   );
   assert_eq!(
      backend.navigate(
         "p1",
         &NavRoute::DmMessage(
            "123456789012345678".to_owned(),
            "234567890123456789".to_owned()
         )
      ),
      Ok(NavigateStatus::Navigated)
   );
   assert_eq!(
      backend.navigate(
         "p1",
         &NavRoute::GuildMessage(
            "111111111111111111".to_owned(),
            "222222222222222222".to_owned(),
            "333333333333333333".to_owned(),
         )
      ),
      Ok(NavigateStatus::Navigated)
   );
   assert_eq!(
      v2_backend_policy::nav_route_path(&NavRoute::GuildChannel(
         "111111111111111111".to_owned(),
         "222222222222222222".to_owned(),
      )),
      Some("/channels/111111111111111111/222222222222222222".to_owned())
   );
   assert_eq!(
      v2_backend_policy::nav_route_path(&NavRoute::GuildMessage(
         "111111111111111111".to_owned(),
         "222222222222222222".to_owned(),
         "333333333333333333".to_owned(),
      )),
      Some("/channels/111111111111111111/222222222222222222/333333333333333333".to_owned())
   );
   assert_eq!(
      v2_backend_policy::nav_route_path(&NavRoute::DmMessage(
         "123456789012345678".to_owned(),
         "234567890123456789".to_owned(),
      )),
      Some("/channels/@me/123456789012345678/234567890123456789".to_owned())
   );
   assert_eq!(
      v2_backend_policy::nav_route_path(&NavRoute::SettingsSection("account".to_owned())),
      None
   );
   assert!(backend.local_utc_offset_at(1_700_000_000).is_ok());
   assert_eq!(
      backend.send_local_overlay_notification("xs", &LocalOverlayRequest {
         transport:    LocalOverlayTransport::UdpLoopback,
         port:         80,
         payload_json: "{}".to_owned(),
      },),
      Err(HostError::InvalidArgument)
   );
   let raw_payload = r#"{"title":"hi"}"#;
   let wrapped = v2_overlay::wrap_ws_command_once(raw_payload);
   assert_eq!(v2_overlay::wrap_ws_command_once(&wrapped), wrapped);
   let wrapped_json: serde_json::Value = serde_json::from_str(&wrapped).unwrap();
   assert_eq!(wrapped_json["command"], "SendNotification");
   assert_eq!(wrapped_json["sender"], "Phencord");
   assert_eq!(wrapped_json["jsonData"], raw_payload);

   // Full revoke wipes all state cleanly.
   for id in [
      "uiSuite", "exp", "noF1", "noBadge", "panels", "rpc1", "music1",
   ] {
      backend.revoke_plugin_v2_resources(id);
   }
   assert_eq!(v2_policy_state::active_policy_hook_caps(), HookCaps::NONE);
   assert!(!v2_policy_state::is_experiments_enabled());
   assert!(!v2_policy_state::is_no_f1_active());
   assert!(!v2_policy_state::should_suppress_system_badge());
   assert!(v2_policy_state::all_panel_snapshots().is_empty());
   assert_eq!(v2_policy_state::rpc_snapshots_for_tests(), (None, None));
}

#[test]
fn gateway_events_mask_covers_all_allowlisted_events_uniquely() {
   let _g = TestGuard::acquire();
   let mut seen = 0u64;
   for &name in ALLOWED_GATEWAY_EVENTS {
      let bit = v2_policy_state::gateway_event_bit(name)
         .unwrap_or_else(|| panic!("missing gateway bit for {name}"));
      assert_eq!(bit.count_ones(), 1, "bit for {name} must be single-bit");
      assert_eq!(seen & bit, 0, "duplicate gateway bit for {name}");
      seen |= bit;
   }
   assert_eq!(v2_policy_state::gateway_event_bit("UNKNOWN_EVENT"), None);

   let mut set = BTreeSet::new();
   set.insert("GUILD_MEMBER_LIST_UPDATE".to_owned());
   set.insert("MESSAGE_REACTION_ADD".to_owned());
   let mask = v2_policy_state::compute_gateway_events_mask(&set);
   v2_policy_state::set_active_gateway_events_mask(mask);
   assert!(v2_policy_state::is_gateway_event_observed(
      "GUILD_MEMBER_LIST_UPDATE"
   ));
   assert!(v2_policy_state::is_gateway_event_observed(
      "MESSAGE_REACTION_ADD"
   ));
   assert!(!v2_policy_state::is_gateway_event_observed("TYPING_START"));
   assert!(crate::plugin_bus::is_observed_gateway_event(
      "MESSAGE_REACTION_ADD"
   ));
}

#[test]
fn get_setting_string_serializes_json_objects_and_arrays_for_custom_commands() {
   let _g = TestGuard::acquire();
   let mut cfg = PhencordConfig::default();
   cfg.set_plugin_setting(
      "customCommands",
      "tagsList",
      json!({ "gm": "good morning" }),
   );
   cfg.set_plugin_setting("customCommands", "aliases", json!(["a", "b"]));
   cfg.set_plugin_setting("customCommands", "prefix", json!("!"));
   cfg.set_plugin_setting("customCommands", "enabled", json!(true));
   cfg.set_plugin_setting("customCommands", "count", json!(3));

   let backend = LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(cfg))));
   assert_eq!(
      backend
         .get_setting_string("customCommands", "tagsList")
         .as_deref(),
      Some(r#"{"gm":"good morning"}"#)
   );
   assert_eq!(
      backend
         .get_setting_string("customCommands", "aliases")
         .as_deref(),
      Some(r#"["a","b"]"#)
   );
   assert_eq!(
      backend
         .get_setting_string("customCommands", "prefix")
         .as_deref(),
      Some("!")
   );
   assert_eq!(
      backend.get_setting_string("customCommands", "enabled"),
      None
   );
   assert_eq!(backend.get_setting_string("customCommands", "count"), None);
}

#[test]
fn v2_timers_enforce_bounds_fire_oneshot_and_repeating_and_cancel_on_revoke() {
   let _g = TestGuard::acquire();
   let fired: Arc<Mutex<Vec<(String, u64)>>> = Arc::new(Mutex::new(Vec::new()));
   let fired_cb = Arc::clone(&fired);
   v2_timers::set_dispatch_hook_for_tests(Some(Box::new(move |pid, tid, _now| {
      fired_cb.lock().unwrap().push((pid.to_owned(), tid));
   })));

   // Production API enforces 1000 ms..=MAX_TIMER_INTERVAL_MS without spawning a
   // thread.
   assert_eq!(
      v2_timers::set_timer("p1", 999, false),
      Err(HostError::InvalidArgument)
   );
   assert_eq!(
      v2_timers::set_timer(
         "p1",
         phencord_wasm_host::security_v2_ops::MAX_TIMER_INTERVAL_MS + 1,
         false
      ),
      Err(HostError::InvalidArgument)
   );
   assert_eq!(
      v2_timers::set_timer("p1", u64::MAX, false),
      Err(HostError::InvalidArgument)
   );
   assert!(!v2_timers::has_started_for_tests());

   let one_shot = v2_timers::set_timer_short_for_tests("p1", 25, false).unwrap();
   assert!(v2_timers::has_started_for_tests());
   let repeating = v2_timers::set_timer_short_for_tests("p1", 30, true).unwrap();
   let _t3 = v2_timers::set_timer_short_for_tests("p1", 500, true).unwrap();
   let _t4 = v2_timers::set_timer_short_for_tests("p1", 500, true).unwrap();
   assert_eq!(
      v2_timers::set_timer_short_for_tests("p1", 500, true),
      Err(HostError::LimitExceeded)
   );

   // Cross-plugin cancel must not remove p1's timer.
   v2_timers::cancel_timer("other", repeating).unwrap();
   assert_eq!(v2_timers::active_timer_count("p1"), 4);

   let deadline = std::time::Instant::now() + Duration::from_secs(2);
   loop {
      let (oneshot_hits, repeat_hits) = {
         let guard = fired.lock().unwrap();
         (
            guard.iter().filter(|(_, id)| *id == one_shot).count(),
            guard.iter().filter(|(_, id)| *id == repeating).count(),
         )
      };
      if oneshot_hits >= 1 && repeat_hits >= 2 {
         break;
      }
      if std::time::Instant::now() >= deadline {
         break;
      }
      std::thread::sleep(Duration::from_millis(10));
   }
   v2_timers::cancel_all_for_plugin("p1");
   assert_eq!(v2_timers::active_timer_count("p1"), 0);
   // Allow any callback already popped before cancellation to finish recording.
   std::thread::sleep(Duration::from_millis(25));

   let snapshot_after_cancel = fired.lock().unwrap().clone();
   let oneshot_hits = snapshot_after_cancel
      .iter()
      .filter(|(_, id)| *id == one_shot)
      .count();
   let repeat_hits = snapshot_after_cancel
      .iter()
      .filter(|(_, id)| *id == repeating)
      .count();
   assert_eq!(oneshot_hits, 1, "one-shot timer must fire exactly once");
   assert!(
      repeat_hits >= 2,
      "repeating timer should fire multiple times, got {repeat_hits}"
   );

   std::thread::sleep(Duration::from_millis(80));
   assert_eq!(
      fired.lock().unwrap().len(),
      snapshot_after_cancel.len(),
      "revoked timers must never fire again"
   );
}

#[test]
fn dual_dir_discovery_supports_user_override_fallback_and_forbidden_shadow_rejection() {
   let _g = TestGuard::acquire();
   let home = TempHome::new("dual-dir");
   let paths = home.paths();
   let builtin = paths.builtin_plugins_dir();
   let user = paths.plugins_dir.clone();

   fs::write(
      builtin.join("onlyBuiltin.wasm"),
      encode_manifest_wasm("onlyBuiltin", "Builtin Only", vec![]),
   )
   .unwrap();
   fs::write(
      builtin.join("sharedPlugin.wasm"),
      encode_manifest_wasm("sharedPlugin", "Builtin Shared", vec![]),
   )
   .unwrap();
   fs::write(
      builtin.join("fakeNitro.wasm"),
      encode_manifest_wasm("fakeNitro", "Forbidden Builtin", vec![]),
   )
   .unwrap();
   fs::write(
      user.join("onlyUser.wasm"),
      encode_manifest_wasm("onlyUser", "User Only", vec![]),
   )
   .unwrap();
   fs::write(
      user.join("sharedPlugin.wasm"),
      encode_manifest_wasm("sharedPlugin", "User Override Shared", vec![]),
   )
   .unwrap();
   fs::write(
      user.join("coreOther.wasm"),
      encode_manifest_wasm("_core/other", "Forbidden User", vec![]),
   )
   .unwrap();

   // Direct WasmPluginHost::scan_dirs check.
   let mut host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
   let report = host.scan_dirs(&[&builtin, &user]).unwrap();
   assert!(!host.has_engine());
   let map: std::collections::BTreeMap<_, _> = host
      .discovered_plugins()
      .into_iter()
      .map(|p| (p.manifest.id, (p.source, p.manifest.name)))
      .collect();
   assert_eq!(
      map.get("onlyBuiltin"),
      Some(&(PluginSource::Builtin, "Builtin Only".to_owned()))
   );
   assert_eq!(
      map.get("onlyUser"),
      Some(&(PluginSource::User, "User Only".to_owned()))
   );
   assert_eq!(
      map.get("sharedPlugin"),
      Some(&(
         PluginSource::UserOverride,
         "User Override Shared".to_owned()
      ))
   );
   assert_eq!(
      report
         .discovered
         .iter()
         .filter(|id| id.as_str() == "sharedPlugin")
         .count(),
      1
   );

   // Through wasm_bridge: forbidden IDs from BOTH dirs are rejected in UI
   // snapshot.
   assert!(is_shadow_forbidden("fakeNitro"));
   assert!(is_shadow_forbidden("_core/other"));
   assert!(!is_shadow_forbidden("_core/noTrack"));
   assert!(!is_shadow_forbidden("noTrack"));
   pre_scan_for_boot(&paths);
   let snap = ui_snapshot();
   let snap_map: std::collections::BTreeMap<_, _> = snap
      .plugins
      .iter()
      .map(|p| (p.manifest.id.as_str(), p.source))
      .collect();
   assert_eq!(snap_map.get("onlyBuiltin"), Some(&PluginSource::Builtin));
   assert_eq!(snap_map.get("onlyUser"), Some(&PluginSource::User));
   assert_eq!(
      snap_map.get("sharedPlugin"),
      Some(&PluginSource::UserOverride)
   );
   assert!(!snap_map.contains_key("fakeNitro"));
   assert!(!snap_map.contains_key("_core/other"));
   assert!(
      snap.rejected.len() >= 2,
      "forbidden plugins from both dirs must appear in rejected"
   );

   // Removing user override falls back cleanly to Builtin on rescan.
   fs::remove_file(user.join("sharedPlugin.wasm")).unwrap();
   reload_from_disk(&paths, &PhencordConfig::default());
   let snap2 = ui_snapshot();
   let shared = snap2
      .plugins
      .iter()
      .find(|p| p.manifest.id == "sharedPlugin")
      .expect("fallback builtin plugin");
   assert_eq!(shared.source, PluginSource::Builtin);
   assert_eq!(shared.manifest.name, "Builtin Shared");
}

#[test]
fn v2_timers_reject_intervals_above_cap_and_instant_overflow() {
   let _g = TestGuard::acquire();
   let max_ms = phencord_wasm_host::security_v2_ops::MAX_TIMER_INTERVAL_MS;
   assert_eq!(
      v2_timers::set_timer("p1", max_ms + 1, false),
      Err(HostError::InvalidArgument)
   );
   assert_eq!(
      v2_timers::set_timer("p1", u64::MAX, false),
      Err(HostError::InvalidArgument)
   );
   assert_eq!(v2_timers::active_timer_count("p1"), 0);
   assert_eq!(
      v2_timers::checked_deadline_for_tests(std::time::Instant::now(), Duration::MAX),
      Err(HostError::InvalidArgument)
   );
}

#[test]
fn setting_json_serialization_is_bounded_on_load_and_live_diff() {
   let _g = TestGuard::acquire();
   let big_val = "x".repeat(super::settings_diff::MAX_SETTING_JSON_BYTES + 128);

   let mut prev = PhencordConfig::default();
   prev.set_plugin_setting("customCommands", "tagsList", json!({ "a": "1" }));
   let mut next = PhencordConfig::default();
   next.set_plugin_setting(
      "customCommands",
      "tagsList",
      json!({ "gm": "good morning" }),
   );
   next.set_plugin_setting("customCommands", "aliases", json!(["x", "y"]));
   next.set_plugin_setting("customCommands", "hugeObj", json!({ "blob": big_val }));
   next.set_plugin_setting("customCommands", "hugeArr", json!([big_val]));

   let changes = super::settings_diff::diff_plugin_settings(&prev, &next, "customCommands", &[]);
   assert_eq!(changes, vec![
      (
         "aliases".to_owned(),
         phencord_sdk::types::SettingValue::String(r#"["x","y"]"#.to_owned()),
      ),
      (
         "tagsList".to_owned(),
         phencord_sdk::types::SettingValue::String(r#"{"gm":"good morning"}"#.to_owned()),
      ),
   ]);

   let backend = LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(next))));
   assert_eq!(
      backend
         .get_setting_string("customCommands", "tagsList")
         .as_deref(),
      Some(r#"{"gm":"good morning"}"#)
   );
   assert_eq!(
      backend.get_setting_string("customCommands", "hugeObj"),
      None
   );
   assert_eq!(
      backend.get_setting_string("customCommands", "hugeArr"),
      None
   );
}

#[test]
fn intern_quote_returns_none_when_pool_is_full() {
   let _g = TestGuard::acquire();
   let mut st = v2_policy_state::V2PolicyStore::default();
   for i in 0..32 {
      let q = format!("quote-{i}");
      assert_eq!(st.intern_quote(&q), Some(q.as_str()));
   }
   // Existing entries remain retrievable.
   assert_eq!(st.intern_quote("quote-0"), Some("quote-0"));
   // Pool full must return None rather than leaking quote-0.
   assert_eq!(st.intern_quote("quote-overflow"), None);
}

#[test]
fn policy_sync_atomics_marks_dirty_for_all_flags_and_flushes_outside_bridge_lock() {
   let _g = TestGuard::acquire();
   let backend = LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))));

   type PolicyApply = fn(&LoaderHostBackend);
   let cases: &[(&str, PolicyApply)] = &[
      ("url", |b| {
         b.set_url_intercept_enabled("p_url", true).unwrap()
      }),
      ("typing", |b| {
         b.set_typing_suppression("p_typ", true, &[]).unwrap()
      }),
      ("alert", |b| {
         b.set_message_alert_mute(
            "p_alrt",
            Some(&MessageAlertPolicy {
               enabled:           true,
               channel_to_affect: String::new(),
               allow_mentions:    true,
               allow_everyone:    false,
            }),
         )
         .unwrap();
      }),
      ("presence", |b| {
         b.set_presence_filter("p_pres", Some(&PresenceFilterPolicy::default()))
            .unwrap();
      }),
      ("auto_dnd", |b| {
         b.set_auto_dnd_policy(
            "p_dnd",
            Some(&AutoDndPolicy {
               enabled:           true,
               exclude_invisible: false,
               target_status:     UserStatus::Dnd,
            }),
         )
         .unwrap();
      }),
      ("custom_idle", |b| {
         b.set_custom_idle_policy(
            "p_idle",
            Some(&CustomIdlePolicy {
               disable_auto_idle: false,
               timeout_ms:        120_000,
            }),
         )
         .unwrap();
      }),
      ("exp", |b| b.set_experiments_enabled("p_exp", true).unwrap()),
      ("badge", |b| {
         b.set_system_badge_suppressed("p_badge", true).unwrap()
      }),
      ("ui_mosaic", |b| {
         b.set_client_ui_policy("p_ui", &ClientUiPolicyPatch::NoMosaic(true))
            .unwrap();
      }),
      ("ui_buttons", |b| {
         b.set_client_ui_policy(
            "p_ui",
            &ClientUiPolicyPatch::ShowAllMessageButtons(Some(ShowAllButtonsConfig {
               no_delete_safety: false,
               hide_reactions:   false,
            })),
         )
         .unwrap();
      }),
      ("ui_jump_same_cap", |b| {
         b.set_client_ui_policy("p_ui", &ClientUiPolicyPatch::NoUnblockToJump(true))
            .unwrap();
      }),
   ];

   for (label, apply) in cases {
      v2_backend_policy::reset_for_tests();
      apply(&backend);
      assert!(
         v2_backend_policy::dirty_flags_for_tests().0,
         "expected POLICY_BUS_SYNC_DIRTY after enabling {label}"
      );
      if *label == "alert" {
         assert!(
            v2_backend_policy::dirty_flags_for_tests().1,
            "expected POLICY_NOTIF_SYNC_DIRTY after enabling alert"
         );
      }
   }

   // Holding BRIDGE while flushing must not deadlock and must drain all dirty
   // flags.
   backend.set_input_policy("p_inp", Some(true), None).unwrap();
   assert_eq!(
      v2_backend_policy::dirty_flags_for_tests(),
      (true, false, true)
   );
   {
      let _bridge_guard = super::bridge_lock()
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      v2_backend_policy::flush_deferred_policy_side_effects();
   }
   assert_eq!(
      v2_backend_policy::dirty_flags_for_tests(),
      (false, false, false)
   );

   // Revoking clears every policy atomic and marks all dirty flags again.
   for id in [
      "p_url", "p_typ", "p_alrt", "p_pres", "p_dnd", "p_idle", "p_exp", "p_badge", "p_ui", "p_inp",
   ] {
      backend.revoke_plugin_v2_resources(id);
   }
   assert_eq!(
      v2_backend_policy::dirty_flags_for_tests(),
      (true, true, true)
   );
   assert_eq!(v2_policy_state::active_policy_hook_caps(), HookCaps::NONE);
   assert!(!v2_policy_state::is_experiments_enabled());
   assert!(!v2_policy_state::is_no_mosaic_active());
   assert!(!v2_policy_state::is_always_expand_roles_active());
   assert!(!v2_policy_state::is_no_unblock_to_jump_active());
   assert!(!v2_policy_state::should_suppress_system_badge());
   v2_backend_policy::flush_deferred_policy_side_effects();
   assert_eq!(
      v2_backend_policy::dirty_flags_for_tests(),
      (false, false, false)
   );
}

#[test]
fn revoking_wasm_system_badge_preserves_sibling_wasm_plugin_and_clears_when_last_removed() {
   let _g = TestGuard::acquire();
   crate::system_badge::reset_sync_active_for_tests();

   let cfg = PhencordConfig::default();
   let backend = LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(cfg))));
   backend
      .set_system_badge_suppressed("wasmBadgeA", true)
      .unwrap();
   backend
      .set_system_badge_suppressed("wasmBadgeB", true)
      .unwrap();
   v2_backend_policy::flush_deferred_policy_side_effects();
   assert!(v2_policy_state::should_suppress_system_badge());

   backend.revoke_plugin_v2_resources("wasmBadgeA");
   v2_backend_policy::flush_deferred_policy_side_effects();
   assert!(
      v2_policy_state::should_suppress_system_badge(),
      "revoking one WASM badge plugin must preserve sibling suppression"
   );

   backend.revoke_plugin_v2_resources("wasmBadgeB");
   v2_backend_policy::flush_deferred_policy_side_effects();
   assert!(
      !v2_policy_state::should_suppress_system_badge(),
      "revoking the last WASM badge plugin must clear suppression"
   );
}

#[test]
fn telemetry_policy_aggregates_with_or_flushes_outside_bridge_and_revokes() {
   let _g = TestGuard::acquire();
   crate::plugin_bus::telemetry::reset_crash_block_asked_for_tests();
   use phencord_sdk::types_v2_system::TelemetryPolicy;
   let backend = LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))));

   backend
      .set_telemetry_policy(
         "noTrack",
         Some(&TelemetryPolicy {
            block_uploads:       true,
            block_crash_reports: true,
         }),
      )
      .unwrap();
   backend
      .set_telemetry_policy(
         "otherPrivacy",
         Some(&TelemetryPolicy {
            block_uploads:       false,
            block_crash_reports: true,
         }),
      )
      .unwrap();
   assert!(v2_backend_policy::telemetry_dirty_for_tests());

   // Flushing while holding BRIDGE must never deadlock.
   {
      let _bridge_guard = super::bridge_lock()
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      v2_backend_policy::flush_deferred_policy_side_effects();
   }
   assert!(!v2_backend_policy::telemetry_dirty_for_tests());
   assert!(crate::plugin_bus::telemetry::is_blocking());
   assert_eq!(v2_policy_state::telemetry_policy(), (true, true, true));
   // Crash-report env vars are boot-only and must never be mutated from
   // `flush_deferred_policy_side_effects()`.
   assert_eq!(
      crate::plugin_bus::telemetry::crash_reports_block_asked(),
      None
   );

   // Revoking `noTrack` clears upload blocking (only `otherPrivacy` had
   // uploads=false), while crash report blocking remains true until
   // `otherPrivacy` is also revoked.
   backend.revoke_plugin_v2_resources("noTrack");
   assert!(v2_backend_policy::telemetry_dirty_for_tests());
   v2_backend_policy::flush_deferred_policy_side_effects();
   assert!(!crate::plugin_bus::telemetry::is_blocking());
   assert_eq!(v2_policy_state::telemetry_policy(), (true, false, true));

   backend.revoke_plugin_v2_resources("otherPrivacy");
   v2_backend_policy::flush_deferred_policy_side_effects();
   assert!(!crate::plugin_bus::telemetry::is_blocking());
   assert_eq!(v2_policy_state::telemetry_policy(), (false, false, false));
}
