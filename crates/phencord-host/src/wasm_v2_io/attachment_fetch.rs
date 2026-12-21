//! SSRF-safe Discord CDN attachment downloader (`fetch_attachment`).
//!
//! Enforces `https://` only, exact Discord CDN host allowlist, port `443`,
//! `redirects(0)`, `10 s` connect/read timeout, DNS IP filtering against
//! private/loopback/link-local ranges, bounded worker count (`<= 4`), streaming
//! `<= 512 KiB` body cap, and cooperative cancellation via `cancel_request`.

#![forbid(unsafe_code)]
// Glue entrypoints consumed by `wasm_bridge` after Stage 0C-1 merges.
#![cfg_attr(not(test), allow(dead_code))]

use std::{
   io::{
      self,
      Read,
   },
   net::{
      IpAddr,
      SocketAddr,
      ToSocketAddrs,
   },
   sync::atomic::{
      AtomicBool,
      AtomicUsize,
      Ordering,
   },
   time::Duration,
};

use phencord_sdk::{
   types::HostError,
   types_v2_rest::AttachmentPayload,
};
pub(crate) use phencord_wasm_host::security_v2::ALLOWED_ATTACHMENT_HOSTS as ALLOWED_CDN_HOSTS;
use phencord_wasm_host::security_v2::{
   MAX_ATTACHMENT_BYTES,
   is_blocked_ipv4,
   is_blocked_ipv6,
};

use super::state::{
   self,
   RequestKind,
};

pub(crate) const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const MAX_FETCH_WORKERS: usize = 4;
const CHUNK_BYTES: usize = 16 * 1024;
const MAX_CONTENT_TYPE_BYTES: usize = 128;

static ACTIVE_WORKERS: AtomicUsize = AtomicUsize::new(0);

struct WorkerPermit;

impl WorkerPermit {
   fn acquire() -> Result<Self, HostError> {
      let mut cur = ACTIVE_WORKERS.load(Ordering::Acquire);
      loop {
         if cur >= MAX_FETCH_WORKERS {
            return Err(HostError::LimitExceeded);
         }
         match ACTIVE_WORKERS.compare_exchange_weak(
            cur,
            cur + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
         ) {
            Ok(_) => return Ok(Self),
            Err(next) => cur = next,
         }
      }
   }
}

impl Drop for WorkerPermit {
   fn drop(&mut self) {
      ACTIVE_WORKERS.fetch_sub(1, Ordering::AcqRel);
   }
}

/// Validates that `url` is `https://` on port `443` (or default), has no
/// userinfo, and targets an exact Discord CDN hostname in
/// [`ALLOWED_CDN_HOSTS`].
pub(crate) fn is_valid_attachment_url(raw: &str) -> bool {
   phencord_wasm_host::security_v2::is_valid_attachment_url(raw)
}

pub(crate) fn is_blocked_ip(ip: IpAddr) -> bool {
   match ip {
      IpAddr::V4(v4) => is_blocked_ipv4(v4),
      IpAddr::V6(v6) => is_blocked_ipv6(v6),
   }
}

/// Filters resolved socket addresses, failing closed if empty or if any IP is
/// private, loopback, link-local, CGNAT, multicast, or transition-encoded.
pub(crate) fn filter_public_socket_addrs(
   addrs: impl IntoIterator<Item = SocketAddr>,
) -> io::Result<Vec<SocketAddr>> {
   let resolved: Vec<SocketAddr> = addrs.into_iter().collect();
   if resolved.is_empty() {
      return Err(io::Error::new(
         io::ErrorKind::NotFound,
         "host resolved to no addresses",
      ));
   }
   if resolved.iter().any(|addr| is_blocked_ip(addr.ip())) {
      return Err(io::Error::new(
         io::ErrorKind::PermissionDenied,
         "host resolved to a blocked IP address",
      ));
   }
   Ok(resolved)
}

