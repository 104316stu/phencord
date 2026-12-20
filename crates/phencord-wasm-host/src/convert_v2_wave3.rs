//! Safe conversions for Wave 3 `host-http`, `host-keybinds`, and `guest-keybinds`.

#![forbid(unsafe_code)]

use phencord_sdk::types::HostError;
use phencord_sdk::types_v2_wave3 as st;

use crate::bindings_v2::exports::phencord::plugin0_2_0::guest_keybinds as wg_kb;
use crate::bindings_v2::phencord::plugin0_2_0::{host_http as wh_http, host_keybinds as wh_kb};
use crate::convert::host_error_to_wit;
use crate::security_v2_http::{HttpFetchMethod, HttpFetchRequest, HttpHeader as SecHttpHeader};

pub(crate) fn http_request_to_sec(r: &st::HttpRequest) -> HttpFetchRequest {
    let method = match r.method {
        st::HttpMethod::Get => HttpFetchMethod::Get,
        st::HttpMethod::Post => HttpFetchMethod::Post,
        st::HttpMethod::Put => HttpFetchMethod::Put,
        st::HttpMethod::Delete => HttpFetchMethod::Delete,
    };
    HttpFetchRequest {
        method,
        url: r.url.clone(),
        headers: r
            .headers
            .iter()
            .map(|h| SecHttpHeader {
                name: h.name.clone(),
                value: h.value.clone(),
            })
            .collect(),
        body: r.body.clone(),
        timeout_ms: r.timeout_ms,
    }
}

pub(crate) fn http_request_from_wit(r: wh_http::HttpRequest) -> st::HttpRequest {
    let method = match r.method {
        wh_http::HttpMethod::Get => st::HttpMethod::Get,
        wh_http::HttpMethod::Post => st::HttpMethod::Post,
        wh_http::HttpMethod::Put => st::HttpMethod::Put,
        wh_http::HttpMethod::Delete => st::HttpMethod::Delete,
    };
    st::HttpRequest {
        method,
        url: r.url,
        headers: r
            .headers
            .into_iter()
            .map(|h| st::HttpHeader {
                name: h.name,
                value: h.value,
            })
            .collect(),
        body: r.body,
        timeout_ms: r.timeout_ms,
    }
}

pub(crate) fn http_response_event_to_wit(
    ev: &st::HttpResponseEvent,
) -> crate::bindings_v2::exports::phencord::plugin0_2_0::guest_async::HttpResponseEvent {
    crate::bindings_v2::exports::phencord::plugin0_2_0::guest_async::HttpResponseEvent {
        req_id: ev.req_id,
        status: ev.status,
        headers: ev
            .headers
            .iter()
            .map(|h| wh_http::HttpHeader {
                name: h.name.clone(),
                value: h.value.clone(),
            })
            .collect(),
        body: ev.body.clone(),
        error: ev.error.map(|e: HostError| host_error_to_wit(e)),
    }
}

pub(crate) fn chord_key_from_wit(k: wh_kb::ChordKey) -> st::ChordKey {
    match k {
        wh_kb::ChordKey::ArrowUp => st::ChordKey::ArrowUp,
        wh_kb::ChordKey::ArrowDown => st::ChordKey::ArrowDown,
        wh_kb::ChordKey::Escape => st::ChordKey::Escape,
        wh_kb::ChordKey::Backspace => st::ChordKey::Backspace,
        wh_kb::ChordKey::Delete => st::ChordKey::Delete,
        wh_kb::ChordKey::Enter => st::ChordKey::Enter,
        wh_kb::ChordKey::Tab => st::ChordKey::Tab,
        wh_kb::ChordKey::F1 => st::ChordKey::F1,
        wh_kb::ChordKey::F2 => st::ChordKey::F2,
        wh_kb::ChordKey::F3 => st::ChordKey::F3,
        wh_kb::ChordKey::F4 => st::ChordKey::F4,
        wh_kb::ChordKey::F5 => st::ChordKey::F5,
        wh_kb::ChordKey::F6 => st::ChordKey::F6,
        wh_kb::ChordKey::F7 => st::ChordKey::F7,
        wh_kb::ChordKey::F8 => st::ChordKey::F8,
        wh_kb::ChordKey::F9 => st::ChordKey::F9,
        wh_kb::ChordKey::F10 => st::ChordKey::F10,
        wh_kb::ChordKey::F11 => st::ChordKey::F11,
        wh_kb::ChordKey::F12 => st::ChordKey::F12,
    }
}

