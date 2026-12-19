//! Unit tests for `PlainFolderIcon` UI-tap rendering, protobuf folder colors, and ancestors.

#![forbid(unsafe_code)]

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks,
    Plugin, PluginV2, SettingReader, UiAncestorInfo, UiColor, UiElement, UiIconSpec,
    UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget,
};
use serde_json::json;

use crate::{plain_folder_icon_element, plain_folder_targets, PlainFolderIcon, BLOB_MASK_ID};

struct TestHostV2 {
    inner: MockHost,
    ui_targets: Vec<UiTarget>,
}

impl TestHostV2 {
    fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<PlainFolderIcon>(),
            ui_targets: Vec::new(),
        }
    }
}

impl SettingReader for TestHostV2 {
    fn get_bool(&self, k: &str) -> Option<bool> {
        self.inner.get_bool(k)
    }
    fn get_string(&self, k: &str) -> Option<String> {
        self.inner.get_string(k)
    }
    fn get_number(&self, k: &str) -> Option<f64> {
        self.inner.get_number(k)
    }
}

impl HostApi for TestHostV2 {
    fn log(&mut self, l: phencord_sdk::LogLevel, m: &str) {
        self.inner.log(l, m);
    }
    fn now_ms(&mut self) -> Result<u64, HostError> {
        self.inner.now_ms()
    }
    fn unix_ms(&mut self) -> Result<u64, HostError> {
        self.inner.unix_ms()
    }
    fn store_get(&mut self, k: &str) -> Result<Option<String>, HostError> {
        self.inner.store_get(k)
    }
    fn store_set(&mut self, k: &str, v: &str) -> Result<(), HostError> {
        self.inner.store_set(k, v)
    }
    fn store_remove(&mut self, k: &str) -> Result<(), HostError> {
        self.inner.store_remove(k)
    }
    fn store_clear(&mut self) -> Result<(), HostError> {
        self.inner.store_clear()
    }
    fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.current_user_id()
    }
    fn is_own_account(&mut self, u: &str) -> Result<bool, HostError> {
        self.inner.is_own_account(u)
    }
    fn is_foreign_user(&mut self, u: &str) -> Result<bool, HostError> {
        self.inner.is_foreign_user(u)
    }
    fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_channel_id()
    }
    fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_guild_id()
    }
    fn emit_local_notice(&mut self, c: &str, b: &str) -> Result<(), HostError> {
        self.inner.emit_local_notice(c, b)
    }
    fn set_call_idle_policy(&mut self, d: bool, a: bool) -> Result<(), HostError> {
        self.inner.set_call_idle_policy(d, a)
    }
    fn set_notification_volume_scale(&mut self, s: Option<f32>) -> Result<(), HostError> {
        self.inner.set_notification_volume_scale(s)
    }
    fn set_volume_boost(&mut self, m: Option<f64>) -> Result<(), HostError> {
        self.inner.set_volume_boost(m)
    }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
        self.inner.os_double_click_ms()
    }
    fn request_streamer_mode(&mut self, e: bool) -> Result<(), HostError> {
        self.inner.request_streamer_mode(e)
    }
    fn narrator_speak(&mut self, u: &phencord_sdk::NarratorUtterance) -> Result<(), HostError> {
        self.inner.narrator_speak(u)
    }
    fn narrator_stop(&mut self) -> Result<(), HostError> {
        self.inner.narrator_stop()
    }
    fn show_toast(&mut self, t: &str, b: &str) -> Result<(), HostError> {
        self.inner.show_toast(t, b)
    }
    fn upsert_badge(&mut self, b: &phencord_sdk::UiBadge) -> Result<(), HostError> {
        self.inner.upsert_badge(b)
    }
    fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_badge(id)
    }
    fn upsert_panel_item(&mut self, i: &phencord_sdk::UiPanelItem) -> Result<(), HostError> {
        self.inner.upsert_panel_item(i)
    }
    fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_panel_item(id)
    }
    fn register_menu_item(&mut self, i: &phencord_sdk::UiMenuItem) -> Result<(), HostError> {
        self.inner.register_menu_item(i)
    }
    fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.unregister_menu_item(id)
    }
    fn set_css(&mut self, css: &str) -> Result<(), HostError> {
        self.inner.set_css(css)
    }
    fn clear_css(&mut self) -> Result<(), HostError> {
        self.inner.clear_css()
    }
    fn set_semantic_tokens(&mut self, t: &[phencord_sdk::ThemeToken]) -> Result<(), HostError> {
        self.inner.set_semantic_tokens(t)
    }
    fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
        self.inner.clear_semantic_tokens()
    }
    fn request_refresh(&mut self) -> Result<(), HostError> {
        self.inner.request_refresh()
    }
}

