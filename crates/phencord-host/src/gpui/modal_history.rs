//! Personal: window with the list the `profileHistory` plugin publishes. It
//! opens over any page of Discord, not only over User Settings.

use std::{
   collections::BTreeMap,
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
   },
};

use phencord_common::PhencordPaths;
use serde::Deserialize;

use super::{
   actions::Action,
   builder::Builder,
   raw_div::RawDiv,
   state::{
      OPEN_PLUGIN_MODAL,
      PluginModal,
      open_modal,
   },
   style::{
      BtnSize,
      BtnVariant,
      OVERFLOW_HIDDEN,
      POSITION_RELATIVE,
      gpui_frac,
      gpui_px,
   },
};

const PLUGIN_ID: &str = "profileHistory";
/// Panel whose publishing opens the window; it only says what to show, since
/// a plugin call may not run long enough to write a long list.
const PANEL: &str = "window";
const PAGE: usize = 60;
/// Longest side of a change; Discord allows bios of 190 characters, or more for
/// some accounts.
const MAX_TEXT: usize = 400;

#[derive(Debug, Default, Deserialize)]
struct Request {
   #[serde(default)]
   user:    Option<String>,
   #[serde(default)]
   avatars: bool,
}

/// One change, as the plugin stores it.
#[derive(Debug, Deserialize)]
struct Event {
   at:     u64,
   u:      String,
   n:      String,
   k:      String,
   #[serde(default, rename = "b")]
   before: Option<String>,
   #[serde(default, rename = "a")]
   after:  Option<String>,
}

#[derive(Default, Deserialize)]
struct Seed {
   events: Vec<Event>,
}

struct Row {
   name: String,
   date: String,
   text: String,
}

#[derive(Default)]
struct List {
   title: String,
   rows:  Vec<Row>,
   shown: usize,
}

static LIST: LazyLock<Mutex<List>> = LazyLock::new(|| Mutex::new(List::default()));

/// Takes a panel of the plugin and opens the window. Returns `None` for any
/// other panel, else whether it was valid. `stored` reads the plugin's storage.
pub(crate) fn publish(
   plugin_id: &str,
   panel_id: &str,
   json: &str,
   stored: impl Fn() -> BTreeMap<String, String>,
   offset: impl Fn(i64) -> i64,
) -> Option<bool> {
   if plugin_id != PLUGIN_ID || panel_id != PANEL {
      return None;
   }
   let Ok(request) = serde_json::from_str::<Request>(json) else {
      return Some(false);
   };
   let mut events = PhencordPaths::resolve()
      .ok()
      .and_then(|p| std::fs::read(p.root.join("plugin-data").join("history-seed.json")).ok())
      .and_then(|raw| serde_json::from_slice::<Seed>(&raw).ok())
      .unwrap_or_default()
      .events;
   for (_, raw) in stored().iter().filter(|(key, _)| key.starts_with("events")) {
      events.extend(serde_json::from_str::<Vec<Event>>(raw).unwrap_or_default());
   }
   let list = list(events, &request, offset);
   log::info!("history: opened with {} rows", list.rows.len());
   *LIST.lock().unwrap_or_else(PoisonError::into_inner) = list;
   open_modal(PluginModal::History);
   Some(true)
}

fn list(mut events: Vec<Event>, request: &Request, offset: impl Fn(i64) -> i64) -> List {
   events.retain(|e| {
      (request.avatars || e.k != "avatar") && request.user.as_ref().is_none_or(|u| *u == e.u)
   });
   events.sort_by_key(|e| std::cmp::Reverse(e.at));
   let title = match (&request.user, events.first()) {
      (Some(_), Some(e)) => format!("History of {}", e.n),
      _ => "History".to_owned(),
   };
   let rows = events
      .iter()
      .map(|e| {
         let secs = i64::try_from(e.at / 1_000).unwrap_or(0);
         Row {
            name: e.n.clone(),
            date: date(secs.saturating_add(offset(secs))),
            text: describe(e),
         }
      })
      .collect();
   List {
      title,
      rows,
      shown: PAGE,
   }
}

pub(super) fn show_more() {
   LIST.lock().unwrap_or_else(PoisonError::into_inner).shown += PAGE;
}