pub(crate) fn chord_key_to_wit(k: st::ChordKey) -> wh_kb::ChordKey {
    match k {
        st::ChordKey::ArrowUp => wh_kb::ChordKey::ArrowUp,
        st::ChordKey::ArrowDown => wh_kb::ChordKey::ArrowDown,
        st::ChordKey::Escape => wh_kb::ChordKey::Escape,
        st::ChordKey::Backspace => wh_kb::ChordKey::Backspace,
        st::ChordKey::Delete => wh_kb::ChordKey::Delete,
        st::ChordKey::Enter => wh_kb::ChordKey::Enter,
        st::ChordKey::Tab => wh_kb::ChordKey::Tab,
        st::ChordKey::F1 => wh_kb::ChordKey::F1,
        st::ChordKey::F2 => wh_kb::ChordKey::F2,
        st::ChordKey::F3 => wh_kb::ChordKey::F3,
        st::ChordKey::F4 => wh_kb::ChordKey::F4,
        st::ChordKey::F5 => wh_kb::ChordKey::F5,
        st::ChordKey::F6 => wh_kb::ChordKey::F6,
        st::ChordKey::F7 => wh_kb::ChordKey::F7,
        st::ChordKey::F8 => wh_kb::ChordKey::F8,
        st::ChordKey::F9 => wh_kb::ChordKey::F9,
        st::ChordKey::F10 => wh_kb::ChordKey::F10,
        st::ChordKey::F11 => wh_kb::ChordKey::F11,
        st::ChordKey::F12 => wh_kb::ChordKey::F12,
    }
}

fn key_modifiers_from_wit(raw: wh_kb::KeyModifiers) -> st::KeyModifiers {
    let mut out = st::KeyModifiers::EMPTY;
    for (wit_flag, sdk_flag) in [
        (wh_kb::KeyModifiers::CTRL, st::KeyModifiers::CTRL),
        (wh_kb::KeyModifiers::SHIFT, st::KeyModifiers::SHIFT),
        (wh_kb::KeyModifiers::ALT, st::KeyModifiers::ALT),
        (wh_kb::KeyModifiers::META, st::KeyModifiers::META),
    ] {
        if raw.contains(wit_flag) {
            out |= sdk_flag;
        }
    }
    out
}

fn key_modifiers_to_wit(raw: st::KeyModifiers) -> wh_kb::KeyModifiers {
    let mut out = wh_kb::KeyModifiers::empty();
    for (sdk_flag, wit_flag) in [
        (st::KeyModifiers::CTRL, wh_kb::KeyModifiers::CTRL),
        (st::KeyModifiers::SHIFT, wh_kb::KeyModifiers::SHIFT),
        (st::KeyModifiers::ALT, wh_kb::KeyModifiers::ALT),
        (st::KeyModifiers::META, wh_kb::KeyModifiers::META),
    ] {
        if raw.contains(sdk_flag) {
            out |= wit_flag;
        }
    }
    out
}

pub(crate) fn key_chord_from_wit(c: wh_kb::KeyChord) -> st::KeyChord {
    st::KeyChord {
        key: chord_key_from_wit(c.key),
        modifiers: key_modifiers_from_wit(c.modifiers),
    }
}

pub(crate) fn keybind_event_to_wit(ev: &st::KeybindEvent) -> wg_kb::KeybindEvent {
    wg_kb::KeybindEvent {
        chord: wg_kb::KeyChord {
            key: chord_key_to_wit(ev.chord.key),
            modifiers: key_modifiers_to_wit(ev.chord.modifiers),
        },
        gesture_token: ev.gesture_token,
    }
}

pub(crate) fn held_action_key_from_wit(k: wh_kb::HeldActionKey) -> st::HeldActionKey {
    match k {
        wh_kb::HeldActionKey::Backspace => st::HeldActionKey::Backspace,
        wh_kb::HeldActionKey::Shift => st::HeldActionKey::Shift,
        wh_kb::HeldActionKey::Ctrl => st::HeldActionKey::Ctrl,
        wh_kb::HeldActionKey::Alt => st::HeldActionKey::Alt,
        wh_kb::HeldActionKey::Meta => st::HeldActionKey::Meta,
    }
}
