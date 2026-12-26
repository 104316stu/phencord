use std::sync::{
   Mutex,
   PoisonError,
};

use super::{
   state::{
      KeyEdit,
      apply_edit,
      ensure_settings_open_for_key_event,
   },
   text::decode_win_utf16_unit,
   *,
};

pub(crate) static INPUT_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn editing_utf8_select_all_paste_and_blur() {
   let _guard = INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   blur();
   focus(InputField::PluginSearch, "");
   assert!(is_focused(InputField::PluginSearch));

   // Insert English + Russian UTF-8, strip macOS PUA function-key chars and
   // control chars.
   let _ = apply_edit(KeyEdit::Insert("https://ex.io/\u{F700}тест\n".into()));
   assert_eq!(
      display_value(InputField::PluginSearch, ""),
      "https://ex.io/тест"
   );

   // Backspace pops one UTF-8 scalar cleanly.
   let _ = apply_edit(KeyEdit::Backspace { all: false });
   assert_eq!(
      display_value(InputField::PluginSearch, ""),
      "https://ex.io/тес"
   );

   // SelectAll + Paste replaces entire buffer and strips newlines for
   // single-line fields.
   let _ = apply_edit(KeyEdit::SelectAll);
   assert!(is_select_all(InputField::PluginSearch));
   let _ = apply_edit(KeyEdit::Paste("https://raw.example/a.theme.css\r\n".into()));
   assert!(!is_select_all(InputField::PluginSearch));
   assert_eq!(
      display_value(InputField::PluginSearch, ""),
      "https://raw.example/a.theme.css"
   );

   // Copy returns buffer without clearing; Cut returns buffer and clears.
   assert_eq!(
      apply_edit(KeyEdit::Copy).as_deref(),
      Some("https://raw.example/a.theme.css")
   );
   assert_eq!(
      apply_edit(KeyEdit::Cut).as_deref(),
      Some("https://raw.example/a.theme.css")
   );
   assert_eq!(display_value(InputField::PluginSearch, ""), "");

   // Escape blurs while persisting plugin search query.
   let _ = apply_edit(KeyEdit::Insert("fakenitro".into()));
   let _ = apply_edit(KeyEdit::Escape);
   assert!(!has_any_focus());
   assert_eq!(plugin_search_query(), "fakenitro");

   // OnlineThemeUrl is multi-line: Paste & Submit preserve newlines.
   focus(InputField::OnlineThemeUrl, "https://a.css");
   let _ = apply_edit(KeyEdit::Submit);
   let _ = apply_edit(KeyEdit::Paste("https://b.css\r\nhttps://c.css".into()));
   assert_eq!(
      display_value(InputField::OnlineThemeUrl, ""),
      "https://a.css\nhttps://b.css\nhttps://c.css"
   );
   blur();

   // PluginSettingText isolates per-(plugin_id, setting_key) state.
   focus_plugin_setting("demo", "template", "{{NAME}}");
   assert!(is_plugin_setting_focused("demo", "template"));
   assert!(!is_plugin_setting_focused("demo", "other"));
   let _ = apply_edit(KeyEdit::Insert("!".into()));
   assert_eq!(display_plugin_setting("demo", "template", ""), "{{NAME}}!");
   assert_eq!(display_plugin_setting("demo", "other", "saved"), "saved");
   blur();
}

