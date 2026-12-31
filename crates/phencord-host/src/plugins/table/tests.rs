//! Unit tests and CI entrypoint for the 151-plugin availability table.

#![forbid(unsafe_code)]

use std::{
   env,
   fs,
   path::PathBuf,
};

use phencord_sdk::types_v2::GrantV2;
use phencord_sigscan::{
   ActionSigs,
   PluginHookSigs,
   ScanReport,
};

use super::{
   AvailabilityTable,
   ExtraScan,
   PluginStatus,
   PromisedMark,
   TARGETS,
   build_table,
   evaluate_plugin,
   load_catalog_from,
   load_reports_from_dir,
   render_json,
   render_markdown,
   repo_root,
};
use crate::plugins::{
   availability::{
      ScanAvailability,
      TargetPlatform,
   },
   tests_availability::sample_scan_report_full,
};

/// Populates all Wave 3/4 fields on `sample_scan_report_full()` so synthetic
/// full-report tests exercise every built-in plugin.
fn full_report_with_wave3() -> ScanReport {
   let mut rep = sample_scan_report_full();
   if let Ok(ph) = &mut rep.plugin_hooks {
      let w3 = &mut ph.wave3;
      w3.link_open_checked_rva = Some(0x801);
      w3.suspicious_download_rva = Some(0x802);
      w3.animate_gifs_rva = Some(0x803);
      w3.animate_emojis_rva = Some(0x804);
      w3.animate_stickers_rva = Some(0x805);
      w3.forum_default_sort_rva = Some(0x806);
      w3.forum_default_layout_rva = Some(0x807);
      w3.forum_default_tag_setting_rva = Some(0x808);
      w3.guild_muted_badge_rva = Some(0x809);
      w3.guild_activity_badge_rva = Some(0x80A);
      w3.emoji_sort_truncate_rva = Some(0x80B);
      w3.emoji_drop_slice_rva = Some(0x80C);
      w3.emoji_frecency_lookup_rva = Some(0x80D);
      w3.state_frecency_off = Some(0x7BB0);
      w3.state_favorite_emojis_off = Some(0x7C18);
      w3.voice_msg_recording_gate_rva = Some(0x80E);
      w3.voice_msg_recording_exp_rva = Some(0x80F);
      w3.spoiler_inline_revealed_rva = Some(0x810);
      w3.spoiler_app_revealed_rva = Some(0x811);
      w3.spoiler_state_revealed_rva = Some(0x812);
      w3.avatar_zoom_slider_rva = Some(0x813);
      w3.avatar_zoom_set_rva = Some(0x814);
      w3.profile_theme_render_rva = Some(0x815);
      w3.syntax_highlight_dispatch_rva = Some(0x816);
      w3.max_zoom_formula_rva = Some(0x817);
      w3.zoom_wheel_step_rva = Some(0x818);
      w3.zoom_out_step_rva = Some(0x819);
      w3.friend_requests_sort_rva = Some(0x81A);
      w3.folder_toggle_rva = Some(0x81B);
      w3.folder_collapse_all_rva = Some(0x81C);
      w3.mod_view_perm_gate_rva = Some(0x81D);
      w3.open_user_profile_rva = Some(0x81E);
      w3.open_user_profile_drop_rva = Some(0x81F);
      w3.window_dispatch_action_rva = Some(0x820);
      w3.nav_upload_file_typeid_rva = Some(0x821);
      w3.nav_upload_file_handler_rva = Some(0x822);
      w3.chat_pane_view_typeid_rva = Some(0x827);
      w3.chat_pane_ops_typeid_rva = Some(0x823);
      w3.chat_pane_ops_get_rva = Some(0x824);
      w3.chat_pane_reply_rva = Some(0x825);
      w3.chat_pane_edit_rva = Some(0x826);
   }
   rep
}

#[test]
fn catalog_matches_all_151_plugins_and_docs_promises() {
   let catalog = load_catalog_from(&repo_root()).expect("catalog must load");
   assert_eq!(catalog.len(), 151);
   let count_for = |tid: &str| {
      catalog
         .iter()
         .filter(|p| {
            p.promised
               .for_target(tid)
               .is_some_and(PromisedMark::is_promised)
         })
         .count()
   };
   assert_eq!(count_for("win-x64"), 151);
   assert_eq!(count_for("osx-arm64"), 141);
   assert_eq!(count_for("osx-x64"), 66);
   assert_eq!(count_for("linux-x64"), 50);
}

