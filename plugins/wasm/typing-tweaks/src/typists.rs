//! Who is typing where, for the line above the message box.

#![forbid(unsafe_code)]

use std::collections::{
   HashMap,
   HashSet,
};

/// Discord takes a person out of the line after this time.
const TYPING_MS: u64 = 10_000;
const MAX_CHANNELS: usize = 64;
const MAX_PER_CHANNEL: usize = 32;
const MAX_BLOCKED: usize = 4_096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Typist {
   pub(crate) user:   u64,
   pub(crate) name:   String,
   pub(crate) avatar: Option<String>,
   since_ms:          u64,
}

#[derive(Debug, Default)]
pub(crate) struct Typists {
   channels:      HashMap<u64, Vec<Typist>>,
   blocked:       HashSet<u64>,
   /// The person at this computer, who is never in the line.
   pub(crate) me: u64,
}

impl Typists {
   pub(crate) fn set_blocked(&mut self, user: u64, blocked: bool) {
      if !blocked {
         self.blocked.remove(&user);
      } else if self.blocked.len() < MAX_BLOCKED {
         self.blocked.insert(user);
      }
   }

   pub(crate) fn start(
      &mut self,
      channel: u64,
      user: u64,
      name: &str,
      avatar: Option<&str>,
      now_ms: u64,
   ) {
      self.channels.retain(|_, people| {
         people.retain(|p| now_ms.saturating_sub(p.since_ms) < TYPING_MS);
         !people.is_empty()
      });
      if user == self.me
         || (self.channels.len() >= MAX_CHANNELS && !self.channels.contains_key(&channel))
      {
         return;
      }
      let people = self.channels.entry(channel).or_default();
      let typist = Typist {
         user,
         name: name.to_owned(),
         avatar: avatar.map(str::to_owned),
         since_ms: now_ms,
      };
      if let Some(known) = people.iter_mut().find(|p| p.user == user) {
         *known = typist;
      } else if people.len() < MAX_PER_CHANNEL {
         people.push(typist);
      }
   }

   pub(crate) fn stop(&mut self, channel: u64, user: u64) {
      if let Some(people) = self.channels.get_mut(&channel) {
         people.retain(|p| p.user != user);
      }
   }

   /// Everybody who types in `channel`, in the order they began.
   pub(crate) fn in_channel(&self, channel: u64, now_ms: u64) -> Vec<&Typist> {
      self
         .channels
         .get(&channel)
         .into_iter()
         .flatten()
         .filter(|p| now_ms.saturating_sub(p.since_ms) < TYPING_MS)
         .filter(|p| !self.blocked.contains(&p.user))
         .collect()
   }

   /// The people `line` names, in its order.
   pub(crate) fn named_in(&self, line: &str, channel: u64, now_ms: u64) -> Vec<&Typist> {
      let all = self.in_channel(channel, now_ms);
      let mut found: Vec<(usize, &Typist)> = all
         .iter()
         .copied()
         .filter_map(|p| Some((find_word(line, &p.name)?, p)))
         .collect();
      if several(&all).is_some() && found.len() < 2 {
         return Vec::new();
      }
      found.sort_by_key(|&(at, _)| at);
      found.into_iter().map(|(_, p)| p).collect()
   }
}

fn is_word_char(ch: char) -> bool {
   ch.is_alphanumeric() || ch == '_'
}

/// Finds `name` in `line` on word boundaries so short nicknames do not match
/// inside unrelated words such as "Several" or "typing".
pub(crate) fn find_word(line: &str, name: &str) -> Option<usize> {
   if name.is_empty() {
      return None;
   }
   let starts_word = name.chars().next().is_some_and(is_word_char);
   let ends_word = name.chars().next_back().is_some_and(is_word_char);
   let mut offset = 0;
   while let Some(rel) = line[offset..].find(name) {
      let start = offset + rel;
      let end = start + name.len();
      let left_ok = !starts_word
         || line[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !is_word_char(c));
      let right_ok = !ends_word || line[end..].chars().next().is_none_or(|c| !is_word_char(c));
      if left_ok && right_ok {
         return Some(start);
      }
      let step = line[start..].chars().next().map_or(1, char::len_utf8);
      offset = start + step;
   }
   None
}

/// What the line says instead of "Several people are typing...".
pub(crate) fn several(people: &[&Typist]) -> Option<String> {
   let [first, second, rest @ ..] = people else {
      return None;
   };
   (rest.len() > 1).then(|| {
      format!(
         "{}, {}, and {} others are typing...",
         first.name,
         second.name,
         rest.len()
      )
   })
}
