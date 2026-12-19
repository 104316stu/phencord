use serde::{
   Deserialize,
   Serialize,
};

/// Linear sRGB 8-bit RGBA color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color {
   pub r: u8,
   pub g: u8,
   pub b: u8,
   pub a: u8,
}

impl Color {
   pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
      Self { r, g, b, a }
   }

   pub const fn with_alpha(self, a: u8) -> Self {
      Self { a, ..self }
   }

   /// Packs color into Discord Phoenix's `u32` RGBA format (`0xRRGGBBAA`).
   pub const fn to_rgba_u32(self) -> u32 {
      ((self.r as u32) << 24) | ((self.g as u32) << 16) | ((self.b as u32) << 8) | (self.a as u32)
   }

   /// Packs color into little-endian ABGR (`0xAABBGGRR`, commonly used by GPU
   /// shaders).
   pub const fn to_abgr_u32(self) -> u32 {
      ((self.a as u32) << 24) | ((self.b as u32) << 16) | ((self.g as u32) << 8) | (self.r as u32)
   }

   pub fn to_hex(self) -> String {
      if self.a == 255 {
         format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
      } else {
         format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
      }
   }

   /// Converts sRGB RGBA into GPUI HSLA (`[h, s, l, a]` in `0.0..=1.0`).
   pub fn to_hsla_f32(self) -> [f32; 4] {
      let r = f32::from(self.r) / 255.0;
      let g = f32::from(self.g) / 255.0;
      let b = f32::from(self.b) / 255.0;
      let a = f32::from(self.a) / 255.0;
      let max = r.max(g).max(b);
      let min = r.min(g).min(b);
      let l = (max + min) * 0.5;
      let d = max - min;
      if d <= 1.0e-6 {
         return [0.0, 0.0, l, a];
      }
      let s = if l > 0.5 {
         d / (2.0 - max - min)
      } else {
         d / (max + min)
      };
      let h_raw = if (max - r).abs() <= 1.0e-6 {
         ((g - b) / d) + if g < b { 6.0 } else { 0.0 }
      } else if (max - g).abs() <= 1.0e-6 {
         ((b - r) / d) + 2.0
      } else {
         ((r - g) / d) + 4.0
      };
      let h = (h_raw / 6.0).rem_euclid(1.0);
      [h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0), a]
   }

   /// WCAG 2.1 relative luminance in `0.0..=1.0`.
   pub fn relative_luminance(self) -> f32 {
      let lin = |c: u8| {
         let s = f32::from(c) / 255.0;
         if s <= 0.03928 {
            s / 12.92
         } else {
            ((s + 0.055) / 1.055).powf(2.4)
         }
      };
      0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
   }

   /// WCAG contrast ratio in `1.0..=21.0`.
   pub fn contrast_ratio(self, other: Self) -> f32 {
      let l1 = self.relative_luminance();
      let l2 = other.relative_luminance();
      let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
      (hi + 0.05) / (lo + 0.05)
   }

   /// Returns `true` when this color reads as a light surface (luminance >
   /// `0.179`, the WCAG crossover point).
   pub fn is_light(self) -> bool {
      self.relative_luminance() > 0.179
   }

   /// Linear sRGB mix (`t = 0.0` returns `self`, `t = 1.0` returns `other`).
   pub fn mix(self, other: Self, t: f32) -> Self {
      let t = t.clamp(0.0, 1.0);
      let inv = 1.0 - t;
      Self::rgba(
         clamp_u8(f32::from(self.r) * inv + f32::from(other.r) * t),
         clamp_u8(f32::from(self.g) * inv + f32::from(other.g) * t),
         clamp_u8(f32::from(self.b) * inv + f32::from(other.b) * t),
         clamp_u8(f32::from(self.a) * inv + f32::from(other.a) * t),
      )
   }

   /// Shifts HSL lightness by `delta` (`-1.0..=1.0`), preserving hue,
   /// saturation, and alpha.
   pub fn shift_lightness(self, delta: f32) -> Self {
      let hsla = self.to_hsla_f32();
      let new_l = (hsla[2] + delta).clamp(0.0, 1.0);
      let (r, g, b) = hsl_to_rgb(hsla[0] * 360.0, hsla[1] * 100.0, new_l * 100.0);
      Self::rgba(r, g, b, self.a)
   }

   /// Picks whichever of `#ffffff` or `#111214` has higher WCAG contrast
   /// against `self`.
   pub fn contrasting_foreground(self) -> Self {
      let white = Self::rgba(255, 255, 255, 255);
      let dark = Self::rgba(0x11, 0x12, 0x14, 255);
      if self.contrast_ratio(white) >= self.contrast_ratio(dark) {
         white
      } else {
         dark
      }
   }
}

