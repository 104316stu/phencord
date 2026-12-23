//! `ProfileHistory`: what friends changed about their profile, and
//! who came and went. Data stays in this file and Phencord's local storage.
#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]

mod book;

use std::collections::HashMap;

use book::{
   Book,
   Event,
   MAX_CHUNKS,
   Seed,
   User,
   is_deleted_name,
};
use phencord_sdk::*;
use serde::Deserialize;

/// A history to start with.
#[cfg(not(test))]
const SEED: &str = "{}";
#[cfg(test)]
const SEED: &str = r#"{"me":"1","users":{"2":{"u":"friend"}},"events":[{"at":1,"u":"2","n":"friend","k":"friendAdded"}]}"#;
/// The Quests row of the sidebar, which this replaces.
const ANCHOR: &str = "dm-quests";
/// Parts of the Quests page: its contents, and the tabs above them.
const PAGE: &str = "quest-home-scroll";
const TABS: &str = "quest-home-tabs";
/// The name of the open page, in the title bar.
const TITLE: &str = "app-title";
const SHARDS: usize = 4;

#[derive(Clone, Debug, Settings)]
pub struct HistorySettings {
   #[setting(
      key = "sidebar",
      label = "Show In Sidebar",
      description = "Put History where Quests was, above your direct messages",
      default = true
   )]
   pub sidebar: bool,
   #[setting(
      key = "quests",
      label = "Keep Quests Too",
      description = "Give History its own row below Quests instead of replacing it",
      default = false
   )]
   pub quests:  bool,
   #[setting(
      key = "avatars",
      label = "Show Avatar Changes",
      description = "List avatar changes too",
      default = true
   )]
   pub avatars: bool,
}

