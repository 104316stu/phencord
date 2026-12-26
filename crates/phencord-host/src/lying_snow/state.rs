//! State machine, clocks, mouse-sweep dispatch, and frame pacing for lying snow
//! (`Pile` physics stays untouched in `pile.rs`, `memory.rs` decides which
//! snow is kept, `men.rs` has the snowmen).
#![forbid(unsafe_code)]

mod memory;
mod men;

use std::{
   collections::HashMap,
   time::{
      Duration,
      Instant,
   },
};

#[cfg(test)] pub(crate) use memory::MAX_PILES;
use memory::{
   Drawn,
   PileEntry,
};
use men::ManEntry;
pub(crate) use men::{
   FOOT,
   ManInput,
   ManPlan,
   PAINTED,
};

pub(crate) use super::geom::SnowStretches;
use super::{
   geom::{
      MouseTracker,
      classify_stretches,
      clip_segment_to_rect,
      in_host_square,
      point_in_rect,
      segment_enters_host_square,
      segment_overlaps_rect,
   },
   pile::Grain,
};

/// Growing snow is drawn again when it has won or lost so many pixels
/// somewhere. Nobody sees less.
const UNSEEN: f32 = 0.225;
/// It waits no shorter and no longer than this for it, in seconds.
pub(crate) const GROW_PAUSE: [f32; 2] = [1.0 / 20.0, 4.0];
/// A snowman who only turns his head is drawn so often.
pub(crate) const LOOK_PAUSE: Duration = Duration::from_millis(33);
/// Minimum interval between grain-animation frames (60 Hz cap).
pub(crate) const GRAIN_FRAME_INTERVAL: Duration = Duration::from_nanos(16_666_667);
/// Edges narrower than this (server/folder/DM icons) drop all snow at once when
/// the cursor enters the host square below the edge.
pub(crate) const SMALL_ICON_MAX_WIDTH: f32 = 64.0;
/// Same horizontal push scaling as `pile.rs` (`PUSH = 0.16`).
const MOUSE_PUSH_SCALE: f32 = 0.16;
/// Margin matching `pile.rs` `BRUSH` + `REACH` for fast mouse-move precheck.
const SWEEP_X_PAD: f32 = 16.0;
const SWEEP_Y_PAD: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SnowSettings {
   pub(crate) lying:       bool,
   pub(crate) falling:     bool,
   pub(crate) less_motion: bool,
}

impl SnowSettings {
   pub(crate) const OFF: Self = Self {
      lying:       false,
      falling:     false,
      less_motion: false,
   };

