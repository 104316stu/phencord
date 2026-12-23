//! What the history shows: everything is worked out here once, when the plugin
//! sends a change, since the page itself is drawn every frame.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{
   diff::{
      Line,
      diff,
   },
   saved::{
      self,
      State,
      Wanted,
   },
};

/// Longest side of a change; Discord allows bios of 190 characters, or more for
/// some accounts.
const MAX_TEXT: usize = 400;
const CDN: &str = "https://cdn.discordapp.com";

/// One change, as the plugin stores it.
#[derive(Debug, Deserialize)]
pub(super) struct Event {
   pub(super) at: u64,
   pub(super) u:  String,
   pub(super) n:  String,
   pub(super) k:  String,
   #[serde(default, rename = "b")]
   before:        Option<String>,
   #[serde(default, rename = "a")]
   after:         Option<String>,
   /// Why a friendship ended, once it is known.
   #[serde(default, rename = "r")]
   reason:        Option<String>,
   /// It was noticed when Discord started.
   #[serde(default, rename = "o")]
   offline:       bool,
   #[serde(default, rename = "x")]
   blocked:       bool,
}

/// What is known about someone; only the picture is needed.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Profile {
   #[serde(default, rename = "a")]
   avatar: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct Seed {
   pub(super) events: Vec<Event>,
   #[serde(default)]
   pub(super) users:  BTreeMap<String, Profile>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tab {
   #[default]
   All,
   Unfriends,
   Friends,
   Pictures,
   Names,
   Bios,
}

impl Tab {
   pub(super) const ALL: [(Self, &'static str); 6] = [
      (Self::All, "All"),
      (Self::Unfriends, "Unfriends"),
      (Self::Friends, "Friends"),
      (Self::Pictures, "Pictures"),
      (Self::Names, "Names"),
      (Self::Bios, "Bios"),
   ];

   fn holds(self, kind: &str) -> bool {
      match self {
         Self::All => true,
         Self::Unfriends => matches!(kind, "unfriended" | "youRemoved"),
         Self::Friends => matches!(kind, "unfriended" | "youRemoved" | "friendAdded"),
         Self::Pictures => kind == "avatar",
         Self::Names => matches!(kind, "username" | "displayName"),
         Self::Bios => kind == "bio",
      }
   }
}

/// What is drawn below the name.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Change {
   None,
   Note(String),
   /// Addresses of the old and the new picture.
   Picture([Option<String>; 2]),
   /// An empty side means there was no name.
   Name([String; 2]),
   /// A side without lines means there was no bio.
   Bio([Vec<Line>; 2]),
}

pub(super) struct Row {
   pub(super) user:    String,
   /// The user's ID, to open their profile.
   pub(super) id:      Option<u64>,
   pub(super) name:    String,
   /// Shown where there is no picture.
   pub(super) initial: String,
   pub(super) avatar:  Option<String>,
   pub(super) title:   String,
   /// The friendship ended.
   pub(super) bad:     bool,
   pub(super) day:     String,
   pub(super) time:    String,
   pub(super) change:  Change,
   kind:               String,
}

impl Row {
   pub(super) fn is_in(&self, tab: Tab) -> bool {
      tab.holds(&self.kind)
   }
}

/// The picture each user was last seen with; `None` for Discord's default one.
/// Newer sources come last.
pub(super) type Avatars = BTreeMap<String, Option<String>>;

pub(super) fn learn_from_events(avatars: &mut Avatars, events: &[Event]) {
   let mut changes: Vec<&Event> = events.iter().filter(|e| e.k == "avatar").collect();
   changes.sort_by_key(|e| e.at);
   for e in changes {
      avatars.insert(e.u.clone(), e.after.clone());
   }
}

pub(super) fn learn_from_users(avatars: &mut Avatars, users: BTreeMap<String, Profile>) {
   avatars.extend(users.into_iter().map(|(id, p)| (id, p.avatar)));
}

/// The pictures worth saving: first those that people have now.
pub(super) fn wanted(avatars: &Avatars, events: &[Event]) -> Vec<Wanted> {
   let now = avatars.iter().map(|(user, hash)| (user, hash, true));
   let old = events
      .iter()
      .rev()
      .filter(|e| e.k == "avatar")
      .flat_map(|e| [(&e.u, &e.after, false), (&e.u, &e.before, false)]);
   now.chain(old)
      .filter_map(|(user, hash, now)| {
         Some(Wanted {
            user: user.clone(),
            hash: hash.clone().filter(|h| !h.is_empty())?,
            now,
         })
      })
      .collect()
}

/// Newest first. `offset` gives the local time zone at a Unix time.
pub(super) fn rows(
   mut events: Vec<Event>,
   avatars: &Avatars,
   show_avatars: bool,
   offset: impl Fn(i64) -> i64,
) -> Vec<Row> {
   events.retain(|e| show_avatars || e.k != "avatar");
   events.sort_by_key(|e| std::cmp::Reverse(e.at));
   events
      .into_iter()
      .map(|e| {
         let secs = i64::try_from(e.at / 1_000).unwrap_or(0);
         let local = secs.saturating_add(offset(secs));
         Row {
            id:      e.u.parse().ok().filter(|id| *id != 0),
            initial: e
               .n
               .chars()
               .find(|c| c.is_alphanumeric())
               .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect()),
            avatar:  avatars
               .get(&e.u)
               .and_then(|hash| picture_url(&e.u, hash.as_deref(), 64)),
            title:   title(&e),
            bad:     e.k == "unfriended",
            day:     day(local),
            time:    time(local),
            change:  change(&e),
            user:    e.u,
            name:    e.n,
            kind:    e.k,
         }
      })
      .collect()
}

