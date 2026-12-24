//! Lock-free Wave 3 client UI policy flags and pure clamping/sorting helpers.
//!
//! Bit positions match Wave 3a `set-client-ui-policy`. Writers store
//! `AVATAR_ZOOM_X100` and `FRIEND_SORT_MODE` with `Ordering::Release` before
//! publishing `POLICY_BITS` with `Ordering::Release`, and readers load
//! `POLICY_BITS` with `Ordering::Acquire` so dependent fields stay ordered.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use std::sync::atomic::{
   AtomicBool,
   AtomicU8,
   AtomicU32,
   AtomicUsize,
   Ordering,
};

pub const POLICY_ALWAYS_TRUST: u32 = 1 << 0;
pub const POLICY_BETTER_GIF_PICKER: u32 = 1 << 1;
pub const POLICY_PICTURE_IN_PICTURE: u32 = 1 << 2;
pub const POLICY_VOICE_MESSAGES: u32 = 1 << 3;
pub const POLICY_REVEAL_ALL_SPOILERS: u32 = 1 << 4;
pub const POLICY_UNLOCKED_AVATAR_ZOOM: u32 = 1 << 5;
pub const POLICY_COLOR_SIGHTED: u32 = 1 << 6;
pub const POLICY_NO_PROFILE_THEMES: u32 = 1 << 7;
pub const POLICY_NO_BLOCKED_MESSAGES: u32 = 1 << 8;
pub const POLICY_SORT_FRIEND_REQUESTS: u32 = 1 << 9;
pub const POLICY_BETTER_FOLDERS_CLOSE_OTHERS: u32 = 1 << 10;
pub const POLICY_SHOW_HIDDEN_TIMEOUT_PERM: u32 = 1 << 11;
pub const POLICY_SHOW_HIDDEN_MOD_VIEW: u32 = 1 << 12;
pub const POLICY_SHIKI_CODEBLOCKS: u32 = 1 << 13;
pub const POLICY_IMAGE_ZOOM: u32 = 1 << 14;
pub const POLICY_BETTER_UPLOAD_BUTTON: u32 = 1 << 15;
pub const POLICY_ALWAYS_ANIMATE: u32 = 1 << 16;
pub const POLICY_FORUM_LAYOUT_LIST: u32 = 1 << 17;
pub const POLICY_FORUM_LAYOUT_GALLERY: u32 = 1 << 18;
pub const POLICY_FORUM_SORT_RECENT: u32 = 1 << 19;
pub const POLICY_FORUM_SORT_POSTED: u32 = 1 << 20;
pub const POLICY_MUTED_SERVERS_BADGE: u32 = 1 << 21;
pub const POLICY_FAV_EMOJI_FIRST: u32 = 1 << 22;
pub const POLICY_NO_SERVER_EMOJIS: u32 = 1 << 23;
pub const POLICY_NO_SERVER_EMOJIS_CURRENT: u32 = 1 << 24;
pub const POLICY_MENTION_AVATARS: u32 = 1 << 25;
pub const POLICY_SHOW_HIDDEN_CHANNELS: u32 = 1 << 26;
pub const POLICY_SHOW_HIDDEN_VOICE: u32 = 1 << 27;
pub const POLICY_SHOW_HIDDEN_VOICE_IN_USE: u32 = 1 << 28;
pub const POLICY_KEEP_DELETED: u32 = 1 << 29;
pub const POLICY_HIDE_SOUNDBOARD_MUTE: u32 = 1 << 30;

pub const EMOJI_FILTER_ONLY_UNICODE: u8 = 1;
pub const EMOJI_FILTER_CURRENT_SERVER: u8 = 2;

pub const DEFAULT_AVATAR_ZOOM_X100: u32 = 200;
pub const MIN_AVATAR_ZOOM_X100: u32 = 100;
pub const MAX_AVATAR_ZOOM_X100: u32 = 1600;

pub const DEFAULT_IMAGE_ZOOM_MAX: f32 = 50.0;
pub const MIN_IMAGE_ZOOM_MAX: f32 = 1.0;
pub const MAX_IMAGE_ZOOM_MAX: f32 = 50.0;

pub const DEFAULT_IMAGE_ZOOM_SPEED: f32 = 1.0;
pub const MIN_IMAGE_ZOOM_SPEED: f32 = 0.1;
pub const MAX_IMAGE_ZOOM_SPEED: f32 = 5.0;

