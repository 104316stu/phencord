//! Tests for bootstrap scan publication, FakeNitro install/bus-cap gating,
//! availability caching, and visible plugin search.

use std::sync::atomic::{
   AtomicBool,
   Ordering,
};

use super::{
   api::HookCaps,
   availability::{
      ScanAvailability,
      TargetPlatform,
      cache_build_count,
      set_platform_for_tests,
      set_runtime_scan_for_tests,
   },
   lifecycle::{
      boot_active_count,
      boot_bus_caps,
   },
   tests_availability::sample_scan_report_full,
   tests_lifecycle::{
      TestEnvGuard,
      base_config_matching_boot_fakenitro,
   },
   *,
};

#[test]
fn the_settings_say_what_two_plugins_can_do_here() {
   const VOLUME: &str = "notificationVolume";
   const DND: &str = "autoDndWhilePlaying.discordDesktop";
   let _env = TestEnvGuard::acquire();
   let full = ScanAvailability::from_report(&sample_scan_report_full());

   set_platform_for_tests(Some(TargetPlatform::MACOS_X64));
   set_runtime_scan_for_tests(Some(ScanAvailability {
      sound_cmd_send: false,
      actions_set_status: false,
      ..full
   }));
   for (id, words) in [
      (VOLUME, "only the notifications of macOS are"),
      (DND, "keeps showing the old one"),
   ] {
      assert_eq!(plugin_support(id), PluginSupport::Native);
      let (_, body) = plugin_modal_notice(id).unwrap();
      assert!(body.contains(words), "{id}: {body}");
   }

   set_platform_for_tests(Some(TargetPlatform::MACOS_ARM64));
   set_runtime_scan_for_tests(Some(full));
   assert_eq!(plugin_modal_notice(VOLUME), None);
   assert_eq!(plugin_modal_notice(DND), None);

   set_platform_for_tests(Some(TargetPlatform::LINUX_X64));
   set_runtime_scan_for_tests(Some(ScanAvailability {
      sound_cmd_send: false,
      presence_update: false,
      ..full
   }));
   assert_ne!(plugin_support(VOLUME), PluginSupport::Native);
   assert_ne!(plugin_support(DND), PluginSupport::Native);
}