fn resolve_public_socket_addrs(netloc: &str) -> io::Result<Vec<SocketAddr>> {
   let iter = netloc.to_socket_addrs()?;
   filter_public_socket_addrs(iter)
}

fn build_cdn_agent(timeout: Duration) -> ureq::Agent {
   ureq::AgentBuilder::new()
      .resolver(resolve_public_socket_addrs)
      .https_only(true)
      .try_proxy_from_env(false)
      .timeout(timeout)
      .timeout_connect(timeout)
      .timeout_read(timeout)
      .timeout_write(timeout)
      .redirects(0)
      .build()
}

/// Streams `reader` strictly up to `max_bytes`, checking `cancelled` before
/// every chunk so cancelled or oversized responses stop immediately.
pub(crate) fn read_bounded_cancelable<R: Read>(
   mut reader: R,
   max_bytes: usize,
   cancelled: &AtomicBool,
) -> Result<Vec<u8>, HostError> {
   let mut out = Vec::new();
   let mut chunk = [0u8; CHUNK_BYTES];
   loop {
      if cancelled.load(Ordering::Acquire) {
         return Err(HostError::Unavailable);
      }
      let remaining = max_bytes.saturating_sub(out.len());
      let want = (remaining.saturating_add(1)).min(chunk.len());
      let n = reader
         .read(&mut chunk[..want])
         .map_err(|_| HostError::Internal)?;
      if n == 0 {
         break;
      }
      if out.len().saturating_add(n) > max_bytes {
         return Err(HostError::LimitExceeded);
      }
      out.extend_from_slice(&chunk[..n]);
   }
   Ok(out)
}

fn sanitize_content_type(raw: Option<&str>) -> Option<String> {
   let ct = raw?.trim();
   if ct.is_empty()
      || ct.len() > MAX_CONTENT_TYPE_BYTES
      || ct.bytes().any(|b| b <= 0x1F || b == 0x7F)
   {
      return None;
   }
   Some(ct.to_owned())
}

fn execute_fetch(
   agent: &ureq::Agent,
   url: &str,
   max_bytes: usize,
   cancelled: &AtomicBool,
) -> Result<AttachmentPayload, HostError> {
   if cancelled.load(Ordering::Acquire) {
      return Err(HostError::Unavailable);
   }
   let resp = agent.get(url).call().map_err(|err| {
      match err {
         ureq::Error::Status(..) => HostError::Unavailable,
         ureq::Error::Transport(_) => HostError::Internal,
      }
   })?;
   let status = resp.status();
   if !(200..300).contains(&status) {
      return Err(HostError::Unavailable);
   }
   if let Some(cl) = resp
      .header("Content-Length")
      .and_then(|v| v.trim().parse::<usize>().ok())
   {
      if cl > max_bytes {
         return Err(HostError::LimitExceeded);
      }
   }
   let content_type = sanitize_content_type(resp.header("Content-Type"));
   let bytes = read_bounded_cancelable(resp.into_reader(), max_bytes, cancelled)?;
   Ok(AttachmentPayload {
      content_type,
      bytes,
   })
}

/// Validates `url`, allocates a cancellable handle, and downloads up to
/// `max_bytes` (`<= MAX_ATTACHMENT_BYTES`) on a bounded SSRF-safe worker
/// thread, invoking `on_done` only if the plugin request was not revoked.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn fetch_bounded_cdn_bytes(
   plugin_id: &str,
   url: &str,
   max_bytes: usize,
   on_done: impl FnOnce(Result<AttachmentPayload, HostError>) + Send + 'static,
) -> bool {
   if !is_valid_attachment_url(url) || max_bytes == 0 || max_bytes > MAX_ATTACHMENT_BYTES {
      return false;
   }
   let Ok(permit) = WorkerPermit::acquire() else {
      return false;
   };
   let Ok((req_id, cancelled)) = state::alloc_request(plugin_id, RequestKind::Attachment) else {
      return false;
   };
   let pid = plugin_id.to_owned();
   let url_owned = url.to_owned();

   let spawned = std::thread::Builder::new()
      .name("phencord-cdn-bytes".to_owned())
      .spawn(move || {
         let _permit = permit;
         let agent = build_cdn_agent(FETCH_TIMEOUT);
         let result = execute_fetch(&agent, &url_owned, max_bytes, &cancelled);
         if state::finish_request(req_id, &pid) {
            on_done(result);
         }
      });

   if spawned.is_err() {
      state::abort_request(req_id);
      return false;
   }
   true
}

