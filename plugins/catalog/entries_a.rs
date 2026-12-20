//! Declarative catalog entries (23 specs: `accountPanelServerProfile` ..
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
      "alwaysTrust",
      "AlwaysTrust",
      "Removes the annoying untrusted domain and suspicious file popup",
      ["aerosstube"],
      ["Utility"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0 | HookCaps::LOCAL_STORE.0,),
      [
         s_bool!(
            "domain",
            "Domain",
            "Remove the untrusted domain popup when opening links",
            true,
            true
         ),
         s_bool!(
            "file",
            "File",
            "Remove the 'Potentially Dangerous Download' popup when opening links",
            true,
            true
         ),
      ],
   ),
   spec!(
      "betterFolders",
      "BetterFolders",
      "Shows server folders on dedicated sidebar and adds folder related improvements",
      ["aerosstube"],
      ["Organisation", "Servers", "Appearance"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [
         s_bool!(
            "sidebar",
            "Sidebar",
            "Display servers from folder on dedicated sidebar",
            true,
            true
         ),
         s_bool!(
            "sidebarAnim",
            "Sidebar Anim",
            "Animate opening the folder sidebar",
            true,
            false
         ),
         s_bool!(
            "closeAllFolders",
            "Close All Folders",
            "Close all folders when selecting a server not in a folder",
            false,
            false
         ),
         s_bool!(
            "closeAllHomeButton",
            "Close All Home Button",
            "Close all folders when clicking on the home button",
            false,
            true
         ),
         s_bool!(
            "closeOthers",
            "Close Others",
            "Close other folders when opening a folder",
            false,
            false
         ),
         s_bool!(
            "closeServerFolder",
            "Close Server Folder",
            "Close folder when selecting a server in that folder",
            false,
            false
         ),
         s_bool!(
            "forceOpen",
            "Force Open",
            "Force a folder to open when switching to a server of that folder",
            false,
            false
         ),
         s_bool!(
            "keepIcons",
            "Keep Icons",
            "Keep showing guild icons in the primary guild bar folder when it's open in the BetterFolders sidebar",
            false,
            true
         ),
         s_sel!(
            "showFolderIcon",
            "Show Folder Icon",
            "Show the folder icon above the folder guilds in the BetterFolders sidebar",
            "1",
            [
               ("Never", "0"),
               ("Always", "1"),
               ("When more than one folder is expanded", "2")
            ],
            true
         ),
      ],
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
      "colorSighted",
      "ColorSighted",
      "Removes the colorblind-friendly icons from statuses, just like 2015-2017 Discord",
      ["aerosstube"],
      ["Appearance", "Accessibility"],
      (false, false, false, false),
      [],
      HookCaps::NONE,
      [],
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
      "copyEmojiMarkdown",
      "CopyEmojiMarkdown",
      "Allows you to copy emojis as formatted string (<:blobcatcozy:1026533070955872337>)",
      ["aerosstube"],
      ["Emotes", "Utility"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::OUTGOING_MESSAGE.0 | HookCaps::EDIT_MESSAGE.0),
      [s_bool!(
         "copyUnicode",
         "Copy Unicode",
         "Copy the raw unicode character instead of :name: for default emojis (👽)",
         true,
         false
      ),],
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
      "dearrow",
      "Dearrow",
      "Makes YouTube embed titles and thumbnails less sensationalist, powered by Dearrow",
      ["aerosstube"],
      ["Media", "Utility"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
      [
         s_bool!(
            "hideButton",
            "Hide Button",
            "Hides the Dearrow button from YouTube embeds",
            false,
            true
         ),
         s_sel!(
            "replaceElements",
            "Replace Elements",
            "Choose which elements of the embed will be replaced",
            "0",
            [
               ("Everything (Titles & Thumbnails)", "0"),
               ("Titles", "1"),
               ("Thumbnails", "2")
            ],
            true
         ),
         s_bool!(
            "dearrowByDefault",
            "Dearrow By Default",
            "Dearrow videos automatically",
            true,
            false
         ),
      ],
   ),
   spec!(
      "decor",
      "Decor",
      "Create and use your own custom avatar decorations, or pick your favorite from the presets.",
      ["aerosstube"],
      ["Appearance", "Customisation"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0 | HookCaps::LOCAL_STORE.0,),
      [
         s_str!(
            "changeDecoration",
            "Change Decoration",
            "",
            "",
            "Decor preset hash or asset URL",
            false
         ),
         s_bool!(
            "agreedToGuidelines",
            "Agreed To Guidelines",
            "Agreed to guidelines",
            false,
            false
         ),
      ],
   ),
   spec!(
      "directFileDownload.desktop",
      "DirectFileDownload",
      "Directly download files from Discord instead of opening them in the browser",
      ["aerosstube"],
      [],
      (false, false, false, false),
      [],
      HookCaps::NONE,
      [],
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
      "editUsers",
      "EditUsers",
      "Customize how users appear in your Discord client.",
      ["aerosstube"],
      ["Appearance", "Customisation"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::LOCAL_STORE.0 | HookCaps::DYNAMIC_THEME.0,),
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
      "fakeProfileThemes",
      "FakeProfileThemes",
      "Allows profile theming by hiding the colors in your bio thanks to invisible 3y3 encoding",
      ["aerosstube"],
      ["Appearance", "Customisation"],
      (false, false, false, false),
      [],
      HookCaps::DYNAMIC_THEME.union(HookCaps::INCOMING_MESSAGE),
      [s_sel!(
         "nitroFirst",
         "Nitro First",
         "Default color source if both are present",
         "true",
         [("Nitro colors", "true"), ("Fake colors", "false")],
         false
      ),],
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
