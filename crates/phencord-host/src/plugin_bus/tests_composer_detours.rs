//! In-process unit tests for composer, picker, super-reaction, quick-reaction,
//! and hover-bar detours.

use std::{
   ffi::c_void,
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

use phencord_common::PhencordConfig;
use serde_json::json;

use super::*;
use crate::actions::tests::{
   ACTIONS_TEST_LOCK,
   EnvGuard,
};

pub(crate) static DETOUR_TEST_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static ORIG_CALLS: AtomicUsize = AtomicUsize::new(0);
static LAST_SHIFT_SEEN: AtomicUsize = AtomicUsize::new(99);
static LAST_TAKE_SEEN: AtomicUsize = AtomicUsize::new(99);
static TOGGLE_CALLS: AtomicUsize = AtomicUsize::new(0);
static LAST_TOGGLE_ARG0: AtomicUsize = AtomicUsize::new(0);
static LAST_TOGGLE_ARG2: AtomicUsize = AtomicUsize::new(0);

const LEGACY_PICKER_OFF: usize = 0x878;
const LEGACY_INTENT_OFF: usize = 0x8F0;
const LEGACY_BURST_OFF: usize = 0xE40;

unsafe extern "C" fn fake_picker_poll(
   out: *mut u64,
   _fut: *const u8,
   _cx: *mut c_void,
) -> *mut u64 {
   ORIG_CALLS.fetch_add(1, Ordering::AcqRel);
   unsafe { out.write(0x1234) };
   out
}

unsafe extern "C" fn fake_masked_paste(
   out: *mut i64,
   _sp: *const u8,
   _sl: usize,
   _pp: *const u8,
   _pl: usize,
) -> *mut i64 {
   ORIG_CALLS.fetch_add(1, Ordering::AcqRel);
   unsafe { out.write(42) };
   out
}

unsafe extern "C" fn fake_burst_count(_a0: usize, _a1: usize, _a2: usize) -> usize {
   ORIG_CALLS.fetch_add(1, Ordering::AcqRel);
   7
}

unsafe extern "C" fn fake_open_emoji_picker(
   _pane: *mut u8,
   _a2: usize,
   _a3: usize,
   _x: f32,
   _y: f32,
   _a6: usize,
   _a7: usize,
   _win: *mut c_void,
   _cx: *mut c_void,
) {
   ORIG_CALLS.fetch_add(1, Ordering::AcqRel);
}

unsafe extern "C" fn fake_toggle_burst(arg0: *mut u8, _win: *mut c_void, arg2: *mut c_void) {
   TOGGLE_CALLS.fetch_add(1, Ordering::AcqRel);
   LAST_TOGGLE_ARG0.store(arg0 as usize, Ordering::Release);
   LAST_TOGGLE_ARG2.store(arg2 as usize, Ordering::Release);
   if !TOGGLE_BURST_TAKES_PICKER.load(Ordering::Acquire) {
      unsafe { arg0.add(LEGACY_BURST_OFF).write(1) };
   }
}

unsafe extern "C" fn fake_quick_reactions_take(out: *mut u8, take_iter: *mut u8) -> *mut u8 {
   ORIG_CALLS.fetch_add(1, Ordering::AcqRel);
   let n = unsafe { take_iter.add(TAKE_ITER_COUNT_OFF).cast::<usize>().read() };
   LAST_TAKE_SEEN.store(n, Ordering::Release);
   out
}

unsafe extern "C" fn fake_hover_bar_shift(
   out: *mut u8,
   _caps: *const u8,
   shift_held: u8,
   _dev_mode: u8,
   _flag: u8,
) -> *mut u8 {
   ORIG_CALLS.fetch_add(1, Ordering::AcqRel);
   LAST_SHIFT_SEEN.store(usize::from(shift_held), Ordering::Release);
   // Discord hides quick reactions (`+0x19 = 0`) when `shift_held == 1`.
   unsafe {
      out.add(HOVER_BAR_SHOW_QUICK_REACTIONS_OFF)
         .write(u8::from(shift_held == 0))
   };
   out
}

fn install_picker_callbacks() {
   use phencord_sdk::types_v2_rest::{
      PickerSendEvent,
      PickerVerdict,
   };
   crate::wasm_v2_io::set_callbacks(crate::wasm_v2_io::IoCallbacks {
      on_picker_send: Some(std::sync::Arc::new(|_, ev| {
         match ev {
            PickerSendEvent::GifUrl(url) => PickerVerdict::InsertIntoComposer(url.clone()),
            PickerSendEvent::StickerId(id) => {
               if id.len() >= 17 && id.bytes().all(|b| b.is_ascii_digit()) {
                  PickerVerdict::InsertIntoComposer(format!("sticker:{id} "))
               } else {
                  PickerVerdict::Pass
               }
            },
         }
      })),
      ..crate::wasm_v2_io::IoCallbacks::default()
   });
}

fn enable_plugin(id: &str, cfg: &PhencordConfig) {
   use phencord_sdk::types_v2_system::{
      ClientUiPolicyPatch,
      ShowAllButtonsConfig,
      SuperReactionConfig,
   };
   match id {
      "gifPaste" => {
         install_picker_callbacks();
         crate::wasm_v2_io::set_picker_send_policy(id, true, false).unwrap();
      },
      "stickerPaste" => {
         install_picker_callbacks();
         crate::wasm_v2_io::set_picker_send_policy(id, false, true).unwrap();
      },
      "noMaskedUrlPaste" => {
         crate::wasm_bridge::set_client_ui_policy(id, &ClientUiPolicyPatch::NoMaskedUrlPaste(true))
            .unwrap();
      },
      "moreQuickReactions" => {
         let count = cfg
            .plugin_settings
            .get(id)
            .and_then(|m| m.get("reactionCount"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(3) as u32;
         crate::wasm_bridge::set_client_ui_policy(
            id,
            &ClientUiPolicyPatch::QuickReactionCount(Some(count)),
         )
         .unwrap();
      },
      "showAllMessageButtons" => {
         let hide_reactions = cfg
            .plugin_settings
            .get(id)
            .and_then(|m| m.get("noReactions"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
         crate::wasm_bridge::set_client_ui_policy(
            id,
            &ClientUiPolicyPatch::ShowAllMessageButtons(Some(ShowAllButtonsConfig {
               no_delete_safety: false,
               hide_reactions,
            })),
         )
         .unwrap();
      },
      "superReactionTweaks" => {
         let by_default = cfg
            .plugin_settings
            .get(id)
            .and_then(|m| m.get("superReactByDefault"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
         let unlimited = cfg
            .plugin_settings
            .get(id)
            .and_then(|m| m.get("unlimitedSuperReactionPlaying"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
         let limit = cfg
            .plugin_settings
            .get(id)
            .and_then(|m| m.get("superReactionPlayingLimit"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(8) as u32;
         crate::wasm_bridge::set_client_ui_policy(
            id,
            &ClientUiPolicyPatch::SuperReactionPolicy(Some(SuperReactionConfig {
               disable_super_reaction_by_default: !by_default,
               unlimited_super_reaction_playing:  unlimited,
               super_reaction_playing_limit:      limit,
            })),
         )
         .unwrap();
      },
      other => panic!("unexpected plugin {other}"),
   }
}

fn disable_plugin(id: &str) {
   match id {
      "gifPaste" | "stickerPaste" => {
         crate::wasm_v2_io::revoke_plugin(id);
      },
      "noMaskedUrlPaste"
      | "moreQuickReactions"
      | "showAllMessageButtons"
      | "superReactionTweaks" => {
         crate::wasm_bridge::revoke_plugin_v2_resources(id);
      },
      other => panic!("unexpected plugin {other}"),
   }
}

struct DetourResetGuard;

impl Drop for DetourResetGuard {
   fn drop(&mut self) {
      for id in [
         "gifPaste",
         "stickerPaste",
         "noMaskedUrlPaste",
         "moreQuickReactions",
         "showAllMessageButtons",
         "superReactionTweaks",
      ] {
         disable_plugin(id);
      }
      reset_for_tests();
      LAST_TOGGLE_ARG0.store(0, Ordering::Release);
      LAST_TOGGLE_ARG2.store(0, Ordering::Release);
   }
}

#[test]
fn gif_and_sticker_picker_detours_intercept_state_zero_and_fallback_otherwise() {
   let _theme_lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _det = DETOUR_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _act = ACTIONS_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _reset = DetourResetGuard;
   let env = EnvGuard::full();

   ORIG_GIF_PICKER_SEND.store(fake_picker_poll as *const () as usize, Ordering::Release);
   GIF_PICKER_STATE_OFF.store(0x60, Ordering::Release);
   GIF_URL_OFF.store(0x40, Ordering::Release);
   ORIG_STICKER_PICKER_SEND.store(fake_picker_poll as *const () as usize, Ordering::Release);
   STICKER_PICKER_STATE_OFF.store(0x40, Ordering::Release);

   // Prepare fake GIF future with valid URL String at dynamic +0x40
   // (`2.0.101686`) and state=0 at +0x60.
   let url = String::from("https://media.tenor.com/demo.gif");
   let mut gif_fut = [0u8; 0x80];
   unsafe {
      let base = gif_fut.as_mut_ptr().add(0x40);
      base.cast::<usize>().write_unaligned(url.capacity());
      base
         .add(8)
         .cast::<*const u8>()
         .write_unaligned(url.as_ptr());
      base.add(16).cast::<usize>().write_unaligned(url.len());
      gif_fut[0x60] = 0;
   }

   // Disabled: calls original poll.
   disable_plugin("gifPaste");
   ORIG_CALLS.store(0, Ordering::Release);
   let mut out = 0u64;
   unsafe { detour_gif_picker_send(&raw mut out, gif_fut.as_ptr(), std::ptr::null_mut()) };
   assert_eq!(ORIG_CALLS.load(Ordering::Acquire), 1);
   assert_eq!(out, 0x1234);

   // Enabled + state 0: intercepts, queues composer_insert, returns
   // Poll::Ready(Ok(())) literal.
   env.set_plugin_active("gifPaste", true);
   enable_plugin("gifPaste", &PhencordConfig::default());
   ORIG_CALLS.store(0, Ordering::Release);
   out = 0;
   unsafe { detour_gif_picker_send(&raw mut out, gif_fut.as_ptr(), std::ptr::null_mut()) };
   assert_eq!(ORIG_CALLS.load(Ordering::Acquire), 0);
   assert_eq!(out, 0x0000_0000_FFFF_FFFFu64);
   assert_eq!(gif_fut[0x60], 0);
   env.drain();
   assert_eq!(env.take_calls(), vec![(
      "composer_insert".to_owned(),
      format!("true:{url}")
   )]);

   // Revoking gifPaste before the next click forwards straight to original
   // poll.
   disable_plugin("gifPaste");
   unsafe { detour_gif_picker_send(&raw mut out, gif_fut.as_ptr(), std::ptr::null_mut()) };
   assert_eq!(ORIG_CALLS.load(Ordering::Acquire), 1);
   env.drain();
   assert!(env.take_calls().is_empty());

   // State != 0 (already in-flight): forwards to original poll.
   enable_plugin("gifPaste", &PhencordConfig::default());
   gif_fut[0x60] = 3;
   unsafe { detour_gif_picker_send(&raw mut out, gif_fut.as_ptr(), std::ptr::null_mut()) };
   assert_eq!(ORIG_CALLS.load(Ordering::Acquire), 2);
   disable_plugin("gifPaste");

   // Sticker future with valid snowflake at +0x28 and state=0 at +0x40.
   let mut st_fut = [0u8; 0x60];
   let valid_id: u64 = 749054660769218631;
   unsafe {
      st_fut
         .as_mut_ptr()
         .add(STICKER_ID_OFF)
         .cast::<u64>()
         .write_unaligned(valid_id);
      st_fut[0x40] = 0;
   }
   env.set_plugin_active("stickerPaste", true);
   enable_plugin("stickerPaste", &PhencordConfig::default());
   ORIG_CALLS.store(0, Ordering::Release);
   out = 0;
   unsafe { detour_sticker_picker_send(&raw mut out, st_fut.as_ptr(), std::ptr::null_mut()) };
   assert_eq!(ORIG_CALLS.load(Ordering::Acquire), 0);
   assert_eq!(out, 0x0000_0000_FFFF_FFFFu64);
   env.drain();
   assert_eq!(env.take_calls(), vec![(
      "composer_insert".to_owned(),
      format!("true:sticker:{valid_id} ")
   )]);

   // State != 0 (already in-flight): forwards to original poll instead of
   // re-inserting.
   ORIG_CALLS.store(0, Ordering::Release);
   st_fut[0x40] = 3;
   unsafe { detour_sticker_picker_send(&raw mut out, st_fut.as_ptr(), std::ptr::null_mut()) };
   assert_eq!(ORIG_CALLS.load(Ordering::Acquire), 1);
   env.drain();
   assert!(env.take_calls().is_empty());

   // Invalid sticker ID at state 0 falls through instead of swallowing the
   // click.
   st_fut[0x40] = 0;
   unsafe {
      st_fut
         .as_mut_ptr()
         .add(STICKER_ID_OFF)
         .cast::<u64>()
         .write_unaligned(42);
   }
   unsafe { detour_sticker_picker_send(&raw mut out, st_fut.as_ptr(), std::ptr::null_mut()) };
   assert_eq!(ORIG_CALLS.load(Ordering::Acquire), 2);
}

#[test]
fn masked_paste_quick_reactions_hover_shift_and_super_reaction_detours_honor_settings() {
   let _theme_lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _det = DETOUR_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _reset = DetourResetGuard;
   let cfg_default = PhencordConfig::default();

   // 1. noMaskedUrlPaste
   ORIG_MASKED_URL_PASTE.store(fake_masked_paste as *const () as usize, Ordering::Release);
   disable_plugin("noMaskedUrlPaste");
   let mut paste_out = 0i64;
   ORIG_CALLS.store(0, Ordering::Release);
   unsafe { detour_masked_url_paste(&raw mut paste_out, std::ptr::null(), 0, std::ptr::null(), 0) };
   assert_eq!((paste_out, ORIG_CALLS.load(Ordering::Acquire)), (42, 1));

   enable_plugin("noMaskedUrlPaste", &cfg_default);
   unsafe { detour_masked_url_paste(&raw mut paste_out, std::ptr::null(), 0, std::ptr::null(), 0) };
   assert_eq!((paste_out, ORIG_CALLS.load(Ordering::Acquire)), (-1, 1));
   disable_plugin("noMaskedUrlPaste");

   // 2. moreQuickReactions
   ORIG_QUICK_REACTIONS_TAKE.store(
      fake_quick_reactions_take as *const () as usize,
      Ordering::Release,
   );
   let mut take_iter = [0u8; 0x30];
   unsafe {
      take_iter
         .as_mut_ptr()
         .add(TAKE_ITER_COUNT_OFF)
         .cast::<usize>()
         .write(3)
   };
   disable_plugin("moreQuickReactions");
   unsafe { detour_quick_reactions_take(std::ptr::null_mut(), take_iter.as_mut_ptr()) };
   assert_eq!(LAST_TAKE_SEEN.load(Ordering::Acquire), 3);

   let mut cfg_qr = PhencordConfig::default();
   cfg_qr.set_plugin_setting("moreQuickReactions", "reactionCount", json!(11));
   enable_plugin("moreQuickReactions", &cfg_qr);
   unsafe { detour_quick_reactions_take(std::ptr::null_mut(), take_iter.as_mut_ptr()) };
   assert_eq!(LAST_TAKE_SEEN.load(Ordering::Acquire), 11);
   disable_plugin("moreQuickReactions");

   // 3. showAllMessageButtons
   ORIG_HOVER_BAR_SHIFT.store(
      fake_hover_bar_shift as *const () as usize,
      Ordering::Release,
   );
   let mut hover_out = [0u8; 0x20];
   disable_plugin("showAllMessageButtons");
   unsafe { detour_hover_bar_shift(hover_out.as_mut_ptr(), std::ptr::null(), 0, 0, 0) };
   assert_eq!(
      (LAST_SHIFT_SEEN.load(Ordering::Acquire), hover_out[0x19]),
      (0, 1)
   );

   // Enabled default (`noReactions = false`): forces shift=1 AND keeps quick
   // reactions (+0x19 = 1).
   enable_plugin("showAllMessageButtons", &cfg_default);
   unsafe { detour_hover_bar_shift(hover_out.as_mut_ptr(), std::ptr::null(), 0, 0, 0) };
   assert_eq!(
      (LAST_SHIFT_SEEN.load(Ordering::Acquire), hover_out[0x19]),
      (1, 1)
   );

   // Enabled with `noReactions = true`: forces shift=1 and leaves quick
   // reactions hidden (+0x19 = 0).
   let mut cfg_no_rx = PhencordConfig::default();
   cfg_no_rx.set_plugin_setting("showAllMessageButtons", "noReactions", json!(true));
   enable_plugin("showAllMessageButtons", &cfg_no_rx);
   unsafe { detour_hover_bar_shift(hover_out.as_mut_ptr(), std::ptr::null(), 0, 0, 0) };
   assert_eq!(
      (LAST_SHIFT_SEEN.load(Ordering::Acquire), hover_out[0x19]),
      (1, 0)
   );
   disable_plugin("showAllMessageButtons");

   // 4. superReactionTweaks: burst playing counter + open_emoji_picker default
   //    toggle.
   ORIG_BURST_PLAYING_COUNT.store(fake_burst_count as *const () as usize, Ordering::Release);
   ORIG_OPEN_EMOJI_PICKER.store(
      fake_open_emoji_picker as *const () as usize,
      Ordering::Release,
   );
   TOGGLE_BURST_FN.store(fake_toggle_burst as *const () as usize, Ordering::Release);
   CHAT_PANE_PICKER_OFF.store(LEGACY_PICKER_OFF, Ordering::Release);
   CHAT_PANE_INTENTION_OFF.store(LEGACY_INTENT_OFF, Ordering::Release);
   CHAT_PANE_BURST_OFF.store(LEGACY_BURST_OFF, Ordering::Release);
   TOGGLE_BURST_TAKES_PICKER.store(false, Ordering::Release);

   disable_plugin("superReactionTweaks");
   assert_eq!(unsafe { detour_burst_playing_count(0, 0, 0) }, 7);

   let mut cfg_sr = PhencordConfig::default();
   cfg_sr.set_plugin_setting("superReactionTweaks", "superReactByDefault", json!(true));
   cfg_sr.set_plugin_setting(
      "superReactionTweaks",
      "unlimitedSuperReactionPlaying",
      json!(false),
   );
   cfg_sr.set_plugin_setting("superReactionTweaks", "superReactionPlayingLimit", json!(5));
   enable_plugin("superReactionTweaks", &cfg_sr);
   // actual=7 >= limit=5 -> blocked (usize::MAX).
   assert_eq!(unsafe { detour_burst_playing_count(0, 0, 0) }, usize::MAX);

   cfg_sr.set_plugin_setting(
      "superReactionTweaks",
      "superReactionPlayingLimit",
      json!(20),
   );
   enable_plugin("superReactionTweaks", &cfg_sr);
   // actual=7 < limit=20 -> allowed (0 <= 4).
   assert_eq!(unsafe { detour_burst_playing_count(0, 0, 0) }, 0);

   cfg_sr.set_plugin_setting(
      "superReactionTweaks",
      "unlimitedSuperReactionPlaying",
      json!(true),
   );
   enable_plugin("superReactionTweaks", &cfg_sr);
   assert_eq!(unsafe { detour_burst_playing_count(0, 0, 0) }, 0);

   // Reaction picker open (`tag=0, intent=1, burst=0`) triggers `toggle_burst`
   // once (`2.0.101081` ABI).
   let mut pane = vec![0u8; 0x1100];
   let mut dummy_win = 1u8;
   let mut dummy_app = 7u8;
   let mut dummy_cx: *mut c_void = (&raw mut dummy_app).cast::<c_void>();
   unsafe {
      pane
         .as_mut_ptr()
         .add(LEGACY_PICKER_OFF)
         .cast::<u32>()
         .write_unaligned(0);
      pane
         .as_mut_ptr()
         .add(LEGACY_INTENT_OFF)
         .cast::<u64>()
         .write_unaligned(1);
      pane[LEGACY_BURST_OFF] = 0;
   }
   TOGGLE_CALLS.store(0, Ordering::Release);
   unsafe {
      detour_open_emoji_picker(
         pane.as_mut_ptr(),
         0,
         0,
         0.0,
         0.0,
         0,
         0,
         (&raw mut dummy_win).cast::<c_void>(),
         (&raw mut dummy_cx).cast::<c_void>(),
      );
   }
   assert_eq!(TOGGLE_CALLS.load(Ordering::Acquire), 1);
   assert_eq!(pane[LEGACY_BURST_OFF], 1);
   assert_eq!(
      LAST_TOGGLE_ARG0.load(Ordering::Acquire),
      pane.as_mut_ptr() as usize
   );
   assert_eq!(
      LAST_TOGGLE_ARG2.load(Ordering::Acquire),
      (&raw mut dummy_cx) as usize
   );

   // Already in Super Reaction mode (`burst=1`) must NOT double-toggle burst
   // back off.
   unsafe {
      detour_open_emoji_picker(
         pane.as_mut_ptr(),
         0,
         0,
         0.0,
         0.0,
         0,
         0,
         (&raw mut dummy_win).cast::<c_void>(),
         (&raw mut dummy_cx).cast::<c_void>(),
      );
   }
   assert_eq!(TOGGLE_CALLS.load(Ordering::Acquire), 1);
   assert_eq!(pane[LEGACY_BURST_OFF], 1);

   // Closed picker (`tag=2`, `CHAT_PANE_PICKER_CLOSED`) must NOT toggle burst.
   pane[LEGACY_BURST_OFF] = 0;
   unsafe {
      pane
         .as_mut_ptr()
         .add(LEGACY_PICKER_OFF)
         .cast::<u32>()
         .write_unaligned(CHAT_PANE_PICKER_CLOSED);
      detour_open_emoji_picker(
         pane.as_mut_ptr(),
         0,
         0,
         0.0,
         0.0,
         0,
         0,
         (&raw mut dummy_win).cast::<c_void>(),
         (&raw mut dummy_cx).cast::<c_void>(),
      );
   }
   assert_eq!(TOGGLE_CALLS.load(Ordering::Acquire), 1);
   assert_eq!(pane[LEGACY_BURST_OFF], 0);
   unsafe {
      pane
         .as_mut_ptr()
         .add(LEGACY_PICKER_OFF)
         .cast::<u32>()
         .write_unaligned(0);
   }

   // Non-reaction picker (`intent=3`, composer emoji picker) must NOT toggle
   // burst.
   pane[LEGACY_BURST_OFF] = 0;
   unsafe {
      pane
         .as_mut_ptr()
         .add(LEGACY_INTENT_OFF)
         .cast::<u64>()
         .write_unaligned(3);
      detour_open_emoji_picker(
         pane.as_mut_ptr(),
         0,
         0,
         0.0,
         0.0,
         0,
         0,
         (&raw mut dummy_win).cast::<c_void>(),
         (&raw mut dummy_cx).cast::<c_void>(),
      );
   }
   assert_eq!(TOGGLE_CALLS.load(Ordering::Acquire), 1);

   // `2.0.101686` ABI (`takes_picker=true`, shifted `0x9c8/0xa40/0x1020`):
   // flips `burst=1` directly and passes `(&mut EmojiPicker = pane + 0x9c8,
   // window, *cx = app)`, NEVER `chat_pane`!
   CHAT_PANE_PICKER_OFF.store(0x9C8, Ordering::Release);
   CHAT_PANE_INTENTION_OFF.store(0xA40, Ordering::Release);
   CHAT_PANE_BURST_OFF.store(0x1020, Ordering::Release);
   TOGGLE_BURST_TAKES_PICKER.store(true, Ordering::Release);
   unsafe {
      pane
         .as_mut_ptr()
         .add(0x9C8)
         .cast::<u32>()
         .write_unaligned(0);
      pane
         .as_mut_ptr()
         .add(0xA40)
         .cast::<u64>()
         .write_unaligned(1);
      pane[0x1020] = 0;
      detour_open_emoji_picker(
         pane.as_mut_ptr(),
         0,
         0,
         0.0,
         0.0,
         0,
         0,
         (&raw mut dummy_win).cast::<c_void>(),
         (&raw mut dummy_cx).cast::<c_void>(),
      );
   }
   assert_eq!(TOGGLE_CALLS.load(Ordering::Acquire), 2);
   assert_eq!(pane[0x1020], 1);
   assert_eq!(
      LAST_TOGGLE_ARG0.load(Ordering::Acquire),
      pane.as_mut_ptr() as usize + 0x9C8
   );
   assert_eq!(
      LAST_TOGGLE_ARG2.load(Ordering::Acquire),
      (&raw mut dummy_app) as usize
   );

   // Fail closed when any required offset is 0 (unscanned).
   pane[0x1020] = 0;
   CHAT_PANE_BURST_OFF.store(0, Ordering::Release);
   unsafe {
      detour_open_emoji_picker(
         pane.as_mut_ptr(),
         0,
         0,
         0.0,
         0.0,
         0,
         0,
         (&raw mut dummy_win).cast::<c_void>(),
         (&raw mut dummy_cx).cast::<c_void>(),
      );
   }
   assert_eq!(TOGGLE_CALLS.load(Ordering::Acquire), 2);
   assert_eq!(pane[0x1020], 0);
   CHAT_PANE_BURST_OFF.store(0x1020, Ordering::Release);

   // `superReactByDefault = false` must NOT toggle burst even for reaction
   // picker.
   cfg_sr.set_plugin_setting("superReactionTweaks", "superReactByDefault", json!(false));
   enable_plugin("superReactionTweaks", &cfg_sr);
   unsafe {
      pane
         .as_mut_ptr()
         .add(0xA40)
         .cast::<u64>()
         .write_unaligned(1);
      detour_open_emoji_picker(
         pane.as_mut_ptr(),
         0,
         0,
         0.0,
         0.0,
         0,
         0,
         (&raw mut dummy_win).cast::<c_void>(),
         (&raw mut dummy_cx).cast::<c_void>(),
      );
   }
   assert_eq!(TOGGLE_CALLS.load(Ordering::Acquire), 2);
}

#[test]
fn wasm_picker_detour_catches_panic_and_fails_open() {
   let _wasm_lock = crate::wasm_v2_io::state::TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _det = DETOUR_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _reset = DetourResetGuard;

   ORIG_GIF_PICKER_SEND.store(fake_picker_poll as *const () as usize, Ordering::Release);
   GIF_PICKER_STATE_OFF.store(0x60, Ordering::Release);
   GIF_URL_OFF.store(0x40, Ordering::Release);
   ORIG_STICKER_PICKER_SEND.store(fake_picker_poll as *const () as usize, Ordering::Release);
   STICKER_PICKER_STATE_OFF.store(0x40, Ordering::Release);

   crate::wasm_v2_io::state::set_callbacks(crate::wasm_v2_io::IoCallbacks {
      on_picker_send: Some(std::sync::Arc::new(|_, _| panic!("boom from wasm"))),
      ..crate::wasm_v2_io::IoCallbacks::default()
   });
   crate::wasm_v2_io::backend::set_picker_send_policy("panic-p", true, true).unwrap();

   let url = String::from("https://media.tenor.com/panic.gif");
   let mut gif_fut = [0u8; 0x80];
   unsafe {
      let base = gif_fut.as_mut_ptr().add(0x40);
      base.cast::<usize>().write_unaligned(url.capacity());
      base
         .add(8)
         .cast::<*const u8>()
         .write_unaligned(url.as_ptr());
      base.add(16).cast::<usize>().write_unaligned(url.len());
      gif_fut[0x60] = 0;
   }
   let mut st_fut = [0u8; 0x60];
   unsafe {
      st_fut
         .as_mut_ptr()
         .add(STICKER_ID_OFF)
         .cast::<u64>()
         .write_unaligned(749054660769218631);
      st_fut[0x40] = 0;
   }

   ORIG_CALLS.store(0, Ordering::Release);
   let mut out = 0u64;
   unsafe { detour_gif_picker_send(&raw mut out, gif_fut.as_ptr(), std::ptr::null_mut()) };
   assert_eq!(out, 0x1234);
   out = 0;
   unsafe { detour_sticker_picker_send(&raw mut out, st_fut.as_ptr(), std::ptr::null_mut()) };
   assert_eq!(out, 0x1234);
   assert_eq!(ORIG_CALLS.load(Ordering::Acquire), 2);

   crate::wasm_v2_io::state::revoke_plugin("panic-p");
   crate::wasm_v2_io::state::set_callbacks(crate::wasm_v2_io::IoCallbacks::default());
}

static LAST_PICKED: Mutex<[usize; 7]> = Mutex::new([0; 7]);

unsafe extern "C" fn fake_sticker_picked(
   pane: *mut c_void,
   sticker: *const u8,
   flag: usize,
   stage: usize,
   a4: usize,
   a5: usize,
   cx: *mut c_void,
) {
   *LAST_PICKED.lock().unwrap() = [
      pane as usize,
      sticker as usize,
      flag,
      stage,
      a4,
      a5,
      cx as usize,
   ];
}

#[test]
fn a_picked_sticker_waits_above_the_message_box_only_while_the_plugin_is_on() {
   use super::super::sticker_picked_hook::{
      DETOUR_FOR_TESTS,
      set_original_for_tests,
   };

   let _theme_lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _det = DETOUR_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _act = ACTIONS_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _guard = DetourResetGuard;
   install_picker_callbacks();
   set_original_for_tests(fake_sticker_picked as *const () as usize);

   let pick = |id: u64, stage: usize| {
      let mut sticker = [0u64; 5];
      sticker[3] = id;
      let at = sticker.as_ptr() as usize;
      // SAFETY: The detour only reads the id of this sticker, the other
      // arguments are handed on as they are.
      unsafe { DETOUR_FOR_TESTS(1 as _, at as _, 2, stage, 3, 4, 5 as _) };
      let seen = *LAST_PICKED.lock().unwrap();
      assert_eq!([seen[0], seen[2], seen[4], seen[5], seen[6]], [
         1, 2, 3, 4, 5
      ]);
      assert_eq!(seen[1], at);
      seen[3]
   };
   let id = 749_054_660_769_218_631;
   assert_eq!(pick(id, 0), 0, "the plugin is off");
   enable_plugin("stickerPaste", &PhencordConfig::default());
   assert_eq!(pick(id, 0), 1);
   assert_eq!(pick(id, 1), 1);
   assert_eq!(pick(7, 0), 0, "not an id");
   disable_plugin("stickerPaste");
   assert_eq!(pick(id, 0), 0);
   set_original_for_tests(0);
}

#[test]
fn a_picked_sticker_is_hooked_when_the_plugin_goes_on_and_not_before() {
   use phencord_hook::memory::TrampolinePage;

   use super::super::{
      install::tests::RELOCATABLE_BUSY_STUB,
      sticker_picked_hook::set_original_for_tests,
   };

   let _theme_lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _det = DETOUR_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _act = ACTIONS_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _guard = DetourResetGuard;
   set_original_for_tests(0);
   let function = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
   let sigs = ComposerHookSigs {
      sticker_picked_rva: Some(function.as_ptr() as u64),
      ..ComposerHookSigs::default()
   };
   let sync = || {
      let mut outcome = SyncOutcome::default();
      // SAFETY: the only address is the one of a live function that nobody
      // calls.
      unsafe { sync_composer_hooks(0, &sigs, HookCaps::NONE, &mut outcome) }
   };
   assert_eq!(sync(), HookCaps::NONE);
   enable_plugin("stickerPaste", &PhencordConfig::default());
   assert_eq!(sync(), HookCaps::PICKER_SEND);
   set_original_for_tests(0);
}
