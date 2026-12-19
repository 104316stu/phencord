//! Pure-Rust color representation, hex/HSL conversion, and WCAG contrast helpers for `ClientTheme`.

pub const DEFAULT_CLIENT_THEME_HEX: &str = "313338";

/// Simple RGBA color with byte channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

    /// Formats `#rrggbb` when opaque and `#rrggbbaa` otherwise (matches `phencord_themes::Color::to_hex`).
    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }

    /// Formats `#rrggbbaa` for WIT `ThemeToken.rgba_hex`.
    pub fn to_rgba_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
    }
}

/// Parses `#RGB`, `#RRGGBB`, `RRGGBB`, or `#RRGGBBAA`, rejecting non-hex input before slicing.
pub fn safe_parse_hex_color(input: &str) -> Option<Color> {
    let s = input.trim().trim_start_matches('#');
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match s.len() {
        3 => {
            let r = u8::from_str_radix(&s[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&s[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&s[2..3], 16).ok()? * 17;
            Some(Color::rgba(r, g, b, 255))
        }
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            Some(Color::rgba(r, g, b, 255))
        }
        8 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            let a = u8::from_str_radix(&s[6..8], 16).ok()?;
            Some(Color::rgba(r, g, b, a))
        }
        _ => None,
    }
}

/// Converts HSL (`h` in `0..360`, `s`/`l` in `0..=100`) into opaque RGB [`Color`].
pub fn hsl_to_color(h: f64, s: f64, l: f64) -> Color {
    let h = h.rem_euclid(360.0);
    let s = (s / 100.0).clamp(0.0, 1.0);
    let l = (l / 100.0).clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    Color::rgba(
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        255,
    )
}

/// Converts an opaque sRGB [`Color`] into `(hue_deg 0..360, sat_pct 0..=100, light_pct 0..=100)`.
pub fn rgb_to_hsl(color: Color) -> (f64, f64, f64) {
    let r = f64::from(color.r) / 255.0;
    let g = f64::from(color.g) / 255.0;
    let b = f64::from(color.b) / 255.0;

    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;

    if d <= 1.0e-9 {
        return (0.0, 0.0, l * 100.0);
    }

    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };

    let h_raw = if (max - r).abs() <= 1.0e-9 {
        ((g - b) / d) + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() <= 1.0e-9 {
        ((b - r) / d) + 2.0
    } else {
        ((r - g) / d) + 4.0
    };

    ((h_raw * 60.0).rem_euclid(360.0), s * 100.0, l * 100.0)
}

/// Linearly interpolates two RGBA colors by `t` in `0.0..=1.0`.
pub fn blend_colors(a: Color, b: Color, t: f64) -> Color {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let mix = |ca: u8, cb: u8| -> u8 {
        (f64::from(ca) * inv + f64::from(cb) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color::rgba(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), mix(a.a, b.a))
}

pub(crate) fn shift_surface(h: f64, s: f64, base_l: f64, delta_l: f64, sat_scale: f64) -> Color {
    hsl_to_color(
        h,
        (s * sat_scale).clamp(0.0, 100.0),
        (base_l + delta_l).clamp(2.0, 96.0),
    )
}

fn relative_luminance(c: Color) -> f64 {
    let lin = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.040_45 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG contrast ratio of two opaque colours, `1.0..=21.0`.
pub(crate) fn contrast_ratio(a: Color, b: Color) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// `true` when dark text reads better on `bg` than light text.
pub(crate) fn wants_dark_text(bg: Color) -> bool {
    let black = Color::rgba(0, 0, 0, 255);
    let white = Color::rgba(255, 255, 255, 255);
    contrast_ratio(black, bg) > contrast_ratio(white, bg)
}

/// Moves lightness of `(h, s, l)` towards black or white until `min_ratio` holds on all `bgs`.
pub(crate) fn readable_on(
    bgs: &[Color],
    dark: bool,
    h: f64,
    s: f64,
    l: f64,
    min_ratio: f64,
) -> Color {
    let step = if dark { -2.0 } else { 2.0 };
    let mut l = l.clamp(0.0, 100.0);
    loop {
        let c = hsl_to_color(h, s, l);
        let readable = bgs.iter().all(|&bg| contrast_ratio(c, bg) >= min_ratio);
        if readable || l <= 0.0 || l >= 100.0 {
            return c;
        }
        l = (l + step).clamp(0.0, 100.0);
    }
}
