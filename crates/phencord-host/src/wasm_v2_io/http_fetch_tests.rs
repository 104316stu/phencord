//! Unit tests for `wasm_v2_io::http_fetch`: DNS/SSRF filtering (including
//! IPv6 Teredo/NAT64/ULA/doc/benchmark/discard/ORCHIDv2), redirect blocking,
//! header/Discord-domain rejection, oversized body `Take` cap, slow-drip
//! deadline abort, non-2xx passthrough, rate limiting, concurrency caps, slot
//! release, and cancellation/disable revocation.

#![forbid(unsafe_code)]

use std::{
   io::{
      Read,
      Write,
   },
   net::{
      IpAddr,
      Ipv4Addr,
      Ipv6Addr,
      SocketAddr,
      TcpListener,
      TcpStream,
      ToSocketAddrs,
   },
   sync::{
      Arc,
      Condvar,
      Mutex,
      atomic::{
         AtomicBool,
         AtomicUsize,
         Ordering,
      },
      mpsc,
   },
   thread,
   time::{
      Duration,
      Instant,
   },
};

use phencord_sdk::types::HostError;
use phencord_wasm_host::security_v2_http::{
   HttpFetchMethod,
   HttpFetchRequest,
   HttpFetchResponse,
   HttpHeader,
   MAX_HTTP_ERROR_BODY_BYTES,
   MAX_HTTP_REQUEST_BODY_BYTES,
   MAX_HTTP_RESPONSE_BODY_BYTES,
   ValidatedHttpRequest,
};

use super::{
   HttpFetchEngine,
   HttpFetchLimits,
   build_agent_with_resolver,
   build_public_agent,
   execute_http_request,
   read_bounded_cancelable_deadline,
   resolve_public_socket_addrs,
};
use crate::wasm_v2_io::attachment_fetch::filter_public_socket_addrs;

fn loopback_agent(timeout: Duration) -> ureq::Agent {
   build_agent_with_resolver(timeout, false, |netloc: &str| {
      Ok(netloc.to_socket_addrs()?.collect())
   })
}

fn spawn_one_shot_server(
   response_fn: impl FnOnce(String) -> Vec<u8> + Send + 'static,
) -> (SocketAddr, thread::JoinHandle<()>) {
   let listener = TcpListener::bind("127.0.0.1:0").unwrap();
   let addr = listener.local_addr().unwrap();
   let handle = thread::spawn(move || {
      if let Ok((mut stream, _)) = listener.accept() {
         let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
         let mut buf = [0u8; 4096];
         let n = stream.read(&mut buf).unwrap_or(0);
         let req = String::from_utf8_lossy(&buf[..n]).into_owned();
         let resp = response_fn(req);
         let _ = stream.write_all(&resp);
         let _ = stream.flush();
      }
   });
   (addr, handle)
}

fn validated_loopback(url: &str, host: &str, timeout: Duration) -> ValidatedHttpRequest {
   ValidatedHttpRequest {
      method: HttpFetchMethod::Get,
      url: url.to_owned(),
      host: host.to_owned(),
      headers: Vec::new(),
      body: None,
      timeout,
      max_resp_bytes: MAX_HTTP_RESPONSE_BODY_BYTES,
   }
}

#[test]
fn ssrf_resolver_blocks_loopback_private_and_hardened_ipv6_ranges() {
   for ip_str in [
      "127.0.0.1",
      "10.0.0.1",
      "172.16.0.1",
      "192.168.1.1",
      "169.254.169.254",
      "100.64.0.1",
      "::1",
      "fc00::1",
      "fd12:3456::1",
      "fe80::1",
      "64:ff9b::127.0.0.1",
      "64:ff9b:1::1",
      "2001::1",
      "2001:db8::1",
      "2001:2::1",
      "0100::1",
      "2001:20::1",
      "2002:7f00:1::1",
   ] {
      let ip: IpAddr = ip_str.parse().unwrap();
      let err = filter_public_socket_addrs([SocketAddr::new(ip, 443)]).unwrap_err();
      assert_eq!(
         err.kind(),
         std::io::ErrorKind::PermissionDenied,
         "must block {ip_str}"
      );
   }

   // Mixed public + blocked answer must fail closed.
   let mixed = [
      SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 443),
      SocketAddr::new(IpAddr::V6("2001:db8::1".parse::<Ipv6Addr>().unwrap()), 443),
   ];
   assert!(filter_public_socket_addrs(mixed).is_err());

   // Empty DNS answer fails closed.
   assert!(filter_public_socket_addrs(Vec::<SocketAddr>::new()).is_err());

   // Direct loopback netloc fails through the real production resolver.
   assert!(resolve_public_socket_addrs("127.0.0.1:443").is_err());
   assert!(resolve_public_socket_addrs("[::1]:443").is_err());

   // Production agent rejects plaintext HTTP unconditionally.
   let agent = build_public_agent(Duration::from_secs(2));
   let plain = validated_loopback("http://127.0.0.1:1/", "127.0.0.1", Duration::from_secs(2));
   let resp = execute_http_request(&agent, &plain, &AtomicBool::new(false));
   assert_eq!(resp.status, 0);
   assert_eq!(resp.error, Some(HostError::Unavailable));
}

