//! Pure macOS virtual keycode and modifier translation helpers.

use super::keybinds::{
   KeyCode,
   ModifierMask,
};

pub(super) const MOD_SHIFT: u64 = 1 << 17;
pub(super) const MOD_CTRL: u64 = 1 << 18;
pub(super) const MOD_OPT: u64 = 1 << 19;
pub(super) const MOD_CMD: u64 = 1 << 20;
#[cfg(target_os = "macos")]
pub(super) const KEY_CODE_F1: u16 = 0x7A; // 122

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EditShortcut {
   SelectAll,
   Cut,
   Copy,
   Paste,
}

#[cfg(target_os = "macos")]
/// Maps `Cmd`/`Ctrl` editing shortcuts by lowercased
/// `charactersIgnoringModifiers` first so AZERTY/Dvorak layouts match their
/// logical letter, falling back to physical ANSI `keyCode` (`0/7/8/9`) only
/// when `charactersIgnoringModifiers` is empty or non-ASCII (e.g. Cyrillic).
pub(super) fn map_edit_shortcut(
   chars_ignoring_mods: Option<&str>,
   key_code: u16,
) -> Option<EditShortcut> {
   let chars = chars_ignoring_mods.unwrap_or("");
   if !chars.is_empty() && chars.is_ascii() {
      return match chars.to_ascii_lowercase().as_str() {
         "a" => Some(EditShortcut::SelectAll),
         "x" => Some(EditShortcut::Cut),
         "c" => Some(EditShortcut::Copy),
         "v" => Some(EditShortcut::Paste),
         _ => None,
      };
   }
   match key_code {
      0 => Some(EditShortcut::SelectAll),
      7 => Some(EditShortcut::Cut),
      8 => Some(EditShortcut::Copy),
      9 => Some(EditShortcut::Paste),
      _ => None,
   }
}

#[cfg(target_os = "macos")]
/// Returns `true` when `NoF1` should swallow this `KeyDown` event.
/// Suppresses bare `F1` (and `Shift`/`CapsLock`/`Fn`+`F1`) while letting
/// `Cmd`/`Ctrl`/`Option`+`F1` pass through to macOS and app shortcuts.
pub(super) fn should_suppress_f1(key_code: u16, mods: u64, no_f1_active: bool) -> bool {
   no_f1_active && key_code == KEY_CODE_F1 && (mods & (MOD_CMD | MOD_CTRL | MOD_OPT)) == 0
}

/// Translates AppKit `NSEventModifierFlags` into [`ModifierMask`].
pub(super) fn modifiers_from_macos(flags: u64) -> ModifierMask {
   let mut mask = ModifierMask::NONE;
   if (flags & MOD_CTRL) != 0 {
      mask |= ModifierMask::CTRL;
   }
   if (flags & MOD_SHIFT) != 0 {
      mask |= ModifierMask::SHIFT;
   }
   if (flags & MOD_OPT) != 0 {
      mask |= ModifierMask::ALT;
   }
   if (flags & MOD_CMD) != 0 {
      mask |= ModifierMask::PLATFORM;
   }
   mask
}

/// Translates a macOS virtual keycode into an allowlisted [`KeyCode`].
/// Printable letters, digits, space, and punctuation always return `None`.
pub(super) fn translate_macos_key_code(key_code: u16) -> Option<KeyCode> {
   match key_code {
      0x7E => Some(KeyCode::ArrowUp),
      0x7D => Some(KeyCode::ArrowDown),
      0x35 => Some(KeyCode::Escape),
      0x33 => Some(KeyCode::Backspace),
      0x75 => Some(KeyCode::Delete),
      0x24 | 0x4C => Some(KeyCode::Enter),
      0x30 => Some(KeyCode::Tab),
      0x7A => Some(KeyCode::F1),
      0x78 => Some(KeyCode::F2),
      0x63 => Some(KeyCode::F3),
      0x76 => Some(KeyCode::F4),
      0x60 => Some(KeyCode::F5),
      0x61 => Some(KeyCode::F6),
      0x62 => Some(KeyCode::F7),
      0x64 => Some(KeyCode::F8),
      0x65 => Some(KeyCode::F9),
      0x6D => Some(KeyCode::F10),
      0x67 => Some(KeyCode::F11),
      0x6F => Some(KeyCode::F12),
      _ => None,
   }
}
