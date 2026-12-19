//! Minimal slim `plugin-v2-urls` component testing slim-world loading and pre-verify calls.

#![allow(unsafe_code, clippy::too_many_arguments)]

wit_bindgen::generate!({
    path: "../../../../wit/v2",
    world: "plugin-v2-urls",
    generate_all,
});

use exports::phencord::plugin0_2_0::guest_urls;
use phencord::plugin0_1_0::types::{Grant, HostError, PluginManifest};
use phencord::plugin0_2_0::host_urls;
use phencord::plugin0_2_0::types_v2::{GrantV2, ImplementedHooks};

struct SlimUrlsPlugin;

impl Guest for SlimUrlsPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        // Attempt a granted-in-manifest import BEFORE verification completes: MUST be denied!
        let denied = matches!(
            host_urls::set_url_intercept_enabled(true),
            Err(HostError::PermissionDenied)
        );
        assert!(denied, "pre-verification host call must return PermissionDenied");
        PluginManifestV2 {
            base: PluginManifest {
                abi_version: 2,
                id: "slimUrlsV2".to_owned(),
                name: "SlimUrlsV2".to_owned(),
                version: "0.1.0".to_owned(),
                description: "Slim plugin-v2-urls fixture".to_owned(),
                authors: vec!["Phencord Tests".to_owned()],
                tags: vec!["Utility".to_owned()],
                default_enabled: false,
                requires_restart: false,
                dependencies: vec![],
                needs: vec![Grant::DynamicTheme],
                settings: vec![],
            },
            needs_v2: vec![GrantV2::OpenUrl],
            gateway_events: vec![],
            hooks: ImplementedHooks::URL_EVAL,
        }
    }

    fn enable() -> Result<(), String> {
        host_urls::set_url_intercept_enabled(true).map_err(|e| format!("{e:?}"))
    }

    fn disable() {
        let _ = host_urls::set_url_intercept_enabled(false);
    }

    fn on_setting_changed(_key: String, _value: SettingValue) {}
    fn on_gateway_event(_event: GatewayEvent) {}
    fn on_outgoing_message(_payload_json: String) -> Verdict {
        Verdict::Pass
    }
    fn on_edit_message(_content: String) -> Verdict {
        Verdict::Pass
    }
    fn on_incoming_message(_payload_json: String) -> Verdict {
        Verdict::Pass
    }
    fn on_voice_event(_event: VoiceEvent) -> VoiceDecision {
        VoiceDecision::Pass
    }
    fn on_ui_action(_action: UiActionEvent) {}
    fn on_tick(_now_ms: u64) {}
}

impl guest_urls::Guest for SlimUrlsPlugin {
    fn evaluate_open_url(req: guest_urls::OpenUrlRequest) -> guest_urls::UrlVerdict {
        if req.url == "https://rewrite.example/" {
            guest_urls::UrlVerdict::Rewrite("https://clean.example/".to_owned())
        } else {
            guest_urls::UrlVerdict::Pass
        }
    }
}

export!(SlimUrlsPlugin);
