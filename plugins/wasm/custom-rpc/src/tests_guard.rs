//! Security, SSRF, config-size, and image-scheme tests for `customRPC`.

use serde_json::json;

use crate::url_guard::{is_valid_http_url, MAX_BUTTON_URL_BYTES};
use crate::{build_custom_rpc_snapshot, validate_snowflake, CustomRpcSettings};

fn base_settings() -> CustomRpcSettings {
    CustomRpcSettings {
        enable_presence: true,
        app_id: "1108588077900898414".to_owned(),
        ..CustomRpcSettings::default()
    }
}

#[test]
fn custom_rpc_config_json_fallback_timestamps_and_size_cap() {
    let settings = CustomRpcSettings {
        enable_presence: true,
        config: json!({
            "appID": 1108588077900898414u64,
            "details": "From JSON",
            "timestampMode": "3",
            "startTime": 1_700_000_000u64,
            "endTime": 1_700_000_600u64
        })
        .to_string(),
        ..CustomRpcSettings::default()
    };
    let snap = build_custom_rpc_snapshot(&settings, 0, 0, &mut Vec::new())
        .expect("valid")
        .expect("snapshot");
    assert_eq!(snap.app_id, "1108588077900898414");
    assert_eq!(snap.details.as_deref(), Some("From JSON"));
    assert_eq!(snap.start_timestamp_ms, Some(1_700_000_000_000));
    assert_eq!(snap.end_timestamp_ms, Some(1_700_000_600_000));

    let oversized = CustomRpcSettings {
        config: " ".repeat(16 * 1024 + 1),
        ..base_settings()
    };
    // Whitespace trims cleanly, whereas non-whitespace > 16 KiB is rejected.
    assert!(build_custom_rpc_snapshot(&oversized, 0, 0, &mut Vec::new()).is_ok());
    let oversized_json = CustomRpcSettings {
        config: format!("{{\"pad\":\"{}\"}}", "a".repeat(16 * 1024)),
        ..base_settings()
    };
    assert!(build_custom_rpc_snapshot(&oversized_json, 0, 0, &mut Vec::new()).is_err());

    let bad_time = CustomRpcSettings {
        timestamp_mode: "3".to_owned(),
        start_time: 200.0,
        end_time: 100.0,
        ..base_settings()
    };
    assert!(build_custom_rpc_snapshot(&bad_time, 0, 0, &mut Vec::new()).is_err());
    assert!(validate_snowflake("0").is_none());
    assert!(validate_snowflake("abc").is_none());
}

#[test]
fn custom_rpc_url_guard_blocks_all_ipv6_ipv4_bracket_and_length_bypasses() {
    assert!(is_valid_http_url("https://example.com/path"));
    assert!(is_valid_http_url("https://[2606:4700:4700::1111]/dns"));
    assert!(is_valid_http_url("https://[2606:4700:4700::1111]:443/dns"));
    assert!(is_valid_http_url("https://1.1.1.1/"));

    let overlong_label = format!("https://{}.com/", "a".repeat(64));
    let overlong_host = format!(
        "https://{}.{}.{}.{}.com/",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61)
    );
    let overlong_url = format!("https://example.com/{}", "x".repeat(MAX_BUTTON_URL_BYTES));

    for bad in [
        "http://example.com",
        "https://127.0.0.1/admin",
        "https://192.168.1.1/router",
        "https://10.0.0.1/internal",
        "https://169.254.169.254/latest",
        "https://192.0.0.1/",
        "https://192.0.2.1/",
        "https://198.18.0.1/",
        "https://198.19.255.254/",
        "https://198.51.100.1/",
        "https://203.0.113.1/",
        "https://[::]/",
        "https://[::1]/loopback",
        "https://[127.0.0.1::]/",
        "https://[1.1.1.1::]/",
        "https://[::127.0.0.1]/",
        "https://[::169.254.169.254]/",
        "https://[::ffff:127.0.0.1]/mapped",
        "https://[::ffff:7f00:1]/mapped",
        "https://[::ffff:0:127.0.0.1]/siit",
        "https://[64:ff9b::127.0.0.1]/nat64",
        "https://[64:ff9b::169.254.169.254]/nat64",
        "https://[64:ff9b:1::10.0.0.1]/nat64-local",
        "https://[2002:7f00:0001::]/6to4",
        "https://[2002:a9fe:a9fe::]/6to4",
        "https://[2001::1]/teredo",
        "https://[2001:2::1]/bench",
        "https://[2001:10::1]/orchid",
        "https://[2001:20::1]/orchid2",
        "https://[2001:db8::1]/doc",
        "https://[100::1]/discard",
        "https://[fec0::1]/site-local",
        "https://[fc00::1]/ula",
        "https://[fe80::1]/link-local",
        "https://[ff02::1]/multicast",
        "https://[fe80::1%25eth0]/zone",
        "https://[example.com]/",
        "https://[1.1.1.1]/",
        "https://localhost/admin",
        "https://intranet/",
        "https://user:pass@example.com/",
        "https://example.com/\u{202E}spoof",
        "https://2130706433/",
        "https://0177.0.0.1/",
        overlong_label.as_str(),
        overlong_host.as_str(),
        overlong_url.as_str(),
    ] {
        assert!(!is_valid_http_url(bad), "expected reject for {bad}");
    }
}

#[test]
fn custom_rpc_images_reject_non_https_schemes_and_keep_valid_assets() {
    for valid_img in [
        "rust_badge",
        "mp:external/abc/https/example.com/a.png",
        "spotify:ab67616d0000b273",
        "https://example.com/big.png",
    ] {
        let settings = CustomRpcSettings {
            image_big: valid_img.to_owned(),
            ..base_settings()
        };
        let mut notes = Vec::new();
        let snap = build_custom_rpc_snapshot(&settings, 0, 0, &mut notes)
            .expect("ok")
            .expect("snap");
        assert_eq!(
            snap.large_image_key.as_deref(),
            Some(valid_img),
            "expected valid image {valid_img}"
        );
        assert!(notes.is_empty(), "{notes:?}");
    }

    for bad_img in [
        "http://127.0.0.1/big.png",
        "http://example.com/big.png",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:image/png;base64,AAAA",
        "//evil.example/a.png",
        "https://[::127.0.0.1]/a.png",
    ] {
        let settings = CustomRpcSettings {
            image_big: bad_img.to_owned(),
            image_small: bad_img.to_owned(),
            ..base_settings()
        };
        let mut notes = Vec::new();
        let snap = build_custom_rpc_snapshot(&settings, 0, 0, &mut notes)
            .expect("ok")
            .expect("snap");
        assert!(
            snap.large_image_key.is_none() && snap.small_image_key.is_none(),
            "expected reject for {bad_img}"
        );
        assert_eq!(notes.len(), 2, "{notes:?}");
    }
}
