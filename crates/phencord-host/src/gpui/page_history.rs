//! Personal: the list of the `profileHistory` plugin, drawn in place of the
//! contents of Discord's Quests page.

mod bio;
mod diff;
mod list;
mod markdown;
mod model;
mod saved;
mod search;
mod view;
mod viewer;

use std::{
   collections::BTreeMap,
   sync::{
      Arc,
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use list::{
   Bios,
   Info,
   Scroll,
};
use model::{
   Avatars,
   Event,
   Row,
   Seed,
   Tab,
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
      CURSOR_POINTER,
      OVERFLOW_HIDDEN,
      gpui_frac,
      gpui_px,
   },
   symbols::SYMBOLS,
   ui_kit::build_ui,
};
use crate::{
   native_input::{
      self,
      InputField,
   },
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
/// Rows shown at first, and added by "Show older".
const PAGE: usize = 30;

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

/// Cheap to clone, so that a frame is drawn from a copy: other threads never
/// wait for Discord, nor does Discord run with the list locked.
#[derive(Clone, Default)]
struct List {
   /// Whose changes are shown; everyone's when `None`.
   user:   Option<String>,
   tab:    Tab,
   /// What is searched for, as it was typed.
   query:  String,
   rows:   Arc<Vec<Row>>,
   /// Of each row, in the same order.
   info:   Arc<Vec<Info>>,
   /// Places in `rows` of what `user`, `tab` and `query` leave.
   listed: Arc<Vec<usize>>,
   shown:  usize,
   scroll: Scroll,
   bios:   Bios,
   /// The picture shown large, over the list.
   large:  Option<viewer::Large>,
}

pub(crate) use viewer::close_picture;
pub(super) use viewer::{
   close_menu,
   copy_image,
   open_menu,
   save_image,
   show_picture,
   zoom_picture,
};

static LIST: LazyLock<Mutex<List>> = LazyLock::new(|| Mutex::new(List::default()));

/// The list as it is now.
fn current() -> List {
   LIST.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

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
   /// The icon in front of the name of the page.
   TitleIcon,
   Row,
}

/// Whether a picture is shown large.
pub(crate) fn is_picture_open() -> bool {
   is_shown()
      && LIST
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .large
         .is_some()
}

/// Whether the history is on screen.
pub(crate) fn is_shown() -> bool {
   replaces_quests() && ON_PAGE.load(Ordering::Relaxed)
}

/// Whether the Quests page shows the history.
pub(crate) fn replaces_quests() -> bool {
   !KEEP_QUESTS.load(Ordering::Relaxed) || OPENED.load(Ordering::Relaxed)
}

/// Follows the name of the page in the title bar, which tells when the page is
/// left. Returns the name to show instead.
///
/// `text` is what is drawn: the element around it has the same as its label,
/// but only while a program for accessibility is connected to Discord.
pub(crate) fn title(text: &str) -> Option<&'static str> {
   let on = text == "Quests";
   if ON_PAGE.swap(on, Ordering::Relaxed) != on {
      log::info!("history: page {}", if on { "opened" } else { "left" });
      if !on {
         stop_typing();
         let mut list = LIST.lock().unwrap_or_else(PoisonError::into_inner);
         list.large = None;
         list.scroll.forget();
         drop(list);
         native_input::sync_typing();
      }
      crate::ui_tap::request_refresh();
   }
   is_shown().then_some("History")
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
   let seed = PhencordPaths::resolve()
      .ok()
      .and_then(|p| std::fs::read(p.root.join("plugin-data").join("history-seed.json")).ok())
      .and_then(|raw| serde_json::from_slice::<Seed>(&raw).ok())
      .unwrap_or_default();
   let stored = stored();
   let mut events = seed.events;
   let mut newer: Vec<Event> = Vec::new();
   for (_, raw) in stored.iter().filter(|(key, _)| key.starts_with("events")) {
      newer.extend(serde_json::from_str::<Vec<Event>>(raw).unwrap_or_default());
   }
   // From the oldest source to the newest.
   let mut avatars = Avatars::new();
   model::learn_from_events(&mut avatars, &events);
   model::learn_from_users(&mut avatars, seed.users);
   model::learn_from_events(&mut avatars, &newer);
   for (_, raw) in stored.iter().filter(|(key, _)| key.starts_with("users")) {
      model::learn_from_users(&mut avatars, serde_json::from_str(raw).unwrap_or_default());
   }
   events.append(&mut newer);
   saved::keep(model::wanted(&avatars, &events));
   let rows = model::rows(events, &avatars, request.avatars, offset);
   log::info!("history: {panel_id} with {} rows", rows.len());
   let info = rows.iter().map(Info::of).collect();
   if panel_id != PANEL_UPDATE {
      stop_typing();
   }
   let mut list = LIST.lock().unwrap_or_else(PoisonError::into_inner);
   if panel_id != PANEL_UPDATE {
      list.start(request.user);
   }
   list.set_rows(rows, info);
   drop(list);
   // Discord draws an open page again only when asked to.
   if is_shown() {
      crate::ui_tap::request_refresh();
   }
   Some(true)
}

/// Gives the keys back to Discord.
fn stop_typing() {
   if native_input::is_focused(InputField::HistorySearch) {
      native_input::blur();
   }
}

/// Lists only what has `query` in it.
pub(crate) fn search(query: &str) {
   LIST
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .search(query);
}

pub(crate) fn searched() -> String {
   LIST
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .query
      .clone()
}

/// Follows the mouse wheel over Discord's main window, `steps` downwards, to
/// draw more rows before the end is reached.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn scrolled(steps: f32) {
   if is_shown()
      && !crate::settings::is_open()
      && LIST.try_lock().is_ok_and(|mut list| list.scrolled(steps))
   {
      crate::ui_tap::request_refresh();
   }
}

