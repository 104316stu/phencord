//! Shared cross-platform recursive directory copy (preserving symlinks and
//! applying directory permissions after copying children) and cross-device
//! error detection for Discord Phoenix staging and atomic swaps.
#![forbid(unsafe_code)]

use std::{
   fs,
   io,
   path::Path,
};

const MAX_COPY_DEPTH: usize = 64;

/// Returns `true` when `err` indicates a cross-device rename failure (`EXDEV`
/// on Unix, `ERROR_NOT_SAME_DEVICE` on Windows).
pub fn is_cross_device(err: &io::Error) -> bool {
   #[cfg(unix)]
   {
      // EXDEV = 18 on macOS and Linux.
      err.raw_os_error() == Some(18)
   }
   #[cfg(windows)]
   {
      // ERROR_NOT_SAME_DEVICE = 17.
      err.raw_os_error() == Some(17)
   }
}

/// Recursively copies `src` into a newly created `dst` directory, preserving
/// symlinks, capping nesting depth, and applying source directory permissions
/// strictly AFTER children are written (so read-only `0o555` directories copy
/// cleanly).
pub fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
   copy_dir_recursive_inner(src, dst, 0)
}

fn copy_dir_recursive_inner(src: &Path, dst: &Path, depth: usize) -> io::Result<()> {
   if depth > MAX_COPY_DEPTH {
      return Err(io::Error::new(
         io::ErrorKind::InvalidData,
         "directory nesting too deep while copying Discord Phoenix directory",
      ));
   }
   let src_meta = fs::symlink_metadata(src)?;
   fs::create_dir(dst)?;

   for entry in fs::read_dir(src)? {
      let entry = entry?;
      let entry_path = entry.path();
      let out_path = dst.join(entry.file_name());
      let ft = entry.file_type()?;
      if ft.is_symlink() {
         let link_target = fs::read_link(&entry_path)?;
         #[cfg(unix)]
         {
            std::os::unix::fs::symlink(&link_target, &out_path)?;
         }
         #[cfg(windows)]
         {
            // Inspect the source tree (already populated) rather than the
            // half-copied destination tree to determine symlink kind.
            let src_hint = entry_path
               .parent()
               .map(|p| p.join(&link_target))
               .unwrap_or_else(|| link_target.clone());
            if src_hint.is_dir() {
               std::os::windows::fs::symlink_dir(&link_target, &out_path)?;
            } else {
               std::os::windows::fs::symlink_file(&link_target, &out_path)?;
            }
         }
      } else if ft.is_dir() {
         copy_dir_recursive_inner(&entry_path, &out_path, depth + 1)?;
      } else if ft.is_file() {
         fs::copy(&entry_path, &out_path)?;
      }
   }

   // Apply directory permissions after children exist so read-only source dirs
   // (e.g. `0o555`) do not block creating files inside `dst`.
   let _ = fs::set_permissions(dst, src_meta.permissions());
   Ok(())
}

#[cfg(test)]
mod tests {
   use std::path::PathBuf;

   use super::*;
   use crate::phoenix::unique_tag;

   fn temp_dir(label: &str) -> PathBuf {
      let dir = std::env::temp_dir().join(format!("phencord-fscopy-{label}-{}", unique_tag()));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(&dir).unwrap();
      dir
   }

   #[test]
   fn copies_nested_directories_and_files() {
      let root = temp_dir("nested");
      let src = root.join("src");
      let nested = src.join("sub/deep");
      let dst = root.join("dst");

      fs::create_dir_all(&nested).unwrap();
      fs::write(src.join("top.txt"), b"top-bytes").unwrap();
      fs::write(nested.join("leaf.bin"), b"leaf-bytes").unwrap();

      copy_dir_recursive(&src, &dst).unwrap();
      assert_eq!(fs::read(dst.join("top.txt")).unwrap(), b"top-bytes");
      assert_eq!(
         fs::read(dst.join("sub/deep/leaf.bin")).unwrap(),
         b"leaf-bytes"
      );

      let _ = fs::remove_dir_all(&root);
   }

   #[cfg(unix)]
   #[test]
   fn copies_tree_with_readonly_0555_directory_and_symlinks() {
      use std::os::unix::fs::PermissionsExt;

      let root = temp_dir("ro555");
      let src = root.join("src");
      let ro_sub = src.join("readonly_dir");
      let dst = root.join("dst");

      fs::create_dir_all(&ro_sub).unwrap();
      fs::write(ro_sub.join("data.txt"), b"hello").unwrap();
      std::os::unix::fs::symlink("data.txt", ro_sub.join("link.txt")).unwrap();
      fs::set_permissions(&ro_sub, fs::Permissions::from_mode(0o555)).unwrap();

      let res = copy_dir_recursive(&src, &dst);

      // Restore writable perms before assertions/cleanup.
      let _ = fs::set_permissions(&ro_sub, fs::Permissions::from_mode(0o755));
      let dst_ro = dst.join("readonly_dir");
      let dst_mode = fs::metadata(&dst_ro)
         .map(|m| m.permissions().mode() & 0o777)
         .ok();
      let _ = fs::set_permissions(&dst_ro, fs::Permissions::from_mode(0o755));

      res.unwrap();
      assert_eq!(dst_mode, Some(0o555));
      assert_eq!(fs::read(dst_ro.join("data.txt")).unwrap(), b"hello");
      assert_eq!(
         fs::read_link(dst_ro.join("link.txt")).unwrap(),
         PathBuf::from("data.txt")
      );

      let _ = fs::remove_dir_all(&root);
   }
}
