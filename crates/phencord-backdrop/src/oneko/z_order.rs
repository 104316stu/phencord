//! Pure cross-platform Z-order placement policy for the Windows `oneko`
//! layered popup window.

#![forbid(unsafe_code)]

/// Target `insert_after` band argument for `SetWindowPos`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ZOrderInsert {
   /// Place at the top of the non-topmost band (`HWND_TOP`).
   Top,
   /// Place at the top of the topmost band (`HWND_TOPMOST`).
   Topmost,
   /// Place immediately below the window returned by `GW_HWNDPREV`.
   AboveHost,
}

/// Action sequence needed to keep the `oneko` popup directly above its host
/// window without promoting it to `WS_EX_TOPMOST` or passing a higher-UIPI
/// topmost window handle into `SetWindowPos`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ZOrderAction {
   /// Call `SetWindowPos(hwnd, HWND_NOTOPMOST, ...)` first to clear a stray
   /// `WS_EX_TOPMOST` style bit before ordering inside the normal band.
   pub demote_notopmost: bool,
   /// Desired relative insertion target after any optional demotion.
   pub insert:           ZOrderInsert,
}

/// Computes the safe Z-order update for `hwnd` relative to `host` and
/// `above = GetWindow(host, GW_HWNDPREV)`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) const fn choose_z_order_action(
   host_is_topmost: bool,
   above_exists: bool,
   above_is_topmost: bool,
   self_is_topmost: bool,
) -> ZOrderAction {
   if host_is_topmost {
      let insert = if above_exists && above_is_topmost {
         ZOrderInsert::AboveHost
      } else {
         ZOrderInsert::Topmost
      };
      return ZOrderAction {
         demote_notopmost: false,
         insert,
      };
   }
   let insert = if above_exists && !above_is_topmost {
      ZOrderInsert::AboveHost
   } else {
      ZOrderInsert::Top
   };
   ZOrderAction {
      demote_notopmost: self_is_topmost,
      insert,
   }
}

/// Returns the fallback Z-order target when `SetWindowPos(hwnd, above, ..)`
/// fails (e.g., due to UIPI / cross-ZBID rejection).
///
/// Only falls back to `HWND_TOPMOST` when `host` itself is topmost; for a
/// normal host window covered by an elevated neighbor, returning `None` avoids
/// promoting `oneko` to `HWND_TOP` above unrelated active apps on every tick.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) const fn fallback_on_above_failure(host_is_topmost: bool) -> Option<ZOrderInsert> {
   if host_is_topmost {
      Some(ZOrderInsert::Topmost)
   } else {
      None
   }
}
