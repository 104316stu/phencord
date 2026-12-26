use phencord_sdk::testing::TestHarnessV2;
use serde_json::Value;

use super::{
   pins::{
      MAX_CATEGORIES,
      MAX_PINS,
   },
   *,
};

const ME: u64 = 100_000_000_000_000_001;
const OTHER_ACCOUNT: u64 = 100_000_000_000_000_002;
const FRIEND: u64 = 200_000_000_000_000_001;
const DM_FRIEND: u64 = 300_000_000_000_000_001;
const DM_OTHER: u64 = 300_000_000_000_000_002;
const GROUP_DM: u64 = 300_000_000_000_000_003;
const NEW_DM: u64 = 300_000_000_000_000_004;
const SERVER_CHANNEL: u64 = 400_000_000_000_000_001;

type H = TestHarnessV2<PinDms>;

fn hear(h: &mut H, name: &str, payload_json: String) {
   h.dispatch_gateway(&GatewayEvent {
      name: name.to_owned(),
      payload_json,
      current_user_id: None,
   });
}

fn sign_in(h: &mut H, me: u64) {
   hear(
      h,
      "READY",
      format!(
         r#"{{"user":{{"id":"{me}"}},"private_channels":[
         {{"id":"{DM_FRIEND}","type":1,"recipient_ids":["{FRIEND}"]}},
         {{"id":"{DM_OTHER}","type":1,"recipients":[{{"id":"200000000000000002"}}]}},
         {{"id":"{GROUP_DM}","type":3,"recipient_ids":["{FRIEND}"]}}]}}"#
      ),
   );
}

fn text(h: &mut H, key: &str, value: &str) {
   h.set_setting(key, SettingValue::String(value.to_owned()));
}

fn started(categories: &str) -> H {
   let mut h = H::new();
   text(&mut h, "categories", categories);
   h.enable().unwrap();
   sign_in(&mut h, ME);
   h
}

fn on(kind: MenuKind) -> MenuTarget {
   MenuTarget {
      kind,
      guild_id: None,
      channel_id: None,
      message_id: None,
      user_id: None,
      role_id: None,
      query_text: None,
      url: None,
   }
}

fn row(channel: u64) -> MenuTarget {
   MenuTarget {
      channel_id: Some(channel.to_string()),
      ..on(MenuKind::User)
   }
}

fn labels(h: &mut H, target: &MenuTarget) -> Vec<String> {
   let items = h.dispatch_build_menu_items(target);
   items.into_iter().map(|item| item.label).collect()
}

fn click(h: &mut H, target: &MenuTarget, label: &str) {
   let items = h.dispatch_build_menu_items(target);
   let item = items.iter().find(|item| item.label == label);
   h.dispatch_menu_click(&item.unwrap().item_id, target);
}

fn order(h: &H) -> Value {
   serde_json::from_str(&h.host().panel_snapshots[ORDER_PANEL]).unwrap()
}

/// Every category with its pins, as Phencord is told.
fn sections(h: &H) -> Vec<(String, Vec<u64>)> {
   let order = order(h);
   let categories = order["categories"].as_array().unwrap().iter();
   categories
      .map(|c| {
         let ids = c["channels"].as_array().unwrap().iter();
         let ids = ids
            .map(|id| id.as_str().unwrap().parse().unwrap())
            .collect();
         (c["name"].as_str().unwrap().to_owned(), ids)
      })
      .collect()
}

fn expect(h: &H, wanted: &[(&str, &[u64])]) {
   let wanted: Vec<_> = wanted
      .iter()
      .map(|(name, ids)| ((*name).to_owned(), ids.to_vec()))
      .collect();
   assert_eq!(sections(h), wanted);
}

#[test]
fn pins_and_unpins() {
   let mut h = started("");
   assert_eq!(labels(&mut h, &row(DM_FRIEND)), ["Pinned"]);
   click(&mut h, &row(DM_FRIEND), "Pinned");
   expect(&h, &[("Pinned", &[DM_FRIEND])]);
   assert_eq!(labels(&mut h, &row(DM_FRIEND)), ["Unpin DM"]);
   click(&mut h, &row(DM_FRIEND), "Unpin DM");
   expect(&h, &[("Pinned", &[])]);
}

