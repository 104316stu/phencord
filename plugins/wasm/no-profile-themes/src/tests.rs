//! Unit tests for `noProfileThemes`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{
    Grant, GrantV2, ImplementedHooks, RestInterceptClass, RestInterceptEvent, Verdict,
};

use crate::{NoProfileThemesPlugin, NO_PROFILE_THEMES_CSS, POLICY_NO_PROFILE_THEMES};

const SELF_ID: &str = "100000000000000001";
const OTHER_ID: &str = "200000000000000002";

fn profile_ev(uid: &str, theme_colors: &str, status: u16) -> RestInterceptEvent {
    RestInterceptEvent {
        class: RestInterceptClass::UserProfile,
        status_code: status,
        channel_id: None,
        guild_id: None,
        body_json: format!(
            r#"{{"user":{{"id":"{uid}"}},"user_profile":{{"theme_colors":{theme_colors}}}}}"#
        ),
    }
}

#[test]
fn manifest_matches_catalog_and_grants() {
    let m = NoProfileThemesPlugin::manifest_v2();
    assert_eq!(m.base.id, "noProfileThemes");
    assert_eq!(m.base.name, "NoProfileThemes");
    assert_eq!(
        m.base.description,
        "Completely removes Nitro profile themes from everyone but yourself"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Appearance"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert!(m.base.settings.is_empty());
    assert_eq!(m.base.needs, vec![Grant::DynamicTheme, Grant::Gateway]);
    assert_eq!(
        m.needs_v2,
        vec![GrantV2::ClientPolicy, GrantV2::DiscordRestIntercept]
    );
    assert_eq!(m.hooks, ImplementedHooks::ASYNC_CALLBACKS);
    assert_eq!(POLICY_NO_PROFILE_THEMES, 1 << 7);
}

#[test]
fn tracks_only_foreign_themed_profiles_and_clears_on_disable() {
    let mut h = TestHarnessV2::<NoProfileThemesPlugin>::new();
    h.host_mut().v1.current_user_id = Some(SELF_ID.to_owned());
    h.enable().unwrap();
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_NO_PROFILE_THEMES, None, None))
    );
    assert_eq!(
        h.host().rest_intercept_subs,
        vec![RestInterceptClass::UserProfile]
    );
    assert!(h
        .host()
        .v1
        .css
        .as_deref()
        .unwrap()
        .starts_with(NO_PROFILE_THEMES_CSS));

    // Own themed profile is excluded.
    assert_eq!(
        h.dispatch_rest_intercept(&profile_ev(SELF_ID, "[111,222]", 200)),
        Verdict::Pass
    );
    assert_eq!(h.plugin().tracked_foreign_count(), 0);

    // Foreign profile without theme colors or non-2xx status is ignored.
    assert_eq!(
        h.dispatch_rest_intercept(&profile_ev(OTHER_ID, "[]", 200)),
        Verdict::Pass
    );
    assert_eq!(
        h.dispatch_rest_intercept(&profile_ev(OTHER_ID, "[111,222]", 404)),
        Verdict::Pass
    );
    assert_eq!(h.plugin().tracked_foreign_count(), 0);

    // Foreign themed profile is tracked non-destructively (Verdict::Pass).
    assert_eq!(
        h.dispatch_rest_intercept(&profile_ev(OTHER_ID, "[16711680,255]", 200)),
        Verdict::Pass
    );
    assert!(h.plugin().is_tracked_foreign(OTHER_ID));
    assert_eq!(h.plugin().tracked_foreign_count(), 1);
    assert!(h
        .host()
        .v1
        .css
        .as_deref()
        .unwrap()
        .contains("--phencord-no-profile-themes-count: 1;"));

    // Guild member profile theme_colors also trigger tracking.
    let guild_themed = RestInterceptEvent {
        class: RestInterceptClass::UserProfile,
        status_code: 200,
        channel_id: None,
        guild_id: Some("300000000000000003".to_owned()),
        body_json: r#"{"user":{"id":"400000000000000004"},"guild_member_profile":{"theme_colors":[1,2]}}"#.to_owned(),
    };
    assert_eq!(h.dispatch_rest_intercept(&guild_themed), Verdict::Pass);
    assert!(h.plugin().is_tracked_foreign("400000000000000004"));

    h.disable();
    assert!(!h.plugin().is_active());
    assert_eq!(h.plugin().tracked_foreign_count(), 0);
    assert!(h.host().rest_intercept_subs.is_empty());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
    assert_eq!(h.host().v1.css, None);
}

#[test]
fn enable_rolls_back_policy_when_rest_intercept_grant_missing() {
    let host = MockHostV2::new(
        [Grant::DynamicTheme, Grant::Gateway],
        [GrantV2::ClientPolicy],
    );
    let mut h = TestHarnessV2::<NoProfileThemesPlugin>::with_host(host);
    assert!(h.enable().is_err());
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn handles_null_bounded_theme_colors_and_numeric_or_invalid_user_ids() {
    let mut h = TestHarnessV2::<NoProfileThemesPlugin>::new();
    h.host_mut().v1.current_user_id = Some(SELF_ID.to_owned());
    h.enable().unwrap();

    // Null theme_colors and [null] are tolerated without tracking.
    assert_eq!(
        h.dispatch_rest_intercept(&profile_ev(OTHER_ID, "null", 200)),
        Verdict::Pass
    );
    assert_eq!(
        h.dispatch_rest_intercept(&profile_ev(OTHER_ID, "[null]", 200)),
        Verdict::Pass
    );
    assert_eq!(h.plugin().tracked_foreign_count(), 0);

    // Invalid user IDs (including arrays/objects) are rejected and drained cleanly.
    for bad_id in ["123", "-1", "true", r#""bad""#, "[1,2]", r#"{"k":"v"}"#] {
        let ev = RestInterceptEvent {
            class: RestInterceptClass::UserProfile,
            status_code: 200,
            channel_id: None,
            guild_id: None,
            body_json: format!(
                r#"{{"user":{{"id":{bad_id}}},"user_profile":{{"theme_colors":[1,2]}}}}"#
            ),
        };
        assert_eq!(h.dispatch_rest_intercept(&ev), Verdict::Pass);
    }
    assert_eq!(h.plugin().tracked_foreign_count(), 0);

    // 65 nulls followed by a color stops scanning at the scan cap.
    let mut many_nulls = vec!["null"; 65];
    many_nulls.push("16711680");
    assert_eq!(
        h.dispatch_rest_intercept(&profile_ev(OTHER_ID, &format!("[{}]", many_nulls.join(",")), 200)),
        Verdict::Pass
    );
    assert_eq!(h.plugin().tracked_foreign_count(), 0);

    // Null element before a valid color still tracks the profile.
    assert_eq!(
        h.dispatch_rest_intercept(&profile_ev(OTHER_ID, "[null,16711680]", 200)),
        Verdict::Pass
    );
    assert!(h.plugin().is_tracked_foreign(OTHER_ID));

    // Large theme_colors array (> 2000) is bounded and drained cleanly, with numeric u64 user ID.
    let large_id = "500000000000000005";
    let large_colors = vec!["1"; 2001].join(",");
    let large_ev = RestInterceptEvent {
        class: RestInterceptClass::UserProfile,
        status_code: 200,
        channel_id: None,
        guild_id: None,
        body_json: format!(
            r#"{{"user":{{"id":{large_id}}},"user_profile":{{"theme_colors":[{large_colors}]}}}}"#
        ),
    };
    assert_eq!(h.dispatch_rest_intercept(&large_ev), Verdict::Pass);
    assert!(h.plugin().is_tracked_foreign(large_id));
}
