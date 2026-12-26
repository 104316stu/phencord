//! Tests for the New Year installer look: plain-day identity, holiday dates
//! across time zones, outfit attachment and framing, quiet rest, clean words,
//! snow sweeping and click-through, and reduced motion.

use std::{
   fmt::Write as _,
   time::{
      Duration,
      Instant,
   },
};

use gpui::{
   Modifiers,
   point,
   px,
   size,
};
use phencord_common::local_time::LocalZone;
use sha2::{
   Digest,
   Sha256,
};

use super::{
   GUARD,
   HERE,
   install,
   picture::{
      EMPTY,
      FLYING,
      FRAME,
      PLUGGED,
      settle,
   },
   window::{
      CARD,
      Stage,
      TAG,
      starts,
   },
};
use crate::{
   actions::InstalledBuild,
   holiday::{
      is_festive_today,
      is_holiday_at,
   },
   picture::{
      board,
      layers::Image,
      logo,
      motion::Motion,
      outfit::HAT_AT,
      paper::CARD as CARD_SPOT,
      scene::View,
   },
   view::quiet_places_for,
   winter::{
      CARD_SNOW,
      SHEET_SNOW,
      Winter,
      flake_alpha,
      papers,
      snow,
   },
};

fn image_digest(image: &Image) -> String {
   let mut hasher = Sha256::new();
   hasher.update(image.width.to_le_bytes());
   hasher.update(image.height.to_le_bytes());
   hasher.update(&image.pixels);
   let mut hex = String::with_capacity(64);
   for byte in hasher.finalize() {
      let _ = write!(&mut hex, "{byte:02x}");
   }
   format!("{}x{}:{hex}", image.width, image.height)
}

