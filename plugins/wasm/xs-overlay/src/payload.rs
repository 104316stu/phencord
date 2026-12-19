//! XSOverlay markup formatter and loopback payload builder.

use phencord_sdk::{LocalOverlayRequest, LocalOverlayTransport};
use serde::{Deserialize, Serialize};

pub use crate::settings::{
    XsOverlaySettings, DEFAULT_UDP_PORT, DEFAULT_WS_PORT, MIN_LOOPBACK_PORT,
};

pub const MAX_XSOVERLAY_PAYLOAD_BYTES: usize = 4_096;
pub const MAX_OVERLAY_WIRE_BYTES: usize = 16 * 1024;
const MAX_XSOVERLAY_TITLE_CHARS: usize = 128;
const MAX_XSOVERLAY_CONTENT_CHARS: usize = 1_024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XsOverlayEventKind {
    ServerMessage,
    DirectMessage,
    GroupDm,
    Call,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XsOverlayInput {
    pub kind: XsOverlayEventKind,
    pub title: String,
    pub content: String,
    pub is_bot: bool,
    pub icon_base64: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XsOverlayEndpoint {
    Udp { host: &'static str, port: u16 },
    WebSocket { port: u16, url: String },
}

/// Official XSOverlay VR notification JSON wire payload (UDP port 42069 / WebSocket API).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XsOverlayPayload {
    pub message_type: u8,
    pub index: u32,
    pub timeout: f32,
    pub height: f32,
    pub opacity: f32,
    pub volume: f32,
    pub audio_path: String,
    pub title: String,
    pub content: String,
    pub use_base64_icon: bool,
    pub icon: String,
    pub source_app: String,
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

fn clamp_finite(value: f64, default: f64, min: f64, max: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

fn parse_hex_rgb(input: &str) -> Option<(u8, u8, u8)> {
    let s = input.trim().trim_start_matches('#');
    if !s.is_ascii() {
        return None;
    }
    match s.len() {
        3 => {
            let r = u8::from_str_radix(&s[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&s[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&s[2..3], 16).ok()? * 17;
            Some((r, g, b))
        }
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            Some((r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            let _a = u8::from_str_radix(&s[6..8], 16).ok()?;
            Some((r, g, b))
        }
        _ => None,
    }
}

fn normalized_hex(raw: &str, fallback: &str) -> String {
    if let Some((r, g, b)) = parse_hex_rgb(raw) {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        fallback.to_owned()
    }
}

/// Escapes `<` and `>` into TextMeshPro entities so untrusted user text cannot inject tags.
fn escape_tmp_markup(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}

fn format_xsoverlay_mentions(content: &str, ping_hex: &str, channel_hex: &str) -> String {
    let escaped = escape_tmp_markup(content);
    let mut out = String::with_capacity(escaped.len() + 32);
    let bytes = escaped.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if escaped[i..].starts_with("&lt;") {
            let after_lt = i + 4;
            if after_lt < bytes.len() && (bytes[after_lt] == b'@' || bytes[after_lt] == b'#') {
                let is_channel = bytes[after_lt] == b'#';
                let mut j = after_lt + 1;
                if !is_channel && j < bytes.len() && (bytes[j] == b'!' || bytes[j] == b'&') {
                    j += 1;
                }
                let digits_start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j > digits_start && escaped[j..].starts_with("&gt;") {
                    let end = j + 4;
                    let token = &escaped[i..end];
                    let color = if is_channel { channel_hex } else { ping_hex };
                    out.push_str("<color=");
                    out.push_str(color);
                    out.push('>');
                    out.push_str(token);
                    out.push_str("</color>");
                    i = end;
                    continue;
                }
            }
        }

        if escaped[i..].starts_with("@everyone") {
            out.push_str("<color=");
            out.push_str(ping_hex);
            out.push_str(">@everyone</color>");
            i += "@everyone".len();
            continue;
        }
        if escaped[i..].starts_with("@here") {
            out.push_str("<color=");
            out.push_str(ping_hex);
            out.push_str(">@here</color>");
            i += "@here".len();
            continue;
        }

        if let Some(ch) = escaped[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    out
}

fn calculate_xsoverlay_height(char_count: usize) -> f32 {
    if char_count <= 100 {
        110.0
    } else if char_count <= 200 {
        150.0
    } else if char_count <= 300 {
        200.0
    } else {
        250.0
    }
}

/// Builds an XSOverlay VR notification payload and loopback endpoint honoring all settings.
pub fn build_xsoverlay_notification(
    input: &XsOverlayInput,
    settings: &XsOverlaySettings,
) -> Option<(XsOverlayEndpoint, XsOverlayPayload)> {
    if input.is_bot && !settings.bot_notifications {
        return None;
    }
    let category_allowed = match input.kind {
        XsOverlayEventKind::ServerMessage => settings.server_notifications,
        XsOverlayEventKind::DirectMessage => settings.dm_notifications,
        XsOverlayEventKind::GroupDm => settings.group_dm_notifications,
        XsOverlayEventKind::Call => settings.call_notifications,
    };
    if !category_allowed {
        return None;
    }

    let ping_hex = normalized_hex(&settings.ping_color, "#7289da");
    let chan_hex = normalized_hex(&settings.channel_ping_color, "#8a2be2");
    let capped_title = escape_tmp_markup(&truncate_chars(
        input.title.trim(),
        MAX_XSOVERLAY_TITLE_CHARS,
    ));
    let mut raw_content = truncate_chars(&input.content, MAX_XSOVERLAY_CONTENT_CHARS);
    let formatted_content = format_xsoverlay_mentions(&raw_content, &ping_hex, &chan_hex);

    let base_timeout = clamp_finite(settings.timeout, 3.0, 0.5, 60.0);
    let char_count = raw_content.chars().count();
    let timeout = if settings.length_based_timeout {
        (base_timeout + ((char_count as f64) * 0.05).min(10.0)) as f32
    } else {
        base_timeout as f32
    };

    let sound = settings.sound_path.trim();
    let audio_path = if sound.is_empty() {
        "default".to_owned()
    } else {
        truncate_chars(sound, 128)
    };

    let (use_base64_icon, icon) = match input
        .icon_base64
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(b64) if b64.len() <= MAX_XSOVERLAY_PAYLOAD_BYTES / 2 => (true, b64.to_owned()),
        _ => (false, "default".to_owned()),
    };

    let mut payload = XsOverlayPayload {
        message_type: 1,
        index: 0,
        timeout,
        height: calculate_xsoverlay_height(char_count),
        opacity: clamp_finite(settings.opacity, 1.0, 0.0, 1.0) as f32,
        volume: clamp_finite(settings.volume, 0.2, 0.0, 1.0) as f32,
        audio_path,
        title: capped_title,
        content: formatted_content,
        use_base64_icon,
        icon,
        source_app: "Phencord".to_owned(),
    };

    if serde_json::to_string(&payload)
        .map(|s| s.len())
        .unwrap_or(usize::MAX)
        > MAX_XSOVERLAY_PAYLOAD_BYTES
    {
        payload.use_base64_icon = false;
        payload.icon = "default".to_owned();
    }
    while serde_json::to_string(&payload)
        .map(|s| s.len())
        .unwrap_or(usize::MAX)
        > MAX_XSOVERLAY_PAYLOAD_BYTES
    {
        let next_chars = raw_content.chars().count() / 2;
        if next_chars == 0 {
            payload.content.clear();
            break;
        }
        raw_content = truncate_chars(&raw_content, next_chars);
        payload.content = format_xsoverlay_mentions(&raw_content, &ping_hex, &chan_hex);
    }

    let endpoint = if settings.prefer_udp {
        XsOverlayEndpoint::Udp {
            host: "127.0.0.1",
            port: DEFAULT_UDP_PORT,
        }
    } else {
        let port = clamp_finite(
            settings.web_socket_port,
            f64::from(DEFAULT_WS_PORT),
            f64::from(MIN_LOOPBACK_PORT),
            65_535.0,
        )
        .round() as u16;
        XsOverlayEndpoint::WebSocket {
            port,
            url: format!("ws://127.0.0.1:{port}/?client=Phencord"),
        }
    };

    Some((endpoint, payload))
}

/// Serializes an [`XsOverlayPayload`] to JSON, rejecting payloads exceeding 4 KiB.
pub fn encode_xsoverlay_udp_json(payload: &XsOverlayPayload) -> Option<String> {
    let encoded = serde_json::to_string(payload).ok()?;
    (encoded.len() <= MAX_XSOVERLAY_PAYLOAD_BYTES).then_some(encoded)
}

/// Wraps an encoded notification JSON payload in the XSOverlay WebSocket API command envelope.
pub fn notification_command(notification_json: &str) -> String {
    serde_json::json!({
        "sender": "Phencord",
        "target": "xsoverlay",
        "command": "SendNotification",
        "jsonData": notification_json,
        "rawData": null,
    })
    .to_string()
}

/// Converts a formatted endpoint and payload into a WIT v0.2 loopback-only overlay request.
///
/// Framing contract: for both [`LocalOverlayTransport::UdpLoopback`] and
/// [`LocalOverlayTransport::WsLoopback`], `payload_json` holds the **unwrapped** inner
/// XSOverlay notification JSON (`<= MAX_XSOVERLAY_PAYLOAD_BYTES`, 4 KiB). For WebSocket
/// delivery, the host (`xsoverlay_ws.rs`) connects to `ws://127.0.0.1:{port}/?client=Phencord`
/// and wraps the `SendNotification` command envelope once via [`notification_command`] to avoid
/// double-wrapping.
pub fn build_local_overlay_request(
    endpoint: &XsOverlayEndpoint,
    payload: &XsOverlayPayload,
) -> Option<LocalOverlayRequest> {
    let inner_json = encode_xsoverlay_udp_json(payload)?;
    let (transport, port) = match endpoint {
        XsOverlayEndpoint::Udp { port, .. } => (LocalOverlayTransport::UdpLoopback, *port),
        XsOverlayEndpoint::WebSocket { port, .. } => (LocalOverlayTransport::WsLoopback, *port),
    };
    if port < MIN_LOOPBACK_PORT || inner_json.len() > MAX_XSOVERLAY_PAYLOAD_BYTES {
        return None;
    }
    Some(LocalOverlayRequest {
        transport,
        port,
        payload_json: inner_json,
    })
}
