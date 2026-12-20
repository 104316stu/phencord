//! Pure-safe conversions for Wave 3 `host-http`, `host-keybinds`, and `guest-keybinds`.

#![forbid(unsafe_code)]

use super::bindings_v2::exports::phencord::plugin0_2_0::guest_keybinds as wg_kb;
use super::bindings_v2::phencord::plugin0_2_0::{host_http as wh_http, host_keybinds as wh_kb};
use crate::types_v2_wave3 as st;

impl From<st::HttpMethod> for wh_http::HttpMethod {
    fn from(m: st::HttpMethod) -> Self {
        match m {
            st::HttpMethod::Get => Self::Get,
            st::HttpMethod::Post => Self::Post,
            st::HttpMethod::Put => Self::Put,
            st::HttpMethod::Delete => Self::Delete,
        }
    }
}

impl From<&st::HttpHeader> for wh_http::HttpHeader {
    fn from(h: &st::HttpHeader) -> Self {
        Self {
            name: h.name.clone(),
            value: h.value.clone(),
        }
    }
}

impl From<wh_http::HttpHeader> for st::HttpHeader {
    fn from(h: wh_http::HttpHeader) -> Self {
        Self {
            name: h.name,
            value: h.value,
        }
    }
}

impl From<&st::HttpRequest> for wh_http::HttpRequest {
    fn from(r: &st::HttpRequest) -> Self {
        Self {
            method: r.method.into(),
            url: r.url.clone(),
            headers: r.headers.iter().map(Into::into).collect(),
            body: r.body.clone(),
            timeout_ms: r.timeout_ms,
        }
    }
}

impl From<wh_http::HttpResponseEvent> for st::HttpResponseEvent {
    fn from(ev: wh_http::HttpResponseEvent) -> Self {
        Self {
            req_id: ev.req_id,
            status: ev.status,
            headers: ev.headers.into_iter().map(Into::into).collect(),
            body: ev.body,
            error: ev.error.map(Into::into),
        }
    }
}

impl From<st::ChordKey> for wh_kb::ChordKey {
    fn from(k: st::ChordKey) -> Self {
        match k {
            st::ChordKey::ArrowUp => Self::ArrowUp,
            st::ChordKey::ArrowDown => Self::ArrowDown,
            st::ChordKey::Escape => Self::Escape,
            st::ChordKey::Backspace => Self::Backspace,
            st::ChordKey::Delete => Self::Delete,
            st::ChordKey::Enter => Self::Enter,
            st::ChordKey::Tab => Self::Tab,
            st::ChordKey::F1 => Self::F1,
            st::ChordKey::F2 => Self::F2,
            st::ChordKey::F3 => Self::F3,
            st::ChordKey::F4 => Self::F4,
            st::ChordKey::F5 => Self::F5,
            st::ChordKey::F6 => Self::F6,
            st::ChordKey::F7 => Self::F7,
            st::ChordKey::F8 => Self::F8,
            st::ChordKey::F9 => Self::F9,
            st::ChordKey::F10 => Self::F10,
            st::ChordKey::F11 => Self::F11,
            st::ChordKey::F12 => Self::F12,
        }
    }
}

impl From<wh_kb::ChordKey> for st::ChordKey {
    fn from(k: wh_kb::ChordKey) -> Self {
        match k {
            wh_kb::ChordKey::ArrowUp => Self::ArrowUp,
            wh_kb::ChordKey::ArrowDown => Self::ArrowDown,
            wh_kb::ChordKey::Escape => Self::Escape,
            wh_kb::ChordKey::Backspace => Self::Backspace,
            wh_kb::ChordKey::Delete => Self::Delete,
            wh_kb::ChordKey::Enter => Self::Enter,
            wh_kb::ChordKey::Tab => Self::Tab,
            wh_kb::ChordKey::F1 => Self::F1,
            wh_kb::ChordKey::F2 => Self::F2,
            wh_kb::ChordKey::F3 => Self::F3,
            wh_kb::ChordKey::F4 => Self::F4,
            wh_kb::ChordKey::F5 => Self::F5,
            wh_kb::ChordKey::F6 => Self::F6,
            wh_kb::ChordKey::F7 => Self::F7,
            wh_kb::ChordKey::F8 => Self::F8,
            wh_kb::ChordKey::F9 => Self::F9,
            wh_kb::ChordKey::F10 => Self::F10,
            wh_kb::ChordKey::F11 => Self::F11,
            wh_kb::ChordKey::F12 => Self::F12,
        }
    }
}

impl From<st::KeyModifiers> for wh_kb::KeyModifiers {
    fn from(m: st::KeyModifiers) -> Self {
        Self::from_bits_truncate(m.bits())
    }
}

impl From<wh_kb::KeyModifiers> for st::KeyModifiers {
    fn from(m: wh_kb::KeyModifiers) -> Self {
        Self::from_bits_truncate(m.bits())
    }
}

impl From<&st::KeyChord> for wh_kb::KeyChord {
    fn from(c: &st::KeyChord) -> Self {
        Self {
            key: c.key.into(),
            modifiers: c.modifiers.into(),
        }
    }
}

impl From<wh_kb::KeyChord> for st::KeyChord {
    fn from(c: wh_kb::KeyChord) -> Self {
        Self {
            key: c.key.into(),
            modifiers: c.modifiers.into(),
        }
    }
}

impl From<st::HeldActionKey> for wh_kb::HeldActionKey {
    fn from(k: st::HeldActionKey) -> Self {
        match k {
            st::HeldActionKey::Backspace => Self::Backspace,
            st::HeldActionKey::Shift => Self::Shift,
            st::HeldActionKey::Ctrl => Self::Ctrl,
            st::HeldActionKey::Alt => Self::Alt,
            st::HeldActionKey::Meta => Self::Meta,
        }
    }
}

impl From<wg_kb::KeybindEvent> for st::KeybindEvent {
    fn from(ev: wg_kb::KeybindEvent) -> Self {
        Self {
            chord: ev.chord.into(),
            gesture_token: ev.gesture_token,
        }
    }
}