/// Test 1: on ordinary days (`is_festive = false`), the board, card, tag, and
/// sheet match the pre-change output byte-for-byte, zero festive PNGs are
/// decoded, and a settled window requests no extra frames.
#[test]
fn plain_days_match_baseline_and_decode_nothing() {
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   const EXPECTED: [[&str; 5]; 4] = [
      [
         "860x620:556da15243f2cae0dff82a2d3aca3e9d826a212fe3307958852bdd13203c2099",
         "314x90:6b38c747b6fe02329f5c7fe902eec92944e4a5bf5d096881c2ce15a6f19c5c44",
         "102x76:f5749ecc6ea6e7f8254d4facf30202664cbc877293dbfdff1079abbdda6dab3e",
         "326x133:416f56b427c7061cdb0ab43a9bec7de6873bf3670c4ed639ebd398a93b9ed679",
         "860x620:3d8bcd6c4ec8b62141a061969680dad3eaf0850d34b84035e6ef670b87d0c05b",
      ],
      [
         "1720x1240:b45899b8e5fb73be32bf434dd3f8a07fa8c35ce143e1e035191247b2b70ce5fb",
         "628x180:b5848e68707bbbebe7216710042cb5ed25bae78497268d106dddc952e675d5a2",
         "204x152:2cf5dc7f22ffdd80c39c64b11738d374a0feeb46576d668da9f8fac2ba517335",
         "652x266:74e4d7fe5196bc2d19765b6a623b403d72a61031848d16be50dc99ad1f6f1a12",
         "1720x1240:da844d87b6bd0a334cd1f9b0a33ca07c548784c23b5456e2df01d2ecd033c58d",
      ],
      [
         "1280x800:2c2561f12e8ac0cf72a4e1da545b7951d0876201cfd14fb1e4556163cc4b8b59",
         "405x116:75a09b5414de95dfc8509f4312792ae8639664c99539ca4a79a5a38d30b20bf7",
         "132x98:14c037f534ed7a2e6745ed3bb3978c3ebd2d1d27b74bf6680a84c918341fe817",
         "421x172:152d5ccf9aa0a0a1b65fc965a1bbb2ec2e994905723d914d70a706027fd0dfcc",
         "1280x800:6c5b2efad00b08729ba6f2e5763eb315804452e9c611a89c58df57b7d0bc4a49",
      ],
      [
         "2560x1600:36655628984d9d11ddd4cccd5eda911c1f3a1d12a9de68247791ecf74b11db83",
         "810x232:d502da045570a2f7038e8065ac1c4fc818de5c2acd91c9200e717d8c862a811c",
         "263x196:b6671c8bbb8e826ff794f980a2a707ecba6c96e96c40c6b114df99ab1c4a6168",
         "841x343:0a894ad323f7318ab6248997ae4b38e3a783bc7d91927b40942a0843521ff021",
         "2560x1600:6c67e4f96673ddfbb6d65ad1d1de34b66d517e992b5f45608fb8d3d508193ada",
      ],
   ];

   let views = [
      (860.0, 620.0, 1.0),
      (860.0, 620.0, 2.0),
      (1280.0, 800.0, 1.0),
      (1280.0, 800.0, 2.0),
   ];
   for (idx, (width, height, dpr)) in views.into_iter().enumerate() {
      let view = View { width, height, dpr };
      let mut plain = Motion::with_festive(true, false);
      plain.resize(view);
      plain.show_first(PLUGGED);
      while plain.advance(FRAME) {}
      let board_img = plain.scene.paint_board();
      let card_img = plain.scene.paint_card();
      let tag_img = plain.scene.paint_tag();
      let sheet_img = plain.scene.paint_sheet(316.0, 120.0);

      assert!(
         !plain.scene.has_festive_assets(),
         "no festive PNG may be decoded when is_festive=false"
      );
      assert!(plain.scene.paint_outfit().is_none());
      assert!(plain.scene.take_outfit().is_none());

      // Cross-platform byte-for-byte check: base board must contain only board
      // + logo, with zero garland or fir pixels.
      let cols = board_img.width as usize;
      let rows = board_img.height as usize;
      let mut reference = board::paint(cols, rows);
      logo::paint(&mut reference, cols, view.place());
      assert_eq!(
         plain.scene.painted_board_bytes(),
         reference.as_slice(),
         "{width}x{height}@{dpr}: plain base board diverged from board+logo"
      );

      let mut empty = Motion::with_festive(true, false);
      empty.resize(view);
      empty.show_first(EMPTY);
      while empty.advance(FRAME) {}
      let empty_board = empty.scene.paint_board();
      assert!(!empty.scene.has_festive_assets());

      #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
      {
         let expected = EXPECTED[idx];
         let actual = [
            image_digest(&board_img),
            image_digest(&card_img),
            image_digest(&tag_img),
            image_digest(&sheet_img),
            image_digest(&empty_board),
         ];
         for (kind, (got, want)) in ["board", "card", "tag", "sheet", "empty_board"]
            .into_iter()
            .zip(actual.iter().zip(expected))
         {
            assert_eq!(got, want, "{width}x{height}@{dpr} {kind}");
         }
      }
      #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
      {
         let _ = (idx, card_img, tag_img, sheet_img, empty_board, image_digest);
      }
   }

   // Confirm festive mode actually alters the board (test is not vacuous).
   let view = View {
      width:  860.0,
      height: 620.0,
      dpr:    1.0,
   };
   let mut plain = Motion::with_festive(true, false);
   plain.resize(view);
   plain.show_first(EMPTY);
   while plain.advance(FRAME) {}
   let mut festive = Motion::with_festive(true, true);
   festive.resize(view);
   festive.show_first(EMPTY);
   while festive.advance(FRAME) {}
   assert_ne!(
      plain.scene.paint_board().pixels,
      festive.scene.paint_board().pixels
   );

   // Plain window decodes no snow, keeps winter=None, and requests zero frames
   // once settled.
   let mut stage = Stage::with_mode(vec![install(HERE, InstalledBuild::Current)], false, true);
   stage.cx.update(|window, _| window.activate_window());
   stage.cx.run_until_parked();
   stage.cx.refresh().unwrap();
   stage.cx.run_until_parked();
   stage.read(|installer| {
      assert!(installer.winter.is_none());
      assert!(installer.pictures.outfit.is_none());
      assert!(!installer.motion.scene.has_festive_assets());
      assert!(!installer.requested_frame());
   });
}

