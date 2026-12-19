use phencord_sdk::plugin::CachedPlugin;
use phencord_sdk::testing::{MockHost, TestHarness};
use phencord_sdk::{Grant, SettingKind, SettingValue, Verdict};
use serde_json::{json, Value};

use super::*;

fn make_msg() -> String {
    json!({
        "guild_id": "999",
        "author": {
            "id": "u1",
            "username": "alice",
            "global_name": "Alice Display",
            "friend_nick": "Bestie"
        },
        "member": { "nick": "GuildAlice" },
        "referenced_message": {
            "author": { "id": "u2", "username": "bob", "global_name": "Bobby" },
            "member": { "nick": "ServerBob" }
        }
    })
    .to_string()
}

#[test]
fn manifest_matches_native_spec() {
    let manifest = ShowMeYourName::manifest();
    assert_eq!(manifest.id, "showMeYourName");
    assert_eq!(manifest.name, "ShowMeYourName");
    assert_eq!(
        manifest.description,
        "Display usernames next to nicks, or no nicks at all"
    );
    assert_eq!(manifest.authors, vec!["aerosstube"]);
    assert_eq!(manifest.tags, vec!["Appearance", "Customisation"]);
    assert!(!manifest.default_enabled);
    assert!(!manifest.requires_restart);
    assert_eq!(
        manifest.needs,
        vec![Grant::IncomingMessage, Grant::DynamicTheme]
    );
    assert_eq!(manifest.settings.len(), 4);
    assert_eq!(manifest.settings[0].key, "mode");
    match &manifest.settings[0].kind {
        SettingKind::Select(spec) => {
            assert_eq!(spec.default_val, "user-nick");
            let values: Vec<&str> = spec.options.iter().map(|o| o.value.as_str()).collect();
            assert_eq!(values, vec!["user-nick", "nick-user", "user", "nick"]);
        }
        other => panic!("expected Select setting, got {other:?}"),
    }
    assert_eq!(manifest.settings[1].key, "friendNicknames");
    match &manifest.settings[1].kind {
        SettingKind::Select(spec) => {
            assert_eq!(spec.default_val, "dms");
            let values: Vec<&str> = spec.options.iter().map(|o| o.value.as_str()).collect();
            assert_eq!(values, vec!["dms", "always", "fallback"]);
        }
        other => panic!("expected Select setting, got {other:?}"),
    }
    assert_eq!(manifest.settings[2].key, "displayNames");
    assert_eq!(manifest.settings[2].kind, SettingKind::Bool(false));
    assert_eq!(manifest.settings[3].key, "inReplies");
    assert_eq!(manifest.settings[3].kind, SettingKind::Bool(false));
}

