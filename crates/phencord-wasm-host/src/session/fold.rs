//! `READY` and `READY_SUPPLEMENTAL` with later changes worked in.

#![forbid(unsafe_code)]

use std::sync::Arc;

use serde_json::Value;

use super::{
   json::{
      Object,
      find,
      id,
      items,
      list,
      name_user_by_id,
      object,
      remove,
      renew,
      take_list,
      update,
      user_id_of,
   },
   proto::replace_fields,
};

/// What Discord said about an account, as JSON.
pub(super) struct State {
   pub(super) ready:        String,
   pub(super) supplemental: Option<String>,
}

impl State {
   pub(super) fn len(&self) -> usize {
      self.ready.len() + self.supplemental.as_ref().map_or(0, String::len)
   }
}

/// A later gateway event.
pub(super) struct Change {
   pub(super) event:   &'static str,
   pub(super) payload: Box<[u8]>,
}

pub(super) fn fold(state: &State, changes: &[Arc<Change>]) -> serde_json::Result<State> {
   let mut account = Account::read(state)?;
   for change in changes {
      match serde_json::from_slice(&change.payload) {
         Ok(payload) => account.apply(change.event, payload),
         Err(err) => log::debug!("{} is not JSON: {err}", change.event),
      }
   }
   account.write()
}

/// A server with its place in every list that follows the order of
/// `READY.guilds`.
struct Guild {
   id:        String,
   about:     Object,
   /// The account as a member, from `READY.merged_members`.
   own:       Vec<Value>,
   /// Voice states and activities, from `READY_SUPPLEMENTAL.guilds`.
   voice:     Object,
   /// From `READY_SUPPLEMENTAL.merged_members`.
   members:   Vec<Value>,
   /// From `READY_SUPPLEMENTAL.merged_presences.guilds`.
   presences: Vec<Value>,
}

impl Guild {
   fn new(about: Object, own: Vec<Value>) -> Self {
      let id = id(&about, "id").unwrap_or_default().to_owned();
      Self {
         voice: Object::from_iter([("id".to_owned(), id.clone().into())]),
         id,
         about,
         own,
         members: Vec::new(),
         presences: Vec::new(),
      }
   }
}

/// Everything known about an account.
struct Account {
   /// `READY` without the lists of the servers.
   ready:        Object,
   guilds:       Vec<Guild>,
   /// `READY_SUPPLEMENTAL` without them, once there is something in it.
   supplemental: Option<Object>,
   /// From `READY_SUPPLEMENTAL.merged_presences.friends`.
   friends:      Vec<Value>,
}

impl Account {
   fn read(state: &State) -> serde_json::Result<Self> {
      let mut ready: Object = serde_json::from_str(&state.ready)?;
      let mut own = take_list(&mut ready, "merged_members").into_iter();
      let guilds = take_list(&mut ready, "guilds")
         .into_iter()
         .map(|about| Guild::new(object(about), own.next().map(items).unwrap_or_default()))
         .collect();
      let mut account = Self {
         ready,
         guilds,
         supplemental: None,
         friends: Vec::new(),
      };
      if let Some(supplemental) = &state.supplemental {
         account.supplement(serde_json::from_str(supplemental)?);
      }
      Ok(account)
   }

   fn write(mut self) -> serde_json::Result<State> {
      let mut lists: [Vec<Value>; 5] = Default::default();
      for guild in self.guilds {
         let of_guild = [
            guild.about.into(),
            guild.own.into(),
            guild.voice.into(),
            guild.members.into(),
            guild.presences.into(),
         ];
         for (list, item) in lists.iter_mut().zip(of_guild) {
            list.push(item);
         }
      }
      let [about, own, voice, members, presences] = lists;
      self.ready.insert("guilds".into(), about.into());
      self.ready.insert("merged_members".into(), own.into());
      let supplemental = self.supplemental.map(|mut supplemental| {
         supplemental.insert("guilds".into(), voice.into());
         supplemental.insert("merged_members".into(), members.into());
         supplemental.insert(
            "merged_presences".into(),
            serde_json::json!({ "guilds": presences, "friends": self.friends }),
         );
         supplemental
      });
      Ok(State {
         ready:        serde_json::to_string(&self.ready)?,
         supplemental: supplemental
            .map(|supplemental| serde_json::to_string(&supplemental))
            .transpose()?,
      })
   }

