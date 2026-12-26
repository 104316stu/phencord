//! Makes a theme out of a picture: the surfaces take the tint of the whole
//! picture, the accent its most lively color.

use std::f32::consts::{
   PI,
   TAU,
};

use phencord_backdrop::DecodedImage;
use phencord_themes::color::parse_css_color;

const ENDINGS: [&str; 4] = [".png", ".jpg", ".jpeg", ".webp"];
/// The picture is looked at in this many places at most, in each direction.
const PLACES: u32 = 72;
const HUES: usize = 36;
/// Phencord's orange and teal, for pictures without colors.
const ORANGE: f32 = 0.95;
const TEAL: f32 = 3.45;

pub(super) fn is_picture(file: &str) -> bool {
   let lower = file.to_ascii_lowercase();
   !file.starts_with('.') && ENDINGS.iter().any(|ending| lower.ends_with(ending))
}

/// What a person would call the picture.
pub(super) fn name_of(file: &str) -> String {
   let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
   let words: Vec<&str> = stem
      .split(|c: char| c.is_control() || c.is_whitespace() || "-_*/\\\"".contains(c))
      .filter(|word| !word.is_empty())
      .collect();
   let mut name: String = words.join(" ").chars().take(40).collect();
   if let Some(first) = name.chars().next().filter(|c| c.is_ascii_lowercase()) {
      name.replace_range(..1, &first.to_ascii_uppercase().to_string());
   }
   if name.is_empty() {
      "My picture".to_owned()
   } else {
      name
   }
}

/// A file name that is safe inside of CSS and on every system.
pub(super) fn clean_file_name(file: &str) -> String {
   let (stem, ending) = file.rsplit_once('.').unwrap_or((file, "png"));
   let mut clean = String::new();
   for c in stem.chars().take(60) {
      if c.is_alphanumeric() || c == '_' {
         clean.push(c);
      } else if !clean.is_empty() && !clean.ends_with('-') {
         clean.push('-');
      }
   }
   let clean = clean.trim_end_matches('-');
   let ending: String = ending
      .chars()
      .filter(char::is_ascii_alphanumeric)
      .take(10)
      .collect();
   let ending = if ending.is_empty() {
      "png".to_owned()
   } else {
      ending.to_ascii_lowercase()
   };
   let clean = if clean.is_empty() { "picture" } else { clean };
   format!("{clean}.{ending}")
}

/// What the picture is like. Hues are angles in the OKLab plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tones {
   /// 0 black, 1 white.
   pub(super) brightness: f32,
   pub(super) tint:       f32,
   /// How strong the tint is on surfaces.
   pub(super) depth:      f32,
   pub(super) accent:     f32,
   pub(super) liveliness: f32,
   pub(super) link:       f32,
}

pub(super) fn tones(picture: &DecodedImage) -> Tones {
   let (width, height) = (picture.width.max(1), picture.height.max(1));
   let (step_x, step_y) = (width.div_ceil(PLACES), height.div_ceil(PLACES));
   let (mut count, mut light, mut sum) = (0.0_f32, 0.0_f32, [0.0_f32; 2]);
   let mut weight = [0.0_f32; HUES];
   let mut chroma = [0.0_f32; HUES];
   for y in (step_y / 2..height).step_by(step_y as usize) {
      for x in (step_x / 2..width).step_by(step_x as usize) {
         let at = (y as usize * width as usize + x as usize) * 4;
         let Some(&[r, g, b, _]) = picture.rgba.get(at..at + 4) else {
            continue;
         };
         let [l, a, b] = oklab([r, g, b]);
         let c = a.hypot(b);
         count += 1.0;
         light += l;
         sum = [sum[0] + a, sum[1] + b];
         if c > 0.02 {
            // Very dark and very bright places look less colorful than they
            // are.
            let seen = c.powf(1.5) * (1.0 - 1.3 * (l - 0.62).abs()).max(0.05);
            let bin = hue_bin(b.atan2(a));
            weight[bin] += seen;
            chroma[bin] += seen * c;
         }
      }
   }
   let count = count.max(1.0);
   let [a, b] = sum.map(|v| v / count);
   let tint = b.atan2(a);
   let near =
      |bins: &[f32; HUES], i: usize| bins[(i + HUES - 1) % HUES] + bins[i] + bins[(i + 1) % HUES];
   // The accent has to stand out from the surfaces, so another hue than theirs
   // wins over the same one.
   let best = |score: &dyn Fn(f32) -> f32| {
      (0..HUES)
         .map(|i| (i, near(&weight, i) * score(hue_of(i))))
         .filter(|&(_, points)| points > 0.0)
         .max_by(|a, b| a.1.total_cmp(&b.1))
         .map(|(i, _)| i)
   };
   let accent = best(&|hue| 0.5 + 0.5 * apart(hue, tint) / PI);
   let Some(accent) = accent.filter(|&i| near(&weight, i) / count > 0.0004) else {
      return Tones {
         brightness: light / count,
         tint,
         depth: (a.hypot(b) * 0.35).min(0.012),
         accent: ORANGE,
         liveliness: 0.10,
         link: TEAL,
      };
   };
   let hue = hue_of(accent);
   let link = best(&|other| if apart(other, hue) > 0.7 { 1.0 } else { 0.0 });
   Tones {
      brightness: light / count,
      tint,
      depth: (a.hypot(b) * 0.45).clamp(0.006, 0.030),
      accent: hue,
      liveliness: (near(&chroma, accent) / near(&weight, accent) * 1.1).clamp(0.08, 0.15),
      link: link.map_or(tint, hue_of),
   }
}