#[test]
fn engine_rejects_discord_domains_header_injection_and_oversized_post_body() {
   let engine = HttpFetchEngine::new(HttpFetchLimits::default());
   let discord_req = HttpFetchRequest {
      method:     HttpFetchMethod::Get,
      url:        "https://discord.com/api/v9/users/@me".to_owned(),
      headers:    Vec::new(),
      body:       None,
      timeout_ms: None,
   };
   assert_eq!(
      engine.submit("p1", &discord_req, &[]),
      Err(HostError::InvalidArgument)
   );

   let crlf_req = HttpFetchRequest {
      method:     HttpFetchMethod::Get,
      url:        "https://pronoundb.org/api/v2/lookup".to_owned(),
      headers:    vec![HttpHeader {
         name:  "accept".to_owned(),
         value: "application/json\r\nCookie: session=abc".to_owned(),
      }],
      body:       None,
      timeout_ms: None,
   };
   assert_eq!(
      engine.submit("p1", &crlf_req, &[]),
      Err(HostError::InvalidArgument)
   );

   let big_body_req = HttpFetchRequest {
      method:     HttpFetchMethod::Post,
      url:        "https://api-free.deepl.com/v2/translate".to_owned(),
      headers:    Vec::new(),
      body:       Some(vec![b'x'; MAX_HTTP_REQUEST_BODY_BYTES + 1]),
      timeout_ms: None,
   };
   assert_eq!(
      engine.submit("p1", &big_body_req, &[]),
      Err(HostError::LimitExceeded)
   );
   assert_eq!(engine.active_counts(), (0, 0));
}

#[test]
fn redirects_are_not_followed_and_set_cookie_is_stripped() {
   let target_listener = TcpListener::bind("127.0.0.1:0").unwrap();
   let target_addr = target_listener.local_addr().unwrap();
   let target_hits = Arc::new(AtomicUsize::new(0));
   let target_stop = Arc::new(AtomicBool::new(false));
   let hits_srv = Arc::clone(&target_hits);
   let stop_srv = Arc::clone(&target_stop);
   let target_server = thread::spawn(move || {
      while let Ok((mut stream, _)) = target_listener.accept() {
         if stop_srv.load(Ordering::Acquire) {
            break;
         }
         hits_srv.fetch_add(1, Ordering::Release);
         let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
         let mut buf = [0u8; 4096];
         let _ = stream.read(&mut buf);
         let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nsecret");
         let _ = stream.flush();
      }
   });

   let (redir_addr, redir_server) = spawn_one_shot_server(|req| {
      assert!(req.to_ascii_lowercase().contains(concat!(
         "user-agent: phencord-wasm/",
         env!("CARGO_PKG_VERSION")
      )));
      b"HTTP/1.1 302 Found\r\nLocation: http://target.example/secret\r\nSet-Cookie: sid=evil\r\nContent-Type: text/plain\r\nContent-Length: 9\r\n\r\nredirects".to_vec()
   });
   let agent = build_agent_with_resolver(Duration::from_secs(2), false, move |netloc: &str| {
      match netloc {
         "redir.example:80" => Ok(vec![redir_addr]),
         "target.example:80" => Ok(vec![target_addr]),
         _ => {
            Err(std::io::Error::new(
               std::io::ErrorKind::PermissionDenied,
               format!("unexpected host {netloc}"),
            ))
         },
      }
   });
   let req = validated_loopback(
      "http://redir.example/redir",
      "redir.example",
      Duration::from_secs(2),
   );
   let resp = execute_http_request(&agent, &req, &AtomicBool::new(false));
   redir_server.join().unwrap();
   target_stop.store(true, Ordering::Release);
   let _ = TcpStream::connect(target_addr);
   target_server.join().unwrap();

   assert_eq!(
      target_hits.load(Ordering::Acquire),
      0,
      "redirect target must not receive requests"
   );
   assert_eq!(resp.status, 302);
   assert!(resp.body.is_empty());
   assert_eq!(resp.error, None);
   assert!(
      resp
         .headers
         .iter()
         .all(|h| h.name != "set-cookie" && h.name != "location")
   );
}