#[test]
fn bootstrap_run_plugin_boot_publishes_scan_gates_fakenitro_and_records_health() {
   use phencord_common::health::{
      self,
      HookState,
   };

   let _env = TestEnvGuard::acquire();
   set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));

   let mut cfg = base_config_matching_boot_fakenitro();
   cfg.fake_nitro.enabled = true;
   let fn_bus = HookCaps::OUTGOING_MESSAGE
      .union(HookCaps::EDIT_MESSAGE)
      .union(HookCaps::INCOMING_MESSAGE);

   // 1. Full scan: scan published BEFORE install; FakeNitro installs BEFORE
   //    init_at_boot.
   let full_report = sample_scan_report_full();
   let mut install_calls = 0usize;
   let boot = crate::bootstrap::run_plugin_boot(&full_report, &cfg, |_| {
      install_calls += 1;
      // Must run before init_at_boot activates plugins.
      assert_eq!(active_count(), 0);
      Ok("10 nitro hooks".to_owned())
   });
   assert_eq!(install_calls, 1);
   assert!(boot.fakenitro_installed);
   assert!(boot.bus_caps.contains(fn_bus));
   assert_eq!(boot.active_count, active_count() + 1);
   assert!(boot.partial_plugins.is_empty());
   assert_eq!(plugin_support(FAKENITRO_SPEC.id), PluginSupport::Native);
   assert_eq!(
      health::snapshot()
         .subsystems
         .get("fakenitro")
         .map(|s| s.state),
      Some(HookState::Active)
   );

   // 2. Missing settings hook in report does not reintroduce `_core/settings`.
   set_runtime_scan_for_tests(None);
   let mut no_settings = full_report.clone();
   no_settings.settings = Err("missing settings hooks".to_owned());
   let _ =
      crate::bootstrap::run_plugin_boot(&no_settings, &cfg, |_| Ok("10 nitro hooks".to_owned()));
   assert!(find_spec("_core/settings").is_none());

   // 3. Partial FakeNitro (missing outgoing + custom themes): still installs,
   //    reports partial at boot.
   let mut partial_fn = full_report.clone();
   partial_fn.fake_nitro.as_mut().unwrap().parse_json_value_rva = None;
   partial_fn
      .fake_nitro
      .as_mut()
      .unwrap()
      .custom_themes_nitro_rva = None;
   let boot_partial =
      crate::bootstrap::run_plugin_boot(&partial_fn, &cfg, |_| Ok("9 nitro hooks".to_owned()));
   assert!(boot_partial.fakenitro_installed);
   assert!(boot_partial.partial_plugins.contains(&FAKENITRO_SPEC.id));
   let (_, body) =
      plugin_partial_notice(FAKENITRO_SPEC.id).expect("partial FakeNitro must expose a modal note");
   assert!(body.contains("custom themes") && body.contains("outgoing message hook"));

   // 4. Ok(empty FakeNitroSigs) with all 8 core Nitro hooks missing: install
   //    skipped, health = Failed.
   let mut empty_fn = full_report.clone();
   *empty_fn.fake_nitro.as_mut().unwrap() = phencord_sigscan::FakeNitroSigs::default();
   let mut empty_calls = 0usize;
   let boot_empty = crate::bootstrap::run_plugin_boot(&empty_fn, &cfg, |_| {
      empty_calls += 1;
      Ok("unreachable".to_owned())
   });
   assert_eq!(empty_calls, 0);
   assert!(!boot_empty.fakenitro_installed);
   assert!(!boot_empty.bus_caps.contains(HookCaps::OUTGOING_MESSAGE));
   assert_eq!(boot_empty.active_count, active_count());
   let empty_health = health::snapshot().subsystems.remove("fakenitro").unwrap();
   assert_eq!(empty_health.state, HookState::Failed);
   assert!(empty_health.detail.contains("Nitro capability hooks"));

   // 5. Scanner Err for fake_nitro: install skipped, health = Failed with
   //    scanner error text, no OUT/EDIT/IN bus caps requested, FakeNitro not
   //    counted active.
   let mut err_fn = full_report.clone();
   err_fn.fake_nitro = Err("has_premium_feature anchor not found".to_owned());
   let mut err_calls = 0usize;
   let boot_err = crate::bootstrap::run_plugin_boot(&err_fn, &cfg, |_| {
      err_calls += 1;
      Ok("unreachable".to_owned())
   });
   assert_eq!(err_calls, 0);
   assert!(!boot_err.fakenitro_installed);
   assert!(!boot_err.bus_caps.contains(HookCaps::OUTGOING_MESSAGE));
   assert_eq!(boot_err.active_count, active_count());
   let snap = health::snapshot();
   let fn_health = snap.subsystems.get("fakenitro").expect("fakenitro health");
   assert_eq!(fn_health.state, HookState::Failed);
   assert!(
      fn_health
         .detail
         .contains("has_premium_feature anchor not found")
   );

   // 6. Installer closure Err(e): FakeNitro not installed, no bus caps, health
   //    = Failed with detail.
   let mut fail_calls = 0usize;
   let boot_fail = crate::bootstrap::run_plugin_boot(&full_report, &cfg, |_| {
      fail_calls += 1;
      Err("attach failed".to_owned())
   });
   assert_eq!(fail_calls, 1);
   assert!(!boot_fail.fakenitro_installed);
   assert!(!boot_fail.bus_caps.contains(HookCaps::OUTGOING_MESSAGE));
   assert!(!boot_fail.bus_caps.contains(HookCaps::EDIT_MESSAGE));
   assert!(!boot_fail.bus_caps.contains(HookCaps::INCOMING_MESSAGE));
   assert_eq!(boot_fail.active_count, active_count());
   let fail_health = health::snapshot().subsystems.remove("fakenitro").unwrap();
   assert_eq!(fail_health.state, HookState::Failed);
   assert!(fail_health.detail.contains("attach failed"));

   // 7. Disabled FakeNitro: skipped with HookState::Skipped and 0 bus caps.
   cfg.fake_nitro.enabled = false;
   let boot_off = crate::bootstrap::run_plugin_boot(&full_report, &cfg, |_| {
      panic!("disabled FakeNitro must not call installer")
   });
   assert!(!boot_off.fakenitro_installed);
   assert_eq!(
      health::snapshot()
         .subsystems
         .get("fakenitro")
         .map(|s| s.state),
      Some(HookState::Skipped)
   );
}

