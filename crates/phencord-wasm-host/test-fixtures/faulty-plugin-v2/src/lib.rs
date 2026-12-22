//! Compiled ABI v2 adversarial fixture exercising CxV2 lifecycle and Section 3.6 attacks.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    ClientUiPolicyPatch, CustomRpcSnapshot, Cx, CxV2, DispatchPhase, FilenameAnonymiseMode,
    GatewayEvent, GetMessageRoute, HostError, LocalOverlayRequest, LocalOverlayTransport,
    MouseButton, MusicRpcSnapshot, OpenUrlRequest, PickerSendEvent, PickerVerdict, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, RestInterceptClass, RestInterceptEvent,
    RestResponse,
    RestRoute, RpcButton, Settings, StoreSnapshotEntry, UiBoxSpec, UiElement, UiLeafElement,
    UiMouseBinding, UiNodeSnapshot, UiOp, UiTextSpec, UploadFilenamePolicy, UrlVerdict,
    UserStatus, Verdict, AttachmentPayload, PatchMessageEmbedsRoute,
};

#[derive(Debug, Default, Settings)]
pub struct FaultyV2Settings {
    #[setting(
        label = "Mode",
        description = "Adversarial mode triggered during callbacks",
        default = "ok"
    )]
    pub mode: String,
}

#[phencord_sdk::plugin_v2(
    id = "faultyPluginV2",
    name = "FaultyPluginV2",
    description = "ABI v2 adversarial test fixture",
    authors = ["Phencord Tests"],
    tags = ["Developers"],
    default_enabled = false,
    needs = [Gateway, DynamicTheme, OutgoingMessage],
    needs_v2 = [
        OpenUrl,
        UiTapLayout,
        UploadFilename,
        PickerSend,
        DiscordRestRead,
        DiscordRestIntercept,
        AttachmentFetch,
        DiscordStoreRead,
        ComposerRead,
        Navigation,
        PresenceControl,
        ClientUiPolicy,
        InputPolicy,
        Timers,
        LocalTimezone,
        RpcIpc,
        LocalNotifier,
        ClipboardWrite,
    ],
    gateway_events = ["SESSIONS_REPLACE"],
    hooks = [
        GatewayEvent,
        OutgoingMessage,
        UrlEval,
        UiLayout,
        PickerSend,
        UploadFilename,
        AsyncCallbacks,
        TimerCallback,
    ]
)]
#[derive(Debug, Default)]
pub struct FaultyPluginV2 {
    ui_mode: String,
    url_mode: String,
    upload_mode: String,
    picker_mode: String,
}

impl Plugin for FaultyPluginV2 {
    type Settings = FaultyV2Settings;

    fn manifest() -> PluginManifest {
        Self::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Err(PluginError::new("must invoke enable_v2, not v1 enable"))
    }
}

impl PluginV2 for FaultyPluginV2 {
    fn manifest_v2() -> PluginManifestV2 {
        Self::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        // Exercises BLOCKER-1: v0.2 host imports directly inside enable_v2 via CxV2.
        cx.urls().set_url_intercept_enabled(true)?;
        cx.system()
            .set_client_ui_policy(&ClientUiPolicyPatch::NoMosaic(true))?;
        cx.presence()
            .restore_status_on_disable(Some(UserStatus::Online))?;
        cx.system().set_input_policy(Some(true), None)?;
        cx.system().set_input_policy(None, Some(false))?;
        if cx.settings().mode == "ask_in_enable" {
            cx.system().request_visible_channel()?;
        }
        let _ = cx.ui().set_css("/* v2 enabled */");
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        let _ = cx.urls().set_url_intercept_enabled(false);
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &GatewayEvent) {
        let key = if ev.name == "SESSIONS_REPLACE" && ev.payload_json != "{}" {
            ev.payload_json.as_str()
        } else {
            ev.name.as_str()
        };
        match key {
            "set_ui_too_many" => self.ui_mode = "too_many".to_owned(),
            "set_ui_nan" => self.ui_mode = "nan".to_owned(),
            "set_ui_mouse" => self.ui_mode = "mouse".to_owned(),
            "set_ui_fuel_loop" => self.ui_mode = "fuel_loop".to_owned(),
            "set_ui_ok" => self.ui_mode = "ok".to_owned(),
            "set_url_file" => self.url_mode = "file".to_owned(),
            "set_url_metadata" => self.url_mode = "metadata".to_owned(),
            "set_url_ipv4_compat" => self.url_mode = "ipv4_compat".to_owned(),
            "set_url_epic" => self.url_mode = "epic".to_owned(),
            "set_url_itmss" => self.url_mode = "itmss".to_owned(),
            "set_upload_bidi" => self.upload_mode = "bidi".to_owned(),
            "set_upload_con" => self.upload_mode = "con".to_owned(),
            "set_picker_huge" => self.picker_mode = "huge".to_owned(),
            "read_messages" => {
                let _ = cx
                    .rest()
                    .subscribe_rest_responses(&[RestInterceptClass::ChannelMessages]);
            }
            "security_probes" => run_security_probes(cx),
            "timer_probes" => run_timer_probes(cx),
            "attachment_probe" => {
                let req_id = cx
                    .rest()
                    .fetch_attachment("https://cdn.discordapp.com/attachments/1/2/a.png")
                    .unwrap_or(0);
                let _ = cx.ui().set_css(&format!("/* attach_req:{req_id} */"));
            }
            "rate_limit_probes" => run_rate_limit_probes(cx),
            "panic_trap" => panic!("v2 intentional panic"),
            "SESSIONS_REPLACE" => {
                let off = cx.system().local_utc_offset_at(1_700_000_000);
                let _ = cx
                    .ui()
                    .set_css(&format!("/* sessions_replace offset={off:?} */"));
            }
            _ => {}
        }
    }

