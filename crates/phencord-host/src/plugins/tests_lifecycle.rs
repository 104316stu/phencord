//! Unit tests for strict lazy boot, hot-reload lifecycle, restart deferral, and
//! `_api/*` dependencies.

use std::sync::{
   Mutex,
   MutexGuard,
   PoisonError,
};

use phencord_common::PhencordConfig;
use phencord_themes::ThemeEngine;
use serde_json::json;

use super::{
   api::{
      HookCaps,
      PluginSpec,
   },
   lifecycle::restart_applies,
   support::{
      BUILT_INTO_DISCORD_IDS,
      UNSUPPORTED_ON_PHOENIX_IDS,
   },
   *,
};

static MANAGER_TEST_LOCK: Mutex<()> = Mutex::new(());

/// Serializes tests that touch global plugin manager + `ThemeEngine` +
/// `FakeNitro` state, resetting everything cleanly on acquire and drop (while
/// still holding both locks).
pub(super) struct TestEnvGuard {
   _theme_guard: MutexGuard<'static, ()>,
   _mgr_guard:   MutexGuard<'static, ()>,
}

impl TestEnvGuard {
   pub(super) fn acquire() -> Self {
      let mgr_guard = MANAGER_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let theme_guard = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      reset_for_tests();
      fakenitro::apply_config(&PhencordConfig::default().fake_nitro);
      Self {
         _theme_guard: theme_guard,
         _mgr_guard:   mgr_guard,
      }
   }
}

impl Drop for TestEnvGuard {
   fn drop(&mut self) {
      reset_for_tests();
      fakenitro::apply_config(&PhencordConfig::default().fake_nitro);
   }
}

pub(super) fn base_config_matching_boot_fakenitro() -> PhencordConfig {
   let mut cfg = PhencordConfig::default();
   cfg.fake_nitro.enabled = fakenitro::was_hooked_at_boot();
   cfg
}

#[test]
fn strict_lazy_loading_activates_zero_registry_plugins_and_disabled_plugins_never_mutate() {
   let _env = TestEnvGuard::acquire();

   let mut cfg = PhencordConfig::default();
   // Pre-populate settings for disabled plugins to prove settings alone never
   // activate them.
   cfg.set_plugin_setting("textReplace", "stringRules", json!("hello=>HACKED"));
   cfg.set_plugin_setting("clientTheme", "color", json!("ff0066"));

   let caps_before = crate::plugin_bus::attached_caps();
   init_at_boot(&cfg);

   // `init_at_boot` itself never attaches inline hooks in test mode.
   assert_eq!(crate::plugin_bus::attached_caps(), caps_before);

   // With core/api pseudo-plugins removed, zero registry plugins activate at
   // boot.
   assert_eq!(
      active_count(),
      0,
      "expected zero active registry plugins at boot"
   );

   for spec in all_native_specs() {
      assert!(
         !is_active(spec.id),
         "catalog/non-Native plugin '{}' must NOT be active under default config",
         spec.id
      );
   }

   for disabled_id in [
      "clearURLs",
      "textReplace",
      "silentMessageToggle",
      "unindent",
      "revealAllSpoilers",
      "clientTheme",
   ] {
      assert!(
         !is_active(disabled_id),
         "disabled plugin '{disabled_id}' must not be active"
      );
   }

   // Disabled `clientTheme` must not inject any SemanticColors tokens.
   let palette = ThemeEngine::global().effective_palette(None);
   assert!(
      palette.is_empty(),
      "disabled theming plugins must not register ThemeEngine semantic tokens, got {:?}",
      palette.keys().collect::<Vec<_>>()
   );

   // Disable FakeNitro live rewriting so bus tests isolate native plugins
   // cleanly.
   cfg.fake_nitro.enabled = false;
   fakenitro::apply_config(&cfg.fake_nitro);

   // Outgoing message: disabled plugins (`clearURLs`, `textReplace`,
   // `silentMessageToggle`, `unindent`) must NOT touch a non-Discord URL,
   // replace text, set silent flag, or unindent codeblocks.
   let raw_out = br#"{"channel_id":"100","content":"hello https://example.com/p?id=1&utm_source=ads&fbclid=xyz\n```rs\n    let x = 1;\n```","flags":0}"#;
   assert!(
      crate::plugin_bus::dispatch_outgoing_json(raw_out).is_none(),
      "disabled plugins must not mutate outgoing message JSON"
   );

   // Edit message: disabled plugins must not mutate edited content.
   let edit_text = "hello https://example.com/p?utm_source=ads\n```\n    indented();\n```";
   assert!(
      crate::plugin_bus::dispatch_edit_content(edit_text).is_none(),
      "disabled plugins must not mutate edited message content"
   );

   // Incoming message: disabled `revealAllSpoilers` & `clearURLs` must not
   // mutate spoilers or URLs.
   let raw_in = br#"{"id":"1","content":"||secret|| https://example.com/p?utm_campaign=z","attachments":[{"filename":"SPOILER_img.png","spoiler":true}]}"#;
   assert!(
      crate::plugin_bus::dispatch_incoming_json(raw_in).is_none(),
      "disabled plugins must not mutate incoming message JSON"
   );
}