#[phencord_sdk::plugin_v2(
    id = "profileHistory", name = "ProfileHistory",
    description = "Lists what your friends changed about their profile, and who added or removed you.",
    authors = ["104316stu"], tags = ["Friends"], default_enabled = false, requires_restart = false,
    needs = [Gateway, LocalStore, Time], needs_v2 = [UiTapLayout, UiTapMouse, SettingsPanelSnapshot, ContextMenus, DiscordRestIntercept, DiscordRestRead, Timers],
    gateway_events = ["READY", "RELATIONSHIP_ADD", "RELATIONSHIP_REMOVE", "USER_UPDATE", "PRESENCE_UPDATE", "GUILD_MEMBER_UPDATE"],
    hooks = [GatewayEvent, UiLayout, UiMouse, MenuContributor, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ProfileHistory {
   enabled: bool,
   me:      String,
   book:    Book,
   /// Goodbyes that were looked into since the start.
   checked: Vec<(String, u64)>,
   /// The goodbye that is being looked into.
   waiting: Option<Waiting>,
}

#[derive(Debug)]
enum Waiting {
   /// An account that is being deleted takes a moment to look like it.
   Timer(u64),
   Answer(u64, String, u64),
}

const CHECK_DELAY_MS: u64 = 3_000;
/// A deletion found later than this may not be the reason.
const PROMPT_MS: u64 = 60_000;

type Ctx<'a> = CxV2<'a, HistorySettings>;

#[derive(Deserialize)]
struct Ready {
   user:          User,
   #[serde(default)]
   users:         Vec<User>,
   #[serde(default)]
   relationships: Vec<Relationship>,
}
#[derive(Deserialize)]
struct Relationship {
   id:   String,
   #[serde(rename = "type", default)]
   kind: Option<u8>,
   #[serde(default)]
   user: Option<User>,
}
#[derive(Deserialize)]
struct WithUser {
   user: User,
}
#[derive(Deserialize)]
struct ProfileBody {
   user:         User,
   #[serde(default)]
   user_profile: Option<Bio>,
}
#[derive(Deserialize)]
struct Bio {
   #[serde(default)]
   bio: Option<String>,
}

fn shard(id: &str) -> usize {
   id.bytes().last().map_or(0, |b| b as usize % SHARDS)
}

impl ProfileHistory {
   fn load(&mut self, cx: &mut Ctx<'_>) {
      let seed: Seed = serde_json::from_str(SEED).unwrap_or_default();
      self.me = seed.me;
      self.book = Book {
         seeded: seed.events.len(),
         events: seed.events,
         users: seed.users,
         ..Book::default()
      };
      let mut saved = std::collections::BTreeMap::new();
      for i in 0..SHARDS {
         let raw = cx.store().get(&format!("users{i}")).ok().flatten();
         let Some(part) = raw.and_then(|r| serde_json::from_str(&r).ok()) else {
            saved.clear();
            break;
         };
         let mut part: std::collections::BTreeMap<_, _> = part;
         saved.append(&mut part);
      }
      if !saved.is_empty() {
         self.book.users = saved;
      }
      let mut chunks = Vec::new();
      for i in 0..MAX_CHUNKS {
         if let Ok(Some(raw)) = cx.store().get(&format!("events{i}")) {
            chunks.push((
               i,
               serde_json::from_str::<Vec<Event>>(&raw).unwrap_or_default(),
            ));
         }
      }
      self.book.restore(chunks);
   }

   fn save(&mut self, cx: &mut Ctx<'_>) {
      let mut parts = vec![std::collections::BTreeMap::new(); SHARDS];
      for (id, p) in &self.book.users {
         parts[shard(id)].insert(id, p);
      }
      for (i, part) in parts.iter().enumerate() {
         let json = serde_json::to_string(part).unwrap_or_default();
         let key = format!("users{i}");
         if cx.store().get(&key).ok().flatten().as_deref() != Some(json.as_str()) {
            if let Err(e) = cx.store().set(&key, &json) {
               cx.log()
                  .warn(&format!("profileHistory: could not save: {e:?}"));
            }
         }
      }
      let mut stored = true;
      for (i, json) in self.book.unsaved_chunks() {
         if let Err(e) = cx.store().set(&format!("events{i}"), &json) {
            cx.log()
               .warn(&format!("profileHistory: could not save: {e:?}"));
            stored = false;
         }
      }
      if stored {
         self.book.mark_saved();
      }
      Self::page(cx, "update", None);
   }

   /// Finds out whether the account of the last goodbye still exists.
   fn check_next(&mut self, cx: &mut Ctx<'_>) {
      if self.waiting.is_none() && self.book.unexplained(&self.checked).is_some() {
         self.waiting = cx
            .system()
            .set_timer(CHECK_DELAY_MS, false)
            .ok()
            .map(Waiting::Timer);
      }
   }

   fn sync_targets(cx: &mut Ctx<'_>) -> Result<(), PluginError> {
      let t = if cx.settings().sidebar {
         vec![
            UiTarget::Within(UiLeafTarget::IdOrAutomation(ANCHOR.to_owned())),
            UiTarget::Leaf(UiLeafTarget::IdOrAutomation(PAGE.to_owned())),
            UiTarget::ParentOf(ParentTarget {
               child: UiLeafTarget::Id(TABS.to_owned()),
               depth: 1,
            }),
            UiTarget::Within(UiLeafTarget::Id(TITLE.to_owned())),
            UiTarget::ParentOf(ParentTarget {
               child: UiLeafTarget::Id(ANCHOR.to_owned()),
               depth: 1,
            }),
         ]
      } else {
         Vec::new()
      };
      cx.ui_tap().set_ui_targets(&t)?;
      Ok(())
   }

   /// Tells the personal Phencord build about the history page, which reads the
   /// list itself: writing it here would go over the limit of a call. `panel`
   /// is "open", "everyone" or "update".
   fn page(cx: &mut Ctx<'_>, panel: &str, user: Option<&str>) {
      let json = serde_json::json!({ "user": user, "avatars": cx.settings().avatars, "quests": cx.settings().quests }).to_string();
      if let Err(e) = cx.ui_tap().publish_panel_snapshot(panel, &json) {
         cx.log().warn(&format!("profileHistory: no {panel}: {e:?}"));
      }
      let _ = cx.ui().request_refresh();
   }
}

impl Plugin for ProfileHistory {
   type Settings = HistorySettings;
   fn manifest() -> PluginManifest {
      ProfileHistory::manifest()
   }
   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

/// A part that the personal Phencord build draws in place of this icon.
fn part(name: &str) -> UiOp {
   UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(UiIconSpec {
      icon_name: format!("History:{name}"),
      size_px:   None,
      color:     None,
      tooltip:   None,
   })))
}

