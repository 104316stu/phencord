//! Pure data helpers shared across Phencord WASM plugins.

#![forbid(unsafe_code)]

use std::{
   collections::{
      HashMap,
      VecDeque,
   },
   fmt,
};

use serde::de::{
   Deserializer,
   Visitor,
};
use serde_json::Value;

/// How the JSON of a message begins that Discord read before the plugin was
/// switched on.
pub const READ_BEFORE: &str = r#"{"phencord_read_before":true,"#;

/// Whether Discord read the message that `on_incoming_message_v2` got before
/// the plugin was switched on. Then it may be on the screen already, and a
/// changed one comes too late.
pub fn was_read_before(message_json: &str) -> bool {
   message_json.starts_with(READ_BEFORE)
}

/// Adds `note` to the name in a tooltip. Discord cuts a tooltip off after two
/// short lines, so the note stands in front of a name that may fill the first
/// one. Bytes are counted because letters outside ASCII tend to be wider.
pub fn note_on_name(name: &str, note: &str) -> String {
   const ONE_LINE: usize = 20;
   if name.len() <= ONE_LINE {
      format!("{name} ({note})")
   } else {
      format!("({note}) {name}")
   }
}

/// Extracts a non-empty snowflake ID string from a JSON string or unsigned
/// integer field.
pub fn json_id_str(value: Option<&Value>) -> Option<String> {
   let value = value?;
   if let Some(s) = value.as_str() {
      let trimmed = s.trim();
      (!trimmed.is_empty()).then(|| trimmed.to_owned())
   } else {
      value.as_u64().map(|n| n.to_string())
   }
}

/// Serde field deserializer accepting a snowflake string, unsigned integer, or
/// `null` without allocating a `serde_json::Value` DOM.
pub fn deserialize_opt_id<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
   D: Deserializer<'de>,
{
   struct OptIdVisitor;

   impl<'de> Visitor<'de> for OptIdVisitor {
      type Value = Option<String>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a snowflake string, unsigned integer, or null")
      }

      fn visit_none<E>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_unit<E>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
         let trimmed = v.trim();
         Ok((!trimmed.is_empty()).then(|| trimmed.to_owned()))
      }

      fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
         let trimmed = v.trim();
         Ok((!trimmed.is_empty()).then(|| trimmed.to_owned()))
      }

      fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
         Ok(Some(v.to_string()))
      }

      fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
         Ok(u64::try_from(v).ok().map(|n| n.to_string()))
      }

      fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
         Ok(None)
      }
   }

   deserializer.deserialize_any(OptIdVisitor)
}

/// Strips matching query parameters from `url`, preserving path, remaining
/// params, and fragment. Returns `None` when no query parameter matched
/// `should_drop`.
pub fn filter_url_query_params<F>(url: &str, mut should_drop: F) -> Option<String>
where
   F: FnMut(&str) -> bool,
{
   let (before_frag, frag) = match url.find('#') {
      Some(idx) => (&url[..idx], &url[idx..]),
      None => (url, ""),
   };
   let q_pos = before_frag.find('?')?;
   let (base, after_q) = before_frag.split_at(q_pos);
   let query = &after_q[1..];
   let mut kept = Vec::new();
   let mut dropped = false;
   for pair in query.split('&') {
      if pair.is_empty() {
         continue;
      }
      let key = pair.split('=').next().unwrap_or("");
      if should_drop(key) {
         dropped = true;
      } else {
         kept.push(pair);
      }
   }
   if !dropped {
      return None;
   }
   let mut rebuilt = String::with_capacity(url.len());
   rebuilt.push_str(base);
   if !kept.is_empty() {
      rebuilt.push('?');
      rebuilt.push_str(&kept.join("&"));
   }
   rebuilt.push_str(frag);
   Some(rebuilt)
}

/// Collapses runs of Unicode whitespace into single ASCII spaces and trims
/// ends.
pub fn normalize_whitespace(input: &str) -> String {
   input.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Fixed-capacity FIFO map for bounding per-plugin in-memory caches.
#[derive(Clone, Debug)]
pub struct BoundedCache<V> {
   map:   HashMap<String, V>,
   order: VecDeque<String>,
   cap:   usize,
}

impl<V> BoundedCache<V> {
   /// Creates a bounded cache retaining at most `cap.max(1)` entries.
   pub fn new(cap: usize) -> Self {
      Self {
         map:   HashMap::new(),
         order: VecDeque::new(),
         cap:   cap.max(1),
      }
   }

   pub fn insert(&mut self, key: String, value: V) -> Option<V> {
      if !self.map.contains_key(&key) {
         while self.order.len() >= self.cap {
            if let Some(oldest) = self.order.pop_front() {
               self.map.remove(&oldest);
            }
         }
         self.order.push_back(key.clone());
      }
      self.map.insert(key, value)
   }

   pub fn get(&self, key: &str) -> Option<&V> {
      self.map.get(key)
   }

   pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
      self.map.get_mut(key)
   }

   pub fn contains_key(&self, key: &str) -> bool {
      self.map.contains_key(key)
   }

   pub fn remove(&mut self, key: &str) -> Option<V> {
      let removed = self.map.remove(key)?;
      if let Some(pos) = self.order.iter().position(|existing| existing == key) {
         self.order.remove(pos);
      }
      Some(removed)
   }

   pub fn len(&self) -> usize {
      self.map.len()
   }

   pub fn is_empty(&self) -> bool {
      self.map.is_empty()
   }

   pub fn capacity(&self) -> usize {
      self.cap
   }

   pub fn clear(&mut self) {
      self.map.clear();
      self.order.clear();
   }

   pub fn iter(&self) -> impl Iterator<Item = (&String, &V)> {
      self.map.iter()
   }
}
