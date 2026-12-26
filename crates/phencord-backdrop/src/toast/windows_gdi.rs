//! Text of the card on Windows, with GDI and ClearType.

use std::{
   ffi::c_void,
   ptr,
};

use super::{
   layout::PromptRect,
   style::Color,
   win_card::{
      Align,
      Font,
      Text,
   },
};
use crate::windows::win32::{
   DeleteObject,
   Rect,
   SelectObject,
};

const TRANSPARENT_BK: i32 = 1;
const DT_LEFT: u32 = 0x0000;
const DT_CENTER: u32 = 0x0001;
const DT_RIGHT: u32 = 0x0002;
const DT_VCENTER: u32 = 0x0004;
const DT_WORDBREAK: u32 = 0x0010;
const DT_SINGLELINE: u32 = 0x0020;
const DT_CALCRECT: u32 = 0x0400;
const DT_NOPREFIX: u32 = 0x0800;
const DT_END_ELLIPSIS: u32 = 0x8000;
const DEFAULT_CHARSET: u32 = 1;
const OUT_DEFAULT_PRECIS: u32 = 0;
const CLIP_DEFAULT_PRECIS: u32 = 0;
const CLEARTYPE_QUALITY: u32 = 5;
const DEFAULT_PITCH: u32 = 0;

// SAFETY: Standard Windows SDK `user32.dll` symbol declarations matching Win32
// ABI.
#[link(name = "user32")]
unsafe extern "system" {
   fn DrawTextW(hdc: *mut c_void, text: *const u16, len: i32, rect: *mut Rect, fmt: u32) -> i32;
}

// SAFETY: Standard Windows SDK `gdi32.dll` symbol declarations matching Win32
// ABI.
#[link(name = "gdi32")]
unsafe extern "system" {
   fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
   fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
   fn CreateFontW(
      height: i32,
      width: i32,
      escapement: i32,
      orientation: i32,
      weight: i32,
      italic: u32,
      underline: u32,
      strikeout: u32,
      charset: u32,
      out_prec: u32,
      clip_prec: u32,
      quality: u32,
      pitch: u32,
      face: *const u16,
   ) -> *mut c_void;
}

fn pixels(points: f64, scale: f64) -> i32 {
   (points * scale).round() as i32
}

fn to_rect(place: PromptRect, scale: f64) -> Rect {
   Rect {
      left:   pixels(place.x, scale),
      top:    pixels(place.y, scale),
      right:  pixels(place.x + place.width, scale),
      bottom: pixels(place.y + place.height, scale),
   }
}

/// # Safety
/// `hdc` is a live device context of this thread.
pub(super) unsafe fn draw_text(hdc: *mut c_void, text: &Text, card: Color, scale: f64) {
   let format = match text.align {
      Align::Left => DT_LEFT | DT_SINGLELINE,
      Align::Center => DT_CENTER | DT_VCENTER | DT_SINGLELINE,
      Align::Right => DT_RIGHT | DT_SINGLELINE,
      Align::Paragraph => DT_LEFT | DT_WORDBREAK,
   };
   let mut rect = to_rect(text.rect, scale);
   // SAFETY: the caller's promise.
   unsafe {
      SetBkMode(hdc, TRANSPARENT_BK);
      SetTextColor(hdc, text.color.colorref_over(card));
      with_font(hdc, text.font, scale, || {
         put(hdc, &text.text, &mut rect, format | DT_END_ELLIPSIS);
      });
   }
}

/// Width of one line of text in points.
///
/// # Safety
/// `hdc` is a live device context of this thread.
pub(super) unsafe fn width_of(hdc: *mut c_void, text: &str, font: Font, scale: f64) -> f64 {
   let mut rect = Rect::default();
   // SAFETY: the caller's promise; `DT_CALCRECT` only measures.
   unsafe {
      with_font(hdc, font, scale, || {
         put(hdc, text, &mut rect, DT_LEFT | DT_SINGLELINE | DT_CALCRECT);
      });
   }
   f64::from(rect.width()) / scale
}

unsafe fn put(hdc: *mut c_void, text: &str, rect: &mut Rect, format: u32) {
   let text: Vec<u16> = text.encode_utf16().collect();
   let length = i32::try_from(text.len()).unwrap_or(i32::MAX);
   // SAFETY: `text` has `length` units, and without `DT_MODIFYSTRING` Windows
   // only reads them.
   unsafe {
      DrawTextW(hdc, text.as_ptr(), length, rect, format | DT_NOPREFIX);
   }
}

unsafe fn with_font(hdc: *mut c_void, font: Font, scale: f64, write: impl FnOnce()) {
   let face: Vec<u16> = "Segoe UI".encode_utf16().chain(Some(0)).collect();
   // SAFETY: `face` ends with a null; the font leaves the context before it is
   // deleted.
   unsafe {
      let handle = CreateFontW(
         -pixels(font.size, scale).max(9),
         0,
         0,
         0,
         font.weight,
         0,
         0,
         0,
         DEFAULT_CHARSET,
         OUT_DEFAULT_PRECIS,
         CLIP_DEFAULT_PRECIS,
         CLEARTYPE_QUALITY,
         DEFAULT_PITCH,
         face.as_ptr(),
      );
      let old = if handle.is_null() {
         ptr::null_mut()
      } else {
         SelectObject(hdc, handle)
      };
      write();
      if !old.is_null() {
         SelectObject(hdc, old);
      }
      if !handle.is_null() {
         DeleteObject(handle);
      }
   }
}
