//! Which direct messages are pinned, and in which category.
use serde::{
   Deserialize,
   Deserializer,
   Serialize,
   Serializer,
};

/// As many as Phencord shows of one plugin in a menu.
pub const MAX_CATEGORIES: usize = 16;
pub const MAX_PINS: usize = 500;
const MAX_NAME: usize = 32;
const DEFAULT_NAME: &str = "Pinned";

/// Ids do not survive as numbers in JSON.
fn ids_out<S: Serializer>(ids: &[u64], s: S) -> Result<S::Ok, S::Error> {
   s.collect_seq(ids.iter().map(u64::to_string))
}
fn ids_in<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u64>, D::Error> {
   let ids = Vec::<String>::deserialize(d)?;
   Ok(ids.iter().filter_map(|id| id.parse().ok()).collect())
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
   pub name:     String,
   /// `0xRRGGBB`
   #[serde(default)]
   pub color:    Option<u32>,
   #[serde(serialize_with = "ids_out", deserialize_with = "ids_in")]
   pub channels: Vec<u64>,
}

/// The categories a setting like `Friends #5865f2, Work` names.
pub fn parse_names(setting: &str) -> Vec<(String, Option<u32>)> {
   let mut names: Vec<(String, Option<u32>)> = Vec::new();
   for part in setting.split(',') {
      let part = part.trim();
      let color = part
         .rsplit_once('#')
         .filter(|(_, hex)| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
         .and_then(|(name, hex)| Some((name, u32::from_str_radix(hex, 16).ok()?)));
      let (name, color) = color.map_or((part, None), |(name, color)| (name, Some(color)));
      let name: String = name.trim().chars().take(MAX_NAME).collect();
      let known = names.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name));
      if !name.is_empty() && !known && names.len() < MAX_CATEGORIES {
         names.push((name, color));
      }
   }
   if names.is_empty() {
      names.push((DEFAULT_NAME.to_owned(), None));
   }
   names
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
   Up,
   Down,
}

#[derive(Debug, Default)]
pub struct Pins {
   pub categories: Vec<Category>,
   /// No longer in the setting. Kept while it is being typed in, so that a
   /// category with half a name does not lose its pins.
   gone:           Vec<Category>,
}

impl Pins {
   pub fn new(saved: Vec<Category>) -> Self {
      Self {
         categories: saved,
         gone:       Vec::new(),
      }
   }

   /// Follows the setting. A new name in place of an old one is a new name for
   /// the same category.
   pub fn set_names(&mut self, names: Vec<(String, Option<u32>)>) {
      let mut old = std::mem::take(&mut self.categories);
      old.append(&mut self.gone);
      let kept: Vec<Option<Category>> = names
         .iter()
         .map(|(name, _)| {
            let at = old.iter().position(|c| c.name == *name)?;
            Some(old.remove(at))
         })
         .collect();
      for ((name, color), kept) in names.into_iter().zip(kept) {
         let channels = match kept {
            Some(category) => category.channels,
            None if old.is_empty() => Vec::new(),
            None => old.remove(0).channels,
         };
         self.categories.push(Category {
            name,
            color,
            channels,
         });
      }
      self.gone = old;
   }

   /// Unpins what was in categories that were taken out of the setting.
   pub fn forget_gone(&mut self) {
      self.gone.clear();
   }

   fn find(&self, channel: u64) -> Option<(usize, usize)> {
      self.categories.iter().enumerate().find_map(|(at, c)| {
         let row = c.channels.iter().position(|&id| id == channel)?;
         Some((at, row))
      })
   }

   pub fn is_pinned(&self, channel: u64) -> bool {
      self.find(channel).is_some()
   }

   pub fn pin(&mut self, channel: u64, category: usize) -> bool {
      let pins: usize = self.categories.iter().map(|c| c.channels.len()).sum();
      if pins >= MAX_PINS || self.is_pinned(channel) {
         return false;
      }
      let Some(category) = self.categories.get_mut(category) else {
         return false;
      };
      category.channels.push(channel);
      true
   }

   pub fn unpin(&mut self, channel: u64) -> bool {
      let Some((category, row)) = self.find(channel) else {
         return false;
      };
      self.categories[category].channels.remove(row);
      true
   }

   fn target(&self, channel: u64, direction: Direction) -> Option<(usize, usize, usize)> {
      let (category, row) = self.find(channel)?;
      let to = match direction {
         Direction::Up => row.checked_sub(1)?,
         Direction::Down => row + 1,
      };
      (to < self.categories[category].channels.len()).then_some((category, row, to))
   }

   pub fn can_move(&self, channel: u64, direction: Direction) -> bool {
      self.target(channel, direction).is_some()
   }

   pub fn shift(&mut self, channel: u64, direction: Direction) -> bool {
      let Some((category, row, to)) = self.target(channel, direction) else {
         return false;
      };
      self.categories[category].channels.swap(row, to);
      true
   }
}
