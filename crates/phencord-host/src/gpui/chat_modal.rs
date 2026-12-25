//! What the buttons of the `translate`, `sendTimestamps` and `silentTyping`
//! plugins in the chat bar do, and the windows they open over Discord's main
//! window. They look and behave as in Vencord.
//!
//! The plugins only draw the buttons: a plugin can neither draw such a window
//! nor change its own settings.

mod button;
mod edits;
mod form;
mod languages;
mod permissions;
mod permissions_view;
mod sending;
mod stream_preview;
mod time;
mod translation;
mod view;

use std::{
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::{
      SystemTime,
      UNIX_EPOCH,
   },
};

pub(crate) use button::{
   Extra as ButtonExtra,
   build as build_button,
   extra as button_extra,
};
pub(crate) use permissions::publish as publish_permissions;
use phencord_common::PhencordPaths;
pub(crate) use sending::translate_sent;
pub(crate) use stream_preview::open as open_stream_preview;
pub(crate) use time::Key;
use time::{
   Field,
   Month,
   STYLES,
};
pub(crate) use view::build;

use super::{
   cache::{
      cached_config,
      mutate_config_save_only,
   },
   mutual_groups,
   notices,
   popups,
   spotify_player,
   symbols::supports_floating_modal,
};
use crate::plugins::api::actions::ToastKind;

const TRANSLATE: &str = "translate";
const SEND_TIMESTAMPS: &str = "sendTimestamps";
const SILENT_TYPING: &str = "silentTyping";
const AUTO_TRANSLATE: &str = "autoTranslate";
const ALERT_DISMISSED: &str = "dismissedAutoTranslateAlert";

/// What a click on a button of the chat bar asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Click {
   OpenTranslate,
   ToggleAutoTranslate,
   OpenTimestamps,
   ToggleSilentTyping,
}

impl Click {
   fn of(plugin_id: &str, action_id: &str, shift: bool) -> Option<Self> {
      Some(match (plugin_id, action_id) {
         (TRANSLATE, "translate.chatbar") if shift => Self::ToggleAutoTranslate,
         (TRANSLATE, "translate.chatbar") => Self::OpenTranslate,
         (SEND_TIMESTAMPS, "sendTimestamps.open") => Self::OpenTimestamps,
         (SILENT_TYPING, "silentTyping.toggle") => Self::ToggleSilentTyping,
         _ => return None,
      })
   }
}

/// A control of the windows, or of the buttons themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Control {
   Close,
   /// The right click on the translate button.
   ToggleAutoTranslate,
   /// The switch in the translate window.
   AutoTranslate,
   /// A language, by its setting.
   Language(&'static str),
   DisableAutoTranslate,
   DismissAlert,
   /// The translation under the message with this id.
   DismissTranslation(u64),
   /// Not in a window: a popup in the corner.
   Popup(popups::Control),
   /// Not in a window either: the Spotify player.
   Player(spotify_player::Control),
   /// Goes to the group with this id.
   OpenGroup(u64),
   /// Shows all groups in the profile in this view, or only the first ones.
   MoreGroups(u64),
   /// The notice with this number at the top of the window.
   DismissNotice(u64),
   /// The button in the settings of the plugin.
   OpenTranslate,
   /// A part of the date and time.
   Part(u8),
   Calendar,
   CalendarMonth(bool),
   CalendarDay(u8),
   /// A place in [`STYLES`].
   Style(u8),
   Copy,
   Insert,
   /// A role or member in the window with the permissions, or a version in the
   /// one with the edits.
   Entry(u16),
   /// The edits of the message with this id.
   OpenEdits(u64),
}

/// The window for a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Picker {
   field:    Field,
   style:    char,
   calendar: Option<Month>,
}

impl Default for Picker {
   fn default() -> Self {
      Self {
         field:    Field::default(),
         style:    'f',
         calendar: None,
      }
   }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Window {
   Translate,
   /// Tells that auto translate was turned on.
   AutoTranslateOn,
   Timestamps(Picker),
   /// The permissions last published, with one of the entries chosen.
   Permissions {
      chosen: u16,
   },
   /// The preview last asked for.
   StreamPreview,
   /// What a message said before, with one of the versions chosen.
   Edits {
      message: u64,
      chosen:  u16,
   },
}

/// What else a control does, apart from changing the window.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Effect {
   None,
   Set(&'static str, &'static str, bool),
   Copy(String),
   Insert(String),
}

/// The current time and how far the local zone is from UTC, both in seconds.
#[derive(Clone, Copy)]
struct Clock {
   now:    i64,
   offset: fn(i64) -> i64,
}

impl Clock {
   fn live() -> Self {
      Self {
         now:    SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64),
         offset: |at| crate::wasm_bridge::local_utc_offset(at).map_or(0, i64::from),
      }
   }

   fn wall(self) -> i64 {
      self.now + (self.offset)(self.now)
   }

   fn utc(self, wall: i64) -> i64 {
      let near = wall - (self.offset)(wall);
      wall - (self.offset)(near)
   }
}