fn hue_bin(hue: f32) -> usize {
   ((hue.rem_euclid(TAU) / TAU * HUES as f32) as usize).min(HUES - 1)
}

fn hue_of(bin: usize) -> f32 {
   (bin as f32 + 0.5) / HUES as f32 * TAU
}

/// Angle between two hues, 0 to pi.
fn apart(a: f32, b: f32) -> f32 {
   let d = (a - b).rem_euclid(TAU);
   d.min(TAU - d)
}

fn oklab(rgb: [u8; 3]) -> [f32; 3] {
   let [r, g, b] = rgb.map(|v| {
      let v = f32::from(v) / 255.0;
      if v <= 0.040_45 {
         v / 12.92
      } else {
         ((v + 0.055) / 1.055).powf(2.4)
      }
   });
   let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_99 * b).cbrt();
   let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
   let s = (0.088_302_46 * r + 0.281_718_84 * g + 0.629_978_7 * b).cbrt();
   [
      0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_05 * s,
      1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
      0.025_904_04 * l + 0.782_771_77 * m - 0.808_675_77 * s,
   ]
}

/// Text of the theme for the picture `file` in the backgrounds folder.
pub(super) fn theme(file: &str, picture: &DecodedImage) -> String {
   let tones = tones(picture);
   let name = name_of(file);
   // A bright picture gets a shade in dark mode, or white text would drown in
   // it.
   let dim = ((tones.brightness - 0.42) * 0.95).clamp(0.05, 0.5);
   let dark = mode(".theme-dark", &tones, &DARK, 0.72, dim);
   let light = mode(
      ".theme-light",
      &tones,
      &LIGHT,
      if tones.brightness > 0.7 { 0.68 } else { 0.84 },
      0.0,
   );
   format!(
      "/**\n * @name {name}\n * @description Made from your picture\n * @author you\n * @version \
       1.0.0\n */\n:root {{\n  --phencord-bg-image: \"backgrounds/{file}\";\n  \
       --phencord-bg-fit: \"cover\";\n  --phencord-bg-blur: 0;\n}}\n\n{dark}\n{light}"
   )
}

/// Lightness of everything in one mode, surfaces from the back to the front.
struct Lights {
   surfaces: [f32; 4],
   /// How much of the tint the surfaces take.
   tint:     f32,
   texts:    [f32; 4],
   icons:    f32,
   accent:   f32,
   link:     (f32, f32),
   overlay:  (f32, f32),
}

const DARK: Lights = Lights {
   surfaces: [0.155, 0.188, 0.232, 0.250],
   tint:     1.0,
   texts:    [0.970, 0.885, 0.725, 0.50],
   icons:    0.80,
   accent:   0.79,
   link:     (0.82, 0.085),
   overlay:  (0.86, 0.05),
};
const LIGHT: Lights = Lights {
   surfaces: [0.910, 0.958, 0.985, 1.0],
   tint:     0.45,
   texts:    [0.230, 0.335, 0.465, 0.72],
   icons:    0.42,
   accent:   0.53,
   link:     (0.46, 0.115),
   overlay:  (0.30, 0.06),
};

fn mode(selector: &str, tones: &Tones, lights: &Lights, opacity: f32, dim: f32) -> String {
   let surface = |l: f32| hex(l, tones.depth * lights.tint, tones.tint);
   let text = |l: f32, share: f32| hex(l, 0.004 + tones.depth * share, tones.tint);
   let [window, chat, message, floating] = lights.surfaces.map(surface);
   let [strong, normal, muted, faint] = lights.texts;
   let accent = hex(lights.accent, tones.liveliness, tones.accent);
   let (l, c) = lights.overlay;
   let over = rgb(l, c, tones.tint);
   format!(
      "{selector} {{\n  --background-tertiary: {window};\n  --background-secondary: {chat};\n  \
       --background-primary: {message};\n  --background-floating: {floating};\n  \
       --background-modifier-hover: rgba({over}, 0.09);\n  --background-modifier-selected: \
       rgba({over}, 0.17);\n  --ui-border-color: rgba({over}, 0.13);\n\n  --text-1: {};\n  \
       --text-2: {};\n  --text-3: {};\n  --text-4: {};\n  --interactive-normal: {};\n  \
       --interactive-hover: {};\n\n  --accent: {accent};\n  --text-link: {};\n  --text-brand: \
       {accent};\n\n  --phencord-bg-opacity: {opacity:.2};\n  --phencord-bg-dim: {dim:.2};\n}}\n",
      text(strong, 0.15),
      text(normal, 0.4),
      text(muted, 0.8),
      text(faint, 0.9),
      text(lights.icons, 0.6),
      text(strong, 0.15),
      hex(lights.link.0, lights.link.1, tones.link),
   )
}

fn color(l: f32, c: f32, hue: f32) -> [u8; 3] {
   let hue = hue.to_degrees().rem_euclid(360.0);
   parse_css_color(&format!("oklch({l:.4} {c:.4} {hue:.1})"))
      .map_or([0x80; 3], |color| [color.r, color.g, color.b])
}

fn hex(l: f32, c: f32, hue: f32) -> String {
   let [r, g, b] = color(l, c, hue);
   format!("#{r:02x}{g:02x}{b:02x}")
}

fn rgb(l: f32, c: f32, hue: f32) -> String {
   let [r, g, b] = color(l, c, hue);
   format!("{r}, {g}, {b}")
}
