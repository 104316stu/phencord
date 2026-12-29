use phencord_sdk::{
   ChordKey,
   Grant,
   GrantV2,
   ImplementedHooks,
   KeyChord,
   KeyModifiers,
   KeybindEvent,
   SettingValue,
   UiActionEvent,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};

use super::*;

const OWLS: u64 = 100_000_000_000_000_001;
const GARDEN: u64 = 100_000_000_000_000_002;
const OWLS_ID: &str = "100000000000000001";
const GARDEN_ID: &str = "100000000000000002";

fn node(name: &str, number: Option<u64>, matched: u16) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: matched,
      id_name:            Some(name.to_owned()),
      id_number:          number,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

/// Lays out the channel list of `guild` as Discord does in every frame while
/// that server is open, and returns whether the list came out hidden.
fn open_server(h: &mut TestHarnessV2<ChannelListCollapse>, guild: u64) -> bool {
   let ops = h.dispatch_ui(&node(CHANNEL_LIST_BOX_ID, Some(guild), TARGET_CHANNEL_LIST));
   assert!(ops.is_empty() || ops == [UiOp::Hide], "{ops:?}");
   !ops.is_empty()
}

/// The lists that Discord shows in place of the channel list of a server.
const OTHER_LISTS: [(&str, u16); 3] = [
   (DM_LIST_BOX_ID, TARGET_DM_LIST),
   (FAVORITES_LIST_BOX_ID, TARGET_FAVORITES_LIST),
   (DISCOVER_NAV_ID, TARGET_DISCOVER_NAV),
];

fn open_list(h: &mut TestHarnessV2<ChannelListCollapse>, (id, target): (&str, u16)) {
   assert!(h.dispatch_ui(&node(id, None, target)).is_empty());
}

fn open_dms(h: &mut TestHarnessV2<ChannelListCollapse>) {
   open_list(h, OTHER_LISTS[0]);
}

fn header_ops(h: &mut TestHarnessV2<ChannelListCollapse>) -> Vec<UiOp> {
   h.dispatch_ui(&node(CHANNEL_HEADER_ID, None, TARGET_HEADER))
}

/// Whether the channel list of the open server hides itself. There is none
/// when another list is open.
fn list_hidden(h: &mut TestHarnessV2<ChannelListCollapse>) -> bool {
   let open = h.plugin().active_guild().map(|id| id.parse().unwrap());
   open.is_some_and(|guild| open_server(h, guild))
}

fn resize_handle_hidden(h: &mut TestHarnessV2<ChannelListCollapse>) -> bool {
   h.dispatch_ui(&node(CHANNEL_SIDEBAR_ID, None, TARGET_CHANNEL_SIDEBAR)) == vec![UiOp::Hide]
}

fn user_panels_hidden(h: &mut TestHarnessV2<ChannelListCollapse>) -> bool {
   h.dispatch_ui(&node(USER_PANELS_HOST_ID, None, TARGET_USER_PANELS_HOST)) == vec![UiOp::Hide]
}

/// The whole column is hidden, the host gives it no width.
fn assert_host_collapsed(h: &mut TestHarnessV2<ChannelListCollapse>) {
   assert!(h.host().sidebar_collapsed);
   assert!(user_panels_hidden(h));
   assert!(resize_handle_hidden(h));
   assert!(!list_hidden(h));
}

/// Only the list is hidden, everything around it stays.
fn assert_only_the_list_hidden(h: &mut TestHarnessV2<ChannelListCollapse>) {
   assert!(!h.host().sidebar_collapsed);
   assert!(!user_panels_hidden(h));
   assert!(!resize_handle_hidden(h));
   assert!(list_hidden(h));
}

fn assert_fully_open(h: &mut TestHarnessV2<ChannelListCollapse>) {
   assert!(!h.host().sidebar_collapsed);
   assert!(!user_panels_hidden(h));
   assert!(!resize_handle_hidden(h));
   assert!(!list_hidden(h));
}

fn toggle_action() -> UiActionEvent {
   UiActionEvent {
      action_id:    ACTION_TOGGLE.to_owned(),
      target_id:    None,
      payload_json: None,
   }
}

fn button_tooltip(ops: &[UiOp]) -> Option<String> {
   match ops {
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(button)))] => {
         Some(button.tooltip.clone().unwrap_or_default())
      },
      _ => None,
   }
}

