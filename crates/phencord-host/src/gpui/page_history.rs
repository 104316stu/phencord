//! Personal: the list of the `profileHistory` plugin, drawn in place of the
//! contents of Discord's Quests page.

use std::{
   collections::BTreeMap,
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use phencord_common::PhencordPaths;
use serde::Deserialize;

use super::{
   actions::Action,
   builder::Builder,
   raw_div::{
      RawAnyElement,
      RawDiv,
   },
   style::{
      ALIGN_CENTER,
      BtnSize,
      BtnVariant,
      CURSOR_POINTER,
      OVERFLOW_HIDDEN,
      gpui_frac,
      gpui_px,
   },
   symbols::SYMBOLS,
   ui_kit::build_ui,
};
use crate::{
   plugins::api::{
      Ui,
      UiColor,
   },
   theme_hook::Hsla,
};

pub(crate) const PLUGIN_ID: &str = "profileHistory";
/// Panel that reads the list again; the caller then opens the page.
pub(crate) const PANEL_OPEN: &str = "open";
/// Panel that reads the list again, for whoever is shown.
const PANEL_UPDATE: &str = "update";
/// Panel that shows everyone, for a click that opens the page by itself.
const PANEL_EVERYONE: &str = "everyone";
/// Panel that gives the page back to Quests.
const PANEL_QUESTS: &str = "quests";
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
   /// Whether Quests keeps its own row, and the page when opened from there.
   #[serde(default)]
   quests:  bool,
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
   user: String,
   name: String,
   date: String,
   text: String,
}

#[derive(Default)]
struct List {
   /// Whose changes are shown; everyone's when `None`.
   user:  Option<String>,
   rows:  Vec<Row>,
   shown: usize,
}

static LIST: LazyLock<Mutex<List>> = LazyLock::new(|| Mutex::new(List::default()));

/// Whether Quests is still reachable by its own row.
static KEEP_QUESTS: AtomicBool = AtomicBool::new(false);
/// Whether the page was last opened for the history.
static OPENED: AtomicBool = AtomicBool::new(false);
/// Whether the title bar names the page.
static ON_PAGE: AtomicBool = AtomicBool::new(false);

/// Parts of Discord's window the history is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
   /// Below the page's own header, until the whole content is known.
   Page,
   /// The whole content, with a header.
   Content,
   Title,
   Row,
}

/// Whether the history is on screen.
pub(crate) fn is_shown() -> bool {
   replaces_quests() && ON_PAGE.load(Ordering::Relaxed)
}

/// Whether the Quests page shows the history.
pub(crate) fn replaces_quests() -> bool {
   !KEEP_QUESTS.load(Ordering::Relaxed) || OPENED.load(Ordering::Relaxed)
}

/// Follows the title bar, to know when the page is left.
pub(crate) fn saw_title(label: Option<&str>) {
   let on = label == Some("Quests");
   if ON_PAGE.swap(on, Ordering::Relaxed) != on {
      crate::ui_tap::request_refresh();
   }
}

/// Takes a panel of the plugin. Returns `None` for any other panel, else
/// whether it was valid. The lists are read here, since a plugin call may not
/// run long enough to write one. `stored` reads the plugin's storage.
pub(crate) fn publish(
   plugin_id: &str,
   panel_id: &str,
   json: &str,
   stored: impl Fn() -> BTreeMap<String, String>,
   offset: impl Fn(i64) -> i64,
) -> Option<bool> {
   if plugin_id != PLUGIN_ID
      || !matches!(
         panel_id,
         PANEL_OPEN | PANEL_UPDATE | PANEL_EVERYONE | PANEL_QUESTS
      )
   {
      return None;
   }
   let Ok(request) = serde_json::from_str::<Request>(json) else {
      return Some(false);
   };
   KEEP_QUESTS.store(request.quests, Ordering::Relaxed);
   match panel_id {
      PANEL_OPEN | PANEL_EVERYONE => OPENED.store(true, Ordering::Relaxed),
      PANEL_QUESTS => {
         OPENED.store(false, Ordering::Relaxed);
         return Some(true);
      },
      _ => {},
   }
   let mut events = PhencordPaths::resolve()
      .ok()
      .and_then(|p| std::fs::read(p.root.join("plugin-data").join("history-seed.json")).ok())
      .and_then(|raw| serde_json::from_slice::<Seed>(&raw).ok())
      .unwrap_or_default()
      .events;
   for (_, raw) in stored().iter().filter(|(key, _)| key.starts_with("events")) {
      events.extend(serde_json::from_str::<Vec<Event>>(raw).unwrap_or_default());
   }
   let rows = rows(events, request.avatars, offset);
   log::info!("history: {panel_id} with {} rows", rows.len());
   let mut list = LIST.lock().unwrap_or_else(PoisonError::into_inner);
   list.rows = rows;
   if panel_id != PANEL_UPDATE {
      list.user = request.user;
      list.shown = PAGE;
   }
   drop(list);
   Some(true)
}

