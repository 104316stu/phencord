use phencord_sdk::{
   CxV2,
   GatewayEvent,
   ImplementedHooks,
   PluginV2,
   SettingValue,
   testing::MockHostV2,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   MAX_GUILDS,
   MAX_GUILDS_PER_ITEM,
   MAX_VOICE_USERS_PER_GUILD,
   MemberCount,
   PANEL_ID,
};

fn gw(name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   }
}

/// What Phencord was told last.
fn told(host: &MockHostV2) -> Value {
   serde_json::from_str(&host.v1.panel_items[PANEL_ID].title).unwrap()
}

#[test]
fn the_manifest_asks_for_what_is_used() {
   let manifest = <MemberCount as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.id, "memberCount");
   assert!(manifest.needs_v2.is_empty());
   assert!(manifest.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   for event in ["READY", "GUILD_CREATE", "GUILD_MEMBER_LIST_UPDATE"] {
      assert!(manifest.gateway_events.iter().any(|name| name == event));
   }
}

#[test]
fn tells_the_settings() {
   let mut host = MockHostV2::for_plugin::<MemberCount>();
   let mut plugin = MemberCount::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).unwrap();
   assert_eq!(
      (&told(&host)["list"], &told(&host)["voice"]),
      (&json!(true), &json!(true))
   );
   host.v1.set_bool("voiceActivity", false);
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "voiceActivity",
      &SettingValue::Bool(false),
   );
   assert_eq!(told(&host)["voice"], json!(false));
   plugin.disable_v2(&mut CxV2::new(&mut host));
   assert!(host.v1.panel_items.is_empty());
}

#[test]
fn counts_voice_from_supplemental_and_online_from_the_member_list() {
   let mut host = MockHostV2::for_plugin::<MemberCount>();
   let mut plugin = MemberCount::default();
   let mut send = |plugin: &mut MemberCount, name: &str, payload: Value| {
      plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw(name, payload));
      told(&host)
   };
   let ready = json!({ "guilds": [
      { "id": "1", "properties": { "name": "Lab" }, "member_count": 100 },
   ] });
   let first = send(&mut plugin, "READY", ready.clone());
   assert_eq!(first["reset"], json!(true));
   assert_eq!(first["guilds"], json!([["1", null, 100, 0]]));

   let voice = json!({ "guilds": [{ "id": "1", "voice_states": [
      { "user_id": "7", "channel_id": "11" },
      { "user_id": "8", "channel_id": "11" },
   ] }] });
   let told = send(&mut plugin, "READY_SUPPLEMENTAL", voice);
   assert_eq!(told["reset"], json!(false));
   assert_eq!(told["guilds"], json!([["1", null, 100, 2]]));

   let list = json!({
      "guild_id": "1", "id": "everyone", "online_count": 37, "member_count": 120,
   });
   let told = send(&mut plugin, "GUILD_MEMBER_LIST_UPDATE", list);
   assert_eq!(told["guilds"], json!([["1", 37, 120, 2]]));

   // The list of one channel sets who is online, never who there is in all.
   let list = json!({
      "guild_id": "1", "id": "2441256", "online_count": 99, "member_count": 50,
      "groups": [
         { "id": "501", "count": 4 },
         { "id": "online", "count": 26 },
         { "id": "offline", "count": 20 },
      ],
   });
   let told = send(&mut plugin, "GUILD_MEMBER_LIST_UPDATE", list);
   assert_eq!(told["guilds"], json!([["1", 30, 120, 2]]));

   let left = json!({ "voice_states": [{ "guild_id": "1", "user_id": "8", "channel_id": null }] });
   let told = send(&mut plugin, "VOICE_STATE_UPDATE_BATCH", left);
   assert_eq!(told["guilds"], json!([["1", 30, 120, 1]]));

   // A new connection starts anew.
   let told = send(&mut plugin, "READY", ready);
   assert_eq!(told["reset"], json!(true));
   assert_eq!(told["guilds"], json!([["1", null, 100, 0]]));

   send(&mut plugin, "GUILD_DELETE", json!({ "id": "1" }));
   assert_eq!((plugin.guild_count(), plugin.total_voice_users()), (0, 0));
}

