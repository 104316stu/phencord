//! The shortcut that saves, which works in other programs too. It is only
//! taken while there is something to save.

use std::sync::atomic::{
   AtomicBool,
   Ordering,
};

use windows::Win32::UI::{
   Input::KeyboardAndMouse::{
      HOT_KEY_MODIFIERS,
      MOD_ALT,
      MOD_CONTROL,
      MOD_NOREPEAT,
      MOD_SHIFT,
      RegisterHotKey,
      UnregisterHotKey,
      VK_F8,
      VK_F9,
      VK_F10,
   },
   WindowsAndMessaging::{
      GetMessageW,
      KillTimer,
      MSG,
      SetTimer,
      WM_HOTKEY,
      WM_TIMER,
   },
};

use super::{
   SHORTCUT,
   save,
   streams,
};
use crate::plugins::api::actions::ToastKind;

const HOTKEY: i32 = 1;
const LOOKS_EACH_MS: u32 = 3_000;

static LISTENS: AtomicBool = AtomicBool::new(false);

/// In the order of the plugin's setting.
fn shortcut(number: u32) -> (HOT_KEY_MODIFIERS, u32, &'static str) {
   match number {
      1 => (MOD_ALT, u32::from(b'S'), "Alt+S"),
      2 => (MOD_CONTROL | MOD_SHIFT, u32::from(b'S'), "Ctrl+Shift+S"),
      3 => (HOT_KEY_MODIFIERS(0), u32::from(VK_F8.0), "F8"),
      4 => (HOT_KEY_MODIFIERS(0), u32::from(VK_F9.0), "F9"),
      5 => (MOD_ALT, u32::from(VK_F10.0), "Alt+F10"),
      _ => (MOD_ALT, u32::from(b'C'), "Alt+C"),
   }
}

/// Takes the shortcut in place of the one before.
fn take(number: u32) {
   let (with, key, name) = shortcut(number);
   // SAFETY: Belongs to the thread that calls, which is the one below.
   let taken = unsafe {
      let _ = UnregisterHotKey(None, HOTKEY);
      RegisterHotKey(None, HOTKEY, with | MOD_NOREPEAT, key)
   };
   match taken {
      Ok(()) => log::info!("streamClips: {name} saves a clip"),
      Err(error) => {
         log::warn!("streamClips: {name} can't be used: {error}");
         crate::actions::toast(
            &format!(
               "StreamClips: another program uses {name}. Choose another shortcut in its settings."
            ),
            ToastKind::Error,
         );
      },
   }
}

/// Listens until no stream is left.
pub(super) fn listen() {
   if LISTENS.swap(true, Ordering::AcqRel) {
      return;
   }
   let made = std::thread::Builder::new()
      .name("phencord-stream-clips-keys".to_owned())
      .spawn(|| {
         run();
         LISTENS.store(false, Ordering::Release);
         // One may have come just now.
         if streams::tidy() {
            listen();
         }
      });
   if made.is_err() {
      LISTENS.store(false, Ordering::Release);
   }
}

fn run() {
   let mut number = SHORTCUT.load(Ordering::Relaxed);
   take(number);
   // SAFETY: Plain calls for the messages of this thread.
   unsafe {
      let timer = SetTimer(None, 0, LOOKS_EACH_MS, None);
      let mut message = MSG::default();
      while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {
         match message.message {
            WM_HOTKEY => save::save_all(),
            WM_TIMER => {
               if !streams::tidy() {
                  break;
               }
               let now = SHORTCUT.load(Ordering::Relaxed);
               if now != number {
                  number = now;
                  take(number);
               }
            },
            _ => {},
         }
      }
      let _ = KillTimer(None, timer);
      let _ = UnregisterHotKey(None, HOTKEY);
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn every_shortcut_is_another_one() {
      let names: std::collections::BTreeSet<_> = (0..6).map(|number| shortcut(number).2).collect();
      assert_eq!(names.len(), 6);
      assert_eq!(shortcut(99).2, "Alt+C");
   }
}