    fn on_outgoing_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        let off = cx.system().local_utc_offset_at(0);
        if matches!(off, Ok(Some(3_600))) {
            Verdict::Modified(format!("{payload_json}|tz=3600"))
        } else {
            Verdict::Pass
        }
    }

    fn evaluate_open_url(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _req: &OpenUrlRequest,
    ) -> UrlVerdict {
        match self.url_mode.as_str() {
            "file" => UrlVerdict::Rewrite("file:///etc/passwd".to_owned()),
            "metadata" => UrlVerdict::Rewrite("https://metadata/computeMetadata/v1/".to_owned()),
            "ipv4_compat" => UrlVerdict::Rewrite("https://[::127.0.0.1]/".to_owned()),
            "epic" => UrlVerdict::Rewrite("com.epicgames.launcher://apps/fn".to_owned()),
            "itmss" => UrlVerdict::Rewrite("itmss://apps.apple.com/app/id1".to_owned()),
            _ => UrlVerdict::Pass,
        }
    }

    fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, _node: &UiNodeSnapshot) -> Vec<UiOp> {
        match self.ui_mode.as_str() {
            "too_many" => vec![UiOp::Hide; 17],
            "nan" => vec![UiOp::PushElement(UiElement::Row(UiBoxSpec {
                gap_px: Some(f32::NAN),
                padding_px: None,
                children: vec![],
            }))],
            "mouse" => vec![UiOp::AttachClick(UiMouseBinding {
                action_id: "click".to_owned(),
                button: MouseButton::Left,
                phase: DispatchPhase::Bubble,
                target_id: None,
                payload_json: None,
            })],
            "fuel_loop" => loop {
                core::hint::black_box(1u64);
            },
            "ok" => vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(
                UiTextSpec {
                    text: "ok".to_owned(),
                    color: None,
                    font_size_px: Some(12.0),
                    bold: false,
                    tooltip: None,
                },
            )))],
            _ => Vec::new(),
        }
    }

    fn on_picker_send(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _ev: &PickerSendEvent,
    ) -> PickerVerdict {
        if self.picker_mode == "huge" {
            PickerVerdict::InsertIntoComposer("x".repeat(4097))
        } else {
            PickerVerdict::Pass
        }
    }

    fn rewrite_upload_filename(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _original_name: &str,
    ) -> Option<String> {
        match self.upload_mode.as_str() {
            "bidi" => Some("../../evil\u{202E}gpj.exe".to_owned()),
            "con" => Some("CON.txt".to_owned()),
            _ => None,
        }
    }

    fn on_rest_intercept(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        let _ = cx
            .ui()
            .set_css(&format!("/* {:?}:{} */", ev.class, ev.body_json.len()));
        Verdict::Pass
    }

    fn on_rest_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        let _ = cx
            .ui()
            .set_css(&format!("/* rest:{req_id}:{} */", res.is_ok()));
    }

    fn on_attachment_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&AttachmentPayload, HostError>,
    ) {
        let tag = match res {
            Ok(p) => {
                read_all(&p.bytes);
                format!("ok:{}", p.bytes.len())
            }
            Err(e) => format!("err:{e:?}"),
        };
        let _ = cx.ui().set_css(&format!("/* attach:{req_id}:{tag} */"));
    }

    fn on_store_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        _res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
        let _ = cx.ui().set_css(&format!("/* store:{req_id} */"));
    }

    fn on_composer_text(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        text: Option<&str>,
    ) {
        let _ = cx
            .ui()
            .set_css(&format!("/* composer:{req_id}:{text:?} */"));
    }

    fn on_visible_channel(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        channel_id: Option<&str>,
    ) {
        let _ = cx
            .ui()
            .set_css(&format!("/* visch:{req_id}:{channel_id:?} */"));
    }

    fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, _now_ms: u64) {
        let _ = cx.ui().set_css(&format!("/* timer:{timer_id} */"));
    }
}

