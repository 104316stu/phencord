//! Settings schema, minimal incoming payload structs, and reply-target cache
//! for `NoReplyMention`.

use std::collections::{
   BTreeSet,
   HashMap,
   VecDeque,
};

use phencord_sdk::{
   BoundedCache,
   SelectChoice,
   SelectSpec,
   SettingDef,
   SettingKind,
   SettingReader,
   Settings,
   StringSpec,
   deserialize_opt_id,
   read_string,
};
use serde::Deserialize;

pub(crate) const MAX_REPLY_TARGETS: usize = 8192;
const MAX_NAMES: usize = 2048;
pub(crate) const MAX_ROLE_TARGETS: usize = 4096;
pub(crate) const MAX_ROLES_PER_MEMBER: usize = 256;
pub(crate) const MAX_ROLE_CACHE_BYTES: usize = 2 * 1024 * 1024;
const MAX_ID_BYTES: usize = 64;
const ROLE_ENTRY_OVERHEAD_BYTES: usize = 64;

/// Active settings snapshot for `NoReplyMention`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoReplyMentionSettings {
   pub user_list:          BTreeSet<String>,
   pub role_list:          BTreeSet<String>,
   pub should_ping_listed: bool,
}

impl Default for NoReplyMentionSettings {
   fn default() -> Self {
      Self {
         user_list:          BTreeSet::new(),
         role_list:          BTreeSet::new(),
         should_ping_listed: true,
      }
   }
}

impl Settings for NoReplyMentionSettings {
   fn schema() -> Vec<SettingDef> {
      vec![
         SettingDef {
            key:              "userList".to_owned(),
            label:            "User List".to_owned(),
            description:      "IDs of people for Should Ping Listed, separated by commas or spaces"
               .to_owned(),
            kind:             SettingKind::String(StringSpec {
               default_val: String::new(),
               placeholder: "User IDs".to_owned(),
            }),
            requires_restart: false,
         },
         SettingDef {
            key:              "roleList".to_owned(),
            label:            "Role List".to_owned(),
            description:      "IDs of roles for Should Ping Listed, separated by commas or spaces"
               .to_owned(),
            kind:             SettingKind::String(StringSpec {
               default_val: String::new(),
               placeholder: "Role IDs".to_owned(),
            }),
            requires_restart: false,
         },
         SettingDef {
            key:              "shouldPingListed".to_owned(),
            label:            "Should Ping Listed".to_owned(),
            description:
               "Ping only the people and roles in the two lists, or everyone except them".to_owned(),
            kind:             SettingKind::Select(SelectSpec {
               default_val: "true".to_owned(),
               options:     vec![
                  SelectChoice {
                     label: "Everyone except the two lists".to_owned(),
                     value: "false".to_owned(),
                  },
                  SelectChoice {
                     label: "Only the two lists".to_owned(),
                     value: "true".to_owned(),
                  },
               ],
            }),
            requires_restart: false,
         },
      ]
   }

   fn load(reader: &dyn SettingReader) -> Self {
      let users = read_string(reader, "userList", "");
      let roles = read_string(reader, "roleList", "");
      Self {
         user_list:          parse_id_set(&users),
         role_list:          parse_id_set(&roles),
         should_ping_listed: read_bool_tolerant(reader, "shouldPingListed", true),
      }
   }
}

pub(crate) fn parse_id_set(raw: &str) -> BTreeSet<String> {
   raw.split(|c: char| c == ',' || c == ';' || c == '\n' || c.is_whitespace())
      .map(str::trim)
      .filter(|s| !s.is_empty())
      .map(str::to_owned)
      .collect()
}

fn read_bool_tolerant(reader: &dyn SettingReader, key: &str, default: bool) -> bool {
   if let Some(b) = reader.get_bool(key) {
      return b;
   }
   if let Some(s) = reader.get_string(key) {
      let lower = s.trim().to_ascii_lowercase();
      if lower == "true" || lower == "1" {
         return true;
      }
      if lower == "false" || lower == "0" {
         return false;
      }
   }
   if let Some(n) = reader.get_number(key) {
      if n.is_finite() {
         return n != 0.0;
      }
   }
   default
}

#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub(crate) struct OptId(#[serde(deserialize_with = "deserialize_opt_id")] pub Option<String>);

#[derive(Debug, Default, Deserialize)]
pub(crate) struct AuthorPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:          Option<String>,
   #[serde(default)]
   pub username:    Option<String>,
   #[serde(default)]
   pub global_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberPayload {
   #[serde(default)]
   pub roles: Option<Vec<OptId>>,
   #[serde(default)]
   pub nick:  Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MentionPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:     Option<String>,
   #[serde(default)]
   pub member: Option<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct IncomingMessagePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:       Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id: Option<String>,
   #[serde(default)]
   pub author:   Option<AuthorPayload>,
   #[serde(default)]
   pub member:   Option<MemberPayload>,
   #[serde(default)]
   pub mentions: Option<Vec<MentionPayload>>,
}

#[derive(Debug)]
struct CachedRoles {
   roles: Vec<u64>,
   bytes: usize,
}

