//! Allocation-minimal raw-JSON top-level object sanitizer (zero
//! `serde_json::Value` DOM parsing).

pub(crate) const MAX_PAYLOAD_BYTES: usize = 2 * 1024 * 1024;
const MAX_JSON_DEPTH: usize = 128;

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
   while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
      i += 1;
   }
   i
}

fn parse_hex4(bytes: &[u8]) -> Option<u16> {
   let slice = bytes.get(..4)?;
   if !slice.iter().all(u8::is_ascii_hexdigit) {
      return None;
   }
   let mut val = 0u16;
   for &b in slice {
      let d = match b {
         b'0'..=b'9' => b - b'0',
         b'a'..=b'f' => b - b'a' + 10,
         b'A'..=b'F' => b - b'A' + 10,
         _ => return None,
      };
      val = (val << 4) | u16::from(d);
   }
   Some(val)
}

/// Scans a JSON string starting at `start` (pointing at `"`), returning the
/// index immediately after the closing `"`.
fn scan_json_string(bytes: &[u8], start: usize) -> Option<usize> {
   if bytes.get(start) != Some(&b'"') {
      return None;
   }
   let mut i = start + 1;
   while let Some(&b) = bytes.get(i) {
      match b {
         b'\\' => {
            let &esc = bytes.get(i + 1)?;
            if esc == b'u' {
               let code = parse_hex4(bytes.get(i + 2..i + 6)?)?;
               if (0xD800..=0xDBFF).contains(&code) {
                  if bytes.get(i + 6..i + 8) != Some(b"\\u") {
                     return None;
                  }
                  let low = parse_hex4(bytes.get(i + 8..i + 12)?)?;
                  if !(0xDC00..=0xDFFF).contains(&low) {
                     return None;
                  }
                  i += 12;
               } else if (0xDC00..=0xDFFF).contains(&code) {
                  return None;
               } else {
                  i += 6;
               }
            } else if matches!(
               esc,
               b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't'
            ) {
               i += 2;
            } else {
               return None;
            }
         },
         b'"' => return Some(i + 1),
         0x00..=0x1F => return None,
         _ => i += 1,
      }
   }
   None
}

fn scan_json_number(bytes: &[u8], start: usize) -> Option<usize> {
   let mut i = start;
   if bytes.get(i) == Some(&b'-') {
      i += 1;
   }
   match bytes.get(i)? {
      b'0' => i += 1,
      b'1'..=b'9' => {
         i += 1;
         while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
         }
      },
      _ => return None,
   }
   if bytes.get(i) == Some(&b'.') {
      i += 1;
      if !bytes.get(i).is_some_and(u8::is_ascii_digit) {
         return None;
      }
      while bytes.get(i).is_some_and(u8::is_ascii_digit) {
         i += 1;
      }
   }
   if matches!(bytes.get(i), Some(b'e' | b'E')) {
      i += 1;
      if matches!(bytes.get(i), Some(b'+' | b'-')) {
         i += 1;
      }
      if !bytes.get(i).is_some_and(u8::is_ascii_digit) {
         return None;
      }
      while bytes.get(i).is_some_and(u8::is_ascii_digit) {
         i += 1;
      }
   }
   Some(i)
}

fn skip_composite(bytes: &[u8], start: usize) -> Option<usize> {
   let mut stack = Vec::new();
   stack.push(bytes.get(start).copied()?);
   let mut i = start + 1;
   while let Some(&top) = stack.last() {
      i = skip_ws(bytes, i);
      let &ch = bytes.get(i)?;
      if top == b'{' {
         if ch == b'}' {
            stack.pop();
            i += 1;
            continue;
         }
         // Expect a string key followed by ':' and a value.
         i = scan_json_string(bytes, i)?;
         i = skip_ws(bytes, i);
         if bytes.get(i) != Some(&b':') {
            return None;
         }
         i = skip_ws(bytes, i + 1);
         let &val = bytes.get(i)?;
         match val {
            b'{' | b'[' => {
               if stack.len() >= MAX_JSON_DEPTH {
                  return None;
               }
               stack.push(val);
               i += 1;
               continue;
            },
            _ => i = skip_scalar(bytes, i)?,
         }
         i = skip_ws(bytes, i);
         match bytes.get(i)? {
            b',' => {
               i = skip_ws(bytes, i + 1);
               if bytes.get(i) == Some(&b'}') {
                  return None;
               }
            },
            b'}' => {
               stack.pop();
               i += 1;
            },
            _ => return None,
         }
      } else {
         if ch == b']' {
            stack.pop();
            i += 1;
            continue;
         }
         match ch {
            b'{' | b'[' => {
               if stack.len() >= MAX_JSON_DEPTH {
                  return None;
               }
               stack.push(ch);
               i += 1;
               continue;
            },
            _ => i = skip_scalar(bytes, i)?,
         }
         i = skip_ws(bytes, i);
         match bytes.get(i)? {
            b',' => {
               i = skip_ws(bytes, i + 1);
               if bytes.get(i) == Some(&b']') {
                  return None;
               }
            },
            b']' => {
               stack.pop();
               i += 1;
            },
            _ => return None,
         }
      }
   }
   Some(i)
}

