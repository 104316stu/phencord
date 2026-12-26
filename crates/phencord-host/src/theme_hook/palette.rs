//! Live Discord `ManaTheme` palette snapshot for native GPUI widgets & modals.

use std::sync::{
   OnceLock,
   atomic::{
      AtomicU32,
      AtomicU64,
      AtomicUsize,
      Ordering,
   },
};

use phencord_themes::{
   Color,
   ThemeEngine,
   ThemeMode,
};

use super::{
   MAX_SEM_BYTES,
   SEM_BYTES,
};

pub type Hsla = [f32; 4];

/// Resolved GPUI HSLA colors matching Discord's currently active theme
/// (Onyx, Dark, Ash, Light, Nitro Client Themes, or custom `.theme.css`).
#[derive(Clone, Copy, Debug)]
pub struct LivePalette {
   pub text_primary:     Hsla,
   pub text_strong:      Hsla,
   pub text_muted:       Hsla,
   pub text_link:        Hsla,
   pub text_error:       Hsla,
   pub card_bg:          Hsla,
   pub card_bg_subtle:   Hsla,
   pub input_bg:         Hsla,
   pub modal_bg:         Hsla,
   pub scrim_bg:         Hsla,
   pub card_border:      Hsla,
   pub modal_border:     Hsla,
   pub divider:          Hsla,
   pub warn_bg:          Hsla,
   pub warn_border:      Hsla,
   /// Of a voice call that is connected.
   pub text_voice:       Hsla,
   /// Of a text field.
   pub input_border:     Hsla,
   /// What an empty text field says.
   pub input_hint:       Hsla,
   /// Of tabs, rows and menu items to choose from.
   pub item_text:        Hsla,
   pub item_text_hover:  Hsla,
   pub item_text_active: Hsla,
   pub item_bg_hover:    Hsla,
   pub item_bg_active:   Hsla,
   /// Behind a picture shown large.
   pub lightbox:         Hsla,
   pub icon:             Hsla,
   pub icon_hover:       Hsla,
   /// Of the dots for people who are online, and offline.
   pub online:           Hsla,
   pub offline:          Hsla,
   pub accent:           Hsla,
   /// Text and icons on `accent`.
   pub on_accent:        Hsla,
}

impl Default for LivePalette {
   fn default() -> Self {
      // Neutral dark Onyx fallback used only before the first `active_theme`
      // observation.
      Self {
         text_primary:     [0.0, 0.0, 0.94, 1.0],
         text_strong:      [0.0, 0.0, 0.98, 1.0],
         text_muted:       [0.0, 0.0, 0.65, 1.0],
         text_link:        [0.585, 0.88, 0.64, 1.0],
         text_error:       [0.0, 0.82, 0.66, 1.0],
         card_bg:          [0.0, 0.0, 0.07, 1.0],
         card_bg_subtle:   [0.0, 0.0, 0.04, 1.0],
         input_bg:         [0.0, 0.0, 0.03, 1.0],
         modal_bg:         [0.0, 0.0, 0.08, 1.0],
         scrim_bg:         [0.0, 0.0, 0.0, 0.72],
         card_border:      [0.0, 0.0, 1.0, 0.10],
         modal_border:     [0.0, 0.0, 1.0, 0.14],
         divider:          [0.0, 0.0, 1.0, 0.09],
         warn_bg:          [0.105, 0.85, 0.50, 0.08],
         warn_border:      [0.105, 0.82, 0.48, 0.52],
         text_voice:       [0.382, 0.42, 0.61, 1.0],
         input_border:     [0.0, 0.0, 1.0, 0.10],
         input_hint:       [0.0, 0.0, 0.65, 1.0],
         item_text:        [0.0, 0.0, 0.78, 1.0],
         item_text_hover:  [0.0, 0.0, 1.0, 1.0],
         item_text_active: [0.0, 0.0, 1.0, 1.0],
         item_bg_hover:    [0.0, 0.0, 0.5, 0.12],
         item_bg_active:   [0.0, 0.0, 0.5, 0.2],
         lightbox:         [0.0, 0.0, 0.0, 0.92],
         icon:             [0.63, 0.05, 0.78, 1.0],
         icon_hover:       [0.0, 0.0, 1.0, 1.0],
         online:           [0.393, 0.44, 0.43, 1.0],
         offline:          [0.645, 0.04, 0.63, 1.0],
         accent:           [0.653, 0.86, 0.65, 1.0],
         on_accent:        [0.0, 0.0, 1.0, 1.0],
      }
   }
}