/// Bounded cache of authors and member roles observed in incoming messages.
#[derive(Debug)]
pub(crate) struct ReplyTargets {
   authors:    BoundedCache<String>,
   /// Who has a name on a given server (or DM when guild is absent).
   names:      BoundedCache<(String, Option<String>)>,
   /// Last-seen fallback when the host has not reported the active guild yet.
   last_names: BoundedCache<(String, Option<String>)>,
   roles:      HashMap<(String, String), CachedRoles>,
   role_order: VecDeque<(String, String)>,
   role_bytes: usize,
}

impl Default for ReplyTargets {
   fn default() -> Self {
      Self {
         authors:    BoundedCache::new(MAX_REPLY_TARGETS),
         names:      BoundedCache::new(MAX_NAMES),
         last_names: BoundedCache::new(MAX_NAMES),
         roles:      HashMap::new(),
         role_order: VecDeque::new(),
         role_bytes: 0,
      }
   }
}

fn name_key(guild_id: Option<&str>, name: &str) -> String {
   match guild_id {
      Some(guild) => format!("{guild}\0{name}"),
      None => format!("\0{name}"),
   }
}

impl ReplyTargets {
   pub(crate) fn remember_author(&mut self, message_id: String, author_id: String) {
      if message_id.len() > MAX_ID_BYTES || author_id.len() > MAX_ID_BYTES {
         return;
      }
      self.authors.insert(message_id, author_id);
   }

   pub(crate) fn remember_roles(&mut self, guild_id: &str, user_id: &str, member: MemberPayload) {
      if guild_id.len() > MAX_ID_BYTES || user_id.len() > MAX_ID_BYTES {
         return;
      }
      let Some(raw_roles) = member.roles else {
         return;
      };
      let roles: Vec<u64> = raw_roles
         .into_iter()
         .filter_map(|id| id.0.and_then(|s| s.parse::<u64>().ok()))
         .take(MAX_ROLES_PER_MEMBER)
         .collect();
      let bytes = guild_id
         .len()
         .saturating_add(user_id.len())
         .saturating_add(ROLE_ENTRY_OVERHEAD_BYTES)
         .saturating_add(roles.len().saturating_mul(std::mem::size_of::<u64>()));
      if bytes > MAX_ROLE_CACHE_BYTES {
         return;
      }

      let key = (guild_id.to_owned(), user_id.to_owned());
      let mut in_order = if let Some(prev) = self.roles.remove(&key) {
         self.role_bytes = self.role_bytes.saturating_sub(prev.bytes);
         true
      } else {
         false
      };

      while self.roles.len() >= MAX_ROLE_TARGETS
         || self.role_bytes.saturating_add(bytes) > MAX_ROLE_CACHE_BYTES
      {
         let Some(old) = self.role_order.pop_front() else {
            break;
         };
         if old == key {
            in_order = false;
         }
         if let Some(removed) = self.roles.remove(&old) {
            self.role_bytes = self.role_bytes.saturating_sub(removed.bytes);
         }
      }
      if !in_order {
         self.role_order.push_back(key.clone());
      }
      self.role_bytes = self.role_bytes.saturating_add(bytes);
      self.roles.insert(key, CachedRoles { roles, bytes });
   }

   pub(crate) fn remember_name(&mut self, name: &str, author_id: &str, guild_id: Option<&str>) {
      if name.len() <= MAX_ID_BYTES * 2
         && author_id.len() <= MAX_ID_BYTES
         && guild_id.is_none_or(|g| g.len() <= MAX_ID_BYTES)
      {
         let who = (author_id.to_owned(), guild_id.map(str::to_owned));
         self.names.insert(name_key(guild_id, name), who.clone());
         self.last_names.insert(name.to_owned(), who);
      }
   }

   /// The author the message box names on `guild_id`, and their roles.
   pub(crate) fn lookup_name(&self, name: &str, guild_id: Option<&str>) -> (Option<&str>, &[u64]) {
      if let Some(guild) = guild_id {
         if let Some((author, stored_guild)) = self.names.get(&name_key(Some(guild), name)) {
            return (Some(author), self.roles_of(author, stored_guild.as_deref()));
         }
         if let Some((author, _)) = self.names.get(&name_key(None, name)) {
            return (Some(author), self.roles_of(author, Some(guild)));
         }
         return (None, &[]);
      }
      if let Some((author, stored_guild)) = self.names.get(&name_key(None, name)) {
         return (Some(author), self.roles_of(author, stored_guild.as_deref()));
      }
      match self.last_names.get(name) {
         Some((author, stored_guild)) => {
            (Some(author), self.roles_of(author, stored_guild.as_deref()))
         },
         None => (None, &[]),
      }
   }

   fn roles_of(&self, author: &str, guild_id: Option<&str>) -> &[u64] {
      guild_id
         .and_then(|guild| self.roles.get(&(guild.to_owned(), author.to_owned())))
         .map_or(&[], |entry| entry.roles.as_slice())
   }

   pub(crate) fn lookup(&self, message_id: &str, guild_id: Option<&str>) -> (Option<&str>, &[u64]) {
      let author = self.authors.get(message_id).map(String::as_str);
      let roles = author.map_or(&[][..], |author| self.roles_of(author, guild_id));
      (author, roles)
   }

   #[cfg(test)]
   pub(crate) fn role_stats(&self) -> (usize, usize) {
      (self.roles.len(), self.role_bytes)
   }
}
