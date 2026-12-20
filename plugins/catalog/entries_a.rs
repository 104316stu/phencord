//! Declarative catalog entries (14 specs: `accountPanelServerProfile` ..
//! `favEmojiFirst`).

use crate::plugins::api::{
   HookCaps,
   PluginSpec,
};

pub(super) static SPECS: &[PluginSpec] = &[
   spec!(
      "accountPanelServerProfile",
      "AccountPanelServerProfile",
      "Right click your account panel in the bottom left to view your profile in the current server",
      ["aerosstube"],
      ["Appearance", "Servers"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [s_bool!(
         "prioritizeServerProfile",
         "Prioritize Server Profile",
         "Prioritize Server Profile when left clicking your account panel",
         false,
         false
      ),],
   ),
   spec!(
      "addAttachments",
      "AddAttachments",
      "Allows you to add new attachments while editing messages",
      ["aerosstube"],
      [],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::EDIT_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
      [],
   ),
   spec!(
      "alwaysAnimate",
      "AlwaysAnimate",
      "Animates anything that can be animated",
      ["aerosstube"],
      ["Appearance", "Fun"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::DYNAMIC_THEME.0 | HookCaps::INCOMING_MESSAGE.0),
      [],
   ),
   spec!(
      "betterGifPicker",
      "BetterGifPicker",
      "Makes the gif picker open the favourite category by default",
      ["aerosstube"],
      ["Emotes", "Customisation"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [],
   ),
   spec!(
      "betterUploadButton",
      "BetterUploadButton",
      "Upload with a single click, open menu with right click",
      ["aerosstube"],
      ["Utility", "Shortcuts"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [],
   ),
   spec!(
      "betterYoutubeEmbeds.desktop",
      "BetterYouTubeEmbeds",
      "Block ads & bypass UMG blocks",
      ["aerosstube"],
      ["Media", "Utility"],
      (false, false, false, false),
      [],
      HookCaps::NONE,
      [
         s_bool!(
            "fixBlockedEmbeds",
            "Fix Blocked Embeds",
            "Restore videos blocked from displaying in Discord, for example by UMG",
            true,
            true
         ),
         s_bool!(
            "blockAds",
            "Block Ads",
            "Blocks ads in YouTube embeds and WatchTogether. Video may take some seconds to load, due to YouTube's anti-ad measures",
            true,
            false
         ),
      ],
   ),
   spec!(
      "consoleJanitor",
      "ConsoleJanitor",
      "Disables annoying console messages/errors",
      ["aerosstube"],
      ["Developers", "Console", "Utility"],
      (false, false, true, false),
      [],
      HookCaps::NONE,
      [
         s_bool!(
            "disableLoggers",
            "Disable Loggers",
            "Disables Discords loggers",
            false,
            true
         ),
         s_bool!(
            "disableSpotifyLogger",
            "Disable Spotify Logger",
            "Disable the Spotify logger, which leaks account information and access token",
            true,
            true
         ),
         s_str!(
            "whitelistedLoggers",
            "Whitelisted Loggers",
            "Semicolon (;) separated list of loggers to allow even if others are hidden",
            "GatewaySocket; Routing/Utils",
            "GatewaySocket; Routing/Utils",
            false
         ),
         s_str!(
            "allowLevel",
            "Allow Level",
            "",
            "error",
            "error, warn, trace, log, info, debug",
            false
         ),
      ],
   ),
   spec!(
      "consoleShortcuts",
      "ConsoleShortcuts",
      "Adds shorter Aliases for many things on the window. Run `shortcutList` for a list.",
      ["aerosstube"],
      ["Developers", "Console", "Shortcuts", "Utility"],
      (false, false, true, false),
      [],
      HookCaps::LOCAL_STORE,
      [],
   ),
   spec!(
      "copyUserURLs",
      "CopyUserURLs",
      "Discord already has this: with Developer Mode on, open a profile menu, Copy User Info > Copy Profile Link.",
      ["aerosstube"],
      ["Utility", "Friends"],
      (false, false, false, false),
      [],
      HookCaps::NONE,
      [],
   ),
   spec!(
      "crashHandler",
      "CrashHandler",
      "Utility plugin for handling and possibly recovering from crashes without a restart",
      ["aerosstube"],
      ["Utility", "Developers"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::NOTIFICATIONS.0 | HookCaps::LOCAL_STORE.0),
      [
         s_bool!(
            "attemptToPreventCrashes",
            "Attempt To Prevent Crashes",
            "Whether to attempt to prevent Discord crashes.",
            true,
            false
         ),
         s_bool!(
            "attemptToNavigateToHome",
            "Attempt To Navigate To Home",
            "Whether to attempt to navigate to the home when preventing Discord crashes.",
            false,
            false
         ),
      ],
   ),
   spec!(
      "dontRoundMyTimestamps",
      "DontRoundMyTimestamps",
      "Always rounds relative timestamps down, so 7.6y becomes 7y instead of 8y",
      ["aerosstube"],
      ["Appearance", "Utility"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::DYNAMIC_THEME.0),
      [],
   ),
   spec!(
      "expressionManager",
      "ExpressionManager",
      "Clone Emotes & Stickers. Adds context menu options to quickly clone, edit, or delete them. Also adds Copy & Save options for stickers",
      ["aerosstube"],
      ["Emotes", "Servers"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::OUTGOING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
      [
         s_bool!(
            "editAndDelete",
            "Edit And Delete",
            "Add \"Edit\" and \"Delete\" options to the expression picker context menu",
            true,
            false
         ),
         s_bool!(
            "stickerCopyAndOpen",
            "Sticker Copy And Open",
            "Add \"Copy Sticker Link\" and \"Open Sticker Link\" options to the sticker context menu",
            true,
            false
         ),
         s_bool!(
            "recents",
            "Recents",
            "Add \"Remove from Recents\" option to the context menu of frequently used expressions",
            true,
            false
         ),
      ],
   ),
   spec!(
      "f8break",
      "F8Break",
      "Pause the client when you press F8 with DevTools (+ breakpoints) open.",
      ["aerosstube"],
      ["Developers", "Shortcuts"],
      (false, false, false, false),
      [],
      HookCaps::NONE,
      [],
   ),
   spec!(
      "favEmojiFirst",
      "FavoriteEmojiFirst",
      "Puts your favorite emoji first in the emoji autocomplete.",
      ["aerosstube"],
      ["Emotes", "Customisation"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [],
   ),
];
