//! SSRF-hardened async off-UI-thread public HTTPS fetch engine (`host-http`).
//!
//! Enforces `https://` only, port `443`, exact host allowlist (plus validated
//! user overrides), Discord-domain denial, DNS-pinned IP filtering against
//! RFC1918/loopback/link-local/NAT64/Teredo/ULA/doc/benchmark/discard/ORCHIDv2,
//! `redirects(0)`, `try_proxy_from_env(false)`, zero cookies, forbidden header
//! filtering, per-plugin rate limiting (`10 req/min`, burst `4`), bounded
//! concurrency (`<= 2` per plugin, `<= 2` per host, `<= 8` global), wall-clock
//! deadline (`<= 10 s`), streaming `Take`-capped body read (`<= 512 KiB`), and
//! deterministic cancellation on plugin disable/unload.

#![forbid(unsafe_code)]
// Glue entrypoints consumed by `wasm_bridge` once WIT v0.2 `host-http` is wired.
#![cfg_attr(not(test), allow(dead_code))]

use std::{
   collections::{
      BTreeMap,
      VecDeque,
   },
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
      Condvar,
      LazyLock,
      Mutex,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   thread,
   time::{
      Duration,
      Instant,
   },
};

use phencord_sdk::types::HostError;
use phencord_wasm_host::{
   TokenBucket,
   security_v2_http::{
      CustomHttpHostRule,
      HttpFetchMethod,
      HttpFetchRequest,
      HttpFetchResponse,
      HttpHeader,
      MAX_HTTP_ERROR_BODY_BYTES,
      MAX_HTTP_HEADER_VALUE_BYTES,
      MAX_IN_FLIGHT_HTTP_GLOBAL,
      MAX_IN_FLIGHT_HTTP_PER_HOST,
      MAX_IN_FLIGHT_HTTP_PER_PLUGIN,
      ValidatedHttpRequest,
      new_http_rate_limiter,
      validate_http_request,
   },
};

use super::attachment_fetch::filter_public_socket_addrs;

pub(crate) const MAX_HTTP_WORKERS: usize = 4;
const CHUNK_BYTES: usize = 16 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const READ_SLICE_TIMEOUT: Duration = Duration::from_secs(3);
const WORKER_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_USER_AGENT: &str = "phencord-wasm/0.2.0";
const SAFE_RESPONSE_HEADERS: &[&str] = &["content-type", "retry-after", "content-length"];

pub(crate) type OnHttpResponseCallback = Arc<dyn Fn(&str, u64, HttpFetchResponse) + Send + Sync>;

#[cfg(test)]
type AgentFactory = Arc<dyn Fn(Duration) -> ureq::Agent + Send + Sync>;

/// Configurable concurrency caps (defaults match Wave 3 host-http spec).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HttpFetchLimits {
   pub(crate) max_per_plugin: usize,
   pub(crate) max_per_host:   usize,
   pub(crate) max_global:     usize,
   pub(crate) max_workers:    usize,
}

impl Default for HttpFetchLimits {
   fn default() -> Self {
      Self {
         max_per_plugin: MAX_IN_FLIGHT_HTTP_PER_PLUGIN,
         max_per_host:   MAX_IN_FLIGHT_HTTP_PER_HOST,
         max_global:     MAX_IN_FLIGHT_HTTP_GLOBAL,
         max_workers:    MAX_HTTP_WORKERS,
      }
   }
}

struct ActiveRequest {
   plugin_id: String,
   host:      String,
   cancelled: Arc<AtomicBool>,
   queued:    bool,
}

struct QueuedJob {
   req_id:     u64,
   plugin_id:  String,
   generation: u64,
   request:    ValidatedHttpRequest,
   cancelled:  Arc<AtomicBool>,
}

#[derive(Default)]
struct PoolState {
   next_req_id:         u64,
   in_flight:           BTreeMap<u64, ActiveRequest>,
   per_plugin_active:   BTreeMap<String, usize>,
   per_host_active:     BTreeMap<String, usize>,
   per_plugin_limiters: BTreeMap<String, TokenBucket>,
   plugin_generations:  BTreeMap<String, u64>,
   queue:               VecDeque<QueuedJob>,
   worker_count:        usize,
   shutdown:            bool,
}