   fn supplement(&mut self, mut supplemental: Object) {
      let mut presences = supplemental
         .remove("merged_presences")
         .map(object)
         .unwrap_or_default();
      self.friends = take_list(&mut presences, "friends");
      let mut presences = take_list(&mut presences, "guilds").into_iter();
      let mut members = take_list(&mut supplemental, "merged_members").into_iter();
      for voice in take_list(&mut supplemental, "guilds") {
         let voice = object(voice);
         let members = members.next().map(items).unwrap_or_default();
         let presences = presences.next().map(items).unwrap_or_default();
         if let Some(at) = self.guild_at(&voice, "id") {
            let guild = &mut self.guilds[at];
            guild.voice = voice;
            guild.members = members;
            guild.presences = presences;
         }
      }
      self.supplemental = Some(supplemental);
   }

   fn apply(&mut self, event: &str, payload: Value) {
      let mut data = match payload {
         Value::Object(data) => data,
         payload => {
            if event == "SESSIONS_REPLACE" {
               self.ready.insert("sessions".into(), payload);
            }
            return;
         },
      };
      match event {
         "READY_SUPPLEMENTAL" => self.supplement(data),
         "USER_UPDATE" => {
            let mut user = self.ready.remove("user").map(object).unwrap_or_default();
            user.extend(data);
            self.ready.insert("user".into(), user.into());
         },
         "USER_SETTINGS_PROTO_UPDATE" => self.change_settings(&data),
         "USER_GUILD_SETTINGS_UPDATE" => self.change_guild_settings(data),
         "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
            self.know(data.get("user"));
            if let Some(user) = data.get("id").cloned() {
               data.insert("user_id".into(), user);
            }
            update(list(&mut self.ready, "relationships"), "id", data);
         },
         "RELATIONSHIP_REMOVE" => remove(list(&mut self.ready, "relationships"), "id", &data, "id"),
         "GUILD_CREATE" => self.add_guild(data),
         "GUILD_DELETE" => {
            let gone = data.get("unavailable") != Some(&Value::Bool(true));
            let Some(at) = self.guild_at(&data, "id") else {
               return;
            };
            if gone {
               self.guilds.remove(at);
            } else {
               self.guilds[at]
                  .about
                  .insert("unavailable".into(), true.into());
            }
         },
         "GUILD_UPDATE" => {
            if let Some(at) = self.guild_at(&data, "id") {
               change_guild(&mut self.guilds[at].about, data);
            }
         },
         "GUILD_MEMBER_UPDATE" => {
            self.renew_person(data.get("user"));
            let own = user_id_of(&data) == self.ready.get("user").and_then(|me| me["id"].as_str());
            if let Some(at) = self.guild_at(&data, "guild_id").filter(|_| own) {
               name_user_by_id(&mut data);
               update(&mut self.guilds[at].own, "user_id", data);
            }
         },
         "CHANNEL_CREATE" | "CHANNEL_UPDATE" if id(&data, "guild_id").is_none() => {
            self.take_lazy_channel(id(&data, "id"));
            self.change_private_channel(data);
         },
         "CHANNEL_DELETE" if id(&data, "guild_id").is_none() => {
            self.take_lazy_channel(id(&data, "id"));
            remove(list(&mut self.ready, "private_channels"), "id", &data, "id");
         },
         "CHANNEL_RECIPIENT_ADD" | "CHANNEL_RECIPIENT_REMOVE" => {
            self.take_lazy_channel(id(&data, "channel_id"));
            self.change_recipients(event == "CHANNEL_RECIPIENT_ADD", &data);
         },
         "PRESENCE_UPDATE" => self.change_presence(data),
         "VOICE_STATE_UPDATE" => self.change_voice_state(data),
         "VOICE_STATE_UPDATE_BATCH" | "PASSIVE_UPDATE_V1" | "PASSIVE_UPDATE_V2" => {
            self.change_voice_states(event, data);
         },
         _ => {
            if let Some(at) = self.guild_at(&data, "guild_id") {
               change_guild_list(event, &mut self.guilds[at].about, data);
            }
         },
      }
   }

   fn guild_at(&self, data: &Object, key: &str) -> Option<usize> {
      let id = id(data, key)?;
      self.guilds.iter().position(|guild| guild.id == id)
   }

   /// `READY` describes people in `users`, everything else there names them by
   /// id.
   fn know(&mut self, user: Option<&Value>) {
      if let Some(Value::Object(user)) = user {
         if user.contains_key("username") {
            update(list(&mut self.ready, "users"), "id", user.clone());
         }
      }
   }

   /// Someone `READY` describes changed their name or picture.
   fn renew_person(&mut self, user: Option<&Value>) {
      let Some(Value::Object(user)) = user.filter(|user| user.get("id").is_some()) else {
         return;
      };
      // Mostly there is only the id.
      if user.len() == 1 {
         return;
      }
      renew(self.ready.get_mut("users"), user);
      for friend in list(&mut self.ready, "relationships") {
         if let Some(Value::Object(known)) = friend.get_mut("user") {
            if known.get("id") == user.get("id") {
               known.extend(user.clone());
            }
         }
      }
      for channel in list(&mut self.ready, "private_channels") {
         renew(channel.get_mut("recipients"), user);
      }
   }

   fn add_guild(&mut self, mut data: Object) {
      let Some(id) = id(&data, "id").map(str::to_owned) else {
         return;
      };
      let me = self.ready.get("user").and_then(|me| me["id"].as_str());
      let own = take_list(&mut data, "members")
         .into_iter()
         .map(object)
         .filter(|member| me.is_some() && user_id_of(member) == me)
         .map(|mut member| {
            name_user_by_id(&mut member);
            member.into()
         })
         .collect();
      let presences = take_list(&mut data, "presences");
      let voice_states = take_list(&mut data, "voice_states");
      let mut guild = Guild::new(data, own);
      guild
         .voice
         .insert("voice_states".into(), voice_states.into());
      match self.guilds.iter().position(|known| known.id == id) {
         Some(at) => self.guilds[at] = guild,
         None => self.guilds.push(guild),
      }
      for presence in presences {
         let mut presence = object(presence);
         presence.insert("guild_id".into(), id.clone().into());
         self.change_presence(presence);
      }
      self.supplemental.get_or_insert_default();
   }

   /// `READY_SUPPLEMENTAL` brings some conversations later. One that changes
   /// joins those of `READY`.
   fn take_lazy_channel(&mut self, id: Option<&str>) {
      let lazy = self
         .supplemental
         .as_mut()
         .and_then(|supplemental| supplemental.get_mut("lazy_private_channels"))
         .and_then(Value::as_array_mut);
      let (Some(lazy), Some(id)) = (lazy, id) else {
         return;
      };
      if let Some(at) = find(lazy, "id", id) {
         let channel = lazy.remove(at);
         list(&mut self.ready, "private_channels").push(channel);
      }
   }

   fn change_private_channel(&mut self, mut data: Object) {
      if let Some(Value::Array(people)) = data.get("recipients").cloned() {
         for person in &people {
            self.know(Some(person));
         }
         let ids: Vec<Value> = people
            .iter()
            .filter_map(|person| person.get("id").cloned())
            .collect();
         data.insert("recipient_ids".into(), ids.into());
      }
      update(list(&mut self.ready, "private_channels"), "id", data);
   }

   fn change_recipients(&mut self, joined: bool, data: &Object) {
      self.know(data.get("user"));
      let (Some(channel), Some(user)) = (id(data, "channel_id"), user_id_of(data)) else {
         return;
      };
      let channels = list(&mut self.ready, "private_channels");
      let Some(Value::Object(channel)) = find(channels, "id", channel).map(|at| &mut channels[at])
      else {
         return;
      };
      if let Some(Value::Array(people)) = channel.get_mut("recipients") {
         people.retain(|person| person["id"] != *user);
         people.extend(data.get("user").filter(|_| joined).cloned());
      }
      let ids = list(channel, "recipient_ids");
      ids.retain(|id| id != user);
      ids.extend(joined.then(|| user.into()));
   }

   fn change_presence(&mut self, mut data: Object) {
      self.renew_person(data.get("user"));
      let of_guild = id(&data, "guild_id").is_some();
      let at = self.guild_at(&data, "guild_id");
      data.remove("guild_id");
      name_user_by_id(&mut data);
      let presences = match (of_guild, at) {
         (true, Some(at)) => &mut self.guilds[at].presences,
         (true, None) => return,
         (false, _) => &mut self.friends,
      };
      if id(&data, "status") == Some("offline") {
         remove(presences, "user_id", &data, "user_id");
      } else {
         update(presences, "user_id", data);
      }
      self.supplemental.get_or_insert_default();
   }

   /// Calls outside of servers are not part of `READY_SUPPLEMENTAL`.
   fn change_voice_state(&mut self, mut data: Object) {
      let Some(at) = self.guild_at(&data, "guild_id") else {
         return;
      };
      data.remove("guild_id");
      data.remove("member");
      let states = list(&mut self.guilds[at].voice, "voice_states");
      if id(&data, "channel_id").is_some() {
         update(states, "user_id", data);
      } else {
         remove(states, "user_id", &data, "user_id");
      }
      self.supplemental.get_or_insert_default();
   }

   fn change_voice_states(&mut self, event: &str, mut data: Object) {
      let guild = data.get("guild_id").cloned().unwrap_or_default();
      if event == "PASSIVE_UPDATE_V1" && data.contains_key("voice_states") {
         if let Some(at) = self.guild_at(&data, "guild_id") {
            self.guilds[at].voice.remove("voice_states");
         }
      }
      let left = take_list(&mut data, "removed_voice_states")
         .into_iter()
         .map(|user| Object::from_iter([("user_id".to_owned(), user)]));
      let joined = ["voice_states", "updated_voice_states"]
         .into_iter()
         .flat_map(|key| take_list(&mut data, key))
         .map(object)
         .collect::<Vec<_>>();
      for mut state in left.chain(joined) {
         state.entry("guild_id").or_insert_with(|| guild.clone());
         self.change_voice_state(state);
      }
   }

   fn change_settings(&mut self, data: &Object) {
      let settings = &data.get("settings").cloned().unwrap_or_default();
      // The others are not part of `READY`.
      const PRELOADED: u64 = 1;
      let (Some(PRELOADED), Some(proto)) = (settings["type"].as_u64(), settings["proto"].as_str())
      else {
         return;
      };
      let known = id(&self.ready, "user_settings_proto").unwrap_or_default();
      let proto = if data.get("partial") == Some(&Value::Bool(true)) {
         match replace_fields(known, proto) {
            Some(all) => all,
            None => return,
         }
      } else {
         proto.to_owned()
      };
      self
         .ready
         .insert("user_settings_proto".into(), proto.into());
   }

   fn change_guild_settings(&mut self, data: Object) {
      let entries = match self.ready.get_mut("user_guild_settings") {
         Some(Value::Object(versioned)) => list(versioned, "entries"),
         _ => list(&mut self.ready, "user_guild_settings"),
      };
      // Private channels have an entry without a server.
      let guild = data.get("guild_id").cloned().unwrap_or_default();
      entries.retain(|entry| entry["guild_id"] != guild);
      entries.push(data.into());
   }
}