/// Test 2: holiday dates follow the local calendar from Dec 15 00:00 through
/// Jan 25 23:59 in UTC, east of UTC, and west of UTC, plus test env override.
#[test]
fn holiday_dates_follow_local_calendar_across_timezones() {
   let utc = LocalZone::fixed(0);
   let riga = LocalZone::fixed(2 * 3600);
   let sydney = LocalZone::fixed(11 * 3600);
   let new_york = LocalZone::fixed(-5 * 3600);
   let los_angeles = LocalZone::fixed(-8 * 3600);

   // 2026-12-15 00:00:00 UTC (2026-12-14 23:59:59 is one second earlier).
   let dec15_utc = 1_797_292_800i64;
   assert_eq!(utc.date_at(dec15_utc - 1), (2026, 12, 14));
   assert_eq!(utc.date_at(dec15_utc), (2026, 12, 15));

   let dec31_end = dec15_utc + 17 * 86_400 - 1;
   let jan1_start = dec15_utc + 17 * 86_400;
   let jan25_end = dec15_utc + 42 * 86_400 - 1;
   let jan26_start = dec15_utc + 42 * 86_400;
   assert_eq!(utc.date_at(jan25_end), (2027, 1, 25));
   assert_eq!(utc.date_at(jan26_start), (2027, 1, 26));

   for zone in [&utc, &riga, &sydney, &new_york, &los_angeles] {
      let shift = zone.utc_offset_at(dec15_utc);
      let local = |utc_ts: i64| utc_ts - shift;
      assert!(!is_holiday_at(zone, local(dec15_utc - 1)), "Dec 14 23:59");
      assert!(is_holiday_at(zone, local(dec15_utc)), "Dec 15 00:00");
      assert!(is_holiday_at(zone, local(dec31_end)), "Dec 31 23:59");
      assert!(is_holiday_at(zone, local(jan1_start)), "Jan 1 00:00");
      assert!(is_holiday_at(zone, local(jan25_end)), "Jan 25 23:59");
      assert!(!is_holiday_at(zone, local(jan26_start)), "Jan 26 00:00");
   }

   // Cross-midnight boundary where east of UTC is already on Dec 15 while UTC
   // and west of UTC are still on Dec 14 (2026-12-14 23:30:00 UTC).
   let dec14_2330_utc = dec15_utc - 1800;
   assert!(!is_holiday_at(&utc, dec14_2330_utc));
   assert!(!is_holiday_at(&new_york, dec14_2330_utc));
   assert!(is_holiday_at(&riga, dec14_2330_utc));
   assert!(is_holiday_at(&sydney, dec14_2330_utc));

   // 2027-01-26 01:00:00 UTC: already Jan 26 in UTC/Riga/Sydney, still Jan 25
   // in New York/Los Angeles.
   let jan26_0100_utc = jan26_start + 3600;
   assert!(!is_holiday_at(&utc, jan26_0100_utc));
   assert!(!is_holiday_at(&riga, jan26_0100_utc));
   assert!(!is_holiday_at(&sydney, jan26_0100_utc));
   assert!(is_holiday_at(&new_york, jan26_0100_utc));
   assert!(is_holiday_at(&los_angeles, jan26_0100_utc));

   // Test-only PHENCORD_NEW_YEAR override.
   let _alone = GUARD
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   let previous = std::env::var_os("PHENCORD_NEW_YEAR");
   std::env::set_var("PHENCORD_NEW_YEAR", "1");
   assert!(is_festive_today());
   std::env::set_var("PHENCORD_NEW_YEAR", "0");
   assert!(!is_festive_today());
   match previous {
      Some(value) => std::env::set_var("PHENCORD_NEW_YEAR", value),
      None => std::env::remove_var("PHENCORD_NEW_YEAR"),
   }
}

/// Test 3: across 500 frames of flight, `(place(HAT_AT) - in_air[eye]) / size`
/// stays constant within 0.01 stage units.
#[test]
fn outfit_stays_attached_to_head_during_flight() {
   let mut motion = Motion::with_festive(false, true);
   motion.show_first(PLUGGED);
   settle(&mut motion, "festive plugged");
   assert!(motion.scene.outfit.worn);

   let eye_idx = motion.scene.bird.eye;
   let eye_home = motion.scene.bird.pins[eye_idx];
   let expected = [HAT_AT[0] - eye_home[0], HAT_AT[1] - eye_home[1]];

   motion.show(FLYING);
   let mut max_size = 1.0f64;
   let mut max_travel = 0.0f64;
   for frame in 1..=500 {
      motion.advance(FRAME);
      let head = motion.scene.head();
      let hat = head.place(HAT_AT);
      let eye = motion.scene.in_air[eye_idx];
      let rel = [(hat[0] - eye[0]) / head.size, (hat[1] - eye[1]) / head.size];
      assert!(
         (rel[0] - expected[0]).abs() < 0.01 && (rel[1] - expected[1]).abs() < 0.01,
         "frame {frame}: rel={rel:?}, expected={expected:?}, size={}",
         head.size
      );
      max_size = max_size.max(head.size);
      max_travel = max_travel.max((eye[0] - eye_home[0]).hypot(eye[1] - eye_home[1]));
   }
   assert!(
      max_size > 1.05,
      "bird should scale during flight: {max_size}"
   );
   assert!(
      max_travel > 100.0,
      "bird should leave the board: {max_travel}"
   );
   assert!(motion.scene.flown);
   assert!(!motion.scene.outfit.worn, "outfit leaves with the bird");
}

