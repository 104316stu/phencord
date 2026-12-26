//! Takes sign-in keys out of gateway events before a plugin can read them.
//!
//! `READY` may bring a new key for the account itself in `auth_token`, and the
//! keys of connected services in `access_token`.

#![forbid(unsafe_code)]

use std::borrow::Cow;

use memchr::{
   memchr2,
   memmem,
};

/// How the key of every such field ends, with its closing quote.
const KEY_END: &[u8] = b"token\"";

/// `event` with an empty text in every field that is called `token` or whose
/// name ends with `_token`, at any depth.
///
/// Discord's own thread waits for this, and `READY` can have many megabytes, so
/// the JSON is not parsed. A quote inside of a text always has a backslash
/// before it, and only a key has a colon behind its closing quote.
pub(crate) fn without_tokens(event: &str) -> Cow<'_, str> {
   let bytes = event.as_bytes();
   let mut clean = String::new();
   let mut copied = 0;
   for at in memmem::find_iter(bytes, KEY_END) {
      let is_key = match &bytes[..at] {
         [.., b'\\', b'"'] => false,
         [.., b'"' | b'_'] => true,
         _ => false,
      };
      if !is_key {
         continue;
      }
      if let Some((start, end)) = text_value(bytes, at + KEY_END.len()) {
         if start < end {
            clean.push_str(&event[copied..start]);
            copied = end;
         }
      }
   }
   if copied == 0 {
      return Cow::Borrowed(event);
   }
   clean.push_str(&event[copied..]);
   Cow::Owned(clean)
}

/// Where the text behind the colon at `from` starts and ends, without its
/// quotes. `None` when there is no colon or the value is no text.
fn text_value(bytes: &[u8], from: usize) -> Option<(usize, usize)> {
   let next = |from: usize| {
      let blanks = bytes.get(from..)?.iter();
      let blanks = blanks.take_while(|byte| byte.is_ascii_whitespace()).count();
      Some((from + blanks, *bytes.get(from + blanks)?))
   };
   let (colon, b':') = next(from)? else {
      return None;
   };
   let (quote, b'"') = next(colon + 1)? else {
      return None;
   };
   let mut end = quote + 1;
   loop {
      end += memchr2(b'"', b'\\', bytes.get(end..)?)?;
      if bytes[end] == b'"' {
         return Some((quote + 1, end));
      }
      end += 2;
   }
}

#[cfg(test)]
mod tests {
   use serde_json::{
      Map,
      Value,
   };

   use super::*;

   #[test]
   fn only_tokens_are_emptied() {
      for (event, clean) in [
         (
            r#"{"auth_token":"a.b.c","v":9}"#,
            r#"{"auth_token":"","v":9}"#,
         ),
         (
            r#"{"a":[{"access_token":"b"},{"refresh_token" : "c"}],"token":"d"}"#,
            r#"{"a":[{"access_token":""},{"refresh_token" : ""}],"token":""}"#,
         ),
         (
            r#"{"token":"a\"token\":\"b\\","c":"\"token\":\"d\""}"#,
            r#"{"token":"","c":"\"token\":\"d\""}"#,
         ),
      ] {
         assert_eq!(without_tokens(event), clean);
      }
   }

   #[test]
   fn other_events_are_not_even_copied() {
      for event in [
         r#"{"content":"my \"token\":\"a\" and \"auth_token\": \"b\""}"#,
         r#"{"content":"auth_token","name":"token"}"#,
         r#"{"token":"","auth_token":null,"access_token":1,"a_token":["b"],"c_token":{"d":"e"}}"#,
         r#"{"tokens":"a","token_id":"b","mytoken":"c","a\"token":"d"}"#,
         r#"["token","auth_token"]"#,
         // Not whole, the end of the value is missing.
         r#"{"token":"a"#,
         r#"{"token":"a\"#,
         r#"{"token":"#,
         r#"{"token""#,
         r#"token":"a""#,
      ] {
         let clean = without_tokens(event);
         assert!(
            matches!(clean, Cow::Borrowed(same) if same == event),
            "{event}"
         );
      }
   }

   /// The same worked out from the parsed event.
   fn emptied(value: Value) -> Value {
      match value {
         Value::Object(fields) => {
            let fields = fields.into_iter().map(|(key, value)| {
               let is_token = key == "token" || key.ends_with("_token");
               let value = if is_token && value.is_string() {
                  "".into()
               } else {
                  emptied(value)
               };
               (key, value)
            });
            fields.collect::<Map<_, _>>().into()
         },
         Value::Array(items) => items.into_iter().map(emptied).collect(),
         other => other,
      }
   }

   /// A tree of keys and texts that look like tokens and the JSON around them.
   fn tree(random: &mut impl FnMut(usize) -> usize, depth: usize) -> Value {
      const TEXTS: [&str; 12] = [
         "token",
         "auth_token",
         "_token",
         "mytoken",
         "token_id",
         "a\"_token",
         "a\\\"token",
         "\\token",
         "\"token\":\"a\"",
         "\\",
         "",
         "id",
      ];
      let text = |n: usize| TEXTS[n].to_owned();
      match random(if depth == 0 { 3 } else { 6 }) {
         0 => Value::Null,
         1 => random(1000).into(),
         2 => text(random(TEXTS.len())).into(),
         3 => (0..random(4)).map(|_| tree(random, depth - 1)).collect(),
         _ => {
            let fields = (0..random(5)).map(|_| {
               let key = text(random(TEXTS.len()));
               (key, tree(random, depth - 1))
            });
            fields.collect::<Map<_, _>>().into()
         },
      }
   }

   #[test]
   fn any_event_says_the_same_as_after_parsing_it() {
      let mut state = 0x5EED_u64;
      let mut random = |below: usize| {
         state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
         (state >> 33) as usize % below
      };
      let mut changed = 0;
      for _ in 0..2000 {
         let event = tree(&mut random, 4);
         for text in [event.to_string(), format!("{event:#}")] {
            let clean: Value = serde_json::from_str(&without_tokens(&text)).expect(&text);
            assert_eq!(clean, emptied(event.clone()), "{text}");
            changed += usize::from(clean != event);
         }
      }
      assert!(changed > 200, "{changed}");
   }
}