   pub(super) fn is_live(self) -> bool {
      self.lying && !self.less_motion
   }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SnowRenderPlan {
   pub(crate) stretches: SnowStretches,
   pub(crate) grains:    Vec<Grain>,
   pub(crate) edge_px:   f32,
}

/// Timer instruction returned by [`SnowStore`] to its caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimerAction {
   Keep,
   Cancel,
   Schedule(Duration),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TickOutcome {
   pub(crate) repaint: bool,
   pub(crate) timer:   TimerAction,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct MouseMoveInput {
   pub(crate) key:           u64,
   pub(crate) window:        usize,
   pub(crate) phase:         u8,
   pub(crate) pos:           [f32; 2],
   pub(crate) bounds:        [f32; 4],
   pub(crate) content_mask:  [f32; 4],
   pub(crate) edge_pts:      f32,
   pub(crate) edge_ratio:    f32,
   pub(crate) is_hovered:    bool,
   pub(crate) settings_open: bool,
}

pub(crate) struct SnowStore {
   piles:          HashMap<u64, PileEntry>,
   men:            HashMap<u64, ManEntry>,
   mouse:          MouseTracker,
   settings:       SnowSettings,
   access_seq:     u64,
   /// For how long it has snowed.
   snowed:         Duration,
   /// Everything is as it was at this moment. `None` while time stands still,
   /// that is when Discord is in the background and nothing flies.
   clock:          Option<Instant>,
   /// Something looks different from the last frame that was asked for.
   is_stale:       bool,
   last_repaint:   Option<Instant>,
   scheduled_wake: Option<Instant>,
}

impl Default for SnowStore {
   fn default() -> Self {
      Self::new()
   }
}

impl SnowStore {
   pub(crate) fn new() -> Self {
      Self {
         piles:          HashMap::new(),
         men:            HashMap::new(),
         mouse:          MouseTracker::default(),
         settings:       SnowSettings::OFF,
         access_seq:     0,
         snowed:         Duration::ZERO,
         clock:          None,
         is_stale:       false,
         last_repaint:   None,
         scheduled_wake: None,
      }
   }

   #[cfg(test)]
   pub(crate) fn pile_count(&self) -> usize {
      self.piles.len()
   }

   #[cfg(test)]
   pub(crate) fn contains_pile(&self, key: u64) -> bool {
      self.piles.contains_key(&key)
   }

   /// Updates active snow settings. Switching `falling` on/off while lying snow
   /// stays live keeps existing piles in place so grown or swept drifts never
   /// jump; only newly created piles use the new `falling` initial depth.
   fn sync_settings(&mut self, settings: SnowSettings) -> TimerAction {
      let same_regime =
         self.settings.lying == settings.lying && self.settings.less_motion == settings.less_motion;
      self.settings = settings;
      if same_regime {
         return TimerAction::Keep;
      }
      self.piles.clear();
      self.men.clear();
      self.snowed = Duration::ZERO;
      self.clock = None;
      self.is_stale = false;
      self.last_repaint = None;
      self.scheduled_wake = None;
      if !settings.is_live() {
         self.mouse.clear();
      }
      TimerAction::Cancel
   }

   pub(crate) fn clear(&mut self) -> TimerAction {
      self.sync_settings(SnowSettings::OFF)
   }

   pub(crate) fn on_foreground_changed(
      &mut self,
      now: Instant,
      settings: SnowSettings,
      in_front: bool,
   ) -> TimerAction {
      let mode_timer = self.sync_settings(settings);
      if !settings.is_live() {
         return mode_timer;
      }
      // Until now it was the other way round.
      self.advance(now, !in_front);
      if !in_front {
         self.mouse.clear();
         self.men_lose_the_mouse();
         if !self.is_lively() {
            self.clock = None;
         }
         return self.plan_timer(now, false);
      }
      self.clock = Some(now);
      self.plan_timer(now, true)
   }

   pub(crate) fn prepare_frame(
      &mut self,
      key: u64,
      css_width_hint: Option<f32>,
      css_edge_px: f32,
      now: Instant,
      settings: SnowSettings,
      in_front: bool,
   ) -> (Option<SnowRenderPlan>, TimerAction) {
      let mode_timer = self.sync_settings(settings);
      if !settings.lying {
         return (None, mode_timer);
      }

      let edge_default = css_edge_px.max(0.0);
      if settings.less_motion {
         let entry = self.get_or_insert(key, css_width_hint, edge_default, now, None);
         let w = entry.width.max(1.0);
         let raw = entry.pile.stretches(w);
         let depth = raw.first().map_or(1.0, |s| s.depth);
         return (
            Some(SnowRenderPlan {
               stretches: SnowStretches::FullWidth { depth },
               grains:    Vec::new(),
               edge_px:   entry.edge,
            }),
            mode_timer,
         );
      }

      self.advance(now, in_front);

      // A new pile has all the snow that fell since there is any. When none
      // falls it is full. Existing piles keep their depth and their holes.
      let snowed_for = self.snowed_for();
      let entry = self.get_or_insert(key, css_width_hint, edge_default, now, snowed_for);
      entry.drawn.now();
      let query_w = if entry.width > 0.0 { entry.width } else { 1.0 };
      let raw = entry.pile.stretches(query_w);
      let stretches = classify_stretches(raw, entry.width, query_w);
      let grains = entry.pile.grains().to_vec();
      let edge_px = entry.edge;

      let timer = self.plan_timer(now, in_front);
      (
         Some(SnowRenderPlan {
            stretches,
            grains,
            edge_px,
         }),
         timer,
      )
   }

   /// For how long it has been snowing, `None` when it does not.
   fn snowed_for(&self) -> Option<Duration> {
      self.settings.falling.then_some(self.snowed)
   }

   pub(crate) fn on_mouse_move(
      &mut self,
      input: MouseMoveInput,
      now: Instant,
      settings: SnowSettings,
      in_front: bool,
   ) -> TickOutcome {
      let mode_timer = self.sync_settings(settings);
      if !settings.is_live() {
         return TickOutcome {
            repaint: false,
            timer:   mode_timer,
         };
      }
      if !input.pos.iter().all(|v| v.is_finite())
         || !input.bounds.iter().all(|v| v.is_finite())
         || !input.content_mask.iter().all(|v| v.is_finite())
      {
         return TickOutcome {
            repaint: false,
            timer:   TimerAction::Keep,
         };
      }

      if input.phase == 0 {
         self.mouse.record_capture(input.window, input.pos, now);
         return TickOutcome {
            repaint: false,
            timer:   TimerAction::Keep,
         };
      }
      if input.phase != 1 {
         return TickOutcome {
            repaint: false,
            timer:   TimerAction::Keep,
         };
      }

      let (prev_pos, dt) = self.mouse.read_bubble(input.window, input.pos, now);
      let [bx, by, bw, bh] = input.bounds;
      if bw < 1.0 || bh < 1.0 {
         return TickOutcome {
            repaint: false,
            timer:   TimerAction::Keep,
         };
      }
      let live_edge =
         if input.edge_ratio.is_finite() && input.edge_ratio > 0.0 && input.edge_ratio <= 1.0 {
            bh * input.edge_ratio
         } else {
            input.edge_pts.max(0.0)
         };

      let Some(entry) = self.piles.get_mut(&input.key) else {
         return TickOutcome {
            repaint: false,
            timer:   TimerAction::Keep,
         };
      };
      // Only what is on the screen hears the mouse, however long ago it was
      // drawn.
      entry.last_seen = now;
      entry.left = Some(bx);
      entry.width = bw;
      entry.edge = live_edge;

      let Some(from) = prev_pos else {
         return TickOutcome {
            repaint: false,
            timer:   TimerAction::Keep,
         };
      };
      if input.settings_open {
         return TickOutcome {
            repaint: false,
            timer:   TimerAction::Keep,
         };
      }
      let [mx, my, mw, mh] = input.content_mask;
      if mw <= 0.0 || mh <= 0.0 {
         return TickOutcome {
            repaint: false,
            timer:   TimerAction::Keep,
         };
      }
      if point_in_rect(input.pos, input.bounds) && !input.is_hovered {
         return TickOutcome {
            repaint: false,
            timer:   TimerAction::Keep,
         };
      }

      let edge_origin = [bx, by + live_edge];
      let local_from = [from[0] - edge_origin[0], from[1] - edge_origin[1]];
      let local_to = [input.pos[0] - edge_origin[0], input.pos[1] - edge_origin[1]];
      let local_mask = [mx - edge_origin[0], my - edge_origin[1], mw, mh];

      let is_dropped = bw < SMALL_ICON_MAX_WIDTH
         && !in_host_square(local_from, bw)
         && segment_enters_host_square(local_from, local_to, bw)
            .is_some_and(|hit| point_in_rect(hit, local_mask));
      let sweep_rect = [
         -SWEEP_X_PAD,
         -live_edge - SWEEP_Y_PAD,
         bw + 2.0 * SWEEP_X_PAD,
         live_edge + 2.0 * SWEEP_Y_PAD,
      ];
      let way = segment_overlaps_rect(local_from, local_to, sweep_rect)
         .then(|| clip_segment_to_rect(local_from, local_to, local_mask))
         .flatten();
      // Every element with snow hears every move of the mouse, and nearly all
      // of them are somewhere else.
      if !is_dropped && way.is_none() {
         return TickOutcome {
            repaint: false,
            timer:   TimerAction::Keep,
         };
      }

      self.advance(now, in_front);
      let man = self.man_on(input.key).map(|x| x - bx);
      let mut changed = false;
      if let Some(entry) = self.piles.get_mut(&input.key) {
         let size = [bw, live_edge];
         if is_dropped {
            let push = (local_to[0] - local_from[0]) / dt.max(1.0 / 240.0) * MOUSE_PUSH_SCALE;
            changed |= entry.pile.drop_all(push, size);
         }
         if let Some((from, to)) = way {
            changed |= entry.pile.sweep([from, to], dt, size, man);
         }
         entry.drawn.has_changed(changed);
      }
      if !changed {
         return TickOutcome {
            repaint: false,
            timer:   TimerAction::Keep,
         };
      }
      self.on_visual_change(now, in_front)
   }

   pub(crate) fn on_mouse_exit(
      &mut self,
      window: usize,
      now: Instant,
      settings: SnowSettings,
      in_front: bool,
   ) -> TickOutcome {
      let mode_timer = self.sync_settings(settings);
      self.mouse.on_exit(window);
      if !settings.is_live() {
         return TickOutcome {
            repaint: false,
            timer:   mode_timer,
         };
      }
      self.advance(now, in_front);
      if self.men_lose_the_mouse() {
         return self.on_visual_change(now, in_front);
      }
      TickOutcome {
         repaint: false,
         timer:   self.plan_timer(now, in_front),
      }
   }

   pub(crate) fn on_timer(
      &mut self,
      now: Instant,
      settings: SnowSettings,
      in_front: bool,
   ) -> TickOutcome {
      let mode_timer = self.sync_settings(settings);
      if !settings.is_live() {
         return TickOutcome {
            repaint: false,
            timer:   mode_timer,
         };
      }
      if self.scheduled_wake.is_some_and(|w| now >= w) {
         self.scheduled_wake = None;
      }
      self.advance(now, in_front);
      let repaint = std::mem::take(&mut self.is_stale);
      if repaint {
         self.last_repaint = Some(now);
      }
      let timer = self.plan_timer(now, in_front);
      TickOutcome { repaint, timer }
   }

   /// Somebody has changed how something looks.
   fn on_visual_change(&mut self, now: Instant, in_front: bool) -> TickOutcome {
      let last = self.last_repaint;
      let next = last.map_or(now, |last| last + GRAIN_FRAME_INTERVAL);
      self.is_stale = now < next;
      if self.is_stale {
         let timer = self.schedule_by(now, next);
         return TickOutcome {
            repaint: false,
            timer,
         };
      }
      self.last_repaint = Some(now);
      let timer = self.plan_timer(now, in_front);
      TickOutcome {
         repaint: true,
         timer,
      }
   }

   fn plan_timer(&mut self, now: Instant, in_front: bool) -> TimerAction {
      if self.is_lively() {
         return self.schedule_by(now, now + GRAIN_FRAME_INTERVAL);
      }
      // What has just come to an end is drawn once more, in the background too.
      let last = self.is_stale.then_some(GRAIN_FRAME_INTERVAL);
      let next = if in_front {
         let growth = self.any_can_grow().then(|| self.grow_pause());
         let looks = self.any_man_looks_around().then_some(LOOK_PAUSE);
         let changes = growth.into_iter().chain(looks).min();
         let pauses = [changes.or(last), self.next_man_wakes_in()];
         pauses.into_iter().flatten().min()
      } else {
         last
      };
      if let Some(pause) = next {
         return self.schedule_by(now, now + pause);
      }
      if self.scheduled_wake.take().is_some() {
         TimerAction::Cancel
      } else {
         TimerAction::Keep
      }
   }

   /// Keeps a wake that is planned already and comes early enough, or frames
   /// for other reasons would put it off again and again.
   fn schedule_by(&mut self, now: Instant, target: Instant) -> TimerAction {
      let is_planned = self
         .scheduled_wake
         .is_some_and(|wake| wake > now && wake <= target);
      if is_planned {
         return TimerAction::Keep;
      }
      self.scheduled_wake = Some(target);
      TimerAction::Schedule(target.saturating_duration_since(now))
   }

   /// Time goes on for everything. Snow piles up and snowmen wait only while
   /// Discord is in front, what flies comes down in any case.
   ///
   /// Whoever changes something calls this first. A window where nothing
   /// changes is not drawn for minutes, and they would count for his change
   /// too, a new hole would be full at once.
   fn advance(&mut self, now: Instant, in_front: bool) {
      let was_lively = self.is_lively();
      let goes_on = in_front || was_lively;
      let last = std::mem::replace(&mut self.clock, goes_on.then_some(now));
      let time = last.map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
      if !goes_on || time.is_zero() {
         return;
      }
      self.is_stale |= was_lively || self.any_man_looks_around();
      let seconds = time.as_secs_f32();
      if in_front {
         self.is_stale |= self.any_can_grow();
         self.snowed += time;
         for entry in self.piles.values_mut().filter(|e| !e.pile.is_full()) {
            let pixels = entry.pace() * seconds;
            entry.drawn.has_grown(pixels);
            entry.pile.grow(seconds);
            entry.drawn.has_changed(entry.pile.is_full());
         }
      }
      for entry in self.piles.values_mut() {
         entry.drawn.has_changed(!entry.pile.grains().is_empty());
         entry.pile.fall(seconds);
      }
      self.men_pass(seconds);
      let is_lively = self.is_lively();
      self.is_stale |= is_lively;
      if !in_front && !is_lively {
         // Nobody may ask again until Discord is in front, and nothing grows
         // until then.
         self.clock = None;
      }
   }

   /// Discord draws this pile now, as a part of that view. Full snow is so many
   /// `pixels` high there.
   pub(crate) fn pile_is_in(&mut self, key: u64, view: Option<u64>, pixels: f32) {
      if let Some(entry) = self.piles.get_mut(&key) {
         entry.drawn.is_in(view);
         entry.pixels = pixels;
      }
   }

   /// The views in which something looks different from what Discord has drawn.
   /// `None` when it is not known of one of them.
   pub(crate) fn stale_views(&self) -> Option<Vec<u64>> {
      let piles = self.piles.values().map(|entry| &entry.drawn);
      let stale = piles.chain(self.drawn_men()).filter_map(Drawn::stale_view);
      let mut views = stale.collect::<Option<Vec<_>>>()?;
      views.sort_unstable();
      views.dedup();
      Some(views)
   }

   /// Whether every frame is another picture.
   fn is_lively(&self) -> bool {
      self.piles.values().any(|e| !e.pile.grains().is_empty()) || self.any_man_moves()
   }

   fn any_can_grow(&self) -> bool {
      self.piles.values().any(|e| !e.pile.is_full())
   }

   /// Until the growing snow looks different.
   fn grow_pause(&self) -> Duration {
      let paces = self.piles.values().map(PileEntry::pace);
      let pause = UNSEEN / paces.fold(0.0, f32::max);
      Duration::from_secs_f32(pause.clamp(GROW_PAUSE[0], GROW_PAUSE[1]))
   }
}
