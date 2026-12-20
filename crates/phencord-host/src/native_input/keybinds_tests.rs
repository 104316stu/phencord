use std::{
   collections::BTreeSet,
   sync::{
      Mutex,
      MutexGuard,
      PoisonError,
      atomic::{
         AtomicU64,
         AtomicUsize,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use super::{
   INPUT_TEST_LOCK,
   InputField,
   blur,
   focus,
   keybinds::{
      self,
      GESTURE_TOKEN_SLOTS,
      GESTURE_TOKEN_TTL,
      HeldActionKey,
      KeyChord,
      KeyCode,
      KeybindRegistry,
      MAX_KEYBINDS_PER_PLUGIN,
      ModifierMask,
      SensitiveInputGuard,
      clear_all_held_keys,
      clear_dispatch_callback,
      clear_plugin_keybinds,
      consume_gesture_token,
      consume_gesture_token_at,
      handle_os_flags_changed,
      handle_os_key_down,
      handle_os_key_up,
      has_any_subscribers,
      is_action_key_held,
      is_sensitive_input_active,
      mint_gesture_token,
      mint_gesture_token_at,
      set_action_key_held,
      set_dispatch_callback,
      set_plugin_keybinds,
   },
   macos_keys::{
      MOD_CMD,
      MOD_CTRL,
      MOD_OPT,
      MOD_SHIFT,
      modifiers_from_macos,
      translate_macos_key_code,
   },
   win_keys::{
      VK_BACK,
      VK_DELETE,
      VK_DOWN,
      VK_ESCAPE,
      VK_F1,
      VK_F2,
      VK_F3,
      VK_F4,
      VK_F5,
      VK_F6,
      VK_F7,
      VK_F8,
      VK_F9,
      VK_F10,
      VK_F11,
      VK_F12,
      VK_LSHIFT,
      VK_LWIN,
      VK_RETURN,
      VK_RSHIFT,
      VK_RWIN,
      VK_SHIFT,
      VK_TAB,
      VK_UP,
      modifiers_from_flags,
      resolve_win_modifiers,
      translate_win_vk,
   },
};

struct KeybindTestEnv {
   _input: MutexGuard<'static, ()>,
   _theme: MutexGuard<'static, ()>,
}

impl KeybindTestEnv {
   fn acquire() -> Self {
      // Lock order: `INPUT_TEST_LOCK` before `THEME_TEST_LOCK` (also
      // aliased as `wasm_v2_io::state::TEST_LOCK`), matching `macos_tests`
      // and `windows::tests`.
      let input = INPUT_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let theme = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      blur();
      crate::settings::set_open_for_tests(false);
      keybinds::reset_for_tests();
      Self {
         _input: input,
         _theme: theme,
      }
   }
}

impl Drop for KeybindTestEnv {
   fn drop(&mut self) {
      blur();
      crate::settings::set_open_for_tests(false);
      keybinds::reset_for_tests();
   }
}

#[test]
fn registry_enforces_cap_dedup_empty_removal_and_subscribers_flag() {
   let reg = KeybindRegistry::new();
   assert!(!reg.has_any_subscribers());

   assert!(reg.set_plugin_keybinds("", vec![]).is_err());
   assert!(reg.set_plugin_keybinds("   ", vec![]).is_err());

   let eight: Vec<KeyChord> = [
      KeyCode::F1,
      KeyCode::F2,
      KeyCode::F3,
      KeyCode::F4,
      KeyCode::F5,
      KeyCode::F6,
      KeyCode::F7,
      KeyCode::F8,
   ]
   .into_iter()
   .map(|k| KeyChord::new(k, ModifierMask::CTRL))
   .collect();
   reg.set_plugin_keybinds("alpha", eight.clone()).unwrap();
   assert!(reg.has_any_subscribers());

   // 9 bindings rejected atomically (existing bindings stay intact), even with
   // duplicates.
   let mut nine_with_dup = eight;
   nine_with_dup.push(KeyChord::new(KeyCode::F1, ModifierMask::CTRL));
   assert!(reg.set_plugin_keybinds("alpha", nine_with_dup).is_err());
   assert!(reg.has_any_subscribers());
   assert_eq!(MAX_KEYBINDS_PER_PLUGIN, 8);

   // Second plugin keeps subscriber flag true when first is cleared.
   reg.set_plugin_keybinds("beta", vec![KeyChord::new(
      KeyCode::ArrowUp,
      ModifierMask::CTRL | ModifierMask::SHIFT,
   )])
   .unwrap();
   reg.clear_plugin_keybinds("alpha");
   assert!(reg.has_any_subscribers());

   // Empty vec removes plugin and drops fast-path flag to false.
   reg.set_plugin_keybinds("beta", Vec::new()).unwrap();
   assert!(!reg.has_any_subscribers());
}

#[test]
fn held_action_keys_track_press_release_flags_and_focus_loss() {
   let _env = KeybindTestEnv::acquire();

   assert!(!is_action_key_held(HeldActionKey::Backspace));
   assert!(!is_action_key_held(HeldActionKey::Shift));
   assert!(!is_action_key_held(HeldActionKey::Ctrl));
   assert!(!is_action_key_held(HeldActionKey::Alt));
   assert!(!is_action_key_held(HeldActionKey::Platform));

   // Press Backspace + Shift.
   handle_os_key_down(KeyChord::new(KeyCode::Backspace, ModifierMask::SHIFT));
   assert!(is_action_key_held(HeldActionKey::Backspace));
   assert!(is_action_key_held(HeldActionKey::Shift));
   assert!(!is_action_key_held(HeldActionKey::Ctrl));

   // Flag changes update modifier bits without disturbing Backspace.
   handle_os_flags_changed(ModifierMask::CTRL | ModifierMask::PLATFORM);
   assert!(is_action_key_held(HeldActionKey::Backspace));
   assert!(!is_action_key_held(HeldActionKey::Shift));
   assert!(is_action_key_held(HeldActionKey::Ctrl));
   assert!(is_action_key_held(HeldActionKey::Platform));

   // Releasing another key does not clear Backspace.
   handle_os_key_up(KeyCode::Delete);
   handle_os_key_up(KeyCode::ArrowUp);
   assert!(is_action_key_held(HeldActionKey::Backspace));

   // Releasing Backspace clears only Backspace.
   handle_os_key_up(KeyCode::Backspace);
   assert!(!is_action_key_held(HeldActionKey::Backspace));
   assert!(is_action_key_held(HeldActionKey::Ctrl));
   assert!(is_action_key_held(HeldActionKey::Platform));

   // Focus loss / deactivate clears every held key bit.
   set_action_key_held(HeldActionKey::Backspace, true);
   handle_os_flags_changed(ModifierMask::ALL);
   clear_all_held_keys();
   assert!(!is_action_key_held(HeldActionKey::Backspace));
   assert!(!is_action_key_held(HeldActionKey::Shift));
   assert!(!is_action_key_held(HeldActionKey::Ctrl));
   assert!(!is_action_key_held(HeldActionKey::Alt));
   assert!(!is_action_key_held(HeldActionKey::Platform));
}

fn splitmix64_inv(mut z: u64) -> u64 {
   z = (z ^ (z >> 31) ^ (z >> 62)).wrapping_mul(0x3196_42B2_D24D_8EC3);
   z = (z ^ (z >> 27) ^ (z >> 54)).wrapping_mul(0x96DE_1B17_3F11_9089);
   z ^ (z >> 30) ^ (z >> 60)
}

#[test]
fn gesture_tokens_are_single_use_expiring_ring_bounded_and_plugin_bound() {
   let _env = KeybindTestEnv::acquire();
   assert!(mint_gesture_token("").is_none());
   assert!(!consume_gesture_token("plugin-a", 0));
   assert!(!consume_gesture_token("plugin-a", u64::MAX));

   let t0 = Instant::now();
   assert!(mint_gesture_token_at("", t0).is_none());
   let tok = mint_gesture_token_at("plugin-a", t0).unwrap();
   assert_ne!(tok.0, 0);
   // Empty or wrong plugin must neither succeed nor consume plugin-a's token.
   assert!(!consume_gesture_token_at(
      "",
      tok.0,
      t0 + Duration::from_millis(100)
   ));
   assert!(!consume_gesture_token_at(
      "plugin-b",
      tok.0,
      t0 + Duration::from_millis(100)
   ));
   assert!(consume_gesture_token_at(
      "plugin-a",
      tok.0,
      t0 + Duration::from_millis(500)
   ));
   // Replay fails.
   assert!(!consume_gesture_token_at(
      "plugin-a",
      tok.0,
      t0 + Duration::from_millis(500)
   ));

   // Expired token fails strictly at GESTURE_TOKEN_TTL (2000 ms).
   let exp_tok = mint_gesture_token_at("plugin-a", t0).unwrap();
   assert!(!consume_gesture_token_at(
      "plugin-a",
      exp_tok.0,
      t0 + GESTURE_TOKEN_TTL
   ));
   assert!(!consume_gesture_token_at("plugin-a", exp_tok.0, t0));

   // Ring buffer keeps the last 16 unconsumed tokens and evicts older ones.
   let mut tokens = Vec::new();
   for _ in 0..(GESTURE_TOKEN_SLOTS + 3) {
      tokens.push(mint_gesture_token_at("plugin-a", t0).unwrap());
   }
   assert_ne!(tokens[0], tokens[1]);
   assert_ne!(tokens[1].0, tokens[0].0.wrapping_add(1));
   for evicted in &tokens[..3] {
      assert!(!consume_gesture_token_at("plugin-a", evicted.0, t0));
   }
   for retained in &tokens[3..] {
      assert!(!consume_gesture_token_at("plugin-b", retained.0, t0));
      assert!(consume_gesture_token_at("plugin-a", retained.0, t0));
      assert!(!consume_gesture_token_at("plugin-a", retained.0, t0));
   }

   // Tokens minted back-to-back are non-zero, unique, and do not follow a
   // sequential splitmix64(nonce ^ salt) progression.
   let mut unique = BTreeSet::new();
   let mut batch = Vec::with_capacity(GESTURE_TOKEN_SLOTS);
   for _ in 0..GESTURE_TOKEN_SLOTS {
      let t = mint_gesture_token_at("plugin-a", t0).unwrap().0;
      assert_ne!(t, 0);
      assert!(unique.insert(t), "duplicate gesture token minted");
      batch.push(t);
   }
   let non_sequential_preimage = batch
      .windows(2)
      .any(|w| ((splitmix64_inv(w[0]) ^ splitmix64_inv(w[1])) >> 8) != 0);
   assert!(
      non_sequential_preimage,
      "tokens appear to come from sequential splitmix64"
   );

   // Real wall-clock mint + consume smoke test.
   let live = mint_gesture_token("plugin-a").unwrap();
   assert!(!consume_gesture_token("plugin-b", live.0));
   assert!(consume_gesture_token("plugin-a", live.0));
   assert!(!consume_gesture_token("plugin-a", live.0));
}

#[test]
fn dispatch_respects_subscriptions_focus_sensitive_guard_and_settings() {
   static CALL_COUNT: AtomicUsize = AtomicUsize::new(0);
   static LAST_TOKEN: AtomicU64 = AtomicU64::new(0);
   static LAST_CHORD: Mutex<Option<KeyChord>> = Mutex::new(None);

   fn on_chord(chord: KeyChord) {
      let token = mint_gesture_token("quickReply").unwrap();
      CALL_COUNT.fetch_add(1, Ordering::Relaxed);
      LAST_TOKEN.store(token.0, Ordering::Release);
      *LAST_CHORD.lock().unwrap_or_else(PoisonError::into_inner) = Some(chord);
   }

   let _env = KeybindTestEnv::acquire();
   CALL_COUNT.store(0, Ordering::Relaxed);
   LAST_TOKEN.store(0, Ordering::Release);
   *LAST_CHORD.lock().unwrap_or_else(PoisonError::into_inner) = None;

   let up_chord = KeyChord::new(KeyCode::ArrowUp, ModifierMask::CTRL);
   let down_chord = KeyChord::new(KeyCode::ArrowDown, ModifierMask::CTRL);

   assert!(!has_any_subscribers());
   assert!(!handle_os_key_down(up_chord));

   set_dispatch_callback(on_chord);
   set_plugin_keybinds("quickReply", vec![up_chord]).unwrap();
   assert!(has_any_subscribers());

   // Unsubscribed chord never fires.
   assert!(!handle_os_key_down(down_chord));
   assert_eq!(CALL_COUNT.load(Ordering::Relaxed), 0);

   // Subscribed chord fires and callback mints a valid plugin-bound token.
   assert!(handle_os_key_down(up_chord));
   assert_eq!(CALL_COUNT.load(Ordering::Relaxed), 1);
   assert_eq!(
      *LAST_CHORD.lock().unwrap_or_else(PoisonError::into_inner),
      Some(up_chord)
   );
   let tok = LAST_TOKEN.load(Ordering::Acquire);
   assert!(!consume_gesture_token("otherPlugin", tok));
   assert!(consume_gesture_token("quickReply", tok));
   assert!(!consume_gesture_token("quickReply", tok));

   // Suppressed while a Phencord text input is focused.
   focus(InputField::PluginSearch, "abc");
   assert!(!handle_os_key_down(up_chord));
   assert_eq!(CALL_COUNT.load(Ordering::Relaxed), 1);
   blur();

   // Suppressed while a sensitive/password input guard is active (nested).
   {
      let _outer = SensitiveInputGuard::enter();
      assert!(is_sensitive_input_active());
      {
         let _inner = SensitiveInputGuard::enter();
         assert!(!handle_os_key_down(up_chord));
      }
      assert!(is_sensitive_input_active());
      assert!(!handle_os_key_down(up_chord));
   }
   assert!(!is_sensitive_input_active());
   assert_eq!(CALL_COUNT.load(Ordering::Relaxed), 1);

   // Suppressed while Phencord Settings is open.
   crate::settings::set_open_for_tests(true);
   assert!(!handle_os_key_down(up_chord));
   assert_eq!(CALL_COUNT.load(Ordering::Relaxed), 1);
   crate::settings::set_open_for_tests(false);

   // Fires again after all guards clear.
   assert!(handle_os_key_down(up_chord));
   assert_eq!(CALL_COUNT.load(Ordering::Relaxed), 2);
   let tok2 = LAST_TOKEN.load(Ordering::Acquire);
   assert!(consume_gesture_token("quickReply", tok2));

   // Re-entrant callback clearing plugin keybinds does not deadlock.
   fn self_clearing_cb(_chord: KeyChord) {
      let token = mint_gesture_token("quickReply").unwrap();
      assert!(consume_gesture_token("quickReply", token.0));
      clear_plugin_keybinds("quickReply");
   }
   set_dispatch_callback(self_clearing_cb);
   assert!(handle_os_key_down(up_chord));
   assert!(!has_any_subscribers());

   clear_dispatch_callback();
}

#[test]
fn macos_key_translation_allowlist_and_modifiers() {
   let expected = [
      (0x7E, KeyCode::ArrowUp),
      (0x7D, KeyCode::ArrowDown),
      (0x35, KeyCode::Escape),
      (0x33, KeyCode::Backspace),
      (0x75, KeyCode::Delete),
      (0x24, KeyCode::Enter),
      (0x4C, KeyCode::Enter),
      (0x30, KeyCode::Tab),
      (0x7A, KeyCode::F1),
      (0x78, KeyCode::F2),
      (0x63, KeyCode::F3),
      (0x76, KeyCode::F4),
      (0x60, KeyCode::F5),
      (0x61, KeyCode::F6),
      (0x62, KeyCode::F7),
      (0x64, KeyCode::F8),
      (0x65, KeyCode::F9),
      (0x6D, KeyCode::F10),
      (0x67, KeyCode::F11),
      (0x6F, KeyCode::F12),
   ];
   for (raw, code) in expected {
      assert_eq!(
         translate_macos_key_code(raw),
         Some(code),
         "mac key {raw:#x}"
      );
   }

   // Printable letters, digits, space, and punctuation must be rejected.
   let rejected = [
      0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F,
      0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1F, 0x20,
      0x22, 0x23, 0x25, 0x26, 0x28, 0x2D, 0x2E, 0x2F, 0x31,
   ];
   for raw in rejected {
      assert_eq!(
         translate_macos_key_code(raw),
         None,
         "mac printable {raw:#x}"
      );
   }

   // Modifier mapping ignores unrelated flags (CapsLock 1<<16, Fn 1<<23).
   assert_eq!(
      modifiers_from_macos((1 << 16) | (1 << 23)),
      ModifierMask::NONE
   );
   assert_eq!(modifiers_from_macos(MOD_CTRL), ModifierMask::CTRL);
   assert_eq!(modifiers_from_macos(MOD_SHIFT), ModifierMask::SHIFT);
   assert_eq!(modifiers_from_macos(MOD_OPT), ModifierMask::ALT);
   assert_eq!(modifiers_from_macos(MOD_CMD), ModifierMask::PLATFORM);
   assert_eq!(
      modifiers_from_macos(MOD_CTRL | MOD_SHIFT | MOD_OPT | MOD_CMD),
      ModifierMask::ALL
   );
}

#[test]
fn windows_key_translation_allowlist_and_modifiers() {
   let expected = [
      (VK_UP, KeyCode::ArrowUp),
      (VK_DOWN, KeyCode::ArrowDown),
      (VK_ESCAPE, KeyCode::Escape),
      (VK_BACK, KeyCode::Backspace),
      (VK_DELETE, KeyCode::Delete),
      (VK_RETURN, KeyCode::Enter),
      (VK_TAB, KeyCode::Tab),
      (VK_F1, KeyCode::F1),
      (VK_F2, KeyCode::F2),
      (VK_F3, KeyCode::F3),
      (VK_F4, KeyCode::F4),
      (VK_F5, KeyCode::F5),
      (VK_F6, KeyCode::F6),
      (VK_F7, KeyCode::F7),
      (VK_F8, KeyCode::F8),
      (VK_F9, KeyCode::F9),
      (VK_F10, KeyCode::F10),
      (VK_F11, KeyCode::F11),
      (VK_F12, KeyCode::F12),
   ];
   for (vk, code) in expected {
      assert_eq!(translate_win_vk(vk), Some(code), "win vk {vk:#x}");
   }

   // Printable A-Z (0x41..=0x5A), 0-9 (0x30..=0x39), and Space (0x20) rejected.
   for vk in 0x41..=0x5A {
      assert_eq!(translate_win_vk(vk), None, "win letter {vk:#x}");
   }
   for vk in 0x30..=0x39 {
      assert_eq!(translate_win_vk(vk), None, "win digit {vk:#x}");
   }
   assert_eq!(translate_win_vk(0x20), None);
   assert_eq!(translate_win_vk(0xBA), None); // VK_OEM_1
   assert_eq!(translate_win_vk(0xBF), None); // VK_OEM_2

   assert_eq!(
      modifiers_from_flags(false, false, false, false),
      ModifierMask::NONE
   );
   assert_eq!(
      modifiers_from_flags(true, false, false, false),
      ModifierMask::SHIFT
   );
   assert_eq!(
      modifiers_from_flags(false, true, false, false),
      ModifierMask::CTRL
   );
   assert_eq!(
      modifiers_from_flags(false, false, true, false),
      ModifierMask::ALT
   );
   assert_eq!(
      modifiers_from_flags(false, false, false, true),
      ModifierMask::PLATFORM
   );
   assert_eq!(
      modifiers_from_flags(true, true, true, true),
      ModifierMask::ALL
   );

   // Left/right modifier pairs stay held until both sides release.
   assert_eq!(
      resolve_win_modifiers(VK_LSHIFT, false, |k| k == VK_RSHIFT),
      ModifierMask::SHIFT
   );
   assert_eq!(
      resolve_win_modifiers(VK_LSHIFT, false, |_| false),
      ModifierMask::NONE
   );
   assert_eq!(
      resolve_win_modifiers(VK_SHIFT, false, |k| k == VK_RSHIFT),
      ModifierMask::NONE
   );
   assert_eq!(
      resolve_win_modifiers(VK_LWIN, true, |_| false),
      ModifierMask::PLATFORM
   );
   assert_eq!(
      resolve_win_modifiers(VK_LWIN, false, |k| k == VK_RWIN),
      ModifierMask::PLATFORM
   );
   assert_eq!(
      resolve_win_modifiers(VK_RWIN, false, |_| false),
      ModifierMask::NONE
   );
}
