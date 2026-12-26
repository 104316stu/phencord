//! Unit tests for what plugins need when they are switched on later, and for
//! the notice that only a restart brings it.

#![forbid(unsafe_code)]

use std::fs;

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_sdk::types::{
   Grant,
   PluginManifest,
   SettingDef,
   SettingKind,
};
use phencord_wasm_host::MANIFEST_SECTION_NAME;
use serde_json::json;

use super::{
   background::choose_for_boot,
   may_start_plugins,
   pre_scan_for_boot,
   tests_ui::{
      Guard,
      TempHome,
      encode_section_wasm,
      manifest,
   },
};
use crate::{
   plugin_bus::{
      observe_for_tests,
      telemetry,
   },
   plugins::{
      TargetPlatform,
      api::current_user_id,
      fakenitro,
      needs_restart,
      set_platform_for_tests,
   },
};

/// The file has no code, so the plugin never starts.
fn add_plugin(paths: &PhencordPaths, manifest: &PluginManifest) {
   fs::write(
      paths.plugins_dir.join(format!("{}.wasm", manifest.id)),
      encode_section_wasm(MANIFEST_SECTION_NAME, manifest),
   )
   .unwrap();
}

fn config(plugins: &[(&str, bool)]) -> PhencordConfig {
   let mut cfg = PhencordConfig::default();
   cfg.fake_nitro.enabled = fakenitro::was_hooked_at_boot();
   for &(id, on) in plugins {
      cfg.plugins.insert(id.to_owned(), on);
   }
   cfg
}

