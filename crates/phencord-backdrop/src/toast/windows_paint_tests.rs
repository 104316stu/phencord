//! Offscreen Win32 GDI rendering tests for the Windows update/holiday card
//! (never creates or opens a window).

use std::{
   path::Path,
   ptr,
};

use phencord_common::BackdropConfig;

use super::{
   super::{
      Look,
      PromptHeaderMeta,
      PromptProgress,
      PromptTone,
      layout::{
         PROMPT_HEIGHT,
         PROMPT_WIDTH,
         PromptHit,
         TOAST_HEIGHT,
         TOAST_WIDTH,
      },
      skin,
      win_card::{
         self,
         WinRenderMode,
      },
   },
   Canvas,
   CreateCompatibleDC,
   DeleteDC,
   DeleteObject,
   SelectObject,
   create_dib_from_bgra,
   draw_text,
   width_of,
};
use crate::{
   picture::{
      DecodedImage,
      load_picture,
   },
   windows::win32::read_dib_bgra,
};

const DISCORD: Look = Look {
   card:      [0x24, 0x24, 0x29],
   strong:    [0xF2, 0xF3, 0xF5],
   text:      [0xDB, 0xDE, 0xE1],
   muted:     [0x94, 0x9B, 0xA4],
   accent:    [0x58, 0x65, 0xF2],
   on_accent: [0xFF, 0xFF, 0xFF],
};

const NEW_YEAR_DARK: Look = Look {
   card:      [0x0E, 0x2E, 0x37],
   strong:    [0xFC, 0xF7, 0xEC],
   text:      [0xE6, 0xE0, 0xD3],
   muted:     [0xA9, 0xB8, 0xB5],
   accent:    [0xF2, 0xB8, 0x4B],
   on_accent: [0x11, 0x12, 0x14],
};

const NEW_YEAR_LIGHT: Look = Look {
   card:      [0xF7, 0xFA, 0xFB],
   strong:    [0x0C, 0x23, 0x2B],
   text:      [0x24, 0x3F, 0x48],
   muted:     [0x46, 0x5E, 0x67],
   accent:    [0xBD, 0x35, 0x2A],
   on_accent: [0xFF, 0xFF, 0xFF],
};

fn render_offscreen_rgba(
   look: &Look,
   wallpaper: Option<&DecodedImage>,
   mode: &WinRenderMode,
   [logical_w, logical_h]: [f64; 2],
   scale: f64,
   has_border: bool,
) -> (u32, u32, Vec<u8>) {
   let width = (logical_w * scale).round() as usize;
   let height = (logical_h * scale).round() as usize;
   let config = BackdropConfig {
      dim: 0.0,
      blur: 0.0,
      ..BackdropConfig::default()
   };
   skin::wear(look, wallpaper.map(|pic| (pic, &config)), [width, height]);
   let worn = skin::worn();
   let mut pixels = vec![0u8; width * height * 4];

   // SAFETY: Creates an offscreen memory DC compatible with the screen (no
   // window), measures and paints ClearType text onto our own DIB section, and
   // releases every GDI handle before returning.
   let mut bgra = unsafe {
      let memory = CreateCompatibleDC(ptr::null_mut());
      assert!(!memory.is_null(), "CreateCompatibleDC(null) failed");
      let texts = win_card::draw(
         &mut Canvas::new(&mut pixels, width, scale),
         &worn,
         mode,
         [width as f64 / scale, height as f64 / scale],
         has_border,
         &|text, font| width_of(memory, text, font, scale),
      );
      let bitmap = create_dib_from_bgra(&pixels, width as u32, height as u32);
      assert!(!bitmap.is_null(), "create_dib_from_bgra failed");
      let old = SelectObject(memory, bitmap);
      for text in &texts {
         draw_text(memory, text, worn.palette.card, scale);
      }
      SelectObject(memory, old);
      DeleteDC(memory);
      let out = read_dib_bgra(bitmap, width, height).expect("read_dib_bgra failed");
      DeleteObject(bitmap);
      out
   };

   for px in bgra.chunks_mut(4) {
      px.swap(0, 2);
      px[3] = 255;
   }
   (width as u32, height as u32, bgra)
}