impl PoolState {
   fn dec_counts(&mut self, plugin_id: &str, host: &str) {
      for (map, key) in [
         (&mut self.per_plugin_active, plugin_id),
         (&mut self.per_host_active, host),
      ] {
         if let Some(c) = map.get_mut(key) {
            *c = c.saturating_sub(1);
            if *c == 0 {
               map.remove(key);
            }
         }
      }
   }

   fn drop_queued(&mut self, req_ids: impl IntoIterator<Item = u64>) {
      for req_id in req_ids {
         if let Some(entry) = self.in_flight.remove(&req_id) {
            entry.cancelled.store(true, Ordering::Release);
            self.dec_counts(&entry.plugin_id, &entry.host);
         }
      }
   }
}

struct EngineInner {
   limits:      HttpFetchLimits,
   clock_start: Instant,
   state:       Mutex<PoolState>,
   cv:          Condvar,
   callback:    RwLock<Option<OnHttpResponseCallback>>,
   #[cfg(test)]
   agent_maker: Option<AgentFactory>,
}

impl EngineInner {
   fn lock(&self) -> std::sync::MutexGuard<'_, PoolState> {
      self.state.lock().unwrap_or_else(PoisonError::into_inner)
   }

   fn now_ms(&self) -> u64 {
      u64::try_from(self.clock_start.elapsed().as_millis()).unwrap_or(u64::MAX)
   }

   fn build_agent(&self, timeout: Duration) -> ureq::Agent {
      #[cfg(test)]
      if let Some(ref maker) = self.agent_maker {
         return maker(timeout);
      }
      build_public_agent(timeout)
   }

   fn shutdown(&self) {
      let mut st = self.lock();
      st.shutdown = true;
      for active in st.in_flight.values() {
         active.cancelled.store(true, Ordering::Release);
      }
      let queued: Vec<u64> = st.queue.drain(..).map(|j| j.req_id).collect();
      st.drop_queued(queued);
      self.cv.notify_all();
   }

   fn finish_and_maybe_dispatch(&self, job: &QueuedJob, response: HttpFetchResponse) {
      let deliver = {
         let mut st = self.lock();
         let present = st.in_flight.remove(&job.req_id).is_some();
         st.dec_counts(&job.plugin_id, &job.request.host);
         let cur_gen = st
            .plugin_generations
            .get(&job.plugin_id)
            .copied()
            .unwrap_or(0);
         present
            && !st.shutdown
            && !job.cancelled.load(Ordering::Acquire)
            && job.generation == cur_gen
      };
      if deliver {
         if let Some(cb) = self
            .callback
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
         {
            cb(&job.plugin_id, job.req_id, response);
         }
      }
   }
}

/// Ensures an executing job's concurrency slot is released even if execution
/// panics.
struct RunningSlotGuard {
   inner:     Arc<EngineInner>,
   req_id:    u64,
   plugin_id: String,
   host:      String,
   finished:  bool,
}

impl Drop for RunningSlotGuard {
   fn drop(&mut self) {
      if !self.finished {
         let mut st = self.inner.lock();
         st.in_flight.remove(&self.req_id);
         st.dec_counts(&self.plugin_id, &self.host);
      }
   }
}

/// Bounded, lazily spawned off-UI-thread HTTP fetch engine.
pub(crate) struct HttpFetchEngine {
   inner: Arc<EngineInner>,
}

impl HttpFetchEngine {
   pub(crate) fn new(limits: HttpFetchLimits) -> Self {
      Self::build(
         limits,
         #[cfg(test)]
         None,
      )
   }

   #[cfg(test)]
   pub(crate) fn new_with_agent_factory_for_tests(
      limits: HttpFetchLimits,
      factory: AgentFactory,
   ) -> Self {
      Self::build(limits, Some(factory))
   }

