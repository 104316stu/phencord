//! Verified Discord Phoenix `2.0.101686` GPUI decoration anchor constants and
//! pure snowflake / dual-suffix parsers.

#![forbid(unsafe_code)]

use crate::plugins::api::UiTarget;

// Legacy `2.0.101081` `ElementId::NamedInteger` names retained for fallback.
pub(crate) const LEGACY_MSG: &str = "msg";
pub(crate) const LEGACY_MEMBER: &str = "member";

// Verified `2.0.101686` chat / message anchors.
pub(crate) const MESSAGE_ROW: &str = "message-row";
pub(crate) const MESSAGE_ROW_PREFIX: &str = "message-row-";
pub(crate) const MESSAGE_HEADER: &str = "message-header";
pub(crate) const MESSAGE_HEADER_PREFIX: &str = "message-header-";
pub(crate) const MESSAGE_AUTHOR: &str = "author";
pub(crate) const MESSAGE_AUTHOR_PREFIX: &str = "message-author-";
pub(crate) const MESSAGE_CONTENT_PREFIX: &str = "message-content-";
pub(crate) const MESSAGE_NAME_PREFIX: &str = "chat-messages-";
pub(crate) const MESSAGE_TIME_PREFIX: &str = "message-time-";
pub(crate) const USERNAME_BADGES: &str = "username-badges";
pub(crate) const USERNAME_BADGES_PREFIX: &str = "username-badges-";
pub(crate) const MESSAGE_ACCESSORIES: &str = "message-accessories";
pub(crate) const MESSAGE_ACCESSORIES_AFTER: &str = "message-accessories-after";
pub(crate) const REPLY_BAR: &str = "reply-bar";
pub(crate) const REPLY_BAR_PREFIX: &str = "reply-bar-";
pub(crate) const REPLY_AVATAR_PREFIX: &str = "reply-avatar-";
pub(crate) const REPLY_NAME_PREFIX: &str = "reply-name-";
/// Discord's own "(edited)" of the message whose id follows.
pub(crate) const EDITED_PREFIX: &str = "edited-";
pub(crate) const REPLY_EDITED_PREFIX: &str = "reply-edited-";
pub(crate) const CHAT_ROW_PREFIX: &str = "chat-row-";

/// Whether `name` is the id of a mention, a link or another part of a text in
/// the chat that stands in the line, `chat-row-<message>.2.0.0.0.r1`.
pub(crate) fn is_word(name: &str) -> bool {
   let place = name.strip_prefix(CHAT_ROW_PREFIX);
   let run = place.and_then(|place| place.rsplit_once(".r"));
   run.is_some_and(|(_, run)| !run.is_empty() && run.bytes().all(|b| b.is_ascii_digit()))
}

// Verified `2.0.101686` member list anchors.
pub(crate) const MEMBER_ROW_HOST_PREFIX: &str = "member-row-host-";
pub(crate) const MEMBER_ROW: &str = "member-row";
pub(crate) const MEMBER_ROW_PREFIX: &str = "member-row-";
pub(crate) const MEMBER_STYLED_NAME_PREFIX: &str = "member-styled-name-";
pub(crate) const MEMBER_AVATAR_PREFIX: &str = "member-avatar-";

// Verified `2.0.101686` user panel, RTC, profile, and guild-rail anchors.
pub(crate) const USER_PANELS_CARD: &str = "user-panels-card";
pub(crate) const USER_PANELS_HOST: &str = "user-panels-host";
pub(crate) const USER_PANELS: &str = "user-panels";
pub(crate) const ACCOUNT_ROW: &str = "account-row";
pub(crate) const ACCOUNT_TRIGGER: &str = "account-trigger";
pub(crate) const USER_PANEL_ACCOUNT: &str = "user-panel-account";
pub(crate) const USER_PANEL_AVATAR: &str = "user-panel-avatar";
pub(crate) const USER_PANEL_MUTE: &str = "user-panel-mute";
pub(crate) const USER_PANEL_DEAFEN: &str = "user-panel-deafen";
pub(crate) const RTC_PANEL: &str = "rtc-panel";
/// The name of the channel in the voice panel, seen in `2.0.102170`. Lines
/// added to it go below the name.
pub(crate) const RTC_CHANNEL: &str = "rtc-channel";
/// The list of channels of a server, with the id of the server as its number,
/// and what is there instead for direct messages.
pub(crate) const CHANNEL_LIST: &str = "channel-list-box";
pub(crate) const DM_LIST: &str = "dm-list-box";
/// The column of the member list. Not yet seen on screen.
pub(crate) const MEMBER_LIST: &str = "member-list-aside";
/// All of the window below its title bar. Not yet seen on screen.
pub(crate) const APP_BODY: &str = "app-body";
/// What a profile has below the picture and the name, without the id of the
/// person. Not yet seen on screen.
pub(crate) const PROFILE_BODY: &str = "profile-body";
/// The card shown for a person in a voice channel, and the picture in it. Not
/// yet seen on screen.
pub(crate) const VOICE_CARD: &str = "voice-user-popout-card";
pub(crate) const VOICE_CARD_AVATAR: &str = "voice-user-header-avatar";
pub(crate) const RTC_STATUS_BLOCK: &str = "rtc-status-block";
pub(crate) const RTC_CHANNEL_LINE: &str = "rtc-channel-line";
pub(crate) const RTC_STATUS_BOX: &str = "rtc-status-box";
pub(crate) const PB_ROLES_LIST: &str = "pb-roles-list";
pub(crate) const RAIL_GUILD: &str = "rail-guild";
pub(crate) const RAIL_GUILD_PREFIX: &str = "rail-guild-";
pub(crate) const RAIL_DM_PREFIX: &str = "rail-dm-";

