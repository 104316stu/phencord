//! Focused availability tests for context-menu, search-query, and
//! floating-motion plugins: `betterRoleContext`, `fullSearchContext`,
//! `betterSearch`, `betterSettings`, `viewRaw`, and `serverInfo`.

use phencord_sigscan::MenuSigs;

use super::{
   availability::{
      ScanAvailability,
      TargetPlatform,
      UnavailabilityKind,
      support_entry,
   },
   tests_availability::sample_scan_report_full,
   *,
};

pub(super) fn sample_menu_sigs_full() -> MenuSigs {
   MenuSigs {
      convert_app_menu_rva:         Some(0xA00),
      msg_menu_items_rva:           Some(0xA04),
      guild_menu_items_rva:         Some(0xA08),
      channel_menu_items_rva:       Some(0xA0C),
      role_menu_items_rva:          Some(0xA10),
      role_settings_menu_items_rva: Some(0xA14),
      search_result_menu_rva:       Some(0xA18),
      search_result_open_rva:       Some(0xA1C),
      alloc_rva:                    Some(0x840),
      dealloc_rva:                  Some(0x850),
      menu_item_stride:             Some(0x210),
      msg_target_msg_off:           Some(0x70),
      hosted_item_stride:           Some(0xE0),
      hosted_menu_render_rva:       Some(0xA20),
      expr_picker_menu_rva:         Some(0xA24),
      user_menu_rva:                Some(0xA28),
      media_viewer_more_rva:        Some(0xA2C),
      media_viewer_image_menu_rva:  Some(0xA30),
      search_query_serialize_rva:   Some(0xA34),
      search_query_params_rva:      Some(0xA38),
      search_query_core_rva:        Some(0xA3C),
      motion_enter_rva:             Some(0xA40),
      motion_exit_rva:              Some(0xA44),
   }
}

#[test]
fn scan_availability_projects_each_menu_search_and_motion_group_independently() {
   let full = sample_scan_report_full();
   let avail = ScanAvailability::from_report(&full);
   assert!(avail.menus_pipeline1);
   assert!(avail.menus_pipeline2);
   assert!(avail.search_serializer);
   assert!(avail.motion_fade);

   let mut no_p1 = full.clone();
   no_p1.menus.as_mut().unwrap().convert_app_menu_rva = None;
   let a = ScanAvailability::from_report(&no_p1);
   assert!(!a.menus_pipeline1);
   assert!(a.menus_pipeline2 && a.search_serializer && a.motion_fade);

   let mut no_p2 = full.clone();
   no_p2.menus.as_mut().unwrap().hosted_menu_render_rva = None;
   let a = ScanAvailability::from_report(&no_p2);
   assert!(!a.menus_pipeline2);
   assert!(a.menus_pipeline1 && a.search_serializer && a.motion_fade);

   let mut no_search = full.clone();
   no_search.menus.as_mut().unwrap().search_query_serialize_rva = None;
   let a = ScanAvailability::from_report(&no_search);
   assert!(!a.search_serializer);
   assert!(a.menus_pipeline1 && a.menus_pipeline2 && a.motion_fade);

   let mut no_motion = full.clone();
   no_motion.menus.as_mut().unwrap().motion_exit_rva = None;
   let a = ScanAvailability::from_report(&no_motion);
   assert!(!a.motion_fade);
   assert!(a.menus_pipeline1 && a.menus_pipeline2 && a.search_serializer);

   let mut no_role_settings = full.clone();
   no_role_settings
      .menus
      .as_mut()
      .unwrap()
      .role_settings_menu_items_rva = None;
   let a = ScanAvailability::from_report(&no_role_settings);
   assert!(!a.menus_role_settings);
   assert!(a.menus_pipeline1 && a.actions_mark_guilds);

   let mut no_mark_guilds = full;
   no_mark_guilds
      .actions
      .as_mut()
      .unwrap()
      .ops
      .mark_guilds_read_spawn_rva = None;
   let a = ScanAvailability::from_report(&no_mark_guilds);
   assert!(!a.actions_mark_guilds);
   assert!(a.actions_store && a.menus_role_settings);
}

#[test]
fn new_menu_search_and_motion_plugins_respect_os_and_arch_matrix() {
   let full = ScanAvailability::all_present();
   for id in [
      "betterRoleContext",
      "fullSearchContext",
      "betterSearch",
      "betterSettings",
   ] {
      let spec = &super::tests_probes::availability_probe(id);
      // Fully Native with zero partial notice on Windows x64 and macOS arm64.
      for plat in [TargetPlatform::WINDOWS_X64, TargetPlatform::MACOS_ARM64] {
         let entry = support_entry(spec, plat, Some(&full));
         assert_eq!(entry.support, PluginSupport::Native, "{id} on {plat:?}");
         assert!(
            entry.partial.is_none(),
            "{id} on {plat:?}: {:?}",
            entry.partial
         );
      }
      // OS-unavailable on Linux.
      for plat in [TargetPlatform::LINUX_X64, TargetPlatform::LINUX_ARM64] {
         let entry = support_entry(spec, plat, Some(&full));
         assert!(
            matches!(entry.support, PluginSupport::UnavailableOnPlatform {
               kind: UnavailabilityKind::Os,
               ..
            }),
            "{id} must be OS-unavailable on {plat:?}, got {:?}",
            entry.support
         );
      }
      // Arch-unavailable on Intel Mac and Windows arm64.
      for plat in [TargetPlatform::MACOS_X64, TargetPlatform::WINDOWS_ARM64] {
         let entry = support_entry(spec, plat, Some(&full));
         assert!(
            matches!(entry.support, PluginSupport::UnavailableOnPlatform {
               kind: UnavailabilityKind::Arch,
               ..
            }),
            "{id} must be Arch-unavailable on {plat:?}, got {:?}",
            entry.support
         );
      }
   }
}

