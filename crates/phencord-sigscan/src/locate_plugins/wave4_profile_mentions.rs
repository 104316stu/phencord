//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for `accountPanelServerProfile`:
//! - `view_server_profile_menu_rva` (menu builder referencing both
//!   `"view-server-profile"` and `"view-main-profile"`)
//! - `user_panel_account_trigger_rva` (account panel builder referencing both
//!   `"user-panel-account-trigger"` and `"account-target"`)

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_part2::unique_owner_all,
};
use crate::image::{
   BinaryImage,
   CodeRef,
};

const VIEW_SERVER_PROFILE: &[u8] = b"view-server-profile";
const VIEW_MAIN_PROFILE: &[u8] = b"view-main-profile";
const USER_PANEL_ACCOUNT_TRIGGER: &[u8] = b"user-panel-account-trigger";
const ACCOUNT_TARGET: &[u8] = b"account-target";

/// Rodata string VAs and `(&str)` descriptor slots for
/// `accountPanelServerProfile` locators collected before the shared code-ref
/// scan.
pub(crate) struct Wave4ProfileMentionsAnchors {
   view_server_profile: HashSet<u64>,
   view_main_profile:   HashSet<u64>,
   account_trigger:     HashSet<u64>,
   account_target:      HashSet<u64>,
}

impl Wave4ProfileMentionsAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         view_server_profile: direct_and_slots(img, VIEW_SERVER_PROFILE),
         view_main_profile:   direct_and_slots(img, VIEW_MAIN_PROFILE),
         account_trigger:     direct_and_slots(img, USER_PANEL_ACCOUNT_TRIGGER),
         account_target:      direct_and_slots(img, ACCOUNT_TARGET),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.view_server_profile);
      out.extend(&self.view_main_profile);
      out.extend(&self.account_trigger);
      out.extend(&self.account_target);
   }
}

/// Populates `view_server_profile_menu_rva` and
/// `user_panel_account_trigger_rva` on `out` when each resolves uniquely.
pub(crate) fn populate_wave4_profile_mentions(
   img: &BinaryImage<'_>,
   anchors: &Wave4ProfileMentionsAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   out.view_server_profile_menu_rva = unique_owner_all(img, all_refs, &[
      &anchors.view_server_profile,
      &anchors.view_main_profile,
   ])
   .map(|(start, _)| img.va_to_rva(start));

   out.user_panel_account_trigger_rva = unique_owner_all(img, all_refs, &[
      &anchors.account_trigger,
      &anchors.account_target,
   ])
   .map(|(start, _)| img.va_to_rva(start));
}
