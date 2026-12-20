//! Compiled ABI v2 fixture verifying Wave 3a HTTP fetch, keybinds, policies,
//! `BUDGET_V2_ATTACHMENT` fuel headroom, and incoming `Verdict::Block` (`D-M3`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    AttachmentPayload, ChordKey, Cx, CxV2, GatewayEvent, HostError, HttpMethod, HttpRequest,
    HttpResponseEvent, KeyChord, KeyModifiers, KeybindEvent, Plugin, PluginError, PluginManifest,
    PluginManifestV2, PluginV2, Settings, Verdict,
};

const TEST_CH: &str = "123456789012345678";
const TEST_MSG: &str = "234567890123456789";

#[derive(Debug, Default, Settings)]
pub struct Wave3aSettings {}

#[phencord_sdk::plugin_v2(
    id = "wave3aPluginV2",
    name = "Wave3aPluginV2",
    description = "Wave 3a ABI v2 E2E test fixture",
    authors = ["Phencord Tests"],
    tags = ["Developers"],
    default_enabled = false,
    needs = [Gateway, DynamicTheme, IncomingMessage],
    needs_v2 = [
        HttpFetch,
        AttachmentFetch,
        MessageActions,
        Keybind,
        ClientPolicy,
    ],
    gateway_events = ["USER_UPDATE", "GUILD_MEMBER_ADD"],
    hooks = [
        GatewayEvent,
        IncomingMessage,
        AsyncCallbacks,
        HttpResponse,
        Keybind,
    ]
)]
#[derive(Debug, Default)]
pub struct Wave3aPluginV2 {}

impl Plugin for Wave3aPluginV2 {
    type Settings = Wave3aSettings;

    fn manifest() -> PluginManifest {
        Self::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Err(PluginError::new("must invoke enable_v2, not v1 enable"))
    }
}

fn burn_attachment_budget_work() -> u64 {
    // Runs non-trivial compute (well past BUDGET_UI_FRAME) while staying safely
    // below the 300 ms epoch deadline even in unoptimized debug Pulley64 under CI load.
    let mut acc = 1u64;
    for i in 0..25_000u64 {
        let x = core::hint::black_box(i);
        acc = acc
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(x.rotate_left(7) ^ x.wrapping_add(1));
    }
    acc
}

impl PluginV2 for Wave3aPluginV2 {
    fn manifest_v2() -> PluginManifestV2 {
        Self::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.policy().set_client_ui_policy(0b1010, Some(250), Some(2))?;
        cx.policy().set_oneko_config(true, 42.0)?;
        let denied_alt_f4 = matches!(
            cx.keybinds().set_keybinds(&[KeyChord {
                key: ChordKey::F4,
                modifiers: KeyModifiers::ALT,
            }]),
            Err(HostError::InvalidArgument)
        );
        if !denied_alt_f4 {
            return Err(PluginError::new("Alt+F4 must be rejected by keybind allowlist"));
        }
        cx.keybinds().set_keybinds(&[KeyChord {
            key: ChordKey::ArrowUp,
            modifiers: KeyModifiers::CTRL | KeyModifiers::SHIFT,
        }])?;
        Ok(())
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &GatewayEvent) {
        match ev.name.as_str() {
            "USER_UPDATE" => {
                let req = HttpRequest {
                    method: HttpMethod::Get,
                    url: "https://pronoundb.org/api/v2/lookup".to_owned(),
                    headers: Vec::new(),
                    body: None,
                    timeout_ms: Some(5_000),
                };
                let http_res = cx.http().http_fetch(&req);
                let bad_url = cx.http().http_fetch(&HttpRequest {
                    method: HttpMethod::Get,
                    url: "https://discord.com/api/v9/users/@me".to_owned(),
                    headers: Vec::new(),
                    body: None,
                    timeout_ms: None,
                });
                let read_denied = matches!(
                    cx.actions().mark_channel_read(TEST_CH),
                    Err(HostError::PermissionDenied)
                );
                let dl_denied = matches!(
                    cx.actions().save_bytes_to_downloads("x.gif", &[1, 2, 3]),
                    Err(HostError::PermissionDenied)
                );
                let _ = cx.ui().set_css(&format!(
                    "/* http:{http_res:?}:bad={}:rd={read_denied}:dl={dl_denied} */",
                    bad_url.is_err()
                ));
            }
            "GUILD_MEMBER_ADD" => {
                let req_id = cx
                    .rest()
                    .fetch_attachment("https://cdn.discordapp.com/attachments/1/2/pet.png")
                    .unwrap_or(0);
                let _ = cx.ui().set_css(&format!("/* attach_req:{req_id} */"));
            }
            _ => {}
        }
    }

    fn on_incoming_message_v2(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if payload_json.contains("blocked_author") {
            Verdict::Block
        } else {
            Verdict::Pass
        }
    }

    fn on_http_response(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &HttpResponseEvent) {
        let acc = burn_attachment_budget_work();
        let _ = cx.ui().set_css(&format!(
            "/* http_resp:{}:{}:{}:{} */",
            ev.req_id,
            ev.status,
            ev.body.len(),
            acc & 0xff
        ));
    }

    fn on_attachment_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&AttachmentPayload, HostError>,
    ) {
        let acc = burn_attachment_budget_work();
        let len = res.map(|p| p.bytes.len()).unwrap_or(0);
        let _ = cx
            .ui()
            .set_css(&format!("/* attach_resp:{req_id}:{len}:{} */", acc & 0xff));
    }

    fn on_keybind(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &KeybindEvent) {
        let del = cx.actions().delete_message(TEST_CH, TEST_MSG, ev.gesture_token);
        let _ = cx.ui().set_css(&format!(
            "/* keybind:{:?}:{}:{del:?} */",
            ev.chord.key, ev.gesture_token
        ));
    }
}