#[test]
fn missing_scan_targets_produce_truthful_unavailability_and_partial_notices() {
   let plat = TargetPlatform::MACOS_ARM64;

   // 1. betterRoleContext & fullSearchContext require menus_pipeline1 +
   //    actions_view_raw, and stay Native with a partial notice when
   //    actions_store is missing.
   for id in ["betterRoleContext", "fullSearchContext"] {
      let spec = &super::tests_probes::availability_probe(id);

      let mut no_p1 = ScanAvailability::all_present();
      no_p1.menus_pipeline1 = false;
      assert!(
         support_entry(spec, plat, Some(&no_p1))
            .support
            .is_unavailable_on_platform()
      );

      let mut no_copy = ScanAvailability::all_present();
      no_copy.actions_view_raw = false;
      assert!(
         support_entry(spec, plat, Some(&no_copy))
            .support
            .is_unavailable_on_platform()
      );

      let mut no_store = ScanAvailability::all_present();
      no_store.actions_store = false;
      let entry = support_entry(spec, plat, Some(&no_store));
      assert_eq!(entry.support, PluginSupport::Native);
      assert!(
         entry.partial.is_some(),
         "{id} should report partial notice when actions_store is missing"
      );
   }

   // 2. betterSearch degrades gracefully when either search_serializer or
   //    ui_tap_div is missing, and becomes unavailable only when BOTH paths are
   //    absent.
   let bs = &super::tests_probes::availability_probe("betterSearch");
   let mut no_ser = ScanAvailability::all_present();
   no_ser.search_serializer = false;
   let e_no_ser = support_entry(bs, plat, Some(&no_ser));
   assert_eq!(e_no_ser.support, PluginSupport::Native);
   assert!(e_no_ser.partial.is_some());

   let mut no_ui = ScanAvailability::all_present();
   no_ui.ui_tap_div = false;
   let e_no_ui = support_entry(bs, plat, Some(&no_ui));
   assert_eq!(e_no_ui.support, PluginSupport::Native);
   assert!(e_no_ui.partial.is_some());

   let mut no_both = ScanAvailability::all_present();
   no_both.search_serializer = false;
   no_both.ui_tap_div = false;
   assert!(
      support_entry(bs, plat, Some(&no_both))
         .support
         .is_unavailable_on_platform()
   );

   // 3. betterSettings requires motion_fade.
   let bset = &super::tests_probes::availability_probe("betterSettings");
   let mut no_motion = ScanAvailability::all_present();
   no_motion.motion_fade = false;
   assert!(
      support_entry(bset, plat, Some(&no_motion))
         .support
         .is_unavailable_on_platform()
   );

   // 4. viewRaw & serverInfo stay Native with partial notices when menu hooks
   //    are missing.
   let vr = &super::tests_probes::availability_probe("viewRaw");
   let mut no_p1 = ScanAvailability::all_present();
   no_p1.menus_pipeline1 = false;
   let vr_no_p1 = support_entry(vr, plat, Some(&no_p1));
   assert_eq!(vr_no_p1.support, PluginSupport::Native);
   assert!(
      vr_no_p1
         .partial
         .as_ref()
         .is_some_and(|p| p.body.contains("Pipeline 1"))
   );

   let mut no_p2 = ScanAvailability::all_present();
   no_p2.menus_pipeline2 = false;
   let vr_no_p2 = support_entry(vr, plat, Some(&no_p2));
   assert_eq!(vr_no_p2.support, PluginSupport::Native);
   assert!(
      vr_no_p2
         .partial
         .as_ref()
         .is_some_and(|p| p.body.contains("User context-menu"))
   );

   let si = &super::tests_probes::availability_probe("serverInfo");
   let si_no_p1 = support_entry(si, plat, Some(&no_p1));
   assert_eq!(si_no_p1.support, PluginSupport::Native);
   assert!(
      si_no_p1
         .partial
         .as_ref()
         .is_some_and(|p| p.body.contains("Guild context-menu"))
   );

   // 5. readAllNotificationsButton reports Unavailable when mark_guilds_read is
   //    missing (e.g. Discord 2.0.101991).
   let ranb = &super::tests_probes::availability_probe("readAllNotificationsButton");
   let ranb_ok = support_entry(ranb, plat, Some(&ScanAvailability::all_present()));
   assert_eq!(ranb_ok.support, PluginSupport::Native);
   assert!(ranb_ok.partial.is_none());
   let mut no_mark_guilds = ScanAvailability::all_present();
   no_mark_guilds.actions_mark_guilds = false;
   let ranb_missing = support_entry(ranb, plat, Some(&no_mark_guilds));
   assert!(ranb_missing.support.is_unavailable_on_platform());
   assert!(
      ranb_missing
         .support
         .unavailable_reason()
         .is_some_and(|r| r.contains("mark-guilds-read"))
   );

   // 6. betterRoleContext & permissionsViewer stay Native with a partial note
   //    when role_settings_menu_items_rva is missing (channel/profile role
   //    menus still work).
   let mut no_role_settings = ScanAvailability::all_present();
   no_role_settings.menus_role_settings = false;
   for id in ["betterRoleContext", "permissionsViewer"] {
      let spec = &super::tests_probes::availability_probe(id);
      let entry = support_entry(spec, plat, Some(&no_role_settings));
      assert_eq!(entry.support, PluginSupport::Native, "{id}");
      assert!(
         entry
            .partial
            .as_ref()
            .is_some_and(|p| p.body.contains("Guild Settings role menu")),
         "{id} must report partial Guild Settings role menu note"
      );
   }
}