#[test]
fn boot_bus_caps_active_count_and_restart_banner_follow_fakenitro_availability() {
   let _env = TestEnvGuard::acquire();
   let mut cfg = base_config_matching_boot_fakenitro();
   cfg.fake_nitro.enabled = true;

   let fn_bus = HookCaps::OUTGOING_MESSAGE
      .union(HookCaps::EDIT_MESSAGE)
      .union(HookCaps::INCOMING_MESSAGE);

   // Uninstalled/unavailable FakeNitro requests zero message bus caps and adds
   // 0 to active count.
   assert_eq!(
      boot_bus_caps(HookCaps::TYPING, &cfg, false),
      HookCaps::TYPING
   );
   assert_eq!(boot_active_count(5, false), 5);

   // Installed FakeNitro adds the shared message bus caps and counts +1 active.
   assert_eq!(
      boot_bus_caps(HookCaps::TYPING, &cfg, true),
      HookCaps::TYPING.union(fn_bus)
   );
   assert_eq!(boot_active_count(5, true), 6);

   // Disabled FakeNitro requests zero bus caps even if passed installed=true.
   cfg.fake_nitro.enabled = false;
   assert_eq!(boot_bus_caps(HookCaps::NONE, &cfg, true), HookCaps::NONE);

   // Unavailable FakeNitro suppresses the restart banner when toggled.
   let mut scan = ScanAvailability::all_present();
   scan.clear_all_nitro_hooks();
   set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
   set_runtime_scan_for_tests(Some(scan));
   cfg.fake_nitro.enabled = !fakenitro::was_hooked_at_boot();
   let summary = init_at_boot(&cfg);
   assert!(!summary.fakenitro_installed);
   assert!(!summary.bus_caps.contains(HookCaps::OUTGOING_MESSAGE));
   assert_eq!(summary.active_count, active_count());
   assert!(!needs_restart(&cfg));

   // Partial FakeNitro (edit hook missing, nitro hooks present) keeps restart
   // banner active.
   scan.nitro_premium_feature = true;
   scan.edit_message = false;
   set_runtime_scan_for_tests(Some(scan));
   assert!(needs_restart(&cfg));
}

#[test]
fn unavailable_fakenitro_and_removed_core_entries_match_expectations() {
   let _env = TestEnvGuard::acquire();
   let mut scan = ScanAvailability::all_present();
   scan.edit_message = false;
   set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
   set_runtime_scan_for_tests(Some(scan));

   let cfg = base_config_matching_boot_fakenitro();
   init_at_boot(&cfg);
   assert_eq!(active_count(), 0);
   assert!(find_spec("_core/settings").is_none());
   assert!(find_spec("_core/noTrack").is_none());
   assert!(find_spec("startupTimings").is_none());
   assert!(plugin_partial_notice(FAKENITRO_SPEC.id).is_some());
}

#[test]
fn availability_cache_reuses_snapshot_until_scan_updates() {
   let _env = TestEnvGuard::acquire();
   let report = sample_scan_report_full();
   set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
   set_runtime_scan(&report);

   let builds_after_scan = cache_build_count();
   for spec in all_specs_including_fakenitro() {
      let _ = plugin_support(spec.id);
      let _ = plugin_partial_notice(spec.id);
   }
   assert_eq!(
      cache_build_count(),
      builds_after_scan,
      "repeated card/modal lookups must hit the cached snapshot without rebuilding"
   );

   let mut updated = report;
   updated.fake_nitro.as_mut().unwrap().edit_message_poll_rva = None;
   set_runtime_scan(&updated);
   assert_eq!(cache_build_count(), builds_after_scan + 1);
   let (nt1_t, nt1_b) = plugin_modal_notice(FAKENITRO_SPEC.id).unwrap();
   let (nt2_t, nt2_b) = plugin_modal_notice(FAKENITRO_SPEC.id).unwrap();
   assert_eq!(nt1_t.as_ptr(), nt2_t.as_ptr());
   assert_eq!(nt1_b.as_ptr(), nt2_b.as_ptr());
}

