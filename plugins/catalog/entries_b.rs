//! Declarative catalog entries (30 specs: `fixCodeblockGap` .. `previewMessage`).

use crate::plugins::api::{HookCaps, PluginSpec};

pub(super) static SPECS: &[PluginSpec] = &[
   spec!(
      "fixCodeblockGap", "FixCodeblockGap",
      "Removes the gap between codeblocks and text below it",
      ["aerosstube"], ["Appearance"], (false, false, false, false), [], HookCaps::DYNAMIC_THEME, [],
   ),
   spec!(
      "fixSpotifyEmbeds.desktop", "FixSpotifyEmbeds",
      "Fixes spotify embeds being incredibly loud by letting you customise the volume",
      ["aerosstube"], ["Media", "Customisation"], (false, false, false, false), [], HookCaps::NONE, [
      s_num!("volume", "Volume", "The volume % to set for spotify embeds. Anything above 10% is veeeery loud", 10.0, 0.0, 100.0, 5.0, "%", false),
      ],
   ),
   spec!(
      "forceOwnerCrown", "ForceOwnerCrown",
      "Force the owner crown next to usernames even if the server is large.",
      ["aerosstube"], ["Roles", "Appearance", "Servers"], (false, false, true, false), [], HookCaps::DYNAMIC_THEME, [],
   ),
   spec!(
      "friendInvites", "FriendInvites",
      "Create and manage friend invite links via slash commands (/create friend invite, /view friend invites, /revoke friend invites).",
      ["aerosstube"], ["Friends", "Commands"], (false, false, false, false), [], HookCaps::NONE, [],
   ),
   spec!(
      "gifProviderSwitcher", "GifProviderSwitcher",
      "Allows you to use Tenor or Giphy GIF search instead of Klipy",
      ["aerosstube"], ["Media", "Chat", "Emotes"], (false, false, false, false), [], HookCaps(
      HookCaps::OUTGOING_MESSAGE.0 | HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0,
   ), [
      s_sel!("provider", "Provider", "The provider to use. You can also change this directly in the GIF picker", "tenor", [("Tenor", "tenor"), ("Giphy", "giphy"), ("Klipy", "klipy")], false),
      ],
   ),
   spec!(
      "greetStickerPicker", "GreetStickerPicker",
      "Allows you to use any greet sticker instead of only the random one by right-clicking the 'Wave to say hi!' button",
      ["aerosstube"], ["Emotes", "Customisation"], (false, false, false, false), [], HookCaps(HookCaps::OUTGOING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0), [
      s_sel!("greetMode", "Greet Mode", "Choose the greet mode", "Greet", [("Greet (you can only greet 3 times)", "Greet"), ("Normal Message (you can greet spam)", "Message")], false),
      ],
   ),
   spec!(
      "imageFilename", "ImageFilename",
      "Display the file name of images & GIFs as a tooltip when hovering over them",
      ["aerosstube"], ["Media", "Utility"], (false, false, false, false), [], HookCaps(HookCaps::DYNAMIC_THEME.0), [
      s_bool!("showFullUrl", "Show Full Url", "Show the full URL of the image instead of just the file name. Always enabled for GIFs because they usually have no meaningful file name", false, false),
      ],
   ),
   spec!(
      "imageLink", "ImageLink",
      "Never hide image links in messages, even if it's the only content",
      ["aerosstube"], ["Media", "Appearance"], (false, false, false, false), [], HookCaps::NONE, [],
   ),
   spec!(
      "imageZoom", "ImageZoom",
      "Lets you zoom in to images and gifs. Use scroll wheel to zoom in and shift + scroll wheel to increase lens radius / size",
      ["aerosstube"], ["Media", "Utility"], (false, false, true, false), [], HookCaps(HookCaps::DYNAMIC_THEME.0 | HookCaps::LOCAL_STORE.0), [
      s_bool!("saveZoomValues", "Save Zoom Values", "Whether to save zoom and lens size values", true, false),
      s_bool!("invertScroll", "Invert Scroll", "Invert scroll", true, false),
      s_bool!("nearestNeighbour", "Nearest Neighbour", "Use Nearest Neighbour Interpolation when scaling images", false, false),
      s_bool!("square", "Square", "Make the lens square", false, false),
      s_num!("zoom", "Zoom", "Zoom of the lens", 2.0, 1.0, 50.0, 0.5, "x", false),
      s_num!("size", "Size", "Radius / Size of the lens", 100.0, 50.0, 1000.0, 25.0, "px", false),
      s_num!("zoomSpeed", "Zoom Speed", "How fast the zoom / lens size changes", 0.5, 0.1, 5.0, 0.1, "x", false),
      ],
   ),
   spec!(
      "implicitRelationships", "ImplicitRelationships",
      "Shows your implicit relationships in the Friends tab.",
      ["aerosstube"], ["Friends", "Servers"], (false, false, false, false), [], HookCaps(HookCaps::GATEWAY.0 | HookCaps::LOCAL_STORE.0), [
      s_bool!("sortByAffinity", "Sort By Affinity", "Whether to sort implicit relationships by their affinity to you.", true, true),
      ],
   ),
   spec!(
      "jumpToTop", "JumpToTop",
      "Adds a button to jump to the first message in a channel",
      ["aerosstube"], ["Chat", "Utility"], (false, false, true, false), [], HookCaps::DYNAMIC_THEME, [],
   ),
   spec!(
      "mentionAvatars", "MentionAvatars",
      "Shows user avatars and role icons inside mentions",
      ["aerosstube"], ["Appearance", "Customisation"], (false, false, true, false), [], HookCaps::DYNAMIC_THEME, [
      s_bool!("showAtSymbol", "Show @ Symbol", "Whether the the @ symbol should be displayed on user mentions", true, false),
      ],
   ),
   spec!(
      "messageClickActions", "MessageClickActions",
      "Hold Backspace and click to delete, double click to edit/reply",
      ["aerosstube"], ["Chat", "Shortcuts"], (false, false, false, false), [], HookCaps(HookCaps::DYNAMIC_THEME.0 | HookCaps::LOCAL_STORE.0), [
      s_bool!("enableDeleteOnClick", "Enable Delete On Click", "Enable delete on click while holding backspace", true, false),
      s_bool!("enableDoubleClickToEdit", "Enable Double Click To Edit", "Enable double click to edit", true, false),
      s_bool!("enableDoubleClickToReply", "Enable Double Click To Reply", "Enable double click to reply", true, false),
      s_bool!("requireModifier", "Require Modifier", "Only do double click actions when shift/ctrl is held", false, false),
      ],
   ),
   spec!(
      "mutedServersActivityBadge", "MutedServersActivityBadge",
      "Keeps the servers activity badge visible even when server is muted.",
      ["aerosstube"], ["Servers", "Appearance", "Activity", "Voice"], (false, false, true, false), [], HookCaps::DYNAMIC_THEME, [],
   ),
   spec!(
      "mutualGroupDMs", "MutualGroupDMs",
      "Shows mutual group dms in profiles",
      ["aerosstube"], ["Friends", "Appearance"], (false, false, false, false), [], HookCaps(
      HookCaps::DYNAMIC_THEME.0 | HookCaps::INCOMING_MESSAGE.0 | HookCaps::LOCAL_STORE.0,
   ), [],
   ),
   spec!(
      "noBlockedMessages", "NoBlockedMessages",
      "Hides all blocked/ignored messages from chat completely",
      ["aerosstube"], ["Accessibility", "Chat"], (false, false, false, false), [], HookCaps(HookCaps::DYNAMIC_THEME.0), [
      s_bool!("ignoreMessages", "Ignore Messages", "Completely ignores incoming messages from blocked and ignored (if enabled) users", false, true),
      s_bool!("applyToIgnoredUsers", "Apply To Ignored Users", "Additionally apply to 'ignored' users", true, false),
      ],
   ),
   spec!(
      "noDevtoolsWarning", "NoDevtoolsWarning",
      "Disables the 'HOLD UP' banner in the console. As a side effect, also prevents Discord from hiding your token, which prevents random logouts.",
      ["aerosstube"], ["Developers", "Console"], (false, false, true, false), [], HookCaps::NONE, [],
   ),
   spec!(
      "noOnboardingDelay", "NoOnboardingDelay",
      "Skips the slow and annoying onboarding delay",
      ["aerosstube"], ["Utility", "Servers"], (false, false, true, false), [], HookCaps::DYNAMIC_THEME, [],
   ),
   spec!(
      "noPendingCount", "NoPendingCount",
      "Removes the ping count of incoming friend requests, message requests, and nitro offers.",
      ["aerosstube"], ["Notifications", "Appearance"], (false, false, true, false), [], HookCaps::DYNAMIC_THEME, [
      s_bool!("hideFriendRequestsCount", "Hide Friend Requests Count", "Hide incoming friend requests count", true, true),
      s_bool!("hideMessageRequestsCount", "Hide Message Requests Count", "Hide message requests count", true, true),
      s_bool!("hidePremiumOffersCount", "Hide Premium Offers Count", "Hide nitro offers count", true, true),
      ],
   ),
   spec!(
      "noProfileThemes", "NoProfileThemes",
      "Completely removes Nitro profile themes from everyone but yourself",
      ["aerosstube"], ["Appearance"], (false, false, false, false), [], HookCaps::DYNAMIC_THEME.union(HookCaps::INCOMING_MESSAGE), [],
   ),
   spec!(
      "noServerEmojis", "NoServerEmojis",
      "Do not show server emojis in the autocomplete menu.",
      ["aerosstube"], ["Emotes", "Servers"], (false, false, true, false), [], HookCaps::DYNAMIC_THEME, [
      s_sel!("shownEmojis", "Shown Emojis", "The types of emojis to show in the autocomplete menu.", "onlyUnicode", [("Only unicode emojis", "onlyUnicode"), ("Unicode emojis and server emojis from current server", "currentServer"), ("Unicode emojis and all server emojis (Discord default)", "all")], false),
      ],
   ),
   spec!(
      "oneko", "oneko",
      "cat follow mouse (real)",
      ["aerosstube"], ["Fun", "Appearance"], (false, false, false, false), [], HookCaps::DYNAMIC_THEME, [],
   ),
   spec!(
      "overrideForumDefaults", "OverrideForumDefaults",
      "Allows you to override default forum layout/sort order. you can still change it on a per-channel basis",
      ["aerosstube"], ["Servers", "Organisation", "Customisation"], (false, false, true, false), [], HookCaps::DYNAMIC_THEME, [
      s_sel!("defaultLayout", "Default Layout", "Which layout to use as default", "1", [("List", "1"), ("Gallery", "2")], false),
      s_sel!("defaultSortOrder", "Default Sort Order", "Which sort order to use as default", "0", [("Recently Active", "0"), ("Date Posted", "1")], false),
      ],
   ),
   spec!(
      "pauseInvitesForever", "PauseInvitesForever",
      "Brings back the option to pause invites indefinitely that stupit Discord removed.",
      ["aerosstube"], ["Servers"], (false, false, true, false), [], HookCaps::DYNAMIC_THEME, [],
   ),
   spec!(
      "permissionFreeWill", "PermissionFreeWill",
      "Disables the client-side restrictions for channel permission management.",
      ["aerosstube"], ["Servers", "Roles"], (false, false, true, false), [], HookCaps::DYNAMIC_THEME, [
      s_bool!("lockout", "Lockout", "Bypass the permission lockout prevention (\"Pretty sure you don't want to do this\")", true, true),
      s_bool!("onboarding", "Onboarding", "Bypass the onboarding requirements (\"Making this change will make your server incompatible [...]\")", true, true),
      ],
   ),
   spec!(
      "permissionsViewer", "PermissionsViewer",
      "View the permissions a user or channel has, and the roles of a server",
      ["aerosstube"], ["Servers", "Roles", "Utility"], (false, false, false, false), [], HookCaps::GATEWAY.union(HookCaps::DYNAMIC_THEME), [
      s_sel!("permissionsSortOrder", "Permissions Sort Order", "The sort method used for defining which role grants an user a certain permission", "0", [("Highest Role", "0"), ("Lowest Role", "1")], false),
      ],
   ),
   spec!(
      "petpet", "petpet",
      "Adds a /petpet slash command to create headpet gifs from any image",
      ["aerosstube"], ["Fun", "Commands"], (false, false, false, false), [], HookCaps::OUTGOING_MESSAGE, [],
   ),
   spec!(
      "pictureInPicture", "PictureInPicture",
      "Adds picture in picture to videos (next to the Download button)",
      ["aerosstube"], ["Media", "Utility"], (false, false, true, false), [], HookCaps::DYNAMIC_THEME, [
      s_bool!("loop", "Loop", "Whether to make the PiP video loop or not", true, false),
      ],
   ),
   spec!(
      "pinDms", "PinDMs",
      "Discord already has this: right-click a DM and pin it.",
      ["aerosstube"], ["Friends", "Organisation"], (false, false, false, false), [], HookCaps::NONE, [],
   ),
   spec!(
      "previewMessage", "PreviewMessage",
      "Lets you preview your message before sending it.",
      ["aerosstube"], ["Chat", "Utility"], (false, false, false, false), [], HookCaps(
      HookCaps::OUTGOING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0 | HookCaps::LOCAL_STORE.0,
   ), [],
   ),
];
