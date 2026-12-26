use std::sync::PoisonError;

use phencord_themes::BACKDROP_MARKS;

use super::{
   backdrop::{
      Panel,
      Place,
      WINDOW_TEST_LOCK,
      let_through,
      list_ends_above_panel,
      panel,
      rail_ends_above_panel,
      show_in,
   },
   quad::{
      Fill,
      PAINT_QUAD_SIZE,
      fill,
      set_gradient_alphas,
      set_solid_alpha,
      size,
   },
};

const WINDOW: f32 = BACKDROP_MARKS[0].1 as f32 / 255.0;
const PANE: f32 = BACKDROP_MARKS[1].1 as f32 / 255.0;
const COMPOSER: f32 = BACKDROP_MARKS[2].1 as f32 / 255.0;
const CARD: f32 = BACKDROP_MARKS[3].1 as f32 / 255.0;

// Where client 2.0.102043 paints, `?` for an element without a name.
const ROOT: &str = "?/page-language/root/?/?";
const SCREEN: &str = "?/page-language/root/?/?/?/workspace";
const BODY: &str = "?/page-language/root/?/?/?/workspace/app-body";
const SETTINGS: &str =
   "?/page-language/root/?/?/?/workspace/?/?/layer/layer-trap-user-settings/?/{}-scrim/{}";

fn body(rest: &str) -> String {
   format!("{BODY}/{rest}")
}

fn place(path: &str) -> Place {
   Place::from_ids(path.split('/').map(|id| (id != "?").then_some(id)))
}

fn solid(alpha: f32, width: f32, height: f32) -> [u8; PAINT_QUAD_SIZE] {
   let mut quad = [0u8; PAINT_QUAD_SIZE];
   for (off, val) in [
      (0x0C, 0.6f32),
      (0x10, 0.1),
      (0x14, 0.2),
      (0x54, width),
      (0x58, height),
   ] {
      quad[off..off + 4].copy_from_slice(&val.to_ne_bytes());
   }
   set_solid_alpha(&mut quad, alpha);
   quad
}

fn border_quad(
   origin_x: f32,
   width: f32,
   height: f32,
   radii: [f32; 4],
   borders: [f32; 4],
) -> [u8; PAINT_QUAD_SIZE] {
   let mut quad = solid(0.0, width, height);
   quad[0x4C..0x50].copy_from_slice(&origin_x.to_ne_bytes());
   for (i, val) in radii.into_iter().enumerate() {
      let off = 0x5C + i * 4;
      quad[off..off + 4].copy_from_slice(&val.to_ne_bytes());
   }
   for (i, val) in borders.into_iter().enumerate() {
      let off = 0x6C + i * 4;
      quad[off..off + 4].copy_from_slice(&val.to_ne_bytes());
   }
   quad
}

fn fade(stops: [f32; 2]) -> [u8; PAINT_QUAD_SIZE] {
   let mut quad = solid(0.0, 889.0, 16.0);
   quad[4..8].copy_from_slice(&1u32.to_ne_bytes());
   set_gradient_alphas(&mut quad, stops);
   quad
}

/// The fill a rectangle of the main screen or of something above it ends with.
fn painted(quad: &[u8; PAINT_QUAD_SIZE], opacity: f32, path: &str) -> Fill {
   painted_with_panel(quad, opacity, None, path)
}

fn painted_with_panel(
   quad: &[u8; PAINT_QUAD_SIZE],
   opacity: f32,
   panel: Option<Panel>,
   path: &str,
) -> Fill {
   fill(&let_through(quad, opacity, panel, || place(path)).expect("a marked background"))
}

fn alpha_at_with_panel(mark: f32, opacity: f32, panel: Option<Panel>, path: &str) -> f32 {
   match painted_with_panel(&solid(mark, 905.0, 766.0), opacity, panel, path) {
      Fill::Solid(alpha) => alpha,
      other => panic!("{other:?}"),
   }
}

fn alpha_at(mark: f32, opacity: f32, path: &str) -> f32 {
   alpha_at_with_panel(mark, opacity, None, path)
}

