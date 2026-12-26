//! UTF-8 bounds, text sanitization, and Windows UTF-16 surrogate decoding for
//! native in-Discord inputs.
#![forbid(unsafe_code)]

/// Maximum UTF-8 byte length accepted by any native Phencord text input
/// (prevents OOM / huge `config.json`).
pub const MAX_INPUT_BYTES: usize = 16_384;

pub(super) fn truncate_utf8_to_max(s: &str, max_bytes: usize) -> String {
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
pub(super) fn collect_sanitized_capped(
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
