//! Native Discord Phoenix runtime support status classification for built-in plugins.
//!
//! Tracks which visible Vencord-ported plugins do not yet have a native GPUI hook or target
//! Electron/React/paywall features unavailable on Discord Phoenix so the Plugins UI marks them
//! clearly instead of silently showing empty toggles.

use std::borrow::Cow;

#[cfg(test)]
use super::api::PluginSpec;
#[cfg(test)]
use super::availability::{evaluate, ScanAvailability};
use super::availability::{cached_entry, PartialNotice, TargetPlatform, UnavailabilityKind};
use super::registry::canonical_plugin_id;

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
        platform: TargetPlatform,
        kind: UnavailabilityKind,
        missing: String,
    },
}

impl PluginSupport {
    /// Returns `true` when the plugin has an active native implementation on this platform/build.
    pub fn is_working(&self) -> bool {
        matches!(self, Self::Native)
    }

    /// Returns `true` when this platform or running Discord build lacks what the plugin needs.
    #[cfg_attr(not(test), allow(dead_code))]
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
            Self::UnavailableOnPlatform { platform, kind, .. } => {
                Some(platform.unavailable_badge(*kind))
            }
        }
    }

    /// Human-readable reason string for logs and subsystem health status when unavailable.
    pub fn unavailable_reason(&self) -> Option<&str> {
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
            Self::UnavailableOnPlatform {
                platform,
                kind,
                missing,
            } => {
                let title = Cow::Borrowed(platform.unavailable_badge(*kind));
                let body = match kind {
                    UnavailabilityKind::Scan => Cow::Owned(format!(
                        "This Discord build lacks {missing}, so Phencord attaches no hooks for this plugin."
                    )),
                    UnavailabilityKind::Os => Cow::Owned(format!(
                        "Phencord does not have {missing} on {} yet, so this plugin attaches no hooks here.",
                        platform.os.label()
                    )),
                    UnavailabilityKind::Arch => Cow::Owned(format!(
                        "This plugin depends on {missing}, which is not supported on {} yet, so its hooks will not be attached.",
                        platform.arch_label()
                    )),
                };
                Some((title, body))
            }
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
#[cfg(test)]
pub(super) fn plugin_support_for(
    spec: &PluginSpec,
    platform: TargetPlatform,
    scan: Option<&ScanAvailability>,
) -> PluginSupport {
    let base = static_plugin_support(spec.id);
    if !base.is_working() {
        return base;
    }
    match evaluate(spec, platform, scan).unavailable {
        Some(reason) => PluginSupport::UnavailableOnPlatform {
            platform: reason.platform,
            kind: reason.kind,
            missing: reason.missing,
        },
        None => PluginSupport::Native,
    }
}

/// Evaluates `spec`'s optional partial-availability modal notice on an explicit `(platform, scan)`.
#[cfg(test)]
pub(super) fn plugin_partial_notice_for(
    spec: &PluginSpec,
    platform: TargetPlatform,
    scan: Option<&ScanAvailability>,
) -> Option<PartialNotice> {
    if !static_plugin_support(spec.id).is_working() {
        return None;
    }
    evaluate(spec, platform, scan).partial
}

/// Returns the cached Discord Phoenix runtime support status for `plugin_id`, factoring in
/// platform rules and the running Discord binary's signature scan.
pub fn plugin_support(plugin_id: &str) -> PluginSupport {
    if let Some(entry) = cached_entry(plugin_id) {
        return entry.support;
    }
    static_plugin_support(plugin_id)
}

/// Returns the cached modal notice `(title, body)` for a `Native` plugin running with partial
/// hook or architecture support on this platform/build, or `None` when fully supported.
pub fn plugin_partial_notice(plugin_id: &str) -> Option<(Cow<'static, str>, Cow<'static, str>)> {
    let entry = cached_entry(plugin_id)?;
    let notice: PartialNotice = entry.partial?;
    Some((notice.title, notice.body))
}