#[test]
fn account_is_known_before_the_first_plugin_needs_it() {
   let _g = Guard::acquire();
   assert!(!may_start_plugins());
   observe_for_tests(0x10, "READY", r#"{"user":{"id":"42"}}"#);
   assert_eq!(current_user_id(), None, "no plugin can be switched on");

   let home = TempHome::new("account");
   let paths = home.paths();
   add_plugin(&paths, &manifest("memberCount"));
   pre_scan_for_boot(&paths);
   assert!(!choose_for_boot(&config(&[("memberCount", false)])));
   assert!(may_start_plugins());
   observe_for_tests(0x10, "READY", r#"{"user":{"id":"42"}}"#);
   assert_eq!(current_user_id(), Some(42));
}

#[test]
fn ready_that_came_too_early_asks_for_a_restart() {
   let _g = Guard::acquire();
   let home = TempHome::new("missed");
   let paths = home.paths();
   add_plugin(&paths, &PluginManifest {
      needs: vec![Grant::Gateway],
      ..manifest("memberCount")
   });
   add_plugin(&paths, &manifest("callTimer"));
   pre_scan_for_boot(&paths);
   let [idle, other, reader] =
      [&[][..], &[("callTimer", true)], &[("memberCount", true)]].map(config);

   choose_for_boot(&reader);
   assert!(!needs_restart(&reader), "Discord connects later");
   observe_for_tests(0x10, "PRESENCE_UPDATE", "{}");
   assert!(needs_restart(&reader), "it was connected already");
   choose_for_boot(&other);
   assert!(!needs_restart(&other), "the plugin does not read it");
   choose_for_boot(&reader);
   assert!(needs_restart(&reader));
   choose_for_boot(&idle);
   assert!(!needs_restart(&idle));

   choose_for_boot(&reader);
   observe_for_tests(0x10, "READY", r#"{"user":{"id":"42"}}"#);
   assert!(!needs_restart(&reader), "Discord connected anew");
}

#[test]
fn ready_nobody_can_read_asks_for_nothing() {
   let _g = Guard::acquire();
   let home = TempHome::new("long");
   let paths = home.paths();
   add_plugin(&paths, &PluginManifest {
      needs: vec![Grant::Gateway],
      ..manifest("memberCount")
   });
   pre_scan_for_boot(&paths);
   let reader = config(&[("memberCount", true)]);
   choose_for_boot(&reader);
   let too_long = format!(r#"{{"user":{{"id":"42"}},"x":"{}"}}"#, "x".repeat(16 << 20));
   observe_for_tests(0x10, "READY", &too_long);
   observe_for_tests(0x10, "PRESENCE_UPDATE", "{}");
   assert_eq!(current_user_id(), None);
   assert!(!needs_restart(&reader), "the next one would be as long");
}

#[test]
fn plugin_or_setting_that_says_so_asks_for_a_restart() {
   let _g = Guard::acquire();
   let home = TempHome::new("marked");
   let paths = home.paths();
   let setting = |key: &str, requires_restart: bool| {
      SettingDef {
         key: key.to_owned(),
         label: key.to_owned(),
         description: String::new(),
         kind: SettingKind::Bool(false),
         requires_restart,
      }
   };
   add_plugin(&paths, &PluginManifest {
      requires_restart: true,
      ..manifest("callTimer")
   });
   add_plugin(&paths, &PluginManifest {
      settings: vec![setting("live", false), setting("early", true)],
      ..manifest("memberCount")
   });
   // Not available on Linux.
   set_platform_for_tests(Some(TargetPlatform::LINUX_X64));
   add_plugin(&paths, &PluginManifest {
      requires_restart: true,
      ..manifest("readAllNotificationsButton")
   });
   pre_scan_for_boot(&paths);

   let boot = config(&[("callTimer", true), ("memberCount", true)]);
   choose_for_boot(&boot);
   assert!(!needs_restart(&boot));
   let with = |change: &dyn Fn(&mut PhencordConfig)| {
      let mut cfg = boot.clone();
      change(&mut cfg);
      needs_restart(&cfg)
   };
   let switch = |id: &'static str, on: bool| {
      move |cfg: &mut PhencordConfig| {
         cfg.plugins.insert(id.to_owned(), on);
      }
   };
   assert!(with(&switch("callTimer", false)));
   assert!(!with(&switch("memberCount", false)));
   assert!(!with(&switch("readAllNotificationsButton", true)));
   let set = |key: &'static str, value: bool| {
      move |cfg: &mut PhencordConfig| cfg.set_plugin_setting("memberCount", key, json!(value))
   };
   assert!(with(&set("early", true)));
   assert!(!with(&set("early", false)), "the default, as at the start");
   assert!(!with(&set("live", true)));
   assert!(!with(&|cfg| {
      set("early", true)(cfg);
      switch("memberCount", false)(cfg);
   }));

   let mut off = config(&[]);
   choose_for_boot(&off);
   set("early", true)(&mut off);
   assert!(!needs_restart(&off), "the plugin is off");

   let mut stored = boot.clone();
   set("early", false)(&mut stored);
   choose_for_boot(&stored);
   assert!(
      !needs_restart(&boot),
      "`Reset to Defaults` changed no value"
   );

   let mut damaged = boot.clone();
   damaged.set_plugin_setting("memberCount", "early", json!("true"));
   choose_for_boot(&damaged);
   assert!(!needs_restart(&boot), "the plugin saw the default");
}

#[test]
fn other_choice_about_crash_reports_asks_for_a_restart() {
   let _g = Guard::acquire();
   let blocked = config(&[]);
   let mut sent = blocked.clone();
   sent.set_plugin_setting("noTrack", "enableSentry", json!(true));
   let off = config(&[("noTrack", false)]);

   // Safe Mode chooses nothing.
   assert!(!needs_restart(&off));
   telemetry::apply_crash_reports_at_boot(true);
   assert!(!needs_restart(&blocked));
   assert!(needs_restart(&sent));
   assert!(needs_restart(&off));
   let mut safe = blocked.clone();
   safe.safe_mode = true;
   assert!(!needs_restart(&safe), "Safe Mode changes no plugin");
   telemetry::apply_crash_reports_at_boot(false);
   assert!(needs_restart(&blocked));
   assert!(!needs_restart(&sent));
   assert!(!needs_restart(&off));
}