#[test]
fn all_rows_are_in_one_submenu() {
   let mut h = started("Friends, Work");
   for pinned in [false, true] {
      let items = h.dispatch_build_menu_items(&row(DM_OTHER));
      for item in &items {
         let style = MenuRowStyle::decode(item.sublabel.as_deref());
         let parent = style.parent.unwrap();
         assert_eq!(
            (parent.id.as_str(), parent.label.as_str()),
            ("pin-dms-menu", "Pin DMs")
         );
         assert!(matches!(style.place, MenuRowPlace::Before(rows) if rows[0] == "close-dm"));
         assert_eq!(item.danger, pinned && item.label == "Unpin DM");
      }
      if !pinned {
         click(&mut h, &row(DM_OTHER), "Work");
      }
   }
}

#[test]
fn offers_every_category() {
   let mut h = started("Friends #5865f2, Work");
   assert_eq!(labels(&mut h, &row(DM_OTHER)), ["Friends", "Work"]);
   click(&mut h, &row(DM_OTHER), "Work");
   click(&mut h, &row(GROUP_DM), "Friends");
   expect(&h, &[("Friends", &[GROUP_DM]), ("Work", &[DM_OTHER])]);
   assert_eq!(order(&h)["categories"][0]["color"], 0x58_65F2);
   assert_eq!(order(&h)["categories"][1]["color"], Value::Null);
}

#[test]
fn moves_only_in_the_custom_order() {
   let mut h = started("");
   for channel in [DM_FRIEND, DM_OTHER, GROUP_DM] {
      click(&mut h, &row(channel), "Pinned");
   }
   assert_eq!(labels(&mut h, &row(DM_FRIEND)), ["Unpin DM", "Move Down"]);
   assert_eq!(labels(&mut h, &row(DM_OTHER)), [
      "Unpin DM",
      "Move Up",
      "Move Down"
   ]);
   assert_eq!(labels(&mut h, &row(GROUP_DM)), ["Unpin DM", "Move Up"]);
   click(&mut h, &row(GROUP_DM), "Move Up");
   click(&mut h, &row(DM_FRIEND), "Move Down");
   expect(&h, &[("Pinned", &[GROUP_DM, DM_FRIEND, DM_OTHER])]);
   assert_eq!(order(&h)["custom"], true);
   text(&mut h, "pinOrder", "recent");
   assert_eq!(order(&h)["custom"], false);
   assert_eq!(labels(&mut h, &row(DM_OTHER)), ["Unpin DM"]);
}

#[test]
fn needs_to_know_the_channel() {
   let mut h = started("");
   let mut target = on(MenuKind::User);
   target.user_id = Some(FRIEND.to_string());
   assert!(
      labels(&mut h, &target).is_empty(),
      "a menu that is not of a DM"
   );
   target.channel_id = Some(DM_FRIEND.to_string());
   assert_eq!(labels(&mut h, &target), ["Pinned"]);
   target.guild_id = Some("1".to_owned());
   assert!(labels(&mut h, &target).is_empty(), "not in a server");
}

