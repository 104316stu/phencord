//! Pure Windows virtual-key and modifier translation helpers.

use super::keybinds::{
   KeyCode,
   ModifierMask,
};

pub(super) const VK_BACK: usize = 0x08;
pub(super) const VK_TAB: usize = 0x09;
pub(super) const VK_RETURN: usize = 0x0D;
pub(super) const VK_SHIFT: usize = 0x10;
pub(super) const VK_CONTROL: usize = 0x11;
pub(super) const VK_MENU: usize = 0x12;
pub(super) const VK_ESCAPE: usize = 0x1B;
pub(super) const VK_UP: usize = 0x26;
pub(super) const VK_DOWN: usize = 0x28;
pub(super) const VK_DELETE: usize = 0x2E;
pub(super) const VK_LWIN: usize = 0x5B;
pub(super) const VK_RWIN: usize = 0x5C;
pub(super) const VK_LSHIFT: usize = 0xA0;
pub(super) const VK_RSHIFT: usize = 0xA1;
pub(super) const VK_LCONTROL: usize = 0xA2;
pub(super) const VK_RCONTROL: usize = 0xA3;
pub(super) const VK_LMENU: usize = 0xA4;
pub(super) const VK_RMENU: usize = 0xA5;
pub(super) const VK_F1: usize = 0x70;
pub(super) const VK_F2: usize = 0x71;
pub(super) const VK_F3: usize = 0x72;
pub(super) const VK_F4: usize = 0x73;
pub(super) const VK_F5: usize = 0x74;
pub(super) const VK_F6: usize = 0x75;
pub(super) const VK_F7: usize = 0x76;
pub(super) const VK_F8: usize = 0x77;
pub(super) const VK_F9: usize = 0x78;
pub(super) const VK_F10: usize = 0x79;
pub(super) const VK_F11: usize = 0x7A;
pub(super) const VK_F12: usize = 0x7B;

/// Builds a [`ModifierMask`] from Windows modifier key states.
pub(super) fn modifiers_from_flags(shift: bool, ctrl: bool, alt: bool, win: bool) -> ModifierMask {
   let mut mask = ModifierMask::NONE;
   if ctrl {
      mask |= ModifierMask::CTRL;
   }
   if shift {
      mask |= ModifierMask::SHIFT;
   }
   if alt {
      mask |= ModifierMask::ALT;
   }
   if win {
      mask |= ModifierMask::PLATFORM;
   }
   mask
}

/// Resolves Windows modifier flags for a key event, adjusting the key being
/// pressed or released so L/R pairs and synthetic messages stay consistent even
/// when `GetKeyState` lags behind the queued event.
pub(super) fn resolve_win_modifiers(
   vk: usize,
   is_down: bool,
   mut down: impl FnMut(usize) -> bool,
) -> ModifierMask {
   let mut side = |combined: usize, left: usize, right: usize| -> bool {
      if is_down {
         down(combined) || vk == combined || vk == left || vk == right
      } else if vk == combined {
         false
      } else if vk == left {
         down(right)
      } else if vk == right {
         down(left)
      } else {
         down(combined)
      }
   };
   let shift = side(VK_SHIFT, VK_LSHIFT, VK_RSHIFT);
   let ctrl = side(VK_CONTROL, VK_LCONTROL, VK_RCONTROL);
   let alt = side(VK_MENU, VK_LMENU, VK_RMENU);
   let win = if is_down {
      down(VK_LWIN) || down(VK_RWIN) || vk == VK_LWIN || vk == VK_RWIN
   } else if vk == VK_LWIN {
      down(VK_RWIN)
   } else if vk == VK_RWIN {
      down(VK_LWIN)
   } else {
      down(VK_LWIN) || down(VK_RWIN)
   };
   modifiers_from_flags(shift, ctrl, alt, win)
}

/// Translates a Win32 virtual-key code into an allowlisted [`KeyCode`].
/// Printable letters, digits, space, and punctuation always return `None`.
pub(super) fn translate_win_vk(vk: usize) -> Option<KeyCode> {
   match vk {
      VK_UP => Some(KeyCode::ArrowUp),
      VK_DOWN => Some(KeyCode::ArrowDown),
      VK_ESCAPE => Some(KeyCode::Escape),
      VK_BACK => Some(KeyCode::Backspace),
      VK_DELETE => Some(KeyCode::Delete),
      VK_RETURN => Some(KeyCode::Enter),
      VK_TAB => Some(KeyCode::Tab),
      VK_F1 => Some(KeyCode::F1),
      VK_F2 => Some(KeyCode::F2),
      VK_F3 => Some(KeyCode::F3),
      VK_F4 => Some(KeyCode::F4),
      VK_F5 => Some(KeyCode::F5),
      VK_F6 => Some(KeyCode::F6),
      VK_F7 => Some(KeyCode::F7),
      VK_F8 => Some(KeyCode::F8),
      VK_F9 => Some(KeyCode::F9),
      VK_F10 => Some(KeyCode::F10),
      VK_F11 => Some(KeyCode::F11),
      VK_F12 => Some(KeyCode::F12),
      _ => None,
   }
}
