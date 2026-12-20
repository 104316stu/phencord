//! Data model, Store/Gateway converters, and bounded panel snapshot builder for
//! `serverInfo`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

pub(crate) use crate::decode::{
   GatewayGuildPayload,
   GuildDeletePayload,
   MAX_GUILDS,
   MAX_NAME_BYTES,
   ReadyGuildsPayload,
   StoreGuildJson,
   json_seq_len,
   parse_guild_id_list,
   truncate_utf8,
   validate_snowflake,
};
use crate::decode::{
   MAX_FEATURE_BYTES,
   MAX_FEATURES,
   MAX_LOCALE_BYTES,
};

const MAX_PANEL_JSON_BYTES: usize = 32 * 1024;
const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ServerInfoSummary {
   pub id:                 String,
   pub name:               String,
   pub owner_id:           Option<String>,
   pub created_at_ms:      Option<u64>,
   pub verification_level: &'static str,
   pub boost_tier:         u64,
   pub boost_count:        u64,
   pub member_count:       u64,
   pub channel_count:      usize,
   pub role_count:         usize,
   pub emoji_count:        usize,
   pub icon_url:           Option<String>,
   pub banner_url:         Option<String>,
   pub features:           Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ServerInfoExtra {
   pub owner_name:       Option<String>,
   pub joined_at_ms:     Option<u64>,
   pub preferred_locale: Option<String>,
}

pub fn snowflake_timestamp_ms(id: &str) -> Option<u64> {
   let raw: u64 = id.trim().parse().ok()?;
   Some((raw >> 22) + DISCORD_EPOCH_MS)
}

pub fn cdn_asset_url(kind: &str, guild_id: &str, hash: Option<&str>) -> Option<String> {
   let h = hash?.trim();
   if h.is_empty() || !h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
      return None;
   }
   let ext = if h.starts_with("a_") { "gif" } else { "png" };
   Some(format!(
      "https://cdn.discordapp.com/{kind}/{guild_id}/{h}.{ext}?size=1024"
   ))
}

fn verification_label(level: u64) -> &'static str {
   match level {
      1 => "Low",
      2 => "Medium",
      3 => "High",
      4 => "Highest",
      _ => "None",
   }
}

pub(crate) fn summary_from_gateway_guild(guild: &GatewayGuildPayload) -> Option<ServerInfoSummary> {
   if guild.unavailable == Some(true) {
      return None;
   }
   let props = guild.properties.as_ref();
   let id = validate_snowflake(
      guild
         .id
         .as_deref()
         .or_else(|| props.and_then(|p| p.id.as_deref()))?,
   )?
   .to_owned();
   let raw_name = props
      .and_then(|p| p.name.as_deref())
      .or(guild.name.as_deref())
      .unwrap_or("Unknown Server");
   let name = truncate_utf8(raw_name, MAX_NAME_BYTES).to_owned();
   let owner_id = props
      .and_then(|p| p.owner_id.as_deref())
      .or(guild.owner_id.as_deref())
      .and_then(validate_snowflake)
      .map(str::to_owned);
   let verification_level = verification_label(
      props
         .and_then(|p| p.verification_level)
         .or(guild.verification_level)
         .unwrap_or(0),
   );
   let boost_tier = props
      .and_then(|p| p.premium_tier)
      .or(guild.premium_tier)
      .unwrap_or(0);
   let boost_count = props
      .and_then(|p| p.premium_subscription_count)
      .or(guild.premium_subscription_count)
      .unwrap_or(0);
   let member_count = guild
      .member_count
      .or(guild.approximate_member_count)
      .or_else(|| props.and_then(|p| p.member_count))
      .or_else(|| props.and_then(|p| p.approximate_member_count))
      .unwrap_or(0);
   let icon = props
      .and_then(|p| p.icon.as_deref())
      .or(guild.icon.as_deref());
   let banner = props
      .and_then(|p| p.banner.as_deref())
      .or(guild.banner.as_deref());
   let features = match props.filter(|p| !p.features.is_empty()) {
      Some(p) => p.features.clone(),
      None => guild.features.clone(),
   };
   Some(ServerInfoSummary {
      created_at_ms: snowflake_timestamp_ms(&id),
      icon_url: cdn_asset_url("icons", &id, icon),
      banner_url: cdn_asset_url("banners", &id, banner),
      id,
      name,
      owner_id,
      verification_level,
      boost_tier,
      boost_count,
      member_count,
      channel_count: guild.channels,
      role_count: guild.roles,
      emoji_count: guild.emojis,
      features,
   })
}

