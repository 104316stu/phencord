//! Declarative catalog entries (13 specs: `fixCodeblockGap` .. `pinDms`).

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
      "Allows you to use Tenor or Giphy GIF search instead of Klipy",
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
      "imageZoom",
      "ImageZoom",
      "Lets you zoom in to images and gifs. Use scroll wheel to zoom in and shift + scroll wheel to increase lens radius / size",
      ["aerosstube"],
      ["Media", "Utility"],
      (false, false, true, false),
      [],
      HookCaps(HookCaps::DYNAMIC_THEME.0 | HookCaps::LOCAL_STORE.0),
      [
         s_bool!(
            "saveZoomValues",
            "Save Zoom Values",
            "Whether to save zoom and lens size values",
            true,
            false
         ),
         s_bool!(
            "invertScroll",
            "Invert Scroll",
            "Invert scroll",
            true,
            false
         ),
         s_bool!(
            "nearestNeighbour",
            "Nearest Neighbour",
            "Use Nearest Neighbour Interpolation when scaling images",
            false,
            false
         ),
         s_bool!("square", "Square", "Make the lens square", false, false),
         s_num!(
            "zoom",
            "Zoom",
            "Zoom of the lens",
            2.0,
            1.0,
            50.0,
            0.5,
            "x",
            false
         ),
         s_num!(
            "size",
            "Size",
            "Radius / Size of the lens",
            100.0,
            50.0,
            1000.0,
            25.0,
            "px",
            false
         ),
         s_num!(
            "zoomSpeed",
            "Zoom Speed",
            "How fast the zoom / lens size changes",
            0.5,
            0.1,
            5.0,
            0.1,
            "x",
            false
         ),
      ],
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
      "messageClickActions",
      "MessageClickActions",
      "Hold Backspace and click to delete, double click to edit/reply",
      ["aerosstube"],
      ["Chat", "Shortcuts"],
      (false, false, false, false),
      [],
      HookCaps(HookCaps::DYNAMIC_THEME.0 | HookCaps::LOCAL_STORE.0),
      [
         s_bool!(
            "enableDeleteOnClick",
            "Enable Delete On Click",
            "Enable delete on click while holding backspace",
            true,
            false
         ),
         s_bool!(
            "enableDoubleClickToEdit",
            "Enable Double Click To Edit",
            "Enable double click to edit",
            true,
            false
         ),
         s_bool!(
            "enableDoubleClickToReply",
            "Enable Double Click To Reply",
            "Enable double click to reply",
            true,
            false
         ),
         s_bool!(
            "requireModifier",
            "Require Modifier",
            "Only do double click actions when shift/ctrl is held",
            false,
            false
         ),
      ],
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