   fn build(limits: HttpFetchLimits, #[cfg(test)] agent_maker: Option<AgentFactory>) -> Self {
      Self {
         inner: Arc::new(EngineInner {
            limits,
            clock_start: Instant::now(),
            state: Mutex::new(PoolState::default()),
            cv: Condvar::new(),
            callback: RwLock::new(None),
            #[cfg(test)]
            agent_maker,
         }),
      }
   }

   pub(crate) fn set_callback(&self, cb: Option<OnHttpResponseCallback>) {
      *self
         .inner
         .callback
         .write()
         .unwrap_or_else(PoisonError::into_inner) = cb;
   }

   /// Validates `req`, enforces rate limit and concurrency caps, and enqueues
   /// execution.
   pub(crate) fn submit(
      &self,
      plugin_id: &str,
      req: &HttpFetchRequest,
      custom_rules: &[CustomHttpHostRule],
   ) -> Result<u64, HostError> {
      self.enqueue_validated(plugin_id, validate_http_request(req, custom_rules)?)
   }

   #[cfg(test)]
   pub(crate) fn submit_validated_for_tests(
      &self,
      plugin_id: &str,
      validated: ValidatedHttpRequest,
   ) -> Result<u64, HostError> {
      self.enqueue_validated(plugin_id, validated)
   }

   fn enqueue_validated(
      &self,
      plugin_id: &str,
      validated: ValidatedHttpRequest,
   ) -> Result<u64, HostError> {
      let (req_id, need_worker) = {
         let mut st = self.inner.lock();
         if st.shutdown {
            return Err(HostError::Unavailable);
         }
         let p_active = st.per_plugin_active.get(plugin_id).copied().unwrap_or(0);
         let h_active = st
            .per_host_active
            .get(&validated.host)
            .copied()
            .unwrap_or(0);
         if st.in_flight.len() >= self.inner.limits.max_global
            || p_active >= self.inner.limits.max_per_plugin
            || h_active >= self.inner.limits.max_per_host
         {
            return Err(HostError::LimitExceeded);
         }
         let now_ms = self.inner.now_ms();
         let limiter = st
            .per_plugin_limiters
            .entry(plugin_id.to_owned())
            .or_insert_with(new_http_rate_limiter);
         if !limiter.try_acquire(now_ms) {
            return Err(HostError::LimitExceeded);
         }

         st.next_req_id = st.next_req_id.saturating_add(1);
         let req_id = st.next_req_id;
         let generation = st.plugin_generations.get(plugin_id).copied().unwrap_or(0);
         let cancelled = Arc::new(AtomicBool::new(false));
         st.in_flight.insert(req_id, ActiveRequest {
            plugin_id: plugin_id.to_owned(),
            host:      validated.host.clone(),
            cancelled: Arc::clone(&cancelled),
            queued:    true,
         });
         *st.per_plugin_active
            .entry(plugin_id.to_owned())
            .or_insert(0) += 1;
         *st.per_host_active
            .entry(validated.host.clone())
            .or_insert(0) += 1;
         st.queue.push_back(QueuedJob {
            req_id,
            plugin_id: plugin_id.to_owned(),
            generation,
            request: validated,
            cancelled,
         });
         let need_worker =
            st.worker_count < self.inner.limits.max_workers && st.worker_count < st.in_flight.len();
         if need_worker {
            st.worker_count += 1;
         }
         (req_id, need_worker)
      };

      if need_worker {
         let inner = Arc::clone(&self.inner);
         if thread::Builder::new()
            .name("phencord-http-fetch".to_owned())
            .spawn(move || worker_loop(inner))
            .is_err()
         {
            let mut st = self.inner.lock();
            st.worker_count = st.worker_count.saturating_sub(1);
            st.queue.retain(|j| j.req_id != req_id);
            st.drop_queued([req_id]);
            return Err(HostError::Internal);
         }
      }
      self.inner.cv.notify_one();
      Ok(req_id)
   }

