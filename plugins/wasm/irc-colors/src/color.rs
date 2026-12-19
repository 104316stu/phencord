//! Deterministic FNV-1a + HSL color helpers for `IrcColors`.

#![forbid(unsafe_code)]

/// Opaque sRGB color (`0..=255` per channel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Converts to `0xRRGGBBAA` with full opacity (`0xFF`).
    pub const fn to_rgba_u32(self) -> u32 {
        ((self.r as u32) << 24)
            | ((self.g as u32) << 16)
            | ((self.b as u32) << 8)
            | 0xFF
    }
}

/// Converts HSL (`h` in `0..360`, `s`/`l` in `0..=100`) into opaque sRGB [`RgbColor`].
pub fn hsl_to_color(h: f64, s: f64, l: f64) -> RgbColor {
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
    RgbColor::new(
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

/// Generates a deterministic IRC-style color from `user_id` and `seed` using FNV-1a 64-bit hashing.
pub fn deterministic_irc_color(
    user_id: &str,
    seed: &str,
    saturation: f64,
    lightness: f64,
) -> RgbColor {
    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    for b in user_id
        .bytes()
        .chain(b":".iter().copied())
        .chain(seed.bytes())
    {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01B3);
    }
    let hue = (hash % 360) as f64;
    hsl_to_color(hue, saturation, lightness)
}