pub fn extract_server_info(guild: &Value) -> Option<ServerInfoSummary> {
   let props = guild.get("properties").filter(|p| p.is_object());
   let prop_field = |key: &str| {
      props
         .and_then(|p| p.get(key))
         .filter(|v| !v.is_null())
         .or_else(|| guild.get(key))
   };
   let id = validate_snowflake(
      guild
         .get("id")
         .or_else(|| prop_field("id"))
         .and_then(Value::as_str)?,
   )?
   .to_owned();
   let name = truncate_utf8(
      prop_field("name")
         .and_then(Value::as_str)
         .unwrap_or("Unknown Server"),
      MAX_NAME_BYTES,
   )
   .to_owned();
   let owner_id = prop_field("owner_id")
      .and_then(Value::as_str)
      .and_then(validate_snowflake)
      .map(str::to_owned);
   let verification_level = verification_label(
      prop_field("verification_level")
         .and_then(Value::as_u64)
         .unwrap_or(0),
   );
   let boost_tier = prop_field("premium_tier")
      .and_then(Value::as_u64)
      .unwrap_or(0);
   let boost_count = prop_field("premium_subscription_count")
      .and_then(Value::as_u64)
      .unwrap_or(0);
   let member_count = guild
      .get("member_count")
      .or_else(|| guild.get("approximate_member_count"))
      .or_else(|| prop_field("member_count"))
      .or_else(|| prop_field("approximate_member_count"))
      .and_then(Value::as_u64)
      .unwrap_or(0);
   let features = prop_field("features")
      .and_then(Value::as_array)
      .map(|arr| {
         arr.iter()
            .filter_map(Value::as_str)
            .take(MAX_FEATURES)
            .map(|s| truncate_utf8(s, MAX_FEATURE_BYTES).to_owned())
            .collect()
      })
      .unwrap_or_default();
   Some(ServerInfoSummary {
      created_at_ms: snowflake_timestamp_ms(&id),
      icon_url: cdn_asset_url("icons", &id, prop_field("icon").and_then(Value::as_str)),
      banner_url: cdn_asset_url("banners", &id, prop_field("banner").and_then(Value::as_str)),
      id,
      name,
      owner_id,
      verification_level,
      boost_tier,
      boost_count,
      member_count,
      channel_count: guild
         .get("channels")
         .and_then(Value::as_array)
         .map_or(0, Vec::len),
      role_count: guild
         .get("roles")
         .and_then(Value::as_array)
         .map_or(0, Vec::len),
      emoji_count: guild
         .get("emojis")
         .and_then(Value::as_array)
         .map_or(0, Vec::len),
      features,
   })
}

pub(crate) fn summary_from_store_guild(
   guild: &StoreGuildJson,
   role_count: usize,
) -> Option<(ServerInfoSummary, ServerInfoExtra)> {
   let id = validate_snowflake(guild.id.as_deref()?)?.to_owned();
   let name = guild
      .name
      .as_deref()
      .filter(|s| !s.trim().is_empty())
      .map_or_else(
         || format!("Server {id}"),
         |s| truncate_utf8(s, MAX_NAME_BYTES).to_owned(),
      );
   let owner_id = guild
      .owner_id
      .as_deref()
      .and_then(validate_snowflake)
      .map(str::to_owned);
   let summary = ServerInfoSummary {
      id: id.clone(),
      name,
      owner_id,
      created_at_ms: snowflake_timestamp_ms(&id),
      verification_level: "None",
      boost_tier: guild.premium_tier.unwrap_or(0),
      boost_count: 0,
      member_count: guild.member_count.unwrap_or(0),
      channel_count: guild.channel_count,
      role_count,
      emoji_count: 0,
      icon_url: cdn_asset_url("icons", &id, guild.icon.as_deref()),
      banner_url: cdn_asset_url("banners", &id, guild.banner.as_deref()),
      features: Vec::new(),
   };
   let extra = ServerInfoExtra {
      owner_name:       None,
      joined_at_ms:     guild.joined_at_ms,
      preferred_locale: guild
         .preferred_locale
         .as_deref()
         .filter(|s| !s.trim().is_empty())
         .map(|s| truncate_utf8(s, MAX_LOCALE_BYTES).to_owned()),
   };
   Some((summary, extra))
}