/// Prefix priority list used by `ancestor_message_id()`.
pub(crate) const MESSAGE_ID_PREFIXES: &[&str] = &[
   MESSAGE_ROW_PREFIX,
   MESSAGE_HEADER_PREFIX,
   MESSAGE_AUTHOR_PREFIX,
   MESSAGE_CONTENT_PREFIX,
   CHAT_ROW_PREFIX,
];

/// Prefix priority list used by `ancestor_member_id()`.
pub(crate) const MEMBER_ID_PREFIXES: &[&str] = &[
   MEMBER_ROW_PREFIX,
   MEMBER_STYLED_NAME_PREFIX,
   MEMBER_AVATAR_PREFIX,
];

/// Recommended dual-slot `UiTarget` selectors for `2.0.101686` surfaces.
pub(crate) const TARGET_MESSAGE_ROW: UiTarget = UiTarget::IdOrAutomationPrefix(MESSAGE_ROW_PREFIX);
pub(crate) const TARGET_MESSAGE_ROW_STATIC: UiTarget = UiTarget::IdOrAutomation(MESSAGE_ROW);
pub(crate) const TARGET_MESSAGE_HEADER: UiTarget =
   UiTarget::IdOrAutomationPrefix(MESSAGE_HEADER_PREFIX);
pub(crate) const TARGET_USERNAME_BADGES: UiTarget =
   UiTarget::IdOrAutomationPrefix(USERNAME_BADGES_PREFIX);
pub(crate) const TARGET_MESSAGE_ACCESSORIES_AFTER: UiTarget =
   UiTarget::IdOrAutomation(MESSAGE_ACCESSORIES_AFTER);
pub(crate) const TARGET_REPLY_BAR: UiTarget = UiTarget::IdOrAutomationPrefix(REPLY_BAR_PREFIX);
pub(crate) const TARGET_MEMBER_ROW_HOST: UiTarget =
   UiTarget::IdOrAutomationPrefix(MEMBER_ROW_HOST_PREFIX);
pub(crate) const TARGET_MEMBER_ROW: UiTarget = UiTarget::IdOrAutomationPrefix(MEMBER_ROW_PREFIX);
pub(crate) const TARGET_USER_PANELS_CARD: UiTarget = UiTarget::IdOrAutomation(USER_PANELS_CARD);
pub(crate) const TARGET_ACCOUNT_ROW: UiTarget = UiTarget::IdOrAutomation(ACCOUNT_ROW);
pub(crate) const TARGET_RTC_STATUS_BLOCK: UiTarget = UiTarget::IdOrAutomation(RTC_STATUS_BLOCK);
pub(crate) const TARGET_RTC_PANEL: UiTarget = UiTarget::IdOrAutomation(RTC_PANEL);
pub(crate) const TARGET_RAIL_GUILD: UiTarget = UiTarget::IdOrAutomation(RAIL_GUILD);
pub(crate) const TARGET_RAIL_DM: UiTarget = UiTarget::IdOrAutomationPrefix(RAIL_DM_PREFIX);

/// Parses the first `-`- or `.`-delimited non-zero `u64` right after `prefix`
/// (e.g. `message-row-1300000000000000001`, `member-row-42-0`, or
/// `chat-row-140000000000000011.3.0.0.0.0.ktext-0.1`).
pub(crate) fn parse_prefixed_snowflake(s: &str, prefix: &str) -> Option<u64> {
   let rest = s.strip_prefix(prefix)?;
   let head = rest.split(['-', '.']).next()?;
   if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   head.parse::<u64>().ok().filter(|&n| n != 0)
}

/// Parses a `<a>-<b>` numeric suffix right after `prefix` (e.g.
/// `member-row-host-123-4`, `member-row-42-0`, `rail-dm-11-22`).
pub(crate) fn parse_dual_u64_suffix(s: &str, prefix: &str) -> Option<(u64, u64)> {
   let rest = s.strip_prefix(prefix)?;
   let (a, b) = rest.split_once('-')?;
   if a.is_empty()
      || b.is_empty()
      || !a.bytes().all(|c| c.is_ascii_digit())
      || !b.bytes().all(|c| c.is_ascii_digit())
   {
      return None;
   }
   let first = a.parse::<u64>().ok().filter(|&n| n != 0)?;
   let second = b.parse::<u64>().ok()?;
   Some((first, second))
}

fn is_member_row_str(s: &str) -> bool {
   s == LEGACY_MEMBER
      || s == MEMBER_ROW
      || (s.starts_with(MEMBER_ROW_PREFIX) && !s.starts_with(MEMBER_ROW_HOST_PREFIX))
}

/// Returns `true` when either `id_name` or `automation` identifies a member
/// list row (`"member"`, `"member-row"`, or `"member-row-<id>*"`, excluding
/// `"member-row-host-*"`).
pub(super) fn is_member_row_anchor(id_name: Option<&str>, automation: Option<&str>) -> bool {
   id_name.is_some_and(is_member_row_str) || automation.is_some_and(is_member_row_str)
}
