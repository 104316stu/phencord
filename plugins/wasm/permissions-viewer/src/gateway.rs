//! Gateway event dispatcher for `permissionsViewer`.

#![forbid(unsafe_code)]

use phencord_sdk::GatewayEvent;

use crate::{
   parse::{
      ChannelPayload,
      GuildDeletePayload,
      GuildPayload,
      MemberListUpdatePayload,
      MemberPayload,
      ReadyPayload,
      RoleDeletePayload,
      RoleEventPayload,
   },
   state::PermissionsStore,
};

pub(crate) fn apply_gateway_event(store: &mut PermissionsStore, event: &GatewayEvent) {
   // Filter event.name strictly BEFORE deserializing any JSON payload.
   match event.name.as_str() {
      "READY" => {
         if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
            store.clear();
            let mut merged_iter = ready.merged_members.into_iter();
            for guild_opt in ready.guilds {
               let merged = merged_iter.next().unwrap_or_default();
               let Some(guild) = guild_opt else {
                  continue;
               };
               let gid = guild.id.clone().filter(|s| !s.is_empty());
               store.ingest_guild(guild);
               if let Some(gid) = gid {
                  for member in merged {
                     store.upsert_member(&gid, member);
                  }
               }
            }
         }
      },
      "GUILD_CREATE" | "GUILD_UPDATE" => {
         if let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) {
            store.ingest_guild(guild);
         }
      },
      "GUILD_DELETE" => {
         if let Ok(del) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json) {
            if del.unavailable != Some(true) {
               if let Some(gid) = del.id.as_deref() {
                  store.remove_guild(gid);
               }
            }
         }
      },
      "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
         if let Ok(ev) = serde_json::from_str::<RoleEventPayload>(&event.payload_json) {
            if let (Some(gid), Some(role)) = (ev.guild_id.as_deref(), ev.role) {
               store.upsert_role(gid, role);
            }
         }
      },
      "GUILD_ROLE_DELETE" => {
         if let Ok(ev) = serde_json::from_str::<RoleDeletePayload>(&event.payload_json) {
            if let (Some(gid), Some(rid)) = (ev.guild_id.as_deref(), ev.role_id.as_deref()) {
               store.remove_role(gid, rid);
            }
         }
      },
      "GUILD_MEMBER_UPDATE" => {
         if let Ok(member) = serde_json::from_str::<MemberPayload>(&event.payload_json) {
            if let Some(gid) = member.guild_id.clone() {
               store.upsert_member(&gid, member);
            }
         }
      },
      "GUILD_MEMBER_LIST_UPDATE" => {
         if let Ok(ev) = serde_json::from_str::<MemberListUpdatePayload>(&event.payload_json) {
            if let Some(gid) = ev.guild_id.as_deref().filter(|s| !s.is_empty()) {
               for op in ev.ops {
                  if let Some(member) = op.item.and_then(|i| i.member) {
                     store.upsert_member(gid, member);
                  }
                  for item in op.items {
                     if let Some(member) = item.member {
                        store.upsert_member(gid, member);
                     }
                  }
               }
            }
         }
      },
      "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
         if let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) {
            store.upsert_channel(None, ch);
         }
      },
      "CHANNEL_DELETE" => {
         if let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) {
            if let Some(cid) = ch.id.as_deref() {
               store.remove_channel(cid);
            }
         }
      },
      _ => {},
   }
}
