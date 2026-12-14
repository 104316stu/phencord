//! Discord Local RPC IPC wire-frame encoding, activity payload conversion, and OS socket transport.

use serde_json::{json, Value};

#[cfg(not(test))]
const IPC_OP_HANDSHAKE: u32 = 0;
pub(super) const IPC_OP_FRAME: u32 = 1;
pub(super) const IPC_OP_CLOSE: u32 = 2;
#[cfg(not(test))]
const IPC_OP_PING: u32 = 3;
const MAX_IPC_FRAME_BYTES: usize = 256 * 1024;

/// Discord's refusal in a reply frame: a `CLOSE` frame (unknown application, signed out) or an
/// `ERROR` event (an activity field Discord does not accept). `None` for any other reply.
pub fn reply_error(op: u32, body: &[u8]) -> Option<String> {
    let reply: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let data = if op == IPC_OP_CLOSE {
        &reply
    } else if op == IPC_OP_FRAME && reply.get("evt").and_then(Value::as_str) == Some("ERROR") {
        reply.get("data").unwrap_or(&Value::Null)
    } else {
        return None;
    };
    let message = data
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("no reason given");
    Some(match data.get("code").and_then(Value::as_u64) {
        Some(code) => format!("{message} ({code})"),
        None => message.to_owned(),
    })
}

/// Encodes a Discord Local IPC wire frame: `[op: u32 LE][len: u32 LE][utf8 json]`.
pub fn encode_ipc_frame(op: u32, payload: &Value) -> Option<Vec<u8>> {
    let json_bytes = serde_json::to_vec(payload).ok()?;
    if json_bytes.len() > MAX_IPC_FRAME_BYTES {
        return None;
    }
    let mut frame = Vec::with_capacity(8 + json_bytes.len());
    frame.extend_from_slice(&op.to_le_bytes());
    frame.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    frame.extend_from_slice(&json_bytes);
    Some(frame)
}

/// Converts a Vencord/Phencord activity object into Discord Local RPC `SET_ACTIVITY` format.
///
/// Discord's local IPC `SET_ACTIVITY` expects `buttons: [{ "label": ..., "url": ... }]`
/// (instead of Gateway's split `buttons` + `metadata.button_urls`) and drops Gateway-only fields.
pub fn to_ipc_activity_payload(raw: &Value) -> Value {
    let Some(src) = raw.as_object() else {
        return raw.clone();
    };
    let mut out = serde_json::Map::new();
    for key in [
        "details",
        "state",
        "details_url",
        "state_url",
        "status_display_type",
        "timestamps",
        "assets",
        "party",
        "secrets",
        "instance",
        "type",
        "name",
    ] {
        if let Some(v) = src.get(key) {
            if !v.is_null() {
                out.insert(key.to_owned(), v.clone());
            }
        }
    }
    if let (Some(Value::Array(labels)), Some(Value::Array(urls))) = (
        src.get("buttons"),
        src.get("metadata").and_then(|m| m.get("button_urls")),
    ) {
        let mut btns = Vec::new();
        for (lbl, url) in labels.iter().zip(urls.iter()).take(2) {
            if let (Some(l), Some(u)) = (lbl.as_str(), url.as_str()) {
                if !l.is_empty() && (u.starts_with("https://") || u.starts_with("http://")) {
                    btns.push(json!({ "label": l, "url": u }));
                }
            }
        }
        if !btns.is_empty() {
            out.insert("buttons".to_owned(), Value::Array(btns));
        }
    }
    Value::Object(out)
}

/// Sends `SET_ACTIVITY` and returns Discord's reason when it rejected the activity.
#[cfg(not(test))]
pub(super) fn send_set_activity(
    conn: &mut IpcConn,
    activity: Option<&Value>,
    nonce: &mut u64,
) -> std::io::Result<Option<String>> {
    *nonce = nonce.wrapping_add(1);
    let pid = std::process::id();
    let args = match activity {
        Some(act) => json!({ "pid": pid, "activity": act }),
        None => json!({ "pid": pid }),
    };
    let payload = json!({
        "cmd": "SET_ACTIVITY",
        "args": args,
        "nonce": format!("phencord-{nonce}"),
    });
    conn.write_frame(IPC_OP_FRAME, &payload)?;
    let (op, body) = conn.read_frame()?;
    Ok(reply_error(op, &body))
}

#[cfg(all(unix, not(test)))]
pub(super) struct IpcConn(std::os::unix::net::UnixStream);

#[cfg(all(windows, not(test)))]
pub(super) struct IpcConn(std::fs::File);

#[cfg(not(test))]
impl IpcConn {
    /// `Err(None)`: no RPC server to talk to yet; `Err(Some(reason))`: Discord refused the
    /// application (unknown application ID, signed out).
    pub(super) fn connect_and_handshake(app_id: &str) -> Result<Self, Option<String>> {
        let mut conn = Self::connect_socket().ok_or(None)?;
        let hs = json!({ "v": 1, "client_id": app_id });
        conn.write_frame(IPC_OP_HANDSHAKE, &hs).map_err(|_| None)?;
        let (op, body) = conn.read_frame().map_err(|_| None)?;
        if let Some(reason) = reply_error(op, &body) {
            return Err(Some(reason));
        }
        log::info!("rpc_ipc: connected to local Discord IPC (app_id={app_id})");
        Ok(conn)
    }

    /// Checks that Discord still answers on this connection (it closes it on sign-out).
    pub(super) fn ping(&mut self) -> std::io::Result<()> {
        self.write_frame(IPC_OP_PING, &json!({}))?;
        let (op, _) = self.read_frame()?;
        if op == IPC_OP_CLOSE {
            return Err(std::io::ErrorKind::ConnectionAborted.into());
        }
        Ok(())
    }

    #[cfg(unix)]
    fn connect_socket() -> Option<Self> {
        use std::os::unix::net::UnixStream;
        use std::time::Duration;
        let mut dirs: Vec<String> = Vec::new();
        for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
            if let Ok(v) = std::env::var(var) {
                let t = v.trim_end_matches('/').to_owned();
                if !t.is_empty() && !dirs.contains(&t) {
                    dirs.push(t);
                }
            }
        }
        if !dirs.iter().any(|d| d == "/tmp") {
            dirs.push("/tmp".to_owned());
        }
        for dir in &dirs {
            for idx in 0..10 {
                let path = format!("{dir}/discord-ipc-{idx}");
                if let Ok(stream) = UnixStream::connect(&path) {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                    return Some(Self(stream));
                }
            }
        }
        None
    }

    #[cfg(windows)]
    fn connect_socket() -> Option<Self> {
        for idx in 0..10 {
            let path = format!(r"\\.\pipe\discord-ipc-{idx}");
            if let Ok(file) = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
            {
                return Some(Self(file));
            }
        }
        None
    }

    pub(super) fn write_frame(&mut self, op: u32, payload: &Value) -> std::io::Result<()> {
        use std::io::Write;
        let bytes = encode_ipc_frame(op, payload).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "frame too large")
        })?;
        self.0.write_all(&bytes)
    }

    fn read_frame(&mut self) -> std::io::Result<(u32, Vec<u8>)> {
        use std::io::Read;
        let mut hdr = [0u8; 8];
        self.0.read_exact(&mut hdr)?;
        let op = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let len = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
        if len > MAX_IPC_FRAME_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "IPC response frame exceeded cap",
            ));
        }
        let mut body = vec![0u8; len];
        self.0.read_exact(&mut body)?;
        Ok((op, body))
    }
}
