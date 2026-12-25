//! Panel items that Phencord draws in Discord's main window itself: the time
//! of `callTimer` in the voice panel, the popups of `relationshipNotifier`, the
//! former texts of `messageLogger`, the numbers of `memberCount`, the
//! player of `spotifyControls`, and the groups of `mutualGroupDMs`.
//! They need no change of the frozen WIT.

#![forbid(unsafe_code)]

use phencord_sdk::types::{
   HostError,
   UiPanelItem,
};
use serde::Deserialize;

use super::{
   server_hints_bridge,
   v2_timers,
};
use crate::{
   gpui::{
      member_count::{
         self,
         Counts,
      },
      mutual_groups::{
         self,
         Group,
         MAX_GROUPS,
         Shared,
      },
      notices,
      old_edits,
      open_stream_preview,
      popups::{
         self,
         Person,
         Picture,
         Popup,
      },
      spotify_player,
      voice_hover,
      voice_timer::{
         self,
         Change,
      },
   },
   rest_intercept::leaving,
   wasm_v2_io::deferred::{
      IO_DIRTY_BUS_RESYNC,
      IO_DIRTY_UI_REFRESH,
      IO_DIRTY_UI_SYNC,
      mark_io_dirty,
   },
};

const CALL_TIMER_PLUGIN_ID: &str = "callTimer";
const CALL_TIMER_PANEL_ID: &str = "call-timer:active";
const CALL_PEOPLE_PANEL_ID: &str = "call-timer:people";
const NOTIFIER_PLUGIN_ID: &str = "relationshipNotifier";
const POPUP_PANEL_ID: &str = "relationshipNotifier:popup";
const LOGGER_PLUGIN_ID: &str = "messageLogger";
const OLD_EDITS_PANEL_ID: &str = "messageLogger:edits";
const MEMBERS_PLUGIN_ID: &str = "memberCount";
const MEMBERS_PANEL_ID: &str = "memberCount:numbers";
const SPOTIFY_PLUGIN_ID: &str = "spotifyControls";
const SPOTIFY_PANEL_ID: &str = "spotifyControls:player";
const GROUPS_PLUGIN_ID: &str = "mutualGroupDMs";
const GROUPS_PANEL_ID: &str = "mutualGroupDMs:profile";
const PREVIEW_PLUGIN_ID: &str = "biggerStreamPreview";
const PREVIEW_PANEL_ID: &str = "biggerStreamPreview:open";
const MAX_OLD_EDITS: usize = 20;
/// 2015-01-01, from which the ids of messages count.
const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;
const MAX_HASH_BYTES: usize = 64;

/// What `callTimer` puts into the title of its panel item about others.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CallPeople {
   human:  bool,
   reset:  bool,
   /// Who joined when, in milliseconds since 1970; `null` for who left.
   people: Vec<(String, Option<u64>)>,
}

/// What `memberCount` puts into the title of its panel item.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Members {
   /// Shows the row above the member list, and the voice channels in it.
   list:   bool,
   voice:  bool,
   /// Forgets all servers told before.
   #[serde(default)]
   reset:  bool,
   /// The server, who is online, all, who is in voice channels.
   #[serde(default)]
   guilds: Vec<(String, Option<u64>, u64, u64)>,
}

/// What `spotifyControls` puts into the title of its panel item.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SpotifyPlayer {
   hover_controls:                 bool,
   use_spotify_uris:               bool,
   previous_button_restarts_track: bool,
}

/// What `mutualGroupDMs` puts into the title of its panel item, without a
/// person when it was just switched on.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MutualGroups {
   person: Option<String>,
   #[serde(default)]
   count:  usize,
   /// How many groups came before these.
   #[serde(default)]
   from:   usize,
   #[serde(default)]
   groups: Vec<MutualGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MutualGroup {
   id:      String,
   name:    String,
   /// The hash of the picture.
   icon:    Option<String>,
   members: u64,
}

/// What `messageLogger` puts into the title of its panel item.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OldEdits {
   id:     String,
   /// Whether they are shown above the text.
   inline: bool,
   /// The oldest text first.
   old:    Vec<String>,
   /// Since when each of them was there, and then the text of now, in Unix
   /// seconds. 0 is not known, null is when the message was sent.
   since:  Vec<Option<i64>>,
}

