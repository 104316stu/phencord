//! Additional tests for `typingIndicator`: `rail-dm-*`, `rail-guild`, scoped
//! targets, and full clear.

use phencord_sdk::{
   Cx,
   CxV2,
   Plugin,
   PluginV2,
   SettingValue,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
};
use serde_json::json;

use super::{
   MockUiHost,
   ev,
};
use crate::{
   TypingIndicator,
   TypingIndicatorMode,
   TypingIndicatorSettings,
};

#[test]
fn scopes_channel_list_instead_of_global_el_and_handles_rail_guild_and_rail_dm() {
   let mut host = MockUiHost {
      unix_ms: 50_000,
      ..Default::default()
   };
   let mut p = TypingIndicator::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert!(
      !host
         .ui_targets
         .contains(&UiTarget::Leaf(UiLeafTarget::Id("el".to_owned())))
   );
   assert!(
      host
         .ui_targets
         .contains(&UiTarget::Within(UiLeafTarget::IdOrAutomation(
            "channel-list-box".to_owned()
         )))
   );

   let gid = 110_000_000_000_000_010u64;
   let ch1 = 120_000_000_000_000_011u64;
   let ch2 = 120_000_000_000_000_012u64;
   let dm = 170_000_000_000_000_013u64;
   let alice = 100_000_000_000_000_021u64;
   let bob = 100_000_000_000_000_022u64;

   p.handle_gateway_event(
        &mut CxV2::new(&mut host),
        &ev("TYPING_START", json!({ "guild_id": gid.to_string(), "channel_id": ch1.to_string(), "user_id": alice.to_string() })),
    );
   p.handle_gateway_event(
        &mut CxV2::new(&mut host),
        &ev("TYPING_START", json!({ "guild_id": gid.to_string(), "channel_id": ch2.to_string(), "user_id": alice.to_string() })),
    );
   p.handle_gateway_event(
        &mut CxV2::new(&mut host),
        &ev("TYPING_START", json!({ "guild_id": gid.to_string(), "channel_id": ch2.to_string(), "user_id": bob.to_string() })),
    );
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "TYPING_START",
         json!({ "channel_id": dm.to_string(), "user_id": bob.to_string() }),
      ),
   );

   host
      .settings
      .insert("indicatorMode".into(), SettingValue::String("2".to_owned()));
   p.on_setting_changed(
      &mut Cx::new(&mut host),
      "indicatorMode",
      &SettingValue::String("2".to_owned()),
   );
   assert!(
      host
         .css
         .as_deref()
         .unwrap()
         .contains("dots { display: none")
   );

   // Guild rail icon counts unique typers across channels (alice + bob = 2) and
   // registers view.
   let guild_view = 99_001u64;
   let guild_ops = p.on_ui(&mut CxV2::new(&mut host), &UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 4,
      id_name:            Some("rail-guild".to_owned()),
      id_number:          Some(gid),
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            Some(guild_view),
      nearest_id:         None,
      ancestors:          vec![],
   });
   match guild_ops.as_slice() {
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec)))] => {
         assert_eq!(spec.text, "•2");
      },
      other => panic!("unexpected guild_ops: {other:?}"),
   }

   // DM rail icon parses `rail-dm-<channel>-<suffix>` cleanly.
   let dm_ops = p.on_ui(&mut CxV2::new(&mut host), &UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 5,
      id_name:            None,
      id_number:          None,
      automation_id:      Some(format!("rail-dm-{dm}-badge")),
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            Some(99_002),
      nearest_id:         None,
      ancestors:          vec![],
   });
   match dm_ops.as_slice() {
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec)))] => {
         assert_eq!(spec.text, "•1");
      },
      other => panic!("unexpected dm_ops: {other:?}"),
   }

   // New typing in guild notifies tracked guild_view too.
   host.notified_views.clear();
   p.handle_gateway_event(
        &mut CxV2::new(&mut host),
        &ev("TYPING_START", json!({ "guild_id": gid.to_string(), "channel_id": ch1.to_string(), "user_id": bob.to_string() })),
    );
   assert!(host.notified_views.contains(&guild_view));

   // Disable clears all caches including channel names, muted sets, blocked
   // sets, and current_channel.
   p.record_current_channel(ch1);
   p.apply_disable(&mut CxV2::new(&mut host));
   let def = TypingIndicatorSettings {
      include_current_channel: false,
      include_muted_channels:  false,
      include_ignored_users:   false,
      include_blocked_users:   false,
      indicator_mode:          "3".to_owned(),
   };
   assert_eq!(
      TypingIndicatorMode::from_setting(&def.indicator_mode),
      TypingIndicatorMode::DotsAndAvatars
   );
   assert_eq!(p.cache.visible_guild_typer_count(gid, 50_000, &def), 0);
   assert!(p.cache.tracked_guild_view_for_channel(ch1).is_none());
}