#[test]
fn manifest_matches_catalog() {
   let m = ChannelListCollapse::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "channelListCollapse");
   assert_eq!(m.base.name, "ChannelListCollapse");
   assert_eq!(m.base.authors, vec!["GekkeTovie"]);
   assert_eq!(m.base.tags, vec!["Appearance", "Servers", "Shortcuts"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![Grant::LocalStore, Grant::UiSurface]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout, GrantV2::Keybind]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::UI_LAYOUT | ImplementedHooks::UI_ACTION | ImplementedHooks::KEYBIND
   );
   assert_eq!(collapse_targets(), vec![
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation(CHANNEL_HEADER_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(CHANNEL_LIST_BOX_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(DM_LIST_BOX_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(FAVORITES_LIST_BOX_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(DISCOVER_NAV_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(CHANNEL_SIDEBAR_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(USER_PANELS_HOST_ID.to_owned())),
   ]);
   // Inside a hidden parent the channel list would not be laid out, and the
   // plugin would never hear of the server that was opened next.
   for parent in ["sidebar-nav", "channels"] {
      assert!(
         !collapse_targets()
            .iter()
            .any(|t| matches!(t, UiTarget::Leaf(UiLeafTarget::Id(id)) if id == parent)),
         "{parent}"
      );
   }
}

#[test]
fn enable_registers_targets_keybind_and_probes_host_hooks() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.enable().unwrap();
   assert_eq!(h.host().ui_targets, collapse_targets());
   assert_eq!(h.host().keybinds, vec![KeyChord {
      key:       ChordKey::Backspace,
      modifiers: KeyModifiers::CTRL | KeyModifiers::SHIFT,
   },]);
   // `apply_enable` must probe the host with `set_sidebar_collapsed(false)` so
   // hook availability is known before any click.
   assert_eq!(h.host().sidebar_collapse_calls, vec![false]);
   assert!(!h.host().sidebar_collapsed);

   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(h.host().keybinds.is_empty());
   assert!(!h.host().sidebar_collapsed);
}

#[test]
fn the_button_collapses_and_opens_the_channel_list_of_one_server() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.enable().unwrap();
   open_server(&mut h, OWLS);

   // Open: button offers to hide, nothing is hidden yet.
   assert_eq!(
      button_tooltip(&header_ops(&mut h)),
      Some("Hide channel list".to_owned())
   );
   assert_fully_open(&mut h);

   h.dispatch_ui_action(&toggle_action());
   assert_eq!(
      button_tooltip(&header_ops(&mut h)),
      Some("Show channel list".to_owned())
   );
   assert_host_collapsed(&mut h);

   // The other server keeps its own list open.
   open_server(&mut h, GARDEN);
   assert_fully_open(&mut h);
   assert_eq!(
      button_tooltip(&header_ops(&mut h)),
      Some("Hide channel list".to_owned())
   );

   // Going back to the first server shows it collapsed again.
   open_server(&mut h, OWLS);
   assert_host_collapsed(&mut h);

   // A second click opens it again.
   h.dispatch_ui_action(&toggle_action());
   assert_fully_open(&mut h);
}

/// The button in the header may be laid out before the list that tells which
/// server is open. A server that stays open must not ask for frame after frame.
#[test]
fn only_a_switch_asks_for_another_frame() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.enable().unwrap();
   let mut before = h.host().v1.refresh_requests;
   for (server, is_switch) in [
      (Some(OWLS), true),
      (Some(OWLS), false),
      (Some(GARDEN), true),
      (None, true),
      (None, false),
      (Some(GARDEN), true),
   ] {
      match server {
         Some(guild) => assert!(!open_server(&mut h, guild)),
         None => open_dms(&mut h),
      }
      let now = h.host().v1.refresh_requests;
      assert_eq!(now > before, is_switch, "{server:?}");
      before = now;
   }
}

#[test]
fn switching_from_a_collapsed_server_to_an_open_one_and_back_updates_active_guild() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.enable().unwrap();

   // Collapse server A (`OWLS`).
   open_server(&mut h, OWLS);
   h.dispatch_ui_action(&toggle_action());
   assert_host_collapsed(&mut h);
   assert_eq!(h.plugin().active_guild(), Some(OWLS_ID));

   open_server(&mut h, GARDEN);
   assert_eq!(h.plugin().active_guild(), Some(GARDEN_ID));
   assert_fully_open(&mut h);
   assert_eq!(
      button_tooltip(&header_ops(&mut h)),
      Some("Hide channel list".to_owned())
   );

   // Toggling on server B must change server B's memory and leave server A
   // collapsed.
   h.dispatch_ui_action(&toggle_action());
   assert!(h.plugin().is_collapsed(GARDEN_ID));
   assert!(h.plugin().is_collapsed(OWLS_ID));
   assert_host_collapsed(&mut h);

   // Open server B again, then switch back to server A: A must still be
   // collapsed and B must stay open.
   h.dispatch_ui_action(&toggle_action());
   assert!(!h.plugin().is_collapsed(GARDEN_ID));
   assert!(h.plugin().is_collapsed(OWLS_ID));
   assert_fully_open(&mut h);

   open_server(&mut h, OWLS);
   assert_eq!(h.plugin().active_guild(), Some(OWLS_ID));
   assert_host_collapsed(&mut h);
   assert_eq!(
      button_tooltip(&header_ops(&mut h)),
      Some("Show channel list".to_owned())
   );

   // Switching from collapsed server A to DMs opens the column, and returning
   // to A collapses it again.
   open_dms(&mut h);
   assert_eq!(h.plugin().active_guild(), None);
   assert_fully_open(&mut h);

   open_server(&mut h, OWLS);
   assert_eq!(h.plugin().active_guild(), Some(OWLS_ID));
   assert_host_collapsed(&mut h);
}