fn rows(mut events: Vec<Event>, avatars: bool, offset: impl Fn(i64) -> i64) -> Vec<Row> {
   events.retain(|e| avatars || e.k != "avatar");
   events.sort_by_key(|e| std::cmp::Reverse(e.at));
   events
      .iter()
      .map(|e| {
         let secs = i64::try_from(e.at / 1_000).unwrap_or(0);
         Row {
            user: e.u.clone(),
            name: e.n.clone(),
            date: date(secs.saturating_add(offset(secs))),
            text: describe(e),
         }
      })
      .collect()
}

impl List {
   fn of_user(&self) -> Vec<&Row> {
      self
         .rows
         .iter()
         .filter(|r| self.user.as_ref().is_none_or(|u| *u == r.user))
         .collect()
   }
}

pub(super) fn show_more() {
   LIST.lock().unwrap_or_else(PoisonError::into_inner).shown += PAGE;
}

pub(super) fn show_everyone() {
   OPENED.store(true, Ordering::Relaxed);
   let mut list = LIST.lock().unwrap_or_else(PoisonError::into_inner);
   list.user = None;
   list.shown = PAGE;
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

/// A part for this frame, or `None` when Discord's own belongs there.
pub(crate) fn build(part: Part) -> Option<RawAnyElement> {
   let on_page = ON_PAGE.load(Ordering::Relaxed);
   let b = Builder::new(SYMBOLS.get()?);
   let div = match part {
      Part::Row => row(&b, is_shown()),
      _ if !replaces_quests() => return None,
      Part::Page => page(&b),
      // The same box holds the other pages.
      _ if !on_page => return None,
      Part::Content => {
         let bar = b.style_div(b.h_row(12.0, false, false), |s| {
            s.size(gpui_frac(1.0), gpui_px(49.0));
            s.flex_shrink(0.0);
            s.padding(0.0, 16.0, 0.0, 16.0);
            s.border_widths(0.0, 0.0, 1.0, 0.0);
            s.border_color(b.pal.divider);
         });
         let bar = b.push_div(bar, clock(&b, 24.0, b.pal.text_strong));
         let bar = b.push_div(
            bar,
            b.text_line("History", 16.0, Some(600.0), b.pal.text_strong),
         );
         let all = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
            s.size(gpui_frac(1.0), gpui_frac(1.0));
            s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
         });
         let slot = b.style_div(b.raw_div(), |s| {
            s.width(gpui_frac(1.0));
            s.min_height(gpui_px(0.0));
            s.flex_grow(1.0);
            s.flex_shrink(1.0);
            s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
         });
         b.push_div(b.push_div(all, bar), b.push_div(slot, page(&b)))
      },
      Part::Title => {
         let bar = b.push_div(
            b.h_row_auto(8.0, false),
            clock(&b, 18.0, b.pal.text_primary),
         );
         b.push_div(
            bar,
            b.text_line("History", 14.0, Some(500.0), b.pal.text_primary),
         )
      },
   };
   Some(b.div_into_any(div))
}

fn clock(b: &Builder, px: f32, color: Hsla) -> RawDiv {
   let slot = b.style_div(b.raw_div(), |s| {
      s.size(gpui_px(px), gpui_px(px));
      s.flex_shrink(0.0);
   });
   let icon = Ui::Icon {
      icon:  "Clock",
      size:  px,
      color: crate::theme_hook::hsla_to_rgb_u32(color).map(UiColor::Rgb),
   };
   match build_ui(&icon, 0) {
      Some(icon) => b.push_any(slot, icon),
      None => slot,
   }
}

/// A row like those of Discord above the direct messages.
fn row(b: &Builder, selected: bool) -> RawDiv {
   let color = if selected {
      b.pal.text_strong
   } else {
      b.pal.text_muted
   };
   let mut row = b.style_div(b.flex(b.raw_div()), |s| {
      s.size(gpui_frac(1.0), gpui_px(38.0));
      s.padding(0.0, 8.0, 0.0, 8.0);
      s.gap(12.0, 0.0);
      s.align_items(ALIGN_CENTER);
      s.corner_radii(8.0, 8.0, 8.0, 8.0);
      s.cursor(CURSOR_POINTER);
      if selected {
         s.bg([0.0, 0.0, 1.0, 0.08]);
      }
   });
   row = b.push_div(row, clock(b, 20.0, color));
   row = b.push_div(row, b.text_line("History", 16.0, Some(500.0), color));
   // As far from the edge, and from the row above, as Discord's.
   let slot = b.style_div(b.raw_div(), |s| {
      s.width(gpui_frac(1.0));
      s.padding(2.0, 0.0, 0.0, 8.0);
   });
   b.push_div(slot, b.on_mouse_down_action(row, Action::HistoryOpen))
}

