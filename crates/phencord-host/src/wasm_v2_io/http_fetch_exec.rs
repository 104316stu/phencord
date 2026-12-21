//! HTTP worker execution loop and bounded response reader for `http_fetch`.

#![forbid(unsafe_code)]

use std::{
   io::{
      self,
      Read,
   },
   net::{
      SocketAddr,
      ToSocketAddrs,
   },
   sync::{
      Arc,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_sdk::types::HostError;
use phencord_wasm_host::security_v2_http::{
   HttpFetchMethod,
   HttpFetchResponse,
   HttpHeader,
   MAX_HTTP_ERROR_BODY_BYTES,
   MAX_HTTP_HEADER_VALUE_BYTES,
   ValidatedHttpRequest,
};

use super::{
   super::attachment_fetch::filter_public_socket_addrs,
   EngineInner,
   RunningSlotGuard,
};

const CHUNK_BYTES: usize = 16 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const READ_SLICE_TIMEOUT: Duration = Duration::from_secs(3);
const WORKER_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_USER_AGENT: &str = concat!("phencord-wasm/", env!("CARGO_PKG_VERSION"));
const SAFE_RESPONSE_HEADERS: &[&str] = &["content-type", "retry-after", "content-length"];

pub(super) fn worker_loop(inner: Arc<EngineInner>) {
   loop {
      let job = {
         let mut st = inner.lock();
         loop {
            if st.shutdown {
               st.worker_count = st.worker_count.saturating_sub(1);
               return;
            }
            if let Some(job) = st.queue.pop_front() {
               if let Some(active) = st.in_flight.get_mut(&job.req_id) {
                  active.queued = false;
               }
               break job;
            }
            let (next_st, timeout_res) = inner
               .cv
               .wait_timeout(st, WORKER_IDLE_TIMEOUT)
               .unwrap_or_else(PoisonError::into_inner);
            st = next_st;
            if timeout_res.timed_out() && st.queue.is_empty() {
               st.worker_count = st.worker_count.saturating_sub(1);
               return;
            }
         }
      };
      let mut guard = RunningSlotGuard {
         inner:     Arc::clone(&inner),
         req_id:    job.req_id,
         plugin_id: job.plugin_id.clone(),
         host:      job.request.host.clone(),
         finished:  false,
      };
      let response = if job.cancelled.load(Ordering::Acquire) {
         HttpFetchResponse::transport_error(HostError::Unavailable)
      } else {
         execute_http_request(
            &inner.build_agent(job.request.timeout),
            &job.request,
            &job.cancelled,
         )
      };
      guard.finished = true;
      inner.finish_and_maybe_dispatch(&job, response);
   }
}

pub(super) fn resolve_public_socket_addrs(netloc: &str) -> io::Result<Vec<SocketAddr>> {
   filter_public_socket_addrs(netloc.to_socket_addrs()?)
}

pub(super) fn build_public_agent(timeout: Duration) -> ureq::Agent {
   build_agent_with_resolver(timeout, true, resolve_public_socket_addrs)
}

pub(super) fn build_agent_with_resolver(
   timeout: Duration,
   https_only: bool,
   resolver: impl ureq::Resolver + 'static,
) -> ureq::Agent {
   ureq::AgentBuilder::new()
      .resolver(resolver)
      .https_only(https_only)
      .try_proxy_from_env(false)
      .redirects(0)
      .timeout(timeout)
      .timeout_connect(CONNECT_TIMEOUT.min(timeout))
      .timeout_write(WRITE_TIMEOUT.min(timeout))
      .timeout_read(READ_SLICE_TIMEOUT.min(timeout))
      .build()
}

fn collect_safe_response_headers(resp: &ureq::Response) -> Vec<HttpHeader> {
   SAFE_RESPONSE_HEADERS
      .iter()
      .filter_map(|&name| {
         let val = resp.header(name)?.trim();
         (!val.is_empty()
            && val.len() <= MAX_HTTP_HEADER_VALUE_BYTES
            && !val.bytes().any(|b| b <= 0x1F || b == 0x7F))
         .then(|| {
            HttpHeader {
               name:  name.to_owned(),
               value: val.to_owned(),
            }
         })
      })
      .collect()
}

/// Streams `reader` through a `Take` cap, enforcing `cancelled` and `deadline`
/// on every chunk. When `error_on_overflow` is true, exceeding `max_bytes`
/// returns `LimitExceeded`; otherwise the response is truncated at `max_bytes`.
fn read_bounded_inner<R: Read>(
   reader: R,
   max_bytes: usize,
   cancelled: &AtomicBool,
   deadline: Instant,
   error_on_overflow: bool,
) -> Result<Vec<u8>, HostError> {
   let take_len = if error_on_overflow {
      max_bytes.saturating_add(1)
   } else {
      max_bytes
   };
   let mut limited = reader.take(u64::try_from(take_len).unwrap_or(u64::MAX));
   let mut out = Vec::new();
   let mut chunk = [0u8; CHUNK_BYTES];
   loop {
      if cancelled.load(Ordering::Acquire) || Instant::now() >= deadline {
         return Err(HostError::Unavailable);
      }
      let n = match limited.read(&mut chunk) {
         Ok(n) => n,
         Err(err) => {
            if !error_on_overflow {
               break;
            }
            let timed_out = matches!(
               err.kind(),
               io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            );
            return Err(
               if cancelled.load(Ordering::Acquire) || Instant::now() >= deadline || timed_out {
                  HostError::Unavailable
               } else {
                  HostError::Internal
               },
            );
         },
      };
      if cancelled.load(Ordering::Acquire) || Instant::now() >= deadline {
         return Err(HostError::Unavailable);
      }
      if n == 0 {
         break;
      }
      if error_on_overflow && out.len().saturating_add(n) > max_bytes {
         return Err(HostError::LimitExceeded);
      }
      out.extend_from_slice(&chunk[..n]);
   }
   Ok(out)
}

pub(crate) fn read_bounded_cancelable_deadline<R: Read>(
   reader: R,
   max_bytes: usize,
   cancelled: &AtomicBool,
   deadline: Instant,
) -> Result<Vec<u8>, HostError> {
   read_bounded_inner(reader, max_bytes, cancelled, deadline, true)
}

pub(crate) fn execute_http_request(
   agent: &ureq::Agent,
   req: &ValidatedHttpRequest,
   cancelled: &AtomicBool,
) -> HttpFetchResponse {
   if cancelled.load(Ordering::Acquire) {
      return HttpFetchResponse::transport_error(HostError::Unavailable);
   }
   let deadline = Instant::now() + req.timeout;
   let mut ureq_req = match req.method {
      HttpFetchMethod::Get => agent.get(&req.url),
      HttpFetchMethod::Post => agent.post(&req.url),
      HttpFetchMethod::Put => agent.put(&req.url),
      HttpFetchMethod::Delete => agent.delete(&req.url),
   };
   let mut has_ua = false;
   for header in &req.headers {
      has_ua |= header.name.eq_ignore_ascii_case("user-agent");
      ureq_req = ureq_req.set(&header.name, &header.value);
   }
   if !has_ua {
      ureq_req = ureq_req.set("user-agent", DEFAULT_USER_AGENT);
   }

   let result = match req.body {
      Some(ref bytes) if req.method.allows_body() => ureq_req.send_bytes(bytes),
      _ => ureq_req.call(),
   };
   let (status, resp, is_error_status) = match result {
      Ok(r) => (r.status(), r, false),
      Err(ureq::Error::Status(code, r)) => (code, r, true),
      Err(ureq::Error::Transport(_)) => {
         return HttpFetchResponse::transport_error(HostError::Unavailable);
      },
   };
   let headers = collect_safe_response_headers(&resp);
   if (300..400).contains(&status) {
      return HttpFetchResponse {
         status,
         headers,
         body: Vec::new(),
         error: None,
      };
   }
   if !is_error_status
      && resp
         .header("Content-Length")
         .and_then(|v| v.trim().parse::<usize>().ok())
         .is_some_and(|cl| cl > req.max_resp_bytes)
   {
      return HttpFetchResponse::transport_error(HostError::LimitExceeded);
   }
   let cap = if is_error_status {
      MAX_HTTP_ERROR_BODY_BYTES.min(req.max_resp_bytes)
   } else {
      req.max_resp_bytes
   };
   match read_bounded_inner(
      resp.into_reader(),
      cap,
      cancelled,
      deadline,
      !is_error_status,
   ) {
      Ok(body) => {
         HttpFetchResponse {
            status,
            headers,
            body,
            error: None,
         }
      },
      Err(err) => HttpFetchResponse::transport_error(err),
   }
}