fn press(action: &str) -> UiOp {
   UiOp::AttachMouseDown(UiMouseBinding {
      action_id:    action.to_owned(),
      button:       MouseButton::Left,
      phase:        DispatchPhase::Capture,
      target_id:    None,
      payload_json: None,
   })
}

impl PluginV2 for ProfileHistory {
   fn manifest_v2() -> PluginManifestV2 {
      ProfileHistory::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut Ctx<'_>) -> Result<(), PluginError> {
      self.load(cx);
      Self::sync_targets(cx)?;
      cx.ui_tap().register_menu_contributor(&[MenuKind::User])?;
      cx.rest()
         .subscribe_rest_responses(&[RestInterceptClass::UserProfile])?;
      self.enabled = true;
      if cx.store().get("users0").ok().flatten().is_none() {
         self.save(cx);
      }
      Self::page(cx, "update", None);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut Ctx<'_>) {
      *self = Self::default();
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().unregister_menu_contributors();
      let _ = cx.rest().subscribe_rest_responses(&[]);
   }

   fn on_setting_changed_v2(&mut self, cx: &mut Ctx<'_>, _key: &str, _value: &SettingValue) {
      if self.enabled {
         let _ = Self::sync_targets(cx);
         Self::page(cx, "update", None);
      }
   }

   fn on_gateway_event_v2(&mut self, cx: &mut Ctx<'_>, event: &GatewayEvent) {
      if !self.enabled
         || event
            .current_user_id
            .as_ref()
            .is_some_and(|id| *id != self.me)
      {
         return;
      }
      let at = cx.time().unix_ms().unwrap_or(0);
      let json = &event.payload_json;
      let changed = match event.name.as_str() {
         "READY" => {
            serde_json::from_str::<Ready>(json).is_ok_and(|r| {
               if r.user.id != self.me {
                  return false;
               }
               let users: HashMap<&str, &User> =
                  r.users.iter().map(|u| (u.id.as_str(), u)).collect();
               let friends: Vec<User> = r
                  .relationships
                  .iter()
                  .filter(|x| x.kind == Some(1))
                  .map(|x| {
                     x.user
                        .clone()
                        .or_else(|| users.get(x.id.as_str()).map(|u| (*u).clone()))
                        .unwrap_or_else(|| {
                           User {
                              id: x.id.clone(),
                              ..User::default()
                           }
                        })
                  })
                  .collect();
               self.book.sync(&friends, at)
            })
         },
         "RELATIONSHIP_ADD" => {
            serde_json::from_str::<Relationship>(json).is_ok_and(|r| {
               match r.kind {
                  Some(1) => {
                     self.book.add_friend(
                        &r.user.unwrap_or(User {
                           id: r.id,
                           ..User::default()
                        }),
                        at,
                     );
                     true
                  },
                  Some(2) => self.book.block(&r.id, at),
                  _ => false,
               }
            })
         },
         "RELATIONSHIP_REMOVE" => {
            serde_json::from_str::<Relationship>(json)
               .is_ok_and(|r| self.book.remove_friend(&r.id, at))
         },
         "USER_UPDATE" => {
            serde_json::from_str::<User>(json).is_ok_and(|u| self.book.observe(&u, at))
         },
         _ => serde_json::from_str::<WithUser>(json).is_ok_and(|w| self.book.observe(&w.user, at)),
      };
      if changed {
         self.save(cx);
      }
      self.check_next(cx);
   }

   fn on_timer(&mut self, cx: &mut Ctx<'_>, timer_id: u64, _now_ms: u64) {
      if !matches!(self.waiting, Some(Waiting::Timer(id)) if id == timer_id) {
         return;
      }
      self.waiting = None;
      let Some((user, at)) = self.book.unexplained(&self.checked) else {
         return;
      };
      self.checked.push((user.clone(), at));
      if let Ok(id) = cx.rest().rest_send(&RestRoute::GetUser(user.clone())) {
         self.waiting = Some(Waiting::Answer(id, user, at));
      }
   }