/// Test 4 (window side): active festive window advances snow and requests
/// frames even after `motion` is settled; backgrounded, minimized, or calm
/// windows stop requesting frames.
#[test]
fn festive_window_stops_requesting_frames_when_inactive_minimized_or_calm() {
   let mut stage = Stage::with_mode(vec![install(HERE, InstalledBuild::Current)], true, false);
   let installer = stage.window.downcast::<crate::window::Installer>().unwrap();

   // Settle the bird motion completely so only snow could ask for frames.
   installer
      .update(&mut *stage.cx, |installer, _, _| {
         settle(&mut installer.motion, "window bird");
      })
      .unwrap();

   // Active window: snow advances and requests frames independently of motion.
   stage.cx.update(|window, _| window.activate_window());
   stage.cx.run_until_parked();
   let time_before = stage.read(|installer| installer.winter.as_ref().unwrap().time);
   stage.cx.refresh().unwrap();
   stage.cx.run_until_parked();
   let snowing_active = installer
      .read_with(&*stage.cx, |installer, _| installer.requested_frame())
      .unwrap();
   assert!(snowing_active);
   let is_snowing = installer
      .update(&mut *stage.cx, |installer, window, _| {
         installer.is_snowing(window)
      })
      .unwrap();
   assert!(is_snowing);
   stage.read(|installer| {
      assert!(installer.winter.as_ref().unwrap().time > time_before);
   });

   // Backgrounded window: no snow advancement and no frame requests.
   stage.cx.deactivate_window();
   stage.cx.refresh().unwrap();
   stage.cx.run_until_parked();
   let time_inactive = stage.read(|installer| installer.winter.as_ref().unwrap().time);
   stage.cx.refresh().unwrap();
   stage.cx.run_until_parked();
   let is_snowing = installer
      .update(&mut *stage.cx, |installer, window, _| {
         installer.is_snowing(window)
      })
      .unwrap();
   assert!(!is_snowing);
   stage.read(|installer| {
      assert!(!installer.requested_frame());
      assert_eq!(installer.winter.as_ref().unwrap().time, time_inactive);
   });

   // Minimized (0x0) window, even if marked active: no frame requests.
   stage.cx.update(|window, _| window.activate_window());
   stage.cx.run_until_parked();
   stage.cx.simulate_resize(size(px(0.0), px(0.0)));
   stage.cx.refresh().unwrap();
   stage.cx.run_until_parked();
   let is_snowing = installer
      .update(&mut *stage.cx, |installer, window, _| {
         installer.is_snowing(window)
      })
      .unwrap();
   assert!(!is_snowing);
   stage.read(|installer| assert!(!installer.requested_frame()));
}

/// Test 5: at `height = 64` (start of hat drop), the top pixel row of the
/// outfit image is completely transparent so the pompom is never clipped.
#[test]
fn pompom_is_not_clipped_when_hat_falls() {
   for view in [
      View {
         width:  860.0,
         height: 620.0,
         dpr:    1.0,
      },
      View {
         width:  1280.0,
         height: 800.0,
         dpr:    2.0,
      },
   ] {
      let mut motion = Motion::with_festive(false, true);
      motion.resize(view);
      motion.show_first(PLUGGED);
      motion.scene.seen = 1.0;
      motion.scene.outfit.put_on(true);
      motion.scene.outfit.seen = 1.0;
      assert_eq!(motion.scene.outfit.height, 64.0);

      let (image, _) = motion.scene.take_outfit().expect("outfit image");
      let row_bytes = image.width as usize * 4;
      let top_row = &image.pixels[..row_bytes];
      let top_max_alpha = top_row
         .as_chunks::<4>()
         .0
         .iter()
         .map(|px| px[3])
         .max()
         .unwrap_or(0);
      assert_eq!(
         top_max_alpha, 0,
         "{view:?}: pompom clipped at top row (max alpha {top_max_alpha})"
      );
      let solid_pixels = image
         .pixels
         .as_chunks::<4>()
         .0
         .iter()
         .filter(|px| px[3] > 200)
         .count();
      assert!(solid_pixels > 500, "{view:?}: outfit image looks empty");
   }
}

