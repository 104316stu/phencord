//! Native Discord Phoenix runtime support status classification for built-in plugins.
//!
//! Tracks which visible Vencord-ported plugins do not yet have a native GPUI hook or target
//! Electron/React/paywall features unavailable on Discord Phoenix so the Plugins UI marks them
//! clearly instead of silently showing empty toggles.

use super::registry::canonical_plugin_id;

/// Runtime support tier for a built-in Phencord plugin on Discord Phoenix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginSupport {
    /// Works natively on Discord Phoenix (binary/bus/OS/UI/ManaTheme hook).
    Native,
    /// No native Discord Phoenix GPUI hook yet (CSS/config placeholder only).
    NotYetWorking,
    /// Targets Electron/Chromium/React DevTools or an intentionally unsupported bypass.
    UnsupportedOnPhoenix,
    /// Discord Phoenix already has the feature itself, the plugin adds nothing.
    BuiltIntoDiscord,
}

impl PluginSupport {
    /// Returns `true` when the plugin has an active native implementation on Discord Phoenix.
    pub const fn is_working(self) -> bool {
        matches!(self, Self::Native)
    }

    /// Short badge text rendered on plugin cards for non-working plugins.
    pub const fn card_badge(self) -> Option<&'static str> {
        match self {
            Self::Native => None,
            Self::NotYetWorking => Some("Not working yet"),
            Self::UnsupportedOnPhoenix => Some("Unsupported on Phoenix"),
            Self::BuiltIntoDiscord => Some("Built into Discord"),
        }
    }

    /// Detailed warning card `(title, body)` rendered inside the plugin info/settings modal.
    pub const fn modal_notice(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Native => None,
            Self::NotYetWorking => Some((
                "Not working yet",
                "This plugin does not have a native Discord Phoenix GPUI hook yet, so enabling it will not change the Discord interface.",
            )),
            Self::UnsupportedOnPhoenix => Some((
                "Unsupported on Discord Phoenix",
                "This plugin targets Electron/React DevTools or an intentionally unsupported bypass and has no effect on Discord Phoenix.",
            )),
            Self::BuiltIntoDiscord => Some((
                "Built into Discord",
                "Discord Phoenix already has this feature, so enabling the plugin changes nothing. Its description says where to find it.",
            )),
        }
    }
}

/// Plugins that target Electron/Chromium/React DevTools or intentionally unsupported bypasses.
pub const UNSUPPORTED_ON_PHOENIX_IDS: &[&str] = &[
    "consoleJanitor",
    "consoleShortcuts",
    "crashHandler",
    "f8break",
    "fixCodeblockGap",
    "noDevtoolsWarning",
    "permissionFreeWill",
    "reactErrorDecoder",
    "spotifyCrack",
    "themeAttributes",
];

/// UI plugins that currently only emit CSS/config without a native Discord Phoenix GPUI hook.
pub const NOT_YET_WORKING_IDS: &[&str] = &[
    "_api/badges",
    "_api/contextMenu",
    "_api/notices",
    "_core/concatenatedComponentExtractor",
    "_core/fixDiscordCss",
    "accountPanelServerProfile",
    "addAttachments",
    "alwaysAnimate",
    "alwaysTrust",
    "betterFolders",
    "betterGifPicker",
    "betterRoleContext",
    "betterRoleDot",
    "betterSearch",
    "betterSessions",
    "betterSettings",
    "betterUploadButton",
    "betterYoutubeEmbeds.desktop",
    "biggerStreamPreview",
    "callTimer",
    "characterCounter",
    "colorSighted",
    "copyEmojiMarkdown",
    "copyFileContents",
    "dearrow",
    "decor",
    "directFileDownload.desktop",
    "dontRoundMyTimestamps",
    "editUsers",
    "expressionManager",
    "fakeProfileThemes",
    "favEmojiFirst",
    "fixSpotifyEmbeds.desktop",
    "forceOwnerCrown",
    "friendInvites",
    "fullSearchContext",
    "gifPaste",
    "gifProviderSwitcher",
    "greetStickerPicker",
    "imageFilename",
    "imageLink",
    "imageZoom",
    "implicitRelationships",
    "jumpToTop",
    "keepCurrentChannel",
    "mentionAvatars",
    "messageClickActions",
    "moreQuickReactions",
    "mutedServersActivityBadge",
    "mutualGroupDMs",
    "newGuildSettings",
    "noBlockedMessages",
    "noMaskedUrlPaste",
    "noOnboardingDelay",
    "noPendingCount",
    "noProfileThemes",
    "noServerEmojis",
    "noUnblockToJump",
    "oneko",
    "overrideForumDefaults",
    "pauseInvitesForever",
    "permissionsViewer",
    "petpet",
    "pictureInPicture",
    "plainFolderIcon",
    "previewMessage",
    "quickMention",
    "quickReply",
    "readAllNotificationsButton",
    "replyTimestamp",
    "revealAllSpoilers",
    "reverseImageSearch",
    "reviewDB",
    "roleColorEverywhere",
    "serverListIndicators",
    "shikiCodeblocks.desktop",
    "showAllMessageButtons",
    "showConnections",
    "showHiddenChannels",
    "showHiddenThings",
    "showTimeoutDuration",
    "silentMessageToggle",
    "sortFriendRequests",
    "stickerPaste",
    "streamerModeOnStream",
    "superReactionTweaks",
    "translate",
    "typingIndicator",
    "typingTweaks",
    "unlockedAvatarZoom",
    "unsuppressEmbeds",
    "userMessagesPronouns",
    "usrbg",
    "validReply",
    "validUser",
    "vencordToolbox",
    "viewIcons",
    "viewRaw",
    "voiceMessages",
    "whoReacted",
];

/// Plugins whose feature Discord Phoenix already has on its own.
pub const BUILT_INTO_DISCORD_IDS: &[&str] = &["copyUserURLs", "pinDms", "voiceDownload"];

/// Returns the current Discord Phoenix native support status for `plugin_id`.
pub fn plugin_support(plugin_id: &str) -> PluginSupport {
    let cid = canonical_plugin_id(plugin_id);
    if UNSUPPORTED_ON_PHOENIX_IDS.contains(&cid) {
        return PluginSupport::UnsupportedOnPhoenix;
    }
    if NOT_YET_WORKING_IDS.contains(&cid) {
        return PluginSupport::NotYetWorking;
    }
    if BUILT_INTO_DISCORD_IDS.contains(&cid) {
        return PluginSupport::BuiltIntoDiscord;
    }
    PluginSupport::Native
}
