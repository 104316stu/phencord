//! The window with the permissions of a member, a channel or a server. The
//! plugin collects what is in it from Discord's store; the host draws it.

#![forbid(unsafe_code)]

use phencord_sdk::{
   CxV2,
   HostError,
   StoreQuery,
   StoreSnapshotEntry,
   ToastKind,
};
use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   MAX_PENDING_CHANNELS,
   PendingQuery,
   PermissionsViewer,
   PermissionsViewerSettings,
   parse::{
      ChannelPayload,
      GuildPayload,
      MemberPayload,
      RolePayload,
   },
   perms::{
      RoleRecord,
      RoleSortOrder,
      clamp_utf8,
      compare_roles,
   },
};

pub(crate) const WINDOW_PANEL_ID: &str = "permissionsViewer:window";
const MAX_WINDOW_BYTES: usize = 32 * 1024;
const MAX_USERS: usize = 16;

/// What the window is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
   Member {
      guild: String,
      user:  String,
   },
   Channel {
      guild:   Option<String>,
      channel: String,
   },
   /// All roles of a server, one of them chosen.
   Guild {
      guild: String,
      role:  Option<String>,
   },
}

/// A line of the list on the left.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Entry {
   #[serde(skip)]
   pub id:     String,
   pub kind:   &'static str,
   pub name:   String,
   #[serde(skip_serializing_if = "Option::is_none")]
   pub color:  Option<u32>,
   /// `id/hash` of the avatar.
   #[serde(skip_serializing_if = "Option::is_none")]
   pub avatar: Option<String>,
   pub allow:  u64,
   pub deny:   u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Window {
   pub title:   String,
   pub chosen:  usize,
   pub entries: Vec<Entry>,
}

#[derive(Deserialize)]
struct RoleColor {
   #[serde(default)]
   color: Option<u32>,
}

#[derive(Deserialize)]
struct UserName {
   username: Option<String>,
   avatar:   Option<String>,
}

#[derive(Deserialize)]
struct MemberNick {
   nick: Option<String>,
}

/// The found entries of an answer, in the order they were asked for.
struct Answer<'a>(&'a [StoreSnapshotEntry]);

impl Answer<'_> {
   fn get<'a, T: Deserialize<'a>>(&'a self, index: usize) -> Option<T> {
      let entry = self
         .0
         .iter()
         .find(|e| e.query_index as usize == index && e.found)?;
      serde_json::from_str(entry.snapshot_json.as_deref()?).ok()
   }

   /// The roles of a server with their colours, the highest first.
   fn roles(&self, index: usize) -> Vec<(RoleRecord, Option<u32>)> {
      let raw: Vec<RolePayload> = self.get(index).unwrap_or_default();
      let colors: Vec<RoleColor> = self.get(index).unwrap_or_default();
      let mut roles: Vec<_> = raw
         .into_iter()
         .zip(colors)
         .filter_map(|(role, color)| {
            let record = RoleRecord {
               id:          role.id?,
               name:        role.name.unwrap_or_default(),
               position:    role.position,
               permissions: role.permissions,
            };
            Some((record, color.color.filter(|&c| c != 0)))
         })
         .collect();
      roles.sort_by(|(a, _), (b, _)| compare_roles(a, b, RoleSortOrder::HighestFirst));
      roles
   }
}

fn role_entry(role: &RoleRecord, color: Option<u32>) -> Entry {
   Entry {
      id: role.id.clone(),
      kind: "role",
      name: clamp_utf8(&role.name, 96),
      color,
      avatar: None,
      allow: role.permissions,
      deny: !role.permissions,
   }
}

impl Subject {
   fn queries(&self) -> Vec<StoreQuery> {
      match self {
         Self::Member { guild, user } => {
            vec![
               StoreQuery::GuildRoles(guild.clone()),
               StoreQuery::Guild(guild.clone()),
               StoreQuery::Member(guild.clone(), user.clone()),
               StoreQuery::User(user.clone()),
            ]
         },
         Self::Channel { guild, channel } => {
            let mut queries = vec![StoreQuery::Channel(channel.clone())];
            queries.extend(guild.clone().map(StoreQuery::GuildRoles));
            queries
         },
         Self::Guild { guild, .. } => {
            vec![
               StoreQuery::GuildRoles(guild.clone()),
               StoreQuery::Guild(guild.clone()),
            ]
         },
      }
   }
}

fn member_window(guild: &str, user: &str, answer: &Answer<'_>) -> Option<Window> {
   let about: GuildPayload = answer.get(1)?;
   let is_owner = about.owner_id.as_deref() == Some(user);
   let member: Option<MemberPayload> = answer.get(2);
   if member.is_none() && !is_owner {
      return None;
   }
   let has: Vec<String> = member
      .into_iter()
      .flat_map(|m| m.roles)
      .filter_map(|role| role.0)
      .collect();
   let mut entries: Vec<Entry> = answer
      .roles(0)
      .iter()
      .filter(|(role, _)| role.id == guild || has.contains(&role.id))
      .map(|(role, color)| role_entry(role, *color))
      .collect();
   if is_owner {
      entries.push(Entry {
         kind: "owner",
         name: "@owner".to_owned(),
         allow: u64::MAX,
         ..Entry::default()
      });
   }
   let nick = answer.get::<MemberNick>(2).and_then(|m| m.nick);
   let name = nick
      .filter(|n| !n.is_empty())
      .or_else(|| answer.get::<UserName>(3)?.username)
      .unwrap_or_else(|| "Unknown User".to_owned());
   Some(Window {
      title: format!("{} Permissions", clamp_utf8(&name, 96)),
      chosen: 0,
      entries,
   })
}