fn hex_nibble(b: u8) -> Option<u8> {
   match b {
      b'0'..=b'9' => Some(b - b'0'),
      b'a'..=b'f' => Some(10 + (b - b'a')),
      b'A'..=b'F' => Some(10 + (b - b'A')),
      _ => None,
   }
}

fn hex_byte(hi: u8, lo: u8) -> Option<u8> {
   Some((hex_nibble(hi)? << 4) | hex_nibble(lo)?)
}

fn clamp_u8(v: f32) -> u8 {
   v.round().clamp(0.0, 255.0) as u8
}

fn parse_alpha(tok: &str) -> Option<u8> {
   let t = tok.trim();
   if let Some(pct) = t.strip_suffix('%') {
      let v: f32 = pct.trim().parse().ok()?;
      if !v.is_finite() {
         return None;
      }
      Some(clamp_u8((v / 100.0) * 255.0))
   } else {
      let v: f32 = t.parse().ok()?;
      if !v.is_finite() {
         return None;
      }
      Some(clamp_u8(v * 255.0))
   }
}

fn parse_channel(tok: &str) -> Option<u8> {
   let t = tok.trim();
   if let Some(pct) = t.strip_suffix('%') {
      let v: f32 = pct.trim().parse().ok()?;
      if !v.is_finite() {
         return None;
      }
      Some(clamp_u8((v / 100.0) * 255.0))
   } else {
      let v: f32 = t.parse().ok()?;
      if !v.is_finite() {
         return None;
      }
      Some(clamp_u8(v))
   }
}

fn parse_angle_deg(tok: &str) -> Option<f32> {
   let t = tok.trim();
   let (raw, scale) = if let Some(s) = t.strip_suffix("deg") {
      (s, 1.0)
   } else if let Some(s) = t.strip_suffix("grad") {
      (s, 0.9)
   } else if let Some(s) = t.strip_suffix("rad") {
      (s, 180.0 / std::f32::consts::PI)
   } else if let Some(s) = t.strip_suffix("turn") {
      (s, 360.0)
   } else {
      (t, 1.0)
   };
   let v: f32 = raw.trim().parse().ok()?;
   if !v.is_finite() {
      return None;
   }
   Some(v * scale)
}

fn split_func_args(inner: &str) -> Option<(Vec<&str>, Option<&str>)> {
   if inner.contains(',') {
      if inner.contains('/') {
         return None;
      }
      let parts: Vec<&str> = inner
         .split(',')
         .map(str::trim)
         .filter(|x| !x.is_empty())
         .collect();
      return match parts.len() {
         3 => Some((parts, None)),
         4 => Some((parts[..3].to_vec(), Some(parts[3]))),
         _ => None,
      };
   }
   let (base, alpha) = match inner.split_once('/') {
      Some((lhs, rhs)) => {
         if rhs.contains('/') {
            return None;
         }
         (lhs, Some(rhs.trim()))
      },
      None => (inner, None),
   };
   let parts: Vec<&str> = base.split_whitespace().collect();
   if parts.len() != 3 {
      return None;
   }
   if let Some(a) = alpha {
      if a.is_empty() || a.split_whitespace().count() != 1 {
         return None;
      }
   }
   Some((parts, alpha))
}

