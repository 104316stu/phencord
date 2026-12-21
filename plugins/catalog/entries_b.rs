//! Declarative catalog entries (7 specs: `fixCodeblockGap` .. `pinDms`).

use crate::plugins::api::{
   HookCaps,
   PluginSpec,
};

pub(super) static SPECS: &[PluginSpec] = &[
   spec!(
      "fixCodeblockGap",
      "FixCodeblockGap",
      "Removes the gap between codeblocks and text below it",
      ["aerosstube"],
      ["Appearance"],
      (false, false, false, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [],
   ),
   spec!(
      "fixSpotifyEmbeds.desktop",
      "FixSpotifyEmbeds",
      "Fixes spotify embeds being incredibly loud by letting you customise the volume",
      ["aerosstube"],
      ["Media", "Customisation"],
      (false, false, false, false),
      [],
      HookCaps::NONE,
      [s_num!(
         "volume",
         "Volume",
         "The volume % to set for spotify embeds. Anything above 10% is veeeery loud",
         10.0,
         0.0,
         100.0,
         5.0,
         "%",
         false
      ),],
   ),
   spec!(
      "gifProviderSwitcher",
      "GifProviderSwitcher",
      "Allows you to use Tenor or Giphy GIF search instead of Klipy (unsupported on Phoenix: server-side Klipy-only /gifs/* API, no React/Flux GIF picker or provider UI, and non-repr(C) Response.body cannot be rewritten across allocators)",
      ["aerosstube"],
      ["Media", "Chat", "Emotes"],
      (false, false, false, false),
      [],
      HookCaps(
         HookCaps::OUTGOING_MESSAGE.0 | HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0,
      ),
      [s_sel!(
         "provider",
         "Provider",
         "The provider to use. You can also change this directly in the GIF picker",
         "tenor",
         [("Tenor", "tenor"), ("Giphy", "giphy"), ("Klipy", "klipy")],
         false
      ),],
   ),
   spec!(
      "noDevtoolsWarning",
      "NoDevtoolsWarning",
      "Disables the 'HOLD UP' banner in the console. As a side effect, also prevents Discord from hiding your token, which prevents random logouts.",
      ["aerosstube"],
      ["Developers", "Console"],
      (false, false, true, false),
      [],
      HookCaps::NONE,
      [],
   ),
   spec!(
      "noOnboardingDelay",
      "NoOnboardingDelay",
      "Discord already has this: Phoenix renders the onboarding flow with zero click delay.",
      ["aerosstube"],
      ["Utility", "Servers"],
      (false, false, false, false),
      [],
      HookCaps::NONE,
      [],
   ),
   spec!(
      "permissionFreeWill",
      "PermissionFreeWill",
      "Disables the client-side restrictions for channel permission management.",
      ["aerosstube"],
      ["Servers", "Roles"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [
         s_bool!(
            "lockout",
            "Lockout",
            "Bypass the permission lockout prevention (\"Pretty sure you don't want to do this\")",
            true,
            true
         ),
         s_bool!(
            "onboarding",
            "Onboarding",
            "Bypass the onboarding requirements (\"Making this change will make your server incompatible [...]\")",
            true,
            true
         ),
      ],
   ),
   spec!(
      "pinDms",
      "PinDMs",
      "Discord already has this: right-click a DM and pin it.",
      ["aerosstube"],
      ["Friends", "Organisation"],
      (false, false, false, false),
      [],
      HookCaps::NONE,
      [],
   ),
];
