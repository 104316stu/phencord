use std::sync::Mutex;

use super::*;

/// Light, dark and in between, with accents of every kind.
const LOOKS: [Look; 5] = [
   DISCORD,
   Look {
      card:      [0xFF, 0xFF, 0xFF],
      strong:    [0x1C, 0x1D, 0x22],
      text:      [0x32, 0x33, 0x3A],
      muted:     [0x68, 0x69, 0x72],
      accent:    [0x58, 0x65, 0xF2],
      on_accent: WHITE,
   },
   Look {
      card:      [0x15, 0x24, 0x3C],
      strong:    [0xF6, 0xF8, 0xFD],
      text:      [0xD5, 0xDD, 0xEB],
      muted:     [0x99, 0xA8, 0xC0],
      accent:    [0xFF, 0xCB, 0x6B],
      on_accent: [0x1A, 0x12, 0x04],
   },
   Look {
      card:      [0xEF, 0xF1, 0xF5],
      strong:    [0x3A, 0x3D, 0x52],
      text:      [0x4C, 0x4F, 0x69],
      muted:     [0x8C, 0x8F, 0xA1],
      accent:    [0xFE, 0x64, 0x0B],
      on_accent: BLACK,
   },
   Look {
      card:      [0x05, 0x05, 0x06],
      strong:    WHITE,
      text:      [0xD0, 0xD0, 0xD0],
      muted:     [0x5A, 0x5A, 0x60],
      accent:    [0x3A, 0x1A, 0x6A],
      on_accent: WHITE,
   },
];

fn seen(color: Color, over: Rgb) -> f32 {
   luminance(mix(over, [color.r, color.g, color.b], color.a as f32))
}

#[test]
fn every_text_is_easy_to_read_in_every_look() {
   for look in &LOOKS {
      let colors = palette(look);
      let card = luminance(look.card);
      for (name, text) in [
         ("title", colors.title),
         ("body", colors.body),
         ("muted", colors.muted),
         ("error", colors.error),
         ("success", colors.success),
         ("close", colors.close),
         ("icon", colors.medal.text),
         ("warning", colors.medal_warning.text),
      ] {
         let found = contrast(seen(text, look.card), card);
         assert!(found >= READABLE, "{name} on {:?}: {found:.2}", look.card);
      }
      for (name, button) in [("update", colors.primary), ("done", colors.done)] {
         let on = |fill: Color, text: Color| contrast(seen(fill, look.card), seen(text, look.card));
         let found = on(button.busy, button.faint);
         assert!(found >= READABLE, "{name}, busy: {found:.2}");
      }
      // Buttons and wells differ from the card.
      for (name, fill) in [
         ("later", colors.secondary.fill),
         ("later, hover", colors.secondary.hover),
         ("track", colors.track),
      ] {
         assert_ne!(fill, colors.card, "{name} on {:?}", look.card);
      }
   }
}

/// A wallpaper with black, white and everything in between next to each other.
fn wallpaper() -> DecodedImage {
   let (width, height) = (640u32, 400u32);
   DecodedImage {
      width,
      height,
      rgba: (0..width * height)
         .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            let value = if (x / 8 + y / 8) % 2 == 0 {
               255
            } else {
               (x * 255 / width) as u8
            };
            [value, value, (y * 255 / height) as u8, 255]
         })
         .collect(),
   }
}

#[test]
fn text_on_the_wallpaper_stays_readable() {
   for look in &LOOKS {
      for dim in [0.0, 0.6] {
         let config = BackdropConfig {
            dim,
            ..BackdropConfig::default()
         };
         let colors = palette(look);
         let picture = piece(&wallpaper(), &config, &colors, [752, 328]).expect("a picture");
         assert_eq!(picture.width, 752);
         assert_eq!(picture.pixels.len(), 752 * 328 * 4);
         let body = seen(colors.body, look.card);
         let mut worst = f32::MAX;
         for pixel in picture.pixels.chunks(4) {
            assert_eq!(pixel[3], 255, "the desktop would shine through");
            worst = worst.min(contrast(luminance([pixel[0], pixel[1], pixel[2]]), body));
         }
         assert!(
            worst >= READABLE_ON_PICTURE - 0.1,
            "{:?}: {worst:.2}",
            look.card
         );
      }
   }
}