const PAL_SLOTS: usize = 30;
const PAL_TEXT_PRIMARY: usize = 0;
const PAL_TEXT_STRONG: usize = 1;
const PAL_TEXT_MUTED: usize = 2;
const PAL_TEXT_LINK: usize = 3;
const PAL_TEXT_ERROR: usize = 4;
const PAL_CARD_BG: usize = 5;
const PAL_CARD_SUBTLE: usize = 6;
const PAL_INPUT_BG: usize = 7;
const PAL_MODAL_BG: usize = 8;
const PAL_SCRIM_BG: usize = 9;
const PAL_CARD_BORDER: usize = 10;
const PAL_MODAL_BORDER: usize = 11;
const PAL_DIVIDER: usize = 12;
const PAL_WARN_BG: usize = 13;
const PAL_WARN_BORDER: usize = 14;
const PAL_TEXT_VOICE: usize = 15;
const PAL_INPUT_BORDER: usize = 16;
const PAL_INPUT_HINT: usize = 17;
const PAL_ITEM_TEXT: usize = 18;
const PAL_ITEM_TEXT_HOVER: usize = 19;
const PAL_ITEM_TEXT_ACTIVE: usize = 20;
const PAL_ITEM_BG_HOVER: usize = 21;
const PAL_ITEM_BG_ACTIVE: usize = 22;
const PAL_LIGHTBOX: usize = 23;
const PAL_ICON: usize = 24;
const PAL_ICON_HOVER: usize = 25;
const PAL_ONLINE: usize = 26;
const PAL_OFFLINE: usize = 27;
const PAL_ACCENT: usize = 28;
const PAL_ON_ACCENT: usize = 29;

const PAL_CANDIDATES: [&[&str]; PAL_SLOTS] = [
   &["text-default", "text-strong"],
   &["text-strong", "text-default"],
   &["text-muted", "text-subtle"],
   &["text-link"],
   &["text-feedback-critical"],
   &[
      "card-background-default",
      "background-surface-high",
      "background-base-lower",
      "background-secondary",
   ],
   &[
      "background-mod-subtle",
      "background-base-lowest",
      "background-tertiary",
   ],
   &[
      "input-background-default",
      "input-background",
      "background-base-lowest",
      "background-base-lower",
      "background-tertiary",
   ],
   &[
      "modal-background",
      "background-surface-high",
      "background-base-low",
      "background-primary",
   ],
   &["background-scrim", "backdrop-lightbox"],
   &["border-subtle", "border-muted", "border-normal"],
   &["border-normal", "border-strong", "border-subtle"],
   &["border-subtle", "border-muted", "border-normal"],
   &[
      "background-feedback-mod-warning",
      "background-feedback-warning",
   ],
   &["inlinenotice-border-warning", "border-feedback-warning"],
   &["text-voice-connected", "text-feedback-positive"],
   &["input-border-default", "border-subtle"],
   &["input-placeholder-text-default", "text-muted"],
   &["interactive-text-default", "text-muted"],
   &["interactive-text-hover", "text-strong"],
   &["interactive-text-active", "text-strong"],
   &["interactive-background-hover", "background-mod-subtle"],
   &["interactive-background-selected", "background-mod-strong"],
   &["background-scrim-lightbox"],
   &["interactive-icon-default"],
   &["interactive-icon-hover"],
   &["status-online", "icon-status-online"],
   &["icon-status-offline", "text-status-offline"],
   &[
      "control-primary-background-default",
      "background-brand",
      "brand-500",
   ],
   &["control-primary-text-default"],
];

static PALETTE_OFFSETS: OnceLock<[Option<usize>; PAL_SLOTS]> = OnceLock::new();
static BASE_BG_OFFSET: OnceLock<Option<usize>> = OnceLock::new();
static PALETTE_RGBA: [AtomicU32; PAL_SLOTS] = [const { AtomicU32::new(0) }; PAL_SLOTS];
static LAST_PALETTE_SEM: AtomicUsize = AtomicUsize::new(0);
static LAST_PALETTE_GEN: AtomicU64 = AtomicU64::new(u64::MAX);

