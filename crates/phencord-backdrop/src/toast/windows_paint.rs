//! Brings the card to its window on Windows.

use std::{
   ffi::c_void,
   sync::atomic::Ordering,
};

use super::{
   canvas::Canvas,
   skin,
   win_card::{
      self,
      WinRenderMode,
   },
   windows::DWM_ROUNDED,
   windows_gdi::{
      draw_text,
      width_of,
   },
};
use crate::windows::win32::{
   BitBlt,
   CreateCompatibleDC,
   DeleteDC,
   DeleteObject,
   GetClientRect,
   Rect,
   SRCCOPY,
   SelectObject,
   create_dib_from_bgra,
};

/// Paints the whole card in memory and shows it in one go, for the `dpi` that
/// the card was measured with. The mouse is asked by the same, and the window
/// may lie on a monitor with another one by now.
///
/// # Safety
/// Must be called during `WM_PAINT` with a valid `hwnd` and paint `hdc`.
pub(super) unsafe fn paint_toast_buffered(
   hwnd: *mut c_void,
   hdc: *mut c_void,
   mode: &WinRenderMode,
   dpi: u32,
) {
   let mut client = Rect::default();
   // SAFETY: `hwnd` is live, `client` is one `RECT`.
   if unsafe { GetClientRect(hwnd, &mut client) } == 0 {
      return;
   }
   let (Ok(width), Ok(height)) = (
      usize::try_from(client.width()),
      usize::try_from(client.height()),
   ) else {
      return;
   };
   if width == 0 || height == 0 {
      return;
   }
   let scale = f64::from(dpi) / 96.0;
   let skin = skin::worn();
   let mut pixels = vec![0u8; width * height * 4];
   let texts = win_card::draw(
      &mut Canvas::new(&mut pixels, width, scale),
      &skin,
      mode,
      [width as f64 / scale, height as f64 / scale],
      DWM_ROUNDED.load(Ordering::Acquire),
      // SAFETY: `hdc` is live until this function returns.
      &|text, font| unsafe { width_of(hdc, text, font, scale) },
   );
   // SAFETY: every handle is checked, and none is in use when it goes.
   unsafe {
      let bitmap = create_dib_from_bgra(&pixels, width as u32, height as u32);
      if bitmap.is_null() {
         return;
      }
      let memory = CreateCompatibleDC(hdc);
      if !memory.is_null() {
         let old = SelectObject(memory, bitmap);
         for text in &texts {
            draw_text(memory, text, skin.palette.card, scale);
         }
         let _ = BitBlt(
            hdc,
            0,
            0,
            client.width(),
            client.height(),
            memory,
            0,
            0,
            SRCCOPY,
         );
         SelectObject(memory, old);
         DeleteDC(memory);
      }
      DeleteObject(bitmap);
   }
}

#[cfg(test)]
#[path = "windows_paint_tests.rs"]
mod tests;
