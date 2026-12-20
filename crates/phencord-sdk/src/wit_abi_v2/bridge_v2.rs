//! Pure-safe export bridge adapting `phencord_sdk::PluginV2` callbacks to `wit-bindgen` v0.2.

#![forbid(unsafe_code)]

use std::cell::RefCell;

use super::bindings_v2::exports::phencord::plugin0_2_0::{
    guest_async as wg_async, guest_composer as wg_comp, guest_keybinds as wg_kb,
    guest_menus as wg_menus, guest_ui_tap as wg_ui, guest_urls as wg_urls,
};
use super::bindings_v2::phencord::plugin0_1_0::types as wt1;
use super::bindings_v2::phencord::plugin0_2_0::types_v2 as wt2;
use super::host_api_v2::WasmHostApiV2;
use crate::context_v2::CxV2;
use crate::plugin::PluginError;
use crate::plugin_v2::{CachedPluginV2, PluginV2};
use crate::types;
use crate::types_v2_rest as st_rest;

fn with_v2<P: PluginV2, R>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    default: R,
    f: impl FnOnce(&mut P, &mut CxV2<'_, P::Settings>) -> R,
) -> R {
    let Ok(mut guard) = slot.try_borrow_mut() else {
        return default;
    };
    let Some(state) = guard.as_mut() else {
        return default;
    };
    let mut host = WasmHostApiV2;
    state.with_cx(&mut host, f)
}

pub fn bridge_v2_manifest<P: PluginV2>() -> wt2::PluginManifestV2 {
    P::manifest_v2().into()
}

pub fn bridge_v2_enable<P: PluginV2 + Default>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
) -> Result<(), String> {
    let mut guard = slot
        .try_borrow_mut()
        .map_err(|_| "re-entrant enable call".to_owned())?;
    let mut host = WasmHostApiV2;
    let cached = CachedPluginV2::enable(P::default(), &mut host).map_err(PluginError::into_inner)?;
    *guard = Some(cached);
    Ok(())
}

pub fn bridge_v2_disable<P: PluginV2>(slot: &RefCell<Option<CachedPluginV2<P>>>) {
    let Ok(mut guard) = slot.try_borrow_mut() else {
        return;
    };
    if let Some(state) = guard.take() {
        let mut host = WasmHostApiV2;
        state.disable(&mut host);
    }
}

pub fn bridge_v2_on_setting_changed<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    key: String,
    value: wt1::SettingValue,
) {
    let Ok(mut guard) = slot.try_borrow_mut() else {
        return;
    };
    let Some(state) = guard.as_mut() else {
        return;
    };
    let val = value.into();
    let mut host = WasmHostApiV2;
    state.with_reloaded_cx(&mut host, |p, cx| p.on_setting_changed_v2(cx, &key, &val));
}

pub fn bridge_v2_on_gateway_event<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    event: wt1::GatewayEvent,
) {
    let ev = event.into();
    with_v2(slot, (), |p, cx| p.on_gateway_event_v2(cx, &ev));
}

pub fn bridge_v2_on_outgoing_message<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    payload_json: String,
) -> wt1::Verdict {
    with_v2(slot, wt1::Verdict::Pass, |p, cx| {
        p.on_outgoing_message_v2(cx, &payload_json).into()
    })
}

pub fn bridge_v2_on_edit_message<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    content: String,
) -> wt1::Verdict {
    with_v2(slot, wt1::Verdict::Pass, |p, cx| {
        p.on_edit_message_v2(cx, &content).into()
    })
}

pub fn bridge_v2_on_incoming_message<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    payload_json: String,
) -> wt1::Verdict {
    with_v2(slot, wt1::Verdict::Pass, |p, cx| {
        p.on_incoming_message_v2(cx, &payload_json).into()
    })
}

pub fn bridge_v2_on_voice_event<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    event: wt1::VoiceEvent,
) -> wt1::VoiceDecision {
    let ev = event.into();
    with_v2(slot, wt1::VoiceDecision::Pass, |p, cx| {
        p.on_voice_event_v2(cx, &ev).into()
    })
}

pub fn bridge_v2_on_ui_action<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    action: wt1::UiActionEvent,
) {
    let ev = action.into();
    with_v2(slot, (), |p, cx| p.on_ui_action_v2(cx, &ev));
}

pub fn bridge_v2_on_tick<P: PluginV2>(slot: &RefCell<Option<CachedPluginV2<P>>>, now_ms: u64) {
    with_v2(slot, (), |p, cx| p.on_tick_v2(cx, now_ms));
}

pub fn bridge_v2_evaluate_open_url<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    req: wg_urls::OpenUrlRequest,
) -> wg_urls::UrlVerdict {
    let r = req.into();
    with_v2(slot, wg_urls::UrlVerdict::Pass, |p, cx| {
        p.evaluate_open_url(cx, &r).into()
    })
}

