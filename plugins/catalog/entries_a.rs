//! Declarative catalog entries (6 specs: `addAttachments` ..
//! `f8break`).

use crate::plugins::api::{
   HookCaps,
   PluginSpec,
};

pub(super) static SPECS: &[PluginSpec] = &[
   spec!(
      "addAttachments",
      "AddAttachments",
      "Allows you to add new attachments while editing messages (unsupported on Phoenix: text-only edit UI and no upload-slot/file-picker bridge)",
      ["aerosstube"],
      [],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::EDIT_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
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
];
