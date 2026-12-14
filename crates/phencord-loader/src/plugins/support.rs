//! Native Discord Phoenix runtime support status classification for built-in plugins.
//!
//! Tracks which visible Vencord-ported plugins do not yet have a native GPUI hook or target
//! Electron/React/paywall features unavailable on Discord Phoenix so the Plugins UI marks them
//! clearly instead of silently showing empty toggles.

use std::borrow::Cow;

use super::api::PluginSpec;
use super::availability::{
    current_platform, current_scan, missing_summary, ScanAvailability, TargetOs, TargetPlatform,
};
use super::registry::{canonical_plugin_id, find_spec};

/// Runtime support tier for a built-in Phencord plugin on Discord Phoenix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginSupport {
    /// Works natively on Discord Phoenix (binary/bus/OS/UI/ManaTheme hook).
    Native,
    /// No native Discord Phoenix GPUI hook yet (CSS/config placeholder only).
    NotYetWorking,
    /// Depends on browser/Electron/React internals absent from Phoenix, or is intentionally unsupported.
    UnsupportedOnPhoenix,
    /// Discord Phoenix already has the feature itself, the plugin adds nothing.
    BuiltIntoDiscord,
    /// Works on other platforms/builds, but this platform or Discord scan lacks what it needs.
    UnavailableOnPlatform {
        os: TargetOs,
        missing: String,
    },
}

impl PluginSupport {
    /// Returns `true` when the plugin has an active native implementation on this platform/build.
    pub fn is_working(&self) -> bool {
        matches!(self, Self::Native)
    }

    /// Returns `true` when this platform or running Discord build lacks what the plugin needs.
    pub fn is_unavailable_on_platform(&self) -> bool {
        matches!(self, Self::UnavailableOnPlatform { .. })
    }

    /// Short badge text rendered on plugin cards for non-working plugins.
    pub fn card_badge(&self) -> Option<&'static str> {
        match self {
            Self::Native => None,
            Self::NotYetWorking => Some("Not working yet"),
            Self::UnsupportedOnPhoenix => Some("Unsupported on Phoenix"),
            Self::BuiltIntoDiscord => Some("Built into Discord"),
            Self::UnavailableOnPlatform { os, .. } => Some(os.unavailable_badge()),
        }
    }

    /// Hover tooltip text shown on cards when a plugin is unavailable on this platform/build.
    pub fn card_tooltip(&self) -> Option<&str> {
        match self {
            Self::UnavailableOnPlatform { missing, .. } => Some(missing.as_str()),
            _ => None,
        }
    }

    /// Detailed warning card `(title, body)` rendered inside the plugin info/settings modal.
    pub fn modal_notice(&self) -> Option<(Cow<'static, str>, Cow<'static, str>)> {
        match self {
            Self::Native => None,
            Self::NotYetWorking => Some((
                Cow::Borrowed("Not working yet"),
                Cow::Borrowed("This plugin does not have a native Discord Phoenix GPUI hook yet, so enabling it will not change the Discord interface."),
            )),
            Self::UnsupportedOnPhoenix => Some((
                Cow::Borrowed("Unsupported on Discord Phoenix"),
                Cow::Borrowed("This plugin depends on browser, Electron, or React internals that do not exist in Discord Phoenix, or is intentionally unsupported here, so enabling it has no effect."),
            )),
            Self::BuiltIntoDiscord => Some((
                Cow::Borrowed("Built into Discord"),
                Cow::Borrowed("Discord Phoenix already has this feature, so enabling the plugin changes nothing. Its description says where to find it."),
            )),
            Self::UnavailableOnPlatform { os, missing } => Some((
                Cow::Borrowed(os.unavailable_badge()),
                Cow::Owned(format!(
                    "This plugin cannot run on {} with the current Discord build ({missing}), so its hooks will not be attached.",
                    os.label()
                )),
            )),
        }
    }
}

/// Plugins that depend on browser/Electron/React internals or are intentionally unsupported here.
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

/// Static Phoenix support classification (before platform and scan checks).
pub fn static_plugin_support(plugin_id: &str) -> PluginSupport {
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

/// Evaluates `spec`'s support status on an explicit `(platform, scan)` snapshot.
pub fn plugin_support_for(
    spec: &PluginSpec,
    platform: TargetPlatform,
    scan: Option<&ScanAvailability>,
) -> PluginSupport {
    let base = static_plugin_support(spec.id);
    if !base.is_working() {
        return base;
    }
    if let Some(missing) = missing_summary(spec, platform, scan) {
        return PluginSupport::UnavailableOnPlatform {
            os: platform.os,
            missing,
        };
    }
    PluginSupport::Native
}

/// Returns the current Discord Phoenix runtime support status for `plugin_id`, factoring in
/// platform rules and the running Discord binary's signature scan.
pub fn plugin_support(plugin_id: &str) -> PluginSupport {
    let base = static_plugin_support(plugin_id);
    if !base.is_working() {
        return base;
    }
    let Some(spec) = find_spec(plugin_id) else {
        return PluginSupport::Native;
    };
    let scan = current_scan();
    plugin_support_for(spec, current_platform(), scan.as_ref())
}