impl HostApiV2 for TestHostV2 {
    fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
        self.ui_targets = targets.to_vec();
        Ok(())
    }
}

fn pb_varint(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (n & 0x7F) as u8;
        n >>= 7;
        if n != 0 {
            out.push(byte | 0x80);
        } else {
            out.push(byte);
            break;
        }
    }
}

fn pb_var(field: u64, n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    pb_varint(field << 3, &mut out);
    pb_varint(n, &mut out);
    out
}

fn pb_len(field: u64, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    pb_varint((field << 3) | 2, &mut out);
    pb_varint(body.len() as u64, &mut out);
    out.extend_from_slice(body);
    out
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn encode_preloaded_folders(folders: &[(Option<u64>, Option<&str>, Option<u32>)]) -> String {
    let mut folders_msg = Vec::new();
    for &(fid, name, color) in folders {
        let mut entry = pb_len(1, &120_000_000_000_000_001u64.to_le_bytes());
        if let Some(id) = fid {
            entry.extend_from_slice(&pb_len(2, &pb_var(1, id)));
        }
        if let Some(label) = name {
            entry.extend_from_slice(&pb_len(3, &pb_len(1, label.as_bytes())));
        }
        if let Some(rgb) = color {
            entry.extend_from_slice(&pb_len(4, &pb_var(1, u64::from(rgb))));
        }
        folders_msg.extend_from_slice(&pb_len(1, &entry));
    }
    let mut root = pb_len(1, &pb_var(1, 20));
    root.extend_from_slice(&pb_len(14, &folders_msg));
    encode_base64(&root)
}

fn node_snap(
    child_count: u32,
    background_rgba: Option<u32>,
    ancestors: Vec<UiAncestorInfo>,
) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: Some(BLOB_MASK_ID.to_owned()),
        id_number: None,
        automation_id: None,
        label: None,
        child_count,
        background_rgba,
        view_id: None,
        nearest_id: None,
        ancestors,
    }
}

#[test]
fn spec_uses_ui_tap_and_gateway_without_restart() {
    let m = <PlainFolderIcon as PluginV2>::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "plainFolderIcon");
    assert!(!m.base.requires_restart);
    assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::DynamicTheme]);
    assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout]);
    assert_eq!(
        m.hooks,
        ImplementedHooks::GATEWAY_EVENT | ImplementedHooks::UI_LAYOUT
    );
    assert_eq!(
        m.gateway_events,
        vec!["READY", "USER_SETTINGS_PROTO_UPDATE"]
    );
    assert_eq!(
        plain_folder_targets(),
        vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            BLOB_MASK_ID.to_owned()
        ))]
    );
}

#[test]
fn builds_non_interactive_folder_icon_with_optional_tint() {
    assert_eq!(
        plain_folder_icon_element(None),
        UiElement::Leaf(UiLeafElement::Icon(UiIconSpec {
            icon_name: "Folder".to_owned(),
            size_px: Some(24.0),
            color: Some(UiColor::SemanticToken("normal".to_owned())),
            tooltip: None,
        }))
    );
    assert_eq!(
        plain_folder_icon_element(Some(0)),
        UiElement::Leaf(UiLeafElement::Icon(UiIconSpec {
            icon_name: "Folder".to_owned(),
            size_px: Some(24.0),
            color: Some(UiColor::SemanticToken("normal".to_owned())),
            tooltip: None,
        }))
    );
    assert_eq!(
        plain_folder_icon_element(Some(0x57F287)),
        UiElement::Leaf(UiLeafElement::Icon(UiIconSpec {
            icon_name: "Folder".to_owned(),
            size_px: Some(24.0),
            color: Some(UiColor::Rgba(0x57F2_87FF)),
            tooltip: None,
        }))
    );
}