#[test]
fn the_card_shows_the_place_with_the_most_on_it() {
   // A blue night with one colorful spot in it.
   let (width, height) = (1280u32, 800u32);
   for spot in [[440, 200], [900, 600], [640, 700]] {
      let picture = DecodedImage {
         width,
         height,
         rgba: (0..width * height)
            .flat_map(|i| {
               let inside = |at: u32, middle: u32| at.abs_diff(middle) < 60;
               if inside(i % width, spot[0]) && inside(i / width, spot[1]) {
                  [250, 180, 60, 255]
               } else {
                  [10, 20, 50, 255]
               }
            })
            .collect(),
      };
      let all = Photo::from_raw(width, height, &picture.rgba).expect("size");
      let [x, y, w, h] = prettiest(&all, 376.0 / 164.0);
      assert!(x + w <= width && y + h <= height, "outside of the picture");
      let middle = x + w * 45 / 100;
      assert!(
         (middle.saturating_sub(60)..x + w + 60).contains(&spot[0])
            && (y..y + h).contains(&spot[1]),
         "{spot:?} is not in {x} {y} {w} {h}"
      );
   }
}

#[test]
fn a_wallpaper_of_any_shape_will_do() {
   let colors = palette(&DISCORD);
   for [width, height] in [[1, 1], [40, 2000], [2000, 40], [3, 900]] {
      for blur in [0.0, 12.0] {
         let odd = DecodedImage {
            width,
            height,
            rgba: vec![128; (width * height * 4) as usize],
         };
         let config = BackdropConfig {
            blur,
            ..BackdropConfig::default()
         };
         let picture = piece(&odd, &config, &colors, [752, 168]).expect("a picture");
         assert_eq!(picture.pixels.len(), 752 * 168 * 4);
      }
   }
}

#[test]
fn bright_places_lose_light_without_an_edge() {
   let text = luminance([0xBA, 0xC5, 0xD8]);
   let mut before = None;
   for value in 0..=255u8 {
      let now = behind_text([value; 3], text, true)[0];
      if let Some(before) = before {
         assert!(
            now >= before && now - before <= 2,
            "{value}: {before} -> {now}"
         );
      }
      before = Some(now);
   }
   // What was dark enough stays as it is.
   assert_eq!(behind_text([12, 30, 40], text, true), [12, 30, 40]);
}