fn update_prompt() -> WinRenderMode {
   WinRenderMode::Prompt {
      tone:               PromptTone::Update,
      title:              "Phencord Update Available".to_owned(),
      header_meta:        PromptHeaderMeta::VersionTransition {
         current: "v0.3.8".to_owned(),
         target:  "v0.3.9 · Beta".to_owned(),
      },
      body:
         "Download the verified update in place and restart Discord automatically.".to_owned(),
      primary_label:      "Update & Restart".to_owned(),
      secondary_label:    Some("Later".to_owned()),
      single_button:      false,
      show_close:         true,
      progress:           PromptProgress::Hidden,
      is_busy:            false,
      is_error:           false,
      is_complete:        false,
      hover:              PromptHit::None,
      displayed_progress: 0.0,
      shimmer_pos:        0.0,
      icon_bob_px:        0.0,
      medallion_pulse:    0.0,
   }
}

fn holiday_prompt() -> WinRenderMode {
   WinRenderMode::Prompt {
      tone:               PromptTone::Holiday,
      title:              "Happy New Year!".to_owned(),
      header_meta:        PromptHeaderMeta::StatusBadges {
         subject: "New Year theme".to_owned(),
         status:  "Put on for you".to_owned(),
      },
      body:               "Discord got a knitted sweater, and it is snowing. Your mouse sweeps \
                           the snow away. Keep it on until January 25?"
         .to_owned(),
      primary_label:      "Keep It On".to_owned(),
      secondary_label:    Some("Take It Off".to_owned()),
      single_button:      false,
      show_close:         true,
      progress:           PromptProgress::Hidden,
      is_busy:            false,
      is_error:           false,
      is_complete:        false,
      hover:              PromptHit::None,
      displayed_progress: 0.0,
      shimmer_pos:        0.0,
      icon_bob_px:        0.0,
      medallion_pulse:    0.0,
   }
}

fn progress_prompt() -> WinRenderMode {
   WinRenderMode::Prompt {
      tone:               PromptTone::Update,
      title:              "Updating Phencord".to_owned(),
      header_meta:        PromptHeaderMeta::VersionTransition {
         current: "v0.3.8".to_owned(),
         target:  "v0.3.9 · Beta".to_owned(),
      },
      body:               "Downloading verified update...".to_owned(),
      primary_label:      "Updating...".to_owned(),
      secondary_label:    Some("Later".to_owned()),
      single_button:      false,
      show_close:         true,
      progress:           PromptProgress::Determinate {
         fraction: 0.65,
         meta:     Some("65% · 4.2 / 6.5 MB".to_owned()),
      },
      is_busy:            true,
      is_error:           false,
      is_complete:        false,
      hover:              PromptHit::None,
      displayed_progress: 0.65,
      shimmer_pos:        0.42,
      icon_bob_px:        0.0,
      medallion_pulse:    0.5,
   }
}

fn plain_toast() -> WinRenderMode {
   WinRenderMode::Plain {
      title: "Phencord".to_owned(),
      body:  "Theme reloaded with 24 overrides and custom wallpaper.".to_owned(),
   }
}

fn long_warning_prompt() -> WinRenderMode {
   WinRenderMode::Prompt {
      tone:               PromptTone::Warning,
      title:              "New Discord Build Out".to_owned(),
      header_meta:        PromptHeaderMeta::StatusBadges {
         subject: "Phoenix 2.0.102043".to_owned(),
         status:  "Wait for patch".to_owned(),
      },
      body:               "Discord 2.0.102043 is available, but no Phencord patch supports it \
                           yet. Hold off updating Discord."
         .to_owned(),
      primary_label:      "Check Again".to_owned(),
      secondary_label:    Some("Got it".to_owned()),
      single_button:      false,
      show_close:         true,
      progress:           PromptProgress::Hidden,
      is_busy:            false,
      is_error:           false,
      is_complete:        false,
      hover:              PromptHit::None,
      displayed_progress: 0.0,
      shimmer_pos:        0.0,
      icon_bob_px:        0.0,
      medallion_pulse:    0.0,
   }
}

