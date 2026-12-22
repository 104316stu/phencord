//! Standalone component compiled strictly against frozen `wit/v2/`
//! (`phencord:plugin@0.2.0`): 29-variant `grant-v2`, 16-bit
//! `implemented-hooks`, original `menu-kind`/`rest-route`/`ui-op`/`ui-text-op`,
//! and `guest-async` WITHOUT `on-http-response`.

#![allow(unsafe_code, clippy::too_many_arguments)]

wit_bindgen::generate!({
    path: "../../../../wit/v2",
    world: "plugin-v2",
    generate_all,
});

use exports::phencord::plugin0_2_0::{
    guest_async, guest_composer, guest_menus, guest_timers, guest_ui_tap, guest_urls,
};
use phencord::plugin0_1_0::host_ui;
use phencord::plugin0_1_0::types::{Grant, HostError, PluginManifest};
use phencord::plugin0_2_0::host_rest::{self, RestRoute};
use phencord::plugin0_2_0::host_system::{self, ClientUiPolicyPatch};
use phencord::plugin0_2_0::host_ui_tap::{self, MenuKind};
use phencord::plugin0_2_0::host_urls;
use phencord::plugin0_2_0::types_v2::{GrantV2, ImplementedHooks};

struct FrozenV2Compat;

impl Guest for FrozenV2Compat {
    fn manifest_v2() -> PluginManifestV2 {
        PluginManifestV2 {
            base: PluginManifest {
                abi_version: 2,
                id: "frozenV2Compat".to_owned(),
                name: "FrozenV2Compat".to_owned(),
                version: "0.2.0".to_owned(),
                description: "Frozen @0.2.0 WIT ABI backwards-compatibility fixture".to_owned(),
                authors: vec!["Phencord Tests".to_owned()],
                tags: vec!["Developers".to_owned()],
                default_enabled: false,
                requires_restart: false,
                dependencies: vec![],
                needs: vec![Grant::Gateway, Grant::IncomingMessage, Grant::DynamicTheme],
                settings: vec![],
            },
            needs_v2: vec![
                GrantV2::OpenUrl,
                GrantV2::ContextMenus,
                GrantV2::DiscordRestRead,
                GrantV2::DiscordStoreRead,
                GrantV2::ClientUiPolicy,
                GrantV2::Timers,
            ],
            gateway_events: vec!["USER_UPDATE".to_owned()],
            hooks: ImplementedHooks::GATEWAY_EVENT
                | ImplementedHooks::INCOMING_MESSAGE
                | ImplementedHooks::URL_EVAL
                | ImplementedHooks::MENU_CONTRIBUTOR
                | ImplementedHooks::ASYNC_CALLBACKS
                | ImplementedHooks::TIMER_CALLBACK,
        }
    }

    fn enable() -> Result<(), String> {
        host_urls::set_url_intercept_enabled(true).map_err(|e| format!("{e:?}"))?;
        host_ui_tap::register_menu_contributor(&[MenuKind::Message])
            .map_err(|e| format!("{e:?}"))?;
        host_system::set_client_ui_policy(&ClientUiPolicyPatch::NoMosaic(true))
            .map_err(|e| format!("{e:?}"))?;
        host_system::set_timer(1_000, true).map_err(|e| format!("{e:?}"))?;
        Ok(())
    }

    fn disable() {
        let _ = host_urls::set_url_intercept_enabled(false);
        let _ = host_ui_tap::unregister_menu_contributors();
        let _ = host_system::set_client_ui_policy(&ClientUiPolicyPatch::NoMosaic(false));
    }

    fn on_setting_changed(_key: String, _value: SettingValue) {
        let _ = host_rest::store_read(&[host_rest::StoreQuery::GuildList]);
    }

    fn on_gateway_event(event: GatewayEvent) {
        if event.name == "USER_UPDATE" {
            let res = host_rest::rest_send(&RestRoute::GetAuthSessions);
            let _ = host_ui::set_css(&format!("/* frozen_rest_req:{res:?} */"));
        }
    }

    fn on_outgoing_message(_payload_json: String) -> Verdict {
        Verdict::Pass
    }

    fn on_edit_message(_content: String) -> Verdict {
        Verdict::Pass
    }

