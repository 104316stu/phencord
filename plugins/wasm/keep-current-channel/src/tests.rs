//! Unit tests ported from native `keepCurrentChannel` tests.

#[path = "tests_extra.rs"] mod tests_extra;

use std::collections::BTreeMap;

use phencord_sdk::{
   CxV2,
   GatewayEvent,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   NarratorUtterance,
   NavRoute,
   NavigateStatus,
   PluginV2,
   SettingReader,
   ThemeToken,
   UiBadge,
   UiLeafTarget,
   UiMenuItem,
   UiNodeSnapshot,
   UiPanelItem,
   UiTarget,
};
use serde_json::json;

use crate::{
   KeepCurrentChannel,
   store,
};

const LAB_GUILD: u64 = 120_000_000_000_000_001;
const UNAVAIL_GUILD: u64 = 120_000_000_000_000_002;
const GONE_GUILD: u64 = 999_000_000_000_000_999;
const LAB_GENERAL: u64 = 130_000_000_000_000_002;
const LAB_LINKS: u64 = 130_000_000_000_000_003;
const LAB_MEDIA_DELETED: u64 = 130_000_000_000_000_004;
const LAB_THREAD: u64 = 130_000_000_000_000_005;
const UNAVAIL_CH: u64 = 130_000_000_000_000_021;
const DM_ALICE: u64 = 170_000_000_000_000_001;
const DM_GONE: u64 = 170_000_000_000_000_099;
const ACCT_ME: &str = "110000000000000001";
const ACCT_OTHER: &str = "110000000000000002";

#[derive(Default)]
struct MockNavHost {
   mono_ms:          u64,
   unix_ms:          u64,
   current_user_id:  Option<String>,
   own_accounts:     Vec<&'static str>,
   store:            BTreeMap<String, String>,
   ui_targets:       Vec<UiTarget>,
   navigations:      Vec<NavRoute>,
   visible_requests: u64,
   no_answers:       bool,
   cancelled:        Vec<u64>,
}

impl SettingReader for MockNavHost {
   fn get_bool(&self, _: &str) -> Option<bool> {
      None
   }
   fn get_string(&self, _: &str) -> Option<String> {
      None
   }
   fn get_number(&self, _: &str) -> Option<f64> {
      None
   }
}

impl HostApi for MockNavHost {
   fn log(&mut self, _: LogLevel, _: &str) {}
   fn now_ms(&mut self) -> Result<u64, HostError> {
      Ok(self.mono_ms)
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      Ok(self.unix_ms)
   }
   fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> {
      Ok(self.store.get(key).cloned())
   }
   fn store_set(&mut self, key: &str, value: &str) -> Result<(), HostError> {
      self.store.insert(key.to_owned(), value.to_owned());
      Ok(())
   }
   fn store_remove(&mut self, key: &str) -> Result<(), HostError> {
      self.store.remove(key);
      Ok(())
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      self.store.clear();
      Ok(())
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(self.current_user_id.clone())
   }
   fn is_own_account(&mut self, id: &str) -> Result<bool, HostError> {
      Ok(self.own_accounts.contains(&id))
   }
   fn is_foreign_user(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn emit_local_notice(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_call_idle_policy(&mut self, _: bool, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn set_notification_volume_scale(&mut self, _: Option<f32>) -> Result<(), HostError> {
      Ok(())
   }
   fn set_volume_boost(&mut self, _: Option<f64>) -> Result<(), HostError> {
      Ok(())
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      Ok(None)
   }
   fn request_streamer_mode(&mut self, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_speak(&mut self, _: &NarratorUtterance) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn show_toast(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_badge(&mut self, _: &UiBadge) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_badge(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_panel_item(&mut self, _: &UiPanelItem) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_panel_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn register_menu_item(&mut self, _: &UiMenuItem) -> Result<(), HostError> {
      Ok(())
   }
   fn unregister_menu_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_css(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn set_semantic_tokens(&mut self, _: &[ThemeToken]) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      Ok(())
   }
}

impl HostApiV2 for MockNavHost {
   fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
      self.ui_targets = targets.to_vec();
      Ok(())
   }

   fn navigate(&mut self, route: &NavRoute) -> Result<NavigateStatus, HostError> {
      self.navigations.push(route.clone());
      Ok(NavigateStatus::Navigated)
   }

   fn request_visible_channel(&mut self) -> Result<u64, HostError> {
      if self.no_answers {
         return Err(HostError::Unavailable);
      }
      self.visible_requests += 1;
      Ok(self.visible_requests)
   }

   fn cancel_request(&mut self, req_id: u64) -> Result<(), HostError> {
      self.cancelled.push(req_id);
      Ok(())
   }
}

fn ev(name: &str, payload: serde_json::Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   }
}

fn sample_ready(user_id: &str) -> serde_json::Value {
   json!({
       "user": { "id": user_id },
       "guilds": [{
           "id": LAB_GUILD.to_string(),
           "channels": [
               { "id": LAB_GENERAL.to_string() },
               { "id": LAB_LINKS.to_string() }
           ],
           "threads": [{ "id": LAB_THREAD.to_string() }]
       }],
       "private_channels": [{ "id": DM_ALICE.to_string() }]
   })
}

fn header_node(automation_only: bool) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            (!automation_only).then(|| "channel-header".to_owned()),
      id_number:          None,
      automation_id:      automation_only.then(|| "channel-header".to_owned()),
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![],
   }
}

#[test]
fn manifest_declares_v2_grants_events_and_id_or_automation_target() {
   let m = KeepCurrentChannel::manifest_v2();
   assert_eq!(m.base.id, "keepCurrentChannel");
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.needs, vec![
      Grant::LocalStore,
      Grant::Gateway,
      Grant::Time
   ]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout, GrantV2::Navigation]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));

   let mut host = MockNavHost::default();
   let mut plugin = KeepCurrentChannel::default();
   let mut cx = CxV2::new(&mut host);
   plugin.apply_enable(&mut cx).unwrap();
   assert_eq!(host.ui_targets, vec![UiTarget::Leaf(
      UiLeafTarget::IdOrAutomation("channel-header".to_owned())
   )]);
}