#[test]
fn full_reports_satisfy_win_x64_and_osx_arm64_promises_and_catch_regressions() {
   let catalog = load_catalog_from(&repo_root()).expect("catalog must load");
   let full = full_report_with_wave3();
   let mut mac = full.clone();
   if let Ok(ph) = &mut mac.plugin_hooks {
      ph.shell_execute_slot_rvas.clear();
      ph.taskbar_overlay_patch = None;
      ph.tray_unread_patch = None;
   }

   let table = build_table(&catalog, &[
      (TARGETS[0], full.clone()),
      (TARGETS[1], mac.clone()),
   ]);
   assert_eq!(table.plugin_count, 151);
   assert!(
      table.promised_failures.is_empty(),
      "unexpected promised failures on full reports: {:?}",
      table.promised_failures
   );
   assert_eq!(table.targets[0].works + table.targets[0].partly, 151);
   // Nine of them find their places on a Mac too, but nobody has tried them
   // there, so `docs/PLUGINS.md` promises only 141.
   assert_eq!(table.targets[1].works + table.targets[1].partly, 150);
   let xso = table
      .plugins
      .iter()
      .find(|p| p.id == "xsOverlay")
      .expect("xsOverlay row");
   assert_eq!(xso.targets["win-x64"], PluginStatus::Works);
   assert!(matches!(
      xso.targets["osx-arm64"],
      PluginStatus::Broken { .. }
   ));

   // Dropping a critical scan hook must turn the affected promised plugin
   // `Broken` and record it in `promised_failures`.
   let mut broken = full.clone();
   broken
      .plugin_hooks
      .as_mut()
      .unwrap()
      .wave3
      .syntax_highlight_dispatch_rva = None;
   broken
      .plugin_hooks
      .as_mut()
      .unwrap()
      .wave3
      .max_zoom_formula_rva = None;
   broken.fake_nitro.as_mut().unwrap().parse_json_value_rva = None;
   let regressed = build_table(&catalog, &[(TARGETS[0], broken)]);
   let broken_ids: Vec<&str> = regressed
      .promised_failures
      .iter()
      .map(|f| f.plugin_id.as_str())
      .collect();
   assert!(broken_ids.contains(&"shikiCodeblocks.desktop"));
   assert!(broken_ids.contains(&"imageZoom"));
   assert!(broken_ids.contains(&"textReplace"));
   assert!(broken_ids.contains(&"silentMessageToggle"));
   // FakeNitro degrades to `Partly` (other Nitro hooks still exist) instead of
   // `Broken`.
   let fn_row = regressed
      .plugins
      .iter()
      .find(|p| p.id == "fakeNitro")
      .expect("fakeNitro row");
   assert!(matches!(
      fn_row.targets["win-x64"],
      PluginStatus::Partly { .. }
   ));

   // Markdown & JSON rendering round-trip cleanly.
   let json_text = render_json(&regressed).expect("json");
   let parsed: AvailabilityTable = serde_json::from_str(&json_text).expect("round-trip json");
   assert_eq!(parsed.plugin_count, 151);
   assert_eq!(parsed.promised_failures, regressed.promised_failures);
   let md = render_markdown(&regressed);
   assert!(md.contains("Promised plugins broken"));
   assert!(md.contains("ShikiCodeblocks"));
   assert!(md.contains("ImageZoom"));
}

#[test]
fn channel_list_collapse_is_partly_without_host_sidebar_collapse() {
   let catalog = load_catalog_from(&repo_root()).expect("catalog must load");
   let plugin = catalog
      .iter()
      .find(|p| p.id == "channelListCollapse")
      .expect("channelListCollapse row");
   let eval = |report: &ScanReport, platform: TargetPlatform| {
      let scan = ScanAvailability::from_report(report);
      evaluate_plugin(plugin, platform, &scan, &ExtraScan::from_report(report))
   };

   let report = full_report_with_wave3();
   assert_eq!(
      eval(&report, TargetPlatform::WINDOWS_X64),
      PluginStatus::Works
   );
   assert_eq!(
      eval(&report, TargetPlatform::MACOS_ARM64),
      PluginStatus::Works
   );
   assert!(matches!(
      eval(&report, TargetPlatform::LINUX_X64),
      PluginStatus::Broken { .. }
   ));

   // Without `sidebar_collapse` scan results, both Windows x64 and macOS arm64
   // degrade to `Partly` with a single (non-duplicated) limitation sentence.
   let mut no_collapse = report.clone();
   no_collapse.sidebar_collapse = Err("signature not found".to_owned());
   for platform in [TargetPlatform::WINDOWS_X64, TargetPlatform::MACOS_ARM64] {
      match eval(&no_collapse, platform) {
         PluginStatus::Partly { reason } => {
            assert_eq!(
               reason
                  .matches("only the channel list itself is hidden")
                  .count(),
               1,
               "{platform:?}: expected single limitation sentence, got: {reason}"
            );
         },
         other => panic!("{platform:?}: expected Partly without sidebar_collapse, got {other:?}"),
      }
   }

   // Without `gpui.style.display`, `UiOp::Hide` cannot work -> `Broken`.
   let mut no_display = report.clone();
   no_display
      .gpui
      .as_mut()
      .unwrap()
      .style
      .as_mut()
      .unwrap()
      .display = None;
   for platform in [TargetPlatform::WINDOWS_X64, TargetPlatform::MACOS_ARM64] {
      assert!(
         matches!(eval(&no_display, platform), PluginStatus::Broken { .. }),
         "{platform:?}: expected Broken without gpui.style.display"
      );
   }

   // Intel Mac lacks `gpui.ui_tap` and Windows arm64 lacks `gpui`.
   let mut no_ui_tap = report.clone();
   no_ui_tap.gpui.as_mut().unwrap().div_interactivity_rva = None;
   assert!(matches!(
      eval(&no_ui_tap, TargetPlatform::MACOS_X64),
      PluginStatus::Broken { .. }
   ));
   let mut no_gpui = report;
   no_gpui.gpui = Err("gpui missing".to_owned());
   assert!(matches!(
      eval(&no_gpui, TargetPlatform::WINDOWS_ARM64),
      PluginStatus::Broken { .. }
   ));
}