    fn on_incoming_message(payload_json: String) -> Verdict {
        if payload_json.contains("frozen-ping") {
            Verdict::Modified(payload_json.replace("frozen-ping", "frozen-pong"))
        } else {
            Verdict::Pass
        }
    }

    fn on_voice_event(_event: VoiceEvent) -> VoiceDecision {
        VoiceDecision::Pass
    }

    fn on_ui_action(_action: UiActionEvent) {}
    fn on_tick(_now_ms: u64) {}
}

impl guest_urls::Guest for FrozenV2Compat {
    fn evaluate_open_url(req: guest_urls::OpenUrlRequest) -> guest_urls::UrlVerdict {
        if req.url == "https://frozen.example/old" {
            guest_urls::UrlVerdict::Rewrite("https://frozen.example/new".to_owned())
        } else {
            guest_urls::UrlVerdict::Pass
        }
    }
}

impl guest_ui_tap::Guest for FrozenV2Compat {
    fn on_ui(_node: guest_ui_tap::UiNodeSnapshot) -> Vec<guest_ui_tap::UiOp> {
        Vec::new()
    }
    fn on_ui_text(_snap: guest_ui_tap::UiTextSnapshot) -> Vec<guest_ui_tap::UiTextOp> {
        Vec::new()
    }
    fn on_ui_mouse_action(_ev: guest_ui_tap::UiMouseEvent) -> guest_ui_tap::UiMouseVerdict {
        guest_ui_tap::UiMouseVerdict {
            stop_propagation: false,
        }
    }
}

impl guest_menus::Guest for FrozenV2Compat {
    fn build_menu_items(target: guest_menus::MenuTarget) -> Vec<guest_menus::DynamicMenuItem> {
        if matches!(target.kind, MenuKind::Message) && target.message_id.is_some() {
            vec![guest_menus::DynamicMenuItem {
                item_id: "frozen-item".to_owned(),
                label: "Frozen Action".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            }]
        } else {
            Vec::new()
        }
    }

    fn on_menu_click(item_id: String, target: guest_menus::MenuTarget) {
        let _ = host_ui::set_css(&format!("/* frozen_menu:{item_id}:{:?} */", target.kind));
    }
}

impl guest_composer::Guest for FrozenV2Compat {
    fn on_picker_send(_ev: guest_composer::PickerSendEvent) -> guest_composer::PickerVerdict {
        guest_composer::PickerVerdict::Pass
    }
    fn rewrite_upload_filename(_original_name: String) -> Option<String> {
        None
    }
}

impl guest_async::Guest for FrozenV2Compat {
    fn on_rest_response(req_id: u64, res: Result<guest_async::RestResponse, HostError>) {
        match res {
            Ok(resp) => {
                let _ = host_ui::set_css(&format!(
                    "/* frozen_rest_resp:{req_id}:{}:{} */",
                    resp.status_code, resp.body_json
                ));
            }
            Err(err) => {
                let _ = host_ui::set_css(&format!("/* frozen_rest_resp:{req_id}:err:{err:?} */"));
            }
        }
    }
    fn on_rest_intercept(_ev: guest_async::RestInterceptEvent) -> Verdict {
        Verdict::Pass
    }
    fn on_attachment_response(
        _req_id: u64,
        _res: Result<guest_async::AttachmentPayload, HostError>,
    ) {
    }
    fn on_store_response(
        req_id: u64,
        res: Result<Vec<guest_async::StoreSnapshotEntry>, HostError>,
    ) {
        let entries = res.unwrap_or_default();
        let bytes = entries.iter().filter_map(|e| e.snapshot_json.as_deref()).flat_map(str::bytes);
        let sum = bytes.fold(0u64, |sum, byte| core::hint::black_box(sum + u64::from(byte)));
        let _ = host_ui::set_css(&format!("/* frozen_store:{req_id}:{sum} */"));
    }
    fn on_composer_text(_req_id: u64, _text: Option<String>) {}
    fn on_visible_channel(_req_id: u64, _channel_id: Option<String>) {}
}

impl guest_timers::Guest for FrozenV2Compat {
    fn on_timer(timer_id: u64, now_ms: u64) {
        let _ = host_ui::set_css(&format!("/* frozen_timer:{timer_id}:{now_ms} */"));
    }
}

export!(FrozenV2Compat);