static SKIN_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn every_text_is_readable_on_adversarial_themes_and_pictures() {
   let _serial = SKIN_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let adversarial = [
      // Identical foreground & background extremes.
      Look {
         card:      WHITE,
         strong:    WHITE,
         text:      WHITE,
         muted:     WHITE,
         accent:    WHITE,
         on_accent: WHITE,
      },
      Look {
         card:      BLACK,
         strong:    BLACK,
         text:      BLACK,
         muted:     BLACK,
         accent:    BLACK,
         on_accent: BLACK,
      },
      Look {
         card:      [128, 128, 128],
         strong:    [140, 140, 140],
         text:      [128, 128, 128],
         muted:     [128, 128, 128],
         accent:    [128, 128, 128],
         on_accent: [128, 128, 128],
      },
      // Golden yellow accent with white on_accent (low raw contrast 1.85).
      Look {
         card:      [0x0E, 0x2E, 0x37],
         strong:    [0xFC, 0xF7, 0xEC],
         text:      [0xE6, 0xE0, 0xD3],
         muted:     [0xA9, 0xB8, 0xB5],
         accent:    [0xF2, 0xB8, 0x4B],
         on_accent: WHITE,
      },
      // Polarity-crossover traps: dark card with L=0.176 text, light card with
      // L=0.181 text.
      Look {
         card:      BLACK,
         strong:    WHITE,
         text:      [0x74, 0x74, 0x74],
         muted:     [0x74, 0x74, 0x74],
         accent:    [0xF2, 0xB8, 0x4B],
         on_accent: WHITE,
      },
      Look {
         card:      WHITE,
         strong:    BLACK,
         text:      [0x76, 0x76, 0x76],
         muted:     [0x76, 0x76, 0x76],
         accent:    [0x1A, 0x23, 0x7E],
         on_accent: BLACK,
      },
   ];
   let pictures = [
      DecodedImage {
         width:  64,
         height: 64,
         rgba:   [255u8, 255, 255, 255].repeat(64 * 64),
      },
      DecodedImage {
         width:  64,
         height: 64,
         rgba:   [0u8, 0, 0, 255].repeat(64 * 64),
      },
      wallpaper(),
   ];
   let cfg = BackdropConfig {
      dim: 0.0,
      ..BackdropConfig::default()
   };

   for look in LOOKS.iter().chain(&adversarial) {
      let plain_pal = palette(look);
      let card_l = luminance(look.card);
      for (name, c) in [
         ("title", plain_pal.title),
         ("body", plain_pal.body),
         ("muted", plain_pal.muted),
         ("error", plain_pal.error),
         ("success", plain_pal.success),
         ("close", plain_pal.close),
      ] {
         let r = contrast(seen(c, look.card), card_l);
         assert!(r >= READABLE, "plain {name} on {:?}: {r:.2}", look.card);
      }
      assert!(
         contrast(
            seen(plain_pal.primary.text, look.accent),
            luminance(look.accent)
         ) >= READABLE,
         "primary.text on {:?}",
         look.accent
      );
      let busy_rgb = [
         plain_pal.primary.busy.r,
         plain_pal.primary.busy.g,
         plain_pal.primary.busy.b,
      ];
      assert!(
         contrast(seen(plain_pal.primary.faint, busy_rgb), luminance(busy_rgb)) >= READABLE,
         "primary.faint on {:?}",
         look.accent
      );
      let pill_new_bg = mix(look.card, look.accent, 0.20);
      assert!(
         contrast(
            seen(plain_pal.pill_new.text, pill_new_bg),
            luminance(pill_new_bg)
         ) >= READABLE,
         "pill_new.text on {:?}",
         look.card
      );
      let sec_bg = [
         plain_pal.secondary.fill.r,
         plain_pal.secondary.fill.g,
         plain_pal.secondary.fill.b,
      ];
      let sec_over = mix(look.card, sec_bg, plain_pal.secondary.fill.a as f32);
      assert!(
         contrast(
            seen(plain_pal.secondary.text, sec_over),
            luminance(sec_over)
         ) >= READABLE,
         "secondary.text on {:?}",
         look.card
      );

      for pic in &pictures {
         wear(look, Some((pic, &cfg)), [376, 164]);
         let skin = worn();
         let rendered = skin.picture.as_ref().expect("valid picture must render");
         let mut min_body = f32::MAX;
         let mut min_other = f32::MAX;
         let body_l = luminance([
            skin.palette.body.r,
            skin.palette.body.g,
            skin.palette.body.b,
         ]);
         let others = [
            skin.palette.title,
            skin.palette.muted,
            skin.palette.error,
            skin.palette.success,
            skin.palette.close,
         ]
         .map(|c| luminance([c.r, c.g, c.b]));
         for px in rendered.pixels.as_chunks::<4>().0 {
            let l = luminance([px[0], px[1], px[2]]);
            min_body = min_body.min(contrast(l, body_l));
            for ol in others {
               min_other = min_other.min(contrast(l, ol));
            }
         }
         assert!(
            min_body >= READABLE_ON_PICTURE - 0.1,
            "body on picture for {:?}: {min_body:.2}",
            look.card
         );
         assert!(
            min_other >= READABLE - 0.1,
            "secondary texts on picture for {:?}: {min_other:.2}",
            look.card
         );
         let worn = &skin.palette;
         for (name, color, fill, least) in [
            ("pill", worn.pill.text, worn.pill.fill, READABLE),
            ("new", worn.pill_new.text, worn.pill_new.fill, READABLE),
            (
               "warning",
               worn.pill_warning.text,
               worn.pill_warning.fill,
               READABLE,
            ),
            (
               "success",
               worn.pill_success.text,
               worn.pill_success.fill,
               READABLE,
            ),
            (
               "second button",
               worn.secondary.text,
               worn.secondary.fill,
               READABLE,
            ),
            ("icon", worn.medal.text, worn.medal.fill, RECOGNIZABLE),
            (
               "icon of an error",
               worn.medal_error.text,
               worn.medal_error.fill,
               RECOGNIZABLE,
            ),
         ] {
            let tint = [fill.r, fill.g, fill.b];
            let found = rendered
               .pixels
               .as_chunks::<4>()
               .0
               .iter()
               .map(|&[r, g, b, _]| {
                  let behind = mix([r, g, b], tint, fill.a as f32);
                  contrast(seen(color, behind), luminance(behind))
               })
               .fold(f32::MAX, f32::min);
            assert!(
               found >= least - 0.15,
               "{name} on picture for {:?}: {found:.2}",
               look.card
            );
         }
      }
   }
   // Direct polarity regression around the L=0.18 crossover:
   // dark card with L=0.176 text must darken white background (not bleach it),
   // light card with L=0.181 text must lighten black background (not crush it).
   let dark_bg = behind_text(WHITE, 0.176, true);
   assert!(
      luminance(dark_bg) < 0.05,
      "dark card behind_text bleached white to {dark_bg:?}"
   );
   let light_bg = behind_text(BLACK, 0.181, false);
   assert!(
      luminance(light_bg) > 0.90,
      "light card behind_text crushed black to {light_bg:?}"
   );

   // Restore plain default skin.
   wear(&DISCORD, None, [752, 328]);
}