/// How much of the wallpaper is covered where `pane` is painted on top of the
/// three backgrounds of the window.
fn covered(opacity: f32, pane: &[(f32, &str)]) -> f32 {
   let window = [(WINDOW, ROOT), (WINDOW, ROOT), (WINDOW, SCREEN)];
   let clear = window
      .iter()
      .chain(pane)
      .map(|&(mark, path)| 1.0 - alpha_at(mark, opacity, path));
   1.0 - clear.product::<f32>()
}

#[test]
fn the_chat_comes_out_at_the_chosen_opacity_whatever_lies_under_it() {
   let (list, frame) = (body("?/sidebar-nav"), body("?"));
   let (friends, header) = (body("?/?/?/friends-main"), body("?/?/?/friends-main/?/el"));
   let composer = body("?/?/?/chat-pane/?/composer-area");
   let chat = [(WINDOW, frame.as_str()), (PANE, &frame)];
   for opacity in [0.1, 0.4, 0.72, 0.95] {
      let near = |got: f32, want: f32, what: &str| {
         assert!(
            (got - want).abs() < 1.0e-3,
            "{what} at {opacity}: {got} instead of {want}"
         );
      };
      let clear: f32 = 1.0 - opacity;
      let sides = 1.0 - clear.powf(0.75);
      near(covered(opacity, &[]), sides, "server rail");
      near(covered(opacity, &[(WINDOW, &list)]), sides, "channel list");
      near(covered(opacity, &chat), opacity, "chat");
      let deeper = [chat[0], chat[1], (PANE, &friends), (PANE, &header)];
      near(covered(opacity, &deeper), opacity, "friends");
      let message = [
         chat[0],
         chat[1],
         (COMPOSER, &composer),
         (COMPOSER, &composer),
      ];
      near(
         covered(opacity, &message),
         1.0 - clear.powf(1.3),
         "message box",
      );
   }
   assert_eq!(covered(1.0, &chat), 1.0);
}

#[test]
fn settings_menus_and_cards_stay_solid() {
   let menu = format!("{SCREEN}/?/mana_gpui::components::floating::Floating/{{}}");
   let profile = format!("{SCREEN}/?/?/overlay-dialog/overlay-trap-0/popup-root");
   let tooltip = "?/page-language/root/?/mana_foundation::leaf::Leaf/layers-tips/?";
   let tip = body("?/user-panels-host/leyline::hosted::popover::PopoverLayer/el");
   let known = Some(Panel {
      top:  64.0,
      rail: 72.0,
   });
   for path in [SETTINGS, &menu, &profile, tooltip, &tip] {
      for mark in [WINDOW, PANE, COMPOSER, CARD] {
         assert_eq!(alpha_at_with_panel(mark, 0.3, known, path), 1.0, "{path}");
      }
   }
   // A page without the main screen, the login for one, keeps its cards.
   assert_eq!(alpha_at(PANE, 0.3, ROOT), 1.0);
   assert_eq!(alpha_at_with_panel(CARD, 0.3, known, ROOT), 1.0);
}

#[test]
fn account_panel_stays_solid_until_bounds_known_then_uses_card_layer() {
   let panel_path = body("?/user-panels-host/?");
   let nested_panel = body("?/user-panels-host/account-card/inner");
   let known = Panel {
      top:  64.0,
      rail: 72.0,
   };
   assert_eq!(place(&panel_path), Place::Panel);
   assert_eq!(place(&nested_panel), Place::Panel);

   for opacity in [0.1f32, 0.4, 0.72, 0.95] {
      let want = 1.0 - (1.0 - opacity).powf(0.3);
      for path in [&panel_path, &nested_panel] {
         assert_eq!(
            alpha_at_with_panel(CARD, opacity, None, path),
            1.0,
            "panel must stay solid before bounds are known ({path})"
         );
         let got = alpha_at_with_panel(CARD, opacity, Some(known), path);
         assert!(
            (got - want).abs() < 1.0e-5,
            "panel alpha at {opacity}: {got} instead of {want}"
         );
      }
   }
   assert_eq!(
      alpha_at_with_panel(CARD, 1.0, Some(known), &panel_path),
      1.0
   );
}