fn hsl_to_rgb(h_deg: f32, s_pct: f32, l_pct: f32) -> (u8, u8, u8) {
   let h = ((h_deg % 360.0) + 360.0) % 360.0;
   let s = (s_pct / 100.0).clamp(0.0, 1.0);
   let l = (l_pct / 100.0).clamp(0.0, 1.0);
   let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
   let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
   let m = l - c / 2.0;
   let (r1, g1, b1) = match h as u32 {
      0..=59 => (c, x, 0.0),
      60..=119 => (x, c, 0.0),
      120..=179 => (0.0, c, x),
      180..=239 => (0.0, x, c),
      240..=299 => (x, 0.0, c),
      _ => (c, 0.0, x),
   };
   (
      clamp_u8((r1 + m) * 255.0),
      clamp_u8((g1 + m) * 255.0),
      clamp_u8((b1 + m) * 255.0),
   )
}

fn linear_to_srgb(v: f32) -> u8 {
   let c = v.clamp(0.0, 1.0);
   let s = if c <= 0.0031308 {
      12.92 * c
   } else {
      1.055 * c.powf(1.0 / 2.4) - 0.055
   };
   clamp_u8(s * 255.0)
}

fn oklch_to_rgb(l: f32, c: f32, h_deg: f32) -> (u8, u8, u8) {
   let rad = h_deg.to_radians();
   let a = c * rad.cos();
   let b = c * rad.sin();

   let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
   let m_ = l - 0.105_561_35 * a - 0.063_854_17 * b;
   let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;

   let l3 = l_ * l_ * l_;
   let m3 = m_ * m_ * m_;
   let s3 = s_ * s_ * s_;

   let r_lin = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
   let g_lin = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
   let b_lin = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
   (
      linear_to_srgb(r_lin),
      linear_to_srgb(g_lin),
      linear_to_srgb(b_lin),
   )
}

