//! Snow that lies on the panels of Discord while a theme lets it snow.
#![forbid(unsafe_code)]

mod geom;
pub(crate) mod pictures;
mod pile;
pub(crate) mod snowman;
mod state;
#[cfg(test)] mod state_tests;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   sync::atomic::{
      AtomicBool,
      AtomicU64,
      Ordering,
   },
   time::Instant,
};

use phencord_themes::{
   ElementStyle,
   LengthVal,
};
pub(crate) use pile::Grain;
pub(crate) use state::{
   FOOT,
   ManInput,
   ManPlan,
   MouseMoveInput,
   PAINTED,
   SnowRenderPlan,
   SnowSettings,
   SnowStore,
   SnowStretches,
   TickOutcome,
   TimerAction,
};

use crate::theme_paint::Screen;

/// Whether lying snow is enabled for the active theme / config (default true).
static LYING_ENABLED: AtomicBool = AtomicBool::new(true);
/// Whether falling snow is currently enabled (brand-new piles grow with it, or
/// start full without it).
static FALLING_ENABLED: AtomicBool = AtomicBool::new(false);
/// Whether the active theme's element rules currently contain any
/// `-phencord-effect: snow` rule.
static THEME_HAS_SNOW: AtomicBool = AtomicBool::new(false);
/// The rules of a theme with lying snow have arrived, but not yet the settings
/// that say whether snow falls as well. Discord may draw a frame in between,
/// and a pile made there would start at its full height.
static SETTINGS_AWAITED: AtomicBool = AtomicBool::new(false);
/// Incremented whenever lying snow or snow rules are turned off from any
/// thread so the UI thread clears `STORE` and cancels its timer even across a
/// fast off-and-back-on switch.
static CLEAR_GEN: AtomicU64 = AtomicU64::new(0);

thread_local! {
   static STORE: RefCell<SnowStore> = RefCell::new(SnowStore::new());
   static SEEN_CLEAR_GEN: Cell<u64> = const { Cell::new(0) };
}

/// Geometry extracted from a `-phencord-effect: snow` CSS rule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SnowStyleGeometry {
   pub(crate) css_width_hint: Option<f32>,
   pub(crate) edge_pts:       f32,
   pub(crate) height_pts:     f32,
   pub(crate) edge_ratio:     f32,
}

/// Converts a CSS length to logical points at the standard 16 pt/rem scale.
fn length_to_pts(len: LengthVal) -> Option<f32> {
   let v = match len {
      LengthVal::DevicePx(p) => p,
      LengthVal::Rem(r) => r * 16.0,
      LengthVal::Fraction(_) => return None,
   };
   v.is_finite().then_some(v)
}

/// Extracts edge height (`-top`), box height, ratio (`edge / height`), and
/// optional fixed width hint from `style`.
pub(crate) fn style_geometry(style: &ElementStyle) -> SnowStyleGeometry {
   let edge_pts = style
      .inset
      .top
      .and_then(length_to_pts)
      .map_or(0.0, |v| (-v).max(0.0));
   let height_pts = style
      .height
      .and_then(length_to_pts)
      .map_or(0.0, |v| v.max(0.0));
   let edge_ratio = if height_pts > 0.0 && edge_pts > 0.0 {
      (edge_pts / height_pts).clamp(0.0, 1.0)
   } else {
      0.0
   };
   let css_width_hint = style.width.and_then(length_to_pts).filter(|&w| w > 0.0);
   SnowStyleGeometry {
      css_width_hint,
      edge_pts,
      height_pts,
      edge_ratio,
   }
}

/// Computes the vertical `top` offset and `height` of the snow image inside
/// its outer pseudo-element box for `depth` (`0.0..=1.0`), preserving the CSS
/// length unit (`Rem` or `DevicePx`) so Discord zoom scales edge and height
/// identically: `height = h * depth`, `top = edge * (1 - depth)`.
pub(crate) fn scale_vertical(style: &ElementStyle, depth: f32) -> (LengthVal, LengthVal) {
   let d = if depth.is_finite() {
      depth.clamp(0.0, 1.0)
   } else {
      0.0
   };
   let top = match style.inset.top {
      Some(LengthVal::Rem(r)) => LengthVal::Rem((-r).max(0.0) * (1.0 - d)),
      Some(LengthVal::DevicePx(p)) => LengthVal::DevicePx((-p).max(0.0) * (1.0 - d)),
      _ => LengthVal::DevicePx(0.0),
   };
   let height = match style.height {
      Some(LengthVal::Rem(r)) => LengthVal::Rem(r.max(0.0) * d),
      Some(LengthVal::DevicePx(p)) => LengthVal::DevicePx(p.max(0.0) * d),
      Some(LengthVal::Fraction(f)) => LengthVal::Fraction(f.max(0.0) * d),
      None => LengthVal::Fraction(d),
   };
   (top, height)
}