impl OldEdits {
   fn into_versions(mut self, now: String) -> Result<(u64, old_edits::Versions), HostError> {
      let id: u64 = self.id.parse().map_err(|_| HostError::InvalidArgument)?;
      if self.since.len() != self.old.len() + 1 {
         return Err(HostError::InvalidArgument);
      }
      let extra = self.old.len().saturating_sub(MAX_OLD_EDITS);
      self.old.drain(..extra);
      let sent = ((id >> 22) as i64 + DISCORD_EPOCH_MS) / 1_000;
      let since = self.since[extra..]
         .iter()
         .map(|since| Some(since.unwrap_or(sent)).filter(|&unix| unix > 0))
         .collect();
      Ok((id, old_edits::Versions {
         old: self.old,
         since,
         now,
         inline: self.inline,
      }))
   }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum About {
   User,
   Guild,
   Group,
}

/// What `relationshipNotifier` puts into the title of its panel item.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PopupPayload {
   title:  String,
   body:   String,
   about:  About,
   id:     String,
   /// Stands for the picture when there is none.
   name:   Option<String>,
   /// The hash of the avatar or icon.
   icon:   Option<String>,
   /// The channel for direct messages with that person.
   dm:     Option<String>,
   /// Also tells it at the top of the window until that is closed.
   #[serde(default)]
   notice: bool,
}

impl PopupPayload {
   fn into_popup(self) -> Result<Popup, HostError> {
      let id = self
         .id
         .parse::<u64>()
         .ok()
         .filter(|&id| id != 0)
         .ok_or(HostError::InvalidArgument)?;
      let picture = picture(self.about, id, self.icon, self.name.as_deref());
      let picture = (picture.url.is_some() || !picture.initials.is_empty()).then_some(picture);
      Ok(Popup {
         title: self.title,
         body: self.body,
         picture,
         person: matches!(self.about, About::User).then(|| {
            Person {
               id,
               dm: self.dm.and_then(|dm| dm.parse().ok()).filter(|&dm| dm != 0),
            }
         }),
      })
   }
}

fn picture(about: About, id: u64, hash: Option<String>, name: Option<&str>) -> Picture {
   let hash = hash.filter(|hash| {
      (1..=MAX_HASH_BYTES).contains(&hash.len())
         && hash.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
   });
   let folder = match about {
      About::User => "avatars",
      About::Guild => "icons",
      About::Group => "channel-icons",
   };
   Picture {
      url:      hash
         .map(|hash| format!("https://cdn.discordapp.com/{folder}/{id}/{hash}.png?size=128")),
      initials: name.map(initials).unwrap_or_default(),
      is_round: !matches!(about, About::Guild),
   }
}

/// The first letters of the first words, as on servers without an icon.
fn initials(name: &str) -> String {
   name
      .split_whitespace()
      .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
      .take(3)
      .collect()
}

/// Takes the item if Phencord draws it.
pub(super) fn handle_upsert_panel_item(
   plugin_id: &str,
   item: &UiPanelItem,
) -> Option<Result<(), HostError>> {
   match (plugin_id, item.id.as_str()) {
      (CALL_TIMER_PLUGIN_ID, CALL_TIMER_PANEL_ID) => {
         show_time(Some(&item.title));
         Some(Ok(()))
      },
      (CALL_TIMER_PLUGIN_ID, CALL_PEOPLE_PANEL_ID) => Some(show_call_people(&item.title)),
      (NOTIFIER_PLUGIN_ID, POPUP_PANEL_ID) => Some(show_popup(&item.title)),
      (LOGGER_PLUGIN_ID, OLD_EDITS_PANEL_ID) => {
         Some(show_old_edits(&item.title, item.subtitle.as_deref()))
      },
      (MEMBERS_PLUGIN_ID, MEMBERS_PANEL_ID) => Some(show_members(&item.title)),
      (SPOTIFY_PLUGIN_ID, SPOTIFY_PANEL_ID) => Some(show_player(&item.title)),
      (GROUPS_PLUGIN_ID, GROUPS_PANEL_ID) => Some(show_groups(&item.title)),
      (PREVIEW_PLUGIN_ID, PREVIEW_PANEL_ID) => {
         Some(open_stream_preview(&item.title).ok_or(HostError::Unavailable))
      },
      (_, id) if is_drawn(id) => Some(Err(HostError::PermissionDenied)),
      _ => server_hints_bridge::handle_upsert(plugin_id, item),
   }
}

