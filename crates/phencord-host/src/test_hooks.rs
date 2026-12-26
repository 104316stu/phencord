//! Help for tests that attach a hook themselves.

use std::{
   thread,
   time::Duration,
};

use phencord_hook::HookError;

/// Attaching is refused while another thread cannot be stopped in time, which
/// happens on a busy machine. It is worth another try then, as in the program.
pub(crate) fn retry_busy<T>(
   mut attach: impl FnMut() -> Result<T, HookError>,
) -> Result<T, HookError> {
   for _ in 0..40 {
      match attach() {
         Err(HookError::Busy { .. }) => thread::sleep(Duration::from_millis(50)),
         other => return other,
      }
   }
   attach()
}

#[test]
fn a_refused_hook_is_tried_again_and_another_error_is_not() {
   let mut left = 3;
   let attached = retry_busy(|| {
      if left == 0 {
         return Ok(7);
      }
      left -= 1;
      Err(HookError::Busy { addr: 0x1000 })
   });
   assert_eq!(attached.ok(), Some(7));

   let mut tries = 0;
   let denied = retry_busy(|| {
      tries += 1;
      Err::<(), _>(HookError::InvalidTarget { addr: 0x1000 })
   });
   assert!(matches!(denied, Err(HookError::InvalidTarget { .. })));
   assert_eq!(tries, 1);
}