/// Syncs independent `lying` and `falling` snow toggles (called from
/// `wallpaper.rs` on any thread).
pub(crate) fn sync_settings(lying: bool, falling: bool) {
   FALLING_ENABLED.store(falling, Ordering::Release);
   let prev_lying = LYING_ENABLED.swap(lying, Ordering::AcqRel);
   let was_awaited = SETTINGS_AWAITED.swap(false, Ordering::AcqRel);
   if !lying {
      CLEAR_GEN.fetch_add(1, Ordering::AcqRel);
   }
   if prev_lying != lying || was_awaited {
      crate::ui_tap::request_theme_repaint();
   }
}

/// Syncs whether active theme element rules have any `-phencord-effect: snow`
/// rule (called from `ui_tap::sync_theme`).
pub(crate) fn on_theme_rules_changed(has_snow_rules: bool) {
   let prev = THEME_HAS_SNOW.swap(has_snow_rules, Ordering::AcqRel);
   if has_snow_rules && !prev {
      SETTINGS_AWAITED.store(true, Ordering::Release);
   }
   if !has_snow_rules && prev {
      CLEAR_GEN.fetch_add(1, Ordering::AcqRel);
   }
}

fn current_settings() -> SnowSettings {
   if SETTINGS_AWAITED.load(Ordering::Acquire) {
      return SnowSettings::OFF;
   }
   SnowSettings {
      lying:       LYING_ENABLED.load(Ordering::Acquire),
      falling:     FALLING_ENABLED.load(Ordering::Acquire),
      less_motion: phencord_backdrop::prefers_less_motion(),
   }
}

fn apply_timer(action: TimerAction) {
   match action {
      TimerAction::Keep => {},
      TimerAction::Cancel => crate::ui_tap::cancel_snow_timer(),
      TimerAction::Schedule(delay) => crate::ui_tap::schedule_snow_after(delay),
   }
}

fn flush_pending_clear(store: &mut SnowStore) {
   let gen = CLEAR_GEN.load(Ordering::Acquire);
   if SEEN_CLEAR_GEN.replace(gen) != gen {
      apply_timer(store.clear());
   }
}

/// Called on Discord's UI thread when building a `-phencord-effect: snow`
/// pseudo-element. Returns `None` when lying snow is disabled.
pub(crate) fn prepare_frame(
   key: u64,
   css_width_hint: Option<f32>,
   css_edge_px: f32,
) -> Option<SnowRenderPlan> {
   let settings = current_settings();
   let in_front = is_in_front(settings);
   let (plan, timer) = STORE.with_borrow_mut(|store| {
      flush_pending_clear(store);
      let prepared = store.prepare_frame(
         key,
         css_width_hint,
         css_edge_px,
         Instant::now(),
         settings,
         in_front,
      );
      let pixels = css_edge_px * Screen::now().map_or(2.0, Screen::pixels);
      store.pile_is_in(key, crate::ui_tap::current_view(), pixels);
      prepared
   });
   apply_timer(timer);
   plan
}

/// Called on Discord's UI thread from the `mouse_move_listeners` trampoline.
pub(crate) fn on_mouse_move(input: MouseMoveInput) {
   let settings = current_settings();
   follow(STORE.with_borrow_mut(|store| {
      flush_pending_clear(store);
      store.on_mouse_move(input, Instant::now(), settings, is_in_front(settings))
   }));
}

/// Called on Discord's UI thread from the `mouse_exit_listeners` trampoline.
pub(crate) fn on_mouse_exit(window: usize) {
   let settings = current_settings();
   follow(STORE.with_borrow_mut(|store| {
      flush_pending_clear(store);
      store.on_mouse_exit(window, Instant::now(), settings, is_in_front(settings))
   }));
}

/// Whether snowmen move, `None` while nobody knows the settings yet.
pub(crate) fn men_move() -> Option<bool> {
   let is_known = !SETTINGS_AWAITED.load(Ordering::Acquire);
   is_known.then(|| current_settings().is_live())
}

/// Called on Discord's UI thread when building a `-phencord-effect: snowman`
/// pseudo-element. `pile` is the snow on the same panel. `None` when he does
/// not move, then he is the picture of the theme.
pub(crate) fn prepare_man(key: u64, pile: Option<u64>) -> Option<ManPlan> {
   let settings = current_settings();
   let (plan, timer) = STORE.with_borrow_mut(|store| {
      flush_pending_clear(store);
      let prepared = store.prepare_man(key, pile, Instant::now(), settings, is_in_front(settings));
      store.man_is_in(key, crate::ui_tap::current_view());
      prepared
   });
   apply_timer(timer);
   plan
}