pub fn bridge_v2_on_ui<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    node: wg_ui::UiNodeSnapshot,
) -> Vec<wg_ui::UiOp> {
    let n = node.into();
    with_v2(slot, Vec::new(), |p, cx| {
        p.on_ui(cx, &n).into_iter().map(Into::into).collect()
    })
}

pub fn bridge_v2_on_ui_text<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    snap: wg_ui::UiTextSnapshot,
) -> Vec<wg_ui::UiTextOp> {
    let s = snap.into();
    with_v2(slot, Vec::new(), |p, cx| {
        p.on_ui_text(cx, &s).into_iter().map(Into::into).collect()
    })
}

pub fn bridge_v2_on_ui_mouse_action<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    ev: wg_ui::UiMouseEvent,
) -> wg_ui::UiMouseVerdict {
    let e = ev.into();
    with_v2(
        slot,
        wg_ui::UiMouseVerdict {
            stop_propagation: false,
        },
        |p, cx| wg_ui::UiMouseVerdict {
            stop_propagation: p.on_ui_mouse_action(cx, &e).stop_propagation,
        },
    )
}

pub fn bridge_v2_build_menu_items<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    target: wg_menus::MenuTarget,
) -> Vec<wg_menus::DynamicMenuItem> {
    let t = target.into();
    with_v2(slot, Vec::new(), |p, cx| {
        p.build_menu_items(cx, &t)
            .into_iter()
            .map(Into::into)
            .collect()
    })
}

pub fn bridge_v2_on_menu_click<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    item_id: String,
    target: wg_menus::MenuTarget,
) {
    let t = target.into();
    with_v2(slot, (), |p, cx| p.on_menu_click(cx, &item_id, &t));
}

pub fn bridge_v2_on_picker_send<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    ev: wg_comp::PickerSendEvent,
) -> wg_comp::PickerVerdict {
    let e = ev.into();
    with_v2(slot, wg_comp::PickerVerdict::Pass, |p, cx| {
        p.on_picker_send(cx, &e).into()
    })
}

pub fn bridge_v2_rewrite_upload_filename<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    original_name: String,
) -> Option<String> {
    with_v2(slot, None, |p, cx| {
        p.rewrite_upload_filename(cx, &original_name)
    })
}

pub fn bridge_v2_on_rest_response<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    req_id: u64,
    res: Result<wg_async::RestResponse, wt1::HostError>,
) {
    let converted = res.map(Into::into).map_err(Into::into);
    with_v2(slot, (), |p, cx| {
        p.on_rest_response(cx, req_id, converted.as_ref().map_err(|e| *e));
    });
}

pub fn bridge_v2_on_rest_intercept<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    ev: wg_async::RestInterceptEvent,
) -> wt1::Verdict {
    let e = ev.into();
    with_v2(slot, wt1::Verdict::Pass, |p, cx| {
        p.on_rest_intercept(cx, &e).into()
    })
}

pub fn bridge_v2_on_attachment_response<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    req_id: u64,
    res: Result<wg_async::AttachmentPayload, wt1::HostError>,
) {
    let converted = res.map(Into::into).map_err(Into::into);
    with_v2(slot, (), |p, cx| {
        p.on_attachment_response(cx, req_id, converted.as_ref().map_err(|e| *e));
    });
}

pub fn bridge_v2_on_store_response<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    req_id: u64,
    res: Result<Vec<wg_async::StoreSnapshotEntry>, wt1::HostError>,
) {
    let converted: Result<Vec<st_rest::StoreSnapshotEntry>, types::HostError> = res
        .map(|list| list.into_iter().map(Into::into).collect())
        .map_err(Into::into);
    with_v2(slot, (), |p, cx| {
        p.on_store_response(cx, req_id, converted.as_deref().map_err(|e| *e));
    });
}

pub fn bridge_v2_on_composer_text<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    req_id: u64,
    text: Option<String>,
) {
    with_v2(slot, (), |p, cx| {
        p.on_composer_text(cx, req_id, text.as_deref());
    });
}

pub fn bridge_v2_on_visible_channel<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    req_id: u64,
    channel_id: Option<String>,
) {
    with_v2(slot, (), |p, cx| {
        p.on_visible_channel(cx, req_id, channel_id.as_deref());
    });
}

pub fn bridge_v2_on_timer<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    timer_id: u64,
    now_ms: u64,
) {
    with_v2(slot, (), |p, cx| p.on_timer(cx, timer_id, now_ms));
}

pub fn bridge_v2_on_http_response<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    ev: wg_async::HttpResponseEvent,
) {
    let converted = ev.into();
    with_v2(slot, (), |p, cx| p.on_http_response(cx, &converted));
}

pub fn bridge_v2_on_keybind<P: PluginV2>(
    slot: &RefCell<Option<CachedPluginV2<P>>>,
    ev: wg_kb::KeybindEvent,
) {
    let converted = ev.into();
    with_v2(slot, (), |p, cx| p.on_keybind(cx, &converted));
}