/// The overwrites of a channel: the roles from the highest on, then members.
fn channel_window(channel: ChannelPayload, roles: &[(RoleRecord, Option<u32>)]) -> Window {
   let mut entries: Vec<(usize, Entry)> = channel
      .permission_overwrites
      .into_iter()
      .filter_map(|overwrite| {
         let id = overwrite.id?;
         let is_member = overwrite.kind == 1;
         let rank = roles.iter().position(|(role, _)| role.id == id);
         let role = rank.filter(|_| !is_member).and_then(|at| roles.get(at));
         let mut entry = role.map_or_else(
            || {
               Entry {
                  kind: if is_member { "user" } else { "role" },
                  name: if is_member {
                     "Unknown User"
                  } else {
                     "Unknown Role"
                  }
                  .to_owned(),
                  ..Entry::default()
               }
            },
            |(role, color)| role_entry(role, *color),
         );
         entry.id = id;
         entry.allow = overwrite.allow;
         entry.deny = overwrite.deny;
         let order = if is_member {
            usize::MAX
         } else {
            rank.unwrap_or(usize::MAX - 1)
         };
         Some((order, entry))
      })
      .collect();
   entries.sort_by_key(|(order, _)| *order);
   let name = channel.name.unwrap_or_default();
   Window {
      title:   format!("{} Permissions", clamp_utf8(&name, 96)),
      chosen:  0,
      entries: entries.into_iter().map(|(_, entry)| entry).collect(),
   }
}

fn guild_window(role: Option<&str>, answer: &Answer<'_>) -> Option<Window> {
   let entries: Vec<Entry> = answer
      .roles(0)
      .iter()
      .map(|(role, color)| role_entry(role, *color))
      .collect();
   let name = answer.get::<GuildPayload>(1)?.name.unwrap_or_default();
   let chosen = role.and_then(|role| entries.iter().position(|e| e.id == role));
   (!entries.is_empty()).then(|| {
      Window {
         title: format!("{} Permissions", clamp_utf8(&name, 96)),
         chosen: chosen.unwrap_or(0),
         entries,
      }
   })
}

fn warn(cx: &mut CxV2<'_, PermissionsViewerSettings>) {
   let _ = cx
      .system()
      .show_typed_toast("Could not read the permissions", ToastKind::Failure);
}

fn open(cx: &mut CxV2<'_, PermissionsViewerSettings>, mut window: Window) {
   while let Ok(json) = serde_json::to_string(&window) {
      if json.len() <= MAX_WINDOW_BYTES {
         if cx
            .ui_tap()
            .publish_panel_snapshot(WINDOW_PANEL_ID, &json)
            .is_err()
         {
            warn(cx);
         }
         return;
      }
      // Servers have at most 250 roles; only very long names get here.
      let keep = window.entries.len() * 3 / 4;
      window.entries.truncate(keep.max(window.chosen + 1));
      if window.entries.len() > keep {
         break;
      }
   }
   warn(cx);
}

impl PermissionsViewer {
   /// Asks Discord for everything in the window about `subject`.
   pub(crate) fn open_window(
      &mut self,
      cx: &mut CxV2<'_, PermissionsViewerSettings>,
      subject: Subject,
   ) {
      let next = PendingQuery::Window(subject.clone());
      self.ask(cx, &subject.queries(), next);
   }

   fn ask(
      &mut self,
      cx: &mut CxV2<'_, PermissionsViewerSettings>,
      queries: &[StoreQuery],
      next: PendingQuery,
   ) {
      if self.pending_channels.len() >= MAX_PENDING_CHANNELS {
         return;
      }
      match cx.rest().store_read(queries) {
         Ok(request) => {
            self.pending_channels.insert(request, next);
         },
         Err(_) => warn(cx),
      }
   }

   pub(crate) fn fill_window(
      &mut self,
      cx: &mut CxV2<'_, PermissionsViewerSettings>,
      subject: Subject,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      let answer = Answer(res.unwrap_or_default());
      let window = match subject {
         Subject::Member { guild, user } => member_window(&guild, &user, &answer),
         Subject::Guild { role, .. } => guild_window(role.as_deref(), &answer),
         Subject::Channel { guild, channel } => {
            let Some(found) = answer.get::<ChannelPayload>(0) else {
               return warn(cx);
            };
            if guild.is_none() {
               // Now it is known which server the roles are of.
               if found.guild_id.is_some() {
                  self.open_window(cx, Subject::Channel {
                     guild: found.guild_id,
                     channel,
                  });
               } else {
                  warn(cx);
               }
               return;
            }
            let window = channel_window(found, &answer.roles(1));
            let users: Vec<StoreQuery> = window
               .entries
               .iter()
               .filter(|e| e.kind == "user")
               .take(MAX_USERS)
               .map(|e| StoreQuery::User(e.id.clone()))
               .collect();
            if !users.is_empty() {
               return self.ask(cx, &users, PendingQuery::WindowUsers(window));
            }
            Some(window)
         },
      };
      match window {
         Some(window) => open(cx, window),
         None => warn(cx),
      }
   }
}

/// Opens a window that only lacked the names of its members.
pub(crate) fn name_users(
   cx: &mut CxV2<'_, PermissionsViewerSettings>,
   mut window: Window,
   res: Result<&[StoreSnapshotEntry], HostError>,
) {
   let answer = Answer(res.unwrap_or_default());
   let users = window.entries.iter_mut().filter(|e| e.kind == "user");
   for (index, entry) in users.enumerate().take(MAX_USERS) {
      let Some(user) = answer.get::<UserName>(index) else {
         continue;
      };
      if let Some(name) = user.username.filter(|n| !n.is_empty()) {
         entry.name = clamp_utf8(&name, 96);
      }
      entry.avatar = user.avatar.map(|hash| format!("{}/{hash}", entry.id));
   }
   open(cx, window);
}
