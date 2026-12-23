//! Makes Discord look at its finished lists right away.

use super::{
   addrs::ResolvedActions,
   app,
   jobs,
   store::SHARED_CLIENT_SLOT_OFF,
};

/// Tells the client of the signed-in account that the pictures of no game at
/// all changed. That changes nothing, but its worker then goes over the lists
/// on screen (channels, members, friends) instead of waiting for the next real
/// change. `false` where the client is out of reach, the lists follow with that
/// change then.
///
/// # Safety
/// `announce_games` must be the live address of the scanner's
/// `announce_games_rva`.
pub(crate) unsafe fn refresh_lists(announce_games: usize) -> bool {
   let job = move || {
      app::with_app_update(|app_ptr, addrs| {
         #[cfg(test)]
         if super::tests::record_action_call("refresh_lists", "") {
            return;
         }
         // SAFETY: Discord's UI thread inside the App update wrapper, the
         // address is the caller's.
         unsafe { announce_no_games(app_ptr, addrs, announce_games) }
      });
   };
   jobs::enqueue_with_owner(None, Box::new(job)) == jobs::EnqueueStatus::Queued
}

/// # Safety
/// As for [`refresh_lists`], on Discord's UI thread inside the App update
/// wrapper.
pub(super) unsafe fn announce_no_games(
   app_ptr: usize,
   addrs: &ResolvedActions,
   announce_games: usize,
) {
   // SAFETY: The slot of the first account holds the `Arc<Client>` Discord
   // itself passes to this function. The slice of no games is empty.
   unsafe {
      let Some(shared) = app::first_account_shared(app_ptr, addrs) else {
         return;
      };
      let client = (shared + SHARED_CLIENT_SLOT_OFF) as *const usize;
      if *client < 0x10000 {
         return;
      }
      let announce: unsafe extern "C-unwind" fn(*const usize, *const u64, usize) =
         std::mem::transmute(announce_games);
      announce(client, [0u64; 0].as_ptr(), 0);
   }
}