#[test]
fn restores_ready_channel_thread_dm_and_drops_deleted_or_gone() {
   let mut host = MockNavHost {
      unix_ms: 100_000,
      ..Default::default()
   };
   let mut p = KeepCurrentChannel::default();
   let ready = ev("READY", sample_ready(ACCT_ME));

   // 1. Saved guild channel in READY -> navigates once.
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   p.record_channel(
      Some(ACCT_ME),
      Some(&LAB_GUILD.to_string()),
      &LAB_LINKS.to_string(),
      10_000,
   );
   p.handle_gateway_event(&mut CxV2::new(&mut host), &ready);
   assert_eq!(host.navigations, vec![NavRoute::GuildChannel(
      LAB_GUILD.to_string(),
      LAB_LINKS.to_string()
   )]);
   assert!(p.is_guild_seen(LAB_GUILD));

   // 2. Saved thread in READY guild -> restores cleanly.
   host.navigations.clear();
   p.last_restored_user_id = 0;
   p.record_channel(
      Some(ACCT_ME),
      Some(&LAB_GUILD.to_string()),
      &LAB_THREAD.to_string(),
      15_000,
   );
   p.handle_gateway_event(&mut CxV2::new(&mut host), &ready);
   assert_eq!(host.navigations, vec![NavRoute::GuildChannel(
      LAB_GUILD.to_string(),
      LAB_THREAD.to_string()
   )]);

   // 3. Deleted channel in seen guild -> refused & dropped.
   host.navigations.clear();
   p.last_restored_user_id = 0;
   p.record_channel(
      Some(ACCT_ME),
      Some(&LAB_GUILD.to_string()),
      &LAB_MEDIA_DELETED.to_string(),
      20_000,
   );
   p.handle_gateway_event(&mut CxV2::new(&mut host), &ready);
   assert!(host.navigations.is_empty());
   assert!(p.restore_channel(Some(ACCT_ME)).is_none());

   // 4. Gone guild -> refused & dropped.
   p.last_restored_user_id = 0;
   p.record_channel(
      Some(ACCT_ME),
      Some(&GONE_GUILD.to_string()),
      &LAB_LINKS.to_string(),
      25_000,
   );
   p.handle_gateway_event(&mut CxV2::new(&mut host), &ready);
   assert!(host.navigations.is_empty());
   assert!(!p.is_guild_seen(GONE_GUILD));
   assert!(p.restore_channel(Some(ACCT_ME)).is_none());

   // 5. Missing DM -> refused & dropped.
   p.last_restored_user_id = 0;
   p.record_channel(Some(ACCT_ME), None, &DM_GONE.to_string(), 30_000);
   p.handle_gateway_event(&mut CxV2::new(&mut host), &ready);
   assert!(host.navigations.is_empty());
   assert!(p.restore_channel(Some(ACCT_ME)).is_none());

   // 6. Present DM -> restores DmChannel.
   p.last_restored_user_id = 0;
   p.record_channel(Some(ACCT_ME), None, &DM_ALICE.to_string(), 35_000);
   p.handle_gateway_event(&mut CxV2::new(&mut host), &ready);
   assert_eq!(host.navigations, vec![NavRoute::DmChannel(
      DM_ALICE.to_string()
   )]);

   p.apply_disable(&mut CxV2::new(&mut host));
   assert!(host.ui_targets.is_empty());
}