   /// Cancels one plugin-owned request. Queued jobs release slots immediately;
   /// running jobs keep slots until the worker exits while suppressing
   /// delivery.
   pub(crate) fn cancel(&self, plugin_id: &str, req_id: u64) -> Result<(), HostError> {
      let mut st = self.inner.lock();
      let Some(active) = st.in_flight.get(&req_id) else {
         return Ok(());
      };
      if active.plugin_id != plugin_id {
         return Err(HostError::PermissionDenied);
      }
      active.cancelled.store(true, Ordering::Release);
      if active.queued {
         st.queue.retain(|j| j.req_id != req_id);
         st.drop_queued([req_id]);
      }
      Ok(())
   }

   /// Revokes all queued and in-flight requests for `plugin_id`
   /// (disable/unload). Preserves the plugin's rate limiter so toggling cannot
   /// reset quotas.
   pub(crate) fn cancel_plugin(&self, plugin_id: &str) {
      let mut st = self.inner.lock();
      let next_gen = st
         .plugin_generations
         .get(plugin_id)
         .copied()
         .unwrap_or(0)
         .saturating_add(1);
      st.plugin_generations.insert(plugin_id.to_owned(), next_gen);
      let mut queued = Vec::new();
      for (&req_id, active) in &st.in_flight {
         if active.plugin_id == plugin_id {
            active.cancelled.store(true, Ordering::Release);
            if active.queued {
               queued.push(req_id);
            }
         }
      }
      if !queued.is_empty() {
         st.queue.retain(|j| j.plugin_id != plugin_id);
         st.drop_queued(queued);
      }
   }

   #[cfg(test)]
   pub(crate) fn active_counts(&self) -> (usize, usize) {
      let st = self.inner.lock();
      (st.in_flight.len(), st.queue.len())
   }

   #[cfg(test)]
   pub(crate) fn active_for_plugin(&self, plugin_id: &str) -> usize {
      self
         .inner
         .lock()
         .per_plugin_active
         .get(plugin_id)
         .copied()
         .unwrap_or(0)
   }

   #[cfg(test)]
   pub(crate) fn shutdown(&self) {
      self.inner.shutdown();
   }
}

impl Drop for HttpFetchEngine {
   fn drop(&mut self) {
      self.inner.shutdown();
   }
}

fn worker_loop(inner: Arc<EngineInner>) {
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

fn resolve_public_socket_addrs(netloc: &str) -> io::Result<Vec<SocketAddr>> {
   filter_public_socket_addrs(netloc.to_socket_addrs()?)
}

fn build_public_agent(timeout: Duration) -> ureq::Agent {
   build_agent_with_resolver(timeout, true, resolve_public_socket_addrs)
}

fn build_agent_with_resolver(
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

#[allow(dead_code)]
static DEFAULT_ENGINE: LazyLock<HttpFetchEngine> =
   LazyLock::new(|| HttpFetchEngine::new(HttpFetchLimits::default()));

/// Registers the async response callback used by the default engine.
#[allow(dead_code)]
pub(crate) fn set_http_response_callback(cb: Option<OnHttpResponseCallback>) {
   DEFAULT_ENGINE.set_callback(cb);
}

/// Validates and enqueues a public HTTPS fetch on the default engine.
#[allow(dead_code)]
pub(crate) fn submit_http_fetch(
   plugin_id: &str,
   req: &HttpFetchRequest,
   custom_rules: &[CustomHttpHostRule],
) -> Result<u64, HostError> {
   DEFAULT_ENGINE.submit(plugin_id, req, custom_rules)
}

/// Cancels an in-flight request owned by `plugin_id`.
#[allow(dead_code)]
pub(crate) fn cancel_http_fetch(plugin_id: &str, req_id: u64) -> Result<(), HostError> {
   DEFAULT_ENGINE.cancel(plugin_id, req_id)
}

/// Cancels all queued and running requests owned by `plugin_id` on
/// disable/unload.
#[allow(dead_code)]
pub(crate) fn revoke_http_plugin(plugin_id: &str) {
   DEFAULT_ENGINE.cancel_plugin(plugin_id);
}

#[cfg(test)]
#[path = "http_fetch_tests.rs"]
mod tests;
