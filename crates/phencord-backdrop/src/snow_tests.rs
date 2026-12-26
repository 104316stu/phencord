use crate::snow::*;

/// Every flake over `width` by `height` after `time`.
fn flakes(time: f64, width: f32, height: f32) -> impl Iterator<Item = Flake> {
   snowfall(width, height).map(move |fall| fall.after(time))
}

const WIDTH: usize = 640;
const HEIGHT: usize = 400;

/// A picture where no two pixels next to each other are the same.
fn picture() -> Vec<u8> {
   (0..WIDTH * HEIGHT)
      .flat_map(|i| {
         [
            (i % 251) as u8,
            (i % 97) as u8,
            (i / WIDTH % 200) as u8,
            255,
         ]
      })
      .collect()
}

#[test]
fn flakes_fall_without_a_jump() {
   let at = |time| flakes(time, 900.0, 700.0).collect::<Vec<_>>();
   let step = 1.0 / 60.0;
   for start in [0.0, 41.3, 86_400.0 * 30.0] {
      let mut before = at(start);
      for i in 1..=600 {
         let now = at(start + f64::from(i) * step);
         assert_eq!(now.len(), before.len());
         for (new, old) in now.iter().zip(&before) {
            if new.y < old.y {
               // It is new at the top, and the old one was out of sight.
               assert!(old.y - old.radius > 700.0 - 3.0, "{old:?} vanished");
               assert!(new.y + new.radius < 3.0, "{new:?} popped up");
            } else {
               assert!(new.y - old.y < 2.0, "{old:?} -> {new:?}");
               assert!((new.x - old.x).abs() < 1.0, "{old:?} -> {new:?}");
            }
         }
         before = now;
      }
   }
}

#[test]
fn snow_is_everywhere_and_comes_back_somewhere_else() {
   let mut fields = [0; 16];
   for i in 0..40 {
      for flake in flakes(f64::from(i) * 97.0, 1000.0, 1000.0) {
         let field = |at: f32| (at / 250.0).floor();
         let (x, y) = (field(flake.x), field(flake.y));
         if (0.0..4.0).contains(&x) && (0.0..4.0).contains(&y) {
            fields[y as usize * 4 + x as usize] += 1;
         }
      }
   }
   let (least, most) = (fields.iter().min(), fields.iter().max());
   assert!(
      *least.unwrap() * 3 > *most.unwrap() * 2,
      "uneven snow: {fields:?}"
   );

   let first = |time| flakes(time, 1000.0, 1000.0).next().unwrap();
   let mut tops = Vec::new();
   let mut before = first(0.0);
   for i in 1..20_000 {
      let now = first(f64::from(i) * 0.05);
      if now.y < before.y {
         tops.push(now.x.round() as i32);
      }
      before = now;
   }
   tops.sort_unstable();
   tops.dedup();
   assert!(tops.len() > 10, "always the same places: {tops:?}");
}

#[test]
fn the_picture_is_whole_again_when_the_snow_stops() {
   let clean = picture();
   let mut shown = clean.clone();
   let mut snow = Painted::default();
   for i in 0..50 {
      snow.fall(&mut shown, WIDTH, f64::from(i) * 0.4, 1.5);
      assert_ne!(shown, clean);
   }
   snow.clear(&mut shown, WIDTH);
   assert!(shown == clean, "the snow left traces");
}

#[test]
fn nothing_of_the_old_picture_gets_into_a_new_one() {
   let mut shown = picture();
   let mut snow = Painted::default();
   snow.fall(&mut shown, WIDTH, 3.0, 1.0);
   // Another wallpaper, or another size of the window.
   let clean = [9u8, 8, 7, 255].repeat(WIDTH * 200);
   let mut shown = clean.clone();
   snow.forget();
   snow.fall(&mut shown, WIDTH, 3.1, 1.0);
   snow.clear(&mut shown, WIDTH);
   assert!(shown == clean);
}

#[test]
fn every_change_is_told() {
   let mut shown = picture();
   let mut snow = Painted::default();
   // Small steps, a long one, and a smaller point in between.
   for (time, scale) in [
      (0.0, 1.0),
      (0.016, 1.0),
      (0.033, 1.0),
      (9.0, 1.0),
      (9.1, 2.0),
   ] {
      let before = shown.clone();
      let dirty = snow.fall(&mut shown, WIDTH, time, scale).to_vec();
      for (i, (old, new)) in before.chunks(4).zip(shown.chunks(4)).enumerate() {
         let (x, y) = (i % WIDTH, i / WIDTH);
         let is_told = dirty.iter().any(|area| {
            (area.left..area.right).contains(&x) && (area.top..area.bottom).contains(&y)
         });
         assert!(is_told || old == new, "{x}, {y} changed at {time}");
      }
      let told: usize = dirty
         .iter()
         .map(|area| (area.right - area.left) * (area.bottom - area.top))
         .sum();
      assert!(told * 4 < WIDTH * HEIGHT, "too much to show again: {told}");
   }
}