fn page(b: &Builder) -> RawDiv {
   let list = LIST.lock().unwrap_or_else(PoisonError::into_inner);
   let rows = list.of_user();
   let mut page = b.flex_col(b.flex(b.raw_div()));
   page = b.style_div(page, |s| {
      s.size(gpui_frac(1.0), gpui_frac(1.0));
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
   });

   let mut body = b.scroll_v_stack("pc-history-scroll", 0.0, 20.0, 24.0);
   let mut top = b.style_div(b.h_row(12.0, true, false), |s| {
      s.flex_shrink(0.0);
      s.padding(0.0, 0.0, 8.0, 0.0);
   });
   let title = match (&list.user, rows.first()) {
      (Some(_), Some(row)) => format!("{} \u{2014} {}", row.name, rows.len()),
      _ => format!("All changes \u{2014} {}", rows.len()),
   };
   top = b.push_div(
      top,
      b.text_line(&title, 14.0, Some(500.0), b.pal.text_primary),
   );
   if list.user.is_some() {
      top = b.push_button(
         top,
         b.button(
            "pc-history-everyone",
            "Show everyone",
            BtnVariant::Secondary,
            BtnSize::Sm,
            Action::HistoryEveryone,
         ),
      );
   }
   body = b.push_div(body, top);
   for row in rows.iter().take(list.shown) {
      let mut item = b.style_div(b.v_stack(2.0), |s| {
         s.flex_shrink(0.0);
         s.padding(11.0, 0.0, 11.0, 0.0);
         s.border_widths(1.0, 0.0, 0.0, 0.0);
         s.border_color(b.pal.divider);
      });
      let mut line = b.h_row(12.0, true, false);
      line = b.push_div(
         line,
         b.text_line(&row.name, 16.0, Some(600.0), b.pal.text_strong),
      );
      line = b.push_div(line, b.text_line(&row.date, 12.0, None, b.pal.text_muted));
      item = b.push_div(item, line);
      item = b.push_div(item, b.text_line(&row.text, 14.0, None, b.pal.text_muted));
      body = b.push_div(body, item);
   }
   if rows.len() > list.shown {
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
   b.push_stateful_div(page, body)
}

#[cfg(test)]
mod tests {
   use super::*;

   const EVENTS: &str = r#"[{"at":1000,"u":"1","n":"a","k":"unfriended"},
      {"at":1790000000000,"u":"2","n":"b","k":"bio","b":"x","a":"y"},
      {"at":5000,"u":"2","n":"b","k":"avatar"}]"#;

   #[test]
   fn keeps_the_filter_until_everyone_is_asked_for() {
      let send = |plugin: &str, panel: &str, json: &str| {
         publish(
            plugin,
            panel,
            json,
            || BTreeMap::from([("events0".to_owned(), EVENTS.to_owned())]),
            |_| 0,
         )
      };
      let shown = || {
         let list = LIST.lock().unwrap();
         (list.user.clone(), list.of_user().len())
      };
      assert_eq!(send("other", PANEL_UPDATE, "{}"), None);
      assert_eq!(send(PLUGIN_ID, "x", "{}"), None);
      assert_eq!(send(PLUGIN_ID, PANEL_UPDATE, "{"), Some(false));
      assert_eq!(
         send(PLUGIN_ID, PANEL_OPEN, r#"{"user":"2","avatars":true}"#),
         Some(true)
      );
      assert_eq!(shown(), (Some("2".to_owned()), 2));
      assert_eq!(
         send(PLUGIN_ID, PANEL_UPDATE, r#"{"avatars":false}"#),
         Some(true)
      );
      assert_eq!(shown(), (Some("2".to_owned()), 1));
      assert_eq!(
         send(PLUGIN_ID, PANEL_EVERYONE, r#"{"avatars":true}"#),
         Some(true)
      );
      assert_eq!(shown(), (None, 3));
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
   fn lists_newest_first() {
      let all = rows(serde_json::from_str(EVENTS).unwrap(), true, |_| 0);
      assert_eq!(all[0].text, "bio: x → y");
      assert_eq!(all[0].date, "21 Sep 2026");
      assert_eq!(all[2].date, "1 Jan 1970");
      assert_eq!(date(951_782_400), "29 Feb 2000");
      assert_eq!(date(-3_600), "31 Dec 1969");
   }
}