#[test]
fn offscreen_gdi_renders_text_and_shapes_without_a_window() {
   for scale in [1.0, 1.5] {
      let (w, h, rgba) = render_offscreen_rgba(
         &DISCORD,
         None,
         &update_prompt(),
         [PROMPT_WIDTH, PROMPT_HEIGHT],
         scale,
         false,
      );
      assert_eq!(w, (PROMPT_WIDTH * scale).round() as u32);
      assert_eq!(h, (PROMPT_HEIGHT * scale).round() as u32);
      assert_eq!(rgba.len(), (w * h * 4) as usize);
      let rgba = rgba.as_slice();
      // Title area contains bright white text pixels drawn by GDI.
      let bright_in_title = (13..32)
         .flat_map(|ly| {
            let py = (f64::from(ly) * scale) as usize;
            (58..260).map(move |lx| {
               let px = (f64::from(lx) * scale) as usize;
               let o = (py * w as usize + px) * 4;
               rgba[o] > 180 && rgba[o + 1] > 180 && rgba[o + 2] > 180
            })
         })
         .filter(|&lit| lit)
         .count();
      assert!(
         bright_in_title > 80,
         "expected GDI title glyphs at scale {scale}, found {bright_in_title}"
      );
   }
}

/// `TOAST_DIR=/tmp cargo test -p phencord-backdrop draw_win_cards -- --ignored`
#[test]
#[ignore = "writes pictures to look at"]
fn draw_win_cards() {
   let out_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
      .join("../..")
      .join("themes");
   let dir = std::env::var("TOAST_DIR").expect("TOAST_DIR");
   let dir = Path::new(&dir);
   std::fs::create_dir_all(dir).expect("mkdir TOAST_DIR");

   let ny_dark_wp = load_picture(&out_dir.join("backgrounds/new-year.webp")).expect("ny dark wp");
   let ny_light_wp =
      load_picture(&out_dir.join("decorations/new-year/light.webp")).expect("ny light wp");

   let save = |name: &str, w: u32, h: u32, rgba: Vec<u8>| {
      image::RgbaImage::from_raw(w, h, rgba)
         .expect("rgba size")
         .save(dir.join(name))
         .expect("save png");
   };

   struct CardCase<'a> {
      stem:      &'a str,
      look:      &'a Look,
      wallpaper: Option<&'a DecodedImage>,
      mode:      WinRenderMode,
      size:      [f64; 2],
   }

   let cases = [
      CardCase {
         stem:      "toast-discord",
         look:      &DISCORD,
         wallpaper: None,
         mode:      update_prompt(),
         size:      [PROMPT_WIDTH, PROMPT_HEIGHT],
      },
      CardCase {
         stem:      "toast-new-year-dark",
         look:      &NEW_YEAR_DARK,
         wallpaper: Some(&ny_dark_wp),
         mode:      holiday_prompt(),
         size:      [PROMPT_WIDTH, PROMPT_HEIGHT],
      },
      CardCase {
         stem:      "toast-new-year-light",
         look:      &NEW_YEAR_LIGHT,
         wallpaper: Some(&ny_light_wp),
         mode:      holiday_prompt(),
         size:      [PROMPT_WIDTH, PROMPT_HEIGHT],
      },
      CardCase {
         stem:      "toast-discord-progress",
         look:      &DISCORD,
         wallpaper: None,
         mode:      progress_prompt(),
         size:      [PROMPT_WIDTH, PROMPT_HEIGHT],
      },
      CardCase {
         stem:      "toast-new-year-dark-update",
         look:      &NEW_YEAR_DARK,
         wallpaper: Some(&ny_dark_wp),
         mode:      update_prompt(),
         size:      [PROMPT_WIDTH, PROMPT_HEIGHT],
      },
      CardCase {
         stem:      "toast-new-year-light-update",
         look:      &NEW_YEAR_LIGHT,
         wallpaper: Some(&ny_light_wp),
         mode:      update_prompt(),
         size:      [PROMPT_WIDTH, PROMPT_HEIGHT],
      },
      CardCase {
         stem:      "toast-discord-warning",
         look:      &DISCORD,
         wallpaper: None,
         mode:      long_warning_prompt(),
         size:      [PROMPT_WIDTH, PROMPT_HEIGHT],
      },
      CardCase {
         stem:      "toast-discord-plain",
         look:      &DISCORD,
         wallpaper: None,
         mode:      plain_toast(),
         size:      [TOAST_WIDTH, TOAST_HEIGHT],
      },
   ];

   for case in &cases {
      for (tag, scale) in [("1x", 1.0), ("1.5x", 1.5)] {
         let (w, h, rgba) = render_offscreen_rgba(
            case.look,
            case.wallpaper,
            &case.mode,
            case.size,
            scale,
            false,
         );
         save(&format!("{}-{tag}.png", case.stem), w, h, rgba);
      }
   }
}
