//! The window of `permissionsViewer`: who has which permissions.

use std::sync::{
   Arc,
   Mutex,
   PoisonError,
};

use serde::Deserialize;

use super::{
   Window,
   show,
};

const PLUGIN_ID: &str = "permissionsViewer";
const PANEL_ID: &str = "permissionsViewer:window";
const MAX_ENTRIES: usize = 512;
const MAX_NAME_BYTES: usize = 256;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
   Role,
   User,
   Owner,
}

/// Somebody or a role, with what is allowed and denied. What is neither is
/// not shown.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
   pub(super) kind:  Kind,
   pub(super) name:  String,
   pub(super) color: Option<u32>,
   avatar:           Option<String>,
   allow:            u64,
   deny:             u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Permissions {
   pub(super) title:   String,
   chosen:             u16,
   pub(super) entries: Vec<Entry>,
}

static SHOWN: Mutex<Option<Arc<Permissions>>> = Mutex::new(None);

impl Entry {
   /// The address of the picture.
   pub(super) fn picture(&self) -> Option<String> {
      let (id, hash) = self.avatar.as_deref()?.split_once('/')?;
      let is_hash = |c: char| c.is_ascii_alphanumeric() || c == '_';
      (id.parse::<u64>().is_ok()
         && !hash.is_empty()
         && hash.len() <= 64
         && hash.chars().all(is_hash))
      .then(|| format!("https://cdn.discordapp.com/avatars/{id}/{hash}.webp?size=32"))
   }

   /// The permissions to show, each with whether it is allowed.
   pub(super) fn rights(&self) -> impl Iterator<Item = (&'static Right, bool)> + '_ {
      RIGHTS.iter().filter_map(|right| {
         let bit = 1u64 << right.0;
         if self.allow & bit != 0 {
            Some((right, true))
         } else {
            (self.deny & bit != 0).then_some((right, false))
         }
      })
   }
}

fn parse(json: &str) -> Option<Permissions> {
   let permissions: Permissions = serde_json::from_str(json).ok()?;
   let names = permissions.entries.iter().map(|e| &e.name);
   let fits = names
      .chain([&permissions.title])
      .all(|name| name.len() <= MAX_NAME_BYTES);
   (fits && permissions.entries.len() <= MAX_ENTRIES).then_some(permissions)
}

/// Opens the window if the snapshot is one for it. `Some(false)` when it is not
/// valid.
pub(crate) fn publish(plugin_id: &str, panel_id: &str, json: &str) -> Option<bool> {
   if panel_id != PANEL_ID {
      return None;
   }
   let Some(permissions) = (plugin_id == PLUGIN_ID).then(|| parse(json)).flatten() else {
      return Some(false);
   };
   let chosen = permissions.chosen;
   *SHOWN.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(permissions));
   show(Window::Permissions { chosen });
   Some(true)
}

