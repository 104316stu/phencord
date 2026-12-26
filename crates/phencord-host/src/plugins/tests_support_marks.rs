//! Unit tests for the support mark of StreamerModeOnStream, and for settings
//! that still name removed plugins.

use phencord_common::PhencordConfig;
use serde_json::json;

use super::{
   api::HookCaps,
   tests_inventory::REMOVED_IDS,
   tests_lifecycle::{
      TestEnvGuard,
      base_config_matching_boot_fakenitro,
   },
   *,
};

#[test]
fn streamer_mode_on_stream_is_native_when_its_hooks_are_present() {
   let _env = TestEnvGuard::acquire();
   let spec = &super::tests_probes::availability_probe("streamerModeOnStream");
   let report = super::tests_availability::sample_scan_report_full();
   let avail = super::availability::ScanAvailability::from_report(&report);
   let plat = super::availability::TargetPlatform::WINDOWS_X64;
   assert_eq!(
      super::availability::support_entry(spec, plat, Some(&avail)).support,
      PluginSupport::Native
   );

   // Dropping any one of streamer_set, streamer_get, or voice_tick makes it
   // unavailable via availability evaluation.
   for drop_one in [
      (|r: &mut phencord_sigscan::ScanReport| {
         r.plugin_hooks.as_mut().unwrap().client.streamer_set_rva = None
      }) as fn(&mut phencord_sigscan::ScanReport),
      |r| r.plugin_hooks.as_mut().unwrap().client.streamer_get_rva = None,
      |r| r.plugin_hooks.as_mut().unwrap().client.voice_tick_rva = None,
   ] {
      let mut partial = report.clone();
      drop_one(&mut partial);
      let partial_avail = super::availability::ScanAvailability::from_report(&partial);
      assert!(
         super::availability::support_entry(spec, plat, Some(&partial_avail))
            .support
            .is_unavailable_on_platform()
      );
   }
   assert_eq!(
      super::availability::support_entry(spec, plat, Some(&avail)).support,
      PluginSupport::Native
   );
}

#[test]
fn settings_that_name_removed_plugins_load_and_change_nothing() {
   let _env = TestEnvGuard::acquire();
   let mut boot = base_config_matching_boot_fakenitro();
   boot.fake_nitro.enabled = false;
   fakenitro::apply_config(&boot.fake_nitro);
   init_at_boot(&boot);
   assert!(!needs_restart(&boot));

   let mut saved = serde_json::to_value(&boot).unwrap();
   for &id in REMOVED_IDS {
      saved["plugins"][id] = json!(true);
      saved["plugin_settings"][id] = json!({ "provider": "giphy" });
   }
   saved["favorite_plugins"] = json!(REMOVED_IDS);
   let dir = std::env::temp_dir().join(format!("phencord-removed-ids-{}", std::process::id()));
   std::fs::create_dir_all(&dir).unwrap();
   let file = dir.join("config.json");
   std::fs::write(&file, saved.to_string()).unwrap();
   let cfg = PhencordConfig::load_or_default(&file);
   std::fs::remove_dir_all(&dir).unwrap();
   let cfg = cfg.expect("the file must load");

   // 1. The names stay in the settings, nothing starts, and nothing asks for a
   //    restart, neither while Discord runs nor at its next start.
   for &id in REMOVED_IDS {
      assert_eq!(cfg.plugins.get(id), Some(&true), "{id}");
      assert!(cfg.plugin_settings.contains_key(id), "{id}");
      assert!(cfg.favorite_plugins.iter().any(|name| name == id), "{id}");
   }
   apply_config(&cfg);
   assert!(!needs_restart(&cfg));
   reset_for_tests();
   fakenitro::apply_config(&cfg.fake_nitro);
   init_at_boot(&cfg);
   assert_eq!(active_count(), 0);
   for &id in REMOVED_IDS {
      assert!(!is_active(id), "{id}");
   }
   let all_caps = HookCaps(u32::MAX);
   assert!(!has_active_cap(all_caps), "no hook may be asked for");

   // 2. Outgoing payloads (commands, petpet, quickMention, masked links, giphy,
   //    stickers, greet) must pass through completely unchanged.
   for content in [
      "/copyemoji <:pepe:123456789012345678>",
      "/emojimd <a:dance:123456789012345678>",
      "/emoteurl <:pepe:123456789012345678>",
      "/stickerurl 987654321098765432",
      "/ris https://example.com/pic.png",
      "/reviewdb 110000000000000002",
      "/translate hello world",
      "/petpet 110000000000000002",
      "/mention 110000000000000002",
      "[click here](https://example.com/path)",
      "look https://giphy.com/search/cats",
      "/gif cats",
      "/sticker 987654321098765432",
      "/greet 110000000000000002",
      "@silent quiet message",
   ] {
      let payload = json!({ "channel_id": "100", "content": content, "flags": 0 });
      let raw = serde_json::to_vec(&payload).unwrap();
      assert!(
         crate::plugin_bus::dispatch_outgoing_json(&raw).is_none(),
         "outgoing payload must stay unchanged when only removed plugins are on: {content:?}"
      );
   }

   // 3. Edit payloads must pass through unchanged.
   for edit in [
      "/copyemoji <:pepe:123456789012345678>",
      "/translate hello world",
      "/attach https://example.com/a.png",
      "[click here](https://example.com/path)",
      "look https://giphy.com/search/cats",
   ] {
      assert!(
         crate::plugin_bus::dispatch_edit_content(edit).is_none(),
         "edit payload must stay unchanged: {edit:?}"
      );
   }

   // 4. Incoming payloads (gifProviderSwitcher, dearrow title + thumbnail,
   //    replyTimestamp, alwaysAnimate, superReactionTweaks, revealAllSpoilers)
   //    must pass through unchanged.
   note_ready_account(1, 42);
   for incoming in [
      json!({
          "id": "1",
          "content": "https://giphy.com/search/cats",
          "author": { "id": "7", "username": "alice" }
      }),
      json!({
          "id": "2",
          "content": "watch this",
          "author": { "id": "7", "username": "alice" },
          "embeds": [{
              "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
              "title": "NEVER GONNA GIVE YOU UP (HD)!!!",
              "thumbnail": { "url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg" }
          }]
      }),
      json!({
          "id": "3",
          "content": "reply body",
          "author": { "id": "7", "username": "alice" },
          "referenced_message": {
              "id": "1300000000000000000",
              "content": "original",
              "author": { "id": "8", "username": "bob" }
          }
      }),
      json!({
          "id": "4",
          "content": "||spoiler||",
          "author": { "id": "7", "username": "alice", "avatar": "a_12345" },
          "reactions": [{ "burst_count": 5, "count": 5, "emoji": { "name": "🔥" } }]
      }),
   ] {
      let raw = serde_json::to_vec(&incoming).unwrap();
      assert!(
         crate::plugin_bus::dispatch_incoming_json(&raw).is_none(),
         "incoming payload must stay unchanged: {incoming}"
      );
   }
}