/// One line for an event, without the date.
fn describe(e: &Event) -> String {
   let v = |x: &Option<String>| {
      let text = x.as_deref().filter(|s| !s.is_empty()).unwrap_or("nothing");
      let text = plain_emoji(&text.replace('\n', " "));
      match text.char_indices().nth(MAX_TEXT) {
         Some((end, _)) => format!("{}…", &text[..end]),
         None => text,
      }
   };
   match e.k.as_str() {
      "avatar" if e.after.is_none() => "removed their avatar".to_owned(),
      "avatar" => "changed their avatar".to_owned(),
      "bio" => format!("bio: {} → {}", v(&e.before), v(&e.after)),
      "displayName" => format!("name: {} → {}", v(&e.before), v(&e.after)),
      "username" => format!("username: {} → {}", v(&e.before), v(&e.after)),
      "friendAdded" => "became your friend".to_owned(),
      "youRemoved" => "you removed them".to_owned(),
      "unfriended" => "is no longer your friend".to_owned(),
      other => other.to_owned(),
   }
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

/// Day of a local Unix time, such as `3 Nov 2026`.
fn date(local_secs: i64) -> String {
   let days = local_secs.div_euclid(86_400) + 719_468;
   let era = days.div_euclid(146_097);
   let doe = days.rem_euclid(146_097);
   let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let m = if mp < 10 { mp + 3 } else { mp - 9 };
   let y = yoe + era * 400 + i64::from(m <= 2);
   let names = [
      "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
   ];
   format!(
      "{} {} {y}",
      doy - (153 * mp + 2) / 5 + 1,
      names[usize::try_from(m - 1).unwrap_or(0)]
   )
}

/// Whether the window is open, which is the only one shown without settings.
pub(crate) fn is_open() -> bool {
   OPEN_PLUGIN_MODAL
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .as_ref()
      .is_some_and(|m| !m.is_closing() && *m.modal() == PluginModal::History)
}

pub(super) fn build_history_card(b: &Builder) -> RawDiv {
   let list = LIST.lock().unwrap_or_else(PoisonError::into_inner);
   let mut card = b.flex_col(b.flex(b.raw_div()));
   card = b.style_div(card, |s| {
      s.position(POSITION_RELATIVE);
      s.size(gpui_px(560.0), gpui_frac(0.8));
      s.max_size(gpui_frac(0.92), gpui_px(760.0));
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.corner_radii(12.0, 12.0, 12.0, 12.0);
      s.bg(b.pal.modal_bg);
      s.border_color(b.pal.modal_border);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
   });
   card = b.occlude(card);

   let mut header = b.style_div(b.v_stack(2.0), |s| {
      s.flex_shrink(0.0);
      s.padding(18.0, 20.0, 14.0, 20.0);
      s.border_widths(0.0, 0.0, 1.0, 0.0);
      s.border_color(b.pal.divider);
   });
   let mut top = b.h_row(12.0, true, false);
   top = b.push_div(
      top,
      b.text_line(&list.title, 20.0, Some(700.0), b.pal.text_strong),
   );
   top = b.push_div(top, b.close_button("pc-history-close"));
   header = b.push_div(header, top);
   header = b.push_div(
      header,
      b.muted_text(&format!("{} changes, newest first", list.rows.len())),
   );
   card = b.push_div(card, header);

   let mut body = b.scroll_v_stack("pc-history-scroll", 0.0, 6.0, 20.0);
   if list.rows.is_empty() {
      body = b.push_div(body, b.muted_text("Nothing yet"));
   }
   for row in list.rows.iter().take(list.shown) {
      let mut item = b.style_div(b.v_stack(2.0), |s| {
         s.flex_shrink(0.0);
         s.padding(10.0, 0.0, 10.0, 0.0);
         s.border_widths(0.0, 0.0, 1.0, 0.0);
         s.border_color(b.pal.divider);
      });
      let mut line = b.h_row(12.0, true, false);
      line = b.push_div(
         line,
         b.text_line(&row.name, 15.0, Some(600.0), b.pal.text_strong),
      );
      line = b.push_div(line, b.text_line(&row.date, 12.0, None, b.pal.text_muted));
      item = b.push_div(item, line);
      item = b.push_div(item, b.body_text(&row.text));
      body = b.push_div(body, item);
   }
   if list.rows.len() > list.shown {
      let wrap = b.style_div(b.h_row(0.0, false, false), |s| {
         s.flex_shrink(0.0);
         s.padding(12.0, 0.0, 12.0, 0.0);
      });
      let more = b.button(
         "pc-history-more",
         "Show older",
         BtnVariant::Secondary,
         BtnSize::Sm,
         Action::HistoryMore,
      );
      body = b.push_div(body, b.push_button(wrap, more));
   }
   b.push_stateful_div(card, body)
}

#[cfg(test)]
mod tests {
   use super::*;

   const EVENTS: &str = r#"[{"at":1000,"u":"1","n":"a","k":"unfriended"},
      {"at":1790000000000,"u":"2","n":"b","k":"bio","b":"x","a":"y"},
      {"at":5000,"u":"2","n":"b","k":"avatar"}]"#;

   #[test]
   fn takes_only_its_own_panel_and_opens() {
      let _guard = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let send = |plugin: &str, panel: &str, json: &str| {
         publish(
            plugin,
            panel,
            json,
            || BTreeMap::from([("events0".to_owned(), EVENTS.to_owned())]),
            |_| 0,
         )
      };
      assert_eq!(send("other", PANEL, "{}"), None);
      assert_eq!(send(PLUGIN_ID, "x", "{}"), None);
      assert_eq!(send(PLUGIN_ID, PANEL, "{"), Some(false));
      assert!(!is_open());
      assert_eq!(send(PLUGIN_ID, PANEL, r#"{"avatars":true}"#), Some(true));
      assert!(is_open());
      crate::gpui::close_modal_immediate();
      assert!(!is_open());
   }

   #[test]
   fn a_long_bio_shows_both_sides() {
      let event = Event {
         at:     0,
         u:      String::new(),
         n:      String::new(),
         k:      "bio".to_owned(),
         before: Some("é".repeat(900)),
         after:  Some("now <a:hi:12> <3 <:x:y> <:z:9>".to_owned()),
      };
      let text = describe(&event);
      assert!(text.ends_with("… → now :hi: <3 <:x:y> :z:"), "{text}");
      assert!(text.chars().count() < 450);
   }

   #[test]
   fn lists_newest_first_and_filters() {
      let make = |json: &str| {
         let request = serde_json::from_str(json).unwrap();
         list(serde_json::from_str(EVENTS).unwrap(), &request, |_| 0)
      };
      let all = make(r#"{"avatars":true}"#);
      assert_eq!(all.rows.len(), 3);
      assert_eq!(all.title, "History");
      assert_eq!(all.rows[0].text, "bio: x → y");
      assert_eq!(all.rows[0].date, "21 Sep 2026");
      assert_eq!(all.rows[2].date, "1 Jan 1970");
      assert_eq!(date(951_782_400), "29 Feb 2000");
      assert_eq!(date(-3_600), "31 Dec 1969");
      let one = make(r#"{"user":"2"}"#);
      assert_eq!((one.rows.len(), one.title.as_str()), (1, "History of b"));
   }
}