fn run_security_probes(cx: &mut CxV2<'_, FaultyV2Settings>) {
    let bad_attach = cx.rest().fetch_attachment("https://evil.example/a.png").is_err();
    let bad_port = cx
        .system()
        .send_local_overlay_notification(&LocalOverlayRequest {
            transport: LocalOverlayTransport::UdpLoopback,
            port: 80,
            payload_json: "{}".to_owned(),
        })
        .is_err();
    let huge_overlay = cx
        .system()
        .send_local_overlay_notification(&LocalOverlayRequest {
            transport: LocalOverlayTransport::WsLoopback,
            port: 42069,
            payload_json: format!(r#"{{"x":"{}"}}"#, "a".repeat(16 * 1024)),
        })
        .is_err();
    let bad_upload = cx
        .composer()
        .set_upload_filename_policy(Some(&UploadFilenamePolicy {
            mode: FilenameAnonymiseMode::Consistent,
            name_length: 16,
            consistent_name: "../../evil\u{202E}.png".to_owned(),
            anonymise_by_default: true,
        }))
        .is_err();
    let bad_sf = cx
        .rest()
        .rest_send(&RestRoute::GetMessage(GetMessageRoute {
            channel_id: "not-a-snowflake".to_owned(),
            message_id: "987654321098765432".to_owned(),
        }))
        .is_err();
    let no_write = matches!(
        cx.rest()
            .rest_send(&RestRoute::PatchMessageEmbeds(PatchMessageEmbedsRoute {
                channel_id: "123456789012345678".to_owned(),
                message_id: "987654321098765432".to_owned(),
                suppress_embeds: true,
            })),
        Err(HostError::PermissionDenied)
    );
    let bad_music = cx
        .system()
        .update_music_rpc(Some(&MusicRpcSnapshot {
            provider: "lb".to_owned(),
            username: "u".to_owned(),
            api_base: Some("http://169.254.169.254/latest".to_owned()),
            api_key: None,
            share_username: false,
            clickable_links: false,
            status_display_type: 0,
            name_format: 0,
            missing_art: 0,
            show_logo: false,
            show_album_cover: false,
            app_name: "Music".to_owned(),
            activity_type: 2,
            hide_when_paused: false,
            show_timestamps: false,
            use_listening_status: true,
        }))
        .is_err();
    let bad_rpc_btn = cx
        .system()
        .update_custom_rpc(Some(&CustomRpcSnapshot {
            app_id: "1".to_owned(),
            app_name: "App".to_owned(),
            activity_type: 0,
            details: None,
            state: None,
            large_image_key: None,
            large_image_text: None,
            small_image_key: None,
            small_image_text: None,
            start_timestamp_ms: None,
            end_timestamp_ms: None,
            buttons: vec![RpcButton {
                label: "bad".to_owned(),
                url: "javascript:alert(1)".to_owned(),
            }],
        }))
        .is_err();
    let _ = cx.ui().set_css(&format!(
        "/* sec:attach={bad_attach}:port={bad_port}:ov={huge_overlay}:up={bad_upload}:sf={bad_sf}:wr={no_write}:mus={bad_music}:btn={bad_rpc_btn} */"
    ));
}

/// Takes about half as long as to parse JSON of that size.
fn read_all(bytes: &[u8]) {
    for _ in 0..4 {
        for byte in bytes {
            core::hint::black_box(*byte);
        }
    }
}

fn run_timer_probes(cx: &mut CxV2<'_, FaultyV2Settings>) {
    let fast = matches!(cx.system().set_timer(999, false), Err(HostError::InvalidArgument));
    let mut ids = Vec::new();
    for _ in 0..4 {
        if let Ok(id) = cx.system().set_timer(1_000, false) {
            ids.push(id);
        }
    }
    let fifth = matches!(cx.system().set_timer(1_000, false), Err(HostError::LimitExceeded));
    let _ = cx
        .ui()
        .set_css(&format!("/* timers:fast={fast}:n={}:fifth={fifth}:first={} */", ids.len(), ids.first().copied().unwrap_or(0)));
}

fn run_rate_limit_probes(cx: &mut CxV2<'_, FaultyV2Settings>) {
    let mut denied = false;
    for _ in 0..12 {
        if matches!(cx.system().copy_text("x"), Err(HostError::LimitExceeded)) {
            denied = true;
            break;
        }
    }
    let _ = cx.ui().set_css(&format!("/* ratelimit:copy={denied} */"));
}
