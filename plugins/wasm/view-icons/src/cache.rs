//! Zero-DOM typed deserializers and bounded FIFO asset caches for `viewIcons`.

#![forbid(unsafe_code)]

use std::{
   collections::{
      HashMap,
      VecDeque,
   },
   fmt,
};

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   Deserializer,
   de::{
      self,
      IgnoredAny,
      SeqAccess,
      Visitor,
   },
};

use crate::cdn::{
   validate_asset_hash,
   validate_snowflake,
};

pub const MAX_USERS: usize = 2048;
pub const MAX_MEMBERS: usize = 2048;
pub const MAX_GUILDS: usize = 256;
pub const MAX_CHANNELS: usize = 512;
const MAX_READY_GUILDS: usize = 256;
const MAX_READY_USERS: usize = 512;
const MAX_READY_DMS: usize = 512;
const MAX_RECIPIENTS: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserAssets {
   pub avatar:            Option<String>,
   pub banner:            Option<String>,
   pub avatar_decoration: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberAssets {
   pub avatar: Option<String>,
   pub banner: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuildAssets {
   pub icon:   Option<String>,
   pub banner: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelAssets {
   pub icon: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct DecorationData {
   #[serde(default)]
   pub(crate) asset: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:                     Option<String>,
   #[serde(default)]
   pub(crate) avatar:                 Option<String>,
   #[serde(default)]
   pub(crate) banner:                 Option<String>,
   #[serde(default)]
   pub(crate) avatar_decoration_data: Option<DecorationData>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ProfileBannerPayload {
   #[serde(default)]
   pub(crate) banner: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPropsPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:     Option<String>,
   #[serde(default)]
   pub(crate) icon:   Option<String>,
   #[serde(default)]
   pub(crate) banner: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:          Option<String>,
   #[serde(default)]
   pub(crate) unavailable: Option<bool>,
   #[serde(default)]
   pub(crate) icon:        Option<String>,
   #[serde(default)]
   pub(crate) banner:      Option<String>,
   #[serde(default)]
   pub(crate) properties:  Option<GuildPropsPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildMemberUpdatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id: Option<String>,
   #[serde(default)]
   pub(crate) user:     Option<UserPayload>,
   #[serde(default)]
   pub(crate) avatar:   Option<String>,
   #[serde(default)]
   pub(crate) banner:   Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:         Option<String>,
   #[serde(default)]
   pub(crate) icon:       Option<String>,
   #[serde(default, deserialize_with = "deserialize_recipients")]
   pub(crate) recipients: Vec<UserPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   #[serde(default)]
   pub(crate) user:             Option<UserPayload>,
   #[serde(default, deserialize_with = "deserialize_ready_guilds")]
   pub(crate) guilds:           Vec<GuildPayload>,
   #[serde(default, deserialize_with = "deserialize_ready_dms")]
   pub(crate) private_channels: Vec<ChannelPayload>,
   #[serde(default, deserialize_with = "deserialize_ready_users")]
   pub(crate) users:            Vec<UserPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserProfileRestPayload {
   #[serde(default)]
   pub(crate) user:                 Option<UserPayload>,
   #[serde(default)]
   pub(crate) user_profile:         Option<ProfileBannerPayload>,
   #[serde(default)]
   pub(crate) guild_member:         Option<GuildMemberUpdatePayload>,
   #[serde(default)]
   pub(crate) guild_member_profile: Option<ProfileBannerPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct StoreUserJson {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:                      Option<String>,
   #[serde(default)]
   pub(crate) avatar:                  Option<String>,
   #[serde(default)]
   pub(crate) banner:                  Option<String>,
   #[serde(default)]
   pub(crate) avatar_decoration_asset: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct StoreChannelJson {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:   Option<String>,
   #[serde(default)]
   pub(crate) icon: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct StoreGuildJson {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:     Option<String>,
   #[serde(default)]
   pub(crate) icon:   Option<String>,
   #[serde(default)]
   pub(crate) banner: Option<String>,
}

fn deserialize_bounded_vec<'de, T, D>(d: D, cap: usize) -> Result<Vec<T>, D::Error>
where
   T: Deserialize<'de>,
   D: Deserializer<'de>,
{
   struct BoundedVisitor<T>(usize, std::marker::PhantomData<T>);
   impl<'de, T: Deserialize<'de>> Visitor<'de> for BoundedVisitor<T> {
      type Value = Vec<T>;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a JSON array or null")
      }
      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }
      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }
      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }
      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = Vec::new();
         while out.len() < self.0 {
            let Some(item) = seq.next_element::<T>()? else {
               return Ok(out);
            };
            out.push(item);
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }
   d.deserialize_any(BoundedVisitor(cap, std::marker::PhantomData))
}

fn deserialize_ready_guilds<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Vec<GuildPayload>, D::Error> {
   deserialize_bounded_vec(d, MAX_READY_GUILDS)
}

fn deserialize_ready_dms<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ChannelPayload>, D::Error> {
   deserialize_bounded_vec(d, MAX_READY_DMS)
}

fn deserialize_ready_users<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<UserPayload>, D::Error> {
   deserialize_bounded_vec(d, MAX_READY_USERS)
}

fn deserialize_recipients<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<UserPayload>, D::Error> {
   deserialize_bounded_vec(d, MAX_RECIPIENTS)
}

fn clean_hash(raw: Option<&str>) -> Option<String> {
   raw.and_then(validate_asset_hash).map(str::to_owned)
}

fn insert_bounded<K, V>(
   map: &mut HashMap<K, V>,
   order: &mut VecDeque<K>,
   cap: usize,
   key: K,
   val: V,
) where
   K: Eq + std::hash::Hash + Clone,
{
   if !map.contains_key(&key) {
      while order.len() >= cap {
         let Some(oldest) = order.pop_front() else {
            break;
         };
         map.remove(&oldest);
      }
      order.push_back(key.clone());
   }
   map.insert(key, val);
}

/// Bounded caches storing sanitized Discord asset hashes by entity ID.
#[derive(Debug, Default)]
pub(crate) struct AssetCache {
   users:         HashMap<String, UserAssets>,
   user_order:    VecDeque<String>,
   members:       HashMap<(String, String), MemberAssets>,
   member_order:  VecDeque<(String, String)>,
   guilds:        HashMap<String, GuildAssets>,
   guild_order:   VecDeque<String>,
   channels:      HashMap<String, ChannelAssets>,
   channel_order: VecDeque<String>,
   /// The server in which the profile of somebody was opened last, for
   /// everybody whose profile has been read.
   profiles:      HashMap<String, Option<String>>,
   profile_order: VecDeque<String>,
}

impl AssetCache {
   pub(crate) fn merge_user(
      &mut self,
      id: &str,
      avatar: Option<&str>,
      banner: Option<&str>,
      decoration: Option<&str>,
   ) {
      let Some(uid) = validate_snowflake(id) else {
         return;
      };
      let av = clean_hash(avatar);
      let bn = clean_hash(banner);
      let dec = clean_hash(decoration);
      if av.is_none() && bn.is_none() && dec.is_none() {
         return;
      }
      let mut next = self.users.get(uid).cloned().unwrap_or_default();
      if av.is_some() {
         next.avatar = av;
      }
      if bn.is_some() {
         next.banner = bn;
      }
      if dec.is_some() {
         next.avatar_decoration = dec;
      }
      insert_bounded(
         &mut self.users,
         &mut self.user_order,
         MAX_USERS,
         uid.to_owned(),
         next,
      );
   }

   pub(crate) fn record_user_payload(&mut self, user: &UserPayload, extra_banner: Option<&str>) {
      let Some(uid) = user.id.as_deref() else {
         return;
      };
      let dec = user
         .avatar_decoration_data
         .as_ref()
         .and_then(|d| d.asset.as_deref());
      let banner = user.banner.as_deref().or(extra_banner);
      self.merge_user(uid, user.avatar.as_deref(), banner, dec);
   }

   pub(crate) fn merge_member(
      &mut self,
      guild_id: &str,
      user_id: &str,
      avatar: Option<&str>,
      banner: Option<&str>,
   ) {
      let (Some(gid), Some(uid)) = (validate_snowflake(guild_id), validate_snowflake(user_id))
      else {
         return;
      };
      let av = clean_hash(avatar);
      let bn = clean_hash(banner);
      if av.is_none() && bn.is_none() {
         return;
      }
      let key = (gid.to_owned(), uid.to_owned());
      let mut next = self.members.get(&key).cloned().unwrap_or_default();
      if av.is_some() {
         next.avatar = av;
      }
      if bn.is_some() {
         next.banner = bn;
      }
      insert_bounded(
         &mut self.members,
         &mut self.member_order,
         MAX_MEMBERS,
         key,
         next,
      );
   }

   pub(crate) fn record_guild_payload(&mut self, guild: &GuildPayload) {
      if guild.unavailable == Some(true) {
         return;
      }
      let props = guild.properties.as_ref();
      let Some(gid) = guild
         .id
         .as_deref()
         .or_else(|| props.and_then(|p| p.id.as_deref()))
         .and_then(validate_snowflake)
      else {
         return;
      };
      let icon = clean_hash(
         props
            .and_then(|p| p.icon.as_deref())
            .or(guild.icon.as_deref()),
      );
      let banner = clean_hash(
         props
            .and_then(|p| p.banner.as_deref())
            .or(guild.banner.as_deref()),
      );
      if icon.is_none() && banner.is_none() {
         return;
      }
      let mut next = self.guilds.get(gid).cloned().unwrap_or_default();
      if icon.is_some() {
         next.icon = icon;
      }
      if banner.is_some() {
         next.banner = banner;
      }
      insert_bounded(
         &mut self.guilds,
         &mut self.guild_order,
         MAX_GUILDS,
         gid.to_owned(),
         next,
      );
   }

   pub(crate) fn merge_guild(&mut self, id: &str, icon: Option<&str>, banner: Option<&str>) {
      let Some(gid) = validate_snowflake(id) else {
         return;
      };
      let ic = clean_hash(icon);
      let bn = clean_hash(banner);
      if ic.is_none() && bn.is_none() {
         return;
      }
      let mut next = self.guilds.get(gid).cloned().unwrap_or_default();
      if ic.is_some() {
         next.icon = ic;
      }
      if bn.is_some() {
         next.banner = bn;
      }
      insert_bounded(
         &mut self.guilds,
         &mut self.guild_order,
         MAX_GUILDS,
         gid.to_owned(),
         next,
      );
   }

   pub(crate) fn merge_channel(&mut self, id: &str, icon: Option<&str>) {
      if let (Some(cid), Some(ic)) = (validate_snowflake(id), clean_hash(icon)) {
         insert_bounded(
            &mut self.channels,
            &mut self.channel_order,
            MAX_CHANNELS,
            cid.to_owned(),
            ChannelAssets { icon: Some(ic) },
         );
      }
   }

   pub(crate) fn record_channel_payload(&mut self, ch: &ChannelPayload) {
      if let Some(cid) = ch.id.as_deref() {
         self.merge_channel(cid, ch.icon.as_deref());
      }
      for recipient in &ch.recipients {
         self.record_user_payload(recipient, None);
      }
   }

   pub(crate) fn record_user_profile_rest(
      &mut self,
      ev_guild_id: Option<&str>,
      payload: &UserProfileRestPayload,
   ) {
      let user_banner = payload
         .user_profile
         .as_ref()
         .and_then(|p| p.banner.as_deref());
      let uid = payload.user.as_ref().and_then(|u| u.id.as_deref());
      if let Some(user) = payload.user.as_ref() {
         self.record_user_payload(user, user_banner);
      }
      if let (Some(gid), Some(uid)) = (ev_guild_id, uid) {
         let m_av = payload
            .guild_member
            .as_ref()
            .and_then(|m| m.avatar.as_deref());
         let m_bn = payload
            .guild_member_profile
            .as_ref()
            .and_then(|p| p.banner.as_deref())
            .or_else(|| {
               payload
                  .guild_member
                  .as_ref()
                  .and_then(|m| m.banner.as_deref())
            });
         self.merge_member(gid, uid, m_av, m_bn);
      }
      if let Some(valid_uid) = uid.and_then(validate_snowflake) {
         let valid_gid = ev_guild_id.and_then(validate_snowflake).map(str::to_owned);
         self.know_profile(valid_uid, valid_gid);
      }
   }

   pub(crate) fn know_profile(&mut self, user_id: &str, guild_id: Option<String>) {
      insert_bounded(
         &mut self.profiles,
         &mut self.profile_order,
         MAX_USERS,
         user_id.to_owned(),
         guild_id,
      );
   }

   pub(crate) fn knows_profile(&self, user_id: &str) -> bool {
      self.profiles.contains_key(user_id)
   }

   pub(crate) fn profile_guild(&self, user_id: &str) -> Option<&str> {
      self.profiles.get(user_id)?.as_deref()
   }

   pub(crate) fn user(&self, id: &str) -> Option<&UserAssets> {
      self.users.get(id)
   }

   pub(crate) fn member(&self, guild_id: &str, user_id: &str) -> Option<&MemberAssets> {
      self.members.get(&(guild_id.to_owned(), user_id.to_owned()))
   }

   pub(crate) fn unique_member_for_user(&self, user_id: &str) -> Option<(&str, &MemberAssets)> {
      let mut iter = self
         .members
         .iter()
         .filter(|((_, uid), _)| uid == user_id)
         .map(|((gid, _), assets)| (gid.as_str(), assets));
      let first = iter.next()?;
      iter.next().is_none().then_some(first)
   }

   pub(crate) fn guild(&self, id: &str) -> Option<&GuildAssets> {
      self.guilds.get(id)
   }

   pub(crate) fn channel(&self, id: &str) -> Option<&ChannelAssets> {
      self.channels.get(id)
   }

   pub(crate) fn clear(&mut self) {
      self.users.clear();
      self.user_order.clear();
      self.members.clear();
      self.member_order.clear();
      self.guilds.clear();
      self.guild_order.clear();
      self.channels.clear();
      self.channel_order.clear();
      self.profiles.clear();
      self.profile_order.clear();
   }

   #[cfg(test)]
   pub(crate) fn counts(&self) -> (usize, usize, usize, usize) {
      (
         self.users.len(),
         self.members.len(),
         self.guilds.len(),
         self.channels.len(),
      )
   }
}