   fn on_rest_response(
      &mut self,
      cx: &mut Ctx<'_>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      let (user, at) = match self.waiting.take() {
         Some(Waiting::Answer(id, user, at)) if id == req_id => (user, at),
         other => {
            self.waiting = other;
            return;
         },
      };
      let deleted = match res {
         Ok(r) if r.status_code == 404 => Some(true),
         Ok(r) if (200..300).contains(&r.status_code) => {
            serde_json::from_str::<User>(&r.body_json)
               .ok()
               .and_then(|u| u.username.flatten())
               .map(|name| is_deleted_name(&name))
         },
         _ => None,
      };
      if let Some(deleted) = deleted {
         let late = cx.time().unix_ms().unwrap_or(0).saturating_sub(at) > PROMPT_MS;
         let reason = match (deleted, late) {
            (false, _) => "manual",
            (true, false) => "deleted",
            (true, true) => "deletedLater",
         };
         if self.book.explain(&user, at, reason) {
            self.save(cx);
         }
      }
      self.check_next(cx);
   }

   fn on_rest_intercept(&mut self, cx: &mut Ctx<'_>, ev: &RestInterceptEvent) -> Verdict {
      if self.enabled && (200..300).contains(&ev.status_code) {
         if let Ok(p) = serde_json::from_str::<ProfileBody>(&ev.body_json) {
            let at = cx.time().unix_ms().unwrap_or(0);
            let mut changed = self.book.observe(&p.user, at);
            if let Some(bio) = p.user_profile.map(|b| b.bio.unwrap_or_default()) {
               changed |= self.book.observe_bio(&p.user.id, &bio, at);
            }
            if changed {
               self.save(cx);
            }
         }
      }
      Verdict::Pass
   }

   fn on_ui(&mut self, cx: &mut Ctx<'_>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let id = node.id_name.as_deref();
      let quests = cx.settings().quests;
      match node.matched_target_idx {
         1 => return vec![part("page")],
         // Background, header and contents; other boxes may be taken for it.
         2 if id.is_none()
            && node.child_count == 3
            && node.nearest_id.as_deref() == Some("app-body") =>
         {
            return vec![part("content")];
         },
         3 if id == Some(TITLE) && node.child_count == 2 => return vec![part("titleicon")],
         3 if id == Some("mana-text") => return vec![part("title")],
         4 if quests && id == Some("dm-top-item") => return vec![part("row")],
         0 if quests && id == Some("el") => return vec![part("quests"), press("quests")],
         0 if !quests => {},
         _ => return Vec::new(),
      }
      // The row itself: an icon and a text in Discord's own box, which keeps
      // its padding and hover colour.
      if id != Some("el") || node.label.is_none() || !(1..=8).contains(&node.child_count) {
         return Vec::new();
      }
      let color = || {
         node
            .background_rgba
            .map(|_| UiColor::SemanticToken("text-strong".to_owned()))
      };
      // Discord draws two or three parts here, depending on its state.
      let mut ops: Vec<UiOp> = (0..node.child_count).rev().map(UiOp::RemoveChild).collect();
      ops.extend([
         // A bare icon fills the row; in a column it keeps its own width.
         UiOp::PushElement(UiElement::Column(UiBoxSpec {
            gap_px:     Some(0.0),
            padding_px: None,
            children:   vec![UiLeafElement::Icon(UiIconSpec {
               icon_name: "Clock".to_owned(),
               size_px:   Some(20.0),
               color:     color().or_else(|| Some(UiColor::SemanticToken("text-muted".to_owned()))),
               tooltip:   None,
            })],
         })),
         // Unless selected, it takes the colour and size of Discord's row.
         UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(UiTextSpec {
            text:         "History".to_owned(),
            color:        color(),
            font_size_px: None,
            bold:         false,
            tooltip:      None,
         }))),
         // Discord then opens the page and marks the row as for any other.
         press("open"),
      ]);
      ops
   }

   fn on_ui_mouse_action(&mut self, cx: &mut Ctx<'_>, ev: &UiMouseEvent) -> UiMouseVerdict {
      match ev.action_id.as_str() {
         _ if !self.enabled => {},
         "open" => Self::page(cx, "everyone", None),
         "quests" => Self::page(cx, "quests", None),
         _ => {},
      }
      UiMouseVerdict::default()
   }

   fn build_menu_items(&mut self, cx: &mut Ctx<'_>, target: &MenuTarget) -> Vec<DynamicMenuItem> {
      let Some(id) = target.user_id.as_deref().filter(|_| self.enabled) else {
         return Vec::new();
      };
      let avatars = cx.settings().avatars;
      let n = self
         .book
         .events
         .iter()
         .filter(|e| e.u == id && (avatars || e.k != "avatar"))
         .count();
      if n == 0 {
         return Vec::new();
      }
      vec![DynamicMenuItem {
         item_id:  "history".to_owned(),
         label:    format!("Profile History ({n})"),
         sublabel: None,
         danger:   false,
         disabled: false,
      }]
   }

   fn on_menu_click(&mut self, cx: &mut Ctx<'_>, item_id: &str, target: &MenuTarget) {
      if item_id == "history" {
         Self::page(cx, "open", target.user_id.as_deref());
      }
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::testing::TestHarnessV2;

   use super::*;

   fn user(id: &str, name: &str) -> User {
      serde_json::from_str(&format!(
         r#"{{"id":"{id}","username":"{name}","global_name":null,"avatar":null}}"#
      ))
      .unwrap()
   }

   #[test]
   fn records_changes_and_goodbyes() {
      let mut b = Book::default();
      assert!(b.sync(&[user("1", "a"), user("2", "b")], 5));
      assert!(!b.sync(&[user("1", "a"), user("2", "b")], 6), "nothing new");
      assert!(!b.sync(&[], 6), "an empty list is not trusted");
      assert!(b.sync(&[user("1", "c")], 7));
      let k: Vec<_> = b
         .events
         .iter()
         .map(|e| (e.k.as_str(), e.n.as_str()))
         .collect();
      assert_eq!(k, [
         ("friendAdded", "a"),
         ("friendAdded", "b"),
         ("unfriended", "b"),
         ("username", "c")
      ]);
      let partial: User = serde_json::from_str(r#"{"id":"1"}"#).unwrap();
      assert!(!b.observe(&partial, 8), "absent fields did not change");
      assert!(b.observe_bio("1", "x", 8));
      assert_eq!(b.events.len(), 4, "the first bio is only remembered");
      assert!(b.observe_bio("1", "y", 9));
      assert_eq!(
         (b.events[4].b.as_deref(), b.events[4].a.as_deref()),
         (Some("x"), Some("y"))
      );
      assert!(!b.observe(&user("9", "stranger"), 9));
   }

   #[test]
   fn tells_why_and_saves_it_again() {
      let mut b = Book::default();
      b.sync(
         &[
            user("1", "a"),
            user("2", "deleted_user_5"),
            user("3", "c"),
            user("4", "d"),
         ],
         5,
      );
      b.unsaved_chunks();
      b.mark_saved();
      b.sync(&[user("4", "d")], 9);
      assert!(b.events[4..].iter().all(|e| e.o), "found at the start");
      assert_eq!(b.events[5].r.as_deref(), Some("deleted"), "by its name");
      b.mark_saved();
      assert_eq!(b.unexplained(&[]), Some(("3".to_owned(), 9)));
      assert!(b.explain("3", 9, "manual"));
      assert_eq!(
         b.unsaved_chunks().len(),
         1,
         "an old event that changed is saved"
      );
      assert_eq!(b.unexplained(&[("1".to_owned(), 9)]), None);
      assert!(b.remove_friend("4", 100) && b.block("4", 200));
      let last = b.events.last().unwrap();
      assert_eq!(
         (last.k.as_str(), last.x, b.events.len()),
         ("youRemoved", true, 8)
      );
      assert!(!b.block("9", 300), "never was a friend");
   }

   #[test]
   fn asks_discord_whether_the_account_exists() {
      let seed: Seed = serde_json::from_str(SEED).unwrap();
      let id = seed.users.keys().next().unwrap().clone();
      let mut h = TestHarnessV2::<ProfileHistory>::new();
      h.enable().unwrap();
      h.dispatch_gateway(&GatewayEvent {
         name:            "RELATIONSHIP_REMOVE".to_owned(),
         payload_json:    format!(r#"{{"id":"{id}","type":1}}"#),
         current_user_id: Some(seed.me),
      });
      let Some(Waiting::Timer(timer)) = h.plugin().waiting else {
         panic!("no timer")
      };
      h.dispatch_timer(timer, 0);
      let (req, route) = h.host().rest_requests.last().cloned().unwrap();
      assert_eq!(route, RestRoute::GetUser(id));
      h.dispatch_rest_response(
         req,
         Ok(&RestResponse {
            status_code: 404,
            body_json:   String::new(),
         }),
      );
      assert!(
         h.plugin()
            .book
            .events
            .last()
            .unwrap()
            .r
            .as_deref()
            .is_some_and(|r| r.starts_with("deleted"))
      );
      assert!(h.plugin().waiting.is_none());
   }

   /// Saves after each step and compares with what a restart reads back.
   fn survives(steps: &[usize]) {
      let mut book = Book::default();
      let mut disk = std::collections::BTreeMap::new();
      let mut n = 0;
      for step in steps {
         for _ in 0..*step {
            n += 1;
            book.events.push(Event {
               at: n,
               u:  "1".to_owned(),
               n:  "a".to_owned(),
               k:  "bio".to_owned(),
               b:  None,
               a:  None,
               r:  None,
               o:  false,
               x:  false,
            });
         }
         disk.extend(book.unsaved_chunks());
         book.mark_saved();
         let mut again = Book::default();
         again.restore(
            disk
               .iter()
               .map(|(i, j)| (*i, serde_json::from_str(j).unwrap()))
               .collect(),
         );
         assert_eq!(again.events, book.events, "after {n}");
         assert_eq!(book.events.last().unwrap().at, n);
         assert!(
            book.events.len() as u64 >= n.min(901),
            "{} kept of {n}",
            book.events.len()
         );
         // Go on from what was read, as after a restart.
         book = again;
      }
   }

   #[test]
   fn saving_keeps_every_change() {
      survives(&[99, 2]);
      survives(&[250, 1, 49, 100]);
      survives(&[7; 500]);
      survives(&[100; 25]);
      survives(&[990, 25, 1, 300]);
   }

   #[test]
   fn a_click_shows_everyone_and_lets_discord_open_the_page() {
      let mut h = TestHarnessV2::<ProfileHistory>::new();
      h.enable().unwrap();
      let verdict = h.dispatch_ui_mouse_action(&UiMouseEvent {
         action_id:    "open".to_owned(),
         target_id:    None,
         button:       MouseButton::Left,
         phase:        DispatchPhase::Capture,
         shift:        false,
         ctrl:         false,
         alt:          false,
         meta:         false,
         payload_json: None,
         clicks:       1,
      });
      assert!(!verdict.stop_propagation);
      assert_eq!(
         h.host().panel_snapshots["everyone"],
         r#"{"avatars":true,"quests":false,"user":null}"#
      );
   }

   #[test]
   fn survives_a_restart_and_keeps_the_old_history() {
      let seed: Seed = serde_json::from_str(SEED).unwrap();
      let id = seed.users.keys().next().unwrap().clone();
      let mut h = TestHarnessV2::<ProfileHistory>::new();
      h.enable().unwrap();
      assert_eq!(h.plugin().book.events.len(), seed.events.len());
      let ev = GatewayEvent {
         name:            "USER_UPDATE".to_owned(),
         payload_json:    format!(r#"{{"id":"{id}","global_name":"Zed-test"}}"#),
         current_user_id: Some(seed.me.clone()),
      };
      h.dispatch_gateway(&ev);
      h.dispatch_gateway(&GatewayEvent {
         current_user_id: Some("5".to_owned()),
         payload_json: format!(r#"{{"id":"{id}","global_name":"other"}}"#),
         ..ev
      });
      h.disable();
      h.enable().unwrap();
      assert_eq!(h.plugin().book.events.len(), seed.events.len() + 1);
      assert_eq!(h.plugin().book.users[&id].g.as_deref(), Some("Zed-test"));
   }
}