#[test]
fn says_nothing_when_nothing_changed() {
   let mut host = MockHostV2::for_plugin::<MemberCount>();
   let mut plugin = MemberCount::default();
   let ready = json!({ "guilds": [{ "id": "1", "member_count": 5 }] });
   plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("READY", ready));
   host.v1.panel_items.clear();
   let mute = json!({ "guild_id": "1", "user_id": "7", "channel_id": null });
   plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("VOICE_STATE_UPDATE", mute));
   let elsewhere = json!({ "guild_id": "2", "user_id": "7", "channel_id": "3" });
   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw("VOICE_STATE_UPDATE", elsewhere),
   );
   plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &GatewayEvent {
      name:            "MESSAGE_CREATE".to_owned(),
      payload_json:    "{not json".to_owned(),
      current_user_id: None,
   });
   assert!(host.v1.panel_items.is_empty());
}

#[test]
fn many_servers_fit_and_all_are_bounded() {
   let mut host = MockHostV2::for_plugin::<MemberCount>();
   let mut plugin = MemberCount::default();
   let guilds: Vec<Value> = (0..MAX_GUILDS as u64 + 25)
      .map(|i| {
         json!({
            "id": (1_400_000_000_000_000_000 + i).to_string(),
            "member_count": 1_234_567,
            "presences": [{ "status": "online", "extra": [1] }, { "status": "offline" }],
         })
      })
      .collect();
   plugin.on_gateway_event_v2(
      &mut CxV2::new(&mut host),
      &gw("READY", json!({ "guilds": guilds })),
   );
   assert_eq!(plugin.guild_count(), MAX_GUILDS);
   let last = told(&host);
   assert_eq!(last["reset"], json!(false), "only the first item resets");
   assert!((1..=MAX_GUILDS_PER_ITEM).contains(&last["guilds"].as_array().unwrap().len()));
   assert_eq!(
      last["guilds"][0][1],
      json!(1),
      "offline people do not count"
   );
   assert!(host.v1.panel_items[PANEL_ID].title.len() < 2_048);

   let guild = (1_400_000_000_000_000_000 + MAX_GUILDS as u64).to_string();
   for user in 0..MAX_VOICE_USERS_PER_GUILD + 10 {
      let joins = json!({ "guild_id": guild, "user_id": user.to_string(), "channel_id": "9" });
      plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw("VOICE_STATE_UPDATE", joins));
   }
   assert_eq!(plugin.total_voice_users(), MAX_VOICE_USERS_PER_GUILD);
}

#[test]
fn null_lists_are_empty() {
   let mut host = MockHostV2::for_plugin::<MemberCount>();
   let mut plugin = MemberCount::default();
   for (name, payload) in [
      ("READY", json!({ "guilds": null })),
      ("READY_SUPPLEMENTAL", json!({ "guilds": null })),
      ("VOICE_STATE_UPDATE_BATCH", json!({ "voice_states": null })),
   ] {
      plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw(name, payload));
   }
   assert_eq!(plugin.guild_count(), 0);
}

#[test]
fn knows_servers_that_discord_has_in_its_cache() {
   let mut host = MockHostV2::for_plugin::<MemberCount>();
   let mut plugin = MemberCount::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).unwrap();
   let mut send = |plugin: &mut MemberCount, name: &str, payload: Value| {
      plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw(name, payload));
      told(&host)
   };
   // Nothing about the server in `READY`, only its member list.
   send(&mut plugin, "READY", json!({ "guilds": [] }));
   let list = json!({
      "guild_id": "1", "id": "everyone", "online_count": 3, "member_count": 9,
   });
   let told = send(&mut plugin, "GUILD_MEMBER_LIST_UPDATE", list);
   assert_eq!(told["guilds"], json!([["1", 3, 9, 0]]));

   // The next start knows how many there are, and the list of a channel tells
   // who is online.
   let mut plugin = MemberCount::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).unwrap();
   let mut send = |plugin: &mut MemberCount, name: &str, payload: Value| {
      plugin.on_gateway_event_v2(&mut CxV2::new(&mut host), &gw(name, payload));
      self::told(&host)
   };
   let told = send(&mut plugin, "READY", json!({ "guilds": [] }));
   assert_eq!(told["guilds"], json!([["1", null, 9, 0]]));
   let list = json!({
      "guild_id": "1", "id": "77", "member_count": 4,
      "groups": [{ "id": "online", "count": 2 }, { "id": "offline", "count": 2 }],
   });
   let told = send(&mut plugin, "GUILD_MEMBER_LIST_UPDATE", list);
   assert_eq!(told["guilds"], json!([["1", 2, 9, 0]]));
}
