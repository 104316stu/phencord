//! Pure-safe Wave 3 host bridge for `host-http`, `host-actions`,
//! `host-composer::composer-replace`, and `host-system::open-url`.

#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use phencord_sdk::types::HostError;
use phencord_sdk::types_v2_rest::RestResponse;
use phencord_sdk::types_v2_wave3::{HttpMethod, HttpRequest};
use phencord_wasm_host::security_v2::{validate_public_https_url, MAX_COMPOSER_INSERT_BYTES, MAX_URL_BYTES};
use phencord_wasm_host::security_v2_http::{HttpFetchMethod, HttpFetchRequest, HttpHeader};
use phencord_wasm_host::security_v2_ops::{is_valid_emoji_segment, is_valid_snowflake};
use phencord_wasm_host::security_v2_wave3::{
    validate_download_filename, validate_guild_ids_batch, validate_message_content,
    MAX_DOWNLOAD_BYTES,
};
use serde_json::{json, Value};

use super::rest_store_bridge::encode_reaction_emoji_segment;
use super::state::{self, RequestKind};
use super::{attachment_fetch, http_fetch};
use crate::plugins::api::actions::Method;

const MAX_REST_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_DOWNLOAD_WORKERS: usize = 2;
const MAX_DOWNLOAD_QUEUE: usize = 8;
const WORKER_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

enum DownloadJob {
    Bytes {
        filename: String,
        data: Vec<u8>,
    },
    Attachment {
        plugin_id: String,
        req_id: u64,
        cancelled: Arc<AtomicBool>,
        url: String,
        filename_hint: Option<String>,
    },
}

#[derive(Default)]
struct DownloadPoolState {
    queue: VecDeque<DownloadJob>,
    workers: usize,
}

struct DownloadPool {
    state: Mutex<DownloadPoolState>,
    cv: Condvar,
}

static DOWNLOAD_POOL: LazyLock<DownloadPool> = LazyLock::new(|| DownloadPool {
    state: Mutex::new(DownloadPoolState::default()),
    cv: Condvar::new(),
});

fn enqueue_download_job(job: DownloadJob) -> bool {
    let need_worker = {
        let mut st = DOWNLOAD_POOL.state.lock().unwrap_or_else(PoisonError::into_inner);
        if st.queue.len() >= MAX_DOWNLOAD_QUEUE {
            return false;
        }
        st.queue.push_back(job);
        let spawn = st.workers < MAX_DOWNLOAD_WORKERS && st.workers < st.queue.len();
        if spawn {
            st.workers += 1;
        }
        spawn
    };
    if need_worker {
        let spawned = thread::Builder::new()
            .name("phencord-wasm-dl".to_owned())
            .spawn(download_worker_loop);
        if spawned.is_err() {
            let mut st = DOWNLOAD_POOL.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.workers = st.workers.saturating_sub(1);
            let _ = st.queue.pop_back();
            return false;
        }
    }
    DOWNLOAD_POOL.cv.notify_one();
    true
}

fn download_worker_loop() {
    loop {
        let job = {
            let mut st = DOWNLOAD_POOL.state.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if let Some(job) = st.queue.pop_front() {
                    break job;
                }
                let (next, res) = DOWNLOAD_POOL
                    .cv
                    .wait_timeout(st, WORKER_IDLE_TIMEOUT)
                    .unwrap_or_else(PoisonError::into_inner);
                st = next;
                if res.timed_out() && st.queue.is_empty() {
                    st.workers = st.workers.saturating_sub(1);
                    return;
                }
            }
        };
        match job {
            DownloadJob::Bytes { filename, data } => {
                #[cfg(not(test))]
                if let Err(err) = crate::actions::save_bytes_to_downloads(&filename, &data) {
                    log::warn!("wasm_v2_io: save_bytes_to_downloads failed: {err}");
                }
                #[cfg(test)]
                let _ = (filename, data);
            }
            DownloadJob::Attachment {
                plugin_id,
                req_id,
                cancelled,
                url,
                filename_hint,
            } => {
                if cancelled.load(Ordering::Acquire) {
                    state::abort_request(req_id);
                    continue;
                }
                #[cfg(not(test))]
                let saved =
                    crate::actions::save_attachment_to_downloads(&url, filename_hint.as_deref())
                        .is_ok();
                #[cfg(test)]
                let saved = {
                    let _ = (url, filename_hint);
                    true
                };
                if cancelled.load(Ordering::Acquire) || !state::finish_request(req_id, &plugin_id) {
                    continue;
                }
                let status_code = if saved { 200 } else { 0 };
                let body_json = if saved {
                    r#"{"saved":true}"#.to_owned()
                } else {
                    r#"{"saved":false}"#.to_owned()
                };
                state::dispatch_rest_response(
                    &plugin_id,
                    req_id,
                    Ok(RestResponse {
                        status_code,
                        body_json,
                    }),
                );
            }
        }
    }
}