fn title(e: &Event) -> String {
   let missing = |x: &Option<String>| x.as_deref().is_none_or(str::is_empty);
   match e.k.as_str() {
      "avatar" if missing(&e.after) => "Removed their profile picture",
      "avatar" => "Changed profile picture",
      "username" => "Changed username",
      "displayName" => "Changed display name",
      "bio" if missing(&e.before) => "Added a bio",
      "bio" if missing(&e.after) => "Removed their bio",
      "bio" => "Changed bio",
      "friendAdded" => "New friend",
      "youRemoved" if e.blocked => "You blocked them",
      "youRemoved" => "You removed them",
      "unfriended" => "No longer your friend",
      other => other,
   }
   .to_owned()
}

fn change(e: &Event) -> Change {
   let (before, after) = (text(e.before.as_deref()), text(e.after.as_deref()));
   match e.k.as_str() {
      "avatar" => {
         Change::Picture([
            picture(&e.u, e.before.as_deref()),
            picture(&e.u, e.after.as_deref()),
         ])
      },
      "bio" => Change::Bio(diff(&before, &after)),
      "username" | "displayName" => Change::Name([before, after]),
      "friendAdded" | "youRemoved" | "unfriended" => note(e, &after),
      _ => Change::None,
   }
}

/// The username and what is known about a change of a friendship.
fn note(e: &Event, username: &str) -> Change {
   let name = (!username.is_empty() && username != e.n).then(|| format!("@{username}"));
   let reason = (e.k == "unfriended").then(|| {
      match e.reason.as_deref() {
         Some("deleted") => "Deleted account",
         Some("deletedLater") => "Account is deleted now, maybe the reason",
         Some("manual") => "Their account still exists: one of you removed the other",
         _ => "Reason unknown",
      }
      .to_owned()
   });
   let offline = e.offline.then(|| "noticed when Discord started".to_owned());
   let parts: Vec<String> = [name, reason, offline].into_iter().flatten().collect();
   if parts.is_empty() {
      Change::None
   } else {
      Change::Note(parts.join(" \u{b7} "))
   }
}

/// The saved picture, else Discord's while it may still be there.
fn picture(user: &str, hash: Option<&str>) -> Option<String> {
   match hash.map_or(State::Unknown, |hash| saved::state(user, hash)) {
      State::Saved(url) => Some(url),
      State::Gone => None,
      State::Unknown => picture_url(user, hash, 128),
   }
}

