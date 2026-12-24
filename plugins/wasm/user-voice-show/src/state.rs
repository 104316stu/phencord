//! Settings schema, surface helpers, presence record, and CSS builder for
//! `UserVoiceShow`.

use phencord_sdk::{
   Settings,
   UiSurfaceKind,
};

/// All 3 configurable visibility toggles for `UserVoiceShow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct UserVoiceShowSettings {
   #[setting(
      key = "showInUserProfileModal",
      label = "Show In User Profile Modal",
      description = "Show a user's Voice Channel indicator in their profile next to the name",
      default = true,
      requires_restart = false
   )]
   pub show_in_user_profile_modal: bool,
   #[setting(
      key = "showInMemberList",
      label = "Show In Member List",
      description = "Show a user's Voice Channel indicator in the member and DMs list",
      default = true,
      requires_restart = false
   )]
   pub show_in_member_list:        bool,
   #[setting(
      key = "showInMessages",
      label = "Show In Messages",
      description = "Show a user's Voice Channel indicator in messages. Applies to messages loaded from now on.",
      default = true,
      requires_restart = false
   )]
   pub show_in_messages:           bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceIndicatorSurface {
   UserProfileModal,
   MemberList,
   Messages,
}

impl UserVoiceShowSettings {
   pub const fn shows_on(self, surface: VoiceIndicatorSurface) -> bool {
      match surface {
         VoiceIndicatorSurface::UserProfileModal => self.show_in_user_profile_modal,
         VoiceIndicatorSurface::MemberList => self.show_in_member_list,
         VoiceIndicatorSurface::Messages => self.show_in_messages,
      }
   }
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

pub(crate) fn surface_specs(
   settings: UserVoiceShowSettings,
) -> [(UiSurfaceKind, bool, &'static str); 3] {
   [
      (
         UiSurfaceKind::UserProfile,
         settings.show_in_user_profile_modal,
         "uvs:profile:",
      ),
      (
         UiSurfaceKind::MemberList,
         settings.show_in_member_list,
         "uvs:member:",
      ),
      (
         UiSurfaceKind::MessageHeader,
         settings.show_in_messages,
         "uvs:message:",
      ),
   ]
}

pub(crate) fn build_css(settings: UserVoiceShowSettings) -> String {
   let vis = |on: bool| if on { "inline-flex" } else { "none !important" };
   format!(
      ":root {{\n\
           --phencord-uvs-profile: {p};\n\
           --phencord-uvs-member-list: {m};\n\
           --phencord-uvs-messages: {msg};\n\
         }}\n\
         .vc-uvs-profile-indicator {{ display: {p_disp}; }}\n\
         .vc-uvs-member-list-indicator {{ display: {m_disp}; }}\n\
         .vc-uvs-message-indicator {{ display: {msg_disp}; }}\n",
      p = u8::from(settings.show_in_user_profile_modal),
      m = u8::from(settings.show_in_member_list),
      msg = u8::from(settings.show_in_messages),
      p_disp = vis(settings.show_in_user_profile_modal),
      m_disp = vis(settings.show_in_member_list),
      msg_disp = vis(settings.show_in_messages),
   )
}