#[test]
fn a_flake_is_soft_and_its_middle_is_where_it_should_be() {
   for kind in &KINDS {
      let pixel = 1.0 / kind.radius[1] / 2.0;
      let at = |x: f32, y: f32| kind.cover(x, y, pixel);
      assert!(at(0.0, 0.0) > 0.8);
      for (x, y) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.8, -0.8)] {
         assert!(at(x, y) < 0.02, "{x}, {y}: {}", at(x, y));
      }
   }
   // The three bars of a star, and nothing between them.
   let star = &KINDS[2];
   for part in 0..12 {
      let (y, x) = (part as f32 * std::f32::consts::FRAC_PI_6).sin_cos();
      let there = star.cover(x * 0.65, y * 0.65, 0.08);
      assert_eq!(there, if part % 2 == 0 { 1.0 } else { 0.0 }, "{part}");
   }

   let mut black = vec![0u8; WIDTH * HEIGHT * 4];
   Painted::default().fall(&mut black, WIDTH, 12.0, 2.0);
   let brightest = black.chunks(4).map(|pixel| pixel[2]).max().unwrap();
   assert!(brightest > 200, "nobody would see it: {brightest}");
   // Blue comes first in the picture, and snow at night has more of it.
   assert!(black.chunks(4).all(|pixel| pixel[0] >= pixel[2]));
}

#[test]
fn invalid_dimensions_and_scales_produce_no_flakes_and_never_panic() {
   for (w, h) in [
      (0.0, 0.0),
      (0.0, 800.0),
      (800.0, 0.0),
      (-100.0, 800.0),
      (-100.0, -100.0),
      (f32::NAN, 800.0),
      (800.0, f32::NAN),
      (f32::INFINITY, 800.0),
      (800.0, f32::NEG_INFINITY),
   ] {
      assert_eq!(snowfall(w, h).count(), 0, "({w}, {h}) must yield 0 flakes");
   }

   // Painted handles zero/negative/NaN scale, NaN time, and mismatched resize
   // without panicking, and restores pixels when turned off.
   let clean = picture();
   let mut shown = clean.clone();
   let mut snow = Painted::default();
   assert!(!snow.fall(&mut shown, WIDTH, 1.0, 1.0).is_empty());
   assert_ne!(shown, clean);

   // Invalid scale clears previous flakes and returns the old areas as dirty.
   let dirty = snow.fall(&mut shown, WIDTH, 2.0, 0.0).to_vec();
   assert!(!dirty.is_empty());
   assert_eq!(shown, clean);
   assert!(snow.fall(&mut shown, WIDTH, 2.0, -1.0).is_empty());
   assert!(snow.fall(&mut shown, WIDTH, 2.0, f32::NAN).is_empty());
   assert!(snow.fall(&mut shown, WIDTH, f64::NAN, 1.0).is_empty());
   assert!(snow.fall(&mut shown, 0, 1.0, 1.0).is_empty());

   // Shrinking buffer without calling forget() does not panic in clear().
   snow.fall(&mut shown, WIDTH, 3.0, 1.0);
   let mut smaller = vec![0u8; 200 * 200 * 4];
   snow.clear(&mut smaller, 200);
   snow.forget();
   assert!(!snow.fall(&mut smaller, 200, 3.5, 1.0).is_empty());
   snow.clear(&mut smaller, 200);
   assert!(smaller.iter().all(|&b| b == 0));
}

/// `SNOW_DIR=/tmp cargo test -p phencord-backdrop draw_snow -- --ignored`
#[test]
#[ignore = "writes a picture to look at"]
fn draw_snow() {
   let folder = std::env::var("SNOW_DIR").expect("SNOW_DIR");
   let mut night = [60u8, 36, 20, 255].repeat(1600 * 1000);
   Painted::default().fall(&mut night, 1600, 100.0, 2.0);
   for pixel in night.chunks_mut(4) {
      pixel.swap(0, 2);
   }
   let picture = image::RgbaImage::from_raw(1600, 1000, night).expect("size");
   picture
      .save(std::path::Path::new(&folder).join("snow.png"))
      .expect("saved");

   if let Ok(wallpaper) = std::env::var("SNOW_ON") {
      let decoded = crate::picture::load_picture(std::path::Path::new(&wallpaper)).expect("image");
      let cfg = phencord_common::BackdropConfig {
         enabled: true,
         dim: 0.0,
         blur: 0.0,
         fit: phencord_common::config::BackdropFit::Cover,
         ..phencord_common::BackdropConfig::default()
      };
      let (w, h) = (1600u32, 1000u32);
      let mut bgra = crate::render_cpu::render_backdrop_bgra(&decoded, w, h, &cfg).expect("bgra");
      Painted::default().fall(&mut bgra, w as usize, 100.0, 1.5);
      for pixel in bgra.chunks_mut(4) {
         pixel.swap(0, 2);
         pixel[3] = 255;
      }
      image::RgbaImage::from_raw(w, h, bgra)
         .expect("size")
         .save(std::path::Path::new(&folder).join("snow-new-year.png"))
         .expect("saved");
   }
}