/// Test 6: inside both word rectangles from SPEC §6, falling flake opacity is
/// strictly 0 for every flake size, while flakes far away remain visible.
#[test]
fn falling_snow_is_invisible_over_words() {
   for view in [
      View {
         width:  860.0,
         height: 620.0,
         dpr:    1.0,
      },
      View {
         width:  1280.0,
         height: 800.0,
         dpr:    2.0,
      },
      View {
         width:  700.0,
         height: 505.0,
         dpr:    1.0,
      },
   ] {
      let boxes = quiet_places_for(view, px(120.0));
      for &[left, top, right, bottom] in &boxes {
         assert!(left < right && top < bottom);
         for gx in 0..=8 {
            for gy in 0..=8 {
               let x = (left + (right - left) * f64::from(gx) / 8.0) as f32;
               let y = (top + (bottom - top) * f64::from(gy) / 8.0) as f32;
               for kind in &snow::KINDS {
                  assert_eq!(
                     flake_alpha([x, y], kind.half, &boxes),
                     0.0,
                     "{view:?} pt=({x},{y}) must be invisible over words"
                  );
               }
            }
         }
      }
      // Over the left wing (far from words), flakes stay visible.
      let [corner_x, corner_y] = view.corner();
      let outside = [
         (100.0 * view.scale() + corner_x) as f32,
         (100.0 * view.scale() + corner_y) as f32,
      ];
      assert!(flake_alpha(outside, 2.0, &boxes) > 0.99);
   }
}

/// Lets all the snow pile up that there can be.
fn snow_in(winter: &mut Winter) {
   assert!(winter.advance(20.0, true));
}

/// The window opens without snow on the paper. While it piles up every frame
/// has a new picture of it, and later nothing is painted any more.
#[test]
fn snow_piles_up_in_the_open_window_and_then_rests() {
   let mut stage = Stage::with_mode(vec![install(HERE, InstalledBuild::Current)], true, false);
   let mut after = |seconds: f64| {
      stage.update(|installer| {
         let winter = installer.winter.as_mut().unwrap();
         winter.advance(seconds, true);
      });
      stage.read(|installer| {
         let winter = installer.winter.as_ref().unwrap();
         let painted = winter.looks[CARD_SNOW]
            .now
            .as_ref()
            .map(|now| now.picture.id);
         let stretches = winter.piles[CARD_SNOW].stretches(207.0);
         (
            painted,
            stretches.first().map_or(0.0, |stretch| stretch.depth),
         )
      })
   };
   let looks = [0.01, 1.0, 1.0, 5.0].map(&mut after);
   assert!(looks[0].1 < 0.05, "{looks:?}");
   assert!(looks.is_sorted_by(|a, b| a.1 < b.1), "{looks:?}");
   for (i, look) in looks.iter().enumerate() {
      assert!(look.0.is_some());
      assert!(
         looks[..i].iter().all(|before| before.0 != look.0),
         "{looks:?}"
      );
   }
   let (painted, depth) = after(8.0);
   assert_eq!((painted, depth), (None, 1.0), "it is the full picture now");
}