#[test]
fn non_2xx_error_body_is_returned_bounded_without_losing_status() {
   let big_err = "e".repeat(MAX_HTTP_ERROR_BODY_BYTES + 4096);
   let (addr, server) = spawn_one_shot_server(move |_| {
      format!(
         "HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nRetry-After: 5\r\nContent-Length: {}\r\n\r\n{big_err}",
         big_err.len()
      )
      .into_bytes()
   });
   let agent = loopback_agent(Duration::from_secs(2));
   let req = validated_loopback(
      &format!("http://{addr}/err"),
      "err.example",
      Duration::from_secs(2),
   );
   let resp = execute_http_request(&agent, &req, &AtomicBool::new(false));
   server.join().unwrap();

   assert_eq!(resp.status, 429);
   assert_eq!(resp.error, None);
   assert_eq!(resp.body.len(), MAX_HTTP_ERROR_BODY_BYTES);
   assert!(
      resp
         .headers
         .iter()
         .any(|h| h.name == "retry-after" && h.value == "5")
   );
}

#[test]
fn oversized_chunked_response_and_slow_drip_deadline_abort_cleanly() {
   // Exact cap succeeds; cap + 1 fails with LimitExceeded.
   let exact = vec![b'a'; 1024];
   let got = read_bounded_cancelable_deadline(
      &exact[..],
      1024,
      &AtomicBool::new(false),
      Instant::now() + Duration::from_secs(2),
   )
   .unwrap();
   assert_eq!(got.len(), 1024);

   let over = vec![b'a'; 1025];
   assert_eq!(
      read_bounded_cancelable_deadline(
         &over[..],
         1024,
         &AtomicBool::new(false),
         Instant::now() + Duration::from_secs(2),
      ),
      Err(HostError::LimitExceeded)
   );

   // Chunked response exceeding 512 KiB is aborted via Take cap.
   let chunk_size = 32 * 1024;
   let (addr, server) = spawn_one_shot_server(move |_| {
      let mut out = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
      let payload = vec![b'z'; chunk_size];
      for _ in 0..17 {
         out.extend_from_slice(format!("{chunk_size:x}\r\n").as_bytes());
         out.extend_from_slice(&payload);
         out.extend_from_slice(b"\r\n");
      }
      out.extend_from_slice(b"0\r\n\r\n");
      out
   });
   let agent = loopback_agent(Duration::from_secs(3));
   let req = validated_loopback(
      &format!("http://{addr}/big"),
      "big.example",
      Duration::from_secs(3),
   );
   let resp = execute_http_request(&agent, &req, &AtomicBool::new(false));
   let _ = server.join();
   assert_eq!(resp.status, 0);
   assert_eq!(resp.error, Some(HostError::LimitExceeded));

   // Slow-drip body aborts once overall wall-clock deadline elapses.
   let listener = TcpListener::bind("127.0.0.1:0").unwrap();
   let drip_addr = listener.local_addr().unwrap();
   let drip_server = thread::spawn(move || {
      if let Ok((mut stream, _)) = listener.accept() {
         let mut buf = [0u8; 1024];
         let _ = stream.read(&mut buf);
         let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n");
         for _ in 0..20 {
            if stream.write_all(b"x").is_err() {
               break;
            }
            let _ = stream.flush();
            thread::sleep(Duration::from_millis(80));
         }
      }
   });
   let started = Instant::now();
   let drip_agent = loopback_agent(Duration::from_millis(300));
   let drip_req = validated_loopback(
      &format!("http://{drip_addr}/drip"),
      "drip.example",
      Duration::from_millis(300),
   );
   let drip_resp = execute_http_request(&drip_agent, &drip_req, &AtomicBool::new(false));
   assert_eq!(drip_resp.status, 0);
   assert_eq!(drip_resp.error, Some(HostError::Unavailable));
   assert!(started.elapsed() < Duration::from_secs(2));
   let _ = drip_server.join();
}

