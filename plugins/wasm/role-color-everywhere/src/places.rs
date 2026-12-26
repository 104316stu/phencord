//! The places `RoleColorEverywhere` looks at.

#![forbid(unsafe_code)]

use phencord_sdk::{
   UiLeafTarget,
   UiTarget,
};

use crate::RoleColorEverywhereSettings;

/// The list of channels, its number is the open server.
pub(crate) const CHANNEL_LIST_ID: &str = "channel-list-box";
/// What stands in its place when no server is open.
pub(crate) const DM_LIST_ID: &str = "dm-list-box";

/// Where a text stands. Some texts come without the ids around them, so the
/// scope they were found by has to tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
   Chat,
   MemberList,
   /// The name of somebody in a voice channel.
   Voice,
   /// Any dialog, two of them list who reacted and who voted.
   Dialog,
   Typing,
}

/// Builds container-level UI layout targets for tracking the active guild
/// without firing per-row `on_ui` callbacks every frame.
pub fn role_color_targets(s: RoleColorEverywhereSettings) -> Vec<UiTarget> {
   if role_color_text_scopes(s).is_empty() {
      return Vec::new();
   }
   [CHANNEL_LIST_ID, DM_LIST_ID]
      .map(|id| UiTarget::Leaf(UiLeafTarget::Id(id.to_owned())))
      .to_vec()
}

/// Builds UI text scopes (`<= 12`, well under host `MAX_UI_TEXT_SCOPES = 16`).
pub fn role_color_text_scopes(s: RoleColorEverywhereSettings) -> Vec<(Place, UiTarget)> {
   let id = |id: &str| UiTarget::Leaf(UiLeafTarget::IdOrAutomation(id.to_owned()));
   let prefix = |id: &str| UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(id.to_owned()));
   let mut out = Vec::new();
   if s.chat_mentions || s.color_chat_messages {
      out.push((Place::Chat, id("msg")));
      out.push((Place::Chat, id("message-row")));
      out.push((Place::Chat, prefix("message-row-")));
      out.push((Place::Chat, prefix("reply-bar-")));
   }
   if s.member_list {
      out.push((Place::MemberList, id("member-list")));
   }
   if s.voice_users {
      out.push((Place::Voice, id("voice-user-name-leaf")));
   }
   if s.reactors_list || s.poll_results {
      out.push((Place::Dialog, id("modal")));
   }
   if s.chat_mentions || s.voice_users || s.member_list {
      out.push((Place::Typing, id("typing-row")));
   }
   out
}

/// What the ids around a name end with in the list of who reacted.
const REACTOR: &str = "{}/scroller/{}/{}/reveal/el/el";
/// And in the list of who voted.
const VOTER: &str = "{}/scroller/{}/el/el";

/// Whether a text of a dialog stands where a name may be colored.
pub(crate) fn is_name_in_dialog(s: RoleColorEverywhereSettings, id_path: &[String]) -> bool {
   let tail = id_path[id_path.len().saturating_sub(6)..].join("/");
   (s.reactors_list && tail.ends_with(REACTOR)) || (s.poll_results && tail.ends_with(VOTER))
}