pub const DEFAULT_SHIKI_THEME_PRESET_ID: usize = 0;

pub const FRIEND_SORT_DEFAULT: u8 = 0;
pub const FRIEND_SORT_ASC: u8 = 1;
pub const FRIEND_SORT_DESC: u8 = 2;

static POLICY_BITS: AtomicU32 = AtomicU32::new(0);
static AVATAR_ZOOM_X100: AtomicU32 = AtomicU32::new(DEFAULT_AVATAR_ZOOM_X100);
static FRIEND_SORT_MODE: AtomicU8 = AtomicU8::new(FRIEND_SORT_DEFAULT);
static IMAGE_ZOOM_MAX_BITS: AtomicU32 = AtomicU32::new(DEFAULT_IMAGE_ZOOM_MAX.to_bits());
static IMAGE_ZOOM_SPEED_BITS: AtomicU32 = AtomicU32::new(DEFAULT_IMAGE_ZOOM_SPEED.to_bits());
static IMAGE_ZOOM_INVERT_SCROLL: AtomicBool = AtomicBool::new(false);
static SHIKI_THEME_PRESET_ID: AtomicUsize = AtomicUsize::new(DEFAULT_SHIKI_THEME_PRESET_ID);
static MENTION_AVATARS_SHOW_AT: AtomicBool = AtomicBool::new(true);
static MENTION_AVATARS_SHOW_ROLE_ICONS: AtomicBool = AtomicBool::new(true);

/// Clamps an integer `zoom * 100` multiplier into `100..=1600`.
#[inline]
pub const fn clamp_zoom_x100(zoom_x100: u32) -> u32 {
   if zoom_x100 < MIN_AVATAR_ZOOM_X100 {
      MIN_AVATAR_ZOOM_X100
   } else if zoom_x100 > MAX_AVATAR_ZOOM_X100 {
      MAX_AVATAR_ZOOM_X100
   } else {
      zoom_x100
   }
}

/// Converts a floating-point zoom limit into a clamped `zoom * 100` value in
/// `100..=1600`. Non-finite `NaN` or negative inputs clamp to `100`.
#[inline]
pub fn avatar_zoom_f32_to_x100(zoom: f32) -> u32 {
   if !zoom.is_finite() {
      return if zoom.is_sign_positive() && zoom.is_infinite() {
         MAX_AVATAR_ZOOM_X100
      } else {
         MIN_AVATAR_ZOOM_X100
      };
   }
   let scaled = (zoom * 100.0).round();
   if scaled <= MIN_AVATAR_ZOOM_X100 as f32 {
      MIN_AVATAR_ZOOM_X100
   } else if scaled >= MAX_AVATAR_ZOOM_X100 as f32 {
      MAX_AVATAR_ZOOM_X100
   } else {
      scaled as u32
   }
}

/// Clamps a runtime avatar zoom factor into `1.0..=max_zoom` (`NaN` -> `1.0`).
#[inline]
pub fn clamp_avatar_zoom(zoom: f32, max_zoom: f32) -> f32 {
   let hi = if max_zoom.is_finite() {
      max_zoom.max(1.0)
   } else {
      1.0
   };
   if !zoom.is_finite() {
      return 1.0;
   }
   zoom.clamp(1.0, hi)
}

/// Clamps a friend-request sort mode into `0..=2`.
#[inline]
pub const fn clamp_friend_sort_mode(mode: u8) -> u8 {
   if mode > FRIEND_SORT_DESC {
      FRIEND_SORT_DESC
   } else {
      mode
   }
}

/// Atomically updates all Wave 3 policy flags and scalar parameters.
///
/// Disabling `POLICY_REVEAL_ALL_SPOILERS` clears every per-message and
/// per-channel spoiler reveal entry and mapping.
pub fn set_policy_state(bits: u32, zoom_x100: u32, friend_sort_mode: u8) {
   AVATAR_ZOOM_X100.store(clamp_zoom_x100(zoom_x100), Ordering::Release);
   FRIEND_SORT_MODE.store(clamp_friend_sort_mode(friend_sort_mode), Ordering::Release);
   let prev = POLICY_BITS.swap(bits, Ordering::AcqRel);
   if (prev & POLICY_REVEAL_ALL_SPOILERS) != 0 && (bits & POLICY_REVEAL_ALL_SPOILERS) == 0 {
      super::spoiler_reveal::clear_all();
   }
   if (prev & POLICY_MENTION_AVATARS) != 0 && (bits & POLICY_MENTION_AVATARS) == 0 {
      MENTION_AVATARS_SHOW_AT.store(true, Ordering::Release);
      MENTION_AVATARS_SHOW_ROLE_ICONS.store(true, Ordering::Release);
      super::mention_avatars_cache::clear_all();
   }
   let hidden_channels =
      POLICY_SHOW_HIDDEN_CHANNELS | POLICY_SHOW_HIDDEN_VOICE | POLICY_SHOW_HIDDEN_VOICE_IN_USE;
   if (prev ^ bits) & hidden_channels != 0 {
      super::hidden_channels::lists_changed();
   }
}

