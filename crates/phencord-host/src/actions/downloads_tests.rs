//! Unit tests for safe Downloads helpers: filename validation, 256 KiB cap,
//! no-clobber `(1)`/`(2)` suffixing, Unix `0o600` mode, symlink rejection,
//! SSRF/IPv6/non-CDN URL guards, and streaming attachment downloads.

#![forbid(unsafe_code)]

use std::{
   fs,
   io::{
      self,
      Read,
      Write,
   },
   net::{
      IpAddr,
      SocketAddr,
      TcpListener,
   },
   path::PathBuf,
   sync::{
      Arc,
      atomic::{
         AtomicBool,
         AtomicU64,
         AtomicUsize,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use super::downloads::{
   MAX_SAFE_FILENAME_LEN,
   MAX_SAVE_BYTES,
   MAX_UNIQUE_ATTEMPTS,
   build_download_agent_with_resolver,
   filter_public_download_addrs,
   is_valid_download_url,
   open_exclusive_file,
   save_attachment_with_agent,
   save_bytes_to_downloads_in_dir,
   validate_safe_download_filename,
};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
   fn new(label: &str) -> Self {
      let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
      let path = std::env::temp_dir().join(format!(
         "phencord-downloads-{label}-{}-{seq}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&path);
      fs::create_dir_all(&path).expect("create temp dir");
      Self(path)
   }
}

impl Drop for TempDir {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
   }
}

fn spawn_http_server(
   status: u16,
   headers: Vec<(&'static str, String)>,
   body: Vec<u8>,
   chunk_delay: Option<Duration>,
) -> (String, std::thread::JoinHandle<()>) {
   let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
   let addr = listener.local_addr().expect("local addr");
   let handle = std::thread::spawn(move || {
      if let Ok((mut stream, _)) = listener.accept() {
         let mut req_buf = [0u8; 1024];
         let _ = stream.read(&mut req_buf);
         let mut head = format!("HTTP/1.1 {status} OK\r\nConnection: close\r\n");
         for (k, v) in headers {
            head.push_str(&format!("{k}: {v}\r\n"));
         }
         head.push_str("\r\n");
         let _ = stream.write_all(head.as_bytes());
         if let Some(delay) = chunk_delay {
            for chunk in body.chunks(8) {
               let _ = stream.write_all(chunk);
               let _ = stream.flush();
               std::thread::sleep(delay);
            }
         } else {
            let _ = stream.write_all(&body);
         }
      }
   });
   (format!("http://127.0.0.1:{}/file.png", addr.port()), handle)
}

#[test]
fn filename_validation_enforces_allowlist_reserved_names_length_and_extensions() {
   for good in [
      "petpet.gif",
      "photo_1-final.PNG",
      "a.b.jpeg",
      "clip.webp",
      "note.txt",
      "data.json",
      "sound.mp3",
      "voice.ogg",
      "tone.wav",
      "video.mp4",
      "anim.webm",
      "doc.pdf",
      "archive.zip",
   ] {
      assert!(
         validate_safe_download_filename(good).is_ok(),
         "expected valid filename {good:?}"
      );
   }
   let max_ok = format!("{}.png", "a".repeat(MAX_SAFE_FILENAME_LEN - 4));
   assert!(validate_safe_download_filename(&max_ok).is_ok());

   let too_long = format!("{}.png", "a".repeat(MAX_SAFE_FILENAME_LEN - 3));
   for bad in [
      "",
      ".",
      "..",
      ".gif",
      ".hidden.png",
      "foo..png",
      "foo.",
      "../escape.png",
      "dir/file.png",
      "dir\\file.png",
      "bad\0.png",
      "has space.png",
      "has(1).png",
      "noext",
      "evil.exe",
      "script.sh",
      "page.html",
      "icon.svg",
      "archive.tar.gz",
      "CON.png",
      "con.gif",
      "PRN.txt",
      "aux.zip",
      "NUL.json",
      "COM1.png",
      "com9.mp3",
      "LPT1.pdf",
      "lpt9.webp",
      "con.extra.png",
      too_long.as_str(),
   ] {
      assert!(
         validate_safe_download_filename(bad).is_err(),
         "expected reject for filename {bad:?}"
      );
   }
}

#[test]
fn save_bytes_deduplicates_enforces_cap_mode_and_leaves_no_part_files() {
   let dir = TempDir::new("bytes");
   let p0 = save_bytes_to_downloads_in_dir(&dir.0, "petpet.gif", b"GIF89a-0").expect("save 0");
   let p1 = save_bytes_to_downloads_in_dir(&dir.0, "petpet.gif", b"GIF89a-1").expect("save 1");
   let p2 = save_bytes_to_downloads_in_dir(&dir.0, "petpet.gif", b"GIF89a-2").expect("save 2");

   assert_eq!(p0.file_name().unwrap(), "petpet.gif");
   assert_eq!(p1.file_name().unwrap(), "petpet (1).gif");
   assert_eq!(p2.file_name().unwrap(), "petpet (2).gif");
   assert_eq!(fs::read(&p0).unwrap(), b"GIF89a-0");
   assert_eq!(fs::read(&p1).unwrap(), b"GIF89a-1");
   assert_eq!(fs::read(&p2).unwrap(), b"GIF89a-2");

   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      assert_eq!(fs::metadata(&p0).unwrap().permissions().mode() & 0o777, 0o600);
   }

   // Payload over 256 KiB is rejected before writing anything.
   let oversized = vec![0xAAu8; MAX_SAVE_BYTES + 1];
   assert!(save_bytes_to_downloads_in_dir(&dir.0, "big.png", &oversized).is_err());
   assert!(!dir.0.join("big.png").exists());

   // Exhausting all 100 attempts returns an error cleanly.
   for i in 0..MAX_UNIQUE_ATTEMPTS {
      let name = if i == 0 {
         "full.txt".to_owned()
      } else {
         format!("full ({i}).txt")
      };
      fs::write(dir.0.join(name), b"x").unwrap();
   }
   assert!(save_bytes_to_downloads_in_dir(&dir.0, "full.txt", b"y").is_err());

   // Ensure zero leftover `.part` files exist.
   let parts: Vec<_> = fs::read_dir(&dir.0)
      .unwrap()
      .filter_map(Result::ok)
      .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
      .collect();
   assert!(parts.is_empty(), "leftover .part files found: {parts:?}");
}

#[cfg(unix)]
#[test]
fn save_bytes_rejects_external_and_dangling_symlinks() {
   use std::os::unix::fs::symlink;

   let base = TempDir::new("symlink");
   let downloads = base.0.join("Downloads");
   let outside = base.0.join("outside");
   fs::create_dir_all(&downloads).unwrap();
   fs::create_dir_all(&outside).unwrap();

   let secret = outside.join("secret.txt");
   fs::write(&secret, b"untouched").unwrap();
   symlink(&secret, downloads.join("escape.txt")).unwrap();
   symlink(
      outside.join("missing.txt"),
      downloads.join("dangling.txt"),
   )
   .unwrap();

   assert!(save_bytes_to_downloads_in_dir(&downloads, "escape.txt", b"pwn").is_err());
   assert_eq!(fs::read(&secret).unwrap(), b"untouched");

   assert!(save_bytes_to_downloads_in_dir(&downloads, "dangling.txt", b"pwn").is_err());
   assert!(!outside.join("missing.txt").exists());
}

#[test]
fn url_and_ssrf_filters_enforce_cdn_allowlist_and_public_ips() {
   assert!(is_valid_download_url(
      "https://cdn.discordapp.com/attachments/1/2/cat.gif"
   ));
   assert!(is_valid_download_url(
      "https://media.discordapp.net:443/attachments/1/2/cat.png?ex=1"
   ));
   for bad in [
      "http://cdn.discordapp.com/attachments/1/2/cat.gif",
      "https://attachments.discordapp.net/attachments/1/2/cat.gif",
      "https://cdn.discordapp.com:8443/attachments/1/2/cat.gif",
      "https://user@cdn.discordapp.com/attachments/1/2/cat.gif",
      "https://evil.com/attachments/1/2/cat.gif",
      "https://cdn.discordapp.com.evil.com/a.png",
      "https://127.0.0.1/a.png",
      "https://[::1]/a.png",
      "https://localhost/a.png",
   ] {
      assert!(!is_valid_download_url(bad), "expected reject for {bad:?}");
   }

   let pub4: SocketAddr = "93.184.216.34:443".parse().unwrap();
   let pub6: SocketAddr = "[2606:2800:220:1:248:1893:25c8:1946]:443".parse().unwrap();
   assert_eq!(filter_public_download_addrs([pub4, pub6]).unwrap().len(), 2);
   assert!(filter_public_download_addrs([]).is_err());

   for blocked in [
      "127.0.0.1",
      "10.0.0.1",
      "169.254.169.254",
      "192.168.1.1",
      "::1",
      "fe80::1",
      "2001:0000::1",
      "2001:0db8::1",
      "2001:0002::1",
      "0100::1",
      "2001:0020::1",
   ] {
      let ip: IpAddr = blocked.parse().unwrap();
      let sa = SocketAddr::new(ip, 443);
      assert!(
         filter_public_download_addrs([pub4, sa]).is_err(),
         "expected SSRF rejection for {blocked}"
      );
   }
}

#[test]
fn streaming_attachment_download_commits_atomically_and_cleans_up_on_errors() {
   let dir = TempDir::new("stream");
   let agent = ureq::AgentBuilder::new()
      .timeout(Duration::from_secs(2))
      .timeout_connect(Duration::from_secs(2))
      .timeout_read(Duration::from_secs(1))
      .redirects(0)
      .build();

   // 1. Valid response writes atomically and deduplicates.
   let payload = b"PNG-DATA-123456".to_vec();
   let (url_ok, h_ok) = spawn_http_server(
      200,
      vec![("Content-Length", payload.len().to_string())],
      payload.clone(),
      None,
   );
   let saved = save_attachment_with_agent(
      &agent,
      &dir.0,
      &url_ok,
      "img.png",
      64,
      Instant::now() + Duration::from_secs(5),
   )
   .expect("stream download succeeds");
   h_ok.join().unwrap();
   assert_eq!(fs::read(&saved).unwrap(), payload);

   // 2. Oversized Content-Length rejected before creating output file.
   let (url_cl, h_cl) = spawn_http_server(
      200,
      vec![("Content-Length", "100".to_owned())],
      vec![1u8; 16],
      None,
   );
   assert!(
      save_attachment_with_agent(
         &agent,
         &dir.0,
         &url_cl,
         "cl_big.png",
         64,
         Instant::now() + Duration::from_secs(5),
      )
      .is_err()
   );
   h_cl.join().unwrap();
   assert!(!dir.0.join("cl_big.png").exists());

   // 3. Streaming overflow without Content-Length aborts and removes `.part`.
   let (url_over, h_over) = spawn_http_server(200, Vec::new(), vec![2u8; 128], None);
   assert!(
      save_attachment_with_agent(
         &agent,
         &dir.0,
         &url_over,
         "stream_big.png",
         64,
         Instant::now() + Duration::from_secs(5),
      )
      .is_err()
   );
   h_over.join().unwrap();
   assert!(!dir.0.join("stream_big.png").exists());

   // 4. Non-2xx status fails cleanly.
   let (url_404, h_404) = spawn_http_server(404, Vec::new(), b"nope".to_vec(), None);
   assert!(
      save_attachment_with_agent(
         &agent,
         &dir.0,
         &url_404,
         "missing.png",
         64,
         Instant::now() + Duration::from_secs(5),
      )
      .is_err()
   );
   h_404.join().unwrap();

   // 5. Already-expired deadline rejects cleanly.
   let (url_to, h_to) = spawn_http_server(200, Vec::new(), vec![3u8; 32], None);
   assert!(
      save_attachment_with_agent(
         &agent,
         &dir.0,
         &url_to,
         "expired.png",
         64,
         Instant::now(),
      )
      .is_err()
   );
   h_to.join().unwrap();

   let parts: Vec<_> = fs::read_dir(&dir.0)
      .unwrap()
      .filter_map(Result::ok)
      .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
      .collect();
   assert!(parts.is_empty(), "leftover .part files found: {parts:?}");
}

#[test]
fn open_exclusive_file_rejects_existing_regular_file_and_symlink() {
   let dir = TempDir::new("oexcl");

   // (a) Pre-existing regular file fails with AlreadyExists without truncation.
   let existing = dir.0.join("existing.part");
   fs::write(&existing, b"keep-me").unwrap();
   let err = open_exclusive_file(&existing).expect_err("existing file must be rejected");
   assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
   assert_eq!(fs::read(&existing).unwrap(), b"keep-me");

   // Fresh path succeeds and keeps 0o600 permissions on Unix.
   let fresh = dir.0.join("fresh.part");
   let _file = open_exclusive_file(&fresh).expect("fresh path must succeed");
   assert!(fresh.exists());
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      assert_eq!(fs::metadata(&fresh).unwrap().permissions().mode() & 0o777, 0o600);
   }

   // (b) Pre-existing symlinks (live and dangling) fail without touching targets.
   #[cfg(unix)]
   {
      use std::os::unix::fs::symlink;

      let target = dir.0.join("target.txt");
      fs::write(&target, b"untouched").unwrap();
      let link = dir.0.join("link.part");
      symlink(&target, &link).unwrap();

      let err = open_exclusive_file(&link).expect_err("symlink to file must be rejected");
      assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
      assert_eq!(fs::read(&target).unwrap(), b"untouched");

      let missing = dir.0.join("missing.txt");
      let dangling = dir.0.join("dangling.part");
      symlink(&missing, &dangling).unwrap();

      let err = open_exclusive_file(&dangling).expect_err("dangling symlink must be rejected");
      assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
      assert!(!missing.exists());
   }
}

#[test]
fn download_agent_refuses_http_302_redirects() {
   let dir = TempDir::new("redirect");

   let target_hits = Arc::new(AtomicUsize::new(0));
   let target_done = Arc::new(AtomicBool::new(false));
   let target_hits_srv = Arc::clone(&target_hits);
   let target_done_srv = Arc::clone(&target_done);
   let target_listener = TcpListener::bind("127.0.0.1:0").expect("bind target");
   let target_addr = target_listener.local_addr().expect("target addr");
   target_listener.set_nonblocking(true).expect("nonblocking");
   let target_handle = std::thread::spawn(move || {
      let body = b"SHOULD-NOT-BE-FOLLOWED";
      while !target_done_srv.load(Ordering::Acquire) {
         match target_listener.accept() {
            Ok((mut stream, _)) => {
               target_hits_srv.fetch_add(1, Ordering::SeqCst);
               let mut req_buf = [0u8; 1024];
               let _ = stream.read(&mut req_buf);
               let head = format!(
                  "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                  body.len()
               );
               let _ = stream.write_all(head.as_bytes());
               let _ = stream.write_all(body);
               return;
            },
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
               std::thread::sleep(Duration::from_millis(10));
            },
            Err(_) => return,
         }
      }
   });

   let target_url = format!("http://evil.test:{}/final.png", target_addr.port());
   let redir_listener = TcpListener::bind("127.0.0.1:0").expect("bind redirect");
   let redir_addr = redir_listener.local_addr().expect("redirect addr");
   let redir_handle = std::thread::spawn(move || {
      if let Ok((mut stream, _)) = redir_listener.accept() {
         let mut req_buf = [0u8; 1024];
         let _ = stream.read(&mut req_buf);
         let resp = format!(
            "HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: {target_url}\r\nContent-Length: 0\r\n\r\n"
         );
         let _ = stream.write_all(resp.as_bytes());
      }
   });

   let resolver_calls = Arc::new(AtomicUsize::new(0));
   let resolver_calls_cb = Arc::clone(&resolver_calls);
   let redir_suffix = format!(":{}", redir_addr.port());
   let agent = build_download_agent_with_resolver(move |netloc| {
      resolver_calls_cb.fetch_add(1, Ordering::SeqCst);
      if netloc.ends_with(&redir_suffix) {
         Ok(vec![redir_addr])
      } else {
         Ok(vec![target_addr])
      }
   });

   let redir_url = format!("http://cdn.test:{}/start.png", redir_addr.port());
   let res = save_attachment_with_agent(
      &agent,
      &dir.0,
      &redir_url,
      "redir.png",
      64,
      Instant::now() + Duration::from_secs(5),
   );
   redir_handle.join().unwrap();
   target_done.store(true, Ordering::Release);
   target_handle.join().unwrap();

   let err = res.expect_err("302 redirect must not be followed");
   assert!(err.contains("302"), "expected HTTP 302 error, got: {err}");
   assert!(resolver_calls.load(Ordering::SeqCst) >= 1);
   assert_eq!(target_hits.load(Ordering::SeqCst), 0);
   assert!(fs::read_dir(&dir.0).unwrap().next().is_none());
}
