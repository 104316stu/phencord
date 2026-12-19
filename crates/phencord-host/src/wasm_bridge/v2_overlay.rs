//! Strictly loopback-only (`127.0.0.1`) bounded XSOverlay notification sender
//! for ABI v2 `host-system::send-local-overlay-notification`.

#![forbid(unsafe_code)]

#[cfg(not(test))]
use std::{
   collections::VecDeque,
   io::{
      self,
      Read,
      Write,
   },
   net::{
      Ipv4Addr,
      SocketAddr,
      TcpStream,
      UdpSocket,
   },
   sync::{
      Condvar,
      Mutex,
      OnceLock,
      PoisonError,
   },
   time::{
      Duration,
      SystemTime,
      UNIX_EPOCH,
   },
};

use phencord_sdk::{
   types::HostError,
   types_v2_system::LocalOverlayRequest,
};
#[cfg(not(test))]
use phencord_sdk::types_v2_system::LocalOverlayTransport;
use phencord_wasm_host::security_v2_ops::validate_local_overlay_request;

#[cfg(not(test))]
const QUEUE_CAP: usize = 32;
#[cfg(not(test))]
const WS_TIMEOUT: Duration = Duration::from_millis(500);
#[cfg(not(test))]
const MAX_HANDSHAKE_BYTES: usize = 4096;

#[cfg(not(test))]
struct OverlayWorkerState {
   next_seq: u64,
   queue:    VecDeque<(u64, LocalOverlayRequest)>,
   started:  bool,
}

#[cfg(not(test))]
static WORKER: OnceLock<(Mutex<OverlayWorkerState>, Condvar)> = OnceLock::new();

#[cfg(not(test))]
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

#[cfg(not(test))]
fn worker_cell() -> &'static (Mutex<OverlayWorkerState>, Condvar) {
   WORKER.get_or_init(|| {
      (
         Mutex::new(OverlayWorkerState {
            next_seq: 1,
            queue:    VecDeque::new(),
            started:  false,
         }),
         Condvar::new(),
      )
   })
}

#[cfg(not(test))]
fn ensure_worker_started() -> io::Result<()> {
   // Lock ordering invariant: SPAWN_LOCK -> WORKER.0 (never reversed).
   let _spawn_guard = SPAWN_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   let (lock, _) = worker_cell();
   if lock.lock().unwrap_or_else(PoisonError::into_inner).started {
      return Ok(());
   }
   std::thread::Builder::new()
      .name("phencord-wasm-overlay".to_owned())
      .spawn(worker_loop)?;
   lock.lock().unwrap_or_else(PoisonError::into_inner).started = true;
   Ok(())
}

/// Wraps a raw XSOverlay payload into the `SendNotification` envelope exactly
/// once (leaves already-wrapped envelopes untouched).
pub(super) fn wrap_ws_command_once(payload_json: &str) -> String {
   if let Ok(val) = serde_json::from_str::<serde_json::Value>(payload_json) {
      if val.get("command").and_then(serde_json::Value::as_str) == Some("SendNotification")
         && val.get("target").and_then(serde_json::Value::as_str) == Some("xsoverlay")
      {
         return payload_json.to_owned();
      }
   }
   serde_json::json!({
      "sender": "Phencord",
      "target": "xsoverlay",
      "command": "SendNotification",
      "jsonData": payload_json,
      "rawData": null,
   })
   .to_string()
}

#[cfg(not(test))]
fn masked_text_frame(payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
   let mut frame = Vec::with_capacity(payload.len() + 14);
   frame.push(0x81);
   match payload.len() {
      n if n < 126 => frame.push(0x80 | n as u8),
      n if n <= usize::from(u16::MAX) => {
         frame.push(0x80 | 126);
         frame.extend_from_slice(&(n as u16).to_be_bytes());
      },
      n => {
         frame.push(0x80 | 127);
         frame.extend_from_slice(&(n as u64).to_be_bytes());
      },
   }
   frame.extend_from_slice(&mask);
   frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
   frame
}