#[test]
fn mid_session_enable_never_saves_unknown_guild_as_dm() {
   let mut host = MockNavHost {
      unix_ms: 50_000,
      ..Default::default()
   };
   let mut p = KeepCurrentChannel::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "CHANNEL_CREATE",
         json!({ "id": UNAVAIL_CH.to_string(), "guild_id": UNAVAIL_GUILD.to_string() }),
      ),
   );
   let _ = p.on_ui(&mut CxV2::new(&mut host), &header_node(false));
   assert_eq!(host.visible_requests, 0);
   p.record_observed_channel(&mut CxV2::new(&mut host), UNAVAIL_CH);
   assert!(p.restore_channel(None).is_none());

   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev("READY", sample_ready(ACCT_ME)),
   );
   p.record_observed_channel(&mut CxV2::new(&mut host), UNAVAIL_CH);
   assert!(p.restore_channel(None).is_none());

   p.last_restored_user_id = 0;
   p.record_channel(Some(ACCT_ME), None, &LAB_LINKS.to_string(), 40_000);
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev("READY", sample_ready(ACCT_ME)),
   );
   assert!(host.navigations.is_empty());
}

#[test]
fn restores_once_per_account_and_skips_reidentify() {
   let mut host = MockNavHost {
      unix_ms: 50_000,
      ..Default::default()
   };
   let mut p = KeepCurrentChannel::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   p.record_channel(
      Some(ACCT_ME),
      Some(&LAB_GUILD.to_string()),
      &LAB_LINKS.to_string(),
      10_000,
   );
   p.record_channel(Some(ACCT_OTHER), None, &DM_ALICE.to_string(), 11_000);

   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev("READY", sample_ready(ACCT_ME)),
   );
   assert_eq!(host.navigations.len(), 1);
   host.navigations.clear();

   // Same account re-identify skips restore.
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev("READY", sample_ready(ACCT_ME)),
   );
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev("READY", sample_ready(ACCT_ME)),
   );
   assert!(host.navigations.is_empty());

   // Account switch restores switched account's saved DM.
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev("READY", sample_ready(ACCT_OTHER)),
   );
   assert_eq!(host.navigations, vec![NavRoute::DmChannel(
      DM_ALICE.to_string()
   )]);
   host.navigations.clear();

   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev("READY", sample_ready(ACCT_OTHER)),
   );
   assert!(host.navigations.is_empty());
}

#[test]
fn late_ready_moves_nobody_who_opened_a_channel() {
   let saved_route = || NavRoute::GuildChannel(LAB_GUILD.to_string(), LAB_LINKS.to_string());
   // The plugin comes up while Discord is logged in already.
   let ready = |host: &mut MockNavHost, account| {
      host.current_user_id = Some(ACCT_ME.to_owned());
      let mut p = KeepCurrentChannel::default();
      p.apply_enable(&mut CxV2::new(host)).unwrap();
      p.record_channel(
         Some(account),
         Some(&LAB_GUILD.to_string()),
         &LAB_LINKS.to_string(),
         10_000,
      );
      p.handle_gateway_event(&mut CxV2::new(host), &ev("READY", sample_ready(account)));
      p
   };

   for (open, navigations) in [
      (Some(LAB_GENERAL.to_string()), vec![]),
      (None, vec![saved_route()]),
   ] {
      let mut host = MockNavHost::default();
      let mut p = ready(&mut host, ACCT_ME);
      assert!(host.navigations.is_empty(), "asks first");
      p.on_visible_channel(&mut CxV2::new(&mut host), 1, open.as_deref());
      assert_eq!(host.navigations, navigations);
      // It is over with this answer.
      p.on_visible_channel(&mut CxV2::new(&mut host), 1, None);
      assert_eq!(host.navigations, navigations);
   }

   // Nobody can have opened a channel of an account that comes later.
   let mut host = MockNavHost::default();
   ready(&mut host, ACCT_OTHER);
   assert_eq!(host.navigations, vec![saved_route()]);

   // Discord does not tell which channel is open.
   let mut host = MockNavHost {
      no_answers: true,
      ..Default::default()
   };
   ready(&mut host, ACCT_ME);
   assert_eq!(host.navigations, vec![saved_route()]);

   let mut host = MockNavHost::default();
   let mut p = ready(&mut host, ACCT_ME);
   p.apply_disable(&mut CxV2::new(&mut host));
   assert_eq!(host.cancelled, [1]);
}