pub(super) fn shown() -> Option<Arc<Permissions>> {
   SHOWN.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The bit of a permission, and its title and description in Discord's server
/// settings.
pub(super) struct Right(u8, pub(super) &'static str, pub(super) &'static str);

/// In the order of their bits, as Vencord lists them.
const RIGHTS: &[Right] = &[
   Right(
      0,
      "Create Invite",
      "Allows members to invite new people to this server.",
   ),
   Right(
      1,
      "Kick, Approve, and Reject Members",
      "Kick will remove other members from this server. Kicked members will be able to rejoin if they have another invite. If the server enables Member Requirements, this permission enables the ability to approve or reject members who request to join.",
   ),
   Right(
      2,
      "Ban Members",
      "Allows members to permanently ban and delete the message history of other members from this server.",
   ),
   Right(
      3,
      "Administrator",
      "Members with this permission will have every permission and will also bypass all channel specific permissions or restrictions (for example, these members would get access to all private channels). This is a dangerous permission to grant.",
   ),
   Right(
      4,
      "Manage Channels",
      "Allows members to create, edit, or delete channels.",
   ),
   Right(
      5,
      "Manage Server",
      "Allow members to change this server's name, switch regions, view all invites, add apps to this server and create and update AutoMod rules.",
   ),
   Right(
      6,
      "Add Reactions",
      "Allows members to add new emoji reactions to a message. If this permission is disabled, members can still react using any existing reactions on a message.",
   ),
   Right(
      7,
      "View Audit Log",
      "Allows members to view a record of who made which changes in this server.",
   ),
   Right(
      8,
      "Priority Speaker",
      "Allows members to be more easily heard in voice channels. When activated, the volume of others without this permission will be automatically lowered.",
   ),
   Right(
      9,
      "Video",
      "Allows members to share their video, screen share, or stream a game in this server.",
   ),
   Right(
      10,
      "View Channels",
      "Allows members to view channels by default (excluding private channels).",
   ),
   Right(
      11,
      "Send Messages and Create Posts",
      "Allow members to send messages in text channels and create posts in forum channels.",
   ),
   Right(
      12,
      "Send Text-to-Speech Messages",
      "Allows members to send text-to-speech messages by starting a message with /tts. These messages can be heard by anyone focused on the channel.",
   ),
   Right(
      13,
      "Manage Messages",
      "Allows members to delete or remove embeds from messages by other members.",
   ),
   Right(
      14,
      "Embed Links",
      "Allows links that members share to show embedded content in text channels.",
   ),
   Right(
      15,
      "Attach Files",
      "Allows members to upload files or media in text channels.",
   ),
   Right(
      16,
      "Read Message History",
      "Allows members to read previous messages sent in channels. If this permission is disabled, members only see messages sent when they are online. This does not fully apply to threads and forum posts.",
   ),
   Right(
      17,
      "Mention @everyone, @here, and All Roles",
      "Allows members to use @everyone (everyone in the server) or @here (only online members in that channel). They can also @mention all roles, even if the role's \"Allow anyone to mention this role\" permission is disabled.",
   ),
   Right(
      18,
      "Use External Emoji",
      "Allows members to use emoji from other servers, if they're a Discord Nitro member.",
   ),
   Right(
      19,
      "View Server Insights",
      "Allows members to view Server Insights, which shows data on community growth, engagement, and more. This will allow them to see certain data about channel activity, even for channels they cannot access.",
   ),
   Right(
      20,
      "Connect",
      "Allows members to join voice channels and hear others.",
   ),
   Right(
      21,
      "Speak",
      "Allows members to talk in voice channels. If this permission is disabled, members are default muted until somebody with the \"Mute Members\" permission un-mutes them.",
   ),
   Right(
      22,
      "Mute Members",
      "Allows members to mute other members in voice channels for everyone.",
   ),
   Right(
      23,
      "Deafen Members",
      "Allows members to deafen other members in voice channels, which means they won't be able to speak or hear others.",
   ),
   Right(
      24,
      "Move Members",
      "Allows members to disconnect or move other members between voice channels that the member with this permission has access to.",
   ),
   Right(
      25,
      "Use Voice Activity",
      "Allows members to speak in voice channels by simply talking. If this permission is disabled, members are required to use Push-to-talk. Good for controlling background noise or noisy members.",
   ),
   Right(
      26,
      "Change Nickname",
      "Allows members to change their own nickname, a custom name for just this server.",
   ),
   Right(
      27,
      "Manage Nicknames",
      "Allows members to change the nicknames of other members.",
   ),
   Right(
      28,
      "Manage Roles",
      "Allows members to create new roles and edit or delete roles lower than their highest role. Also allows members to change permissions of individual channels that they have access to.",
   ),
   Right(
      29,
      "Manage Webhooks",
      "Allows members to create, edit, or delete webhooks, which can post messages from other apps or sites into this server.",
   ),
   Right(
      30,
      "Manage Expressions",
      "Allows members to edit or remove custom emoji, stickers, and sounds in this server.",
   ),
   Right(
      31,
      "Use Application Commands",
      "Allows members to use commands from applications, including slash commands and context menu commands.",
   ),
   Right(
      32,
      "Request to Speak",
      "Allow requests to speak in Stage channels. Stage moderators manually approve or deny each request.",
   ),
   Right(
      33,
      "Manage Events",
      "Allows members to edit and cancel events.",
   ),
   Right(
      34,
      "Manage Threads and Posts",
      "Allows members to rename, delete, close, and turn on slow mode for threads and posts. They can also view private threads.",
   ),
   Right(
      35,
      "Create Public Threads",
      "Allow members to create threads that everyone in a channel can view.",
   ),
   Right(
      36,
      "Create Private Threads",
      "Allow members to create invite-only threads.",
   ),
   Right(
      37,
      "Use External Stickers",
      "Allows members to use stickers from other servers, if they're a Discord Nitro member.",
   ),
   Right(
      38,
      "Send Messages in Threads and Posts",
      "Allow members to send messages in threads and in posts on forum channels.",
   ),
   Right(39, "Use Activities", "Allows members to use Activities."),
   Right(
      40,
      "Timeout Members",
      "When you put a user in timeout they will not be able to send messages in chat, reply within threads, react to messages, or speak in voice or Stage channels.",
   ),
   Right(
      41,
      "View Server Subscription Insights",
      "Allows members to view Server Subscription Insights, which shows data on revenue, subscribers, and free trials.",
   ),
   Right(
      42,
      "Use Soundboard",
      "Allows members to send sounds from server soundboard.",
   ),
   Right(
      43,
      "Create Expressions",
      "Allows members to add custom emoji, stickers, and sounds in this server.",
   ),
   Right(44, "Create Events", "Allows members to create events."),
   Right(
      45,
      "Use External Sounds",
      "Allows members to use sounds from other servers, if they're a Discord Nitro member.",
   ),
   Right(
      46,
      "Send Voice Messages",
      "Allows members to send voice messages.",
   ),
   Right(
      48,
      "Set Voice Channel Status",
      "Allows members to create and edit voice channel status.",
   ),
   Right(49, "Create Polls", "Allows members to create polls."),
   Right(
      50,
      "Use External Apps",
      "Allows apps that members have added to their account to post messages. When disabled, the messages will be private.",
   ),
   Right(
      51,
      "Pin Messages",
      "Allows members to pin or unpin any message.",
   ),
   Right(
      52,
      "Bypass Slowmode",
      "Allows members to send messages without being affected by slowmode.",
   ),
];

#[cfg(test)]
mod tests {
   use super::*;

   const JSON: &str = r#"{"title":"staff Permissions","chosen":1,"entries":[
      {"kind":"role","name":"Mod","color":255,"allow":1024,"deny":18446744073709550591},
      {"kind":"user","name":"n","avatar":"20/a_bc","allow":1024,"deny":2048},
      {"kind":"owner","name":"@owner","allow":18446744073709551615,"deny":0}]}"#;

   #[test]
   fn shows_what_is_allowed_or_denied() {
      let shown = parse(JSON).expect("valid");
      let count = |entry: usize, allowed: bool| {
         let rights = shown.entries[entry].rights();
         rights.filter(|(_, is)| *is == allowed).count()
      };
      assert_eq!((count(0, true), count(0, false)), (1, RIGHTS.len() - 1));
      assert_eq!((count(1, true), count(1, false)), (1, 1));
      assert_eq!((count(2, true), count(2, false)), (RIGHTS.len(), 0));
      let first = shown.entries[1].rights().next().map(|(right, _)| right.1);
      assert_eq!(first, Some("View Channels"));
      assert!(RIGHTS.windows(2).all(|two| two[0].0 < two[1].0));
   }

   #[test]
   fn takes_only_its_own_snapshots_and_pictures_of_discord() {
      assert_eq!(publish(PLUGIN_ID, "other", JSON), None);
      assert_eq!(publish("other", PANEL_ID, JSON), Some(false));
      assert_eq!(publish(PLUGIN_ID, PANEL_ID, "{}"), Some(false));
      let mut entry = parse(JSON).unwrap().entries.remove(1);
      assert_eq!(
         entry.picture().as_deref(),
         Some("https://cdn.discordapp.com/avatars/20/a_bc.webp?size=32")
      );
      for bad in ["20", "x/abc", "20/", "20/../a", "20/a?b"] {
         entry.avatar = Some(bad.to_owned());
         assert_eq!(entry.picture(), None, "{bad}");
      }
   }
}