impl Picker {
   /// The chosen time, in the local zone; the current one until it is typed.
   fn wall(&self, clock: Clock) -> i64 {
      self.field.wall().unwrap_or_else(|| clock.wall())
   }

   fn unix(&self, clock: Clock) -> i64 {
      self.field.wall().map_or(clock.now, |wall| clock.utc(wall))
   }

   fn markdown(&self, clock: Clock) -> String {
      format!("<t:{}:{}>", self.unix(clock), self.style)
   }

   fn label(&self, style: char, clock: Clock) -> String {
      match style {
         'R' => time::relative(self.unix(clock) - clock.now),
         _ => time::shown(self.wall(clock), style),
      }
   }
}

/// A time in the local zone, with its date and day of the week, as Discord
/// writes it.
pub(crate) fn full_date(unix: i64) -> String {
   form::Form::live().full(unix + (Clock::live().offset)(unix))
}

/// Learns how Discord writes times from `text`, which is `unix` in full.
/// Returns whether it is that time.
pub(crate) fn learn_date(text: &str, unix: i64) -> bool {
   form::learn(text, unix + (Clock::live().offset)(unix))
}

/// Runs a control on the open window.
fn control(open: &mut Option<Window>, control: Control, clock: Clock) -> Effect {
   let window = match (control, open.as_mut()) {
      (Control::Close, _) => {
         *open = None;
         return Effect::None;
      },
      (Control::DisableAutoTranslate, _) => {
         *open = None;
         return Effect::Set(TRANSLATE, AUTO_TRANSLATE, false);
      },
      (
         Control::Entry(entry),
         Some(Window::Permissions { chosen } | Window::Edits { chosen, .. }),
      ) => {
         *chosen = entry;
         return Effect::None;
      },
      (_, window) => window,
   };
   let Some(Window::Timestamps(picker)) = window else {
      return Effect::None;
   };
   match control {
      Control::Part(part) => picker.field.focus(Some(usize::from(part))),
      Control::Calendar => {
         picker.field.focus(None);
         picker.calendar = match picker.calendar {
            Some(_) => None,
            None => Some(Month::of(picker.wall(clock))),
         };
      },
      Control::CalendarMonth(on) => {
         picker.calendar = picker.calendar.map(|month| month.step(on));
      },
      Control::CalendarDay(day) => {
         let wall = picker
            .calendar
            .and_then(|month| month.at(u32::from(day), picker.wall(clock)));
         if let Some(wall) = wall {
            picker.field.set(wall);
         }
      },
      Control::Style(index) => {
         if let Some(style) = STYLES.get(usize::from(index)) {
            picker.style = *style;
         }
      },
      Control::Copy => return Effect::Copy(picker.markdown(clock)),
      Control::Insert => {
         let text = format!("{} ", picker.markdown(clock));
         *open = None;
         return Effect::Insert(text);
      },
      _ => {},
   }
   Effect::None
}

/// The window after auto translate went to `on`. Only the button tells of it,
/// and only until that is dismissed for good.
fn after_toggle(on: bool, dismissed: bool) -> Option<Window> {
   (on && !dismissed).then_some(Window::AutoTranslateOn)
}

static OPEN: Mutex<Option<Window>> = Mutex::new(None);
static IS_OPEN: AtomicBool = AtomicBool::new(false);
/// Whether Discord drew the window. Keys stay with Discord until then, so a
/// window that never shows takes none.
static IS_DRAWN: AtomicBool = AtomicBool::new(false);

/// Changes the open window, then draws it again.
fn change<R>(run: impl FnOnce(&mut Option<Window>) -> R) -> R {
   let (result, is_open) = {
      let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
      let result = run(&mut open);
      (result, open.is_some())
   };
   if !is_open || !IS_OPEN.load(Ordering::Acquire) {
      IS_DRAWN.store(false, Ordering::Release);
   }
   IS_OPEN.store(is_open, Ordering::Release);
   crate::native_input::sync_typing();
   crate::ui_tap::request_refresh();
   result
}

fn show(window: Window) {
   if !supports_floating_modal() {
      log::warn!("chat: this Discord cannot show the window of a plugin");
      return;
   }
   crate::native_input::ensure_ui_thread_hook();
   change(|open| *open = Some(window));
}

/// Whether a window is open, for the frame being laid out.
pub(crate) fn is_open() -> bool {
   IS_OPEN.load(Ordering::Acquire)
}

/// Tells whether Discord took the window for the frame being laid out.
pub(crate) fn drawn(yes: bool) {
   IS_DRAWN.store(yes, Ordering::Release);
}