/// Updates `mentionAvatars` display option atomics (`show_at_symbol`,
/// `show_role_icons`).
#[inline]
pub fn set_mention_avatars_options(show_at: bool, show_role_icons: bool) {
   MENTION_AVATARS_SHOW_AT.store(show_at, Ordering::Release);
   MENTION_AVATARS_SHOW_ROLE_ICONS.store(show_role_icons, Ordering::Release);
}

/// Returns whether user mentions should keep their leading `'@'` symbol.
#[inline]
#[cfg_attr(
   not(any(test, all(target_os = "macos", target_arch = "aarch64"))),
   allow(dead_code)
)]
pub fn mention_avatars_show_at() -> bool {
   MENTION_AVATARS_SHOW_AT.load(Ordering::Acquire)
}

/// Returns whether role mentions should display cached role icons.
#[inline]
pub fn mention_avatars_show_role_icons() -> bool {
   MENTION_AVATARS_SHOW_ROLE_ICONS.load(Ordering::Acquire)
}

/// Returns the current Wave 3 policy bitmask.
#[inline]
pub fn policy_bits() -> u32 {
   POLICY_BITS.load(Ordering::Acquire)
}

/// Returns `true` when every bit in non-zero `bit` is enabled.
#[inline]
pub fn is_policy_enabled(bit: u32) -> bool {
   bit != 0 && (POLICY_BITS.load(Ordering::Acquire) & bit) == bit
}

/// Returns the overridden default forum layout (`1` = List, `2` = Gallery), or
/// `None` when no layout override bit is set.
#[inline]
pub fn forum_layout_override() -> Option<u8> {
   let bits = POLICY_BITS.load(Ordering::Acquire);
   if (bits & POLICY_FORUM_LAYOUT_GALLERY) != 0 {
      Some(2)
   } else if (bits & POLICY_FORUM_LAYOUT_LIST) != 0 {
      Some(1)
   } else {
      None
   }
}

/// Returns the overridden default forum sort order (`0` = Recently Active,
/// `1` = Date Posted), or `None` when no sort override bit is set.
#[inline]
pub fn forum_sort_override() -> Option<u8> {
   let bits = POLICY_BITS.load(Ordering::Acquire);
   if (bits & POLICY_FORUM_SORT_POSTED) != 0 {
      Some(1)
   } else if (bits & POLICY_FORUM_SORT_RECENT) != 0 {
      Some(0)
   } else {
      None
   }
}

/// Returns the active `noServerEmojis` filter mode
/// (`EMOJI_FILTER_ONLY_UNICODE` or `EMOJI_FILTER_CURRENT_SERVER`), or `None`
/// when all emojis should be shown.
#[inline]
pub fn no_server_emojis_mode() -> Option<u8> {
   let bits = POLICY_BITS.load(Ordering::Acquire);
   if (bits & POLICY_NO_SERVER_EMOJIS_CURRENT) != 0 {
      Some(EMOJI_FILTER_CURRENT_SERVER)
   } else if (bits & POLICY_NO_SERVER_EMOJIS) != 0 {
      Some(EMOJI_FILTER_ONLY_UNICODE)
   } else {
      None
   }
}

/// Returns the configured maximum avatar crop zoom (`1.0..=16.0`).
#[inline]
pub fn avatar_zoom_max() -> f32 {
   AVATAR_ZOOM_X100.load(Ordering::Acquire) as f32 / 100.0
}

/// Returns the configured friend-request sort mode (`0..=2`).
#[inline]
pub fn friend_sort_mode() -> u8 {
   FRIEND_SORT_MODE.load(Ordering::Acquire)
}