pub(super) fn handle_remove_panel_item(plugin_id: &str, id: &str) -> bool {
   match (plugin_id, id) {
      (CALL_TIMER_PLUGIN_ID, CALL_TIMER_PANEL_ID) => show_time(None),
      (CALL_TIMER_PLUGIN_ID, CALL_PEOPLE_PANEL_ID) => hide_call_people(),
      // Its first call: from now on it matters who removes whom.
      (NOTIFIER_PLUGIN_ID, POPUP_PANEL_ID) => {
         leaving::watch(true);
         mark_io_dirty(IO_DIRTY_BUS_RESYNC);
      },
      (LOGGER_PLUGIN_ID, OLD_EDITS_PANEL_ID) => forget_old_edits(),
      (MEMBERS_PLUGIN_ID, MEMBERS_PANEL_ID) => hide_members(),
      (SPOTIFY_PLUGIN_ID, SPOTIFY_PANEL_ID) => hide_player(),
      (GROUPS_PLUGIN_ID, GROUPS_PANEL_ID) => hide_groups(),
      _ => {},
   }
   is_drawn(id) || server_hints_bridge::handle_remove(plugin_id, id)
}

/// Whether Phencord draws the panel item with this id itself.
fn is_drawn(id: &str) -> bool {
   matches!(
      id,
      CALL_TIMER_PANEL_ID
         | CALL_PEOPLE_PANEL_ID
         | POPUP_PANEL_ID
         | OLD_EDITS_PANEL_ID
         | MEMBERS_PANEL_ID
         | SPOTIFY_PANEL_ID
         | GROUPS_PANEL_ID
         | PREVIEW_PANEL_ID
   )
}

pub(super) fn revoke_plugin(plugin_id: &str) {
   match plugin_id {
      CALL_TIMER_PLUGIN_ID => {
         show_time(None);
         hide_call_people();
      },
      NOTIFIER_PLUGIN_ID => leaving::watch(false),
      LOGGER_PLUGIN_ID => forget_old_edits(),
      MEMBERS_PLUGIN_ID => hide_members(),
      SPOTIFY_PLUGIN_ID => hide_player(),
      GROUPS_PLUGIN_ID => hide_groups(),
      _ => server_hints_bridge::revoke_plugin(plugin_id),
   }
}

fn show_call_people(payload: &str) -> Result<(), HostError> {
   let told: CallPeople = serde_json::from_str(payload).map_err(|_| HostError::InvalidArgument)?;
   let people = told
      .people
      .into_iter()
      .map(|(id, at)| {
         Ok((
            id.parse::<u64>().map_err(|_| HostError::InvalidArgument)?,
            at,
         ))
      })
      .collect::<Result<Vec<_>, HostError>>()?;
   if voice_hover::set(told.human, told.reset, people) {
      mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
   }
   Ok(())
}

fn hide_call_people() {
   if voice_hover::turn_off() {
      mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
   }
}

fn show_members(payload: &str) -> Result<(), HostError> {
   let members: Members = serde_json::from_str(payload).map_err(|_| HostError::InvalidArgument)?;
   if members.reset {
      member_count::clear();
   }
   let guilds = members
      .guilds
      .into_iter()
      .map(|(id, online, total, voice)| {
         let id = id.parse::<u64>().map_err(|_| HostError::InvalidArgument)?;
         Ok((id, Counts {
            online,
            total,
            voice,
         }))
      });
   member_count::set(guilds.collect::<Result<Vec<_>, HostError>>()?);
   if member_count::show(members.list, members.voice) {
      mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
   }
   Ok(())
}

fn hide_members() {
   member_count::clear();
   if member_count::show(false, true) {
      mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
   }
}

