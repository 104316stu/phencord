use std::{
   fs,
   io::Write,
   path::PathBuf,
};

use brotli::CompressorWriter;
use sha2::{
   Digest,
   Sha256,
};

use super::{
   extract::{
      swap_staged_into_dest,
      verify_extract_and_swap_from_reader,
   },
   *,
};

fn sha256_hex(data: &[u8]) -> String {
   let digest = Sha256::digest(data);
   let mut hex = String::with_capacity(64);
   for b in digest {
      use std::fmt::Write as _;
      let _ = write!(hex, "{b:02x}");
   }
   hex
}

fn compress_brotli(tar_bytes: &[u8]) -> Vec<u8> {
   let mut comp = CompressorWriter::new(Vec::new(), 4096, 1, 20);
   comp.write_all(tar_bytes).unwrap();
   comp.into_inner()
}

/// Builds a raw POSIX ustar tar entry directly (allowing malicious paths like
/// `../escape` that `tar::Builder` itself would block).
fn raw_tar_entry(name: &str, typeflag: u8, linkname: &str, data: &[u8], mode: u32) -> Vec<u8> {
   let mut hdr = [0u8; 512];
   let nb = name.as_bytes();
   hdr[..nb.len()].copy_from_slice(nb);
   let mode_s = format!("{mode:07o}\0");
   hdr[100..108].copy_from_slice(mode_s.as_bytes());
   hdr[108..116].copy_from_slice(b"0000000\0");
   hdr[116..124].copy_from_slice(b"0000000\0");
   let size_s = format!("{:011o}\0", data.len());
   hdr[124..136].copy_from_slice(size_s.as_bytes());
   hdr[136..148].copy_from_slice(b"00000000000\0");
   hdr[148..156].fill(b' ');
   hdr[156] = typeflag;
   let lb = linkname.as_bytes();
   hdr[157..157 + lb.len()].copy_from_slice(lb);
   hdr[257..263].copy_from_slice(b"ustar\0");
   hdr[263..265].copy_from_slice(b"00");

   let chksum: u32 = hdr.iter().map(|&b| b as u32).sum();
   let chk_s = format!("{chksum:06o}\0 ");
   hdr[148..156].copy_from_slice(chk_s.as_bytes());

   let mut out = Vec::with_capacity(512 + data.len() + 512);
   out.extend_from_slice(&hdr);
   out.extend_from_slice(data);
   let rem = data.len() % 512;
   if rem != 0 {
      out.extend(std::iter::repeat_n(0u8, 512 - rem));
   }
   out
}

fn finish_tar(entries: &[Vec<u8>]) -> Vec<u8> {
   let mut out = Vec::new();
   for e in entries {
      out.extend_from_slice(e);
   }
   out.extend(std::iter::repeat_n(0u8, 1024));
   out
}

fn test_root(label: &str) -> PathBuf {
   let dir = std::env::temp_dir().join(format!("phencord-phoenix-test-{label}-{}", unique_tag()));
   fs::create_dir_all(&dir).unwrap();
   dir
}

#[test]
fn validates_discord_cdn_urls_and_platform_arch() {
   assert!(validate_platform_arch("osx", "arm64").is_ok());
   assert!(validate_platform_arch("win", "x64").is_ok());
   assert!(validate_platform_arch("linux", "x64").is_ok());
   assert!(validate_platform_arch("osx&foo=1", "arm64").is_err());
   assert!(validate_platform_arch("osx", "../x64").is_err());

   for ok in [
      "https://development.dl2.discordapp.net/distro/phoenix/development/osx/arm64/1.0/full.distro",
      "https://dl-development.discordapp.net/distro/full.distro",
      "https://dl.discordapp.net/apps/osx/full.distro",
      "https://updates.discord.com/distributions/phoenix/manifests/latest",
   ] {
      assert!(validate_discord_cdn_url(ok).is_ok(), "should allow {ok}");
   }

   for bad in [
      "http://dl.discordapp.net/full.distro",
      "https://evil.com/full.distro",
      "https://discordapp.net.evil.com/full.distro",
      "https://updates.discord.com@evil.com/full.distro",
      "https://dl.discordapp.net:8443/full.distro",
      "https://.discordapp.net/full.distro",
      "https://-.discordapp.net/full.distro",
      "https://dl-.discordapp.net/full.distro",
      "https://dl-bad-.discordapp.net/full.distro",
      "https://dl-a.b.discordapp.net/full.distro",
      "https://media.discordapp.net/attachments/1/2/full.distro",
      "https://images-ext-1.discordapp.net/external/x/full.distro",
      "https://cdn.discordapp.net/full.distro",
      "https://foo.discord.com/full.distro",
      "https://dl.discordapp.net/caf\u{00e9}/full.distro",
      "https://dl.discordapp.net",
      "https://dl.discordapp.net/a b",
   ] {
      assert!(
         validate_discord_cdn_url(bad).is_err(),
         "should reject {bad}"
      );
   }
   for bad in [
      "https://updates.discord.com/distro/full.distro",
      "https://dl.discordapp.net/a/full.distro#frag",
      "https://dl.discordapp.net/a#b/full.distro",
   ] {
      assert!(
         validate_discord_distro_cdn_url(bad).is_err(),
         "should reject {bad}"
      );
   }
   assert!(validate_discord_distro_cdn_url("https://dl-canary.discordapp.net/full.distro").is_ok());
   assert!(
      validate_discord_distro_cdn_url("https://ptb.dl2.discordapp.net/distro/full.distro").is_ok()
   );
}

