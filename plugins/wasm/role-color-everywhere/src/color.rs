//! HSL saturation scaling for `RoleColorEverywhere`.

#![forbid(unsafe_code)]

/// Scales the HSL saturation of an RGB color (`0x00RRGGBB`) by `saturation_pct` (`0..=100`).
pub fn apply_saturation(rgb: u32, saturation_pct: f64) -> u32 {
    let pct = if saturation_pct.is_finite() {
        saturation_pct.clamp(0.0, 100.0) / 100.0
    } else {
        0.3
    };
    let r = ((rgb >> 16) & 0xFF) as f64 / 255.0;
    let g = ((rgb >> 8) & 0xFF) as f64 / 255.0;
    let b = (rgb & 0xFF) as f64 / 255.0;

    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d <= f64::EPSILON {
        return rgb & 0x00FF_FFFF;
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if (max - r).abs() <= f64::EPSILON {
        ((g - b) / d + if g < b { 6.0 } else { 0.0 }) / 6.0
    } else if (max - g).abs() <= f64::EPSILON {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };

    let scaled_s = (s * pct).clamp(0.0, 1.0);
    let q = if l < 0.5 {
        l * (1.0 + scaled_s)
    } else {
        l + scaled_s - l * scaled_s
    };
    let p = 2.0 * l - q;
    let nr = (hue_to_rgb(p, q, h + 1.0 / 3.0) * 255.0).round().clamp(0.0, 255.0) as u32;
    let ng = (hue_to_rgb(p, q, h) * 255.0).round().clamp(0.0, 255.0) as u32;
    let nb = (hue_to_rgb(p, q, h - 1.0 / 3.0) * 255.0).round().clamp(0.0, 255.0) as u32;
    (nr << 16) | (ng << 8) | nb
}

fn hue_to_rgb(p: f64, q: f64, t_raw: f64) -> f64 {
    let mut t = t_raw;
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        return p + (q - p) * 6.0 * t;
    }
    if t < 0.5 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    p
}
