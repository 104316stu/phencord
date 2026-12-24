//! Which deleted messages Discord shows, and what is drawn of the others.

use phencord_sdk::UiOp;

use crate::{
   Ctx,
   KeepDeleted,
   entry::{
      Look,
      can_come_back,
      has_text,
      text_of,
   },
   kept::{
      self,
      Place,
   },
   missing::{
      self,
      Missing,
      Sent,
   },
};

/// So often the messages around a deleted one have to be drawn without it
/// until it counts as gone, and so often if it was the last one.
const DRAWN_WITHOUT: u8 = 2;
const DRAWN_WITHOUT_LAST: u8 = 8;
/// Limits for what one call does.
const MAX_RUN: usize = 64;
const MAX_LOOKED_AT: usize = 500;

impl KeepDeleted {
   /// Whether Discord shows the message, as far as is known.
   fn is_there(&self, id: u64) -> bool {
      self
         .deleted
         .get(&id)
         .is_none_or(|m| !m.missing && m.look != Look::Gone)
   }

   /// The next message after `place` that is on screen, or would be.
   fn next_there(&self, (channel, id): Place) -> u64 {
      self
         .known
         .messages
         .range((channel, id.saturating_add(1))..=(channel, u64::MAX))
         .map(|(&(_, next), _)| next)
         .find(|&next| self.is_there(next))
         .unwrap_or(u64::MAX)
   }

   /// Deleted messages between `place` and the next one, that Discord does not
   /// have and will not get back from the host; the newest first.
   pub fn missing_after(&self, place: Place) -> impl Iterator<Item = u64> + '_ {
      let start = (place.0, place.1.saturating_add(1));
      let end = (place.0, self.next_there(place).max(start.1));
      let is_restored = self.restored.contains(&place.0);
      self
         .places
         .range(start..end)
         .rev()
         .take(MAX_LOOKED_AT)
         .map(|&(_, id)| id)
         .filter(|id| {
            self
               .deleted
               .get(id)
               .is_some_and(|m| m.missing && m.look != Look::Gone)
         })
         .filter(move |&id| {
            let line = self.log.get(id).filter(|line| has_text(line));
            line.is_some_and(|line| !is_restored || !can_come_back(line))
         })
   }

   /// Discord drew `place`. A deleted message it should have drawn next to it,
   /// but did not a few times, is gone: a new list from the server came without
   /// it.
   pub fn note_drawn(&mut self, place: Place) {
      if !self.known.messages.contains_key(&place) {
         self.known.add(place, None);
      }
      if let Some(message) = self.deleted.get_mut(&place.1) {
         message.missing = false;
         message.before = 0;
         message.after = 0;
         return;
      }
      let (channel, id) = place;
      let mut last = true;
      let mut next = Vec::new();
      let after = (channel, id.saturating_add(1))..=(channel, u64::MAX);
      for (&(_, other), _) in self.known.messages.range(after).take(MAX_RUN) {
         if !self.deleted.contains_key(&other) {
            last = false;
            break;
         }
         next.push(other);
      }
      for other in next {
         if let Some(message) = self.deleted.get_mut(&other) {
            message.before = message.before.saturating_add(1);
            message.missing |= if last {
               message.before >= DRAWN_WITHOUT_LAST
            } else {
               message.before >= DRAWN_WITHOUT && message.after >= DRAWN_WITHOUT
            };
         }
      }
      let before = self.known.messages.range((channel, 0)..place).rev();
      for (&(_, other), _) in before.take(MAX_RUN) {
         let Some(message) = self.deleted.get_mut(&other) else {
            break;
         };
         message.after = message.after.saturating_add(1);
      }
   }

   /// Draws the deleted messages after `place` that Discord does not have.
   pub fn draw_missing(&self, cx: &mut Ctx<'_>, place: Place) -> Vec<UiOp> {
      let mut ids: Vec<u64> = self.missing_after(place).take(100).collect();
      let more = ids.len().saturating_sub(missing::MAX_SHOWN);
      ids.truncate(missing::MAX_SHOWN);
      if ids.is_empty() {
         return Vec::new();
      }
      // One byte more than is drawn shows that there is more.
      let bytes = missing::MAX_BYTES / ids.len() + 1;
      // The whole row is red already if the message before them is.
      let on_red = self
         .deleted
         .get(&place.1)
         .is_some_and(|m| m.look == Look::Red);
      let now = i64::try_from(cx.time().unix_ms().unwrap_or(0) / 1_000).unwrap_or(0);
      let shown: Vec<Missing> = ids
         .into_iter()
         .rev()
         .filter_map(|id| {
            let sent = missing::sent_at(id);
            let mut local = |at: i64| {
               let offset = cx.system().local_utc_offset_at(at).ok().flatten();
               at + i64::from(offset.unwrap_or(0))
            };
            Some(Missing {
               text: text_of(self.log.get(id)?, bytes)?,
               time: missing::when(local(sent), local(now)),
               red: !on_red && self.deleted.get(&id)?.look == Look::Red,
               sent,
            })
         })
         .collect();
      let known = self.known.messages.get(&place);
      let known = known.and_then(|json| kept::text(json, 0));
      let before = known.as_ref().map(|text| {
         Sent {
            user: text.user,
            name: &text.name,
            at:   missing::sent_at(place.1),
         }
      });
      missing::draw(before, &shown, more)
   }
}