/// Takes away the places in Discord that a grant of a plugin stands for.
fn take_away(scan: &mut ScanAvailability, grant: GrantV2) -> bool {
   let place = match grant {
      GrantV2::UiTapLayout => &mut scan.ui_tap_div,
      GrantV2::UiTapText => &mut scan.ui_tap_text,
      GrantV2::UiTapMouse => &mut scan.ui_tap_listeners,
      GrantV2::ContextMenus => &mut scan.menus_pipeline1,
      GrantV2::ComposerRead => &mut scan.actions_composer_text,
      GrantV2::ComposerWrite => {
         scan.actions_composer_mention = false;
         &mut scan.actions_composer_insert
      },
      GrantV2::DiscordRestRead | GrantV2::DiscordRestWrite | GrantV2::MessageActions => {
         &mut scan.actions_rest
      },
      GrantV2::DiscordRestIntercept => &mut scan.rest_intercept,
      GrantV2::DiscordStoreRead => &mut scan.actions_store,
      GrantV2::Navigation => &mut scan.actions_keep_current_channel,
      GrantV2::ReadStateActions => &mut scan.actions_mark_guilds,
      _ => return false,
   };
   *place = false;
   true
}

#[test]
fn no_plugin_works_without_a_place_it_asks_for() {
   let catalog = load_catalog_from(&repo_root()).expect("catalog must load");
   let report = full_report_with_wave3();
   let full = ScanAvailability::from_report(&report);
   let extra = ExtraScan::from_report(&report);
   let mut unnoticed = Vec::new();
   for platform in [TargetPlatform::WINDOWS_X64, TargetPlatform::MACOS_ARM64] {
      for plugin in &catalog {
         for &grant in &plugin.needs_v2 {
            let mut scan = full;
            if take_away(&mut scan, grant)
               && evaluate_plugin(plugin, platform, &scan, &extra) == PluginStatus::Works
            {
               unnoticed.push(format!("{} {grant:?}", plugin.id));
            }
         }
      }
   }
   assert_eq!(unnoticed, Vec::<String>::new());
}

fn hooks(report: &mut ScanReport) -> &mut PluginHookSigs {
   report.plugin_hooks.as_mut().unwrap()
}

fn actions(report: &mut ScanReport) -> &mut ActionSigs {
   report.actions.as_mut().unwrap()
}