/// Clamps `imageZoom` maximum zoom into `1.0..=50.0`, rejecting `NaN` and
/// infinities back to [`DEFAULT_IMAGE_ZOOM_MAX`].
#[inline]
pub fn clamp_image_zoom_max(raw: f32) -> f32 {
   if !raw.is_finite() {
      return DEFAULT_IMAGE_ZOOM_MAX;
   }
   raw.clamp(MIN_IMAGE_ZOOM_MAX, MAX_IMAGE_ZOOM_MAX)
}

/// Clamps `imageZoom` scroll speed into `0.1..=5.0`, rejecting `NaN` and
/// infinities back to [`DEFAULT_IMAGE_ZOOM_SPEED`].
#[inline]
pub fn clamp_image_zoom_speed(raw: f32) -> f32 {
   if !raw.is_finite() {
      return DEFAULT_IMAGE_ZOOM_SPEED;
   }
   raw.clamp(MIN_IMAGE_ZOOM_SPEED, MAX_IMAGE_ZOOM_SPEED)
}

/// Atomically updates `imageZoom` pure-float detour parameters.
pub fn set_image_zoom_settings(max_zoom: f32, speed: f32, invert_scroll: bool) {
   IMAGE_ZOOM_MAX_BITS.store(clamp_image_zoom_max(max_zoom).to_bits(), Ordering::Release);
   IMAGE_ZOOM_SPEED_BITS.store(clamp_image_zoom_speed(speed).to_bits(), Ordering::Release);
   IMAGE_ZOOM_INVERT_SCROLL.store(invert_scroll, Ordering::Release);
}

/// Returns the configured `imageZoom` max zoom cap (`1.0..=50.0`).
#[inline]
pub fn image_zoom_max() -> f32 {
   clamp_image_zoom_max(f32::from_bits(IMAGE_ZOOM_MAX_BITS.load(Ordering::Acquire)))
}

/// Returns the configured `imageZoom` wheel speed multiplier (`0.1..=5.0`).
#[inline]
pub fn image_zoom_speed() -> f32 {
   clamp_image_zoom_speed(f32::from_bits(
      IMAGE_ZOOM_SPEED_BITS.load(Ordering::Acquire),
   ))
}

/// Returns whether `imageZoom` inverts scroll-wheel zoom direction.
#[inline]
pub fn image_zoom_invert_scroll() -> bool {
   IMAGE_ZOOM_INVERT_SCROLL.load(Ordering::Acquire)
}

/// Clamps a built-in `HighlightTheme` preset ID into
/// `0..available_themes().len()`, falling back to
/// [`DEFAULT_SHIKI_THEME_PRESET_ID`] (`Dark Plus`).
#[inline]
pub fn clamp_shiki_theme_preset_id(preset_id: usize) -> usize {
   if preset_id < phencord_themes::highlight::available_themes().len() {
      preset_id
   } else {
      DEFAULT_SHIKI_THEME_PRESET_ID
   }
}

/// Atomically selects the active built-in `HighlightTheme` preset ID for
/// `shikiCodeblocks.desktop`.
#[inline]
pub fn set_shiki_theme_preset_id(preset_id: usize) {
   SHIKI_THEME_PRESET_ID.store(clamp_shiki_theme_preset_id(preset_id), Ordering::Release);
}

/// Returns the active built-in `HighlightTheme` preset ID.
#[inline]
pub fn shiki_theme_preset_id() -> usize {
   clamp_shiki_theme_preset_id(SHIKI_THEME_PRESET_ID.load(Ordering::Acquire))
}

/// Resets all Wave 3 policy flags and parameters to defaults.
pub fn reset_policy_state() {
   set_image_zoom_settings(DEFAULT_IMAGE_ZOOM_MAX, DEFAULT_IMAGE_ZOOM_SPEED, false);
   set_shiki_theme_preset_id(DEFAULT_SHIKI_THEME_PRESET_ID);
   set_policy_state(0, DEFAULT_AVATAR_ZOOM_X100, FRIEND_SORT_DEFAULT);
   super::spoiler_reveal::clear_all();
   MENTION_AVATARS_SHOW_AT.store(true, Ordering::Release);
   MENTION_AVATARS_SHOW_ROLE_ICONS.store(true, Ordering::Release);
   super::mention_avatars_cache::clear_all();
}

