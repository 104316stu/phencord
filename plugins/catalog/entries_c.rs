//! Declarative catalog entries (7 specs: `reactErrorDecoder` ..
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
      "revealAllSpoilers",
      "RevealAllSpoilers",
      "Reveal all spoilers in a message by Ctrl-clicking a spoiler, or in the chat with Ctrl+Shift-click",
      ["aerosstube"],
      ["Accessibility", "Chat", "Shortcuts", "Utility"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
      [],
   ),
   spec!(
      "shikiCodeblocks.desktop",
      "ShikiCodeblocks",
      "Brings vscode-style codeblocks into Discord, powered by Shiki",
      ["aerosstube"],
      ["Appearance", "Chat", "Customisation"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::DYNAMIC_THEME.0 | HookCaps::INCOMING_MESSAGE.0),
      [
         s_sel!(
            "theme",
            "Theme",
            "Default themes",
            "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/dark-plus.json",
            [
               (
                  "Dark Plus",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/dark-plus.json"
               ),
               (
                  "Material Candy",
                  "https://raw.githubusercontent.com/millsp/material-candy/master/material-candy.json"
               ),
               (
                  "Andromeeda",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/andromeeda.json"
               ),
               (
                  "Aurora X",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/aurora-x.json"
               ),
               (
                  "Ayu Dark",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/ayu-dark.json"
               ),
               (
                  "Catppuccin Latte",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/catppuccin-latte.json"
               ),
               (
                  "Catppuccin Frappe",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/catppuccin-frappe.json"
               ),
               (
                  "Catppuccin Macchiato",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/catppuccin-macchiato.json"
               ),
               (
                  "Catppuccin Mocha",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/catppuccin-mocha.json"
               ),
               (
                  "Dracula Soft",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/dracula-soft.json"
               ),
               (
                  "Dracula",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/dracula.json"
               ),
               (
                  "Everforest Dark",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/everforest-dark.json"
               ),
               (
                  "Everforest Light",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/everforest-light.json"
               ),
               (
                  "Github Dark Default",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/github-dark-default.json"
               ),
               (
                  "Github Dark Dimmed",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/github-dark-dimmed.json"
               ),
               (
                  "Github Dark High Contrast",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/github-dark-high-contrast.json"
               ),
               (
                  "Github Dark",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/github-dark.json"
               ),
               (
                  "Github Light Default",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/github-light-default.json"
               ),
               (
                  "Github Light High Contrast",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/github-light-high-contrast.json"
               ),
               (
                  "Github Light",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/github-light.json"
               ),
               (
                  "Gruv Box Dark Hard",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/gruvbox-dark-hard.json"
               ),
               (
                  "Gruv Box Dark Medium",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/gruvbox-dark-medium.json"
               ),
               (
                  "Gruv Box Dark Soft",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/gruvbox-dark-soft.json"
               ),
               (
                  "Gruv Box Light Hard",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/gruvbox-light-hard.json"
               ),
               (
                  "Gruv Box Light Medium",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/gruvbox-light-medium.json"
               ),
               (
                  "Gruv Box Light Soft",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/gruvbox-light-soft.json"
               ),
               (
                  "Houston",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/houston.json"
               ),
               (
                  "Kanagawa Dragon",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/kanagawa-dragon.json"
               ),
               (
                  "Kanagawa Lotus",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/kanagawa-lotus.json"
               ),
               (
                  "Kanagawa Wave",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/kanagawa-wave.json"
               ),
               (
                  "Laser Wave",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/laserwave.json"
               ),
               (
                  "Light Plus",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/light-plus.json"
               ),
               (
                  "Material Darker",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/material-theme-darker.json"
               ),
               (
                  "Material Default",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/material-theme.json"
               ),
               (
                  "Material Lighter",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/material-theme-lighter.json"
               ),
               (
                  "Material Ocean",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/material-theme-ocean.json"
               ),
               (
                  "Material Palenight",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/material-theme-palenight.json"
               ),
               (
                  "Min Dark",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/min-dark.json"
               ),
               (
                  "Min Light",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/min-light.json"
               ),
               (
                  "Monokai",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/monokai.json"
               ),
               (
                  "Night Owl",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/night-owl.json"
               ),
               (
                  "Nord",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/nord.json"
               ),
               (
                  "One Dark Pro",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/one-dark-pro.json"
               ),
               (
                  "One Light",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/one-light.json"
               ),
               (
                  "Plastic",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/plastic.json"
               ),
               (
                  "Poimandres",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/poimandres.json"
               ),
               (
                  "Red",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/red.json"
               ),
               (
                  "Rose Pine Dawn",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/rose-pine-dawn.json"
               ),
               (
                  "Rose Pine Moon",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/rose-pine-moon.json"
               ),
               (
                  "Rose Pine",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/rose-pine.json"
               ),
               (
                  "Slack Dark",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/slack-dark.json"
               ),
               (
                  "Slack Ochin",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/slack-ochin.json"
               ),
               (
                  "Snazzy Light",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/snazzy-light.json"
               ),
               (
                  "Solarized Dark",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/solarized-dark.json"
               ),
               (
                  "Solarized Light",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/solarized-light.json"
               ),
               (
                  "Synthwave84",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/synthwave-84.json"
               ),
               (
                  "Tokyo Night",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/tokyo-night.json"
               ),
               (
                  "Vesper",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/vesper.json"
               ),
               (
                  "Vitesse Black",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/vitesse-black.json"
               ),
               (
                  "Vitesse Dark",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/vitesse-dark.json"
               ),
               (
                  "Vitesse Light",
                  "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/vitesse-light.json"
               )
            ],
            false
         ),
         s_str!(
            "customTheme",
            "Custom Theme",
            "A link to a custom vscode theme",
            "",
            "https://.../theme.json",
            false
         ),
         s_sel!(
            "tryDiscordHighlighter",
            "Try Discord's highlighter",
            "Use the more lightweight default Discord highlighter and theme.",
            "SECONDARY",
            [
               ("Never", "NEVER"),
               ("Prefer Shiki instead of Discord's highlighter", "SECONDARY"),
               ("Prefer Discord's highlighter instead of Shiki", "PRIMARY"),
               ("Always", "ALWAYS")
            ],
            false
         ),
         s_sel!(
            "useDevIcon",
            "Use Dev Icon",
            "How to show language icons on codeblocks",
            "GREYSCALE",
            [
               ("Disabled", "DISABLED"),
               ("Colorless", "GREYSCALE"),
               ("Colored", "COLOR")
            ],
            false
         ),
         s_num!(
            "bgOpacity",
            "Bg Opacity",
            "Background opacity",
            100.0,
            0.0,
            100.0,
            5.0,
            "%",
            false
         ),
      ],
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
      "vencordToolbox",
      "VencordToolbox",
      "Adds a button to the titlebar that houses Vencord quick actions",
      ["aerosstube"],
      ["Utility", "Developers"],
      (false, false, false, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [s_bool!(
         "showPluginMenu",
         "Show Plugin Menu",
         "Show the plugins menu in the toolbox",
         true,
         false
      ),],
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