/// Tokens Discord draws plain text in. A name without a role colour is drawn in
/// one of them: white `text-strong` in chat, a grey one in the member list.
const PLAIN_TEXT_TOKENS: [&str; 11] = [
   "text-default",
   "text-strong",
   "text-muted",
   "text-subtle",
   "text-primary",
   "text-secondary",
   "interactive-text-default",
   "interactive-text-hover",
   "interactive-text-active",
   "interactive-muted",
   "channels-default",
];
static PLAIN_TEXT_OFFSETS: OnceLock<[Option<usize>; PLAIN_TEXT_TOKENS.len()]> = OnceLock::new();
static PLAIN_TEXT_RGBA: [AtomicU32; PLAIN_TEXT_TOKENS.len()] =
   [const { AtomicU32::new(0) }; PLAIN_TEXT_TOKENS.len()];

pub(super) fn init_palette_offsets(sem_bytes: usize) {
   let eng = ThemeEngine::global();
   let mut offsets = [None; PAL_SLOTS];
   let mut resolved = 0usize;
   for (slot, names) in PAL_CANDIDATES.iter().enumerate() {
      for &name in *names {
         if let Some(off) = eng.token_offset(name) {
            if off + 4 <= sem_bytes {
               offsets[slot] = Some(off);
               resolved += 1;
               break;
            }
         }
      }
   }
   let _ = PALETTE_OFFSETS.set(offsets);
   let base_bg = [
      "background-base-low",
      "background-primary",
      "background-base-lower",
      "background-secondary",
   ]
   .into_iter()
   .find_map(|name| eng.token_offset(name).filter(|&off| off + 4 <= sem_bytes));
   let _ = BASE_BG_OFFSET.set(base_bg);
   log::info!("mana_theme: resolved {resolved}/{PAL_SLOTS} live UI palette token offsets");
   let mut plain = [None; PLAIN_TEXT_TOKENS.len()];
   for (slot, name) in plain.iter_mut().zip(PLAIN_TEXT_TOKENS) {
      *slot = eng.token_offset(name).filter(|off| off + 4 <= sem_bytes);
   }
   let _ = PLAIN_TEXT_OFFSETS.set(plain);
}

/// Detects Discord's live appearance mode (`Dark` or `Light`) from the primary
/// surface background token in Discord's original `SemanticColors` table.
#[inline]
pub(super) unsafe fn detect_theme_mode(sem_ptr: *const u8) -> Option<ThemeMode> {
   let off = (*BASE_BG_OFFSET.get()?)?;
   let sem_bytes = SEM_BYTES.load(Ordering::Acquire).min(MAX_SEM_BYTES);
   if (sem_ptr as usize) < 0x10000 || off + 4 > sem_bytes {
      return None;
   }
   // SAFETY: `off + 4 <= sem_bytes` lies inside Discord's live `SemanticColors`
   // table verified by `theme_hook::install`.
   let raw = unsafe { sem_ptr.add(off).cast::<u32>().read_unaligned() };
   if (raw & 0xFF) == 0 {
      return None;
   }
   let color = Color::rgba(
      ((raw >> 24) & 0xFF) as u8,
      ((raw >> 16) & 0xFF) as u8,
      ((raw >> 8) & 0xFF) as u8,
      (raw & 0xFF) as u8,
   );
   Some(if color.is_light() {
      ThemeMode::Light
   } else {
      ThemeMode::Dark
   })
}

#[inline]
pub(super) unsafe fn maybe_capture_live_palette(sem_ptr: *const u8, want_gen: u64) {
   let addr = sem_ptr as usize;
   if addr < 0x10000 {
      return;
   }
   if LAST_PALETTE_SEM.load(Ordering::Relaxed) == addr
      && LAST_PALETTE_GEN.load(Ordering::Relaxed) == want_gen
   {
      return;
   }
   let Some(offsets) = PALETTE_OFFSETS.get() else {
      return;
   };
   let sem_bytes = SEM_BYTES.load(Ordering::Acquire).min(MAX_SEM_BYTES);
   for (slot, &opt_off) in offsets.iter().enumerate() {
      if let Some(off) = opt_off {
         if off + 4 <= sem_bytes {
            let val = unsafe { sem_ptr.add(off).cast::<u32>().read_unaligned() };
            PALETTE_RGBA[slot].store(val, Ordering::Relaxed);
         }
      }
   }
   for (value, &off) in PLAIN_TEXT_RGBA
      .iter()
      .zip(PLAIN_TEXT_OFFSETS.get().into_iter().flatten())
   {
      if let Some(off) = off.filter(|off| off + 4 <= sem_bytes) {
         // SAFETY: `off + 4` lies inside the live semantic table `sem_ptr`
         // points at, as for the palette slots above.
         let val = unsafe { sem_ptr.add(off).cast::<u32>().read_unaligned() };
         value.store(val, Ordering::Relaxed);
      }
   }
   LAST_PALETTE_SEM.store(addr, Ordering::Relaxed);
   LAST_PALETTE_GEN.store(want_gen, Ordering::Release);
   log::debug!(
      "mana_theme: captured live UI palette (modal={:#010x}, card={:#010x}, text={:#010x}, border={:#010x})",
      PALETTE_RGBA[PAL_MODAL_BG].load(Ordering::Relaxed),
      PALETTE_RGBA[PAL_CARD_BG].load(Ordering::Relaxed),
      PALETTE_RGBA[PAL_TEXT_PRIMARY].load(Ordering::Relaxed),
      PALETTE_RGBA[PAL_MODAL_BORDER].load(Ordering::Relaxed),
   );
}