#[test]
fn the_shortcut_toggles_and_other_keys_do_not() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.enable().unwrap();
   open_server(&mut h, GARDEN);

   h.dispatch_keybind(&KeybindEvent {
      chord:         KeyChord {
         key:       ChordKey::F8,
         modifiers: KeyModifiers::EMPTY,
      },
      gesture_token: 1,
   });
   assert_fully_open(&mut h);

   let chord = chord_for("ctrl-shift-backspace").unwrap();
   h.dispatch_keybind(&KeybindEvent {
      chord,
      gesture_token: 2,
   });
   assert_host_collapsed(&mut h);
   h.dispatch_keybind(&KeybindEvent {
      chord,
      gesture_token: 3,
   });
   assert_fully_open(&mut h);
}

#[test]
fn only_the_list_of_a_server_is_collapsed() {
   for list in OTHER_LISTS {
      let mut h = TestHarnessV2::<ChannelListCollapse>::new();
      h.enable().unwrap();
      open_server(&mut h, OWLS);
      h.dispatch_ui_action(&toggle_action());
      assert_host_collapsed(&mut h);

      open_list(&mut h, list);
      assert_fully_open(&mut h);
      assert!(header_ops(&mut h).is_empty(), "{list:?}");
      // Neither the button nor the shortcut reach the server that was open
      // before.
      h.dispatch_ui_action(&toggle_action());
      h.dispatch_keybind(&KeybindEvent {
         chord:         chord_for("ctrl-shift-backspace").unwrap(),
         gesture_token: 1,
      });
      assert_fully_open(&mut h);
      assert!(h.plugin().is_collapsed(OWLS_ID), "{list:?}");
      open_server(&mut h, OWLS);
      assert_host_collapsed(&mut h);
   }
}

#[test]
fn the_button_can_be_hidden_in_the_settings() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.enable().unwrap();
   open_server(&mut h, OWLS);
   h.set_setting("showButton", SettingValue::Bool(false));
   assert!(header_ops(&mut h).is_empty());
   // The shortcut still works.
   h.dispatch_ui_action(&toggle_action());
   assert_host_collapsed(&mut h);
}

/// Goes from a hidden server to an open one, to direct messages and back.
fn switch_with_only_the_list_hidden(h: &mut TestHarnessV2<ChannelListCollapse>) {
   open_server(h, OWLS);
   h.dispatch_ui_action(&toggle_action());
   assert_only_the_list_hidden(h);

   assert!(!open_server(h, GARDEN), "hidden on a server that is open");
   assert_eq!(h.plugin().active_guild(), Some(GARDEN_ID));
   assert_fully_open(h);
   assert_eq!(
      button_tooltip(&header_ops(h)),
      Some("Hide channel list".to_owned())
   );

   // Hidden from the first frame on, without the list flashing up.
   assert!(open_server(h, OWLS), "drawn on a server that is hidden");
   assert_only_the_list_hidden(h);
   open_dms(h);
   assert_fully_open(h);
   assert!(open_server(h, OWLS));
   h.dispatch_ui_action(&toggle_action());
   assert_fully_open(h);
}

#[test]
fn the_channel_list_alone_can_be_collapsed() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.set_setting(
      "collapseTarget",
      SettingValue::String("channels".to_owned()),
   );
   h.enable().unwrap();
   switch_with_only_the_list_hidden(&mut h);
   assert!(h.host().sidebar_collapse_calls.is_empty(), "needs no hooks");
}

#[test]
fn without_host_collapse_only_the_channel_list_hides_and_servers_still_switch() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.host_mut().sidebar_collapse_unavailable = true;
   h.enable().unwrap();
   assert_eq!(h.host().sidebar_collapse_calls, vec![false]);
   switch_with_only_the_list_hidden(&mut h);
}