fn dispatch_rest_action(
    plugin_id: &str,
    method: Method,
    path: String,
    body: Option<Value>,
) -> Result<u64, HostError> {
    if crate::rest_intercept::is_blacklisted_path(&path) {
        return Err(HostError::PermissionDenied);
    }
    let (req_id, cancelled) = state::alloc_request(plugin_id, RequestKind::Rest)?;
    let pid = plugin_id.to_owned();
    let queued = crate::actions::rest(method, &path, body, move |res| {
        if cancelled.load(Ordering::Acquire) || !state::finish_request(req_id, &pid) {
            return;
        }
        let mapped = match res {
            Ok(resp) if resp.body.len() > MAX_REST_RESPONSE_BYTES => Err(HostError::LimitExceeded),
            Ok(resp) => String::from_utf8(resp.body)
                .map(|body_json| RestResponse {
                    status_code: resp.status,
                    body_json,
                })
                .map_err(|_| HostError::Internal),
            Err(_) => Err(HostError::Internal),
        };
        state::dispatch_rest_response(&pid, req_id, mapped);
    });
    if !queued {
        state::abort_request(req_id);
        return Err(HostError::Unavailable);
    }
    Ok(req_id)
}

fn consume_required_gesture(plugin_id: &str, token: u64) -> Result<(), HostError> {
    if crate::native_input::keybinds::consume_gesture_token(plugin_id, token) {
        Ok(())
    } else {
        Err(HostError::PermissionDenied)
    }
}

fn consume_optional_gesture(plugin_id: &str, token: Option<u64>) -> Result<(), HostError> {
    match token {
        Some(t) => consume_required_gesture(plugin_id, t),
        None => Ok(()),
    }
}

pub(crate) fn composer_replace(_plugin_id: &str, text: &str) -> Result<(), HostError> {
    if text.len() > MAX_COMPOSER_INSERT_BYTES {
        return Err(HostError::LimitExceeded);
    }
    if crate::actions::composer_replace(text) {
        Ok(())
    } else {
        Err(HostError::Unavailable)
    }
}

pub(crate) fn open_url(_plugin_id: &str, url: &str) -> Result<(), HostError> {
    let validated = validate_public_https_url(url, MAX_URL_BYTES)?;
    if crate::actions::open_url(&validated) {
        Ok(())
    } else {
        Err(HostError::Unavailable)
    }
}

pub(crate) fn http_fetch_submit(plugin_id: &str, req: &HttpRequest) -> Result<u64, HostError> {
    let method = match req.method {
        HttpMethod::Get => HttpFetchMethod::Get,
        HttpMethod::Post => HttpFetchMethod::Post,
        HttpMethod::Put => HttpFetchMethod::Put,
        HttpMethod::Delete => HttpFetchMethod::Delete,
    };
    let sec_req = HttpFetchRequest {
        method,
        url: req.url.clone(),
        headers: req
            .headers
            .iter()
            .map(|h| HttpHeader {
                name: h.name.clone(),
                value: h.value.clone(),
            })
            .collect(),
        body: req.body.clone(),
        timeout_ms: req.timeout_ms,
    };
    http_fetch::submit_http_fetch(plugin_id, &sec_req, &[])
}

pub(crate) fn http_fetch_cancel(plugin_id: &str, req_id: u64) -> Result<(), HostError> {
    http_fetch::cancel_http_fetch(plugin_id, req_id)
}

pub(crate) fn send_message(
    plugin_id: &str,
    channel_id: &str,
    content: &str,
    reply_to_message_id: Option<&str>,
    gesture_token: Option<u64>,
) -> Result<u64, HostError> {
    if !is_valid_snowflake(channel_id)
        || reply_to_message_id.is_some_and(|r| !is_valid_snowflake(r))
    {
        return Err(HostError::InvalidArgument);
    }
    validate_message_content(content)?;
    consume_optional_gesture(plugin_id, gesture_token)?;
    let mut payload = json!({
        "content": content,
        "allowed_mentions": { "parse": [], "replied_user": false },
    });
    if let (Some(reply_id), Some(obj)) = (reply_to_message_id, payload.as_object_mut()) {
        obj.insert(
            "message_reference".to_owned(),
            json!({
                "channel_id": channel_id,
                "message_id": reply_id,
                "fail_if_not_exists": false,
            }),
        );
    }
    let path = format!("/channels/{channel_id}/messages");
    dispatch_rest_action(plugin_id, Method::Post, path, Some(payload))
}

