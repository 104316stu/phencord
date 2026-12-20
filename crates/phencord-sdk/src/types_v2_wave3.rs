//! Additive Wave 3 ABI v2 HTTP fetch, keybind, and action descriptor types.

#![forbid(unsafe_code)]

use std::fmt;
use std::ops::{BitOr, BitOrAssign};

use serde::{Deserialize, Serialize};

use crate::types::HostError;

/// HTTP method supported by `host-http::http-fetch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Delete,
}

/// Bounded HTTP header name/value pair with redacted `authorization` debug output.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpHeader {
    pub name: String,
    pub value: String,
}

impl fmt::Debug for HttpHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = if self.name.eq_ignore_ascii_case("authorization") {
            "<redacted>"
        } else {
            &self.value
        };
        f.debug_struct("HttpHeader")
            .field("name", &self.name)
            .field("value", &shown)
            .finish()
    }
}

/// Outbound public HTTPS request passed to `host-http::http-fetch`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<HttpHeader>,
    pub body: Option<Vec<u8>>,
    pub timeout_ms: Option<u32>,
}

/// Async result delivered via `guest-async::on-http-response`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponseEvent {
    pub req_id: u64,
    pub status: u16,
    pub headers: Vec<HttpHeader>,
    pub body: Vec<u8>,
    pub error: Option<HostError>,
}

/// Closed allowlist of non-printable keys eligible for `host-keybinds::set-keybinds`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChordKey {
    ArrowUp,
    ArrowDown,
    Escape,
    Backspace,
    Delete,
    Enter,
    Tab,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

/// Modifier key bitflag matching WIT `flags key-modifiers`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KeyModifiers(u8);

impl KeyModifiers {
    pub const EMPTY: Self = Self(0);
    pub const CTRL: Self = Self(1 << 0);
    pub const SHIFT: Self = Self(1 << 1);
    pub const ALT: Self = Self(1 << 2);
    pub const META: Self = Self(1 << 3);
    pub const ALL_MASK: u8 = 0x0F;

    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & Self::ALL_MASK)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self((self.0 | other.0) & Self::ALL_MASK)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitOr for KeyModifiers {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for KeyModifiers {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 = (self.0 | rhs.0) & Self::ALL_MASK;
    }
}

/// Allowlisted non-printable key paired with modifier flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct KeyChord {
    pub key: ChordKey,
    pub modifiers: KeyModifiers,
}

/// Action key queryable via `host-keybinds::is-action-key-held`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HeldActionKey {
    Backspace,
    Shift,
    Ctrl,
    Alt,
    Meta,
}

/// Event delivered to `guest-keybinds::on-keybind` with a single-use gesture token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeybindEvent {
    pub chord: KeyChord,
    pub gesture_token: u64,
}
