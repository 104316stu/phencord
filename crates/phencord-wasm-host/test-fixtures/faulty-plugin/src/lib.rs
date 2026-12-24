//! Adversarial sandbox test fixture exercising traps, limits, and grant denials.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, GatewayEvent, HostError, Plugin, PluginError, PluginManifest, SettingValue, Settings,
    Verdict,
};

const CSS_OK_MARKER: &str = "/* faulty */";
const OOM_ALLOC_BYTES: usize = 32 * 1024 * 1024;
const STACK_FRAME_BYTES: usize = 1024;

#[derive(Debug, Default, Settings)]
pub struct FaultySettings {
    #[setting(
        label = "Mode",
        description = "Adversarial mode triggered during enable, gateway events or its own change",
        default = "ok"
    )]
    pub mode: String,
}

#[phencord_sdk::plugin(
    id = "faultyPlugin",
    name = "FaultyPlugin",
    description = "Adversarial sandbox test fixture",
    authors = ["Phencord Tests"],
    tags = ["Developers"],
    default_enabled = false,
    needs = [Gateway, DynamicTheme, OutgoingMessage, EditMessage]
)]
#[derive(Debug, Default)]
pub struct FaultyPlugin;

impl Plugin for FaultyPlugin {
    type Settings = FaultySettings;

    fn manifest() -> PluginManifest {
        Self::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        match cx.settings().mode.as_str() {
            "bad_enable" => Err(PluginError::new("enable refused")),
            "panic_enable" => panic!("boom in enable"),
            _ => {
                // Register CSS via granted DynamicTheme so host cleanup on trap is observable.
                let _ = cx.ui().set_css(CSS_OK_MARKER);
                Ok(())
            }
        }
    }

    fn on_setting_changed(
        &mut self,
        _cx: &mut Cx<'_, Self::Settings>,
        _key: &str,
        value: &SettingValue,
    ) {
        if *value == SettingValue::String("panic_change".to_owned()) {
            panic!("boom in a changed setting");
        }
    }

    fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
        let mode = match event.name.as_str() {
            "ok" | "infinite_loop" | "oom_bomb" | "stack_overflow" | "panic_trap"
            | "ungranted_calls" => event.name.as_str(),
            _ => cx.settings().mode.as_str(),
        };

        match mode {
            "infinite_loop" => loop {
                core::hint::black_box(1u32);
            },
            "oom_bomb" => {
                let mut buf = vec![1u8; OOM_ALLOC_BYTES];
                core::hint::black_box(buf.as_mut_ptr());
                core::hint::black_box(buf.len());
            }
            "stack_overflow" => {
                core::hint::black_box(recurse_a(1));
            }
            "panic_trap" => panic!("boom in callback"),
            "ungranted_calls" => report_ungranted_calls(cx),
            _ => {}
        }
    }

    fn on_outgoing_message(
        &mut self,
        _cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        read_all(payload_json.as_bytes());
        Verdict::Pass
    }

    fn on_edit_message(&mut self, _cx: &mut Cx<'_, Self::Settings>, content: &str) -> Verdict {
        read_all(content.as_bytes());
        Verdict::Pass
    }
}

/// Takes about half as long as to parse JSON of that size.
fn read_all(bytes: &[u8]) {
    for _ in 0..4 {
        for byte in bytes {
            core::hint::black_box(*byte);
        }
    }
}

fn report_ungranted_calls(cx: &mut Cx<'_, FaultySettings>) {
    let narrator_denied = matches!(cx.voice().narrator_stop(), Err(HostError::PermissionDenied));
    let store_denied = matches!(cx.store().set("k", "v"), Err(HostError::PermissionDenied));
    let toast_denied = matches!(cx.ui().show_toast("t", "b"), Err(HostError::PermissionDenied));
    let time_denied = matches!(cx.time().now_ms(), Err(HostError::PermissionDenied));
    let css = format!(
        "/* faulty ungranted: narrator_denied={narrator_denied} store_denied={store_denied} \
         toast_denied={toast_denied} time_denied={time_denied} */"
    );
    let _ = cx.ui().set_css(&css);
}

#[inline(never)]
fn recurse_a(n: u64) -> u64 {
    let buf = core::hint::black_box([n as u8; STACK_FRAME_BYTES]);
    core::hint::black_box(recurse_b(n.wrapping_add(u64::from(buf[0])))).wrapping_add(1)
}

#[inline(never)]
fn recurse_b(n: u64) -> u64 {
    let buf = core::hint::black_box([n as u8; STACK_FRAME_BYTES]);
    core::hint::black_box(recurse_a(n.wrapping_add(u64::from(buf[0])))).wrapping_add(1)
}
