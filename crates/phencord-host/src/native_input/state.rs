//! Shared cross-platform focus state, UTF-8 length bounds, sanitization, and
//! key-edit reducer.

use std::sync::{
   LazyLock,
   Mutex,
   PoisonError,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

/// Maximum UTF-8 byte length accepted by any native Phencord text input
/// (prevents OOM / huge `config.json`).
pub const MAX_INPUT_BYTES: usize = 16_384;

fn truncate_utf8_to_max(s: &str, max_bytes: usize) -> String {
   if s.len() <= max_bytes {
      return s.to_owned();
   }
   let mut end = max_bytes;
   while end > 0 && !s.is_char_boundary(end) {
      end -= 1;
   }
   s[..end].to_owned()
}

#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
fn collect_sanitized_capped(
   src: &str,
   multiline: bool,
   strip_pua: bool,
   max_bytes: usize,
) -> String {
   if max_bytes == 0 || src.is_empty() {
      return String::new();
   }
   let mut out = String::with_capacity(src.len().min(max_bytes));
   let mut chars = src.chars().peekable();
   while let Some(mut c) = chars.next() {
      if c == '\r' {
         if chars.peek() == Some(&'\n') {
            let _ = chars.next();
         }
         c = '\n';
      }
      if strip_pua && ('\u{F700}'..='\u{F8FF}').contains(&c) {
         continue;
      }
      if c.is_control() && !(multiline && c == '\n') {
         continue;
      }
      if out.len() + c.len_utf8() > max_bytes {
         break;
      }
      out.push(c);
   }
   out
}

/// Decodes a Windows UTF-16 `WM_CHAR` / `WM_IME_CHAR` code unit stream
/// (including surrogate pairs).
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(super) fn decode_win_utf16_unit(unit: u16, pending_high: &mut u16) -> Option<char> {
   if (0xD800..=0xDBFF).contains(&unit) {
      *pending_high = unit;
      return None;
   }
   if (0xDC00..=0xDFFF).contains(&unit) {
      let hi = std::mem::take(pending_high);
      if (0xD800..=0xDBFF).contains(&hi) {
         return char::decode_utf16([hi, unit]).next().and_then(Result::ok);
      }
      return None;
   }
   *pending_high = 0;
   char::from_u32(u32::from(unit))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputField {
   PluginSearch,
   FakeNitroHyperlinkText,
   OnlineThemeUrl,
   PluginSettingText,
   ThemeParamText,
}

#[derive(Default)]
struct InputState {
   focused:               Option<InputField>,
   buffer:                String,
   select_all:            bool,
   /// Active `(plugin_id, setting_key)` when `InputField::PluginSettingText` is
   /// focused.
   active_plugin_setting: Option<(String, String)>,
   /// Active `(theme_file, param_name)` when `InputField::ThemeParamText` is
   /// focused.
   active_theme_param:    Option<(String, String)>,
   /// Original value captured when focusing `active_theme_param`, used to
   /// discard unsaved edits on `Escape` and skip redundant blur commits.
   theme_param_orig:      Option<String>,
   /// Persisted live search query for the Plugins page filter bar.
   plugin_search_query:   String,
}

struct PendingThemeParam {
   theme_file: String,
   param_name: String,
   value:      String,
}

impl InputState {
   fn take_pending_theme_param_commit(&mut self) -> Option<PendingThemeParam> {
      let (theme_file, param_name) = self.active_theme_param.take()?;
      let orig = self.theme_param_orig.take();
      if self.focused != Some(InputField::ThemeParamText) {
         return None;
      }
      if orig.as_deref() == Some(self.buffer.as_str()) {
         return None;
      }
      Some(PendingThemeParam {
         theme_file,
         param_name,
         value: self.buffer.clone(),
      })
   }
}

#[cfg(not(test))]
fn spawn_bg_apply(pending: Option<PendingThemeParam>, flush_cfg: bool) {
   if pending.is_none() && !flush_cfg {
      return;
   }
   let _ = std::thread::Builder::new()
      .name("phencord-param-apply".into())
      .spawn(move || {
         if let Some(p) = pending {
            crate::gpui::commit_theme_param(&p.theme_file, &p.param_name, &p.value);
         }
         if flush_cfg {
            crate::gpui::flush_pending_config_save();
         }
         super::schedule_ui_refresh();
      });
}

#[cfg(not(test))]
fn flush_theme_param_commit(pending: Option<PendingThemeParam>, defer: bool) {
   if defer {
      spawn_bg_apply(pending, false);
   } else if let Some(p) = pending {
      crate::gpui::commit_theme_param(&p.theme_file, &p.param_name, &p.value);
   }
}

#[cfg(test)]
thread_local! {
   static TEST_THEME_PARAM_COMMITS: std::cell::RefCell<Vec<(String, String, String)>> =
      const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn flush_theme_param_commit(pending: Option<PendingThemeParam>, _defer: bool) {
   if let Some(p) = pending {
      TEST_THEME_PARAM_COMMITS
         .with_borrow_mut(|log| log.push((p.theme_file, p.param_name, p.value)));
   }
}

#[cfg(test)]
pub(super) fn take_test_theme_param_commits() -> Vec<(String, String, String)> {
   TEST_THEME_PARAM_COMMITS.with_borrow_mut(std::mem::take)
}

static STATE: LazyLock<Mutex<InputState>> = LazyLock::new(|| Mutex::new(InputState::default()));
static HAS_FOCUS: AtomicBool = AtomicBool::new(false);

pub fn is_focused(field: InputField) -> bool {
   HAS_FOCUS.load(Ordering::Acquire)
      && STATE.lock().unwrap_or_else(PoisonError::into_inner).focused == Some(field)
}

pub fn has_any_focus() -> bool {
   HAS_FOCUS.load(Ordering::Acquire)
}

pub fn is_select_all(field: InputField) -> bool {
   let st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   st.focused == Some(field) && st.select_all
}

/// Focuses `field` with `initial` value so subsequent keystrokes edit it live.
pub fn focus(field: InputField, initial: &str) {
   super::ensure_ui_thread_hook();
   let pending = {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      if st.focused == Some(field)
         && field != InputField::PluginSettingText
         && field != InputField::ThemeParamText
      {
         st.select_all = false;
         return;
      }
      let pending = st.take_pending_theme_param_commit();
      st.focused = Some(field);
      st.buffer = if field == InputField::PluginSearch {
         truncate_utf8_to_max(&st.plugin_search_query, MAX_INPUT_BYTES)
      } else {
         truncate_utf8_to_max(initial, MAX_INPUT_BYTES)
      };
      if field != InputField::PluginSettingText {
         st.active_plugin_setting = None;
      }
      if field != InputField::ThemeParamText {
         st.active_theme_param = None;
         st.theme_param_orig = None;
      }
      st.select_all = false;
      HAS_FOCUS.store(true, Ordering::Release);
      pending
   };
   flush_theme_param_commit(pending, true);
}

pub fn focus_plugin_setting(plugin_id: &str, setting_key: &str, initial: &str) {
   super::ensure_ui_thread_hook();
   let pending = {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      let target = (plugin_id.to_owned(), setting_key.to_owned());
      if st.focused == Some(InputField::PluginSettingText)
         && st.active_plugin_setting.as_ref() == Some(&target)
      {
         st.select_all = false;
         return;
      }
      let pending = st.take_pending_theme_param_commit();
      st.focused = Some(InputField::PluginSettingText);
      st.active_plugin_setting = Some(target);
      st.buffer = truncate_utf8_to_max(initial, MAX_INPUT_BYTES);
      st.select_all = false;
      HAS_FOCUS.store(true, Ordering::Release);
      pending
   };
   flush_theme_param_commit(pending, true);
}

pub fn focus_theme_param(theme_file: &str, param_name: &str, initial: &str) {
   super::ensure_ui_thread_hook();
   let pending = {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      let target = (theme_file.to_owned(), param_name.to_owned());
      if st.focused == Some(InputField::ThemeParamText)
         && st.active_theme_param.as_ref() == Some(&target)
      {
         st.select_all = false;
         return;
      }
      let pending = st.take_pending_theme_param_commit();
      let capped = truncate_utf8_to_max(initial, MAX_INPUT_BYTES);
      st.focused = Some(InputField::ThemeParamText);
      st.active_theme_param = Some(target);
      st.theme_param_orig = Some(capped.clone());
      st.active_plugin_setting = None;
      st.buffer = capped;
      st.select_all = false;
      HAS_FOCUS.store(true, Ordering::Release);
      pending
   };
   flush_theme_param_commit(pending, true);
}

pub fn is_theme_param_focused(theme_file: &str, param_name: &str) -> bool {
   if !HAS_FOCUS.load(Ordering::Acquire) {
      return false;
   }
   let st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   st.focused == Some(InputField::ThemeParamText)
      && st
         .active_theme_param
         .as_ref()
         .is_some_and(|(t, p)| t == theme_file && p == param_name)
}

#[cfg(test)]
pub fn active_theme_param() -> Option<(String, String)> {
   STATE
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .active_theme_param
      .clone()
}

pub fn display_theme_param(theme_file: &str, param_name: &str, saved: &str) -> String {
   let st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   if st.focused == Some(InputField::ThemeParamText)
      && st
         .active_theme_param
         .as_ref()
         .is_some_and(|(t, p)| t == theme_file && p == param_name)
   {
      st.buffer.clone()
   } else {
      saved.to_owned()
   }
}

pub fn is_plugin_setting_focused(plugin_id: &str, setting_key: &str) -> bool {
   if !HAS_FOCUS.load(Ordering::Acquire) {
      return false;
   }
   let st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   st.focused == Some(InputField::PluginSettingText)
      && st
         .active_plugin_setting
         .as_ref()
         .is_some_and(|(p, k)| p == plugin_id && k == setting_key)
}

#[cfg_attr(test, allow(dead_code))]
pub fn active_plugin_setting() -> Option<(String, String)> {
   STATE
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .active_plugin_setting
      .clone()
}

pub fn display_plugin_setting(plugin_id: &str, setting_key: &str, saved: &str) -> String {
   let st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   if st.focused == Some(InputField::PluginSettingText)
      && st
         .active_plugin_setting
         .as_ref()
         .is_some_and(|(p, k)| p == plugin_id && k == setting_key)
   {
      st.buffer.clone()
   } else {
      saved.to_owned()
   }
}

pub fn blur() {
   let (had_focus, pending) = {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      let was_focused = st.focused.is_some();
      let pending = st.take_pending_theme_param_commit();
      if st.focused == Some(InputField::PluginSearch) {
         st.plugin_search_query = st.buffer.clone();
      }
      st.focused = None;
      st.active_plugin_setting = None;
      st.theme_param_orig = None;
      st.select_all = false;
      HAS_FOCUS.store(false, Ordering::Release);
      (was_focused, pending)
   };
   #[cfg(not(test))]
   spawn_bg_apply(pending, had_focus);
   #[cfg(test)]
   {
      let _ = had_focus;
      flush_theme_param_commit(pending, false);
   }
}

/// Ensures keyboard capture is only active while Phencord Settings is open.
/// If Settings is closed, automatically blurs any lingering focus and returns
/// `false`.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub(super) fn ensure_settings_open_for_key_event() -> bool {
   if !crate::settings::is_open() {
      if has_any_focus() {
         blur();
      }
      return false;
   }
   true
}

/// Returns the current display text for `field` (live buffer while focused,
/// else `saved`).
pub fn display_value(field: InputField, saved: &str) -> String {
   let st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   if st.focused == Some(field) {
      st.buffer.clone()
   } else if field == InputField::PluginSearch {
      st.plugin_search_query.clone()
   } else {
      saved.to_owned()
   }
}

pub fn plugin_search_query() -> String {
   let st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   if st.focused == Some(InputField::PluginSearch) {
      st.buffer.clone()
   } else {
      st.plugin_search_query.clone()
   }
}

pub fn clear_field_if_focused(field: InputField, new_val: &str) {
   let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   if st.focused == Some(field) {
      st.buffer = truncate_utf8_to_max(new_val, MAX_INPUT_BYTES);
      st.select_all = false;
   }
}

#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
#[derive(Clone, Debug)]
pub(super) enum KeyEdit {
   Insert(String),
   Backspace { all: bool },
   SelectAll,
   Submit,
   Escape,
   Copy,
   Cut,
   Paste(String),
}

#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub(super) fn apply_edit(edit: KeyEdit) -> Option<String> {
   let (field, updated, submitted, theme_commit, canceled_theme_param, copied) = {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      let field = st.focused?;
      let mut changed = false;
      let mut submitted = false;
      let mut theme_commit: Option<PendingThemeParam> = None;
      let mut canceled_theme_param: Option<(String, String)> = None;
      let mut copied: Option<String> = None;

      match edit {
         KeyEdit::Insert(text) => {
            let budget = if st.select_all {
               MAX_INPUT_BYTES
            } else {
               MAX_INPUT_BYTES.saturating_sub(st.buffer.len())
            };
            let clean = collect_sanitized_capped(&text, false, true, budget);
            if !clean.is_empty() {
               if st.select_all {
                  st.buffer.clear();
                  st.select_all = false;
               }
               st.buffer.push_str(&clean);
               changed = true;
            }
         },
         KeyEdit::Paste(text) => {
            let multiline = field == InputField::OnlineThemeUrl;
            let budget = if st.select_all {
               MAX_INPUT_BYTES
            } else {
               MAX_INPUT_BYTES.saturating_sub(st.buffer.len())
            };
            let clean = collect_sanitized_capped(&text, multiline, false, budget);
            if !clean.is_empty() {
               if st.select_all {
                  st.buffer.clear();
                  st.select_all = false;
               }
               st.buffer.push_str(&clean);
               changed = true;
            }
         },
         KeyEdit::Backspace { all } => {
            if all || st.select_all {
               if !st.buffer.is_empty() || st.select_all {
                  st.buffer.clear();
                  st.select_all = false;
                  changed = true;
               }
            } else if st.buffer.pop().is_some() {
               changed = true;
            }
         },
         KeyEdit::SelectAll => {
            st.select_all = !st.buffer.is_empty();
         },
         KeyEdit::Copy => {
            copied = Some(st.buffer.clone());
         },
         KeyEdit::Cut => {
            copied = Some(st.buffer.clone());
            if !st.buffer.is_empty() {
               st.buffer.clear();
               st.select_all = false;
               changed = true;
            }
         },
         KeyEdit::Submit => {
            if field == InputField::OnlineThemeUrl {
               if st.select_all {
                  st.buffer.clear();
                  st.select_all = false;
                  changed = true;
               }
               if st.buffer.len() < MAX_INPUT_BYTES {
                  st.buffer.push('\n');
                  changed = true;
               }
            } else {
               submitted = true;
               if field == InputField::PluginSearch {
                  st.plugin_search_query = st.buffer.clone();
               } else if field == InputField::ThemeParamText {
                  theme_commit = st
                     .active_theme_param
                     .take()
                     .map(|(theme_file, param_name)| {
                        PendingThemeParam {
                           theme_file,
                           param_name,
                           value: st.buffer.clone(),
                        }
                     });
                  st.theme_param_orig = None;
               }
               st.focused = None;
               st.select_all = false;
               HAS_FOCUS.store(false, Ordering::Release);
            }
         },
         KeyEdit::Escape => {
            if field == InputField::PluginSearch {
               st.plugin_search_query = st.buffer.clone();
            } else if field == InputField::ThemeParamText {
               // Discard unsaved edits and restore the prior committed value.
               canceled_theme_param = st.active_theme_param.take();
               st.buffer = st.theme_param_orig.take().unwrap_or_default();
            }
            st.focused = None;
            st.active_plugin_setting = None;
            st.active_theme_param = None;
            st.theme_param_orig = None;
            st.select_all = false;
            HAS_FOCUS.store(false, Ordering::Release);
         },
      }

      if field == InputField::PluginSearch && changed {
         st.plugin_search_query = st.buffer.clone();
      }
      let val = if field != InputField::ThemeParamText && (changed || submitted) {
         Some(st.buffer.clone())
      } else {
         None
      };
      (
         field,
         val,
         submitted,
         theme_commit,
         canceled_theme_param,
         copied,
      )
   };

   flush_theme_param_commit(theme_commit, false);

   #[cfg(not(test))]
   {
      if let Some((theme_file, param_name)) = canceled_theme_param {
         crate::gpui::clear_theme_param_error(&theme_file, &param_name);
      }
      if let Some(val) = updated {
         crate::gpui::on_native_input_changed(field, &val, submitted);
      }
      if submitted {
         let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
         if st.focused.is_none() {
            st.active_plugin_setting = None;
            st.active_theme_param = None;
            st.theme_param_orig = None;
         }
      } else if !has_any_focus() && field != InputField::ThemeParamText {
         // Escape blurred a non-theme input: flush any pending debounced save.
         crate::gpui::flush_pending_config_save();
      }
      crate::settings::refresh_cached_ui();
   }
   #[cfg(test)]
   {
      if submitted {
         let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
         if st.focused.is_none() {
            st.active_plugin_setting = None;
            st.active_theme_param = None;
            st.theme_param_orig = None;
         }
      }
      let _ = (field, updated, canceled_theme_param);
   }
   copied
}
