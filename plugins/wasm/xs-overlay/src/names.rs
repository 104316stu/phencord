//! Names for the numbers that stand for people, roles and channels in the text
//! of a message.

use std::collections::HashMap;

use phencord_sdk::{
   BoundedCache,
   GatewayEvent,
   deserialize_opt_id,
};
use serde::Deserialize;

use crate::message::IncomingMessagePayload;

/// Channels and roles each. An account on a hundred big servers has some ten
/// thousand.
const MAX_NAMES: usize = 32_768;
const MAX_EMOJI_NAME: usize = 32;

#[derive(Debug, Default, Deserialize)]
struct Named {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:   Option<String>,
   name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Server {
   channels: Option<Vec<Named>>,
   threads:  Option<Vec<Named>>,
   roles:    Option<Vec<Named>>,
}

#[derive(Debug, Default, Deserialize)]
struct Ready {
   guilds: Option<Vec<Server>>,
}

#[derive(Debug, Default, Deserialize)]
struct RoleChange {
   role: Option<Named>,
}

fn read<T: Default + for<'de> Deserialize<'de>>(json: &str) -> T {
   serde_json::from_str(json).unwrap_or_default()
}

fn learn(names: &mut BoundedCache<String>, named: impl IntoIterator<Item = Named>) {
   for Named { id, name } in named {
      let (Some(id), Some(name)) = (id, name.filter(|name| !name.trim().is_empty())) else {
         continue;
      };
      names.insert(id, name);
   }
}

/// What Discord said about the channels and roles of the servers.
#[derive(Debug)]
pub(crate) struct ServerNames {
   channels: BoundedCache<String>,
   roles:    BoundedCache<String>,
}

impl Default for ServerNames {
   fn default() -> Self {
      Self {
         channels: BoundedCache::new(MAX_NAMES),
         roles:    BoundedCache::new(MAX_NAMES),
      }
   }
}

impl ServerNames {
   pub(crate) fn hear(&mut self, event: &GatewayEvent) {
      let json = &event.payload_json;
      let servers = match event.name.as_str() {
         "READY" => read::<Ready>(json).guilds.unwrap_or_default(),
         "GUILD_CREATE" => vec![read::<Server>(json)],
         "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
            return learn(&mut self.channels, [read::<Named>(json)]);
         },
         "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
            return learn(&mut self.roles, read::<RoleChange>(json).role);
         },
         _ => return,
      };
      for server in servers {
         let channels = server.channels.into_iter().chain(server.threads);
         learn(&mut self.channels, channels.flatten());
         learn(&mut self.roles, server.roles.into_iter().flatten());
      }
   }

   /// What Discord shows for every mention in the text of `msg`.
   pub(crate) fn shown_in(&self, msg: &IncomingMessagePayload) -> ShownNames {
      let mut shown = HashMap::new();
      let mut rest = msg.content.as_deref().unwrap_or_default();
      while let Some(at) = rest.find('<') {
         rest = &rest[at..];
         let Some((len, token)) = token_at(rest) else {
            rest = &rest[1..];
            continue;
         };
         rest = &rest[len..];
         let name = match token {
            Token::User(id) => msg.name_of(id).map(|name| (id, format!("@{name}"))),
            Token::Role(id) => self.roles.get(id).map(|name| (id, format!("@{name}"))),
            Token::Channel(id) => self.channels.get(id).map(|name| (id, format!("#{name}"))),
            Token::Emoji(_) => None,
         };
         shown.extend(name.map(|(id, name)| (id.to_owned(), name)));
      }
      ShownNames(shown)
   }
}

/// What Discord shows for the mentions of one message, by their number.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShownNames(HashMap<String, String>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Token<'a> {
   User(&'a str),
   Role(&'a str),
   Channel(&'a str),
   Emoji(&'a str),
}

impl Token<'_> {
   /// The words for the token. Discord has no name for whom it does not know
   /// either.
   pub(crate) fn words(self, names: &ShownNames) -> String {
      let (id, unknown) = match self {
         Self::User(id) => (id, "@unknown-user"),
         Self::Role(id) => (id, "@unknown-role"),
         Self::Channel(id) => (id, "#unknown"),
         Self::Emoji(name) => return format!(":{name}:"),
      };
      names.0.get(id).map_or(unknown, String::as_str).to_owned()
   }
}

fn is_number(id: &str) -> bool {
   (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// The length of what Discord writes at the start of `text` in place of a name,
/// and what it is.
pub(crate) fn token_at(text: &str) -> Option<(usize, Token<'_>)> {
   let inner = text.strip_prefix('<')?;
   let inner = &inner[..inner.find('>')?];
   let len = inner.len() + 2;
   let (token, id) = if let Some(role) = inner.strip_prefix("@&") {
      (Token::Role(role), role)
   } else if let Some(user) = inner.strip_prefix('@') {
      let user = user.strip_prefix('!').unwrap_or(user);
      (Token::User(user), user)
   } else if let Some(channel) = inner.strip_prefix('#') {
      (Token::Channel(channel), channel)
   } else {
      let (name, id) = inner
         .strip_prefix('a')
         .unwrap_or(inner)
         .strip_prefix(':')?
         .split_once(':')?;
      let is_name = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
      let known = is_name && (1..=MAX_EMOJI_NAME).contains(&name.len()) && is_number(id);
      return known.then_some((len, Token::Emoji(name)));
   };
   is_number(id).then_some((len, token))
}