#[test]
fn concurrency_caps_slot_release_rate_limit_and_disable_revocation_hold() {
   // Gate server lets us hold in-flight workers deterministically.
   let listener = TcpListener::bind("127.0.0.1:0").unwrap();
   let addr = listener.local_addr().unwrap();
   let release = Arc::new((Mutex::new(false), Condvar::new()));
   let release_srv = Arc::clone(&release);
   let (arrived_tx, arrived_rx) = mpsc::channel();
   let server_stop = Arc::new(AtomicBool::new(false));
   let stop_srv = Arc::clone(&server_stop);
   let server = thread::spawn(move || {
      let mut handles = Vec::new();
      while !stop_srv.load(Ordering::Acquire) {
         if let Ok((mut stream, _)) = listener.accept() {
            let gate = Arc::clone(&release_srv);
            let arrived = arrived_tx.clone();
            let s = Arc::clone(&stop_srv);
            handles.push(thread::spawn(move || {
               let mut buf = [0u8; 1024];
               let _ = stream.read(&mut buf);
               if !s.load(Ordering::Acquire) {
                  let _ = arrived.send(());
                  let (lock, cv) = &*gate;
                  let guard = lock.lock().unwrap();
                  let _ = cv.wait_timeout_while(guard, Duration::from_secs(5), |done| !*done);
               }
               let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            }));
         }
      }
      for h in handles {
         let _ = h.join();
      }
   });

   let engine = HttpFetchEngine::new_with_agent_factory_for_tests(
      HttpFetchLimits {
         max_per_plugin: 2,
         max_per_host:   2,
         max_global:     8,
         max_workers:    2,
      },
      Arc::new(loopback_agent),
   );
   let delivered: Arc<Mutex<Vec<(String, u64, HttpFetchResponse)>>> =
      Arc::new(Mutex::new(Vec::new()));
   let (tx, rx) = mpsc::channel();
   let deliv_cb = Arc::clone(&delivered);
   engine.set_callback(Some(Arc::new(move |pid, id, resp| {
      deliv_cb.lock().unwrap().push((pid.to_owned(), id, resp));
      let _ = tx.send(id);
   })));

   let req_url = format!("http://{addr}/ok");
   let id1 = engine
      .submit_validated_for_tests(
         "p1",
         validated_loopback(&req_url, "h1.example", Duration::from_secs(3)),
      )
      .unwrap();
   let id2 = engine
      .submit_validated_for_tests(
         "p1",
         validated_loopback(&req_url, "h2.example", Duration::from_secs(3)),
      )
      .unwrap();
   // 3rd concurrent request for same plugin is rejected (max_per_plugin = 2).
   assert_eq!(
      engine.submit_validated_for_tests(
         "p1",
         validated_loopback(&req_url, "h3.example", Duration::from_secs(3))
      ),
      Err(HostError::LimitExceeded)
   );
   // Foreign plugin cannot cancel p1's request.
   assert_eq!(engine.cancel("p2", id1), Err(HostError::PermissionDenied));

   // Wait until both requests are genuinely in-flight on the server before
   // revoking.
   arrived_rx.recv_timeout(Duration::from_secs(3)).unwrap();
   arrived_rx.recv_timeout(Duration::from_secs(3)).unwrap();

   // Disable/revoke p1 while both requests are in-flight -> late responses must
   // NOT fire.
   engine.cancel_plugin("p1");
   assert_eq!(engine.active_counts(), (2, 0));
   {
      let (lock, cv) = &*release;
      *lock.lock().unwrap() = true;
      cv.notify_all();
   }

   // Wait until slots release deterministically.
   let deadline = Instant::now() + Duration::from_secs(3);
   while engine.active_counts().0 > 0 && Instant::now() < deadline {
      thread::sleep(Duration::from_millis(10));
   }
   assert_eq!(engine.active_counts(), (0, 0));
   assert_eq!(engine.active_for_plugin("p1"), 0);
   assert!(
      delivered.lock().unwrap().is_empty(),
      "revoked plugin must not receive late responses"
   );
   assert!(rx.try_recv().is_err());

   // Rate limiter persists across disable/revoke: p1 used 2 of 4 burst tokens,
   // so exactly 2 more succeed immediately and the 5th is rate-limited even
   // after slots free.
   server_stop.store(true, Ordering::Release);
   // Wake the accept loop cleanly before joining.
   let _ = std::net::TcpStream::connect(addr);
   let _ = server.join();

   let (addr2, srv2) =
      spawn_one_shot_server(|_| b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec());
   let (addr3, srv3) =
      spawn_one_shot_server(|_| b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec());
   let id3 = engine
      .submit_validated_for_tests(
         "p1",
         validated_loopback(
            &format!("http://{addr2}/a"),
            "r1.example",
            Duration::from_secs(2),
         ),
      )
      .unwrap();
   let id4 = engine
      .submit_validated_for_tests(
         "p1",
         validated_loopback(
            &format!("http://{addr3}/b"),
            "r2.example",
            Duration::from_secs(2),
         ),
      )
      .unwrap();
   let _ = rx.recv_timeout(Duration::from_secs(2)).unwrap();
   let _ = rx.recv_timeout(Duration::from_secs(2)).unwrap();
   srv2.join().unwrap();
   srv3.join().unwrap();
   let deadline = Instant::now() + Duration::from_secs(3);
   while engine.active_counts().0 > 0 && Instant::now() < deadline {
      thread::sleep(Duration::from_millis(5));
   }
   assert_eq!(engine.active_counts(), (0, 0));
   // 5th request hits TokenBucket exhaustion even though 0 requests are in
   // flight.
   assert_eq!(
      engine.submit_validated_for_tests(
         "p1",
         validated_loopback(
            &format!("http://{addr2}/c"),
            "r3.example",
            Duration::from_secs(2)
         )
      ),
      Err(HostError::LimitExceeded)
   );
   assert_ne!(id1, id2);
   assert_ne!(id3, id4);
   assert_eq!(delivered.lock().unwrap().len(), 2);
   engine.shutdown();
}