#[test]
fn the_whole_column_hides_as_soon_as_the_host_can() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.host_mut().sidebar_collapse_unavailable = true;
   h.enable().unwrap();
   open_server(&mut h, OWLS);
   h.dispatch_ui_action(&toggle_action());
   assert_only_the_list_hidden(&mut h);

   h.host_mut().sidebar_collapse_unavailable = false;
   assert!(!open_server(&mut h, OWLS));
   assert_host_collapsed(&mut h);
   // Nothing is left to ask for in the frames after that.
   let calls = h.host().sidebar_collapse_calls.len();
   open_server(&mut h, OWLS);
   assert_eq!(h.host().sidebar_collapse_calls.len(), calls);
}

#[test]
fn another_choice_of_what_to_collapse_applies_to_a_hidden_list() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.enable().unwrap();
   open_server(&mut h, OWLS);
   h.dispatch_ui_action(&toggle_action());
   assert_host_collapsed(&mut h);
   h.set_setting(
      "collapseTarget",
      SettingValue::String("channels".to_owned()),
   );
   assert_only_the_list_hidden(&mut h);
   h.set_setting("collapseTarget", SettingValue::String("sidebar".to_owned()));
   assert_host_collapsed(&mut h);
}

#[test]
fn a_list_without_a_server_id_is_left_alone() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.enable().unwrap();
   h.set_setting(
      "collapseTarget",
      SettingValue::String("channels".to_owned()),
   );
   open_server(&mut h, OWLS);
   h.dispatch_ui_action(&toggle_action());
   for number in [None, Some(7)] {
      let list = node(CHANNEL_LIST_BOX_ID, number, TARGET_CHANNEL_LIST);
      assert!(h.dispatch_ui(&list).is_empty(), "{number:?}");
      assert_eq!(h.plugin().active_guild(), Some(OWLS_ID));
   }
}

#[test]
fn disable_releases_active_host_collapse() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.enable().unwrap();
   open_server(&mut h, OWLS);
   h.dispatch_ui_action(&toggle_action());
   assert_host_collapsed(&mut h);

   h.disable();
   assert!(!h.host().sidebar_collapsed);
   assert_eq!(h.host().sidebar_collapse_calls, vec![false, true, false]);
}

#[test]
fn the_shortcut_can_be_changed_or_turned_off() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.enable().unwrap();
   open_server(&mut h, OWLS);

   h.set_setting("shortcut", SettingValue::String("f8".to_owned()));
   assert_eq!(h.host().keybinds, vec![KeyChord {
      key:       ChordKey::F8,
      modifiers: KeyModifiers::EMPTY,
   },]);

   h.set_setting("shortcut", SettingValue::String("off".to_owned()));
   assert!(h.host().keybinds.is_empty());
   h.dispatch_keybind(&KeybindEvent {
      chord:         KeyChord {
         key:       ChordKey::F8,
         modifiers: KeyModifiers::EMPTY,
      },
      gesture_token: 1,
   });
   assert_fully_open(&mut h);
}

#[test]
fn the_choice_survives_a_restart_per_server() {
   let mut h = TestHarnessV2::<ChannelListCollapse>::new();
   h.enable().unwrap();
   open_server(&mut h, OWLS);
   h.dispatch_ui_action(&toggle_action());
   open_server(&mut h, GARDEN);
   h.dispatch_ui_action(&toggle_action());
   h.dispatch_ui_action(&toggle_action());
   let stored = h.host().v1.store.get(STORE_KEY).cloned().unwrap();
   assert_eq!(parse_store(&stored), BTreeSet::from([OWLS_ID.to_owned()]));
   assert_eq!(stored, OWLS_ID);
   h.disable();

   // A new session with the same store opens OWLS collapsed.
   let mut again = TestHarnessV2::<ChannelListCollapse>::new();
   again
      .host_mut()
      .v1
      .store
      .insert(STORE_KEY.to_owned(), stored);
   again.enable().unwrap();
   open_server(&mut again, OWLS);
   assert_host_collapsed(&mut again);
   open_server(&mut again, GARDEN);
   assert_fully_open(&mut again);
}

#[test]
fn the_store_keeps_only_server_ids_and_is_bounded() {
   assert_eq!(
      parse_store("100000000000000001, nope, 123, 100000000000000002,,100000000000000001"),
      BTreeSet::from([OWLS_ID.to_owned(), GARDEN_ID.to_owned()])
   );
   assert!(parse_store("").is_empty());
   let many = (0..MAX_COLLAPSED_GUILDS as u64 + 5)
      .map(|i| format!("{}", 10_000_000_000_000_000_u64 + i))
      .collect::<Vec<_>>()
      .join(",");
   assert_eq!(parse_store(&many).len(), MAX_COLLAPSED_GUILDS);
   let set = BTreeSet::from([OWLS_ID.to_owned()]);
   assert_eq!(parse_store(&serialize_store(&set)), set);
}