/// The graphics card mixes the outer pixels of a picture with what lies beside
/// it, that was a thin upright line next to the snow.
#[test]
fn pictures_of_snow_have_an_empty_border() {
   let mut stage = Stage::with_mode(vec![install(HERE, InstalledBuild::Current)], true, false);
   stage.update(|installer| {
      installer.winter.as_mut().unwrap().advance(6.0, true);
   });
   stage.read(|installer| {
      let winter = installer.winter.as_ref().unwrap();
      let full = winter.looks.iter().map(|look| &look.full);
      let now = winter.looks.iter().filter_map(|look| look.now.as_ref());
      let pictures: Vec<_> = full.chain(now.map(|now| &now.picture)).collect();
      assert_eq!(pictures.len(), 5, "the sheet is closed");
      for picture in pictures {
         let sides = picture.size(0);
         let [width, height] = [sides.width.0 as usize, sides.height.0 as usize];
         let pixels = picture.as_bytes(0).unwrap();
         let alpha = |x: usize, y: usize| pixels[(y * width + x) * 4 + 3];
         assert!((0..width).all(|x| alpha(x, 0) == 0 && alpha(x, height - 1) == 0));
         assert!((0..height).all(|y| alpha(0, y) == 0 && alpha(width - 1, y) == 0));
         let most = pixels.as_chunks::<4>().0.iter().map(|pixel| pixel[3]).max();
         assert_eq!(most, Some(255), "{width} {height}");
      }
   });
}

/// Test 7: sweeping `(690, 492) -> (592, 508)` clears snow from the card, a
/// click on the card under snow still fires its command, and 12 fast passes
/// across the card's top edge do not skip over it.
#[test]
fn snow_sweeps_off_card_and_click_passes_through() {
   let snow_mass = |winter: &Winter| -> f32 {
      winter.piles[CARD_SNOW]
         .stretches(207.0)
         .into_iter()
         .map(|s| (s.to - s.from) * s.depth)
         .sum()
   };

   let mut stage = Stage::with_mode(vec![install(HERE, InstalledBuild::Current)], true, false);
   stage.update(|installer| snow_in(installer.winter.as_mut().unwrap()));
   stage.cx.refresh().unwrap();
   stage.cx.run_until_parked();

   let initial_mass = stage.read(|installer| snow_mass(installer.winter.as_ref().unwrap()));
   assert!(initial_mass > 100.0, "expected initial snow on card");

   // Sweep through the card's upper snow ridge via real GPUI mouse moves.
   let from = [690.0f32, 492.0];
   let to = [592.0f32, 508.0];
   for step in 0..=8 {
      let t = step as f32 / 8.0;
      let at = point(
         px(from[0] + (to[0] - from[0]) * t),
         px(from[1] + (to[1] - from[1]) * t),
      );
      stage.cx.simulate_mouse_move(at, None, Modifiers::default());
   }
   stage.cx.run_until_parked();

   let after_mass = stage.read(|installer| snow_mass(installer.winter.as_ref().unwrap()));
   let grains = stage.read(|installer| {
      installer.winter.as_ref().unwrap().piles[CARD_SNOW]
         .grains()
         .len()
   });
   assert!(
      after_mass < initial_mass - 10.0,
      "sweep should remove card snow: before={initial_mass}, after={after_mass}"
   );
   assert!(grains > 0, "sweeping snow should release grains");

   // Clicking the card under the snow still dispatches its command.
   assert_eq!(stage.click(CARD), starts());

   // 12 fast jumps crossing the top edge of the card must not skip over it.
   let mut winter = Winter::new(false);
   snow_in(&mut winter);
   let papers = papers(true, true, None);
   let mut now = Instant::now();
   let start_mass = snow_mass(&winter);
   let mut swept_passes = 0usize;
   for pass in 0..12 {
      let x = CARD_SPOT.x + 86.0 + f64::from(pass) * 15.0;
      let (y_from, y_to) = if pass % 2 == 0 {
         (CARD_SPOT.y - 40.0, CARD_SPOT.y + 35.0)
      } else {
         (CARD_SPOT.y + 35.0, CARD_SPOT.y - 40.0)
      };
      winter.forget_mouse();
      winter.sweep_at([x, y_from], now, papers);
      now += Duration::from_millis(4);
      if winter.sweep_at([x, y_to], now, papers) {
         swept_passes += 1;
      }
      now += Duration::from_millis(4);
   }
   assert_eq!(
      swept_passes, 12,
      "all 12 fast passes across the card edge must sweep snow"
   );
   assert!(snow_mass(&winter) < start_mass * 0.25);
}

