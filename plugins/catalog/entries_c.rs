//! Declarative catalog entries (4 specs: `reactErrorDecoder` ..
//! `voiceDownload`) plus the hidden `noMiddleClickPaste` marker.

use crate::plugins::api::{
   HookCaps,
   PluginSpec,
};

pub(super) static SPECS: &[PluginSpec] = &[
   spec!(
      "reactErrorDecoder",
      "ReactErrorDecoder",
      "Replaces \"Minified React Error\" with the actual error.",
      ["aerosstube"],
      ["Developers"],
      (false, false, true, false),
      [],
      HookCaps::NONE,
      [],
   ),
   spec!(
      "spotifyCrack",
      "SpotifyCrack",
      "Free listen along, no auto-pausing in voice chat, and allows activity to continue playing when idling",
      ["aerosstube"],
      ["Media", "Utility", "Activity"],
      (false, false, true, false),
      [],
      HookCaps::LOCAL_STORE,
      [
         s_bool!(
            "noSpotifyAutoPause",
            "No Spotify Auto Pause",
            "Disable Spotify auto-pause",
            true,
            true
         ),
         s_bool!(
            "keepSpotifyActivityOnIdle",
            "Keep Spotify Activity On Idle",
            "Keep Spotify activity playing when idling",
            false,
            true
         ),
      ],
   ),
   spec!(
      "themeAttributes",
      "ThemeAttributes",
      "Adds data attributes to various elements for theming purposes",
      ["aerosstube"],
      ["Appearance", "Customisation"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [],
   ),
   spec!(
      "voiceDownload",
      "VoiceDownload",
      "Discord already has this: right-click a voice message and choose Save File.",
      ["aerosstube"],
      ["Voice", "Media"],
      (false, false, false, false),
      [],
      HookCaps::NONE,
      [],
   ),
];

pub(super) static HIDDEN_UNAVAILABLE_SPECS: &[PluginSpec] = &[spec!(
   "noMiddleClickPaste",
   "NoMiddleClickPaste",
   "Disable Linux middle-click paste - Linux only",
   ["aerosstube"],
   [],
   (false, true, false, false),
   [],
   HookCaps::NONE,
   [],
)];
