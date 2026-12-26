use std::{
   fs,
   path::{
      Path,
      PathBuf,
   },
};

use super::{
   MAX_ARCHIVE_ENTRIES,
   MAX_COMPRESSED_BYTES,
   MAX_DECOMPRESSED_BYTES,
   extract::{
      swap_staged_into_dest,
      verify_extract_and_swap_from_reader,
      verify_extract_and_swap_from_reader_with_progress,
   },
   unique_tag,
};

fn temp_dir(label: &str) -> PathBuf {
   let dir = std::env::temp_dir().join(format!("phencord-extract-dest-{label}-{}", unique_tag()));
   fs::create_dir_all(&dir).unwrap();
   dir
}

#[test]
fn rejects_regular_file_destination_without_leaking_backup() {
   let root = temp_dir("regfile");
   let staging = root.join("staging");
   let dest = root.join("file-dest");
   let backup = root.join(".backup-old");
   fs::create_dir_all(&staging).unwrap();
   fs::write(staging.join("new.txt"), b"new").unwrap();
   fs::write(&dest, b"keep-me").unwrap();

   let err = swap_staged_into_dest(&staging, &dest, &backup).unwrap_err();
   assert!(
      err.to_string().contains("non-directory"),
      "unexpected error: {err}"
   );
   assert_eq!(fs::read(&dest).unwrap(), b"keep-me");
   assert!(!backup.exists());

   let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn rejects_symlink_dangling_symlink_and_trailing_slash_symlink() {
   let root = temp_dir("symlinks");
   let staging = root.join("staging");
   let target = root.join("real-target");
   let sym_dir = root.join("sym-dir");
   let sym_dangling = root.join("sym-dangling");
   let backup = root.join(".backup-old");
   fs::create_dir_all(&staging).unwrap();
   fs::create_dir_all(&target).unwrap();
   fs::write(target.join("untouched.txt"), b"safe").unwrap();
   std::os::unix::fs::symlink(&target, &sym_dir).unwrap();
   std::os::unix::fs::symlink(root.join("missing"), &sym_dangling).unwrap();

   let trailing = PathBuf::from(format!("{}/", sym_dir.display()));
   for dest in [&sym_dir, &trailing, &sym_dangling] {
      let err = swap_staged_into_dest(&staging, dest, &backup).unwrap_err();
      assert!(
         err.to_string().contains("symlink"),
         "unexpected error for {}: {err}",
         dest.display()
      );
   }
   assert_eq!(fs::read(target.join("untouched.txt")).unwrap(), b"safe");
   assert!(!backup.exists());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_root_dot_and_parent_destinations_and_handles_single_segment_name() {
   let garbage = b"not-brotli";
   let wrong_sha = "0".repeat(64);
   for bad in ["", "/", ".", "..", "foo/.", "foo/.."] {
      let err = verify_extract_and_swap_from_reader(
         &garbage[..],
         &wrong_sha,
         garbage.len() as u64,
         Path::new(bad),
         MAX_COMPRESSED_BYTES,
         MAX_DECOMPRESSED_BYTES,
         MAX_ARCHIVE_ENTRIES,
      )
      .unwrap_err();
      assert!(
         !err.to_string().contains("No such file or directory"),
         "bad dest {bad:?} should fail validation explicitly, got: {err}"
      );
   }

   // Single-segment relative path must NOT fail with create_dir_all("") ENOENT.
   let rel_name = PathBuf::from(format!("phencord-rel-nonexistent-{}", unique_tag()));
   let err = verify_extract_and_swap_from_reader(
      &garbage[..],
      &wrong_sha,
      garbage.len() as u64,
      &rel_name,
      MAX_COMPRESSED_BYTES,
      MAX_DECOMPRESSED_BYTES,
      MAX_ARCHIVE_ENTRIES,
   )
   .unwrap_err();
   assert!(
      err.to_string().contains("SHA-256 verification failed"),
      "single-segment relative path should reach hash verification, got: {err}"
   );
}

#[test]
fn progress_callback_reports_monotonic_bytes_and_extracts_verified_archive() {
   use std::io::Write as _;

   use sha2::{
      Digest,
      Sha256,
   };

   let root = temp_dir("progress");
   let dest = root.join("extracted");

   let mut tar_bytes = Vec::new();
   {
      let mut builder = tar::Builder::new(&mut tar_bytes);
      let payload = vec![b'A'; 400 * 1024];
      let mut header = tar::Header::new_gnu();
      header.set_size(payload.len() as u64);
      header.set_mode(0o644);
      header.set_cksum();
      builder
         .append_data(&mut header, "files/hello.bin", payload.as_slice())
         .unwrap();
      builder.finish().unwrap();
   }

   let mut compressed = Vec::new();
   {
      let mut enc = brotli::CompressorWriter::new(&mut compressed, 4096, 1, 20);
      enc.write_all(&tar_bytes).unwrap();
      enc.flush().unwrap();
   }
   let sha_hex: String = Sha256::digest(&compressed)
      .iter()
      .map(|b| format!("{b:02x}"))
      .collect();

   let mut events: Vec<(u64, Option<u64>)> = Vec::new();
   let out = verify_extract_and_swap_from_reader_with_progress(
      compressed.as_slice(),
      &sha_hex,
      compressed.len() as u64,
      &dest,
      MAX_COMPRESSED_BYTES,
      MAX_DECOMPRESSED_BYTES,
      MAX_ARCHIVE_ENTRIES,
      &mut |done, total| events.push((done, total)),
      || Ok(()),
   )
   .unwrap();

   assert_eq!(out, dest);
   assert_eq!(fs::read(dest.join("hello.bin")).unwrap().len(), 400 * 1024);
   assert!(!events.is_empty());
   for win in events.windows(2) {
      assert!(
         win[0].0 <= win[1].0,
         "progress must be monotonic: {events:?}"
      );
   }
   assert_eq!(
      events.last().copied(),
      Some((compressed.len() as u64, Some(compressed.len() as u64)))
   );

   let _ = fs::remove_dir_all(&root);
}
