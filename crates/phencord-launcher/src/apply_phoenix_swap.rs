//! Atomic directory swap with Windows retry and verified rollback for
//! `phencord apply-phoenix-update`.
#![forbid(unsafe_code)]

use std::{
   fs,
   path::Path,
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
   time::{
      Duration,
      Instant,
   },
};

use anyhow::{
   Context,
   Result,
};
use phencord_updater::{
   copy_dir_recursive,
   is_cross_device,
};

const DIR_SWAP_RETRY_TIMEOUT: Duration = Duration::from_secs(10);

static SWAP_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) fn rename_dir_with_retry(from: &Path, to: &Path) -> Result<()> {
   let deadline = Instant::now() + DIR_SWAP_RETRY_TIMEOUT;
   loop {
      match fs::rename(from, to) {
         Ok(()) => return Ok(()),
         Err(err) if cfg!(target_os = "windows") && Instant::now() < deadline => {
            let _ = err;
            std::thread::sleep(Duration::from_millis(150));
         },
         Err(err) => {
            return Err(err).with_context(|| {
               format!(
                  "failed renaming directory {} -> {}",
                  from.display(),
                  to.display()
               )
            });
         },
      }
   }
}

fn cleanup_failed_new(sibling_new: &Path, staged: &Path, moved_from_staged: bool) {
   if moved_from_staged {
      let _ = fs::rename(sibling_new, staged);
   } else {
      let _ = fs::remove_dir_all(sibling_new);
   }
}

pub(super) fn swap_phoenix_dir_with_commit_using<R, F>(
   staged: &Path,
   target: &Path,
   mut rename_dir: R,
   commit_after_swap: F,
) -> Result<()>
where
   R: FnMut(&Path, &Path) -> Result<()>,
   F: FnOnce() -> Result<()>,
{
   let parent = target
      .parent()
      .context("target Phoenix dir has no parent directory")?;
   let seq = SWAP_SEQ.fetch_add(1, Ordering::Relaxed);
   let my_pid = std::process::id();
   let sibling_new = parent.join(format!(".phencord-phoenix-new-{my_pid}-{seq}"));
   let sibling_bak = parent.join(format!(".phencord-phoenix-old-{my_pid}-{seq}"));

   let moved_from_staged = match fs::rename(staged, &sibling_new) {
      Ok(()) => true,
      Err(err) if is_cross_device(&err) => {
         if let Err(copy_err) = copy_dir_recursive(staged, &sibling_new) {
            let _ = fs::remove_dir_all(&sibling_new);
            return Err(copy_err).with_context(|| {
               format!(
                  "failed copying staged Phoenix install {} -> {}",
                  staged.display(),
                  sibling_new.display()
               )
            });
         }
         false
      },
      Err(err) => {
         return Err(err).with_context(|| {
            format!(
               "failed moving staged Phoenix install {} -> {}",
               staged.display(),
               sibling_new.display()
            )
         });
      },
   };

   if let Err(err) = rename_dir(target, &sibling_bak) {
      cleanup_failed_new(&sibling_new, staged, moved_from_staged);
      return Err(err).with_context(|| {
         format!(
            "failed moving existing Discord install {} to backup",
            target.display()
         )
      });
   }

   if let Err(err) = rename_dir(&sibling_new, target) {
      let restore_res = rename_dir(&sibling_bak, target);
      cleanup_failed_new(&sibling_new, staged, moved_from_staged);
      return match restore_res {
         Ok(()) => {
            Err(err).with_context(|| {
               format!(
                  "failed moving new Discord install into {} (rolled back)",
                  target.display()
               )
            })
         },
         Err(restore_err) => {
            Err(err).with_context(|| {
               format!(
                  "failed moving new Discord install into {} and restore failed ({restore_err:#}); \
                   previous install kept at {}",
                  target.display(),
                  sibling_bak.display()
               )
            })
         },
      };
   }

   if let Err(err) = commit_after_swap() {
      let move_back_res = rename_dir(target, &sibling_new);
      let restore_res = move_back_res.and_then(|()| rename_dir(&sibling_bak, target));
      return match restore_res {
         Ok(()) => {
            cleanup_failed_new(&sibling_new, staged, moved_from_staged);
            Err(err).context("post-swap commit failed (rolled back Discord install)")
         },
         Err(restore_err) => {
            Err(err).with_context(|| {
               format!(
                  "post-swap commit failed and restore failed ({restore_err:#}); \
                   previous install kept at {}",
                  sibling_bak.display()
               )
            })
         },
      };
   }

   let _ = fs::remove_dir_all(&sibling_bak);
   Ok(())
}

pub(super) fn swap_phoenix_dir_with_commit<F>(
   staged: &Path,
   target: &Path,
   commit_after_swap: F,
) -> Result<()>
where
   F: FnOnce() -> Result<()>,
{
   swap_phoenix_dir_with_commit_using(staged, target, rename_dir_with_retry, commit_after_swap)
}