/// Returns `true` only for `http://` or `https://` URLs (case-insensitive).
/// Prevents `POLICY_ALWAYS_TRUST` from bypassing checks on non-web schemes.
#[inline]
pub(super) fn is_http_or_https_url(url: &str) -> bool {
   let bytes = url.as_bytes();
   (bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://"))
      || (bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://"))
}

/// Exact output of `set_zoom` pan-bound recomputation:
/// `(max_y, min_y, min_x, max_x, pan_x, pan_y, clamped_zoom)`.
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   test
))]
#[allow(clippy::too_many_arguments)]
pub(super) fn compute_avatar_zoom_pan(
   zoom: f32,
   max_zoom: f32,
   img_w: f32,
   img_h: f32,
   crop_w: f32,
   crop_h: f32,
   pan_x: f32,
   pan_y: f32,
) -> Option<[f32; 7]> {
   if !img_w.is_finite()
      || !img_h.is_finite()
      || !crop_w.is_finite()
      || !crop_h.is_finite()
      || !pan_x.is_finite()
      || !pan_y.is_finite()
   {
      return None;
   }
   let clamped = clamp_avatar_zoom(zoom, max_zoom);
   let dx = clamped * img_w - crop_w;
   let dy = clamped * img_h - crop_h;
   let half_x = dx * 0.5;
   let half_y = dy * 0.5;
   let (min_x, max_x) = if dx != 0.0 {
      (-half_x.abs(), half_x)
   } else {
      (0.0, 0.0)
   };
   let (max_y, min_y) = if dy != 0.0 {
      (half_y, -half_y.abs())
   } else {
      (0.0, 0.0)
   };
   let next_x = pan_x.max(min_x).min(max_x);
   let next_y = pan_y.max(min_y).min(max_y);
   Some([max_y, min_y, min_x, max_x, next_x, next_y, clamped])
}

/// Reads `since: Option<u64>` from a compacted 32-byte friend-request entry
/// verified on macOS `arm64` `2.0.101686` (`+0x00` tag == 1, `+0x08` value).
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   test
))]
#[inline]
fn entry_since(entry: &[u8; 32]) -> Option<u64> {
   let tag = u64::from_ne_bytes([
      entry[0], entry[1], entry[2], entry[3], entry[4], entry[5], entry[6], entry[7],
   ]);
   if tag != 1 {
      return None;
   }
   Some(u64::from_ne_bytes([
      entry[8], entry[9], entry[10], entry[11], entry[12], entry[13], entry[14], entry[15],
   ]))
}

/// Stably sorts compacted 32-byte friend-request entries by `since` while
/// placing entries without a timestamp at the end.
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   test
))]
pub(super) fn sort_friend_request_entries(entries: &mut [[u8; 32]], mode: u8) {
   use std::cmp::Ordering as CmpOrdering;

   if mode == FRIEND_SORT_DEFAULT || entries.len() < 2 {
      return;
   }
   let asc = mode == FRIEND_SORT_ASC;
   entries.sort_by(|a, b| {
      match (entry_since(a), entry_since(b)) {
         (Some(x), Some(y)) => {
            if asc {
               x.cmp(&y)
            } else {
               y.cmp(&x)
            }
         },
         (Some(_), None) => CmpOrdering::Less,
         (None, Some(_)) => CmpOrdering::Greater,
         (None, None) => CmpOrdering::Equal,
      }
   });
}

#[cfg(test)]
mod tests {
   use std::{
      collections::BTreeMap,
      path::Path,
   };

   /// The `POLICY_*` constants in `source`, by name.
   fn policies(source: &str) -> BTreeMap<&str, &str> {
      source
         .lines()
         .filter_map(|line| line.trim_start().split_once("const POLICY_"))
         .filter_map(|(_, rest)| rest.split_once(": u32 = "))
         .map(|(name, bit)| (name, bit.trim_end_matches(';')))
         .collect()
   }

   #[test]
   fn plugins_send_the_bits_the_host_expects() {
      let here = policies(include_str!("wave3_policy.rs"));
      let mut bits: Vec<_> = here.values().collect();
      bits.sort_unstable();
      bits.dedup();
      assert_eq!(bits.len(), here.len(), "two policies share a bit");

      let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/wasm");
      let mut compared = 0;
      for plugin in std::fs::read_dir(plugins).unwrap() {
         let file = plugin.unwrap().path().join("src/lib.rs");
         let Ok(source) = std::fs::read_to_string(&file) else {
            continue;
         };
         for (name, bit) in policies(&source) {
            assert_eq!(here.get(name), Some(&bit), "{name} in {}", file.display());
            compared += 1;
         }
      }
      assert!(compared > 20, "{compared}");
   }
}