#[test]
fn broken_wallpaper_and_zero_size_preserve_plain_palette() {
   let _serial = SKIN_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let cfg = BackdropConfig::default();
   let plain_pal = palette(&DISCORD);
   let broken_images = [
      DecodedImage {
         width:  0,
         height: 0,
         rgba:   Vec::new(),
      },
      DecodedImage {
         width:  10,
         height: 0,
         rgba:   Vec::new(),
      },
      DecodedImage {
         width:  0,
         height: 10,
         rgba:   Vec::new(),
      },
      DecodedImage {
         width:  16,
         height: 16,
         rgba:   vec![128; 10],
      },
      DecodedImage {
         width:  4,
         height: 4,
         rgba:   vec![128; 4 * 4 * 4 + 12],
      },
   ];
   for bad in &broken_images {
      wear(&DISCORD, Some((bad, &cfg)), [376, 164]);
      let skin = worn();
      assert!(skin.picture.is_none(), "broken {bad:?} must yield None");
      assert_eq!(
         skin.palette, plain_pal,
         "failed picture must not mutate plain-card palette"
      );
   }
   let valid = wallpaper();
   for bad_size in [[0, 164], [376, 0], [0, 0]] {
      wear(&DISCORD, Some((&valid, &cfg)), bad_size);
      let skin = worn();
      assert!(skin.picture.is_none());
      assert_eq!(skin.palette, plain_pal);
   }
   // Non-finite dim and blur do not panic and still produce a valid picture.
   let nan_cfg = BackdropConfig {
      dim: f32::NAN,
      blur: f32::NAN,
      ..BackdropConfig::default()
   };
   wear(&DISCORD, Some((&valid, &nan_cfg)), [188, 82]);
   let skin = worn();
   assert!(skin.picture.is_some());
   wear(&DISCORD, None, [752, 328]);
}

#[test]
fn concurrent_wallpaper_swap_and_skin_reads_stay_consistent() {
   let _serial = SKIN_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let img_a = Arc::new(DecodedImage {
      width:  64,
      height: 64,
      rgba:   [20, 40, 220, 255].repeat(64 * 64),
   });
   let img_b = Arc::new(DecodedImage {
      width:  64,
      height: 64,
      rgba:   [220, 40, 20, 255].repeat(64 * 64),
   });
   let broken = Arc::new(DecodedImage {
      width:  64,
      height: 64,
      rgba:   vec![1, 2, 3],
   });
   let cfg = BackdropConfig::default();

   let mut handles = Vec::new();
   for t in 0..4usize {
      let a = Arc::clone(&img_a);
      let b = Arc::clone(&img_b);
      let brk = Arc::clone(&broken);
      let cfg = cfg.clone();
      handles.push(std::thread::spawn(move || {
         for i in 0..40usize {
            let look = &LOOKS[(t + i) % LOOKS.len()];
            match (t + i) % 4 {
               0 => wear(look, Some((&a, &cfg)), [188, 82]),
               1 => wear(look, Some((&b, &cfg)), [188, 82]),
               2 => wear(look, None, [188, 82]),
               _ => wear(look, Some((&brk, &cfg)), [188, 82]),
            }
            let snap = worn();
            if let Some(ref pic) = snap.picture {
               assert_eq!(pic.pixels.len(), pic.width * 82 * 4);
            }
         }
      }));
   }
   for h in handles {
      h.join().unwrap();
   }
   wear(&DISCORD, None, [752, 328]);
}
