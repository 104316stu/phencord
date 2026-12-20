//! Compiled ABI v2 fixture holding ONLY `GrantV2::MessageActions` to verify
//! `on-rest-response` delivery and `in_flight_requests` slot release.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, GatewayEvent, HostError, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, RestResponse, Settings,
};

const TEST_CH: &str = "123456789012345678";
const TEST_DL_URL: &str = "https://cdn.discordapp.com/attachments/1/2/a.png";

#[derive(Debug, Default, Settings)]
pub struct Wave3aMsgOnlySettings {}

#[phencord_sdk::plugin_v2(
    id = "wave3aMsgOnlyV2",
    name = "Wave3aMsgOnlyV2",
    description = "Wave 3a MessageActions-only on-rest-response E2E fixture",
    authors = ["Phencord Tests"],
    tags = ["Developers"],
    default_enabled = false,
    needs = [Gateway, DynamicTheme],
    needs_v2 = [MessageActions],
    gateway_events = ["MESSAGE_CREATE", "VOICE_STATE_UPDATE"],
    hooks = [GatewayEvent, AsyncCallbacks]
)]
#[derive(Debug, Default)]
pub struct Wave3aMsgOnlyV2 {}

impl Plugin for Wave3aMsgOnlyV2 {
    type Settings = Wave3aMsgOnlySettings;

    fn manifest() -> PluginManifest {
        Self::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Err(PluginError::new("must invoke enable_v2, not v1 enable"))
    }
}

impl PluginV2 for Wave3aMsgOnlyV2 {
    fn manifest_v2() -> PluginManifestV2 {
        Self::manifest_v2()
    }

    fn enable_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &GatewayEvent) {
        match ev.name.as_str() {
            "MESSAGE_CREATE" => {
                let res = cx.actions().send_message(TEST_CH, "ping", None, None);
                let _ = cx.ui().set_css(&format!("/* send:{res:?} */"));
            }
            "VOICE_STATE_UPDATE" => {
                let res = cx
                    .actions()
                    .save_attachment_to_downloads(TEST_DL_URL, Some("a.png"));
                let _ = cx.ui().set_css(&format!("/* dl:{res:?} */"));
            }
            _ => {}
        }
    }

    fn on_rest_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        let css = match res {
            Ok(resp) => format!("/* rest_resp:{req_id}:ok:{} */", resp.status_code),
            Err(err) => format!("/* rest_resp:{req_id}:err:{err:?} */"),
        };
        let _ = cx.ui().set_css(&css);
    }
}