/// The mouse goes down into an open sheet and up again, over the snow on its
/// edge. Discord starts meanwhile and is in front, and what was swept off does
/// not stay in the air.
#[test]
fn snow_on_a_sheet_is_swept_and_falls_to_its_end() {
   let mut stage = Stage::with_mode(vec![install(HERE, InstalledBuild::Current)], true, false);
   // Not so much that there are as many grains as there can be.
   stage.update(|installer| {
      installer.winter.as_mut().unwrap().advance(4.0, true);
   });
   stage.click(TAG);
   for _ in 0..3 {
      stage.cx.refresh().unwrap();
      stage.cx.run_until_parked();
   }
   let (sheet, view) = stage.read(|installer| {
      (
         installer.sheet_at.expect("the sheet is open"),
         installer.motion.scene.view,
      )
   });
   let grains = |installer: &crate::window::Installer| {
      installer.winter.as_ref().unwrap().piles[SHEET_SNOW]
         .grains()
         .len()
   };
   // Down over the edge, along the sheet, and up again in another place.
   let way = [[60.0, -60.0], [60.0, 40.0], [250.0, 40.0], [250.0, -60.0]];
   let swept = way.map(|[x, y]| {
      let [corner_x, corner_y] = view.corner();
      let at = point(
         px(((sheet.x + x) * view.scale() + corner_x) as f32),
         px(((sheet.y + y) * view.scale() + corner_y) as f32),
      );
      stage.cx.simulate_mouse_move(at, None, Modifiers::default());
      stage.read(grains)
   });
   assert!(
      swept[0] < swept[1] && swept[2] < swept[3],
      "the mouse sweeps on its way onto the sheet and off it, {swept:?}"
   );
   stage.cx.run_until_parked();

   stage.cx.deactivate_window();
   stage.cx.refresh().unwrap();
   stage.cx.run_until_parked();
   assert!(stage.read(|installer| installer.requested_frame()));

   let mut winter = Winter::new(false);
   snow_in(&mut winter);
   let spots = papers(true, true, Some(sheet));
   let now = Instant::now();
   winter.sweep_at([sheet.x + 150.0, sheet.y - 60.0], now, spots);
   assert!(winter.sweep_at(
      [sheet.x + 150.0, sheet.y + 40.0],
      now + Duration::from_millis(16),
      spots
   ));
   let (time, depth) = (winter.time, winter.piles[CARD_SNOW].stretches(207.0));
   let frames = (0..200)
      .take_while(|_| winter.advance(1.0 / 60.0, false))
      .count();
   assert!((10..199).contains(&frames), "{frames} frames");
   assert_eq!(winter.time, time, "it does not snow meanwhile");
   assert_eq!(winter.piles[CARD_SNOW].stretches(207.0), depth);
}

/// Test 9 (winter & window side): with reduced motion (`calm`), lying snow
/// starts full (`Pile::full`), cannot be swept, produces no grains, does not
/// advance falling snow, and requests zero animation frames.
#[test]
fn calm_mode_keeps_full_lying_snow_with_no_falling_snow_or_frames() {
   let mut stage = Stage::with_mode(vec![install(HERE, InstalledBuild::Current)], true, true);
   let installer = stage.window.downcast::<crate::window::Installer>().unwrap();
   stage.cx.update(|window, _| window.activate_window());
   stage.cx.run_until_parked();
   stage.cx.refresh().unwrap();
   stage.cx.run_until_parked();
   let snowing = installer
      .update(&mut *stage.cx, |installer, window, _| {
         installer.is_snowing(window)
      })
      .unwrap();
   assert!(!snowing);
   stage.read(|installer| {
      let winter = installer.winter.as_ref().unwrap();
      assert!(winter.calm);
      assert!(!installer.requested_frame());
      for (which, width) in [(0, 207.0), (1, 50.0), (2, 312.0)] {
         let stretches = winter.piles[which].stretches(width);
         assert_eq!(stretches.len(), 1);
         assert!((stretches[0].depth - 1.0).abs() < 0.05);
      }
   });

   // Advancing or sweeping in calm mode changes nothing.
   let mut winter = Winter::new(true);
   let before_time = winter.time;
   assert!(!winter.advance(1.0, true));
   assert_eq!(winter.time, before_time);
   let papers = papers(true, true, None);
   let now = Instant::now();
   winter.sweep_at([690.0, 492.0], now, papers);
   assert!(!winter.sweep_at([592.0, 508.0], now + Duration::from_millis(16), papers));
   assert!(winter.piles[CARD_SNOW].grains().is_empty());
}
