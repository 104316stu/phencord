//! What to color by role.

#![forbid(unsafe_code)]

use phencord_sdk::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Settings)]
pub struct RoleColorEverywhereSettings {
   #[setting(
      key = "chatMentions",
      label = "Chat Mentions",
      description = "Give mentions in chat the role color of the person",
      default = true,
      requires_restart = false
   )]
   pub chat_mentions:       bool,
   #[setting(
      key = "memberList",
      label = "Member List",
      description = "Color role headings and names in the member list by role",
      default = true,
      requires_restart = false
   )]
   pub member_list:         bool,
   #[setting(
      key = "voiceUsers",
      label = "Voice Users",
      description = "Color the names of people in voice channels by role",
      default = true,
      requires_restart = false
   )]
   pub voice_users:         bool,
   #[setting(
      key = "reactorsList",
      label = "Reactors List",
      description = "Color the names in the list of people who reacted by role",
      default = true,
      requires_restart = false
   )]
   pub reactors_list:       bool,
   #[setting(
      key = "pollResults",
      label = "Poll Results",
      description = "Color the names in the list of people who voted in a poll by role",
      default = true,
      requires_restart = false
   )]
   pub poll_results:        bool,
   #[setting(
      key = "colorChatMessages",
      label = "Color Chat Messages",
      description = "Color the text of messages by the role of their author",
      default = false,
      requires_restart = false
   )]
   pub color_chat_messages: bool,
   #[setting(
      key = "messageSaturation",
      label = "Message Saturation",
      description = "How strong the color of messages is, from gray at 0 to the full role color at 100",
      default = 30.0,
      min = 0.0,
      max = 100.0,
      step = 1.0,
      unit = "%",
      requires_restart = false
   )]
   pub message_saturation:  f64,
}