#[test]
fn rejects_sha256_mismatch_strictly_before_decompression() {
   let root = test_root("sha-mismatch");
   let dest = root.join("phoenix");
   // Not even valid brotli bytes! If decompression ran before hash
   // verification, it would fail with a brotli/tar error instead of SHA-256
   // verification failure.
   let garbage = b"not-valid-brotli-or-tar-at-all";
   let wrong_sha = "0".repeat(64);

   let err = verify_extract_and_swap_from_reader(
      &garbage[..],
      &wrong_sha,
      garbage.len() as u64,
      &dest,
      MAX_COMPRESSED_BYTES,
      MAX_DECOMPRESSED_BYTES,
      MAX_ARCHIVE_ENTRIES,
   )
   .unwrap_err();

   assert!(
      err.to_string().contains("SHA-256 verification failed"),
      "unexpected error: {err}"
   );
   assert!(!dest.exists());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_tar_slip_paths_and_disallowed_entry_types() {
   let cases: &[(&str, Vec<Vec<u8>>)] = &[
      ("parent-escape", vec![raw_tar_entry(
         "files/../../pwned.txt",
         b'0',
         "",
         b"pwn",
         0o644,
      )]),
      ("root-escape", vec![raw_tar_entry(
         "../pwned.txt",
         b'0',
         "",
         b"pwn",
         0o644,
      )]),
      ("absolute-path", vec![raw_tar_entry(
         "/tmp/pwned.txt",
         b'0',
         "",
         b"pwn",
         0o644,
      )]),
      ("hardlink", vec![
         raw_tar_entry("files/a.txt", b'0', "", b"ok", 0o644),
         raw_tar_entry("files/hl.txt", b'1', "files/a.txt", b"", 0o644),
      ]),
      ("absolute-symlink", vec![raw_tar_entry(
         "files/sym",
         b'2',
         "/etc/passwd",
         b"",
         0o777,
      )]),
      ("escaping-symlink", vec![raw_tar_entry(
         "files/sub/sym",
         b'2',
         "../../outside.txt",
         b"",
         0o777,
      )]),
      ("symlink-dir-traversal", vec![
         raw_tar_entry("files/real/", b'5', "", b"", 0o755),
         raw_tar_entry("files/dirlink", b'2', "real", b"", 0o777),
         raw_tar_entry("files/dirlink/file.txt", b'0', "", b"hi", 0o644),
      ]),
      ("fifo-entry", vec![raw_tar_entry(
         "files/pipe",
         b'6',
         "",
         b"",
         0o644,
      )]),
   ];

   for (label, entries) in cases {
      let root = test_root(label);
      let dest = root.join("phoenix");
      let compressed = compress_brotli(&finish_tar(entries));
      let sha = sha256_hex(&compressed);

      let res = verify_extract_and_swap_from_reader(
         &compressed[..],
         &sha,
         compressed.len() as u64,
         &dest,
         MAX_COMPRESSED_BYTES,
         MAX_DECOMPRESSED_BYTES,
         MAX_ARCHIVE_ENTRIES,
      );
      assert!(res.is_err(), "case '{label}' should have been rejected");
      assert!(!dest.exists(), "case '{label}' should not create dest");

      let _ = fs::remove_dir_all(&root);
   }
}

#[test]
fn extracts_valid_archive_with_intra_staging_symlink_and_swaps_dest() {
   let root = test_root("valid-swap");
   let dest = root.join("phoenix");
   fs::create_dir_all(&dest).unwrap();
   fs::write(dest.join("old.txt"), "old-version").unwrap();

   let entries = vec![
      raw_tar_entry("delta_manifest.json", b'0', "", b"{}", 0o644),
      raw_tar_entry("files/", b'5', "", b"", 0o755),
      raw_tar_entry("files/bin/", b'5', "", b"", 0o755),
      raw_tar_entry("files/bin/app", b'0', "", b"hello-phoenix", 0o755),
      raw_tar_entry("files/sub/", b'5', "", b"", 0o755),
      // Creating file symlinks on Windows requires elevated/Developer Mode
      // privileges.
      #[cfg(unix)]
      raw_tar_entry("files/sub/link", b'2', "../bin/app", b"", 0o777),
   ];
   let tar_bytes = finish_tar(&entries);
   let compressed = compress_brotli(&tar_bytes);
   let sha = sha256_hex(&compressed);

   let out = verify_extract_and_swap_from_reader(
      &compressed[..],
      &sha,
      compressed.len() as u64,
      &dest,
      MAX_COMPRESSED_BYTES,
      MAX_DECOMPRESSED_BYTES,
      MAX_ARCHIVE_ENTRIES,
   )
   .unwrap();

   assert_eq!(out, dest);
   assert!(!dest.join("old.txt").exists());
   assert_eq!(fs::read(dest.join("bin/app")).unwrap(), b"hello-phoenix");
   #[cfg(unix)]
   assert_eq!(fs::read(dest.join("sub/link")).unwrap(), b"hello-phoenix");

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_old_build_stays_until_the_new_one_is_complete() {
   let root = test_root("before-swap");
   let dest = root.join("phoenix");
   fs::create_dir_all(&dest).unwrap();
   fs::write(dest.join("old.txt"), "old").unwrap();
   let entries = [
      raw_tar_entry("files/", b'5', "", b"", 0o755),
      raw_tar_entry("files/app", b'0', "", b"new", 0o755),
   ];
   let archive = compress_brotli(&finish_tar(&entries));
   let install = |answer: Result<()>| {
      let downloaded = std::cell::Cell::new(0);
      let out = verify_extract_and_swap_from_reader_with_progress(
         &archive[..],
         &sha256_hex(&archive),
         archive.len() as u64,
         &dest,
         MAX_COMPRESSED_BYTES,
         MAX_DECOMPRESSED_BYTES,
         MAX_ARCHIVE_ENTRIES,
         &mut |done, _| downloaded.set(done),
         || {
            assert_eq!(downloaded.get(), archive.len() as u64);
            assert!(dest.join("old.txt").exists());
            answer
         },
      );
      let left = fs::read_dir(&root).unwrap().count();
      assert_eq!(left, 1, "no temporary files are left");
      out
   };

   let refused = install(Err(anyhow::anyhow!("Discord does not close"))).unwrap_err();
   assert_eq!(refused.to_string(), "Discord does not close");
   assert!(dest.join("old.txt").exists());

   install(Ok(())).unwrap();
   assert!(!dest.join("old.txt").exists());
   assert_eq!(fs::read(dest.join("app")).unwrap(), b"new");

   let _ = fs::remove_dir_all(&root);
}

#[cfg(windows)]
#[test]
fn a_file_in_use_for_a_moment_does_not_stop_the_swap() {
   use std::os::windows::fs::OpenOptionsExt;
   let root = test_root("in-use");
   let (dest, staging) = (root.join("phoenix"), root.join("staging"));
   for dir in [&dest, &staging] {
      fs::create_dir_all(dir).unwrap();
   }
   let old = dest.join("old.txt");
   fs::write(&old, "old").unwrap();
   let mut alone = fs::OpenOptions::new();
   let held = alone.read(true).share_mode(0).open(&old).unwrap();
   let release = std::thread::spawn(move || {
      std::thread::sleep(std::time::Duration::from_millis(400));
      drop(held);
   });

   swap_staged_into_dest(&staging, &dest, &root.join(".backup-old")).unwrap();
   release.join().unwrap();
   assert!(!old.exists());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn backup_swap_rolls_back_on_rename_failure() {
   let root = test_root("rollback");
   let dest = root.join("phoenix");
   fs::create_dir_all(&dest).unwrap();
   fs::write(dest.join("keep.txt"), "precious").unwrap();

   // Non-existent staging causes second rename to fail; backup must restore
   // dest.
   let missing_staging = root.join("does-not-exist");
   let backup = root.join(".backup-old");
   let res = swap_staged_into_dest(&missing_staging, &dest, &backup);
   assert!(res.is_err());
   assert_eq!(
      fs::read_to_string(dest.join("keep.txt")).unwrap(),
      "precious"
   );
   assert!(!backup.exists());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn enforces_compressed_decompressed_and_entry_limits() {
   // Compressed size cap
   let root = test_root("limits");
   let dest = root.join("phoenix");
   let payload = vec![b'A'; 1024];
   let sha = sha256_hex(&payload);
   let err = verify_extract_and_swap_from_reader(
      &payload[..],
      &sha,
      0,
      &dest,
      512,
      MAX_DECOMPRESSED_BYTES,
      MAX_ARCHIVE_ENTRIES,
   )
   .unwrap_err();
   assert!(
      err.to_string().contains("exceeds size limit"),
      "unexpected error: {err}"
   );

   // Decompressed size cap
   let tar_bytes = finish_tar(&[raw_tar_entry(
      "files/big.bin",
      b'0',
      "",
      &[0u8; 4096],
      0o644,
   )]);
   let compressed = compress_brotli(&tar_bytes);
   let sha = sha256_hex(&compressed);
   let err = verify_extract_and_swap_from_reader(
      &compressed[..],
      &sha,
      compressed.len() as u64,
      &dest,
      MAX_COMPRESSED_BYTES,
      2048,
      MAX_ARCHIVE_ENTRIES,
   )
   .unwrap_err();
   assert!(
      err.to_string().contains("byte limit") || err.to_string().contains("failed to read"),
      "unexpected error: {err}"
   );

   // Entry count cap
   let tar_many = finish_tar(&[
      raw_tar_entry("files/a.txt", b'0', "", b"1", 0o644),
      raw_tar_entry("files/b.txt", b'0', "", b"2", 0o644),
      raw_tar_entry("files/c.txt", b'0', "", b"3", 0o644),
   ]);
   let compressed_many = compress_brotli(&tar_many);
   let sha_many = sha256_hex(&compressed_many);
   let err = verify_extract_and_swap_from_reader(
      &compressed_many[..],
      &sha_many,
      compressed_many.len() as u64,
      &dest,
      MAX_COMPRESSED_BYTES,
      MAX_DECOMPRESSED_BYTES,
      2,
   )
   .unwrap_err();
   assert!(
      err.to_string().contains("maximum entry count"),
      "unexpected error: {err}"
   );

   assert!(!dest.exists());
   let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn rejects_dangling_chained_symlink_escape_and_allows_contained_dangling() {
   // Chained dangling symlink whose intermediate symlink bounces back up and
   // escapes staging.
   let escape_cases: &[(&str, Vec<Vec<u8>>)] = &[
      ("dangling-chained-escape", vec![
         raw_tar_entry("files/a/b/c/", b'5', "", b"", 0o755),
         raw_tar_entry("files/a/b/c/up", b'2', "../..", b"", 0o777),
         raw_tar_entry("files/a/x/", b'5', "", b"", 0o755),
         raw_tar_entry("files/a/x/esc", b'2', "../b/c/up/../../outside", b"", 0o777),
      ]),
      ("dangling-chained-root", vec![
         raw_tar_entry("files/a/b/c/", b'5', "", b"", 0o755),
         raw_tar_entry("files/a/b/c/up", b'2', "../..", b"", 0o777),
         raw_tar_entry("files/a/x/", b'5', "", b"", 0o755),
         raw_tar_entry("files/a/x/root", b'2', "../b/c/up/..", b"", 0o777),
      ]),
   ];

   for (label, entries) in escape_cases {
      let root = test_root(label);
      let dest = root.join("phoenix");
      let compressed = compress_brotli(&finish_tar(entries));
      let sha = sha256_hex(&compressed);
      let res = verify_extract_and_swap_from_reader(
         &compressed[..],
         &sha,
         compressed.len() as u64,
         &dest,
         MAX_COMPRESSED_BYTES,
         MAX_DECOMPRESSED_BYTES,
         MAX_ARCHIVE_ENTRIES,
      );
      assert!(res.is_err(), "case '{label}' should have been rejected");
      assert!(!dest.exists(), "case '{label}' should not create dest");
      let _ = fs::remove_dir_all(&root);
   }

   // Valid dangling intra-staging symlink stays inside staging and succeeds.
   let root = test_root("dangling-contained");
   let dest = root.join("phoenix");
   let ok_entries = vec![
      raw_tar_entry("files/sub/", b'5', "", b"", 0o755),
      raw_tar_entry("files/sub/dangling", b'2', "../bin/future", b"", 0o777),
   ];
   let compressed = compress_brotli(&finish_tar(&ok_entries));
   let sha = sha256_hex(&compressed);
   let out = verify_extract_and_swap_from_reader(
      &compressed[..],
      &sha,
      compressed.len() as u64,
      &dest,
      MAX_COMPRESSED_BYTES,
      MAX_DECOMPRESSED_BYTES,
      MAX_ARCHIVE_ENTRIES,
   )
   .unwrap();
   assert_eq!(out, dest);
   assert!(
      fs::symlink_metadata(dest.join("sub/dangling"))
         .unwrap()
         .file_type()
         .is_symlink()
   );
   let _ = fs::remove_dir_all(&root);
}

#[test]
fn validates_pinned_manifest_and_discord_channel() {
   for (raw, expected) in [
      ("development", "development"),
      ("DEV", "development"),
      ("canary", "canary"),
      ("ptb", "ptb"),
      ("stable", "stable"),
   ] {
      assert_eq!(validate_discord_channel(raw).unwrap(), expected);
   }
   assert!(validate_discord_channel("nightly").is_err());

   let url =
      "https://development.dl2.discordapp.net/distro/phoenix/development/osx/arm64/123/full.distro";
   let upper_sha = "AB".repeat(32);
   let m = build_pinned_manifest("2.0.101686", "osx", "arm64", url, &upper_sha, 1024).unwrap();
   assert_eq!(m.version, "2.0.101686");
   assert_eq!(m.sha256, "ab".repeat(32));
   assert_eq!(m.size, 1024);

   let fallback_ver = build_pinned_manifest("", "linux", "x64", url, &upper_sha, 1).unwrap();
   assert_eq!(fallback_ver.version, "pinned");

   let long_ver = "1".repeat(65);
   let cases: &[(&str, &str, &str, &str, &str, u64)] = &[
      ("2.0.101686", "freebsd", "x64", url, &upper_sha, 10),
      ("2.0.101686", "win", "x86", url, &upper_sha, 10),
      (
         "2.0.101686",
         "osx",
         "arm64",
         "http://dl.discordapp.net/a/full.distro",
         &upper_sha,
         10,
      ),
      (
         "2.0.101686",
         "osx",
         "arm64",
         "https://evil.example/a/full.distro",
         &upper_sha,
         10,
      ),
      (
         "2.0.101686",
         "osx",
         "arm64",
         "https://media.discordapp.net/attachments/1/2/full.distro",
         &upper_sha,
         10,
      ),
      (
         "2.0.101686",
         "osx",
         "arm64",
         "https://images-ext-1.discordapp.net/external/x/full.distro",
         &upper_sha,
         10,
      ),
      (
         "2.0.101686",
         "osx",
         "arm64",
         "https://updates.discord.com/a/full.distro",
         &upper_sha,
         10,
      ),
      (
         "2.0.101686",
         "osx",
         "arm64",
         "https://dl.discordapp.net/a/other.bin",
         &upper_sha,
         10,
      ),
      (
         "2.0.101686",
         "osx",
         "arm64",
         "https://dl.discordapp.net/a?x=/full.distro",
         &upper_sha,
         10,
      ),
      (
         "2.0.101686",
         "osx",
         "arm64",
         "https://dl.discordapp.net/a#/full.distro",
         &upper_sha,
         10,
      ),
      (
         "2.0.101686",
         "osx",
         "arm64",
         "https://dl.discordapp.net/a/full.distro#frag",
         &upper_sha,
         10,
      ),
      ("2.0.101686", "osx", "arm64", url, "deadbeef", 10),
      ("2.0.101686", "osx", "arm64", url, &"z".repeat(64), 10),
      ("2.0.101686", "osx", "arm64", url, &upper_sha, 0),
      (
         "2.0.101686",
         "osx",
         "arm64",
         url,
         &upper_sha,
         MAX_COMPRESSED_BYTES + 1,
      ),
      ("bad ver", "osx", "arm64", url, &upper_sha, 10),
      ("2.0\n1", "osx", "arm64", url, &upper_sha, 10),
      ("\t", "osx", "arm64", url, &upper_sha, 10),
      ("2.0\x001", "osx", "arm64", url, &upper_sha, 10),
      ("2.0\x7f1", "osx", "arm64", url, &upper_sha, 10),
      ("2.0\u{009b}1", "osx", "arm64", url, &upper_sha, 10),
      ("2.0\u{202e}1", "osx", "arm64", url, &upper_sha, 10),
      ("2.0/1", "osx", "arm64", url, &upper_sha, 10),
      (&long_ver, "osx", "arm64", url, &upper_sha, 10),
   ];
   for (ver, plat, arch, u, sha, sz) in cases {
      assert!(
         build_pinned_manifest(ver, plat, arch, u, sha, *sz).is_err(),
         "expected error for ({ver}, {plat}, {arch}, {u}, {sz})"
      );
   }
}

#[test]
fn missing_stable_build_http_500_on_linux_arm64_and_404_give_plain_message() {
   use std::net::TcpListener;

   let status_error = |code: u16, reason: &str| -> anyhow::Error {
      let listener = TcpListener::bind("127.0.0.1:0").unwrap();
      let addr = listener.local_addr().unwrap();
      let reason = reason.to_owned();
      let server = std::thread::spawn(move || {
         if let Ok((mut stream, _)) = listener.accept() {
            let mut req = [0u8; 512];
            let _ = std::io::Read::read(&mut stream, &mut req);
            let resp = format!("HTTP/1.1 {code} {reason}\r\nContent-Length: 0\r\n\r\n");
            let _ = stream.write_all(resp.as_bytes());
         }
      });
      let url = format!("http://{addr}/manifest");
      let res = ureq::get(&url)
         .call()
         .with_context(|| format!("failed to request {url}"));
      let _ = server.join();
      res.unwrap_err()
   };

   let linux_arm_500 = map_manifest_fetch_error(
      status_error(500, "Internal Server Error"),
      "linux",
      "arm64",
      DISCORD_CHANNEL,
   );
   let msg = format!("{linux_arm_500:#}");
   assert!(
      msg.contains("does not have a Stable build") && msg.contains("Linux ARM64"),
      "{msg}"
   );
   assert!(!msg.contains("Internal Server Error"), "{msg}");
   assert!(!msg.contains("500"), "{msg}");

   let not_found_404 = map_manifest_fetch_error(
      status_error(404, "Not Found"),
      "win",
      "arm64",
      DISCORD_CHANNEL,
   );
   let msg_404 = format!("{not_found_404:#}");
   assert!(
      msg_404.contains("does not have a Stable build") && msg_404.contains("Windows ARM64"),
      "{msg_404}"
   );

   // Transient HTTP 500 on a supported target stays a server error instead of
   // claiming macOS has no Stable build.
   let mac_500 = map_manifest_fetch_error(
      status_error(500, "Internal Server Error"),
      "osx",
      "arm64",
      DISCORD_CHANNEL,
   );
   let mac_msg = format!("{mac_500:#}");
   assert!(
      !mac_msg.contains("does not have a Stable build"),
      "{mac_msg}"
   );
   assert!(
      mac_msg.contains("failed to fetch Discord Phoenix manifest"),
      "{mac_msg}"
   );
}

#[test]
fn fetch_phoenix_manifest_uses_discord_channel() {
   let mut seen_channel = String::new();
   fetch_phoenix_manifest_with("osx", "arm64", |plat, arch, ch| {
      assert_eq!((plat, arch), ("osx", "arm64"));
      seen_channel = ch.to_owned();
      Ok(())
   })
   .unwrap();
   assert_eq!(seen_channel, DISCORD_CHANNEL);
   assert_eq!(seen_channel, "stable");
}