/// Validates `url`, allocates a cancellable handle, and downloads up to
/// `512 KiB` on a bounded worker thread.
pub(crate) fn fetch_attachment(plugin_id: &str, url: &str) -> Result<u64, HostError> {
   if !is_valid_attachment_url(url) {
      return Err(HostError::InvalidArgument);
   }
   let permit = WorkerPermit::acquire()?;
   let (req_id, cancelled) = state::alloc_request(plugin_id, RequestKind::Attachment)?;
   let pid = plugin_id.to_owned();
   let url_owned = url.to_owned();

   let spawned = std::thread::Builder::new()
      .name("phencord-cdn-fetch".to_owned())
      .spawn(move || {
         let _permit = permit;
         let agent = build_cdn_agent(FETCH_TIMEOUT);
         let result = execute_fetch(&agent, &url_owned, MAX_ATTACHMENT_BYTES, &cancelled);
         if state::finish_request(req_id, &pid) {
            state::dispatch_attachment_response(&pid, req_id, result);
         }
      });

   if spawned.is_err() {
      state::abort_request(req_id);
      return Err(HostError::Internal);
   }
   Ok(req_id)
}

#[cfg(test)]
pub(crate) fn active_worker_count() -> usize {
   ACTIVE_WORKERS.load(Ordering::Acquire)
}

#[cfg(test)]
pub(crate) fn fetch_loopback_for_tests(
   url: &str,
   max_bytes: usize,
   cancelled: &AtomicBool,
) -> Result<AttachmentPayload, HostError> {
   let agent = ureq::AgentBuilder::new()
      .timeout_connect(Duration::from_secs(5))
      .timeout_read(Duration::from_secs(5))
      .redirects(0)
      .build();
   execute_fetch(&agent, url, max_bytes, cancelled)
}

#[cfg(test)]
pub(crate) fn fetch_loopback_with_timeout_for_tests(
   url: &str,
   timeout: Duration,
   max_bytes: usize,
   cancelled: &AtomicBool,
) -> Result<AttachmentPayload, HostError> {
   let agent = ureq::AgentBuilder::new()
      .timeout(timeout)
      .timeout_connect(timeout)
      .timeout_read(timeout)
      .timeout_write(timeout)
      .redirects(0)
      .build();
   execute_fetch(&agent, url, max_bytes, cancelled)
}

#[cfg(test)]
pub(crate) fn cdn_agent_rejects_http_for_tests(url: &str) -> Result<AttachmentPayload, HostError> {
   let agent = build_cdn_agent(Duration::from_secs(2));
   execute_fetch(&agent, url, MAX_ATTACHMENT_BYTES, &AtomicBool::new(false))
}

#[cfg(test)]
pub(crate) fn fetch_attachment_with_custom_agent_for_tests(
   plugin_id: &str,
   url: &str,
   cancelled: std::sync::Arc<AtomicBool>,
   req_id: u64,
   max_bytes: usize,
) -> Result<(), HostError> {
   let agent = ureq::AgentBuilder::new()
      .timeout_connect(Duration::from_secs(5))
      .timeout_read(Duration::from_secs(5))
      .redirects(0)
      .build();
   let res = execute_fetch(&agent, url, max_bytes, &cancelled);
   if state::finish_request(req_id, plugin_id) {
      state::dispatch_attachment_response(plugin_id, req_id, res);
   }
   Ok(())
}
