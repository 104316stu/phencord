//! `ProfileHistory`: what friends changed about their profile, and
//! who came and went. All of it stays in the local storage of Phencord.
#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]

mod book;

use std::collections::HashMap;

use book::{
   Book,
   Event,
   MAX_CHUNKS,
   User,
   is_deleted_name,
};
use phencord_sdk::*;
use serde::Deserialize;

/// The Quests row of the sidebar, below which History has its own.
const ANCHOR: &str = "dm-quests";
/// What holds one row of the sidebar.
const ITEM: &str = "dm-top-item";
/// How far above Quests its item can be: Discord puts one more element around
/// Quests while it promotes one.
const ITEM_DEPTHS: [u8; 2] = [1, 2];
const SHARDS: usize = 4;

#[derive(Clone, Debug, Settings)]
pub struct HistorySettings {
   #[setting(
      key = "sidebar",
      label = "Show In Sidebar",
      description = "Give History a row of its own above your direct messages, below Quests",
      default = true
   )]
   pub sidebar: bool,
   #[setting(
      key = "avatars",
      label = "Show Avatar Changes",
      description = "List avatar changes too",
      default = true
   )]
   pub avatars: bool,
}

#[phencord_sdk::plugin_v2(
    id = "profileHistory",
    name = "ProfileHistory",
    description = "Lists what your friends changed about their profile, and who added or removed you.",
    authors = ["104316stu"],
    tags = ["Friends"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, LocalStore, Time],
    needs_v2 = [UiTapLayout, SettingsPanelSnapshot, ContextMenus, DiscordRestIntercept, DiscordRestRead, Timers],
    gateway_events = ["READY", "RELATIONSHIP_ADD", "RELATIONSHIP_REMOVE", "USER_UPDATE", "PRESENCE_UPDATE", "GUILD_MEMBER_UPDATE"],
    hooks = [GatewayEvent, UiLayout, MenuContributor, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ProfileHistory {
   enabled: bool,
   /// How many children the item had that was given the row last.
   row_at:  Option<u32>,
   /// Whose friends these are; empty until the first `READY`.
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
   session_id:    String,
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

/// Key of the account the history belongs to. With two accounts it is the one
/// that connected first.
const ACCOUNT: &str = "account";
/// Key of the connection heard last, and since when.
const CONNECTION: &str = "connection";

/// Tells connections apart without keeping their id.
fn mark(session: &str) -> u64 {
   session.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| {
      (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3)
   })
}

fn shard(id: &str) -> usize {
   id.bytes().last().map_or(0, |b| b as usize % SHARDS)
}

impl ProfileHistory {
   fn load(&mut self, cx: &mut Ctx<'_>) {
      self.me = cx.store().get(ACCOUNT).ok().flatten().unwrap_or_default();
      self.book = Book::default();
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

   /// Since when the connection `session` is known, if it is not a new one.
   fn known_since(cx: &mut Ctx<'_>, session: &str, at: u64) -> Option<u64> {
      if session.is_empty() {
         return None;
      }
      let mark = mark(session);
      let last = cx
         .store()
         .get(CONNECTION)
         .ok()
         .flatten()
         .and_then(|raw| serde_json::from_str::<(u64, u64)>(&raw).ok());
      if let Some((_, since)) = last.filter(|(known, _)| *known == mark) {
         return Some(since);
      }
      let _ = cx.store().set(
         CONNECTION,
         &serde_json::to_string(&(mark, at)).unwrap_or_default(),
      );
      None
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
         ITEM_DEPTHS
            .iter()
            .map(|&depth| {
               UiTarget::ParentOf(ParentTarget {
                  child: UiLeafTarget::Id(ANCHOR.to_owned()),
                  depth,
               })
            })
            .collect()
      } else {
         Vec::new()
      };
      cx.ui_tap().set_ui_targets(&t)?;
      Ok(())
   }

   /// Tells Phencord about the history page, which reads the
   /// list itself: writing it here would go over the limit of a call. `panel`
   /// is "open" or "update".
   fn page(cx: &mut Ctx<'_>, panel: &str, user: Option<&str>) {
      let json = serde_json::json!({ "user": user, "avatars": cx.settings().avatars }).to_string();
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

/// A part that Phencord draws in place of this icon.
fn part(name: &str) -> UiOp {
   UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(UiIconSpec {
      icon_name: format!("History:{name}"),
      size_px:   None,
      color:     None,
      tooltip:   None,
   })))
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
      let is_first = self.me.is_empty() && event.name == "READY";
      if !self.enabled
         || !is_first
            && event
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
               if is_first {
                  self.me.clone_from(&r.user.id);
                  if let Err(e) = cx.store().set(ACCOUNT, &self.me) {
                     cx.log()
                        .warn(&format!("profileHistory: could not save: {e:?}"));
                  }
               } else if r.user.id != self.me {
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
               let since = Self::known_since(cx, &r.session_id, at);
               if self.book.users.is_empty() {
                  self.book.meet(&friends)
               } else {
                  self.book.sync(&friends, at, since)
               }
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

   fn on_ui(&mut self, _cx: &mut Ctx<'_>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      let is_item = self.enabled && node.id_name.as_deref() == Some(ITEM);
      // Phencord remembers both depths for an item once a promotion came or
      // went, and then asks twice in a row. The second time, the row is in
      // there.
      let has_row = node.matched_target_idx > 0
         && self.row_at.take() == node.child_count.checked_sub(1)
         && node.child_count > 0;
      self.row_at = (is_item && !has_row).then_some(node.child_count);
      if is_item && !has_row {
         vec![part("row")]
      } else {
         Vec::new()
      }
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
      vec![
         MenuRow::new("history", format!("Profile History ({n})"))
            .icon("PaperClock")
            .before_last_group()
            .build(),
      ]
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

   const ME: &str = "1";
   const FRIEND: &str = "2";

   /// An installation without any history.
   fn new_install() -> TestHarnessV2<ProfileHistory> {
      let mut h = TestHarnessV2::<ProfileHistory>::new();
      h.enable().unwrap();
      h
   }

   /// One that knows the account and a friend.
   fn with_friend() -> TestHarnessV2<ProfileHistory> {
      let mut h = new_install();
      h.dispatch_gateway(&ready(ME, "session-0", &[user(FRIEND, "friend")]));
      h
   }

   fn ready(me: &str, session: &str, friends: &[User]) -> GatewayEvent {
      let friends: Vec<_> = friends
         .iter()
         .map(|f| {
            serde_json::json!({ "id": f.id, "type": 1, "user": {
               "id": f.id, "username": f.username, "global_name": f.global_name, "avatar": f.avatar,
            } })
         })
         .collect();
      GatewayEvent {
         name:            "READY".to_owned(),
         payload_json:    serde_json::json!({
            "user": { "id": me }, "session_id": session, "relationships": friends,
         })
         .to_string(),
         current_user_id: Some(me.to_owned()),
      }
   }

   fn renamed(me: &str, id: &str, name: &str) -> GatewayEvent {
      GatewayEvent {
         name:            "PRESENCE_UPDATE".to_owned(),
         payload_json:    serde_json::json!({ "user": { "id": id, "username": name } }).to_string(),
         current_user_id: Some(me.to_owned()),
      }
   }

   fn kinds(h: &TestHarnessV2<ProfileHistory>) -> Vec<(&str, &str)> {
      let events = h.plugin().book.events.iter();
      events.map(|e| (e.k.as_str(), e.n.as_str())).collect()
   }

   #[test]
   fn a_new_installation_records_changes() {
      let mut h = new_install();
      h.dispatch_gateway(&renamed(ME, FRIEND, "too early"));
      h.dispatch_gateway(&ready(ME, "s1", &[user(FRIEND, "a"), user("3", "b")]));
      assert!(kinds(&h).is_empty(), "nobody on the first list is new");
      h.dispatch_gateway(&renamed(ME, FRIEND, "c"));
      assert_eq!(kinds(&h), [("username", "c")]);
      h.disable();
      h.enable().unwrap();
      h.dispatch_gateway(&renamed(ME, FRIEND, "d"));
      h.dispatch_gateway(&ready(ME, "s2", &[user(FRIEND, "d"), user("4", "e")]));
      assert_eq!(kinds(&h), [
         ("username", "c"),
         ("username", "d"),
         ("unfriended", "b"),
         ("friendAdded", "e")
      ]);
   }

   #[test]
   fn a_second_account_changes_nothing() {
      let mut h = with_friend();
      h.dispatch_gateway(&ready("5", "s5", &[user("6", "x")]));
      h.dispatch_gateway(&renamed("5", FRIEND, "y"));
      assert!(kinds(&h).is_empty());
      assert_eq!(h.plugin().me, ME);
      h.disable();
      h.enable().unwrap();
      h.dispatch_gateway(&ready("5", "s6", &[user("6", "x")]));
      assert_eq!(h.plugin().me, ME, "nor after a restart");
      assert!(kinds(&h).is_empty());
   }

   fn user(id: &str, name: &str) -> User {
      serde_json::from_str(&format!(
         r#"{{"id":"{id}","username":"{name}","global_name":null,"avatar":null}}"#
      ))
      .unwrap()
   }

   #[test]
   fn records_changes_and_goodbyes() {
      let mut b = Book::default();
      assert!(b.sync(&[user("1", "a"), user("2", "b")], 5, None));
      assert!(
         !b.sync(&[user("1", "a"), user("2", "b")], 6, None),
         "nothing new"
      );
      assert!(!b.sync(&[], 6, None), "an empty list is not trusted");
      assert!(b.sync(&[user("1", "c")], 7, None));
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
   fn a_restart_during_a_connection_brings_no_old_pictures_back() {
      let mut h = with_friend();
      let id = FRIEND;
      let friend = |id: &str, avatar: &str| serde_json::json!({ "id": id, "type": 1, "user": { "id": id, "avatar": avatar } });
      let ready = |session: &str, avatar: &str| {
         GatewayEvent {
            name:            "READY".to_owned(),
            payload_json:    serde_json::json!({
               "user": { "id": ME }, "session_id": session,
               "relationships": [friend(id, avatar)],
            })
            .to_string(),
            current_user_id: Some(ME.to_owned()),
         }
      };
      let pictures = |h: &TestHarnessV2<ProfileHistory>| {
         h.plugin()
            .book
            .events
            .iter()
            .filter(|e| e.u == id)
            .filter_map(|e| e.a.clone())
            .collect::<Vec<_>>()
      };
      h.dispatch_gateway(&ready("session-7f3a", "a"));
      h.dispatch_gateway(&GatewayEvent {
         name:            "PRESENCE_UPDATE".to_owned(),
         payload_json:    format!(r#"{{"user":{{"id":"{id}","avatar":"b"}}}}"#),
         current_user_id: Some(ME.to_owned()),
      });
      assert_eq!(pictures(&h), ["a", "b"]);
      h.disable();
      h.enable().unwrap();
      h.dispatch_gateway(&ready("session-7f3a", "a"));
      assert_eq!(pictures(&h), ["a", "b"], "told again");
      h.dispatch_gateway(&ready("session-7f3a", "c"));
      assert_eq!(pictures(&h), ["a", "b", "c"], "missed while it restarted");
      h.dispatch_gateway(&ready("session-91bc", "a"));
      assert_eq!(
         pictures(&h),
         ["a", "b", "c", "a"],
         "changed back while Discord was closed"
      );
      assert!(
         !h.host()
            .v1
            .store
            .values()
            .any(|v| v.contains("session-7f3a"))
      );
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
         None,
      );
      b.unsaved_chunks();
      b.mark_saved();
      b.sync(&[user("4", "d")], 9, None);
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
      let mut h = with_friend();
      let id = FRIEND;
      h.dispatch_gateway(&GatewayEvent {
         name:            "RELATIONSHIP_REMOVE".to_owned(),
         payload_json:    format!(r#"{{"id":"{id}","type":1}}"#),
         current_user_id: Some(ME.to_owned()),
      });
      let Some(Waiting::Timer(timer)) = h.plugin().waiting else {
         panic!("no timer")
      };
      h.dispatch_timer(timer, 0);
      let (req, route) = h.host().rest_requests.last().cloned().unwrap();
      assert_eq!(route, RestRoute::GetUser(id.to_owned()));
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
   fn gives_history_a_row_below_quests() {
      let mut h = TestHarnessV2::<ProfileHistory>::new();
      h.enable().unwrap();
      assert_eq!(
         h.host().ui_targets,
         [1, 2].map(|depth| {
            UiTarget::ParentOf(ParentTarget {
               child: UiLeafTarget::Id(ANCHOR.to_owned()),
               depth,
            })
         })
      );
      h.set_setting("sidebar", SettingValue::Bool(false));
      assert!(h.host().ui_targets.is_empty());
   }

   /// How many rows an item gets in one layout, asked for each of `hits`: the
   /// target and the element that it found. An element has one child at first.
   fn rows(h: &mut TestHarnessV2<ProfileHistory>, hits: &[(u16, &str)]) -> usize {
      let mut in_item = 0;
      for &(target, id) in hits {
         let is_item = id == ITEM;
         let ops = h.dispatch_ui(&UiNodeSnapshot {
            node_handle:        0,
            matched_target_idx: target,
            id_name:            Some(id.to_owned()),
            id_number:          None,
            automation_id:      None,
            label:              None,
            child_count:        1 + if is_item { in_item } else { 0 },
            background_rgba:    None,
            view_id:            None,
            nearest_id:         None,
            ancestors:          Vec::new(),
         });
         assert!(is_item || ops.is_empty(), "{id}");
         in_item += ops.len() as u32;
      }
      in_item as usize
   }

   #[test]
   fn a_promoted_quest_does_not_take_the_row_away() {
      const PROMOTION: &str = "dm-quests-hero-tooltip-anchor";
      let mut h = TestHarnessV2::<ProfileHistory>::new();
      h.enable().unwrap();
      let usual = [(0, ITEM), (1, "dm-list")];
      let promoted = [(1, ITEM), (0, PROMOTION)];
      let changed = [(0, ITEM), (1, ITEM)];
      for layout in [usual, promoted, changed, changed, promoted, usual] {
         // More than once: Discord lays the same thing out again and again.
         for _ in 0..3 {
            assert_eq!(rows(&mut h, &layout), 1, "{layout:?}");
         }
      }
   }

   #[test]
   fn survives_a_restart_and_keeps_the_old_history() {
      let mut h = with_friend();
      let id = FRIEND;
      h.dispatch_gateway(&renamed(ME, id, "old"));
      assert_eq!(h.plugin().book.events.len(), 1);
      let ev = GatewayEvent {
         name:            "USER_UPDATE".to_owned(),
         payload_json:    format!(r#"{{"id":"{id}","global_name":"Zed-test"}}"#),
         current_user_id: Some(ME.to_owned()),
      };
      h.dispatch_gateway(&ev);
      h.dispatch_gateway(&GatewayEvent {
         current_user_id: Some("5".to_owned()),
         payload_json: format!(r#"{{"id":"{id}","global_name":"other"}}"#),
         ..ev
      });
      h.disable();
      h.enable().unwrap();
      assert_eq!(h.plugin().book.events.len(), 2);
      assert_eq!(h.plugin().book.users[id].g.as_deref(), Some("Zed-test"));
   }
}