/// Shows all of a bio, or only its start.
pub(super) fn toggle_bio(key: u64) {
   LIST
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .toggle_bio(key);
}

pub(super) fn toggle_bio_format(key: u64) {
   LIST
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .toggle_bio_format(key);
}

pub(super) fn show_more() {
   LIST.lock().unwrap_or_else(PoisonError::into_inner).shown += PAGE;
}

pub(super) fn show_everyone() {
   OPENED.store(true, Ordering::Relaxed);
   LIST
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .start(None);
}

pub(super) fn show_person(user: u64) {
   OPENED.store(true, Ordering::Relaxed);
   LIST
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .start(Some(user.to_string()));
}

/// Whether there is something to show about `user`.
pub(super) fn knows(user: u64) -> bool {
   let user = user.to_string();
   let rows = current().rows;
   rows.iter().any(|row| row.user == user)
}

/// Opens a saved picture with the program for pictures, anything else in the
/// browser.
pub(super) fn open_link(url: &str) {
   let Some(file) = saved::file_of(url) else {
      let _ = crate::actions::open_url(url);
      return;
   };
   if let Err(error) = std::process::Command::new("explorer.exe").arg(file).spawn() {
      log::warn!("history: could not open a picture: {error}");
   }
}

/// The address to share: that of Discord for a picture saved on this PC.
pub(super) fn public_link(url: String) -> String {
   saved::public(&url).unwrap_or(url)
}

/// Lists only the changes of a tab, given by its place in [`Tab::ALL`].
pub(super) fn show_tab(index: u8) {
   if let Some((tab, _)) = Tab::ALL.get(usize::from(index)) {
      LIST
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .set_tab(*tab);
   }
}

/// A part for this frame, or `None` when Discord's own belongs there.
pub(crate) fn build(part: Part) -> Option<RawAnyElement> {
   let on_page = ON_PAGE.load(Ordering::Relaxed);
   let b = Builder::new(SYMBOLS.get()?);
   let div = match part {
      Part::Row => row(&b, is_shown()),
      _ if !replaces_quests() => return None,
      Part::Page => viewer::with_picture(&b, view::page(&b, true)),
      // The same box holds the other pages.
      _ if !on_page => return None,
      Part::Content => {
         let bar = b.style_div(b.h_row(8.0, false, false), |s| {
            s.size(gpui_frac(1.0), gpui_px(49.0));
            s.flex_shrink(0.0);
            s.padding(0.0, view::GUTTER, 0.0, view::GUTTER);
            s.border_widths(0.0, 0.0, 1.0, 0.0);
            s.border_color(b.pal.divider);
         });
         let bar = b.push_div(bar, clock(&b, 20.0, b.pal.text_strong));
         let bar = b.push_div(
            bar,
            b.text_line("History", 16.0, Some(600.0), b.pal.text_strong),
         );
         let line = b.style_div(b.raw_div(), |s| {
            s.size(gpui_px(1.0), gpui_px(24.0));
            s.flex_shrink(0.0);
            s.margin(0.0, 4.0, 0.0, 4.0);
            s.bg(b.pal.divider);
         });
         let bar = view::tools(&b, b.push_div(bar, line));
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
         let all = b.push_div(
            b.push_div(all, bar),
            b.push_div(slot, view::page(&b, false)),
         );
         viewer::with_picture(&b, all)
      },
      Part::TitleIcon => clock(&b, 18.0, b.pal.text_primary),
   };
   Some(b.div_into_any(div))
}

fn clock(b: &Builder, px: f32, color: Hsla) -> RawDiv {
   icon(b, "Clock", px, color).unwrap_or_else(|| icon_slot(b, px))
}

fn icon_slot(b: &Builder, px: f32) -> RawDiv {
   b.style_div(b.raw_div(), |s| {
      s.size(gpui_px(px), gpui_px(px));
      s.flex_shrink(0.0);
   })
}

/// One of Discord's icons, or `None` when it has none of this name.
fn icon(b: &Builder, name: &'static str, px: f32, color: Hsla) -> Option<RawDiv> {
   let icon = build_ui(
      &Ui::Icon {
         icon:  name,
         size:  px,
         color: crate::theme_hook::hsla_to_rgb_u32(color).map(UiColor::Rgb),
      },
      0,
   )?;
   Some(b.push_any(icon_slot(b, px), icon))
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
   b.push_div(slot, b.on_click_action(row, Action::HistoryOpen))
}

#[cfg(test)]
mod tests {
   use super::*;

   const EVENTS: &str = r#"[{"at":1000,"u":"1","n":"a","k":"unfriended"},
      {"at":1790000000000,"u":"2","n":"b","k":"bio","b":"x","a":"y"},
      {"at":5000,"u":"2","n":"b","k":"avatar"}]"#;

   #[test]
   fn keeps_the_filter_until_everyone_is_asked_for() {
      let _guard = native_input::INPUT_TEST_LOCK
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
      let shown = || {
         let list = LIST.lock().unwrap();
         (list.user.clone(), list.listed.len())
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
}