#[test]
fn plugin_search_matches_visible_text_only() {
   use crate::gpui::plugin_matches_search;

   let _env = TestEnvGuard::acquire();
   let mut scan = ScanAvailability::all_present();
   scan.voice_join_guard = false;
   set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
   set_runtime_scan_for_tests(Some(scan));

   let vc = super::tests_probes::availability_probe("vcDoubleClick");
   let vc_sup =
      super::availability::support_entry(&vc, TargetPlatform::WINDOWS_X64, Some(&scan)).support;

   assert!(plugin_matches_search(&vc, &vc_sup, "not available"));
   assert!(!plugin_matches_search(&vc, &vc_sup, "guard hook"));

   let one_ping = super::tests_probes::availability_probe("onePingPerDM");
   let one_ping_sup =
      super::availability::support_entry(&one_ping, TargetPlatform::WINDOWS_ARM64, Some(&scan))
         .support;
   assert!(plugin_matches_search(
      &one_ping,
      &one_ping_sup,
      "windows arm64"
   ));

   set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
   scan.edit_message = false;
   set_runtime_scan_for_tests(Some(scan));
   let (fn_t, fn_b) =
      plugin_modal_notice(FAKENITRO_SPEC.id).expect("FakeNitro partial modal notice");
   assert_eq!(&*fn_t, "Limited on this Discord build");
   assert!(fn_b.contains("edit message hook"));
}

#[test]
fn expand_dependencies_skips_non_native_dependencies_and_registry_has_none() {
   let _env = TestEnvGuard::acquire();

   let mut scan = ScanAvailability::all_present();
   scan.voice_join_guard = false;
   set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
   set_runtime_scan_for_tests(Some(scan));

   let seeds: std::collections::HashSet<&'static str> =
      ["gameActivityToggle"].into_iter().collect();
   let expanded = super::registry::expand_dependencies_with(seeds, |id| {
      match id {
         "gameActivityToggle" => {
            &[
               "unknownPlugin",
               "vcDoubleClick", // UnavailableOnPlatform (missing voice_join_guard)
            ]
         },
         _ => &[],
      }
   });
   assert!(expanded.contains("gameActivityToggle"));
   for blocked in ["unknownPlugin", "vcDoubleClick"] {
      assert!(
         !expanded.contains(blocked),
         "expand_dependencies must never activate non-Native dependency '{blocked}'"
      );
   }

   // 2. Table check over every platform x scan state (None, full, empty): no
   //    Native plugin in the registry may depend on a non-Native plugin.
   let platforms = [
      TargetPlatform::WINDOWS_X64,
      TargetPlatform::WINDOWS_ARM64,
      TargetPlatform::MACOS_ARM64,
      TargetPlatform::MACOS_X64,
      TargetPlatform::LINUX_X64,
      TargetPlatform::LINUX_ARM64,
   ];
   let scans = [
      ("none", None),
      ("full", Some(ScanAvailability::all_present())),
      ("empty", Some(ScanAvailability::default())),
   ];
   for plat in platforms {
      set_platform_for_tests(Some(plat));
      for (scan_name, scan_opt) in scans {
         set_runtime_scan_for_tests(scan_opt);
         for spec in all_native_specs() {
            if !plugin_support(spec.id).is_working() {
               continue;
            }
            for &dep in spec.dependencies {
               assert!(
                  plugin_support(dep).is_working(),
                  "Native plugin '{}' depends on non-Native '{}' on {:?} (scan={scan_name})",
                  spec.id,
                  dep,
                  plat
               );
            }
         }
      }
   }
}

#[test]
fn wasm_availability_ids_resolve_through_cached_support() {
   let _env = TestEnvGuard::acquire();
   set_platform_for_tests(Some(TargetPlatform::MACOS_ARM64));
   let mut scan = ScanAvailability::all_present();
   scan.actions_mark_guilds = false;
   scan.menus_role_settings = false;
   set_runtime_scan_for_tests(Some(scan));

   assert!(plugin_support("readAllNotificationsButton").is_unavailable_on_platform());
   assert!(plugin_modal_notice("readAllNotificationsButton").is_some());
   for id in ["betterRoleContext", "permissionsViewer"] {
      assert_eq!(plugin_support(id), PluginSupport::Native, "{id}");
      assert!(
         plugin_partial_notice(id)
            .is_some_and(|(_, body)| body.contains("Guild Settings role menu")),
         "{id}"
      );
   }
}