fn skip_scalar(bytes: &[u8], i: usize) -> Option<usize> {
   match bytes.get(i)? {
      b'"' => scan_json_string(bytes, i),
      b't' => bytes.get(i..i + 4).filter(|s| *s == b"true").map(|_| i + 4),
      b'f' => bytes
         .get(i..i + 5)
         .filter(|s| *s == b"false")
         .map(|_| i + 5),
      b'n' => bytes.get(i..i + 4).filter(|s| *s == b"null").map(|_| i + 4),
      b'-' | b'0'..=b'9' => scan_json_number(bytes, i),
      _ => None,
   }
}

fn skip_json_value(bytes: &[u8], start: usize) -> Option<usize> {
   let i = skip_ws(bytes, start);
   match bytes.get(i)? {
      b'{' | b'[' => skip_composite(bytes, i),
      _ => skip_scalar(bytes, i),
   }
}

enum KeptField {
   Raw(usize, usize),
   Rewritten(usize, usize, String),
}

/// Removes matching top-level keys and optionally rewrites top-level
/// `"content"` strings without constructing a `serde_json::Value` DOM.
/// Returns `None` when the payload is over `MAX_PAYLOAD_BYTES`, invalid JSON,
/// not a JSON object, or unchanged.
pub(crate) fn sanitize_outgoing_payload<D, R>(
   payload_json: &str,
   should_drop_key: D,
   mut rewrite_content: Option<R>,
) -> Option<String>
where
   D: Fn(&str) -> bool,
   R: FnMut(&str) -> Option<String>,
{
   if payload_json.len() > MAX_PAYLOAD_BYTES {
      return None;
   }
   let bytes = payload_json.as_bytes();
   let mut i = skip_ws(bytes, 0);
   if bytes.get(i) != Some(&b'{') {
      return None;
   }
   i = skip_ws(bytes, i + 1);
   if bytes.get(i) == Some(&b'}') {
      return None;
   }

   let mut kept = Vec::new();
   let mut modified = false;

   loop {
      let k_start = i;
      let k_end = scan_json_string(bytes, k_start)?;
      let raw_key = &payload_json[k_start..k_end];
      let decoded_key = if raw_key.contains('\\') {
         Some(serde_json::from_str::<String>(raw_key).ok()?)
      } else {
         None
      };
      let key = decoded_key
         .as_deref()
         .unwrap_or(&payload_json[k_start + 1..k_end - 1]);

      i = skip_ws(bytes, k_end);
      if bytes.get(i) != Some(&b':') {
         return None;
      }
      let v_start = skip_ws(bytes, i + 1);
      let v_end = skip_json_value(bytes, v_start)?;

      if should_drop_key(key) {
         modified = true;
      } else if key == "content" && bytes.get(v_start) == Some(&b'"') {
         let mut rewritten = None;
         if let Some(ref mut rewrite) = rewrite_content {
            let decoded: String = serde_json::from_str(&payload_json[v_start..v_end]).ok()?;
            if let Some(updated) = rewrite(&decoded) {
               let encoded = serde_json::to_string(&updated).ok()?;
               rewritten = Some(encoded);
               modified = true;
            }
         }
         match rewritten {
            Some(encoded) => kept.push(KeptField::Rewritten(k_start, v_start, encoded)),
            None => kept.push(KeptField::Raw(k_start, v_end)),
         }
      } else {
         kept.push(KeptField::Raw(k_start, v_end));
      }

      i = skip_ws(bytes, v_end);
      match bytes.get(i)? {
         b',' => {
            i = skip_ws(bytes, i + 1);
            if bytes.get(i) == Some(&b'}') {
               return None;
            }
         },
         b'}' => {
            i = skip_ws(bytes, i + 1);
            break;
         },
         _ => return None,
      }
   }

   if i != bytes.len() || !modified {
      return None;
   }

   let mut out = String::with_capacity(payload_json.len().min(MAX_PAYLOAD_BYTES));
   out.push('{');
   for (idx, field) in kept.iter().enumerate() {
      if idx > 0 {
         out.push(',');
      }
      match field {
         KeptField::Raw(s, e) => out.push_str(&payload_json[*s..*e]),
         KeptField::Rewritten(ks, vs, encoded) => {
            out.push_str(&payload_json[*ks..*vs]);
            out.push_str(encoded);
         },
      }
   }
   out.push('}');
   Some(out)
}