fn show_groups(payload: &str) -> Result<(), HostError> {
   let told: MutualGroups =
      serde_json::from_str(payload).map_err(|_| HostError::InvalidArgument)?;
   let parse = |raw: &str| {
      raw.parse::<u64>()
         .ok()
         .filter(|&id| id != 0)
         .ok_or(HostError::InvalidArgument)
   };
   let groups = told
      .groups
      .into_iter()
      .take(MAX_GROUPS)
      .map(|group| {
         let id = parse(&group.id)?;
         Ok(Group {
            id,
            members: group.members,
            picture: picture(About::Group, id, group.icon, Some(&group.name)),
            name: group.name,
         })
      })
      .collect::<Result<Vec<_>, HostError>>()?;
   let person = told.person.as_deref().map(parse).transpose()?;
   if mutual_groups::turn_on() {
      mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
   }
   if let Some(person) = person {
      if told.from == 0 {
         mutual_groups::tell(Shared {
            person,
            count: told.count.max(groups.len()),
            groups,
         });
      } else {
         mutual_groups::tell_more(person, told.from, &groups);
      }
   }
   Ok(())
}

fn hide_groups() {
   if mutual_groups::turn_off() {
      mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
   }
}

fn show_player(payload: &str) -> Result<(), HostError> {
   let player: SpotifyPlayer =
      serde_json::from_str(payload).map_err(|_| HostError::InvalidArgument)?;
   let settings = spotify_player::Settings {
      hover_controls:    player.hover_controls,
      use_uris:          player.use_spotify_uris,
      previous_restarts: player.previous_button_restarts_track,
   };
   if spotify_player::turn_on(settings) {
      mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
   }
   Ok(())
}

fn hide_player() {
   if spotify_player::turn_off() {
      mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
   }
}

fn show_old_edits(payload: &str, now: Option<&str>) -> Result<(), HostError> {
   let told: OldEdits = serde_json::from_str(payload).map_err(|_| HostError::InvalidArgument)?;
   let (id, versions) = told.into_versions(now.unwrap_or_default().to_owned())?;
   let is_first = !old_edits::is_any();
   if old_edits::set(id, versions) {
      let hooks = if is_first { IO_DIRTY_BUS_RESYNC } else { 0 };
      mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH | hooks);
   }
   Ok(())
}

fn forget_old_edits() {
   if old_edits::clear() {
      mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
   }
}

fn show_popup(payload: &str) -> Result<(), HostError> {
   let payload: PopupPayload =
      serde_json::from_str(payload).map_err(|_| HostError::InvalidArgument)?;
   let is_own_doing = payload.id.parse().is_ok_and(leaving::was_left);
   let has_notice = payload.notice;
   let popup = payload.into_popup()?;
   if !is_own_doing {
      if has_notice {
         notices::show(popup.body.clone());
         mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
      }
      popups::show(popup);
   }
   Ok(())
}

fn show_time(text: Option<&str>) {
   match voice_timer::set(text) {
      Change::None => {},
      Change::Text => voice_timer::PLACE.refresh(),
      Change::Presence => {
         // The plugin counts in ticks, which nothing else needs.
         v2_timers::set_ticking(text.is_some());
         mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
      },
   }
}

#[cfg(test)]
mod tests {
   use serde_json::json;

   use super::*;

   fn popup(payload: serde_json::Value) -> Result<Popup, HostError> {
      serde_json::from_value::<PopupPayload>(payload)
         .map_err(|_| HostError::InvalidArgument)?
         .into_popup()
   }

   #[test]
   fn popups_show_who_they_are_about() {
      let person = popup(json!({
         "title": "Friend Removed", "body": "text", "about": "user",
         "id": "11", "name": "some one", "icon": "a_0f", "dm": "70",
      }))
      .unwrap();
      assert_eq!(
         person.person,
         Some(Person {
            id: 11,
            dm: Some(70),
         })
      );
      let picture = person.picture.unwrap();
      assert!(picture.is_round);
      assert_eq!(
         picture.url.unwrap(),
         "https://cdn.discordapp.com/avatars/11/a_0f.png?size=128"
      );

      let server = popup(json!({
         "title": "t", "body": "b", "about": "guild", "id": "12",
         "name": "The (Big) server here", "icon": null,
      }))
      .unwrap();
      assert_eq!(server.person, None, "a click only takes it away");
      let picture = server.picture.unwrap();
      assert_eq!((picture.url, picture.initials.as_str()), (None, "TBs"));
      assert!(!picture.is_round);
   }

