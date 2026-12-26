//! The snowmen of [`SnowStore`]: what the mouse does to them, and when they
//! have to be drawn again. Each stands on the pile of the same panel.
#![forbid(unsafe_code)]

use std::time::{
   Duration,
   Instant,
};

use super::{
   super::{
      geom::{
         point_in_rect,
         seed_from_key,
      },
      pile::{
         Grain,
         Loose,
      },
      snowman::{
         EDGE,
         Shape,
         Snowman,
      },
   },
   SnowSettings,
   SnowStore,
   TickOutcome,
   TimerAction,
   memory::{
      Drawn,
      PileEntry,
   },
};

/// There is one for every message box on the screen.
const MOST_MEN: usize = 16;
/// The picture he was painted on is so many points high, and where he stands on
/// it.
pub(crate) const PAINTED: f32 = 63.0;
pub(crate) const FOOT: f32 = 61.5;
/// Full snow is about so high.
const SNOW: f32 = 9.5;
/// He comes out of the snow when it is deep enough for him.
const COMES_AFTER: f32 = 5.0;

pub(super) struct ManEntry {
   man:       Snowman,
   /// The snow that flies off him.
   loose:     Loose,
   last_seen: Instant,
   /// The pile he stands on, and the place in the window, once the mouse has
   /// moved.
   pile:      Option<u64>,
   place:     Option<f32>,
   is_under:  bool,
   drawn:     Drawn,
}

impl ManEntry {
   /// Whether he looks different a moment later.
   fn is_changing(&self) -> bool {
      self.man.is_moving() || self.man.is_looking_around() || !self.loose.grains().is_empty()
   }
}

/// How a snowman looks right now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ManPlan {
   pub(crate) shapes:         Vec<Shape>,
   pub(crate) grains:         Vec<Grain>,
   pub(crate) is_under_mouse: bool,
}

/// The mouse moves or clicks in the window of a snowman. His `bounds` are those
/// of the picture in the theme.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ManInput {
   pub(crate) key:           u64,
   pub(crate) window:        usize,
   pub(crate) phase:         u8,
   pub(crate) pos:           [f32; 2],
   pub(crate) bounds:        [f32; 4],
   pub(crate) is_hovered:    bool,
   pub(crate) settings_open: bool,
}

impl ManInput {
   /// A point of the window as he sees it.
   fn local(&self, at: [f32; 2]) -> [f32; 2] {
      let [x, y, width, height] = self.bounds;
      let scale = height / PAINTED;
      [
         (at[0] - x - width / 2.0) / scale,
         (at[1] - y) / scale - FOOT,
      ]
   }

   fn is_usable(&self) -> bool {
      let [_, _, width, height] = self.bounds;
      self.pos.iter().chain(&self.bounds).all(|v| v.is_finite()) && width >= 1.0 && height >= 1.0
   }
}

const NOTHING: TickOutcome = TickOutcome {
   repaint: false,
   timer:   TimerAction::Keep,
};

impl SnowStore {
   /// `None` when nothing may move, then there is only the picture of the
   /// theme.
   pub(crate) fn prepare_man(
      &mut self,
      key: u64,
      pile: Option<u64>,
      now: Instant,
      settings: SnowSettings,
      in_front: bool,
   ) -> (Option<ManPlan>, TimerAction) {
      let mode_timer = self.sync_settings(settings);
      if !settings.is_live() {
         return (None, mode_timer);
      }
      self.advance(now, in_front);
      if !self.men.contains_key(&key) {
         while self.men.len() >= MOST_MEN {
            let oldest = self.men.iter().min_by_key(|(_, entry)| entry.last_seen);
            let Some((&oldest, _)) = oldest else { break };
            self.men.remove(&oldest);
         }
         let snowed_for = self
            .snowed_for()
            .map_or(f32::MAX, |time| time.as_secs_f32());
         let man = if snowed_for < COMES_AFTER {
            Snowman::coming(COMES_AFTER - snowed_for)
         } else {
            Snowman::new()
         };
         self.men.insert(key, ManEntry {
            man,
            loose: Loose::new(seed_from_key(key)),
            last_seen: now,
            pile,
            place: None,
            is_under: false,
            drawn: Drawn::default(),
         });
      }
      let entry = self.men.get_mut(&key).expect("just inserted");
      entry.last_seen = now;
      entry.pile = pile;
      entry.drawn.now();
      let plan = ManPlan {
         shapes:         entry.man.shapes(),
         grains:         entry.loose.grains().to_vec(),
         is_under_mouse: entry.is_under,
      };
      (Some(plan), self.plan_timer(now, in_front))
   }