#[test]
fn plugin_bus_has_zero_attached_hooks_in_test_mode() {
   let _env = TestEnvGuard::acquire();
   let cfg = PhencordConfig::default();
   init_at_boot(&cfg);
   assert_eq!(
      crate::plugin_bus::attached_caps(),
      HookCaps::NONE,
      "test process must have zero native inline hooks attached (`lib.rs` CONSTRUCTOR should be `#[cfg(not(test))]`)"
   );
}

#[test]
fn hot_reload_with_only_fakenitro_leaves_messages_untouched_when_disabled() {
   let _env = TestEnvGuard::acquire();

   let mut cfg = base_config_matching_boot_fakenitro();
   fakenitro::apply_config(&cfg.fake_nitro);
   init_at_boot(&cfg);
   assert!(!needs_restart(&cfg));

   // Messages stay untouched when only FakeNitro is host-resident and disabled.
   cfg.fake_nitro.enabled = false;
   fakenitro::apply_config(&cfg.fake_nitro);
   let mut untouched_out = json!({
       "channel_id": "42",
       "content": "brb https://example.com/x?a=1&utm_source=ref at 2026-01-15 12:30Z:f",
       "flags": 0
   });
   assert!(!dispatch_outgoing_message(&mut untouched_out));
   let mut untouched_in = json!({
       "id": "10",
       "content": "look https://example.com/y?k=2&fbclid=trackme"
   });
   assert!(!dispatch_incoming_message(&mut untouched_in));
}

#[test]
fn requires_restart_plugins_set_banner_and_defer_activation_until_relaunch() {
   let _env = TestEnvGuard::acquire();

   let mut cfg = base_config_matching_boot_fakenitro();
   init_at_boot(&cfg);
   assert!(!needs_restart(&cfg));

   {
      let restart_id = "consoleJanitor";
      let spec = find_spec(restart_id).expect("spec must exist");
      assert!(
         spec.requires_restart,
         "'{restart_id}' must declare requires_restart == true"
      );
      cfg.plugins.insert(restart_id.to_owned(), true);
      apply_config(&cfg);
      assert!(
         !needs_restart(&cfg),
         "non-Native '{restart_id}' must not ask for restart"
      );
      assert!(!is_active(restart_id));
      cfg.plugins.insert(restart_id.to_owned(), false);
      apply_config(&cfg);
      assert!(!needs_restart(&cfg));
   }

   // FakeNitro toggle away from boot state triggers restart banner.
   cfg.fake_nitro.enabled = !fakenitro::was_hooked_at_boot();
   assert!(needs_restart(&cfg));
   cfg.fake_nitro.enabled = fakenitro::was_hooked_at_boot();
   assert!(!needs_restart(&cfg));
}

#[test]
fn restart_is_asked_only_for_plugins_that_can_work() {
   let works = PluginSpec {
      id: "restartProbe",
      requires_restart: true,
      required: false,
      hidden: false,
      ..FAKENITRO_SPEC
   };
   assert!(restart_applies(&works));

   let unsupported = PluginSpec {
      id: UNSUPPORTED_ON_PHOENIX_IDS[0],
      ..works
   };
   let built_in = PluginSpec {
      id: BUILT_INTO_DISCORD_IDS[0],
      ..works
   };
   let live = PluginSpec {
      requires_restart: false,
      ..works
   };
   let required = PluginSpec {
      required: true,
      ..works
   };
   let hidden = PluginSpec {
      hidden: true,
      ..works
   };
   for spec in [unsupported, built_in, live, required, hidden] {
      assert!(!restart_applies(&spec), "{}", spec.id);
   }
   assert!(!PluginSupport::NotYetWorking.is_working());
}

#[test]
fn api_dependencies_follow_effective_active_set_for_requires_restart_plugins() {
   let _env = TestEnvGuard::acquire();

   // Dependency expansion skips non-Native catalog entries and unknown IDs.
   let seeds: std::collections::HashSet<&'static str> = ["root"].into_iter().collect();
   let expanded = super::registry::expand_dependencies_with(seeds, |id| {
      match id {
         "root" => &["themeAttributes", "pinDms", "_api/userSettings"],
         _ => &[],
      }
   });
   assert_eq!(expanded.len(), 1);
   assert!(expanded.contains("root"));
}

#[test]
fn retired_ui_plugin_is_not_registered_in_ui_tap() {
   let _env = TestEnvGuard::acquire();
   super::availability::set_platform_for_tests(Some(
      super::availability::TargetPlatform::MACOS_ARM64,
   ));
   let mut cfg = base_config_matching_boot_fakenitro();
   cfg.plugins.insert("ircColors".to_owned(), true);
   init_at_boot(&cfg);
   assert!(ui_plugins().0.is_empty());
}