#[test]
fn late_ready_of_two_accounts_moves_nobody_and_forgets_no_channel() {
   let saved = json!({
       "by_account": {
           ACCT_ME: {
               "guild_id": LAB_GUILD.to_string(),
               "channel_id": LAB_LINKS.to_string(),
               "saved_at_ms": 1
           },
           ACCT_OTHER: { "channel_id": DM_ALICE.to_string(), "saved_at_ms": 2 }
       }
   });
   let both = vec![ACCT_ME, ACCT_OTHER];
   let alice = || vec![NavRoute::DmChannel(DM_ALICE.to_string())];
   for (own_accounts, open, asks_for_both, navigations) in [
      (both.clone(), Some(LAB_GENERAL.to_string()), true, vec![]),
      (both, None, true, alice()),
      // The other one logs in before the answer for the first one is there.
      (vec![ACCT_ME], None, false, alice()),
   ] {
      // `current_user_id` names the account that logged in first.
      let mut host = MockNavHost {
         current_user_id: Some(ACCT_ME.to_owned()),
         own_accounts,
         ..Default::default()
      };
      host
         .store
         .insert(store::STORE_KEY.to_owned(), saved.to_string());
      let mut p = KeepCurrentChannel::default();
      p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
      let other_server = json!({
          "user": { "id": ACCT_OTHER },
          "private_channels": [{ "id": DM_ALICE.to_string() }]
      });
      for ready in [sample_ready(ACCT_ME), other_server] {
         p.handle_gateway_event(&mut CxV2::new(&mut host), &ev("READY", ready));
      }
      assert_eq!(host.navigations.is_empty(), asks_for_both);
      for req_id in [1, 2] {
         p.on_visible_channel(&mut CxV2::new(&mut host), req_id, open.as_deref());
      }
      assert_eq!(host.navigations, navigations);
      for account in [ACCT_ME, ACCT_OTHER] {
         assert!(p.restore_channel(Some(account)).is_some());
      }
   }
}

#[test]
fn late_ready_of_an_account_without_a_channel_moves_nobody() {
   // Channels are saved for the account that logged in first. The other one
   // falls back to the last of them, here in a server both are in.
   let mut first = KeepCurrentChannel::default();
   first.record_channel(
      Some(ACCT_ME),
      Some(&LAB_GUILD.to_string()),
      &LAB_LINKS.to_string(),
      1,
   );
   let saved = first.persisted.serialize_bounded().unwrap();
   let saved_route = || NavRoute::GuildChannel(LAB_GUILD.to_string(), LAB_LINKS.to_string());
   let start = |own_accounts: Vec<&'static str>, logins: &[&str]| {
      let mut host = MockNavHost {
         current_user_id: own_accounts.first().map(|&id| id.to_owned()),
         own_accounts,
         ..Default::default()
      };
      host
         .store
         .insert(store::STORE_KEY.to_owned(), saved.clone());
      let mut p = KeepCurrentChannel::default();
      p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
      for account in logins {
         p.handle_gateway_event(
            &mut CxV2::new(&mut host),
            &ev("READY", sample_ready(account)),
         );
      }
      (p, host)
   };

   for (open, navigations) in [
      (Some(LAB_GENERAL.to_string()), vec![]),
      (None, vec![saved_route()]),
   ] {
      let both = [ACCT_ME, ACCT_OTHER];
      let (mut p, mut host) = start(both.to_vec(), &both);
      assert!(host.navigations.is_empty(), "asks for both");
      for req_id in [1, 2] {
         p.on_visible_channel(&mut CxV2::new(&mut host), req_id, open.as_deref());
      }
      assert_eq!(host.navigations, navigations);
   }

   // Nobody was logged in when the plugin came up, so there is nothing to ask.
   let (_, host) = start(vec![], &[ACCT_OTHER]);
   assert_eq!(host.navigations, [saved_route()]);
}

