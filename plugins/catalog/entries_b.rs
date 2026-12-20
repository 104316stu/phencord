//! Declarative catalog entries (10 specs: `fixCodeblockGap` .. `pinDms`).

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
      "mentionAvatars",
      "MentionAvatars",
      "Shows user avatars and role icons inside mentions",
      ["aerosstube"],
      ["Appearance", "Customisation"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [s_bool!(
         "showAtSymbol",
         "Show @ Symbol",
         "Whether the the @ symbol should be displayed on user mentions",
         true,
         false
      ),],
   ),
   spec!(
      "mutedServersActivityBadge",
      "MutedServersActivityBadge",
      "Keeps the servers activity badge visible even when server is muted.",
      ["aerosstube"],
      ["Servers", "Appearance", "Activity", "Voice"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [],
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
      "noServerEmojis",
      "NoServerEmojis",
      "Do not show server emojis in the autocomplete menu.",
      ["aerosstube"],
      ["Emotes", "Servers"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [s_sel!(
         "shownEmojis",
         "Shown Emojis",
         "The types of emojis to show in the autocomplete menu.",
         "onlyUnicode",
         [
            ("Only unicode emojis", "onlyUnicode"),
            (
               "Unicode emojis and server emojis from current server",
               "currentServer"
            ),
            (
               "Unicode emojis and all server emojis (Discord default)",
               "all"
            )
         ],
         false
      ),],
   ),
   spec!(
      "overrideForumDefaults",
      "OverrideForumDefaults",
      "Allows you to override default forum layout/sort order. you can still change it on a per-channel basis",
      ["aerosstube"],
      ["Servers", "Organisation", "Customisation"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [
         s_sel!(
            "defaultLayout",
            "Default Layout",
            "Which layout to use as default",
            "1",
            [("List", "1"), ("Gallery", "2")],
            false
         ),
         s_sel!(
            "defaultSortOrder",
            "Default Sort Order",
            "Which sort order to use as default",
            "0",
            [("Recently Active", "0"), ("Date Posted", "1")],
            false
         ),
      ],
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