#[test]
fn show_me_your_name_all_modes_display_names_friend_nicks_and_replies() {
    // 1. Default: user-nick, displayNames=false, friendNicknames=dms, inReplies=false.
    {
        let mut harness = TestHarness::<ShowMeYourName>::new();
        harness.enable().expect("enable");
        let Verdict::Modified(out) = harness.dispatch_incoming(&make_msg()) else {
            panic!("expected Modified");
        };
        let msg: Value = serde_json::from_str(&out).expect("valid json");
        assert_eq!(msg["member"]["nick"].as_str(), Some("alice (GuildAlice)"));
        assert_eq!(
            msg["referenced_message"]["member"]["nick"].as_str(),
            Some("ServerBob")
        );
    }

    // 2. nick-user + friendNicknames=always + inReplies=true.
    {
        let mut harness = TestHarness::<ShowMeYourName>::new();
        harness.enable().expect("enable");
        harness.set_setting("mode", SettingValue::String("nick-user".to_owned()));
        harness.set_setting(
            "friendNicknames",
            SettingValue::String("always".to_owned()),
        );
        harness.set_setting("inReplies", SettingValue::Bool(true));

        let css = harness.host().css.as_deref().expect("css");
        assert!(css.contains("--phencord-smyn-mode: \"nick-user\";"));
        assert!(css.contains("--phencord-smyn-in-replies: 1;"));

        let Verdict::Modified(out) = harness.dispatch_incoming(&make_msg()) else {
            panic!("expected Modified");
        };
        let msg: Value = serde_json::from_str(&out).expect("valid json");
        assert_eq!(msg["member"]["nick"].as_str(), Some("Bestie (alice)"));
        assert_eq!(
            msg["referenced_message"]["member"]["nick"].as_str(),
            Some("ServerBob (bob)")
        );
    }

    // 3. user-only + displayNames=true.
    {
        let mut harness = TestHarness::<ShowMeYourName>::new();
        harness.enable().expect("enable");
        harness.set_setting("mode", SettingValue::String("user".to_owned()));
        harness.set_setting("displayNames", SettingValue::Bool(true));
        let Verdict::Modified(out) = harness.dispatch_incoming(&make_msg()) else {
            panic!("expected Modified");
        };
        let msg: Value = serde_json::from_str(&out).expect("valid json");
        assert_eq!(msg["member"]["nick"].as_str(), Some("Alice Display"));
    }

    // 4. nick-only + DM friend nickname.
    {
        let mut harness = TestHarness::<ShowMeYourName>::new();
        harness.enable().expect("enable");
        harness.set_setting("mode", SettingValue::String("nick".to_owned()));
        let dm = json!({
            "author": {
                "id": "u1",
                "username": "alice",
                "global_name": "Alice Display",
                "friend_nick": "Bestie"
            }
        })
        .to_string();
        let Verdict::Modified(out) = harness.dispatch_incoming(&dm) else {
            panic!("expected Modified");
        };
        let parsed: Value = serde_json::from_str(&out).expect("valid json");
        assert_eq!(parsed["author"]["global_name"].as_str(), Some("Bestie"));
    }
}

#[test]
fn bounds_friend_nick_cache_prevents_poisoning_and_updates_via_cached_plugin() {
    let mut host = MockHost::for_plugin::<ShowMeYourName>();
    let mut cached = CachedPlugin::enable(ShowMeYourName::default(), &mut host).expect("enable");

    cached.with_cx(&mut host, |plugin, _cx| {
        for i in 0..(MAX_CACHE_ENTRIES + 32) {
            plugin.set_friend_nickname(&format!("u_{i:05}"), Some("nick"));
        }
        assert!(plugin.friend_nickname_count() <= MAX_CACHE_ENTRIES);
    });

    // Untrusted incoming friend_nick must not poison the local cache.
    let spoofed = json!({
        "author": { "id": "victim_id", "username": "bob", "friend_nick": "POISONED" }
    })
    .to_string();
    let _ = cached.with_cx(&mut host, |plugin, cx| {
        plugin.on_incoming_message(cx, &spoofed)
    });
    cached.with_cx(&mut host, |plugin, _cx| {
        assert_eq!(plugin.friend_nickname("victim_id"), None);
    });

    // Trusted cache entry takes priority over inline friend_nick and fallback prefers server nick.
    cached.with_cx(&mut host, |plugin, _cx| {
        plugin.set_friend_nickname("u1", Some("TrustedFriend"));
    });
    host.settings.insert(
        "friendNicknames".to_owned(),
        SettingValue::String("fallback".to_owned()),
    );
    cached.with_reloaded_cx(&mut host, |plugin, cx| {
        plugin.on_setting_changed(cx, "friendNicknames", &SettingValue::String("fallback".to_owned()));
    });
    let Verdict::Modified(fallback_out) = cached.with_cx(&mut host, |plugin, cx| {
        plugin.on_incoming_message(cx, &make_msg())
    }) else {
        panic!("expected Modified");
    };
    let fallback_msg: Value = serde_json::from_str(&fallback_out).expect("valid json");
    assert_eq!(fallback_msg["member"]["nick"], "alice (GuildAlice)");

    cached.disable(&mut host);
    assert!(host.css.is_none());

    let mut harness = TestHarness::<ShowMeYourName>::new();
    assert_eq!(harness.dispatch_incoming(&make_msg()), Verdict::Pass);
    harness.enable().expect("enable");
    assert_eq!(harness.dispatch_incoming("{bad-json"), Verdict::Pass);
    harness.disable();
    assert_eq!(harness.plugin().friend_nickname_count(), 0);
}
