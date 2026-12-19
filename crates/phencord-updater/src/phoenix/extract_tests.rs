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