   pub(crate) fn on_mouse_near_man(
      &mut self,
      input: ManInput,
      now: Instant,
      settings: SnowSettings,
      in_front: bool,
   ) -> TickOutcome {
      let mode_timer = self.sync_settings(settings);
      if !settings.is_live() || !input.is_usable() {
         return TickOutcome {
            timer: mode_timer,
            ..NOTHING
         };
      }
      if input.phase == 0 {
         self.mouse.record_capture(input.window, input.pos, now);
         return NOTHING;
      }
      if input.phase != 1 {
         return NOTHING;
      }
      let (from, time) = self.mouse.read_bubble(input.window, input.pos, now);
      let to = input.local(input.pos);
      let way = [from.map_or(to, |from| input.local(from)), to];
      let place = input.bounds[0] + input.bounds[2] / 2.0;
      let Some(entry) = self.men.get_mut(&input.key) else {
         return NOTHING;
      };
      entry.last_seen = now;
      entry.place = Some(place);
      // He hears every move of the mouse in the window, and nearly all of them
      // are somewhere else.
      if !entry.man.minds(way) {
         return NOTHING;
      }
      self.advance(now, in_front);
      let Some(entry) = self.men.get_mut(&input.key) else {
         return NOTHING;
      };
      let is_covered = point_in_rect(input.pos, input.bounds) && !input.is_hovered;
      let (was_under, stood) = (entry.is_under, entry.man.stands());
      let is_new = if input.settings_open || is_covered {
         entry.man.mouse_left();
         entry.is_under = false;
         entry.man.is_looking_around()
      } else {
         let is_new = entry.man.mouse_went(way, time, &mut entry.loose);
         entry.is_under = entry.man.is_at(to);
         is_new
      };
      let has_fallen = stood && !entry.man.stands();
      let is_other_cursor = was_under != entry.is_under;
      entry.drawn.has_changed(is_new || is_other_cursor);
      if let Some(pile) = entry.pile.filter(|_| has_fallen) {
         if let Some((pile, left)) = self.piles.get_mut(&pile).and_then(PileEntry::placed) {
            pile.pile.catch(place - left, pile.width);
            pile.drawn.has_changed(true);
         }
      }
      if is_other_cursor || is_new && self.is_lively() {
         return self.on_visual_change(now, in_front);
      }
      if !is_new {
         return NOTHING;
      }
      // Turning the head can wait a moment.
      TickOutcome {
         repaint: false,
         timer:   self.plan_timer(now, in_front),
      }
   }

   /// Somebody clicked. Whether it was on him, then nobody else gets the click.
   pub(crate) fn on_man_clicked(
      &mut self,
      input: ManInput,
      now: Instant,
      settings: SnowSettings,
      in_front: bool,
   ) -> (bool, TickOutcome) {
      let mode_timer = self.sync_settings(settings);
      let nothing = TickOutcome {
         timer: mode_timer,
         ..NOTHING
      };
      if !settings.is_live() || !input.is_usable() || !input.is_hovered || input.settings_open {
         return (false, nothing);
      }
      self.advance(now, in_front);
      let at = input.local(input.pos);
      let Some(entry) = self.men.get_mut(&input.key) else {
         return (false, nothing);
      };
      if !entry.man.click(at, &mut entry.loose) {
         return (false, nothing);
      }
      entry.drawn.has_changed(true);
      (true, self.on_visual_change(now, in_front))
   }

   /// Whether it was over one of them.
   pub(super) fn men_lose_the_mouse(&mut self) -> bool {
      let mut was_under = false;
      for entry in self.men.values_mut() {
         entry.man.mouse_left();
         let is_left = std::mem::take(&mut entry.is_under);
         entry.drawn.has_changed(is_left);
         was_under |= is_left;
      }
      was_under
   }

   /// Where in the window somebody stands on this pile.
   pub(super) fn man_on(&self, pile: u64) -> Option<f32> {
      let mut men = self.men.values();
      let man = men.find(|entry| entry.pile == Some(pile) && entry.man.stands())?;
      man.place
   }

   pub(super) fn men_pass(&mut self, time: f32) {
      for entry in self.men.values_mut() {
         let pile = entry.pile.and_then(|key| self.piles.get_mut(&key));
         let pile = pile.and_then(PileEntry::placed).zip(entry.place);
         let top = |x: f32| {
            let depth = pile.as_ref().map_or(1.0, |((pile, left), man)| {
               pile.pile.depth_at(man - left + x, pile.width)
            });
            EDGE - SNOW * depth
         };
         entry.drawn.has_changed(entry.is_changing());
         entry.loose.fall(time);
         entry.man.pass(time, &mut entry.loose, top);
         entry.drawn.has_changed(entry.is_changing());
      }
   }

   /// Discord draws him now, as a part of that view.
   pub(crate) fn man_is_in(&mut self, key: u64, view: Option<u64>) {
      if let Some(entry) = self.men.get_mut(&key) {
         entry.drawn.is_in(view);
      }
   }

   pub(super) fn drawn_men(&self) -> impl Iterator<Item = &Drawn> {
      self.men.values().map(|entry| &entry.drawn)
   }

   pub(super) fn any_man_moves(&self) -> bool {
      self
         .men
         .values()
         .any(|entry| entry.man.is_moving() || !entry.loose.grains().is_empty())
   }

   pub(super) fn any_man_looks_around(&self) -> bool {
      self.men.values().any(|entry| entry.man.is_looking_around())
   }

   pub(super) fn next_man_wakes_in(&self) -> Option<Duration> {
      let wakes = self.men.values().filter_map(|entry| entry.man.wakes_in());
      wakes.min_by(f32::total_cmp).map(Duration::from_secs_f32)
   }
}

#[cfg(test)]
#[path = "men_tests.rs"]
mod tests;
