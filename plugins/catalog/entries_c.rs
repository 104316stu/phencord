//! Declarative catalog entries (28 specs: `quickReply` .. `voiceMessages`).

use crate::plugins::api::{
   HookCaps,
   PluginSpec,
};

pub(super) static SPECS: &[PluginSpec] = &[
   spec!(
      "quickReply",
      "QuickReply",
      "Reply to (ctrl + up/down) and edit (ctrl + shift + up/down) messages via keybinds",
      ["aerosstube"],
      ["Chat", "Shortcuts"],
      (false, false, false, false),
      [],
      HookCaps(
         HookCaps::OUTGOING_MESSAGE.0
            | HookCaps::INCOMING_MESSAGE.0
            | HookCaps::DYNAMIC_THEME.0
            | HookCaps::LOCAL_STORE.0,
      ),
      [
         s_sel!(
            "shouldMention",
            "Should Mention",
            "Ping reply by default",
            "2",
            [
               ("Follow NoReplyMention plugin (if enabled)", "2"),
               ("Enabled", "1"),
               ("Disabled", "0")
            ],
            false
         ),
         s_bool!(
            "ignoreBlockedAndIgnored",
            "Ignore Blocked And Ignored",
            "Ignore messages by blocked/ignored users when navigating",
            true,
            false
         ),
      ],
   ),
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
      "readAllNotificationsButton",
      "ReadAllNotificationsButton",
      "Read all server notifications with a single button click!",
      ["aerosstube"],
      ["Notifications", "Shortcuts"],
      (false, false, false, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [],
   ),
   spec!(
      "replyTimestamp",
      "ReplyTimestamp",
      "Shows a timestamp on replied-message previews",
      ["aerosstube"],
      ["Chat", "Appearance"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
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
      "reverseImageSearch",
      "ReverseImageSearch",
      "Adds ImageSearch to image context menus",
      ["aerosstube"],
      ["Media", "Utility"],
      (false, false, false, false),
      [],
      HookCaps::OUTGOING_MESSAGE,
      [],
   ),
   spec!(
      "reviewDB",
      "ReviewDB",
      "Review other users (Adds a new settings to profiles)",
      ["aerosstube"],
      ["Friends", "Servers"],
      (false, false, false, false),
      [],
      HookCaps(
         HookCaps::OUTGOING_MESSAGE.0
            | HookCaps::DYNAMIC_THEME.0
            | HookCaps::LOCAL_STORE.0
            | HookCaps::NOTIFICATIONS.0,
      ),
      [
         s_str!(
            "authorize",
            "Authorize",
            "",
            "",
            "ReviewDB authorization token",
            false
         ),
         s_bool!(
            "notifyReviews",
            "Notify Reviews",
            "Notify about new reviews on startup",
            true,
            false
         ),
         s_bool!(
            "showWarning",
            "Show Warning",
            "Display warning to be respectful at the top of the reviews list",
            true,
            false
         ),
         s_bool!(
            "hideTimestamps",
            "Hide Timestamps",
            "Hide timestamps on reviews",
            false,
            false
         ),
         s_bool!(
            "hideBlockedUsers",
            "Hide Blocked Users",
            "Hide reviews from blocked users",
            true,
            false
         ),
         s_str!(
            "buttons",
            "Buttons",
            "",
            "",
            "ReviewDB profile action",
            false
         ),
      ],
   ),
   spec!(
      "roleColorEverywhere",
      "RoleColorEverywhere",
      "Adds the top role color anywhere possible",
      ["aerosstube"],
      ["Roles", "Appearance"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [
         s_bool!(
            "chatMentions",
            "Chat Mentions",
            "Show role colors in chat mentions (including in the message box)",
            true,
            true
         ),
         s_bool!(
            "memberList",
            "Member List",
            "Show role colors in member list role headers",
            true,
            true
         ),
         s_bool!(
            "voiceUsers",
            "Voice Users",
            "Show role colors in the voice chat user list",
            true,
            true
         ),
         s_bool!(
            "reactorsList",
            "Reactors List",
            "Show role colors in the reactors list",
            true,
            true
         ),
         s_bool!(
            "pollResults",
            "Poll Results",
            "Show role colors in the poll results",
            true,
            true
         ),
         s_bool!(
            "colorChatMessages",
            "Color Chat Messages",
            "Color chat messages based on the author's role color",
            false,
            true
         ),
         s_num!(
            "messageSaturation",
            "Message Saturation",
            "Intensity of message coloring.",
            30.0,
            0.0,
            100.0,
            1.0,
            "%",
            false
         ),
      ],
   ),
   spec!(
      "serverListIndicators",
      "ServerListIndicators",
      "Add online friend count or server count in the server list",
      ["aerosstube"],
      ["Servers", "Appearance"],
      (false, false, false, false),
      [],
      HookCaps::GATEWAY.union(HookCaps::DYNAMIC_THEME),
      [s_sel!(
         "mode",
         "Mode",
         "Mode",
         "2",
         [
            ("Only online friend count", "2"),
            ("Only server count", "1"),
            ("Both server and online friend counts", "3")
         ],
         false
      ),],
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
      "showConnections",
      "ShowConnections",
      "Show connected accounts in user popouts and the DM sidebar",
      ["aerosstube"],
      ["Friends", "Appearance"],
      (false, false, false, false),
      [],
      HookCaps::GATEWAY.union(HookCaps::DYNAMIC_THEME),
      [
         s_num!(
            "iconSize",
            "Icon Size",
            "Icon size (px)",
            32.0,
            8.0,
            128.0,
            1.0,
            "px",
            false
         ),
         s_sel!(
            "iconSpacing",
            "Icon Spacing",
            "Icon margin",
            "1",
            [("Compact", "0"), ("Cozy", "1"), ("Roomy", "2")],
            false
         ),
      ],
   ),
   spec!(
      "showHiddenChannels",
      "ShowHiddenChannels",
      "Shows hidden channels. Discord heavily limited this functionality. More info in the plugin settings.",
      ["aerosstube"],
      ["Servers", "Utility"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [
         s_sel!(
            "channelFilter",
            "Channel Filter",
            "Which hidden channels to show. Other hidden channels only show their name and topic if Discord didn't hide them, but in voice channels you can still see who's connected.",
            "0",
            [
               ("All hidden channels", "0"),
               ("Only voice and stage channels", "1"),
               ("Only voice and stage channels with users connected", "2")
            ],
            true
         ),
         s_sel!(
            "showMode",
            "Show Mode",
            "The mode used to display hidden channels.",
            "0",
            [
               ("Plain style with Lock Icon instead", "0"),
               ("Muted style with hidden eye icon on the right", "1")
            ],
            true
         ),
      ],
   ),
   spec!(
      "showHiddenThings",
      "ShowHiddenThings",
      "Displays various hidden & moderator-only things regardless of permissions.",
      ["aerosstube"],
      ["Servers", "Utility"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [
         s_bool!(
            "showTimeouts",
            "Show Timeouts",
            "Show member timeout icons in chat.",
            true,
            true
         ),
         s_bool!(
            "showInvitesPaused",
            "Show Invites Paused",
            "Show the invites paused tooltip in the server list.",
            true,
            true
         ),
         s_bool!(
            "showModView",
            "Show Mod View",
            "Show the member mod view context menu item in all servers.",
            true,
            true
         ),
      ],
   ),
   spec!(
      "showTimeoutDuration",
      "ShowTimeoutDuration",
      "Shows how much longer a user's timeout will last, either in the timeout icon tooltip or next to it",
      ["aerosstube"],
      ["Servers", "Utility"],
      (false, false, false, false),
      [],
      HookCaps::INCOMING_MESSAGE.union(HookCaps::DYNAMIC_THEME),
      [s_sel!(
         "displayStyle",
         "Display Style",
         "How to display the timeout duration",
         "ssalggnikool",
         [
            ("In the Tooltip", "tooltip"),
            ("Next to the timeout icon", "ssalggnikool")
         ],
         false
      ),],
   ),
   spec!(
      "silentMessageToggle",
      "SilentMessageToggle",
      "Adds a button to the chat bar to toggle sending a silent message.",
      ["aerosstube"],
      ["Chat", "Utility"],
      (false, false, false, false),
      [],
      HookCaps::OUTGOING_MESSAGE,
      [
         s_bool!(
            "persistState",
            "Persist State",
            "Whether to persist the state of the silent message toggle when changing channels",
            false,
            false
         ),
         s_bool!(
            "autoDisable",
            "Auto Disable",
            "Automatically disable the silent message toggle again after sending one",
            true,
            false
         ),
      ],
   ),
   spec!(
      "sortFriendRequests",
      "SortFriendRequests",
      "Sorts friend requests by date of receipt",
      ["aerosstube"],
      ["Friends", "Organisation"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [s_bool!(
         "showDates",
         "Show Dates",
         "Show dates on friend requests",
         false,
         true
      ),],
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
      "translate",
      "Translate",
      "Translate messages with Google Translate, DeepL or Kagi.",
      ["aerosstube"],
      ["Chat", "Utility"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::OUTGOING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
      [
         s_str!(
            "receivedInput",
            "Received Input",
            "Language incoming messages are translated from",
            "auto",
            "auto",
            false
         ),
         s_str!(
            "receivedOutput",
            "Received Output",
            "Language incoming messages are translated to",
            "en",
            "en",
            false
         ),
         s_str!(
            "sentInput",
            "Sent Input",
            "Language your messages are translated from",
            "auto",
            "auto",
            false
         ),
         s_str!(
            "sentOutput",
            "Sent Output",
            "Language your messages are translated to",
            "en",
            "en",
            false
         ),
         s_sel!(
            "service",
            "Service",
            "Translation provider",
            "google",
            [
               ("Google Translate", "google"),
               ("DeepL Free — API key required", "deepl"),
               ("DeepL Pro — API key required", "deepl-pro"),
               ("Kagi Translate — API key required", "kagi")
            ],
            false
         ),
         s_str!(
            "deeplApiKey",
            "DeepL API Key",
            "Your DeepL API key (from deepl.com/your-account)",
            "",
            "DeepL API key",
            false
         ),
         s_str!(
            "kagiSession",
            "Kagi Session",
            "Your Kagi session token (from kagi.com/settings?p=user_details)",
            "",
            "Kagi session token",
            false
         ),
         s_bool!(
            "autoTranslate",
            "Auto Translate",
            "Automatically translate your messages before sending. You can also Shift+click or right-click the translate button to toggle this",
            false,
            false
         ),
         s_bool!(
            "showAutoTranslateTooltip",
            "Show Auto Translate Tooltip",
            "Show a tooltip on the chat bar button when a message is auto-translated",
            true,
            false
         ),
         s_str!(
            "manageTranslateSettings",
            "Manage Translate Settings",
            "",
            "",
            "Translate settings",
            false
         ),
      ],
   ),
   spec!(
      "unlockedAvatarZoom",
      "UnlockedAvatarZoom",
      "Allows you to zoom in further in the image crop tool when changing your avatar",
      ["aerosstube"],
      ["Media", "Utility"],
      (false, false, true, false),
      [],
      HookCaps::DYNAMIC_THEME,
      [s_num!(
         "zoomMultiplier",
         "Zoom Multiplier",
         "Zoom multiplier",
         4.0,
         1.0,
         16.0,
         0.5,
         "x",
         false
      ),],
   ),
   spec!(
      "userMessagesPronouns",
      "UserMessagesPronouns",
      "Adds pronouns to chat user messages",
      ["aerosstube"],
      ["Chat", "Appearance"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0 | HookCaps::LOCAL_STORE.0,),
      [
         s_sel!(
            "pronounsFormat",
            "Pronouns Format",
            "The format for pronouns to appear in chat",
            "LOWERCASE",
            [("Lowercase", "LOWERCASE"), ("Capitalized", "CAPITALIZED")],
            false
         ),
         s_bool!(
            "showSelf",
            "Show Self",
            "Enable or disable showing pronouns for yourself",
            true,
            false
         ),
      ],
   ),
   spec!(
      "usrbg",
      "USRBG",
      "Displays user banners from USRBG, allowing anyone to get a banner without Nitro",
      ["aerosstube"],
      ["Appearance", "Customisation"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0 | HookCaps::LOCAL_STORE.0,),
      [
         s_sel!(
            "nitroFirst",
            "Nitro First",
            "Banner to use if both Nitro and USRBG banners are present",
            "true",
            [("Nitro banner", "true"), ("USRBG banner", "false")],
            false
         ),
         s_bool!(
            "voiceBackground",
            "Voice Background",
            "Use USRBG banners as voice chat backgrounds",
            true,
            true
         ),
      ],
   ),
   spec!(
      "validReply",
      "ValidReply",
      "Fixes \"Message could not be loaded\" upon hovering over the reply",
      ["aerosstube"],
      ["Chat", "Utility"],
      (false, false, false, false),
      [],
      HookCaps::NONE,
      [],
   ),
   spec!(
      "validUser",
      "ValidUser",
      "Fix mentions for unknown users showing up as '@unknown-user' (hover over a mention to fix it)",
      ["aerosstube"],
      ["Chat", "Utility"],
      (false, false, false, false),
      [],
      HookCaps::NONE,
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
      "viewIcons",
      "ViewIcons",
      "Makes avatars and banners in user profiles clickable, adds View Icon/Banner/Avatar Decoration entries in the user, server and group channel context menu.",
      ["aerosstube"],
      ["Media", "Servers", "Appearance"],
      (false, false, false, false),
      [],
      HookCaps::GATEWAY
         .union(HookCaps::INCOMING_MESSAGE)
         .union(HookCaps::DYNAMIC_THEME),
      [
         s_sel!(
            "format",
            "Format",
            "Choose the image format to use for non-animated images. Animated images will always use .webp",
            "webp",
            [("webp", "webp"), ("png", "png"), ("jpg", "jpg")],
            false
         ),
         s_sel!(
            "imgSize",
            "Image Size",
            "The image size to use",
            "1024",
            [
               ("128", "128"),
               ("256", "256"),
               ("512", "512"),
               ("1024", "1024"),
               ("2048", "2048"),
               ("4096", "4096")
            ],
            false
         ),
      ],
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
   spec!(
      "voiceMessages",
      "VoiceMessages",
      "Allows you to send voice messages like on mobile. To do so, right click the upload button and click Send Voice Message",
      ["aerosstube"],
      ["Voice"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
      [
         s_bool!(
            "noiseSuppression",
            "Noise Suppression",
            "Noise Suppression",
            true,
            false
         ),
         s_bool!(
            "echoCancellation",
            "Echo Cancellation",
            "Echo Cancellation",
            true,
            false
         ),
      ],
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
