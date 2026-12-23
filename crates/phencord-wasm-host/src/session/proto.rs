//! Just enough of protocol buffers to change a part of a message.

#![forbid(unsafe_code)]

use base64::{
   Engine as _,
   engine::general_purpose::STANDARD as BASE64,
};

/// Puts the outermost fields of `changed` in the place of those in `all`, both
/// Base64 of a message.
pub(super) fn replace_fields(all: &str, changed: &str) -> Option<String> {
   let (all, changed) = (BASE64.decode(all).ok()?, BASE64.decode(changed).ok()?);
   let new = fields(&changed)?;
   let mut out: Vec<u8> = fields(&all)?
      .into_iter()
      .filter(|(number, _)| new.iter().all(|(other, _)| other != number))
      .flat_map(|(_, bytes)| bytes)
      .copied()
      .collect();
   out.extend_from_slice(&changed);
   Some(BASE64.encode(out))
}

/// The number and all bytes of every outermost field.
fn fields(mut message: &[u8]) -> Option<Vec<(u64, &[u8])>> {
   let mut fields = Vec::new();
   while !message.is_empty() {
      let (tag, start) = varint(message)?;
      let body = &message[start..];
      let len = match tag & 7 {
         0 => varint(body)?.1,
         1 => 8,
         2 => {
            let (bytes, prefix) = varint(body)?;
            prefix.checked_add(usize::try_from(bytes).ok()?)?
         },
         5 => 4,
         _ => return None,
      };
      let (field, rest) = message.split_at_checked(start.checked_add(len)?)?;
      fields.push((tag >> 3, field));
      message = rest;
   }
   Some(fields)
}

/// A number and how many bytes it takes.
fn varint(bytes: &[u8]) -> Option<(u64, usize)> {
   let mut value = 0;
   for (at, byte) in bytes.iter().take(10).enumerate() {
      value |= u64::from(byte & 0x7F) << (7 * at);
      if byte & 0x80 == 0 {
         return Some((value, at + 1));
      }
   }
   None
}