/// Takes a hook out of a complete scan.
type Lose = fn(&mut ScanAvailability);

/// The rules count for a plugin of the bundle only when it is on the list of
/// the ones that have rules.
#[test]
fn plugins_of_the_bundle_say_that_their_hook_is_missing() {
   let _env = TestEnvGuard::acquire();
   set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
   let without: [(&str, Lose); 11] = [
      ("betterGifPicker", |s| s.gif_picker_new = false),
      ("colorSighted", |s| s.avatar_dot = false),
      ("customIdle", |s| s.idle_task_poll = false),
      ("dontRoundMyTimestamps", |s| s.relative_time = false),
      ("fixImagesQuality", |s| {
         s.incoming_message = false;
         s.lossy_preview = false;
      }),
      ("moreQuickReactions", |s| s.quick_reactions_take = false),
      ("noMosaic", |s| s.mosaic_layout = false),
      ("pictureInPicture", |s| s.media_pip = false),
      ("streamClips", |s| s.stream_clips = false),
      ("stickerPaste", |s| {
         s.sticker_picked = false;
         s.sticker_picker_send = false;
      }),
      ("superReactionTweaks", |s| {
         s.burst_playing_count = false;
         s.super_react_default = false;
      }),
   ];
   for (id, lose) in without {
      let mut scan = ScanAvailability::all_present();
      set_runtime_scan_for_tests(Some(scan));
      assert_eq!(plugin_support(id), PluginSupport::Native, "{id}");
      assert!(plugin_modal_notice(id).is_none(), "{id}");
      lose(&mut scan);
      set_runtime_scan_for_tests(Some(scan));
      assert!(plugin_support(id).is_unavailable_on_platform(), "{id}");
      assert!(plugin_modal_notice(id).is_some(), "{id}");
   }
}

#[test]
fn picture_plugins_tell_what_they_cannot_do_without_the_preview_hooks() {
   let _env = TestEnvGuard::acquire();
   set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
   let told = |id: &str, lose: Lose| {
      let mut scan = ScanAvailability::all_present();
      lose(&mut scan);
      set_runtime_scan_for_tests(Some(scan));
      assert_eq!(plugin_support(id), PluginSupport::Native, "{id}");
      plugin_partial_notice(id).map_or_else(String::new, |(_, body)| body.to_string())
   };
   assert!(told("noMosaic", |s| s.mosaic_targets = false).contains("cropped"));
   assert!(told("fixImagesQuality", |s| s.lossy_preview = false).contains("still load compressed"));
   assert!(told("fixImagesQuality", |s| s.incoming_message = false).contains("only previews"));
}

#[test]
fn hidden_channels_need_the_list_hooks_and_tell_what_else_is_missing() {
   let _env = TestEnvGuard::acquire();
   const ID: &str = "showHiddenChannels";
   const EMPTY_ONES: &str = "also shows the empty ones";
   const LATE: &str = "up to a minute";
   const PAGE: &str = "closes by itself";
   let told = |scan: ScanAvailability| {
      set_runtime_scan_for_tests(Some(scan));
      assert_eq!(plugin_support(ID), PluginSupport::Native);
      let notice = plugin_partial_notice(ID).map_or_else(String::new, |(_, body)| body.to_string());
      [EMPTY_ONES, LATE, PAGE].map(|part| notice.contains(part))
   };
   let all = ScanAvailability::all_present();
   for (platform, reads_store) in [
      (TargetPlatform::MACOS_ARM64, true),
      (TargetPlatform::WINDOWS_X64, true),
      (TargetPlatform::WINDOWS_ARM64, false),
      (TargetPlatform::LINUX_X64, false),
   ] {
      set_platform_for_tests(Some(platform));
      assert_eq!(
         told(all),
         [!reads_store, !reads_store, false],
         "{platform:?}"
      );
      let scan = ScanAvailability {
         channel_list: false,
         ..all
      };
      set_runtime_scan_for_tests(Some(scan));
      assert!(plugin_support(ID).is_unavailable_on_platform());
   }

   set_platform_for_tests(Some(TargetPlatform::MACOS_ARM64));
   let no_refresh = ScanAvailability {
      channel_list_refresh: false,
      ..all
   };
   assert_eq!(told(no_refresh), [false, true, false]);
   let no_page = ScanAvailability {
      channel_page: false,
      ..all
   };
   assert_eq!(told(no_page), [false, false, true]);
}