#[cfg(not(test))]
fn close_frame(mask: [u8; 4]) -> [u8; 8] {
   let [hi, lo] = 1000u16.to_be_bytes();
   [
      0x88,
      0x82,
      mask[0],
      mask[1],
      mask[2],
      mask[3],
      hi ^ mask[0],
      lo ^ mask[1],
   ]
}

#[cfg(not(test))]
fn mask_key() -> [u8; 4] {
   SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map(|d| d.subsec_nanos())
      .unwrap_or(0x5A5A_5A5A)
      .to_le_bytes()
}

#[cfg(not(test))]
fn send_ws_loopback(port: u16, payload_json: &str) -> io::Result<()> {
   let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
   let mut stream = TcpStream::connect_timeout(&addr, WS_TIMEOUT)?;
   stream.set_read_timeout(Some(WS_TIMEOUT))?;
   stream.set_write_timeout(Some(WS_TIMEOUT))?;
   let req = format!(
      "GET /?client=Phencord HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\n\
       Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
       Sec-WebSocket-Version: 13\r\n\r\n"
   );
   stream.write_all(req.as_bytes())?;
   let mut head = Vec::new();
   let mut buf = [0u8; 512];
   while !head.windows(4).any(|w| w == b"\r\n\r\n") {
      let n = stream.read(&mut buf)?;
      if n == 0 || head.len() + n > MAX_HANDSHAKE_BYTES {
         return Err(io::ErrorKind::UnexpectedEof.into());
      }
      head.extend_from_slice(&buf[..n]);
   }
   if !head.starts_with(b"HTTP/1.1 101") {
      return Err(io::Error::new(
         io::ErrorKind::ConnectionRefused,
         "no WebSocket upgrade",
      ));
   }
   let command = wrap_ws_command_once(payload_json);
   let mask = mask_key();
   stream.write_all(&masked_text_frame(command.as_bytes(), mask))?;
   stream.write_all(&close_frame(mask))
}

#[cfg(not(test))]
fn worker_loop() {
   let (lock, cv) = worker_cell();
   let mut udp: Option<UdpSocket> = None;
   loop {
      let req = {
         let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
         while st.queue.is_empty() {
            st = cv.wait(st).unwrap_or_else(PoisonError::into_inner);
         }
         st.queue.pop_front().map(|(_, r)| r)
      };
      let Some(req) = req else { continue };
      match req.transport {
         LocalOverlayTransport::UdpLoopback => {
            if udp.is_none() {
               udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok();
               if let Some(sock) = &udp {
                  let _ = sock.set_nonblocking(true);
               }
            }
            if let Some(sock) = &udp {
               let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, req.port));
               let _ = sock.send_to(req.payload_json.as_bytes(), addr);
            }
         },
         LocalOverlayTransport::WsLoopback => {
            if let Err(err) = send_ws_loopback(req.port, &req.payload_json) {
               log::debug!("wasm_overlay: loopback ws send failed: {err}");
            }
         },
      }
   }
}

/// Validates and enqueues a loopback-only XSOverlay notification (drop-oldest
/// on backpressure, lazy worker start).
pub(super) fn enqueue(req: &LocalOverlayRequest) -> Result<(), HostError> {
   validate_local_overlay_request(req)?;
   #[cfg(test)]
   {
      Ok(())
   }
   #[cfg(not(test))]
   {
      let (lock, cv) = worker_cell();
      let seq = {
         let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
         if st.queue.len() >= QUEUE_CAP {
            st.queue.pop_front();
         }
         let seq = st.next_seq;
         st.next_seq = st.next_seq.wrapping_add(1).max(1);
         st.queue.push_back((seq, req.clone()));
         seq
      };
      if let Err(err) = ensure_worker_started() {
         let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
         st.queue.retain(|(s, _)| *s != seq);
         log::warn!("wasm_overlay: failed to spawn loopback worker: {err}");
         return Err(HostError::Unavailable);
      }
      cv.notify_one();
      Ok(())
   }
}