#[test]
fn per_host_global_caps_and_queued_cancel_release_slots_immediately() {
   let engine = HttpFetchEngine::new_with_agent_factory_for_tests(
      HttpFetchLimits {
         max_per_plugin: 2,
         max_per_host:   2,
         max_global:     8,
         max_workers:    0,
      },
      Arc::new(loopback_agent),
   );

   // Per-host cap (2) blocks a 3rd distinct plugin hitting the same host.
   let q1 = engine
      .submit_validated_for_tests(
         "p1",
         validated_loopback(
            "https://unused.invalid/1",
            "shared.example",
            Duration::from_secs(2),
         ),
      )
      .unwrap();
   let _q2 = engine
      .submit_validated_for_tests(
         "p2",
         validated_loopback(
            "https://unused.invalid/2",
            "shared.example",
            Duration::from_secs(2),
         ),
      )
      .unwrap();
   assert_eq!(
      engine.submit_validated_for_tests(
         "p3",
         validated_loopback(
            "https://unused.invalid/3",
            "shared.example",
            Duration::from_secs(2)
         )
      ),
      Err(HostError::LimitExceeded)
   );

   // Cancelling queued q1 releases its per-plugin and per-host slot
   // immediately.
   engine.cancel("p1", q1).unwrap();
   assert_eq!(engine.active_counts(), (1, 1));
   let _q3 = engine
      .submit_validated_for_tests(
         "p3",
         validated_loopback(
            "https://unused.invalid/3",
            "shared.example",
            Duration::from_secs(2),
         ),
      )
      .unwrap();
   assert_eq!(engine.active_counts(), (2, 2));

   // Fill remaining 6 global slots across distinct plugins and hosts -> 9th
   // rejected.
   for i in 0..6 {
      let pid = format!("g{i}");
      let host = format!("h{i}.example");
      engine
         .submit_validated_for_tests(
            &pid,
            validated_loopback("https://unused.invalid/g", &host, Duration::from_secs(2)),
         )
         .unwrap();
   }
   assert_eq!(engine.active_counts(), (8, 8));
   assert_eq!(
      engine.submit_validated_for_tests(
         "g9",
         validated_loopback(
            "https://unused.invalid/over",
            "h9.example",
            Duration::from_secs(2)
         )
      ),
      Err(HostError::LimitExceeded)
   );

   // Early Content-Length check rejects oversized bodies without reading
   // payload.
   let (addr, server) = spawn_one_shot_server(|_| {
      format!(
         "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
         MAX_HTTP_RESPONSE_BODY_BYTES + 1
      )
      .into_bytes()
   });
   let agent = loopback_agent(Duration::from_secs(2));
   let resp = execute_http_request(
      &agent,
      &validated_loopback(
         &format!("http://{addr}/cl"),
         "cl.example",
         Duration::from_secs(2),
      ),
      &AtomicBool::new(false),
   );
   server.join().unwrap();
   assert_eq!(resp.status, 0);
   assert_eq!(resp.error, Some(HostError::LimitExceeded));

   engine.shutdown();
   assert_eq!(engine.active_counts(), (0, 0));
}