   #[test]
   fn popups_never_load_from_elsewhere() {
      let with = |id: &str, icon: &str| {
         popup(json!({
            "title": "t", "body": "b", "about": "guild", "id": id, "name": null, "icon": icon,
         }))
      };
      for icon in ["", "../x", "a.png", "a?b", &"a".repeat(65)] {
         assert_eq!(with("12", icon).unwrap().picture, None, "{icon}");
      }
      for id in ["0", "", "x", "1/2"] {
         assert_eq!(with(id, "ab"), Err(HostError::InvalidArgument), "{id}");
      }
   }

   #[test]
   fn old_edits_come_with_their_times() {
      let read = |json: serde_json::Value| {
         serde_json::from_value::<OldEdits>(json)
            .map_err(|_| HostError::InvalidArgument)?
            .into_versions("now".to_owned())
      };
      // Sent five seconds after Discord's ids began.
      let id = (5_000_u64 << 22).to_string();
      let told = json!({
         "id": id, "inline": true, "old": ["a", "b"], "since": [null, 0, 1_798_106_400],
      });
      let (id, versions) = read(told).unwrap();
      assert_eq!(id, 5_000 << 22);
      assert_eq!(versions.old, ["a", "b"]);
      assert_eq!(versions.since, [
         Some(1_420_070_405),
         None,
         Some(1_798_106_400)
      ]);
      assert!(versions.inline && versions.now == "now");

      let count = MAX_OLD_EDITS + 5;
      let many = json!({
         "id": "1", "inline": false,
         "old": vec!["x"; count], "since": (1..=count + 1).collect::<Vec<_>>(),
      });
      let (_, versions) = read(many).unwrap();
      assert_eq!(versions.old.len(), MAX_OLD_EDITS);
      assert_eq!(versions.since.len(), MAX_OLD_EDITS + 1);
      assert_eq!(versions.since[0], Some(6), "the oldest ones go");

      for wrong in [
         json!({ "id": "x", "inline": true, "old": [], "since": [1] }),
         json!({ "id": "1", "inline": true, "old": ["a"], "since": [1] }),
         json!({ "id": "1", "old": ["a"] }),
      ] {
         assert_eq!(read(wrong), Err(HostError::InvalidArgument));
      }
   }

   #[test]
   fn only_their_plugins_may_use_the_items() {
      for id in [CALL_TIMER_PANEL_ID, POPUP_PANEL_ID, OLD_EDITS_PANEL_ID] {
         let item = UiPanelItem {
            id:        id.to_owned(),
            title:     "{}".to_owned(),
            subtitle:  None,
            action_id: None,
         };
         assert_eq!(
            handle_upsert_panel_item("other", &item),
            Some(Err(HostError::PermissionDenied))
         );
         assert!(handle_remove_panel_item("other", id));
      }
      assert!(!handle_remove_panel_item(CALL_TIMER_PLUGIN_ID, "another"));
   }

   #[test]
   fn takes_only_what_its_plugins_send() {
      let item = |id: &str, title: serde_json::Value| {
         UiPanelItem {
            id:        id.to_owned(),
            title:     title.to_string(),
            subtitle:  None,
            action_id: None,
         }
      };
      let members = json!({ "list": true, "voice": true, "guilds": [["x", 1, 2, 3]] });
      let people = json!({ "human": true, "reset": false, "people": [["-", 1]] });
      let player = json!({ "hoverControls": true });
      let groups = json!({ "person": "x" });
      for (plugin, id, title) in [
         (MEMBERS_PLUGIN_ID, MEMBERS_PANEL_ID, members),
         (CALL_TIMER_PLUGIN_ID, CALL_PEOPLE_PANEL_ID, people),
         (SPOTIFY_PLUGIN_ID, SPOTIFY_PANEL_ID, player),
         (GROUPS_PLUGIN_ID, GROUPS_PANEL_ID, groups),
      ] {
         let item = item(id, title);
         assert_eq!(
            handle_upsert_panel_item(plugin, &item),
            Some(Err(HostError::InvalidArgument)),
            "{id}"
         );
         assert_eq!(
            handle_upsert_panel_item("other", &item),
            Some(Err(HostError::PermissionDenied)),
            "{id}"
         );
      }
      let members: Members = serde_json::from_value(json!({
         "list": true, "voice": false, "reset": true, "guilds": [["7", null, 5, 0]],
      }))
      .unwrap();
      assert_eq!(members.guilds, [("7".to_owned(), None, 5, 0)]);
   }
}