/// Parses CSS colors (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`,
/// `rgba()`, `hsl()`, `hsla()`, `oklch()`, `transparent`, `black`, `white`).
pub fn parse_css_color(input: &str) -> Option<Color> {
   let s = input.trim();
   if s.eq_ignore_ascii_case("transparent") {
      return Some(Color::rgba(0, 0, 0, 0));
   }
   if s.eq_ignore_ascii_case("black") {
      return Some(Color::rgba(0, 0, 0, 255));
   }
   if s.eq_ignore_ascii_case("white") {
      return Some(Color::rgba(255, 255, 255, 255));
   }

   if let Some(hex) = s.strip_prefix('#') {
      let b = hex.as_bytes();
      return match b.len() {
         3 => {
            let r = hex_nibble(b[0])? * 17;
            let g = hex_nibble(b[1])? * 17;
            let bl = hex_nibble(b[2])? * 17;
            Some(Color::rgba(r, g, bl, 255))
         },
         4 => {
            let r = hex_nibble(b[0])? * 17;
            let g = hex_nibble(b[1])? * 17;
            let bl = hex_nibble(b[2])? * 17;
            let a = hex_nibble(b[3])? * 17;
            Some(Color::rgba(r, g, bl, a))
         },
         6 => {
            Some(Color::rgba(
               hex_byte(b[0], b[1])?,
               hex_byte(b[2], b[3])?,
               hex_byte(b[4], b[5])?,
               255,
            ))
         },
         8 => {
            Some(Color::rgba(
               hex_byte(b[0], b[1])?,
               hex_byte(b[2], b[3])?,
               hex_byte(b[4], b[5])?,
               hex_byte(b[6], b[7])?,
            ))
         },
         _ => None,
      };
   }

   let lower = s.to_ascii_lowercase();
   if let Some(inner) = lower
      .strip_prefix("rgba(")
      .or_else(|| lower.strip_prefix("rgb("))
      .and_then(|rest| rest.strip_suffix(')'))
   {
      let (parts, alpha) = split_func_args(inner)?;
      let r = parse_channel(parts[0])?;
      let g = parse_channel(parts[1])?;
      let b = parse_channel(parts[2])?;
      let a = match alpha {
         Some(tok) => parse_alpha(tok)?,
         None => 255,
      };
      return Some(Color::rgba(r, g, b, a));
   }

   if let Some(inner) = lower
      .strip_prefix("hsla(")
      .or_else(|| lower.strip_prefix("hsl("))
      .and_then(|rest| rest.strip_suffix(')'))
   {
      let (parts, alpha) = split_func_args(inner)?;
      let h = parse_angle_deg(parts[0])?;
      let sat: f32 = parts[1].strip_suffix('%')?.trim().parse().ok()?;
      let lum: f32 = parts[2].strip_suffix('%')?.trim().parse().ok()?;
      if !sat.is_finite() || !lum.is_finite() {
         return None;
      }
      let a = match alpha {
         Some(tok) => parse_alpha(tok)?,
         None => 255,
      };
      let (r, g, b) = hsl_to_rgb(h, sat, lum);
      return Some(Color::rgba(r, g, b, a));
   }

   if let Some(inner) = lower
      .strip_prefix("oklch(")
      .and_then(|rest| rest.strip_suffix(')'))
   {
      let (parts, alpha) = split_func_args(inner)?;
      let l = if let Some(pct) = parts[0].strip_suffix('%') {
         pct.trim().parse::<f32>().ok()? / 100.0
      } else {
         parts[0].trim().parse::<f32>().ok()?
      };
      let c = if let Some(pct) = parts[1].strip_suffix('%') {
         pct.trim().parse::<f32>().ok()? * 0.004
      } else {
         parts[1].trim().parse::<f32>().ok()?
      };
      let h = parse_angle_deg(parts[2])?;
      if !l.is_finite() || !c.is_finite() || c < 0.0 {
         return None;
      }
      let a = match alpha {
         Some(tok) => parse_alpha(tok)?,
         None => 255,
      };
      let (r, g, b) = oklch_to_rgb(l.clamp(0.0, 1.0), c, h);
      return Some(Color::rgba(r, g, b, a));
   }

   None
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn parses_hex_rgba_hsl_and_css4_syntaxes() {
      assert_eq!(
         parse_css_color("#7c5cff"),
         Some(Color::rgba(0x7C, 0x5C, 0xFF, 255))
      );
      assert_eq!(
         parse_css_color("#fff8"),
         Some(Color::rgba(255, 255, 255, 0x88))
      );
      assert_eq!(
         parse_css_color("rgba(18, 20, 28, 0.5)"),
         Some(Color::rgba(18, 20, 28, 128))
      );
      assert_eq!(
         parse_css_color("rgb(22 24 29 / 50%)"),
         Some(Color::rgba(22, 24, 29, 128))
      );
      assert_eq!(
         parse_css_color("hsl(240, 100%, 50%)"),
         Some(Color::rgba(0, 0, 255, 255))
      );
      assert_eq!(
         parse_css_color("hsl(0.5turn 100% 50% / 25%)"),
         Some(Color::rgba(0, 255, 255, 64))
      );
      assert_eq!(
         parse_css_color("hsl(100grad 50% 50%)"),
         parse_css_color("hsl(90deg 50% 50%)")
      );
      assert_eq!(
         parse_css_color("hsl(200grad 100% 50%)"),
         Some(Color::rgba(0, 255, 255, 255))
      );
      assert_eq!(
         parse_css_color("oklch(70% 0.1 100grad)"),
         parse_css_color("oklch(70% 0.1 90deg)")
      );
      assert_eq!(
         parse_css_color("hsl(3.1415927rad 100% 50%)"),
         Some(Color::rgba(0, 255, 255, 255))
      );
      let ok = parse_css_color("oklch(1 0 0)").expect("white oklch");
      assert_eq!(ok, Color::rgba(255, 255, 255, 255));
      assert_eq!(parse_css_color("rgb(10, 20, 30 / 0.5)"), None);
   }

   #[test]
   fn luminance_and_contrast_distinguish_dark_and_light() {
      let dark = Color::rgba(0x16, 0x18, 0x1D, 255);
      let light = Color::rgba(0xF2, 0xF3, 0xF5, 255);
      assert!(!dark.is_light());
      assert!(light.is_light());
      assert_eq!(
         dark.contrasting_foreground(),
         Color::rgba(255, 255, 255, 255)
      );
      assert_eq!(
         light.contrasting_foreground(),
         Color::rgba(0x11, 0x12, 0x14, 255)
      );
   }
}