#[test]
fn replaces_closed_mini_grid_preserves_bg_and_skips_non_folders_and_expanded() {
    let mut host = TestHostV2::new();
    let mut plugin = PlainFolderIcon::default();
    let mut cx2 = CxV2::new(&mut host);
    plugin.apply_enable(&mut cx2).unwrap();
    assert_eq!(host.ui_targets.len(), 1);
    assert!(host.inner.css.is_some());

    let proto = encode_preloaded_folders(&[
        (None, None, None),
        (Some(777), Some("Lab Folder"), Some(0x57F287)),
    ]);
    let mut cx = Cx::new(&mut host);
    plugin.on_gateway_event(
        &mut cx,
        &GatewayEvent {
            name: "READY".to_owned(),
            payload_json: json!({ "user_settings_proto": proto }).to_string(),
            current_user_id: None,
        },
    );
    assert_eq!(host.inner.refresh_requests, 1);

    let folder_anc = vec![UiAncestorInfo {
        id_name: Some("folder".to_owned()),
        id_number: Some(777),
        automation_id: None,
        label: None,
    }];
    let ops = {
        let mut cx2 = CxV2::new(&mut host);
        plugin.on_ui(&mut cx2, &node_snap(3, None, folder_anc.clone()))
    };
    assert_eq!(
        ops,
        vec![
            UiOp::PushElement(plain_folder_icon_element(Some(0x57F287))),
            UiOp::RemoveChild(1),
            UiOp::RemoveChild(1),
        ]
    );

    // Non-folder BlobMask (standalone guild tile) stays untouched.
    let guild_anc = vec![UiAncestorInfo {
        id_name: Some("guild".to_owned()),
        id_number: Some(100),
        automation_id: None,
        label: None,
    }];
    let mut cx2 = CxV2::new(&mut host);
    assert!(plugin
        .on_ui(&mut cx2, &node_snap(3, Some(0x5865_F2FF), guild_anc))
        .is_empty());
    // Expanded folder (child_count == 1) stays untouched.
    assert!(plugin
        .on_ui(&mut cx2, &node_snap(1, Some(0x57F2_87FF), folder_anc))
        .is_empty());

    // Prefixed automation_id folder-777 also resolves color cleanly.
    let auto_folder = vec![UiAncestorInfo {
        id_name: None,
        id_number: None,
        automation_id: Some("folder-777".to_owned()),
        label: None,
    }];
    let ops_auto = plugin.on_ui(&mut cx2, &node_snap(2, None, auto_folder));
    assert_eq!(
        ops_auto,
        vec![
            UiOp::PushElement(plain_folder_icon_element(Some(0x57F287))),
            UiOp::RemoveChild(1),
        ]
    );
}

#[test]
fn reads_json_fallback_proto_updates_and_background_fallback() {
    let mut host = TestHostV2::new();
    let mut plugin = PlainFolderIcon::default();
    let mut cx2 = CxV2::new(&mut host);
    plugin.apply_enable(&mut cx2).unwrap();

    let mut cx = Cx::new(&mut host);
    plugin.on_gateway_event(
        &mut cx,
        &GatewayEvent {
            name: "READY".to_owned(),
            payload_json: json!({
                "user_settings": { "guild_folders": [{ "id": 888, "color": 0xE67E22 }] }
            })
            .to_string(),
            current_user_id: None,
        },
    );
    assert_eq!(plugin.folder_color(888), Some(0xE67E22));

    // Partial update without field 14 preserves existing color.
    let locale_only = encode_base64(&pb_len(12, &pb_len(1, b"en-US")));
    plugin.on_gateway_event(
        &mut cx,
        &GatewayEvent {
            name: "USER_SETTINGS_PROTO_UPDATE".to_owned(),
            payload_json: json!({ "settings": { "type": 1, "proto": locale_only }, "partial": true })
                .to_string(),
            current_user_id: None,
        },
    );
    assert_eq!(plugin.folder_color(888), Some(0xE67E22));

    // Field 14 update replaces color live.
    let updated = encode_preloaded_folders(&[(Some(888), Some("Updated"), Some(0x9B59B6))]);
    plugin.on_gateway_event(
        &mut cx,
        &GatewayEvent {
            name: "USER_SETTINGS_PROTO_UPDATE".to_owned(),
            payload_json: json!({ "settings": { "type": 1, "proto": updated }, "partial": true })
                .to_string(),
            current_user_id: None,
        },
    );
    assert_eq!(plugin.folder_color(888), Some(0x9B59B6));

    // Disable clears cache, CSS, and targets; re-enable falls back to node background.
    plugin.apply_disable(&mut CxV2::new(&mut host));
    assert_eq!(plugin.folder_color(888), None);
    assert!(host.ui_targets.is_empty());
    assert!(host.inner.css.is_none());

    let mut cx2 = CxV2::new(&mut host);
    plugin.apply_enable(&mut cx2).unwrap();
    let ops = plugin.on_ui(
        &mut cx2,
        &node_snap(
            2,
            Some(0x3498_DBFF),
            vec![UiAncestorInfo {
                id_name: Some("folder".to_owned()),
                id_number: Some(888),
                automation_id: None,
                label: None,
            }],
        ),
    );
    assert_eq!(
        ops,
        vec![
            UiOp::PushElement(plain_folder_icon_element(Some(0x3498DB))),
            UiOp::RemoveChild(1),
        ]
    );
}