#[test]
fn support_follows_the_scan_while_others_ask_for_it() {
   let _env = TestEnvGuard::acquire();
   const ID: &str = "showHiddenChannels";
   set_platform_for_tests(Some(TargetPlatform::MACOS_ARM64));
   let done = AtomicBool::new(false);
   let wrong = std::thread::scope(|scope| {
      for _ in 0..4 {
         scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
               let _ = plugin_support(ID);
            }
         });
      }
      let wrong = (0..500).find(|round| {
         let channel_list = round % 2 == 0;
         set_runtime_scan_for_tests(Some(ScanAvailability {
            channel_list,
            ..ScanAvailability::all_present()
         }));
         plugin_support(ID).is_working() != channel_list
      });
      done.store(true, Ordering::Relaxed);
      wrong
   });
   assert_eq!(wrong, None);
}

#[test]
fn channel_list_collapse_runtime_availability_tracks_platform_and_scan() {
   const ID: &str = "channelListCollapse";
   let _env = TestEnvGuard::acquire();
   let full = ScanAvailability::all_present();

   // Full scan on Windows x64 and Apple Silicon macOS -> Native with no notice.
   for platform in [TargetPlatform::WINDOWS_X64, TargetPlatform::MACOS_ARM64] {
      set_platform_for_tests(Some(platform));
      set_runtime_scan_for_tests(Some(full));
      assert_eq!(plugin_support(ID), PluginSupport::Native, "{platform:?}");
      assert_eq!(plugin_partial_notice(ID), None, "{platform:?}");
      assert_eq!(plugin_modal_notice(ID), None, "{platform:?}");

      // Missing `sidebar_collapse` -> Native with single partial notice.
      set_runtime_scan_for_tests(Some(ScanAvailability {
         sidebar_collapse: false,
         ..full
      }));
      assert_eq!(plugin_support(ID), PluginSupport::Native, "{platform:?}");
      let (_, body) =
         plugin_partial_notice(ID).expect("missing sidebar_collapse must show partial notice");
      assert_eq!(
         body
            .matches("only the channel list itself is hidden")
            .count(),
         1,
         "{platform:?}: {body}"
      );

      // Missing `ui_tap_display` -> UnavailableOnPlatform (Scan).
      set_runtime_scan_for_tests(Some(ScanAvailability {
         ui_tap_display: false,
         ..full
      }));
      assert!(
         plugin_support(ID).is_unavailable_on_platform(),
         "{platform:?}: missing ui_tap_display must mark unavailable"
      );

      // Missing `ui_tap_div` -> UnavailableOnPlatform (Scan).
      set_runtime_scan_for_tests(Some(ScanAvailability {
         ui_tap_div: false,
         ..full
      }));
      assert!(
         plugin_support(ID).is_unavailable_on_platform(),
         "{platform:?}: missing ui_tap_div must mark unavailable"
      );
   }

   // Intel Mac lacks `ui_tap_div` today; Windows arm64 lacks `gpui` today.
   for platform in [TargetPlatform::MACOS_X64, TargetPlatform::WINDOWS_ARM64] {
      set_platform_for_tests(Some(platform));
      set_runtime_scan_for_tests(Some(ScanAvailability {
         ui_tap_div: false,
         ..full
      }));
      assert!(
         plugin_support(ID).is_unavailable_on_platform(),
         "{platform:?}"
      );
   }

   // Linux has no desktop OS hooks -> UnavailableOnPlatform (Os).
   set_platform_for_tests(Some(TargetPlatform::LINUX_X64));
   set_runtime_scan_for_tests(Some(full));
   assert!(plugin_support(ID).is_unavailable_on_platform());
}
