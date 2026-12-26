//! Settings schema and presence record for `UserVoiceShow`.

use phencord_sdk::Settings;

/// All 3 configurable visibility toggles for `UserVoiceShow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct UserVoiceShowSettings {
   #[setting(
      key = "showInUserProfileModal",
      label = "Show In User Profile Modal",
      description = "Show on a profile which voice channel that person is in",
      default = true,
      requires_restart = false
   )]
   pub show_in_user_profile_modal: bool,
   #[setting(
      key = "showInMemberList",
      label = "Show In Member List",
      description = "Show in the member list which voice channel people are in",
      default = true,
      requires_restart = false
   )]
   pub show_in_member_list:        bool,
   #[setting(
      key = "showInMessages",
      label = "Show In Messages",
      description = "Show after names in chat which voice channel people are in",
      default = true,
      requires_restart = false
   )]
   pub show_in_messages:           bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceChannelPresence {
   /// The account that was told.
   pub account:      Option<String>,
   pub guild_id:     Option<String>,
   pub channel_id:   String,
   pub channel_name: String,
   /// The place in the order in which people came.
   pub(crate) since: u64,
}