/// Address of a picture, or of Discord's default one without a `hash`. `None`
/// unless both parts look like Discord's, as nothing else may be loaded.
fn picture_url(user: &str, hash: Option<&str>, size: u32) -> Option<String> {
   let id = user
      .parse::<u64>()
      .ok()
      .filter(|_| user.bytes().all(|b| b.is_ascii_digit()))?;
   let Some(hash) = hash.filter(|h| !h.is_empty()) else {
      return Some(format!("{CDN}/embed/avatars/{}.png", (id >> 22) % 6));
   };
   let hex = hash.strip_prefix("a_").unwrap_or(hash);
   // Always PNG: a still picture even for animated ones, which all share the ID
   // that Discord keeps the current frame under.
   (hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
      .then(|| format!("{CDN}/avatars/{id}/{hash}.png?size={size}"))
}

fn text(side: Option<&str>) -> String {
   let mut text = plain_emoji(side.unwrap_or_default());
   if let Some((end, _)) = text.char_indices().nth(MAX_TEXT) {
      text.truncate(end);
      text.push('…');
   }
   text
}

/// Turns `<:name:123>` and `<a:name:123>` into `:name:`.
fn plain_emoji(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   let mut rest = text;
   while let Some(start) = rest.find('<') {
      out.push_str(&rest[..start]);
      rest = &rest[start..];
      let name = rest.find('>').and_then(|end| {
         let inner = &rest[1..end];
         let (name, id) = inner
            .strip_prefix("a:")
            .or_else(|| inner.strip_prefix(':'))?
            .split_once(':')?;
         let valid = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
         valid.then_some((name, end + 1))
      });
      if let Some((name, end)) = name {
         out.push(':');
         out.push_str(name);
         out.push(':');
         rest = &rest[end..];
      } else {
         out.push('<');
         rest = &rest[1..];
      }
   }
   out.push_str(rest);
   out
}

/// Day of a local Unix time, such as `Tuesday, November 3, 2026`.
fn day(local_secs: i64) -> String {
   let since_epoch = local_secs.div_euclid(86_400);
   let days = since_epoch + 719_468;
   let era = days.div_euclid(146_097);
   let doe = days.rem_euclid(146_097);
   let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let m = if mp < 10 { mp + 3 } else { mp - 9 };
   let y = yoe + era * 400 + i64::from(m <= 2);
   let months = [
      "January",
      "February",
      "March",
      "April",
      "May",
      "June",
      "July",
      "August",
      "September",
      "October",
      "November",
      "December",
   ];
   // The epoch was a Thursday.
   let weekdays = [
      "Thursday",
      "Friday",
      "Saturday",
      "Sunday",
      "Monday",
      "Tuesday",
      "Wednesday",
   ];
   let pick =
      |names: &[&'static str], i: i64| usize::try_from(i).ok().and_then(|i| names.get(i).copied());
   format!(
      "{}, {} {}, {y}",
      pick(&weekdays, since_epoch.rem_euclid(7)).unwrap_or_default(),
      pick(&months, m - 1).unwrap_or_default(),
      doy - (153 * mp + 2) / 5 + 1,
   )
}

/// Time of day of a local Unix time, such as `05:06 PM`.
fn time(local_secs: i64) -> String {
   let minutes = local_secs.rem_euclid(86_400) / 60;
   let (hour, minute) = (minutes / 60, minutes % 60);
   let half = if hour < 12 { "AM" } else { "PM" };
   format!("{:02}:{minute:02} {half}", (hour + 11) % 12 + 1)
}

#[cfg(test)]
mod tests {
   use super::*;

   const HASH: &str = "0123456789abcdef0123456789abcdef";

   fn event(k: &str, before: Option<&str>, after: Option<&str>) -> Event {
      Event {
         at:      0,
         u:       "4194304".to_owned(),
         n:       "zed".to_owned(),
         k:       k.to_owned(),
         before:  before.map(str::to_owned),
         after:   after.map(str::to_owned),
         reason:  None,
         offline: false,
         blocked: false,
      }
   }

   fn joined(side: &[Line]) -> String {
      let lines: Vec<String> = side
         .iter()
         .map(|l| l.iter().map(|p| p.text.as_str()).collect())
         .collect();
      lines.join("\n")
   }

   #[test]
   fn a_long_bio_shows_both_sides() {
      let long = "é".repeat(900);
      let e = event("bio", Some(&long), Some("now <a:hi:12> <3 <:x:y> <:z:9>"));
      let Change::Bio([before, after]) = change(&e) else {
         panic!("not a bio");
      };
      assert_eq!(joined(&before).chars().count(), MAX_TEXT + 1);
      assert!(joined(&before).ends_with('…'));
      assert_eq!(joined(&after), "now :hi: <3 <:x:y> :z:");
   }

   #[test]
   fn lists_newest_first() {
      let events = r#"[{"at":1000,"u":"1","n":"a","k":"unfriended","a":"old"},
         {"at":1790000000000,"u":"2","n":"!b","k":"displayName","b":"x","a":"y"},
         {"at":5000,"u":"x","n":"","k":"avatar"}]"#;
      let all = rows(
         serde_json::from_str(events).unwrap(),
         &Avatars::from([("2".to_owned(), None)]),
         true,
         |_| 0,
      );
      assert_eq!(
         all[0].change,
         Change::Name(["x".to_owned(), "y".to_owned()])
      );
      assert_eq!(all[0].day, "Monday, September 21, 2026");
      assert_eq!(all[0].initial, "B");
      assert_eq!(
         all[0].avatar.as_deref(),
         Some("https://cdn.discordapp.com/embed/avatars/0.png")
      );
      assert_eq!((all[1].id, all[1].initial.as_str()), (None, "?"));
      assert_eq!(all[1].change, Change::Picture([None, None]));
      assert_eq!(
         all[2].change,
         Change::Note("@old \u{b7} Reason unknown".to_owned())
      );
      assert_eq!(all[2].avatar, None);
      assert!(all[2].bad && !all[0].bad);
   }

   #[test]
   fn writes_days_and_times() {
      assert_eq!(day(0), "Thursday, January 1, 1970");
      assert_eq!(day(951_782_400), "Tuesday, February 29, 2000");
      assert_eq!(day(-3_600), "Wednesday, December 31, 1969");
      assert_eq!(time(-3_600), "11:00 PM");
      assert_eq!(time(0), "12:00 AM");
      assert_eq!(time(12 * 3_600 + 540), "12:09 PM");
   }

   #[test]
   fn pictures_only_come_from_discord() {
      let url = |user: &str, hash: Option<&str>| picture_url(user, hash, 64);
      assert_eq!(
         url("4194304", Some(&format!("a_{HASH}"))).unwrap(),
         format!("https://cdn.discordapp.com/avatars/4194304/a_{HASH}.png?size=64")
      );
      assert_eq!(
         url("4194304", None).unwrap(),
         "https://cdn.discordapp.com/embed/avatars/1.png"
      );
      for bad in [
         "../x",
         "a_",
         "abc",
         &format!("{HASH}/"),
         &format!("b_{HASH}"),
      ] {
         assert_eq!(url("1", Some(bad)), None, "{bad}");
      }
      for bad in ["", "+1", "1/2", "@me", "99999999999999999999999"] {
         assert_eq!(url(bad, Some(HASH)), None, "{bad}");
      }
   }

   #[test]
   fn newer_pictures_win() {
      let mut avatars = Avatars::new();
      let mut old = event("avatar", None, Some("old"));
      let new = event("avatar", None, Some("new"));
      old.at = 5;
      learn_from_events(&mut avatars, &[old, new]);
      assert_eq!(avatars["4194304"].as_deref(), Some("old"));
      let users = serde_json::from_str(r#"{"4194304":{"u":"n","g":null,"a":"now"}}"#).unwrap();
      learn_from_users(&mut avatars, users);
      assert_eq!(avatars["4194304"].as_deref(), Some("now"));
   }

   #[test]
   fn tabs_and_titles_follow_the_kind() {
      let shown = |k: &str| {
         let row = &rows(vec![event(k, None, None)], &Avatars::new(), true, |_| 0)[0];
         let tabs: Vec<&str> = Tab::ALL
            .iter()
            .filter(|(tab, _)| row.is_in(*tab))
            .map(|(_, label)| *label)
            .collect();
         (row.title.clone(), tabs.join(" "))
      };
      let is = |title: &str, tabs: &str| (title.to_owned(), tabs.to_owned());
      assert_eq!(shown("bio"), is("Added a bio", "All Bios"));
      assert_eq!(
         shown("avatar"),
         is("Removed their profile picture", "All Pictures")
      );
      assert_eq!(shown("friendAdded"), is("New friend", "All Friends"));
      assert_eq!(
         shown("unfriended"),
         is("No longer your friend", "All Unfriends Friends")
      );
      assert_eq!(shown("later"), is("later", "All"));
   }

   #[test]
   fn tells_why_a_friendship_ended() {
      let read = |json: &str| serde_json::from_str::<Event>(json).unwrap();
      let e = read(r#"{"at":1,"u":"1","n":"Bo","k":"unfriended","a":"bo","r":"deleted","o":true}"#);
      assert_eq!(
         change(&e),
         Change::Note("@bo \u{b7} Deleted account \u{b7} noticed when Discord started".to_owned())
      );
      let e = read(r#"{"at":1,"u":"1","n":"bo","k":"unfriended","a":"bo"}"#);
      assert_eq!(change(&e), Change::Note("Reason unknown".to_owned()));
      let e = read(r#"{"at":1,"u":"1","n":"bo","k":"youRemoved","a":"bo","x":true}"#);
      assert_eq!(
         (change(&e), title(&e).as_str()),
         (Change::None, "You blocked them")
      );
   }
}