#[test]
fn length_cap_bounds_insert_and_paste_on_utf8_boundaries() {
   let _guard = INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   blur();
   focus(InputField::FakeNitroHyperlinkText, "");

   // Paste 3x MAX_INPUT_BYTES of 3-byte UTF-8 chars (`€`) -> capped cleanly <=
   // MAX_INPUT_BYTES.
   let huge_paste = "€".repeat(MAX_INPUT_BYTES);
   let _ = apply_edit(KeyEdit::Paste(huge_paste));
   let val = display_value(InputField::FakeNitroHyperlinkText, "");
   assert!(val.len() <= MAX_INPUT_BYTES);
   assert_eq!(val.len(), (MAX_INPUT_BYTES / 3) * 3);

   // Additional Insert at cap must not exceed MAX_INPUT_BYTES.
   let _ = apply_edit(KeyEdit::Insert("abcdef".into()));
   let val2 = display_value(InputField::FakeNitroHyperlinkText, "");
   assert!(val2.len() <= MAX_INPUT_BYTES);

   // SelectAll + Insert replaces buffer up to MAX_INPUT_BYTES cleanly.
   let _ = apply_edit(KeyEdit::SelectAll);
   let _ = apply_edit(KeyEdit::Insert("x".repeat(MAX_INPUT_BYTES + 500)));
   assert_eq!(
      display_value(InputField::FakeNitroHyperlinkText, "").len(),
      MAX_INPUT_BYTES
   );
   blur();
}

#[test]
fn auto_blurs_when_settings_is_closed() {
   let _guard = INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   blur();
   crate::settings::set_open_for_tests(true);
   focus(InputField::FakeNitroHyperlinkText, "{{NAME}}");
   assert!(has_any_focus());
   assert!(ensure_settings_open_for_key_event());
   assert!(has_any_focus());

   // Simulate User Settings closing: key-event gate must auto-blur and pass
   // event through.
   crate::settings::set_open_for_tests(false);
   assert!(!ensure_settings_open_for_key_event());
   assert!(!has_any_focus());
   assert!(!is_focused(InputField::FakeNitroHyperlinkText));
}

#[test]
fn win_utf16_decoder_handles_bmp_cyrillic_and_surrogate_pairs() {
   let mut pending = 0u16;
   assert_eq!(decode_win_utf16_unit('f' as u16, &mut pending), Some('f'));
   assert_eq!(decode_win_utf16_unit('п' as u16, &mut pending), Some('п'));
   assert_eq!(decode_win_utf16_unit('Ё' as u16, &mut pending), Some('Ё'));
   // UTF-16 surrogate pair for '🔥' (U+1F525 -> 0xD83D, 0xDD25)
   assert_eq!(decode_win_utf16_unit(0xD83D, &mut pending), None);
   assert_eq!(pending, 0xD83D);
   assert_eq!(decode_win_utf16_unit(0xDD25, &mut pending), Some('🔥'));
   assert_eq!(pending, 0);
   // Orphan low surrogate is ignored cleanly.
   assert_eq!(decode_win_utf16_unit(0xDD25, &mut pending), None);
   // Control chars still decode so caller can filter with `!c.is_control()`.
   assert_eq!(
      decode_win_utf16_unit(0x0008, &mut pending),
      Some('\u{0008}')
   );
}

#[test]
fn theme_param_escape_discards_while_submit_and_blur_commit() {
   use super::state::take_test_theme_param_commits;

   let _guard = INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   blur();
   let _ = take_test_theme_param_commits();

   // Escape discards unsaved edit and emits no commit.
   focus_theme_param("demo.theme.css", "glow", "#ff7a3c");
   let _ = apply_edit(KeyEdit::SelectAll);
   let _ = apply_edit(KeyEdit::Insert("#12".into()));
   assert_eq!(
      display_theme_param("demo.theme.css", "glow", "#ff7a3c"),
      "#12"
   );
   let _ = apply_edit(KeyEdit::Escape);
   assert!(!has_any_focus());
   assert!(active_theme_param().is_none());
   assert_eq!(
      display_theme_param("demo.theme.css", "glow", "#ff7a3c"),
      "#ff7a3c"
   );
   assert!(take_test_theme_param_commits().is_empty());

   // Enter submits current buffer.
   focus_theme_param("demo.theme.css", "glow", "#ff7a3c");
   let _ = apply_edit(KeyEdit::SelectAll);
   let _ = apply_edit(KeyEdit::Insert("#112233".into()));
   let _ = apply_edit(KeyEdit::Submit);
   assert!(!has_any_focus());
   assert!(active_theme_param().is_none());
   assert_eq!(take_test_theme_param_commits(), vec![(
      "demo.theme.css".to_owned(),
      "glow".to_owned(),
      "#112233".to_owned(),
   )]);

   // Blur without edits emits no commit.
   focus_theme_param("demo.theme.css", "glow", "#112233");
   blur();
   assert!(take_test_theme_param_commits().is_empty());

   // Blur after edits commits modified value.
   focus_theme_param("demo.theme.css", "glow", "#112233");
   let _ = apply_edit(KeyEdit::SelectAll);
   let _ = apply_edit(KeyEdit::Insert("#445566".into()));
   blur();
   assert_eq!(take_test_theme_param_commits(), vec![(
      "demo.theme.css".to_owned(),
      "glow".to_owned(),
      "#445566".to_owned(),
   )]);

   // Switching directly to another theme param commits the previous edit.
   focus_theme_param("demo.theme.css", "glow", "#445566");
   let _ = apply_edit(KeyEdit::SelectAll);
   let _ = apply_edit(KeyEdit::Insert("#abcdef".into()));
   focus_theme_param("demo.theme.css", "accent", "#000000");
   assert_eq!(take_test_theme_param_commits(), vec![(
      "demo.theme.css".to_owned(),
      "glow".to_owned(),
      "#abcdef".to_owned(),
   )]);
   blur();
   assert!(take_test_theme_param_commits().is_empty());
}

