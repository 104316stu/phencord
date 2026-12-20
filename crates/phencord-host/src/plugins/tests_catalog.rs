//! Parity tests verifying `FakeNitro` is the sole host-resident `Native`
//! plugin alongside the compact 29-entry user declarative catalog (25
//! `SettingDef` keys + zero core/api pseudo-plugins).

use std::collections::HashSet;

use super::{
   api::SettingKind,
   catalog,
   support::static_plugin_support,
   *,
};

const HOST_RESIDENT_NATIVE: &[&str] = &["fakeNitro"];

#[derive(Debug, PartialEq)]
enum ExpectedKind {
   Bool(bool),
   String(&'static str, &'static str),
   Number(f64, f64, f64, f64, &'static str),
   Select(&'static str, &'static [(&'static str, &'static str)]),
}

struct ExpectedEntry {
   id:               &'static str,
   status:           PluginSupport,
   name:             &'static str,
   description:      &'static str,
   authors:          &'static [&'static str],
   tags:             &'static [&'static str],
   required:         bool,
   hidden:           bool,
   requires_restart: bool,
   default_enabled:  bool,
   dependencies:     &'static [&'static str],
   settings:         &'static [(&'static str, &'static str, &'static str, bool, ExpectedKind)],
}

const EXPECTED_CATALOG_29: &[ExpectedEntry] = &[
   ExpectedEntry {
      id:               "accountPanelServerProfile",
      status:           PluginSupport::NotYetWorking,
      name:             "AccountPanelServerProfile",
      description:      "Right click your account panel in the bottom left to view your profile in the current server",
      authors:          &["aerosstube"],
      tags:             &["Appearance", "Servers"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[(
         "prioritizeServerProfile",
         "Prioritize Server Profile",
         "Prioritize Server Profile when left clicking your account panel",
         false,
         ExpectedKind::Bool(false),
      )],
   },
   ExpectedEntry {
      id:               "addAttachments",
      status:           PluginSupport::NotYetWorking,
      name:             "AddAttachments",
      description:      "Allows you to add new attachments while editing messages",
      authors:          &["aerosstube"],
      tags:             &[],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "betterGifPicker",
      status:           PluginSupport::NotYetWorking,
      name:             "BetterGifPicker",
      description:      "Makes the gif picker open the favourite category by default",
      authors:          &["aerosstube"],
      tags:             &["Emotes", "Customisation"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "betterUploadButton",
      status:           PluginSupport::NotYetWorking,
      name:             "BetterUploadButton",
      description:      "Upload with a single click, open menu with right click",
      authors:          &["aerosstube"],
      tags:             &["Utility", "Shortcuts"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "betterYoutubeEmbeds.desktop",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "BetterYouTubeEmbeds",
      description:      "Block ads & bypass UMG blocks",
      authors:          &["aerosstube"],
      tags:             &["Media", "Utility"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[
         (
            "fixBlockedEmbeds",
            "Fix Blocked Embeds",
            "Restore videos blocked from displaying in Discord, for example by UMG",
            true,
            ExpectedKind::Bool(true),
         ),
         (
            "blockAds",
            "Block Ads",
            "Blocks ads in YouTube embeds and WatchTogether. Video may take some seconds to load, due to YouTube's anti-ad measures",
            false,
            ExpectedKind::Bool(true),
         ),
      ],
   },
   ExpectedEntry {
      id:               "consoleJanitor",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "ConsoleJanitor",
      description:      "Disables annoying console messages/errors",
      authors:          &["aerosstube"],
      tags:             &["Developers", "Console", "Utility"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[
         (
            "disableLoggers",
            "Disable Loggers",
            "Disables Discords loggers",
            true,
            ExpectedKind::Bool(false),
         ),
         (
            "disableSpotifyLogger",
            "Disable Spotify Logger",
            "Disable the Spotify logger, which leaks account information and access token",
            true,
            ExpectedKind::Bool(true),
         ),
         (
            "whitelistedLoggers",
            "Whitelisted Loggers",
            "Semicolon (;) separated list of loggers to allow even if others are hidden",
            false,
            ExpectedKind::String(
               "GatewaySocket; Routing/Utils",
               "GatewaySocket; Routing/Utils",
            ),
         ),
         (
            "allowLevel",
            "Allow Level",
            "",
            false,
            ExpectedKind::String("error", "error, warn, trace, log, info, debug"),
         ),
      ],
   },
   ExpectedEntry {
      id:               "consoleShortcuts",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "ConsoleShortcuts",
      description:      "Adds shorter Aliases for many things on the window. Run `shortcutList` for a list.",
      authors:          &["aerosstube"],
      tags:             &["Developers", "Console", "Shortcuts", "Utility"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "copyUserURLs",
      status:           PluginSupport::BuiltIntoDiscord,
      name:             "CopyUserURLs",
      description:      "Discord already has this: with Developer Mode on, open a profile menu, Copy User Info > Copy Profile Link.",
      authors:          &["aerosstube"],
      tags:             &["Utility", "Friends"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "crashHandler",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "CrashHandler",
      description:      "Utility plugin for handling and possibly recovering from crashes without a restart",
      authors:          &["aerosstube"],
      tags:             &["Utility", "Developers"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[
         (
            "attemptToPreventCrashes",
            "Attempt To Prevent Crashes",
            "Whether to attempt to prevent Discord crashes.",
            false,
            ExpectedKind::Bool(true),
         ),
         (
            "attemptToNavigateToHome",
            "Attempt To Navigate To Home",
            "Whether to attempt to navigate to the home when preventing Discord crashes.",
            false,
            ExpectedKind::Bool(false),
         ),
      ],
   },
   ExpectedEntry {
      id:               "expressionManager",
      status:           PluginSupport::NotYetWorking,
      name:             "ExpressionManager",
      description:      "Clone Emotes & Stickers. Adds context menu options to quickly clone, edit, or delete them. Also adds Copy & Save options for stickers",
      authors:          &["aerosstube"],
      tags:             &["Emotes", "Servers"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[
         (
            "editAndDelete",
            "Edit And Delete",
            "Add \"Edit\" and \"Delete\" options to the expression picker context menu",
            false,
            ExpectedKind::Bool(true),
         ),
         (
            "stickerCopyAndOpen",
            "Sticker Copy And Open",
            "Add \"Copy Sticker Link\" and \"Open Sticker Link\" options to the sticker context menu",
            false,
            ExpectedKind::Bool(true),
         ),
         (
            "recents",
            "Recents",
            "Add \"Remove from Recents\" option to the context menu of frequently used expressions",
            false,
            ExpectedKind::Bool(true),
         ),
      ],
   },
   ExpectedEntry {
      id:               "f8break",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "F8Break",
      description:      "Pause the client when you press F8 with DevTools (+ breakpoints) open.",
      authors:          &["aerosstube"],
      tags:             &["Developers", "Shortcuts"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "favEmojiFirst",
      status:           PluginSupport::NotYetWorking,
      name:             "FavoriteEmojiFirst",
      description:      "Puts your favorite emoji first in the emoji autocomplete.",
      authors:          &["aerosstube"],
      tags:             &["Emotes", "Customisation"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "fixCodeblockGap",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "FixCodeblockGap",
      description:      "Removes the gap between codeblocks and text below it",
      authors:          &["aerosstube"],
      tags:             &["Appearance"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "fixSpotifyEmbeds.desktop",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "FixSpotifyEmbeds",
      description:      "Fixes spotify embeds being incredibly loud by letting you customise the volume",
      authors:          &["aerosstube"],
      tags:             &["Media", "Customisation"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[(
         "volume",
         "Volume",
         "The volume % to set for spotify embeds. Anything above 10% is veeeery loud",
         false,
         ExpectedKind::Number(10.0, 0.0, 100.0, 5.0, "%"),
      )],
   },
   ExpectedEntry {
      id:               "gifProviderSwitcher",
      status:           PluginSupport::NotYetWorking,
      name:             "GifProviderSwitcher",
      description:      "Allows you to use Tenor or Giphy GIF search instead of Klipy",
      authors:          &["aerosstube"],
      tags:             &["Media", "Chat", "Emotes"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[(
         "provider",
         "Provider",
         "The provider to use. You can also change this directly in the GIF picker",
         false,
         ExpectedKind::Select("tenor", &[
            ("Tenor", "tenor"),
            ("Giphy", "giphy"),
            ("Klipy", "klipy"),
         ]),
      )],
   },
   ExpectedEntry {
      id:               "mentionAvatars",
      status:           PluginSupport::NotYetWorking,
      name:             "MentionAvatars",
      description:      "Shows user avatars and role icons inside mentions",
      authors:          &["aerosstube"],
      tags:             &["Appearance", "Customisation"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[(
         "showAtSymbol",
         "Show @ Symbol",
         "Whether the the @ symbol should be displayed on user mentions",
         false,
         ExpectedKind::Bool(true),
      )],
   },
   ExpectedEntry {
      id:               "messageClickActions",
      status:           PluginSupport::NotYetWorking,
      name:             "MessageClickActions",
      description:      "Hold Backspace and click to delete, double click to edit/reply",
      authors:          &["aerosstube"],
      tags:             &["Chat", "Shortcuts"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[
         (
            "enableDeleteOnClick",
            "Enable Delete On Click",
            "Enable delete on click while holding backspace",
            false,
            ExpectedKind::Bool(true),
         ),
         (
            "enableDoubleClickToEdit",
            "Enable Double Click To Edit",
            "Enable double click to edit",
            false,
            ExpectedKind::Bool(true),
         ),
         (
            "enableDoubleClickToReply",
            "Enable Double Click To Reply",
            "Enable double click to reply",
            false,
            ExpectedKind::Bool(true),
         ),
         (
            "requireModifier",
            "Require Modifier",
            "Only do double click actions when shift/ctrl is held",
            false,
            ExpectedKind::Bool(false),
         ),
      ],
   },
   ExpectedEntry {
      id:               "mutedServersActivityBadge",
      status:           PluginSupport::NotYetWorking,
      name:             "MutedServersActivityBadge",
      description:      "Keeps the servers activity badge visible even when server is muted.",
      authors:          &["aerosstube"],
      tags:             &["Servers", "Appearance", "Activity", "Voice"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "noDevtoolsWarning",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "NoDevtoolsWarning",
      description:      "Disables the 'HOLD UP' banner in the console. As a side effect, also prevents Discord from hiding your token, which prevents random logouts.",
      authors:          &["aerosstube"],
      tags:             &["Developers", "Console"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "noOnboardingDelay",
      status:           PluginSupport::BuiltIntoDiscord,
      name:             "NoOnboardingDelay",
      description:      "Discord already has this: Phoenix renders the onboarding flow with zero click delay.",
      authors:          &["aerosstube"],
      tags:             &["Utility", "Servers"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "noServerEmojis",
      status:           PluginSupport::NotYetWorking,
      name:             "NoServerEmojis",
      description:      "Do not show server emojis in the autocomplete menu.",
      authors:          &["aerosstube"],
      tags:             &["Emotes", "Servers"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[(
         "shownEmojis",
         "Shown Emojis",
         "The types of emojis to show in the autocomplete menu.",
         false,
         ExpectedKind::Select("onlyUnicode", &[
            ("Only unicode emojis", "onlyUnicode"),
            (
               "Unicode emojis and server emojis from current server",
               "currentServer",
            ),
            (
               "Unicode emojis and all server emojis (Discord default)",
               "all",
            ),
         ]),
      )],
   },
   ExpectedEntry {
      id:               "permissionFreeWill",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "PermissionFreeWill",
      description:      "Disables the client-side restrictions for channel permission management.",
      authors:          &["aerosstube"],
      tags:             &["Servers", "Roles"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[
         (
            "lockout",
            "Lockout",
            "Bypass the permission lockout prevention (\"Pretty sure you don't want to do this\")",
            true,
            ExpectedKind::Bool(true),
         ),
         (
            "onboarding",
            "Onboarding",
            "Bypass the onboarding requirements (\"Making this change will make your server incompatible [...]\")",
            true,
            ExpectedKind::Bool(true),
         ),
      ],
   },
   ExpectedEntry {
      id:               "pinDms",
      status:           PluginSupport::BuiltIntoDiscord,
      name:             "PinDMs",
      description:      "Discord already has this: right-click a DM and pin it.",
      authors:          &["aerosstube"],
      tags:             &["Friends", "Organisation"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "reactErrorDecoder",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "ReactErrorDecoder",
      description:      "Replaces \"Minified React Error\" with the actual error.",
      authors:          &["aerosstube"],
      tags:             &["Developers"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "revealAllSpoilers",
      status:           PluginSupport::NotYetWorking,
      name:             "RevealAllSpoilers",
      description:      "Reveal all spoilers in a message by Ctrl-clicking a spoiler, or in the chat with Ctrl+Shift-click",
      authors:          &["aerosstube"],
      tags:             &["Accessibility", "Chat", "Shortcuts", "Utility"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "spotifyCrack",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "SpotifyCrack",
      description:      "Free listen along, no auto-pausing in voice chat, and allows activity to continue playing when idling",
      authors:          &["aerosstube"],
      tags:             &["Media", "Utility", "Activity"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[
         (
            "noSpotifyAutoPause",
            "No Spotify Auto Pause",
            "Disable Spotify auto-pause",
            true,
            ExpectedKind::Bool(true),
         ),
         (
            "keepSpotifyActivityOnIdle",
            "Keep Spotify Activity On Idle",
            "Keep Spotify activity playing when idling",
            true,
            ExpectedKind::Bool(false),
         ),
      ],
   },
   ExpectedEntry {
      id:               "themeAttributes",
      status:           PluginSupport::UnsupportedOnPhoenix,
      name:             "ThemeAttributes",
      description:      "Adds data attributes to various elements for theming purposes",
      authors:          &["aerosstube"],
      tags:             &["Appearance", "Customisation"],
      required:         false,
      hidden:           false,
      requires_restart: true,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
   ExpectedEntry {
      id:               "vencordToolbox",
      status:           PluginSupport::NotYetWorking,
      name:             "VencordToolbox",
      description:      "Adds a button to the titlebar that houses Vencord quick actions",
      authors:          &["aerosstube"],
      tags:             &["Utility", "Developers"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[(
         "showPluginMenu",
         "Show Plugin Menu",
         "Show the plugins menu in the toolbox",
         false,
         ExpectedKind::Bool(true),
      )],
   },
   ExpectedEntry {
      id:               "voiceDownload",
      status:           PluginSupport::BuiltIntoDiscord,
      name:             "VoiceDownload",
      description:      "Discord already has this: right-click a voice message and choose Save File.",
      authors:          &["aerosstube"],
      tags:             &["Voice", "Media"],
      required:         false,
      hidden:           false,
      requires_restart: false,
      default_enabled:  false,
      dependencies:     &[],
      settings:         &[],
   },
];

#[test]
fn cutover_keeps_only_fakenitro_and_29_user_catalog_entries() {
   let all = all_specs_including_fakenitro();
   assert_eq!(
      all.len(),
      31,
      "1 FakeNitro + 29 catalog + 1 hidden unavailable"
   );
   assert_eq!(all_native_specs().len(), 30, "29 catalog + 1 hidden");

   let mut host_native: Vec<&str> = all
      .iter()
      .filter(|s| static_plugin_support(s.id).is_working() && s.id != "noMiddleClickPaste")
      .map(|s| s.id)
      .collect();
   host_native.sort_unstable();
   let mut expected: Vec<&str> = HOST_RESIDENT_NATIVE.to_vec();
   expected.sort_unstable();
   assert_eq!(host_native, expected);

   let catalog_ids: HashSet<&str> = EXPECTED_CATALOG_29.iter().map(|e| e.id).collect();
   for spec in &all {
      if spec.id == "noMiddleClickPaste" {
         assert!(spec.hidden);
         continue;
      }
      let is_host = HOST_RESIDENT_NATIVE.contains(&spec.id);
      let is_catalog = catalog_ids.contains(spec.id);
      assert!(
         is_host ^ is_catalog,
         "plugin '{}' must be exclusively host-resident ({is_host}) or catalog ({is_catalog})",
         spec.id
      );
   }
}

#[test]
fn declarative_catalog_preserves_all_29_entries_and_25_setting_keys_verbatim() {
   let actual = catalog::non_native_specs();
   assert_eq!(actual.len(), 29);
   assert_eq!(EXPECTED_CATALOG_29.len(), 29);

   let mut total_settings = 0usize;
   let mut seen_ids = HashSet::new();
   for exp in EXPECTED_CATALOG_29 {
      assert!(seen_ids.insert(exp.id), "duplicate expected id {}", exp.id);
      let spec = find_spec(exp.id).unwrap_or_else(|| panic!("missing catalog spec {}", exp.id));
      assert_eq!(static_plugin_support(spec.id), exp.status, "{}", exp.id);
      assert_eq!(spec.name, exp.name, "{}", exp.id);
      assert_eq!(spec.description, exp.description, "{}", exp.id);
      assert_eq!(spec.authors, exp.authors, "{}", exp.id);
      assert_eq!(spec.tags, exp.tags, "{}", exp.id);
      assert_eq!(spec.required, exp.required, "{}", exp.id);
      assert_eq!(spec.hidden, exp.hidden, "{}", exp.id);
      assert_eq!(spec.requires_restart, exp.requires_restart, "{}", exp.id);
      assert_eq!(spec.default_enabled, exp.default_enabled, "{}", exp.id);
      assert_eq!(spec.dependencies, exp.dependencies, "{}", exp.id);
      assert_eq!(
         spec.settings.len(),
         exp.settings.len(),
         "settings len {}",
         exp.id
      );

      for (s, &(ek, el, ed, err, ref ekind)) in spec.settings.iter().zip(exp.settings.iter()) {
         total_settings += 1;
         assert_eq!(s.key, ek, "{}.{ek} key", exp.id);
         assert_eq!(s.label, el, "{}.{ek} label", exp.id);
         assert_eq!(s.description, ed, "{}.{ek} desc", exp.id);
         assert_eq!(s.requires_restart, err, "{}.{ek} restart", exp.id);
         let akind = match s.kind {
            SettingKind::Bool { default } => ExpectedKind::Bool(default),
            SettingKind::String {
               default,
               placeholder,
            } => ExpectedKind::String(default, placeholder),
            SettingKind::Number {
               default,
               min,
               max,
               step,
               unit,
            } => ExpectedKind::Number(default, min, max, step, unit),
            SettingKind::Select { default, options } => {
               let pairs: Vec<(&str, &str)> = options.iter().map(|o| (o.label, o.value)).collect();
               match ekind {
                  ExpectedKind::Select(exp_default, exp_opts) => {
                     assert_eq!(default, *exp_default, "{}.{ek} select default", exp.id);
                     assert_eq!(pairs.as_slice(), *exp_opts, "{}.{ek} select opts", exp.id);
                  },
                  other => panic!("{}.{ek} expected {other:?}, got Select", exp.id),
               }
               continue;
            },
         };
         assert_eq!(akind, *ekind, "{}.{ek} kind", exp.id);
      }
   }
   assert_eq!(total_settings, 25, "must preserve all 25 SettingDef keys");
}

#[test]
fn retired_native_plugin_directories_are_removed() {
   let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
   for retired in [
      "chat_input",
      "core_api",
      "css_theming",
      "message_pipeline",
      "network_urls",
      "notifications_state",
      "permissions_rpc_dev",
      "ui_rendering_a",
      "ui_rendering_b",
      "voice_audio",
   ] {
      assert!(
         !root.join(retired).exists(),
         "retired native plugin dir must be removed: plugins/{retired}"
      );
   }
}