#[test]
fn defers_unavailable_guild_until_guild_create_and_checks_channel() {
   let mut host = MockNavHost {
      unix_ms: 50_000,
      ..Default::default()
   };
   let mut p = KeepCurrentChannel::default();
   let ready_unavail = ev(
      "READY",
      json!({
          "user": { "id": ACCT_ME },
          "guilds": [
              { "id": LAB_GUILD.to_string(), "channels": [{ "id": LAB_LINKS.to_string() }] },
              { "id": UNAVAIL_GUILD.to_string(), "unavailable": true }
          ],
          "private_channels": []
      }),
   );

   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   p.record_channel(
      Some(ACCT_ME),
      Some(&UNAVAIL_GUILD.to_string()),
      &UNAVAIL_CH.to_string(),
      10_000,
   );
   p.handle_gateway_event(&mut CxV2::new(&mut host), &ready_unavail);
   assert!(!p.is_guild_seen(UNAVAIL_GUILD));
   assert!(host.navigations.is_empty());

   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "GUILD_CREATE",
         json!({ "id": UNAVAIL_GUILD.to_string(), "channels": [{ "id": UNAVAIL_CH.to_string() }] }),
      ),
   );
   assert!(p.is_guild_seen(UNAVAIL_GUILD));
   assert_eq!(host.navigations, vec![NavRoute::GuildChannel(
      UNAVAIL_GUILD.to_string(),
      UNAVAIL_CH.to_string()
   )]);

   // GUILD_CREATE missing saved channel refuses & drops.
   host.navigations.clear();
   p.last_restored_user_id = 0;
   p.record_channel(
      Some(ACCT_ME),
      Some(&UNAVAIL_GUILD.to_string()),
      &LAB_MEDIA_DELETED.to_string(),
      20_000,
   );
   p.handle_gateway_event(&mut CxV2::new(&mut host), &ready_unavail);
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "GUILD_CREATE",
         json!({ "id": UNAVAIL_GUILD.to_string(), "channels": [{ "id": UNAVAIL_CH.to_string() }] }),
      ),
   );
   assert!(host.navigations.is_empty());
   assert!(p.restore_channel(Some(ACCT_ME)).is_none());
}

#[test]
fn guards_startup_window_debounces_header_poll_and_handles_guild_delete() {
   let mut host = MockNavHost {
      unix_ms: 1_000,
      ..Default::default()
   };
   let mut saved = store::KeepCurrentChannelPersisted::default();
   saved.record_location(
      Some(ACCT_ME),
      Some(&LAB_GUILD.to_string()),
      &LAB_LINKS.to_string(),
      900,
      false,
   );
   host.store.insert(
      store::STORE_KEY.to_owned(),
      serde_json::to_string(&saved).unwrap(),
   );

   let mut p = KeepCurrentChannel::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert!(p.runtime.awaiting_ready_since_ms.is_some());

   // Pre-READY observation must not clobber saved LAB_LINKS.
   p.runtime.channel_map_ready = true;
   p.runtime
      .channel_to_guild
      .insert(LAB_GENERAL, Some(LAB_GUILD));
   p.record_observed_channel(&mut CxV2::new(&mut host), LAB_GENERAL);
   assert_eq!(
      p.restore_channel(None).unwrap().channel_id,
      LAB_LINKS.to_string()
   );

   // READY restores LAB_LINKS and arms restore_guard.
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev("READY", sample_ready(ACCT_ME)),
   );
   assert_eq!(host.navigations.len(), 1);
   p.record_observed_channel(&mut CxV2::new(&mut host), LAB_GENERAL);
   assert_eq!(
      p.restore_channel(None).unwrap().channel_id,
      LAB_LINKS.to_string()
   );

   // Observing target clears restore_guard; header poll matches automation_id
   // and debounces.
   p.record_observed_channel(&mut CxV2::new(&mut host), LAB_LINKS);
   let _ = p.on_ui(&mut CxV2::new(&mut host), &header_node(true));
   let _ = p.on_ui(&mut CxV2::new(&mut host), &header_node(true));
   assert_eq!(host.visible_requests, 1);

   // Delivering visible channel updates persisted DM location.
   p.on_visible_channel(&mut CxV2::new(&mut host), 1, Some(&DM_ALICE.to_string()));
   let dm_saved = p.restore_channel(None).unwrap();
   assert_eq!(dm_saved.channel_id, DM_ALICE.to_string());
   assert_eq!(dm_saved.guild_id, None);
   assert!(host.store.contains_key(store::STORE_KEY));

   // Unavailable GUILD_DELETE keeps guild; permanent removes it.
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "GUILD_DELETE",
         json!({ "id": LAB_GUILD.to_string(), "unavailable": true }),
      ),
   );
   assert!(p.is_guild_seen(LAB_GUILD));
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev("GUILD_DELETE", json!({ "id": LAB_GUILD.to_string() })),
   );
   assert!(!p.is_guild_seen(LAB_GUILD));

   // Disable clears cache.
   p.apply_disable(&mut CxV2::new(&mut host));
   assert!(p.restore_channel(Some(ACCT_ME)).is_none());
}
