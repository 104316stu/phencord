//! The script for the frames of Discord's embed player.

use std::sync::{
   Mutex,
   PoisonError,
};

use super::{
   NOTHING,
   Options,
   options,
};

const EMBED_JS: &str = include_str!("embed.js");
/// Only Discord's script for the embed player says this.
const PLAYER_SCRIPT_PART: &str = "discordEmbedDiag: 'play() rejected";
const MAX_PLAYER_SCRIPT_LEN: usize = 0x1000;

/// Every script made so far. Discord keeps the text without a copy, so it has
/// to stay for good.
static MADE: Mutex<Vec<Made>> = Mutex::new(Vec::new());

struct Made {
   options:  Options,
   original: &'static [u8],
   text:     &'static str,
}

/// Volume for the page of a setting in percent, to a tenth of a percent.
pub(super) fn volume(percent: f64) -> Option<f64> {
   percent
      .is_finite()
      .then(|| (percent.clamp(0.0, 100.0) * 10.0).round() / 1000.0)
}

pub(super) fn page_script(options: &Options) -> String {
   let volume = options
      .spotify_volume
      .map_or_else(|| "null".to_owned(), |v| v.to_string());
   EMBED_JS
      .replace("__SPOTIFY_VOLUME__", &volume)
      .replace(
         "__FIX_BLOCKED_EMBEDS__",
         &options.fix_blocked_embeds.to_string(),
      )
      .replace("__BLOCK_ADS__", &options.block_ads.to_string())
}

/// Discord's script for the embed player with the one of the enabled plugins
/// behind it. `None` for any other script, and while no plugin wants anything.
pub(crate) fn extended(original: &[u8]) -> Option<&'static str> {
   let options = options();
   if options == NOTHING || original.len() > MAX_PLAYER_SCRIPT_LEN {
      return None;
   }
   let discord = std::str::from_utf8(original)
      .ok()
      .filter(|text| text.contains(PLAYER_SCRIPT_PART))?;
   let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(known) = made
      .iter()
      .find(|m| m.options == options && m.original == original)
   {
      return Some(known.text);
   }
   let text: &'static str = format!("{discord}\n{}", page_script(&options)).leak();
   made.push(Made {
      options,
      original: &text.as_bytes()[..original.len()],
      text,
   });
   Some(text)
}