#[test]
fn leaves_server_channels_alone() {
   let mut h = started("");
   let target = MenuTarget {
      channel_id: Some(SERVER_CHANNEL.to_string()),
      ..on(MenuKind::Channel)
   };
   assert!(labels(&mut h, &target).is_empty());
   hear(
      &mut h,
      "CHANNEL_CREATE",
      format!(r#"{{"id":"{SERVER_CHANNEL}","type":0,"guild_id":"1"}}"#),
   );
   assert!(labels(&mut h, &target).is_empty());
   h.dispatch_menu_click("pin-dms-to-0", &target);
   expect(&h, &[("Pinned", &[])]);
}

#[test]
fn knows_new_channels() {
   let mut h = started("");
   assert!(labels(&mut h, &row(NEW_DM)).is_empty());
   hear(
      &mut h,
      "CHANNEL_CREATE",
      format!(r#"{{"id":"{NEW_DM}","type":1,"recipients":[{{"id":"200000000000000004"}}]}}"#),
   );
   assert_eq!(labels(&mut h, &row(NEW_DM)), ["Pinned"]);
}

#[test]
fn does_nothing_before_it_knows_the_account() {
   let mut h = H::new();
   h.enable().unwrap();
   assert!(labels(&mut h, &row(DM_FRIEND)).is_empty());
   text(&mut h, "categories", "Friends");
   assert!(h.host().panel_snapshots.is_empty());
}

#[test]
fn remembers_every_account() {
   let mut h = started("");
   click(&mut h, &row(DM_FRIEND), "Pinned");
   sign_in(&mut h, OTHER_ACCOUNT);
   expect(&h, &[("Pinned", &[])]);
   click(&mut h, &row(DM_OTHER), "Pinned");
   sign_in(&mut h, ME);
   expect(&h, &[("Pinned", &[DM_FRIEND])]);
   h.disable();
   assert!(h.host().panel_snapshots.is_empty());
   assert!(h.host().menu_contributors.is_empty());

   let mut again = H::with_host(h.host().clone());
   again.enable().unwrap();
   sign_in(&mut again, OTHER_ACCOUNT);
   expect(&again, &[("Pinned", &[DM_OTHER])]);
}

#[test]
fn keeps_the_pins_while_a_name_is_typed() {
   let mut h = started("Friends, Work");
   click(&mut h, &row(DM_FRIEND), "Friends");
   click(&mut h, &row(DM_OTHER), "Work");
   for typed in ["", "B", "Best", "Best,", "Best, J", "Best, Job"] {
      text(&mut h, "categories", typed);
   }
   expect(&h, &[("Best", &[DM_FRIEND]), ("Job", &[DM_OTHER])]);
   text(&mut h, "categories", "Job, Best");
   expect(&h, &[("Job", &[DM_OTHER]), ("Best", &[DM_FRIEND])]);
}

#[test]
fn a_removed_category_unpins() {
   let mut h = started("Friends, Work");
   click(&mut h, &row(DM_OTHER), "Work");
   text(&mut h, "categories", "Friends");
   expect(&h, &[("Friends", &[])]);
   assert_eq!(labels(&mut h, &row(DM_OTHER)), ["Friends"]);
   text(&mut h, "categories", "Friends, New");
   expect(&h, &[("Friends", &[]), ("New", &[])]);
}

#[test]
fn follows_a_setting_changed_while_off() {
   let mut h = started("Friends, Work");
   click(&mut h, &row(DM_OTHER), "Work");
   h.disable();
   text(&mut h, "categories", "Work, Friends");
   h.enable().unwrap();
   sign_in(&mut h, ME);
   expect(&h, &[("Work", &[DM_OTHER]), ("Friends", &[])]);
}

#[test]
fn reads_names() {
   let one = |name: &str, color| (name.to_owned(), color);
   assert_eq!(parse_names(" , "), [one("Pinned", None)]);
   assert_eq!(parse_names("a, A,b#ffffff , c #12, d#zzzzzz"), [
      one("a", None),
      one("b", Some(0xFF_FFFF)),
      one("c #12", None),
      one("d#zzzzzz", None),
   ]);
   assert_eq!(parse_names(&"é".repeat(99))[0].0.chars().count(), 32);
   let many: Vec<String> = (0..99).map(|n| n.to_string()).collect();
   assert_eq!(parse_names(&many.join(",")).len(), MAX_CATEGORIES);
}

#[test]
fn fits_what_phencord_takes() {
   let mut pins = Pins::default();
   pins.set_names(parse_names("a"));
   for id in 0..2 * MAX_PINS as u64 {
      pins.pin(10_000_000_000_000_000_000 + id, 0);
   }
   assert_eq!(pins.categories[0].channels.len(), MAX_PINS);
   assert!(serde_json::to_string(&pins.categories).unwrap().len() < 32 * 1024);
}

#[test]
fn survives_a_broken_store() {
   let mut h = H::new();
   h.host_mut()
      .v1
      .store
      .insert(SAVED.to_owned(), "{".to_owned());
   h.enable().unwrap();
   sign_in(&mut h, ME);
   expect(&h, &[("Pinned", &[])]);
}