pub(crate) fn edit_message(
    plugin_id: &str,
    channel_id: &str,
    message_id: &str,
    content: &str,
    gesture_token: u64,
) -> Result<u64, HostError> {
    if !is_valid_snowflake(channel_id) || !is_valid_snowflake(message_id) {
        return Err(HostError::InvalidArgument);
    }
    validate_message_content(content)?;
    consume_required_gesture(plugin_id, gesture_token)?;
    let path = format!("/channels/{channel_id}/messages/{message_id}");
    dispatch_rest_action(plugin_id, Method::Patch, path, Some(json!({ "content": content })))
}

pub(crate) fn delete_message(
    plugin_id: &str,
    channel_id: &str,
    message_id: &str,
    gesture_token: u64,
) -> Result<u64, HostError> {
    if !is_valid_snowflake(channel_id) || !is_valid_snowflake(message_id) {
        return Err(HostError::InvalidArgument);
    }
    consume_required_gesture(plugin_id, gesture_token)?;
    let path = format!("/channels/{channel_id}/messages/{message_id}");
    dispatch_rest_action(plugin_id, Method::Delete, path, None)
}

pub(crate) fn set_reaction(
    plugin_id: &str,
    channel_id: &str,
    message_id: &str,
    emoji: &str,
    add: bool,
    gesture_token: Option<u64>,
) -> Result<u64, HostError> {
    if !is_valid_snowflake(channel_id)
        || !is_valid_snowflake(message_id)
        || !is_valid_emoji_segment(emoji)
    {
        return Err(HostError::InvalidArgument);
    }
    consume_optional_gesture(plugin_id, gesture_token)?;
    let encoded = encode_reaction_emoji_segment(emoji);
    if encoded.is_empty() {
        return Err(HostError::InvalidArgument);
    }
    let path = format!("/channels/{channel_id}/messages/{message_id}/reactions/{encoded}/@me");
    let method = if add { Method::Put } else { Method::Delete };
    dispatch_rest_action(plugin_id, method, path, None)
}

pub(crate) fn mark_channel_read(_plugin_id: &str, channel_id: &str) -> Result<(), HostError> {
    if !is_valid_snowflake(channel_id) {
        return Err(HostError::InvalidArgument);
    }
    let id = channel_id.parse::<u64>().map_err(|_| HostError::InvalidArgument)?;
    if id == 0 {
        return Err(HostError::InvalidArgument);
    }
    if crate::actions::mark_channel_read(id) {
        Ok(())
    } else {
        Err(HostError::Unavailable)
    }
}

pub(crate) fn mark_guilds_read(_plugin_id: &str, guild_ids: &[String]) -> Result<(), HostError> {
    let ids = validate_guild_ids_batch(guild_ids)?;
    if crate::actions::mark_guilds_read(&ids) {
        Ok(())
    } else {
        Err(HostError::Unavailable)
    }
}

pub(crate) fn save_bytes_to_downloads(
    _plugin_id: &str,
    filename: &str,
    data: &[u8],
) -> Result<bool, HostError> {
    if data.len() > MAX_DOWNLOAD_BYTES {
        return Err(HostError::LimitExceeded);
    }
    validate_download_filename(filename)?;
    let queued = enqueue_download_job(DownloadJob::Bytes {
        filename: filename.to_owned(),
        data: data.to_vec(),
    });
    if queued {
        Ok(true)
    } else {
        Err(HostError::LimitExceeded)
    }
}

pub(crate) fn save_attachment_to_downloads(
    plugin_id: &str,
    url: &str,
    filename_hint: Option<&str>,
) -> Result<u64, HostError> {
    if !attachment_fetch::is_valid_attachment_url(url) {
        return Err(HostError::InvalidArgument);
    }
    if let Some(hint) = filename_hint {
        validate_download_filename(hint)?;
    }
    let (req_id, cancelled) = state::alloc_request(plugin_id, RequestKind::Download)?;
    let queued = enqueue_download_job(DownloadJob::Attachment {
        plugin_id: plugin_id.to_owned(),
        req_id,
        cancelled,
        url: url.to_owned(),
        filename_hint: filename_hint.map(str::to_owned),
    });
    if !queued {
        state::abort_request(req_id);
        return Err(HostError::LimitExceeded);
    }
    Ok(req_id)
}