/// The mouse moved in the window of a snowman.
pub(crate) fn on_mouse_near_man(input: ManInput) {
   let settings = current_settings();
   follow(STORE.with_borrow_mut(|store| {
      flush_pending_clear(store);
      store.on_mouse_near_man(input, Instant::now(), settings, is_in_front(settings))
   }));
}

/// Somebody clicked on the picture of a snowman. Whether it was on him.
pub(crate) fn on_man_clicked(input: ManInput) -> bool {
   let settings = current_settings();
   let (is_his, outcome) = STORE.with_borrow_mut(|store| {
      flush_pending_clear(store);
      store.on_man_clicked(input, Instant::now(), settings, is_in_front(settings))
   });
   follow(outcome);
   is_his
}

fn is_in_front(settings: SnowSettings) -> bool {
   settings.lying && !settings.less_motion && phencord_backdrop::is_discord_in_front()
}

fn follow(outcome: TickOutcome) {
   apply_timer(outcome.timer);
   if !outcome.repaint {
      return;
   }
   // The whole window costs Discord several times as much as the one view that
   // somebody sweeps snow in.
   let views = STORE.with_borrow(SnowStore::stale_views);
   let are_told = views.is_some_and(|views| views.into_iter().all(crate::actions::notify_view));
   if !are_told {
      crate::ui_tap::request_refresh();
   }
}

/// Called on Discord's UI thread when the unified `ui_tap::refresh` snow timer
/// fires.
pub(crate) fn on_timer(now: Instant) {
   let settings = if THEME_HAS_SNOW.load(Ordering::Acquire) {
      current_settings()
   } else {
      SnowSettings::OFF
   };
   follow(STORE.with_borrow_mut(|store| {
      flush_pending_clear(store);
      store.on_timer(now, settings, is_in_front(settings))
   }));
}

/// Called on Discord's UI thread when macOS reports app activation changes so
/// background time never accrues and background timers stop immediately.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn on_foreground_changed(in_front: bool) {
   let settings = if THEME_HAS_SNOW.load(Ordering::Acquire) {
      current_settings()
   } else {
      SnowSettings::OFF
   };
   let timer = STORE.with_borrow_mut(|store| {
      flush_pending_clear(store);
      store.on_foreground_changed(Instant::now(), settings, in_front)
   });
   apply_timer(timer);
}

#[cfg(test)]
pub(crate) fn is_falling() -> bool {
   FALLING_ENABLED.load(Ordering::Acquire)
}

#[cfg(test)]
pub(crate) mod test_helpers {
   use super::pile::{
      Grain,
      Pile,
      Stretch,
   };

   pub(crate) fn make_stretch(from: f32, to: f32, depth: f32) -> Stretch {
      Stretch { from, to, depth }
   }

   pub(crate) fn sample_grains() -> Vec<Grain> {
      let mut p = Pile::full(7);
      let _ = p.drop_all(12.0, [46.0, 10.0]);
      p.grains().to_vec()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn no_pile_is_made_before_it_is_known_whether_snow_falls() {
      const KEY: u64 = 0x5E77_1ED0;
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      let depth_with = |falling: bool| {
         on_theme_rules_changed(false);
         sync_settings(true, !falling);
         on_theme_rules_changed(true);
         assert_eq!(
            prepare_frame(KEY, Some(200.0), 10.0),
            None,
            "a frame between the rules and the settings"
         );
         sync_settings(true, falling);
         let plan = prepare_frame(KEY, Some(200.0), 10.0).expect("snow lies now");
         on_theme_rules_changed(false);
         match plan.stretches {
            SnowStretches::FullWidth { depth } => depth,
            SnowStretches::Empty => 0.0,
            other => panic!("nobody has swept it: {other:?}"),
         }
      };
      assert_eq!(depth_with(false), 1.0);
      if !phencord_backdrop::prefers_less_motion() {
         assert!(depth_with(true) < 0.1, "it begins with nothing");
      }
   }

   #[test]
   fn nobody_moves_before_the_settings_are_known_or_without_snow() {
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      on_theme_rules_changed(false);
      on_theme_rules_changed(true);
      assert_eq!(men_move(), None);
      sync_settings(false, true);
      assert_eq!(men_move(), Some(false));
      sync_settings(true, true);
      assert_eq!(men_move(), Some(!phencord_backdrop::prefers_less_motion()));
      on_theme_rules_changed(false);
   }
}
