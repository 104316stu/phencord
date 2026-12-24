//! Built-in native `FixSpotifyEmbeds` and `BetterYouTubeEmbeds` (ported from
//! Vencord).
//!
//! Discord Phoenix plays embeds in a web view: a page of its own at
//! `https://discord.com/` with the provider in an iframe. Before the page
//! loads, Discord registers one script of its own that runs in every frame.
//! `plugin_bus::embed_script_hook` puts [`script::extended`] behind it, so both
//! plugins share one hook. A new setting counts from the next embed on.

mod script;
#[cfg(test)] mod tests;

use std::sync::{
   Mutex,
   PoisonError,
};

pub(crate) use script::extended;

use super::api::{
   HookCaps,
   NativePlugin,
   PluginContext,
   PluginSpec,
   SettingDef,
   SettingKind,
};

/// What the enabled plugins want from the page.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Options {
   /// Spotify's volume from 0 to 1.
   spotify_volume:     Option<f64>,
   fix_blocked_embeds: bool,
   block_ads:          bool,
}

const NOTHING: Options = Options {
   spotify_volume:     None,
   fix_blocked_embeds: false,
   block_ads:          false,
};

static OPTIONS: Mutex<Options> = Mutex::new(NOTHING);

fn options() -> Options {
   *OPTIONS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn change_options(change: impl FnOnce(&mut Options)) {
   change(&mut OPTIONS.lock().unwrap_or_else(PoisonError::into_inner));
}

/// For tests outside the plugin manager, which hold `THEME_TEST_LOCK`.
#[cfg(test)]
pub(crate) fn block_ads_for_tests(on: bool) {
   change_options(|o| o.block_ads = on);
}

static FIX_SPOTIFY_SPEC: PluginSpec = PluginSpec {
   id:               "fixSpotifyEmbeds.desktop",
   name:             "FixSpotifyEmbeds",
   description:      "Fixes spotify embeds being incredibly loud by letting you customise the volume",
   authors:          &["104316stu"],
   tags:             &["Media", "Customisation"],
   required:         false,
   hidden:           false,
   requires_restart: false,
   default_enabled:  false,
   dependencies:     &[],
   capabilities:     HookCaps::EMBED_PLAYER,
   settings:         &[SettingDef {
      key:              "volume",
      label:            "Volume",
      description:      "The volume % to set for spotify embeds. Anything above 10% is veeeery loud",
      kind:             SettingKind::Number {
         default: 10.0,
         min:     0.0,
         max:     100.0,
         step:    1.0,
         unit:    "%",
      },
      requires_restart: false,
   }],
};

static BETTER_YOUTUBE_SPEC: PluginSpec = PluginSpec {
   id:               "betterYoutubeEmbeds.desktop",
   name:             "BetterYouTubeEmbeds",
   description:      "Block ads & bypass UMG blocks",
   authors:          &["104316stu"],
   tags:             &["Media", "Utility"],
   required:         false,
   hidden:           false,
   requires_restart: false,
   default_enabled:  false,
   dependencies:     &[],
   capabilities:     HookCaps::EMBED_PLAYER,
   settings:         &[
      SettingDef {
         key:              "fixBlockedEmbeds",
         label:            "Fix Blocked Embeds",
         description:      "Restore videos blocked from displaying in Discord, for example by UMG",
         kind:             SettingKind::Bool { default: true },
         requires_restart: false,
      },
      SettingDef {
         key:              "blockAds",
         label:            "Block Ads",
         description:      "Blocks ads in YouTube embeds and WatchTogether. Video may take some seconds to load, due to YouTube's anti-ad measures",
         kind:             SettingKind::Bool { default: true },
         requires_restart: false,
      },
   ],
};

struct FixSpotifyEmbeds;

impl NativePlugin for FixSpotifyEmbeds {
   fn spec(&self) -> &'static PluginSpec {
      &FIX_SPOTIFY_SPEC
   }

   fn on_enable(&self, ctx: &PluginContext<'_>) {
      self.on_settings_changed(ctx);
   }

   fn on_disable(&self, _ctx: &PluginContext<'_>) {
      change_options(|o| o.spotify_volume = None);
   }

   fn on_settings_changed(&self, ctx: &PluginContext<'_>) {
      let volume = script::volume(ctx.f64("volume"));
      change_options(|o| o.spotify_volume = volume);
   }
}

struct BetterYouTubeEmbeds;

impl NativePlugin for BetterYouTubeEmbeds {
   fn spec(&self) -> &'static PluginSpec {
      &BETTER_YOUTUBE_SPEC
   }

   fn on_enable(&self, ctx: &PluginContext<'_>) {
      self.on_settings_changed(ctx);
   }

   fn on_disable(&self, _ctx: &PluginContext<'_>) {
      change_options(|o| {
         o.fix_blocked_embeds = false;
         o.block_ads = false;
      });
   }

   fn on_settings_changed(&self, ctx: &PluginContext<'_>) {
      let (fix_blocked_embeds, block_ads) = (ctx.bool("fixBlockedEmbeds"), ctx.bool("blockAds"));
      change_options(|o| {
         o.fix_blocked_embeds = fix_blocked_embeds;
         o.block_ads = block_ads;
      });
   }
}

pub fn plugins() -> Vec<Box<dyn NativePlugin>> {
   vec![Box::new(FixSpotifyEmbeds), Box::new(BetterYouTubeEmbeds)]
}