#[test]
fn blur_if_unchanged_blurs_outside_clicks_and_preserves_refocus() {
   use super::state::{
      blur_if_unchanged,
      focus_gen,
      take_test_theme_param_commits,
   };

   let _guard = INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   blur();
   let _ = take_test_theme_param_commits();

   // Clicking outside PluginSearch does not bump focus_gen -> blurs and keeps
   // query.
   focus(InputField::PluginSearch, "");
   let _ = apply_edit(KeyEdit::SelectAll);
   let _ = apply_edit(KeyEdit::Insert("fakenitro".into()));
   let g0 = focus_gen();
   assert!(blur_if_unchanged(g0));
   assert!(!has_any_focus());
   assert_eq!(plugin_search_query(), "fakenitro");
   assert!(!blur_if_unchanged(g0));
   assert!(!blur_if_unchanged(0));

   // Re-clicking the same focused PluginSearch bumps focus_gen -> stays
   // focused.
   focus(InputField::PluginSearch, "");
   let g1 = focus_gen();
   focus(InputField::PluginSearch, "");
   assert_ne!(focus_gen(), g1);
   assert!(!blur_if_unchanged(g1));
   assert!(is_focused(InputField::PluginSearch));
   let _ = apply_edit(KeyEdit::SelectAll);
   let _ = apply_edit(KeyEdit::Backspace { all: true });
   blur();
   assert_eq!(plugin_search_query(), "");

   // Re-clicking the same focused ThemeParamText bumps focus_gen -> stays
   // focused without committing, so Escape can still discard.
   focus_theme_param("demo.theme.css", "glow", "#111111");
   let _ = apply_edit(KeyEdit::SelectAll);
   let _ = apply_edit(KeyEdit::Insert("#222222".into()));
   let g2 = focus_gen();
   focus_theme_param("demo.theme.css", "glow", "#111111");
   assert_ne!(focus_gen(), g2);
   assert!(!blur_if_unchanged(g2));
   assert!(is_theme_param_focused("demo.theme.css", "glow"));
   assert!(take_test_theme_param_commits().is_empty());
   let _ = apply_edit(KeyEdit::Escape);
   assert!(take_test_theme_param_commits().is_empty());

   // Clicking outside a focused ThemeParamText commits its edit once.
   focus_theme_param("demo.theme.css", "glow", "#111111");
   let _ = apply_edit(KeyEdit::SelectAll);
   let _ = apply_edit(KeyEdit::Insert("#333333".into()));
   let g3 = focus_gen();
   assert!(blur_if_unchanged(g3));
   assert!(!has_any_focus());
   assert_eq!(take_test_theme_param_commits(), vec![(
      "demo.theme.css".to_owned(),
      "glow".to_owned(),
      "#333333".to_owned(),
   )]);
}