#[test]
fn cards_in_main_screen_draw_with_card_layer_0_3() {
   let body_card = BODY;
   let pane_card = body("?");
   let inside_card = body("?/?/?/chat-pane/?/embed-card");
   for opacity in [0.1f32, 0.4, 0.72, 0.95] {
      let want = 1.0 - (1.0 - opacity).powf(0.3);
      for path in [body_card, pane_card.as_str(), inside_card.as_str()] {
         let got = alpha_at(CARD, opacity, path);
         assert!(
            (got - want).abs() < 1.0e-5,
            "card alpha at {opacity} in {path}: {got} instead of {want}"
         );
      }
   }
   // Small card-marked rings stay solid.
   assert_eq!(
      painted(&solid(CARD, 16.0, 16.0), 0.5, &inside_card),
      Fill::Solid(1.0)
   );
}

#[test]
fn rail_divider_cuts_at_panel_top_only_in_body_and_pane_at_rail_x() {
   let known = Panel {
      top:  64.0,
      rail: 72.0,
   };
   let pane = body("?");
   let inside = body("?/?/?/chat-pane/?/reply-line");
   let panel_path = body("?/user-panels-host/?");

   // 1. Standard channel-list border (top + left border, rounded top-left
   //    corner) is cut in Body and Pane at x == rail (and within 0.5px).
   for (path, x) in [(BODY, 72.0), (pane.as_str(), 72.0), (BODY, 72.25)] {
      let line = border_quad(x, 240.0, 800.0, [12.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 1.0]);
      let out = let_through(&line, 0.72, Some(known), || place(path)).expect("divider cut");
      assert_eq!(size(&out), [240.0, 736.0], "path={path} x={x}");
      // Only height changes.
      let mut restored = out;
      restored[0x58..0x5C].copy_from_slice(&800.0f32.to_ne_bytes());
      assert_eq!(restored, line);
   }

   // 2. Green "Reconnect" banner case: no rounded top-left corner (both with
   //    and without a top border) is still cut at panel.top.
   for borders in [[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0]] {
      let reconnect = border_quad(72.0, 240.0, 760.0, [0.0; 4], borders);
      let out = let_through(&reconnect, 0.72, Some(known), || place(&pane))
         .expect("reconnect divider cut");
      assert_eq!(size(&out), [240.0, 696.0], "borders={borders:?}");
   }

   // Height shorter than panel.top clamps to 0.0 rather than going negative.
   let short = border_quad(72.0, 240.0, 40.0, [0.0; 4], [0.0, 0.0, 0.0, 1.0]);
   let out = let_through(&short, 0.72, Some(known), || place(BODY)).expect("short divider");
   assert_eq!(size(&out), [240.0, 0.0]);

   // 3. Reply lines (Inside) and other places are never cut, even at x == rail.
   let reply_at_rail = border_quad(72.0, 240.0, 200.0, [0.0; 4], [0.0, 0.0, 0.0, 2.0]);
   for path in [inside.as_str(), panel_path.as_str(), SETTINGS, ROOT, SCREEN] {
      assert!(
         let_through(&reply_at_rail, 0.72, Some(known), || place(path)).is_none(),
         "must not cut line in {path}"
      );
   }

   // 4. Lines at any other x, right/bottom borders, solid fills, or when panel
   //    is unknown are ignored without even asking for the place.
   let ask = || -> Place { panic!("asked for the place") };
   assert!(let_through(&reply_at_rail, 0.72, None, ask).is_none());
   for x in [0.0, 71.0, 73.0, 312.0] {
      let off_x = border_quad(x, 240.0, 800.0, [0.0; 4], [0.0, 0.0, 0.0, 1.0]);
      assert!(
         let_through(&off_x, 0.72, Some(known), ask).is_none(),
         "x={x}"
      );
   }
   for borders in [
      [0.0, 1.0, 0.0, 0.0],
      [1.0, 1.0, 0.0, 1.0],
      [0.0, 0.0, 1.0, 1.0],
      [1.0, 0.0, 0.0, 0.0],
   ] {
      let other_side = border_quad(72.0, 240.0, 800.0, [0.0; 4], borders);
      assert!(
         let_through(&other_side, 0.72, Some(known), ask).is_none(),
         "borders={borders:?}"
      );
   }
   let mut filled = border_quad(72.0, 240.0, 800.0, [0.0; 4], [0.0, 0.0, 0.0, 1.0]);
   set_solid_alpha(&mut filled, 0.5);
   assert!(let_through(&filled, 0.72, Some(known), ask).is_none());
}

