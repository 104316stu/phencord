//! Personal: the list of the `profileHistory` plugin, on a page of its own
//! (`crate::own_page`), and the row that leads there.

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
      POSITION_ABSOLUTE,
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
/// Rows shown at first, and added by "Show older".
const PAGE: usize = 30;

#[derive(Debug, Default, Deserialize)]
struct Request {
   #[serde(default)]
   user:    Option<String>,
   #[serde(default)]
   avatars: bool,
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

pub(super) use bio::written;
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

/// Whether the page is open.
static ON_PAGE: AtomicBool = AtomicBool::new(false);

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
   ON_PAGE.load(Ordering::Relaxed)
}

/// Follows whether Discord shows the page, told with every title bar drawn.
pub(crate) fn page_open(on: bool) {
   if ON_PAGE.swap(on, Ordering::Relaxed) == on {
      return;
   }
   log::info!("history: page {}", if on { "opened" } else { "left" });
   if !on {
      super::select_text::pressed();
      stop_typing();
      let mut list = LIST.lock().unwrap_or_else(PoisonError::into_inner);
      list.large = None;
      list.scroll.forget();
      drop(list);
      native_input::sync_typing();
   }
   crate::ui_tap::request_refresh();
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
   if plugin_id != PLUGIN_ID || !matches!(panel_id, PANEL_OPEN | PANEL_UPDATE | PANEL_EVERYONE) {
      return None;
   }
   let Ok(request) = serde_json::from_str::<Request>(json) else {
      return Some(false);
   };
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
   LIST
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .start(None);
}

pub(super) fn show_person(user: u64) {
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

/// The page: a header like those of Discord, and the list below it.
pub(crate) fn build_page() -> Option<RawAnyElement> {
   let b = Builder::new(SYMBOLS.get()?);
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
   let all = b.push_div(b.push_div(all, bar), b.push_div(slot, view::page(&b)));
   Some(b.div_into_any(viewer::with_picture(&b, all)))
}

/// The row that leads to the page, or `None` where there is no page.
pub(crate) fn build_row() -> Option<RawAnyElement> {
   if !crate::own_page::is_available() {
      return None;
   }
   let b = Builder::new(SYMBOLS.get()?);
   let zoom = crate::theme_paint::Screen::now().map_or(1.0, |screen| screen.zoom());
   Some(b.div_into_any(row(&b, is_shown(), zoom)))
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

/// Of what waits for the mouse. Discord could leave out what has none at all,
/// and then never notice the mouse on it.
const FAINT: f32 = 0.01;

/// A row like those of Discord above the direct messages, which grow with its
/// `zoom`.
fn row(b: &Builder, selected: bool, zoom: f32) -> RawDiv {
   let row = b.style_div(b.raw_div(), |s| {
      s.size(gpui_frac(1.0), gpui_px(38.0 * zoom));
      s.cursor(CURSOR_POINTER);
   });
   let row = b.label(row, "History");
   let row = if selected {
      let bg = Some(b.pal.item_bg_active);
      b.push_div(row, row_content(b, b.pal.item_text_active, bg, zoom))
   } else {
      // An icon takes no other colour under the mouse, so the whole content is
      // there twice.
      let idle = row_content(b, b.pal.text_muted, None, zoom);
      let idle = b.hover(idle, "pc-history-idle", |s| s.opacity(0.0));
      let bg = Some(b.pal.item_bg_hover);
      let lit = b.style_div(row_content(b, b.pal.item_text_hover, bg, zoom), |s| {
         s.opacity(FAINT);
      });
      let lit = b.hover(lit, "pc-history-lit", |s| s.opacity(1.0));
      b.push_div(b.push_div(row, idle), lit)
   };
   // 40 below the row above, as Discord's.
   let slot = b.style_div(b.raw_div(), |s| {
      s.width(gpui_frac(1.0));
      s.padding(zoom, 0.0, 0.0, 8.0 * zoom);
   });
   b.push_div(slot, b.on_click_action(row, Action::HistoryOpen))
}

/// The icon and the name, over all of the row.
fn row_content(b: &Builder, color: Hsla, bg: Option<Hsla>, zoom: f32) -> RawDiv {
   let content = b.style_div(b.flex(b.raw_div()), |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, 0.0, 0.0, 0.0);
      s.size(gpui_frac(1.0), gpui_frac(1.0));
      s.padding(0.0, 8.0 * zoom, 0.0, 8.0 * zoom);
      s.gap(12.0 * zoom, 0.0);
      s.align_items(ALIGN_CENTER);
      let corner = 8.0 * zoom;
      s.corner_radii(corner, corner, corner, corner);
      if let Some(bg) = bg {
         s.bg(bg);
      }
   });
   let content = b.push_div(content, clock(b, 20.0 * zoom, color));
   b.push_div(
      content,
      b.text_line("History", 16.0 * zoom, Some(500.0), color),
   )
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
