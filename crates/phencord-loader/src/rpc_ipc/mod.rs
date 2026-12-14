//! Native Discord Local RPC IPC bridge (`discord-ipc-0..9`) for `CustomRPC` & `MusicRichPresence`.
//!
//! Strictly lazy: spawns zero threads and makes zero network or socket connections until at least
//! one RPC plugin (`CustomRPC` or `MusicRichPresence`) is enabled. Automatically clears the active
//! Discord activity and closes the IPC socket when disabled.
//!
//! Works identically across macOS/Linux (Unix domain socket) and Windows (Named Pipe) with zero
//! binary signature scanning.

mod music;
mod protocol;

#[cfg(not(test))]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, PoisonError};
#[cfg(not(test))]
use std::time::Duration;

#[cfg(not(test))]
use serde_json::json;
use serde_json::Value;

#[allow(unused_imports)]
pub use music::{
    is_safe_music_api_url, listenbrainz_api_base, music_activity_for, parse_lastfm_track,
    parse_listenbrainz_track,
};
#[allow(unused_imports)]
pub use protocol::{encode_ipc_frame, reply_error, to_ipc_activity_payload};

#[cfg(not(test))]
use music::poll_music_now_playing;
#[cfg(not(test))]
use protocol::{send_set_activity, IpcConn, IPC_OP_CLOSE};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomRpcSnapshot {
    pub active: bool,
    pub app_id: String,
    pub activity: Option<Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MusicRpcSnapshot {
    pub active: bool,
    pub backend: String,
    pub username: String,
    pub api_key: String,
    pub custom_endpoint: String,
    pub app_id: String,
    pub hide_when_paused: bool,
    /// The configuration the activity is built from (`MusicRichPresence` settings).
    pub settings: Option<std::sync::Arc<phencord_common::PhencordConfig>>,
}

#[derive(Default)]
struct RpcDesiredState {
    custom_rpc: CustomRpcSnapshot,
    music_rpc: MusicRpcSnapshot,
}

static DESIRED: LazyLock<(Mutex<RpcDesiredState>, Condvar)> =
    LazyLock::new(|| (Mutex::new(RpcDesiredState::default()), Condvar::new()));
static GENERATION: AtomicU64 = AtomicU64::new(0);
#[cfg(not(test))]
static WORKER_SPAWNED: AtomicBool = AtomicBool::new(false);

/// Publishes updated `CustomRPC` configuration to the lazy local IPC worker.
pub fn update_custom_rpc(snapshot: CustomRpcSnapshot) {
    let should_run = snapshot.active && !snapshot.app_id.is_empty();
    let (mu, cv) = &*DESIRED;
    {
        let mut st = mu.lock().unwrap_or_else(PoisonError::into_inner);
        st.custom_rpc = snapshot;
        GENERATION.fetch_add(1, Ordering::AcqRel);
    }
    cv.notify_all();
    if should_run {
        ensure_worker_spawned();
    }
}

/// Publishes updated `MusicRichPresence` configuration to the lazy local IPC worker.
pub fn update_music_rpc(snapshot: MusicRpcSnapshot) {
    let should_run = snapshot.active && !snapshot.username.is_empty();
    let (mu, cv) = &*DESIRED;
    {
        let mut st = mu.lock().unwrap_or_else(PoisonError::into_inner);
        st.music_rpc = snapshot;
        GENERATION.fetch_add(1, Ordering::AcqRel);
    }
    cv.notify_all();
    if should_run {
        ensure_worker_spawned();
    }
}

/// Application ids of the activities Phencord itself publishes over RPC: `(CustomRPC, music)`.
pub fn own_rpc_app_ids() -> (Option<u64>, Option<u64>) {
    let st = DESIRED.0.lock().unwrap_or_else(PoisonError::into_inner);
    let id = |active: bool, app_id: &str| active.then(|| app_id.parse::<u64>().ok()).flatten();
    (
        id(st.custom_rpc.active, &st.custom_rpc.app_id),
        id(st.music_rpc.active, &st.music_rpc.app_id),
    )
}

fn ensure_worker_spawned() {
    #[cfg(not(test))]
    {
        if WORKER_SPAWNED.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("phencord-rpc-ipc".to_owned())
            .spawn(worker_loop);
    }
}

/// How long the worker waits before it asks Discord again for an application it refused.
#[cfg(not(test))]
const REFUSED_RETRY: Duration = Duration::from_secs(30);

/// Logs a problem and shows it to the user once (until a different one or a success).
#[cfg(not(test))]
fn notice(last: &mut String, text: String) {
    if *last != text {
        log::warn!("rpc_ipc: {text}");
        phencord_backdrop::toast::show_update_toast("Rich Presence", &text);
        *last = text;
    }
}

#[cfg(not(test))]
fn worker_loop() {
    let mut conn: Option<IpcConn> = None;
    let mut connected_app_id = String::new();
    let mut refused_at: Option<std::time::Instant> = None;
    let mut last_notice = String::new();
    let mut last_gen = u64::MAX;
    let mut last_sent_json = String::new();
    let mut nonce_counter = 1u64;
    let mut last_music_poll = std::time::Instant::now()
        .checked_sub(Duration::from_secs(60))
        .unwrap_or_else(std::time::Instant::now);
    let mut cached_music_activity: Option<Value> = None;

    let (mu, cv) = &*DESIRED;

    loop {
        let (cur_gen, custom, music) = {
            let st = mu.lock().unwrap_or_else(PoisonError::into_inner);
            (
                GENERATION.load(Ordering::Acquire),
                st.custom_rpc.clone(),
                st.music_rpc.clone(),
            )
        };

        let gen_changed = cur_gen != last_gen;
        if gen_changed {
            last_gen = cur_gen;
            cached_music_activity = None;
        }

        // Priority: CustomRPC (if active with valid app_id), else MusicRichPresence.
        let desired_target: Option<(String, Option<Value>)> =
            if custom.active && !custom.app_id.is_empty() {
                let act = custom.activity.as_ref().map(to_ipc_activity_payload);
                Some((custom.app_id.clone(), act))
            } else if music.active && !music.username.is_empty() {
                if gen_changed || last_music_poll.elapsed() >= Duration::from_secs(15) {
                    last_music_poll = std::time::Instant::now();
                    cached_music_activity = poll_music_now_playing(&music);
                }
                Some((music.app_id.clone(), cached_music_activity.clone()))
            } else {
                None
            };

        let parked_idle = desired_target.is_none();
        match desired_target {
            None => {
                if let Some(mut c) = conn.take() {
                    let _ = send_set_activity(&mut c, None, &mut nonce_counter);
                    let _ = c.write_frame(IPC_OP_CLOSE, &json!({}));
                }
                connected_app_id.clear();
                last_sent_json.clear();
            }
            Some((app_id, activity)) => {
                if conn.is_none() || connected_app_id != app_id {
                    if let Some(mut old) = conn.take() {
                        let _ = send_set_activity(&mut old, None, &mut nonce_counter);
                        let _ = old.write_frame(IPC_OP_CLOSE, &json!({}));
                    }
                    last_sent_json.clear();
                    let may_ask =
                        gen_changed || refused_at.is_none_or(|t| t.elapsed() >= REFUSED_RETRY);
                    if may_ask {
                        match IpcConn::connect_and_handshake(&app_id) {
                            Ok(new_conn) => {
                                connected_app_id = app_id;
                                conn = Some(new_conn);
                                refused_at = None;
                            }
                            Err(Some(reason)) => {
                                refused_at = Some(std::time::Instant::now());
                                let text =
                                    format!("Discord refused application ID {app_id}: {reason}");
                                notice(&mut last_notice, text);
                            }
                            Err(None) => {}
                        }
                    }
                }
                if let Some(ref mut c) = conn {
                    let next_sig = serde_json::to_string(&activity).unwrap_or_default();
                    let alive = if next_sig != last_sent_json {
                        match send_set_activity(c, activity.as_ref(), &mut nonce_counter) {
                            Ok(None) => {
                                last_sent_json = next_sig;
                                last_notice.clear();
                                true
                            }
                            Ok(Some(reason)) => {
                                last_sent_json = next_sig;
                                let text = format!("Discord did not accept the activity: {reason}");
                                notice(&mut last_notice, text);
                                // Discord keeps the previous activity after a rejected one.
                                send_set_activity(c, None, &mut nonce_counter).is_ok()
                            }
                            Err(_) => false,
                        }
                    } else {
                        // Discord closes the connection on sign-out; reconnect and send again.
                        c.ping().is_ok()
                    };
                    if !alive {
                        conn = None;
                        connected_app_id.clear();
                        last_sent_json.clear();
                    }
                }
            }
        }

        // Park with zero idle wakeups when both RPC plugins are disabled; otherwise wake
        // immediately on config changes or every 5s to reconnect / refresh music polling.
        let mut st = mu.lock().unwrap_or_else(PoisonError::into_inner);
        if parked_idle {
            while GENERATION.load(Ordering::Acquire) == last_gen {
                st = cv.wait(st).unwrap_or_else(PoisonError::into_inner);
            }
        } else if GENERATION.load(Ordering::Acquire) == last_gen {
            let _ = cv
                .wait_timeout(st, Duration::from_secs(5))
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::protocol::IPC_OP_FRAME;
    use super::*;
    use serde_json::json;

    #[test]
    fn encodes_discord_ipc_wire_frame_and_converts_buttons() {
        let raw = json!({
            "name": "Phencord",
            "details": "Coding Rust",
            "state": "In Phoenix",
            "type": 0,
            "buttons": ["Repo"],
            "metadata": { "button_urls": ["https://github.com/aerosstube/phencord"] }
        });
        let ipc = to_ipc_activity_payload(&raw);
        assert_eq!(ipc["buttons"][0]["label"].as_str(), Some("Repo"));
        assert_eq!(
            ipc["buttons"][0]["url"].as_str(),
            Some("https://github.com/aerosstube/phencord")
        );
        assert!(ipc.get("metadata").is_none());

        let frame = encode_ipc_frame(IPC_OP_FRAME, &ipc).expect("valid frame");
        assert_eq!(
            u32::from_le_bytes(frame[0..4].try_into().unwrap()),
            IPC_OP_FRAME
        );
        let len = u32::from_le_bytes(frame[4..8].try_into().unwrap()) as usize;
        assert_eq!(len, frame.len() - 8);
    }

    #[test]
    fn discord_refusals_are_read_from_the_reply() {
        let frame = |v: Value| serde_json::to_vec(&v).unwrap();
        let close = frame(json!({ "code": 4000, "message": "Invalid Client ID" }));
        assert_eq!(
            reply_error(2, &close).as_deref(),
            Some("Invalid Client ID (4000)")
        );
        let error = frame(json!({
            "cmd": "SET_ACTIVITY",
            "evt": "ERROR",
            "data": { "code": 4000, "message": "child \"activity\" fails" },
        }));
        assert_eq!(
            reply_error(IPC_OP_FRAME, &error).as_deref(),
            Some("child \"activity\" fails (4000)")
        );
        let ready = frame(json!({ "cmd": "DISPATCH", "evt": "READY", "data": {} }));
        assert_eq!(reply_error(IPC_OP_FRAME, &ready), None);
        let accepted = frame(json!({ "cmd": "SET_ACTIVITY", "evt": null, "data": {} }));
        assert_eq!(reply_error(IPC_OP_FRAME, &accepted), None);
        assert_eq!(reply_error(4, b"{}"), None);
        assert_eq!(
            reply_error(2, b"not json").as_deref(),
            Some("no reason given")
        );
    }

    #[test]
    fn music_api_url_guard_rejects_ssrf_and_non_https() {
        assert!(is_safe_music_api_url(
            "https://api.listenbrainz.org/1/user/test/playing-now"
        ));
        assert!(is_safe_music_api_url("https://ws.audioscrobbler.com/2.0/"));
        for bad in [
            "http://api.listenbrainz.org/1/user/test",
            "https://localhost/api",
            "https://localhost./api",
            "https://foo.localhost/api",
            "https://intranet/api",
            "https://127.0.0.1/api",
            "https://127.1/api",
            "https://0177.0.0.1/api",
            "https://0x7f.0.0.1/api",
            "https://100.64.0.1/api",
            "https://169.254.169.254/latest/meta-data",
            "https://192.168.1.5/api",
            "https://[::1]/api",
            "https://[::ffff:127.0.0.1]/api",
            "https://[::ffff:169.254.169.254]/api",
            "https://[::127.0.0.1]/api",
            "https://[fd00::1]/api",
            "https://[fe80::1]/api",
            "file:///etc/passwd",
        ] {
            assert!(
                !is_safe_music_api_url(bad),
                "expected music API URL to be rejected: {bad:?}"
            );
        }
    }
}