#[test]
fn panel_bounds_require_both_sides_and_reset_on_window_change() {
   let _guard = WINDOW_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);

   show_in(0x1001);
   assert!(panel().is_none());

   // Only top known -> still None.
   list_ends_above_panel(64.0);
   assert!(panel().is_none());

   // Non-positive rail -> still None.
   rail_ends_above_panel(0.0);
   assert!(panel().is_none());

   // Both known -> Some.
   rail_ends_above_panel(72.0);
   let p = panel().expect("both bounds known");
   assert_eq!((p.top, p.rail), (64.0, 72.0));

   // Re-asserting the same window preserves panel bounds.
   show_in(0x1001);
   let p_same = panel().expect("same window preserves bounds");
   assert_eq!((p_same.top, p_same.rail), (64.0, 72.0));

   // Switching to a different window resets BOTH top and rail.
   show_in(0x2002);
   assert!(panel().is_none());
   rail_ends_above_panel(72.0);
   assert!(panel().is_none(), "top must have been reset on window swap");

   show_in(0x3003);
   list_ends_above_panel(64.0);
   assert!(
      panel().is_none(),
      "rail must have been reset on window swap"
   );

   rail_ends_above_panel(72.0);
   assert!(panel().is_some());

   // Clearing window resets bounds.
   show_in(0);
   assert!(panel().is_none());
}

#[test]
fn rings_around_status_dots_stay() {
   let path = body("?/?/?/friends-main/friends-active-now/el/el");
   for (width, height) in [(16.0, 16.0), (16.0, 200.0), (200.0, 16.0)] {
      let ring = solid(WINDOW, width, height);
      assert_eq!(
         painted(&ring, 0.5, &path),
         Fill::Solid(1.0),
         "{width}x{height}"
      );
   }
   let button = solid(PANE, 36.0, 36.0);
   assert_eq!(painted(&button, 0.5, &path), Fill::Solid(0.0));
}

#[test]
fn strips_that_fade_into_the_background_go() {
   let chat = body("?/?/?/chat-pane/?");
   for stops in [[0.0, PANE], [WINDOW, 0.0], [PANE, PANE]] {
      assert_eq!(
         painted(&fade(stops), 0.72, &chat),
         Fill::Gradient([0.0, 0.0]),
         "{stops:?}"
      );
      // In the settings there is a color to fade into.
      let solid = stops.map(|stop| if stop == 0.0 { 0.0 } else { 1.0 });
      assert_eq!(
         painted(&fade(stops), 0.72, SETTINGS),
         Fill::Gradient(solid),
         "{stops:?}"
      );
   }
   // A gradient between two colors is a picture, not a fade.
   assert!(let_through(&fade([0.451, PANE]), 0.72, None, || place(&chat)).is_none());
}

#[test]
fn everything_unmarked_is_left_alone_without_asking_for_the_place() {
   let ask = || -> Place { panic!("asked for the place") };
   for alpha in [0.0, 0.08, 0.5, 0.95, 0.975, 254.0 / 255.0, 1.0, f32::NAN] {
      let quad = solid(alpha, 905.0, 766.0);
      assert!(let_through(&quad, 0.72, None, ask).is_none(), "{alpha}");
   }
   assert!(let_through(&fade([0.45, 0.45]), 0.72, None, ask).is_none());
   let mut pattern = solid(PANE, 905.0, 766.0);
   pattern[4..8].copy_from_slice(&2u32.to_ne_bytes());
   assert!(let_through(&pattern, 0.72, None, ask).is_none());
}

#[test]
fn only_the_alpha_changes() {
   let quad = solid(PANE, 905.0, 766.0);
   let mut out = let_through(&quad, 0.72, None, || place(&body("?"))).unwrap();
   assert_ne!(out, quad);
   set_solid_alpha(&mut out, PANE);
   assert_eq!(out, quad);
}