#[test]
fn a_lost_place_breaks_only_what_the_running_plugin_does_with_it() {
   type Lose = fn(&mut ScanReport);
   let (win, mac) = (TargetPlatform::WINDOWS_X64, TargetPlatform::MACOS_ARM64);
   let layout: Lose = |r| r.gpui.as_mut().unwrap().div_interactivity_rva = None;
   let display: Lose = |r| r.gpui.as_mut().unwrap().style.as_mut().unwrap().display = None;
   let links: Lose = |r| hooks(r).shell_execute_slot_rvas.clear();
   let forum_tag: Lose = |r| hooks(r).wave3.forum_default_tag_setting_rva = None;
   let emoji_drop: Lose = |r| hooks(r).wave3.emoji_drop_slice_rva = None;
   let pane_type: Lose = |r| hooks(r).wave3.chat_pane_view_typeid_rva = None;
   let store: Lose = |r| actions(r).store.read_lock_rva = None;
   let panes: Lose = |r| actions(r).workspace_panes_off = None;
   let workspace: Lose = |r| actions(r).window_workspace_rva = None;
   let windows: Lose = |r| actions(r).platform_state_rva = None;

   let catalog = load_catalog_from(&repo_root()).expect("catalog must load");
   for (lose, platform, id, expected) in [
      (layout, win, "characterCounter", "broken"),
      (layout, win, "keepCurrentChannel", "broken"),
      (layout, win, "viewRaw", "partly"),
      (display, win, "noPendingCount", "broken"),
      (display, win, "silentMessageToggle", "works"),
      (links, win, "directFileDownload.desktop", "partly"),
      (forum_tag, win, "overrideForumDefaults", "works"),
      (emoji_drop, win, "favEmojiFirst", "works"),
      (emoji_drop, win, "noServerEmojis", "broken"),
      (pane_type, mac, "messageClickActions", "partly"),
      (store, win, "readAllNotificationsButton", "broken"),
      (store, win, "copyFileContents", "works"),
      (panes, mac, "messageClickActions", "partly"),
      (panes, mac, "accountPanelServerProfile", "partly"),
      (workspace, mac, "accountPanelServerProfile", "broken"),
      (workspace, mac, "betterUploadButton", "works"),
      (windows, mac, "betterUploadButton", "broken"),
      (windows, win, "betterUploadButton", "works"),
   ] {
      let plugin = catalog.iter().find(|p| p.id == id).expect(id);
      let status = |report: &ScanReport| {
         let scan = ScanAvailability::from_report(report);
         match evaluate_plugin(plugin, platform, &scan, &ExtraScan::from_report(report)) {
            PluginStatus::Works => "works",
            PluginStatus::Partly { .. } => "partly",
            PluginStatus::Broken { .. } => "broken",
         }
      };
      let mut report = full_report_with_wave3();
      assert_eq!(status(&report), "works", "{id} in a whole Discord");
      lose(&mut report);
      assert_eq!(status(&report), expected, "{id}");
   }
}

#[test]
fn load_reports_from_dir_takes_the_systems_that_are_there() {
   let dir = env::temp_dir().join(format!("phencord-table-dir-test-{}", std::process::id()));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   let rep = full_report_with_wave3();
   let raw = serde_json::to_string(&rep).unwrap();
   fs::write(dir.join("win-x64.json"), &raw).unwrap();
   fs::write(dir.join("osx-arm64.json"), &raw).unwrap();

   let loaded = load_reports_from_dir(&dir).expect("must load both reports");
   let ids: Vec<&str> = loaded.iter().map(|(s, _)| s.id).collect();
   assert_eq!(ids, vec!["win-x64", "osx-arm64"]);

   let _ = fs::remove_dir_all(&dir);
}

/// A path in the environment, relative to the repository. `cargo test` itself
/// runs in the folder of the crate.
fn path_from_env(name: &str) -> Option<PathBuf> {
   let path = env::var(name).ok()?;
   (!path.trim().is_empty()).then(|| repo_root().join(path))
}

/// Offline CI entrypoint: reads `PHENCORD_SCAN_REPORTS_DIR`, writes Markdown
/// (`PHENCORD_PLUGIN_TABLE_MD`) and JSON (`PHENCORD_PLUGIN_TABLE_JSON`), and
/// fails when any plugin promised in `docs/PLUGINS.md` is `Broken` unless
/// `PHENCORD_CHECK_PROMISES=0`.
#[test]
#[ignore = "run explicitly with PHENCORD_SCAN_REPORTS_DIR=<dir> -- --ignored --exact"]
fn generate_plugin_table_from_env() {
   let dir = path_from_env("PHENCORD_SCAN_REPORTS_DIR")
      .expect("PHENCORD_SCAN_REPORTS_DIR must point to a folder of phencord check --json reports");
   let catalog = load_catalog_from(&repo_root()).expect("failed to load built-in plugin catalog");
   let reports = load_reports_from_dir(&dir).expect("failed to load scan reports");
   let table = build_table(&catalog, &reports);
   let md = render_markdown(&table);
   let json = render_json(&table).expect("failed to serialize JSON");

   for (name, text) in [
      ("PHENCORD_PLUGIN_TABLE_MD", &md),
      ("PHENCORD_PLUGIN_TABLE_JSON", &json),
   ] {
      if let Some(path) = path_from_env(name) {
         fs::write(&path, text).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
      }
   }
   println!("{md}");

   let check_promises = env::var("PHENCORD_CHECK_PROMISES")
      .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
      .unwrap_or(true);
   if check_promises && !table.promised_failures.is_empty() {
      let mut msg = format!(
         "{} promised plugin(s) are broken:\n",
         table.promised_failures.len()
      );
      for fail in &table.promised_failures {
         msg.push_str(&format!(
            "  - {} / {} ({}): promised {}, missing {}\n",
            fail.target,
            fail.plugin_name,
            fail.plugin_id,
            fail.promised.as_str(),
            fail.missing
         ));
      }
      panic!("{msg}");
   }
}