/// Whether the keys belong to the window and not to Discord.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn takes_keys() -> bool {
   is_open() && IS_DRAWN.load(Ordering::Acquire)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn close() {
   change(|open| *open = None);
}

/// A key for the date and time.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn press(key: Key) {
   change(|open| {
      if let Some(Window::Timestamps(picker)) = open {
         picker.field.press(key, Clock::live().wall());
      }
   });
}

fn setting(plugin_id: &str, key: &str, default: bool) -> bool {
   PhencordPaths::resolve().map_or(default, |paths| {
      cached_config(&paths).plugin_setting_bool(plugin_id, key, default)
   })
}

fn save(plugin_id: &str, key: &str, value: serde_json::Value) {
   if let Some((generation, config)) = mutate_config_save_only(false, |config| {
      config.set_plugin_setting(plugin_id, key, value);
   }) {
      crate::wasm_bridge::enqueue_sync_config(generation, config);
   }
}

fn set_auto_translate(on: bool, how: &str) {
   log::info!("translate: auto translate is now {on}, by the {how}");
   save(TRANSLATE, AUTO_TRANSLATE, on.into());
}

fn toggle_auto_translate(how: &str) {
   let on = !setting(TRANSLATE, AUTO_TRANSLATE, false);
   set_auto_translate(on, how);
   if let Some(window) = after_toggle(on, setting(TRANSLATE, ALERT_DISMISSED, false)) {
      show(window);
   }
}

/// Takes a click on a button of the chat bar. Returns whether it was one of
/// these.
pub(crate) fn clicked(plugin_id: &str, action_id: &str, shift: bool) -> bool {
   let Some(click) = Click::of(plugin_id, action_id, shift) else {
      return false;
   };
   match click {
      Click::OpenTranslate => show(Window::Translate),
      Click::ToggleAutoTranslate => toggle_auto_translate("click with Shift"),
      Click::OpenTimestamps => show(Window::Timestamps(Picker::default())),
      Click::ToggleSilentTyping => {
         let on = !setting(SILENT_TYPING, "isEnabled", true);
         save(SILENT_TYPING, "isEnabled", on.into());
      },
   }
   true
}

/// Runs a control that has no value.
pub(super) fn run(pressed: Control) {
   match pressed {
      Control::ToggleAutoTranslate => return toggle_auto_translate("right click"),
      Control::DismissTranslation(message) => return translation::dismiss(message),
      Control::Popup(control) => return popups::run(control),
      Control::Player(control) => return spotify_player::run(control),
      Control::OpenGroup(id) => {
         let _ = crate::actions::navigate(&format!("/channels/@me/{id}"), |_, _| true);
         return;
      },
      Control::MoreGroups(view) => return mutual_groups::toggle_all(view),
      Control::DismissNotice(number) => return notices::dismiss(number),
      Control::OpenTranslate => return show(Window::Translate),
      Control::OpenEdits(message) => return edits::open(message),
      Control::DismissAlert => {
         let on = !setting(TRANSLATE, ALERT_DISMISSED, false);
         save(TRANSLATE, ALERT_DISMISSED, on.into());
      },
      _ => {},
   }
   match change(|open| control(open, pressed, Clock::live())) {
      Effect::None => {},
      Effect::Set(plugin_id, key, on) => save(plugin_id, key, on.into()),
      Effect::Copy(text) => {
         if crate::actions::copy_text(&text) {
            let _ = crate::actions::toast("Copied to clipboard!", ToastKind::Success);
         }
      },
      Effect::Insert(text) => {
         let _ = crate::actions::composer_insert(&text, true);
      },
   }
}

/// Takes the new state of a switch.
pub(super) fn switched(switch: Control, on: bool) {
   if switch == Control::AutoTranslate {
      set_auto_translate(on, "switch");
      change(|_| ());
   }
}

/// Takes the choice in a list.
pub(super) fn selected(list: Control, value: &str) {
   if let Control::Language(key) = list {
      save(TRANSLATE, key, value.into());
      change(|_| ());
   }
}

/// Opens the timestamp picker as if Discord had drawn it, on its month.
#[cfg(all(test, target_os = "windows"))]
pub(crate) fn open_for_tests(drawn: bool) {
   change(|open| {
      let mut picker = Picker::default();
      picker.field.focus(Some(0));
      *open = Some(Window::Timestamps(picker));
   });
   IS_DRAWN.store(drawn, Ordering::Release);
}

/// What the parts of the date and time show.
#[cfg(all(test, target_os = "windows"))]
pub(crate) fn typed_for_tests() -> Option<String> {
   match *OPEN.lock().unwrap_or_else(PoisonError::into_inner) {
      Some(Window::Timestamps(picker)) => {
         Some(
            (0..6)
               .map(|part| picker.field.text(part))
               .collect::<Vec<_>>()
               .join(" "),
         )
      },
      _ => None,
   }
}

#[cfg(test)] mod tests;