pub fn format_server_info_toast(summary: &ServerInfoSummary) -> String {
   format!(
      "{} — {} members, {} channels, {} roles, Boost Tier {}",
      summary.name,
      summary.member_count,
      summary.channel_count,
      summary.role_count,
      summary.boost_tier
   )
}

#[derive(Serialize)]
struct PanelSnapshotRef<'a> {
   selected_guild_id: Option<&'a str>,
   guilds:            &'a [&'a ServerInfoSummary],
   extras:            &'a BTreeMap<&'a str, &'a ServerInfoExtra>,
}

pub(crate) fn build_panel_snapshot_json(
   guilds: &BTreeMap<String, ServerInfoSummary>,
   selected: Option<&str>,
   extras: &BTreeMap<String, ServerInfoExtra>,
) -> Option<String> {
   let mut sorted: Vec<&ServerInfoSummary> = guilds.values().collect();
   sorted.sort_by(|a, b| {
      let a_sel = selected == Some(a.id.as_str());
      let b_sel = selected == Some(b.id.as_str());
      b_sel
         .cmp(&a_sel)
         .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
         .then_with(|| a.id.cmp(&b.id))
   });
   let full_extras: BTreeMap<&str, &ServerInfoExtra> =
      extras.iter().map(|(k, v)| (k.as_str(), v)).collect();
   if let Ok(full) = serde_json::to_string(&PanelSnapshotRef {
      selected_guild_id: selected,
      guilds:            &sorted,
      extras:            &full_extras,
   }) {
      if full.len() <= MAX_PANEL_JSON_BYTES {
         return Some(full);
      }
   }
   if sorted.is_empty() {
      return serde_json::to_string(&PanelSnapshotRef {
         selected_guild_id: selected,
         guilds:            &[],
         extras:            &BTreeMap::new(),
      })
      .ok();
   }
   let mut compact_extras = BTreeMap::new();
   if let Some(sel) = selected {
      if let Some(extra) = extras.get(sel) {
         compact_extras.insert(sel, extra);
      }
   }
   let mut limit = sorted.len().min(16);
   while limit >= 1 {
      if let Ok(s) = serde_json::to_string(&PanelSnapshotRef {
         selected_guild_id: selected,
         guilds:            &sorted[..limit],
         extras:            &compact_extras,
      }) {
         if s.len() <= MAX_PANEL_JSON_BYTES {
            return Some(s);
         }
      }
      if limit == 1 {
         break;
      }
      limit /= 2;
   }
   let mut slim = sorted[0].clone();
   slim.features.clear();
   let slim_slice = [&slim];
   if let Ok(s) = serde_json::to_string(&PanelSnapshotRef {
      selected_guild_id: selected.or(Some(slim.id.as_str())),
      guilds:            &slim_slice,
      extras:            &compact_extras,
   }) {
      if s.len() <= MAX_PANEL_JSON_BYTES {
         return Some(s);
      }
   }
   slim.icon_url = None;
   slim.banner_url = None;
   let minimal_slice = [&slim];
   serde_json::to_string(&PanelSnapshotRef {
      selected_guild_id: selected.or(Some(slim.id.as_str())),
      guilds:            &minimal_slice,
      extras:            &BTreeMap::new(),
   })
   .ok()
   .filter(|s| s.len() <= MAX_PANEL_JSON_BYTES)
}