/// Converts Discord Phoenix's packed `0xRRGGBBAA` color into GPUI `Hsla` (`[h,
/// s, l, a]` in `0.0..=1.0`).
pub fn rgba_u32_to_hsla(rgba: u32) -> Hsla {
   let r = ((rgba >> 24) & 0xFF) as f32 / 255.0;
   let g = ((rgba >> 16) & 0xFF) as f32 / 255.0;
   let b = ((rgba >> 8) & 0xFF) as f32 / 255.0;
   let a = (rgba & 0xFF) as f32 / 255.0;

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

/// Converts GPUI `Hsla` (`[h, s, l, a]` in `0.0..=1.0`) to packed `0xRRGGBBAA`.
/// Returns `None` if any component is non-finite.
pub fn hsla_to_rgba_u32(hsla: Hsla) -> Option<u32> {
   if !hsla.iter().all(|v| v.is_finite()) {
      return None;
   }
   let h = hsla[0].rem_euclid(1.0);
   let s = hsla[1].clamp(0.0, 1.0);
   let l = hsla[2].clamp(0.0, 1.0);
   let a = hsla[3].clamp(0.0, 1.0);
   let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
   let h6 = h * 6.0;
   let x = c * (1.0 - (h6 % 2.0 - 1.0).abs());
   let (r1, g1, b1) = match (h6 as u32) % 6 {
      0 => (c, x, 0.0),
      1 => (x, c, 0.0),
      2 => (0.0, c, x),
      3 => (0.0, x, c),
      4 => (x, 0.0, c),
      _ => (c, 0.0, x),
   };
   let m = l - c * 0.5;
   let to_u8 = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u32;
   let r = to_u8(r1);
   let g = to_u8(g1);
   let b = to_u8(b1);
   let alpha = (a * 255.0).round() as u32;
   Some((r << 24) | (g << 16) | (b << 8) | alpha)
}

/// Converts a visible GPUI `Hsla` (`alpha > 0.0`) to `0x00RRGGBB`.
pub fn hsla_to_rgb_u32(hsla: Hsla) -> Option<u32> {
   if !hsla[3].is_finite() || hsla[3] <= 0.0 {
      return None;
   }
   Some(hsla_to_rgba_u32(hsla)? >> 8)
}

/// The theme's plain text colours (`PLAIN_TEXT_TOKENS`) as Discord last read
/// them; empty until it first did.
pub fn plain_text_colors() -> Vec<Hsla> {
   PLAIN_TEXT_RGBA
      .iter()
      .map(|c| c.load(Ordering::Relaxed))
      .filter(|&raw| raw & 0xFF != 0)
      .map(rgba_u32_to_hsla)
      .collect()
}

fn slot_hsla(slot: usize, fallback: Hsla) -> Hsla {
   let raw = PALETTE_RGBA[slot].load(Ordering::Relaxed);
   if raw == 0 || (raw & 0xFF) == 0 {
      fallback
   } else {
      rgba_u32_to_hsla(raw)
   }
}

/// Returns the live GPUI palette matching Discord's currently active theme.
pub fn live_palette() -> LivePalette {
   let def = LivePalette::default();
   let mut modal_bg = slot_hsla(PAL_MODAL_BG, def.modal_bg);
   // Keep floating modal legible over dimmed Settings even if a surface token
   // is semi-transparent.
   if modal_bg[3] < 0.94 {
      modal_bg[3] = 0.98;
   }
   let scrim_raw = PALETTE_RGBA[PAL_SCRIM_BG].load(Ordering::Relaxed);
   let scrim_bg = if scrim_raw != 0 {
      let mut s = rgba_u32_to_hsla(scrim_raw);
      if s[3] < 0.45 || s[3] > 0.90 {
         s[3] = 0.72;
      }
      s
   } else {
      def.scrim_bg
   };

   let mut card_bg = slot_hsla(PAL_CARD_BG, def.card_bg);
   // On pitch-black Onyx (`#0a0a0c`), match Vencord's charcoal card elevation
   // (`#111214`) without touching Light or Ash themes.
   if card_bg[2] < 0.068 {
      card_bg[2] = 0.068;
   }

   let mut card_border = slot_hsla(PAL_CARD_BORDER, def.card_border);
   if card_bg[2] < 0.25 && card_border[3] > 0.11 {
      card_border[3] = 0.095;
   }

   let mut text_muted = slot_hsla(PAL_TEXT_MUTED, def.text_muted);
   if card_bg[2] < 0.25 && text_muted[2] < 0.68 {
      text_muted[2] = 0.69;
   }

   // Match Vencord's warm copper-amber Warning card hue & translucent wash
   // across themes.
   let mut warn_bg = slot_hsla(PAL_WARN_BG, def.warn_bg);
   warn_bg[0] = 0.082;
   warn_bg[1] = warn_bg[1].clamp(0.65, 0.80);
   warn_bg[2] = 0.48;
   warn_bg[3] = 0.085;

   let mut warn_border = slot_hsla(PAL_WARN_BORDER, def.warn_border);
   warn_border[0] = 0.082;
   warn_border[1] = warn_border[1].clamp(0.62, 0.78);
   warn_border[2] = 0.48;
   warn_border[3] = 0.54;

   LivePalette {
      text_primary: slot_hsla(PAL_TEXT_PRIMARY, def.text_primary),
      text_strong: slot_hsla(PAL_TEXT_STRONG, def.text_strong),
      text_muted,
      text_link: slot_hsla(PAL_TEXT_LINK, def.text_link),
      text_error: slot_hsla(PAL_TEXT_ERROR, def.text_error),
      card_bg,
      card_bg_subtle: slot_hsla(PAL_CARD_SUBTLE, def.card_bg_subtle),
      input_bg: slot_hsla(PAL_INPUT_BG, def.input_bg),
      modal_bg,
      scrim_bg,
      card_border,
      modal_border: slot_hsla(PAL_MODAL_BORDER, def.modal_border),
      divider: slot_hsla(PAL_DIVIDER, def.divider),
      warn_bg,
      warn_border,
      text_voice: slot_hsla(PAL_TEXT_VOICE, def.text_voice),
      input_border: slot_hsla(PAL_INPUT_BORDER, def.input_border),
      input_hint: slot_hsla(PAL_INPUT_HINT, def.input_hint),
      item_text: slot_hsla(PAL_ITEM_TEXT, def.item_text),
      item_text_hover: slot_hsla(PAL_ITEM_TEXT_HOVER, def.item_text_hover),
      item_text_active: slot_hsla(PAL_ITEM_TEXT_ACTIVE, def.item_text_active),
      item_bg_hover: slot_hsla(PAL_ITEM_BG_HOVER, def.item_bg_hover),
      item_bg_active: slot_hsla(PAL_ITEM_BG_ACTIVE, def.item_bg_active),
      lightbox: slot_hsla(PAL_LIGHTBOX, def.lightbox),
      icon: slot_hsla(PAL_ICON, def.icon),
      icon_hover: slot_hsla(PAL_ICON_HOVER, def.icon_hover),
      online: slot_hsla(PAL_ONLINE, def.online),
      offline: slot_hsla(PAL_OFFLINE, def.offline),
      accent: slot_hsla(PAL_ACCENT, def.accent),
      on_accent: slot_hsla(PAL_ON_ACCENT, def.on_accent),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn approx(a: f32, b: f32, eps: f32) -> bool {
      (a - b).abs() <= eps
   }

   #[test]
   fn converts_rgba_u32_to_gpui_hsla() {
      // Pure black opaque (#000000ff)
      let blk = rgba_u32_to_hsla(0x0000_00FF);
      assert!(
         approx(blk[0], 0.0, 1.0e-4)
            && approx(blk[1], 0.0, 1.0e-4)
            && approx(blk[2], 0.0, 1.0e-4)
            && approx(blk[3], 1.0, 1.0e-4)
      );

      // Pure white half-alpha (#ffffff80)
      let wht = rgba_u32_to_hsla(0xFFFF_FF80);
      assert!(
         approx(wht[1], 0.0, 1.0e-4)
            && approx(wht[2], 1.0, 1.0e-4)
            && approx(wht[3], 128.0 / 255.0, 1.0e-3)
      );

      // Discord Blurple (#5865f2ff) -> H ≈ 235°/360° (0.653), S ≈ 0.856, L ≈
      // 0.647
      let blurple = rgba_u32_to_hsla(0x5865_F2FF);
      assert!(approx(blurple[0], 0.653, 0.01), "h={}", blurple[0]);
      assert!(approx(blurple[1], 0.856, 0.01), "s={}", blurple[1]);
      assert!(approx(blurple[2], 0.647, 0.01), "l={}", blurple[2]);
      assert!(approx(blurple[3], 1.0, 1.0e-4));

      // Onyx dark surface (#070709ff) -> ultra-low lightness (~0.031)
      let onyx = rgba_u32_to_hsla(0x0707_09FF);
      assert!(onyx[2] < 0.05, "onyx l={}", onyx[2]);
      assert!(approx(onyx[3], 1.0, 1.0e-4));
   }

   #[test]
   fn converts_gpui_hsla_back_to_rgb_and_rejects_transparent_or_nan() {
      for rgb in [
         0x000000u32,
         0xFFFFFF,
         0x2ECC71,
         0x3498DB,
         0xE74C3C,
         0x5865F2,
      ] {
         let hsla = rgba_u32_to_hsla((rgb << 8) | 0xFF);
         assert_eq!(hsla_to_rgb_u32(hsla), Some(rgb), "rgb={rgb:#06x}");
         assert_eq!(hsla_to_rgba_u32(hsla), Some((rgb << 8) | 0xFF));
      }
      assert_eq!(hsla_to_rgb_u32([0.5, 0.5, 0.5, 0.0]), None);
      assert_eq!(hsla_to_rgb_u32([f32::NAN, 0.5, 0.5, 1.0]), None);
      assert_eq!(hsla_to_rgba_u32([0.5, f32::INFINITY, 0.5, 1.0]), None);
   }

   #[test]
   fn live_palette_reads_accent_and_on_accent_with_fallback_defaults() {
      let _guard = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      let prev_accent = PALETTE_RGBA[PAL_ACCENT].load(Ordering::Relaxed);
      let prev_on_accent = PALETTE_RGBA[PAL_ON_ACCENT].load(Ordering::Relaxed);

      // Candidates match Discord's primary button tokens.
      assert_eq!(PAL_CANDIDATES[PAL_ACCENT], &[
         "control-primary-background-default",
         "background-brand",
         "brand-500"
      ]);
      assert_eq!(PAL_CANDIDATES[PAL_ON_ACCENT], &[
         "control-primary-text-default"
      ]);

      let def = LivePalette::default();
      // Zero and transparent values fall back to defaults.
      for raw in [0u32, 0xFF7A_3C00] {
         PALETTE_RGBA[PAL_ACCENT].store(raw, Ordering::Relaxed);
         PALETTE_RGBA[PAL_ON_ACCENT].store(raw, Ordering::Relaxed);
         let pal = live_palette();
         assert_eq!(pal.accent, def.accent, "raw={raw:#010x}");
         assert_eq!(pal.on_accent, def.on_accent, "raw={raw:#010x}");
      }

      // Opaque live colors are converted and returned as HSLA.
      let accent_rgba = 0xFF7A_3CFFu32;
      let on_accent_rgba = 0x1014_18FFu32;
      PALETTE_RGBA[PAL_ACCENT].store(accent_rgba, Ordering::Relaxed);
      PALETTE_RGBA[PAL_ON_ACCENT].store(on_accent_rgba, Ordering::Relaxed);
      let pal = live_palette();
      assert_eq!(pal.accent, rgba_u32_to_hsla(accent_rgba));
      assert_eq!(pal.on_accent, rgba_u32_to_hsla(on_accent_rgba));
      assert_eq!(hsla_to_rgba_u32(pal.accent), Some(accent_rgba));
      assert_eq!(hsla_to_rgba_u32(pal.on_accent), Some(on_accent_rgba));

      PALETTE_RGBA[PAL_ACCENT].store(prev_accent, Ordering::Relaxed);
      PALETTE_RGBA[PAL_ON_ACCENT].store(prev_on_accent, Ordering::Relaxed);
   }
}
