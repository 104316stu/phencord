use phencord_sdk::{
   Grant,
   GrantV2,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use super::*;

const GUILD: &str = "100000000000000001";
const CHANNEL: &str = "300000000000000001";
const USER: &str = "200000000000000001";
const OTHER: &str = "200000000000000002";

type Harness = TestHarnessV2<BiggerStreamPreview>;

fn send(h: &mut Harness, name: &str, payload: &Value) {
   h.dispatch_gateway(&GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   });
}

fn menu(user: &str) -> MenuTarget {
   MenuTarget {
      kind:       MenuKind::User,
      guild_id:   None,
      channel_id: None,
      message_id: None,
      user_id:    Some(user.to_owned()),
      role_id:    None,
      query_text: None,
      url:        None,
   }
}

/// The stream shown after a click, if there is something to click.
fn click(h: &mut Harness, user: &str) -> Option<String> {
   h.host_mut().v1.panel_items.clear();
   let rows = h.dispatch_build_menu_items(&menu(user));
   let row = rows.first()?;
   assert_eq!((rows.len(), row.label.as_str()), (1, "View Stream Preview"));
   h.dispatch_menu_click(&row.item_id, &menu(user));
   Some(h.host().v1.panel_items[PANEL_ID].title.clone())
}

fn state(user: &str, streams: bool) -> Value {
   json!({ "user_id": user, "channel_id": CHANNEL, "self_stream": streams })
}

#[test]
fn manifest_matches_the_original() {
   let m = BiggerStreamPreview::manifest_v2();
   assert_eq!(m.base.id, "biggerStreamPreview");
   assert_eq!(m.base.name, "BiggerStreamPreview");
   assert_eq!(m.base.tags, ["Media", "Appearance"]);
   assert_eq!(m.base.needs, [Grant::Gateway, Grant::UiSurface]);
   assert_eq!(m.needs_v2, [
      GrantV2::ContextMenus,
      GrantV2::DiscordRestRead
   ]);
   assert!(m.base.settings.is_empty() && !m.base.default_enabled);
}

#[test]
fn only_who_streams_has_a_preview() {
   let mut h = Harness::new();
   h.enable().expect("enable");
   let key = format!("guild:{GUILD}:{CHANNEL}:{USER}");
   send(
      &mut h,
      "READY_SUPPLEMENTAL",
      &json!({ "guilds": [
         { "id": GUILD, "voice_states": [state(USER, true), state(OTHER, false)] },
         { "id": "5", "voice_states": null },
      ] }),
   );
   assert_eq!(click(&mut h, USER), Some(key.clone()));
   assert_eq!(click(&mut h, OTHER), None);

   let mut stops = state(USER, false);
   stops["guild_id"] = json!(GUILD);
   send(&mut h, "VOICE_STATE_UPDATE", &stops);
   assert_eq!(click(&mut h, USER), None);
   let batch = json!({ "guild_id": GUILD, "voice_states": [state(USER, true)] });
   send(&mut h, "VOICE_STATE_UPDATE_BATCH", &batch);
   assert_eq!(click(&mut h, USER), Some(key.clone()));
   let left = json!({ "user_id": USER, "channel_id": null, "self_stream": true });
   send(&mut h, "VOICE_STATE_UPDATE", &left);
   assert_eq!(click(&mut h, USER), None);

   let server = json!({ "id": GUILD, "voice_states": [state(USER, true)] });
   send(&mut h, "GUILD_CREATE", &server);
   let away = json!({ "id": GUILD, "unavailable": true });
   send(&mut h, "GUILD_DELETE", &away);
   assert_eq!(click(&mut h, USER), Some(key));
   send(&mut h, "GUILD_DELETE", &json!({ "id": GUILD }));
   assert_eq!(click(&mut h, USER), None);
}

#[test]
fn a_call_has_no_server() {
   let mut h = Harness::new();
   h.enable().expect("enable");
   let states = json!([{ "user_id": USER, "self_stream": true }]);
   let call = json!({ "channel_id": CHANNEL, "voice_states": states });
   send(&mut h, "CALL_CREATE", &call);
   assert_eq!(click(&mut h, USER), Some(format!("call:{CHANNEL}:{USER}")));
   send(&mut h, "GUILD_DELETE", &json!({ "id": GUILD }));
   assert!(click(&mut h, USER).is_some());
   send(&mut h, "CALL_DELETE", &json!({ "channel_id": CHANNEL }));
   assert_eq!(click(&mut h, USER), None);
   h.disable();
   assert!(h.host().menu_contributors.is_empty());
}