fn change_guild(about: &mut Object, data: Object) {
   for (key, value) in data {
      let nested = match about.get_mut("properties") {
         Some(Value::Object(properties)) => Some(properties),
         _ => None,
      };
      match (nested, key.as_str(), value) {
         (Some(properties), "properties", Value::Object(changed)) => properties.extend(changed),
         (Some(properties), name, value)
            if !matches!(name, "id" | "roles" | "emojis" | "stickers") =>
         {
            properties.insert(key, value);
         },
         (_, _, value) => {
            about.insert(key, value);
         },
      }
   }
}

/// Changes one of the lists of a server.
fn change_guild_list(event: &str, about: &mut Object, mut data: Object) {
   match event {
      "CHANNEL_CREATE" | "CHANNEL_UPDATE" | "CHANNEL_DELETE" => {
         // Plugins read these after `channels`.
         if let Some(Value::Object(partial)) = about.get_mut("partial_updates") {
            remove(list(partial, "channels"), "id", &data, "id");
         }
         if event == "CHANNEL_DELETE" {
            remove(list(about, "channels"), "id", &data, "id");
         } else {
            update(list(about, "channels"), "id", data);
         }
      },
      // Discord names only open threads.
      "THREAD_UPDATE"
         if data
            .get("thread_metadata")
            .is_some_and(|m| m["archived"] == true) =>
      {
         remove(list(about, "threads"), "id", &data, "id");
      },
      "THREAD_CREATE" | "THREAD_UPDATE" => update(list(about, "threads"), "id", data),
      "THREAD_DELETE" => remove(list(about, "threads"), "id", &data, "id"),
      "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
         if let Some(role) = data.remove("role") {
            update(list(about, "roles"), "id", object(role));
         }
      },
      "GUILD_ROLE_DELETE" => remove(list(about, "roles"), "id", &data, "role_id"),
      "GUILD_EMOJIS_UPDATE" => {
         about.insert("emojis".into(), take_list(&mut data, "emojis").into());
      },
      "GUILD_STICKERS_UPDATE" => {
         about.insert("stickers".into(), take_list(&mut data, "stickers").into());
      },
      _ => {},
   }
}
