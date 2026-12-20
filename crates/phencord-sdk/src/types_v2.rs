//! Additive ABI v2 manifest, grant, hook-flag, color, toast, and URL types.

#![forbid(unsafe_code)]

use std::ops::{BitOr, BitOrAssign};

use serde::{Deserialize, Serialize};

use crate::types::PluginManifest;

/// Phencord WASM plugin ABI version 2.
pub const ABI_VERSION_V2: u32 = 2;

/// Maximum explicit Gateway dispatch subscriptions allowed in `PluginManifestV2`.
pub const MAX_GATEWAY_EVENTS: usize = 64;

/// Allowlisted Gateway dispatch event names accepted in `PluginManifestV2::gateway_events`.
pub const ALLOWED_GATEWAY_EVENTS: &[&str] = &[
    "READY",
    "READY_SUPPLEMENTAL",
    "GUILD_CREATE",
    "GUILD_UPDATE",
    "GUILD_DELETE",
    "GUILD_MEMBER_UPDATE",
    "GUILD_MEMBER_ADD",
    "GUILD_MEMBER_LIST_UPDATE",
    "GUILD_ROLE_CREATE",
    "GUILD_ROLE_UPDATE",
    "GUILD_ROLE_DELETE",
    "CHANNEL_CREATE",
    "CHANNEL_UPDATE",
    "CHANNEL_DELETE",
    "CALL_CREATE",
    "CALL_UPDATE",
    "CALL_DELETE",
    "VOICE_STATE_UPDATE",
    "VOICE_STATE_UPDATE_BATCH",
    "STREAM_CREATE",
    "STREAM_DELETE",
    "PRESENCE_UPDATE",
    "MESSAGE_CREATE",
    "MESSAGE_UPDATE",
    "MESSAGE_DELETE",
    "MESSAGE_REACTION_ADD",
    "MESSAGE_REACTION_REMOVE",
    "MESSAGE_REACTION_REMOVE_ALL",
    "MESSAGE_REACTION_REMOVE_EMOJI",
    "RELATIONSHIP_ADD",
    "RELATIONSHIP_REMOVE",
    "RELATIONSHIP_UPDATE",
    "USER_SETTINGS_PROTO_UPDATE",
    "USER_UPDATE",
    "SESSIONS_REPLACE",
    "TYPING_START",
];

/// Fine-grained capabilities added in ABI v2 (bits 16..=51 of `GrantSet`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GrantV2 {
    OpenUrl,
    UiTapLayout,
    UiTapText,
    UiTapMouse,
    ContextMenus,
    SettingsPanelSnapshot,
    ComposerRead,
    ComposerWrite,
    PickerSend,
    UploadFilename,
    DiscordRestRead,
    DiscordRestWrite,
    DiscordRestIntercept,
    AttachmentFetch,
    DiscordStoreRead,
    ClientUiPolicy,
    ClientExperiments,
    InputPolicy,
    TypingPolicy,
    MessageAlertPolicy,
    PresenceControl,
    SystemBadge,
    ClipboardWrite,
    Navigation,
    LocalTimezone,
    Timers,
    MediaControl,
    RpcIpc,
    LocalNotifier,
    TelemetryPolicy,
    HttpFetch,
    MessageActions,
    ReadStateActions,
    Keybind,
    DownloadsWrite,
    ClientPolicy,
}

impl GrantV2 {
    /// All 36 ABI v2 grants in canonical declaration order (bits 16..=51).
    pub const ALL: &'static [Self] = &[
        Self::OpenUrl,
        Self::UiTapLayout,
        Self::UiTapText,
        Self::UiTapMouse,
        Self::ContextMenus,
        Self::SettingsPanelSnapshot,
        Self::ComposerRead,
        Self::ComposerWrite,
        Self::PickerSend,
        Self::UploadFilename,
        Self::DiscordRestRead,
        Self::DiscordRestWrite,
        Self::DiscordRestIntercept,
        Self::AttachmentFetch,
        Self::DiscordStoreRead,
        Self::ClientUiPolicy,
        Self::ClientExperiments,
        Self::InputPolicy,
        Self::TypingPolicy,
        Self::MessageAlertPolicy,
        Self::PresenceControl,
        Self::SystemBadge,
        Self::ClipboardWrite,
        Self::Navigation,
        Self::LocalTimezone,
        Self::Timers,
        Self::MediaControl,
        Self::RpcIpc,
        Self::LocalNotifier,
        Self::TelemetryPolicy,
        Self::HttpFetch,
        Self::MessageActions,
        Self::ReadStateActions,
        Self::Keybind,
        Self::DownloadsWrite,
        Self::ClientPolicy,
    ];

    /// Canonical kebab-case identifier matching the WIT `grant-v2` enum.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OpenUrl => "open-url",
            Self::UiTapLayout => "ui-tap-layout",
            Self::UiTapText => "ui-tap-text",
            Self::UiTapMouse => "ui-tap-mouse",
            Self::ContextMenus => "context-menus",
            Self::SettingsPanelSnapshot => "settings-panel-snapshot",
            Self::ComposerRead => "composer-read",
            Self::ComposerWrite => "composer-write",
            Self::PickerSend => "picker-send",
            Self::UploadFilename => "upload-filename",
            Self::DiscordRestRead => "discord-rest-read",
            Self::DiscordRestWrite => "discord-rest-write",
            Self::DiscordRestIntercept => "discord-rest-intercept",
            Self::AttachmentFetch => "attachment-fetch",
            Self::DiscordStoreRead => "discord-store-read",
            Self::ClientUiPolicy => "client-ui-policy",
            Self::ClientExperiments => "client-experiments",
            Self::InputPolicy => "input-policy",
            Self::TypingPolicy => "typing-policy",
            Self::MessageAlertPolicy => "message-alert-policy",
            Self::PresenceControl => "presence-control",
            Self::SystemBadge => "system-badge",
            Self::ClipboardWrite => "clipboard-write",
            Self::Navigation => "navigation",
            Self::LocalTimezone => "local-timezone",
            Self::Timers => "timers",
            Self::MediaControl => "media-control",
            Self::RpcIpc => "rpc-ipc",
            Self::LocalNotifier => "local-notifier",
            Self::TelemetryPolicy => "telemetry-policy",
            Self::HttpFetch => "http-fetch",
            Self::MessageActions => "message-actions",
            Self::ReadStateActions => "read-state-actions",
            Self::Keybind => "keybind",
            Self::DownloadsWrite => "downloads-write",
            Self::ClientPolicy => "client-policy",
        }
    }

    /// Bit index in the 64-bit `GrantSet` (`16..=51`).
    pub const fn bit_index(self) -> u32 {
        match self {
            Self::OpenUrl => 16,
            Self::UiTapLayout => 17,
            Self::UiTapText => 18,
            Self::UiTapMouse => 19,
            Self::ContextMenus => 20,
            Self::SettingsPanelSnapshot => 21,
            Self::ComposerRead => 22,
            Self::ComposerWrite => 23,
            Self::PickerSend => 24,
            Self::UploadFilename => 25,
            Self::DiscordRestRead => 26,
            Self::DiscordRestWrite => 27,
            Self::DiscordRestIntercept => 28,
            Self::AttachmentFetch => 29,
            Self::DiscordStoreRead => 30,
            Self::ClientUiPolicy => 31,
            Self::ClientExperiments => 32,
            Self::InputPolicy => 33,
            Self::TypingPolicy => 34,
            Self::MessageAlertPolicy => 35,
            Self::PresenceControl => 36,
            Self::SystemBadge => 37,
            Self::ClipboardWrite => 38,
            Self::Navigation => 39,
            Self::LocalTimezone => 40,
            Self::Timers => 41,
            Self::MediaControl => 42,
            Self::RpcIpc => 43,
            Self::LocalNotifier => 44,
            Self::TelemetryPolicy => 45,
            Self::HttpFetch => 46,
            Self::MessageActions => 47,
            Self::ReadStateActions => 48,
            Self::Keybind => 49,
            Self::DownloadsWrite => 50,
            Self::ClientPolicy => 51,
        }
    }

    /// Parses either a kebab-case WIT name (`"open-url"`) or PascalCase variant name (`"OpenUrl"`).
    pub fn parse_name(name: &str) -> Option<Self> {
        match name {
            "open-url" | "OpenUrl" => Some(Self::OpenUrl),
            "ui-tap-layout" | "UiTapLayout" => Some(Self::UiTapLayout),
            "ui-tap-text" | "UiTapText" => Some(Self::UiTapText),
            "ui-tap-mouse" | "UiTapMouse" => Some(Self::UiTapMouse),
            "context-menus" | "ContextMenus" => Some(Self::ContextMenus),
            "settings-panel-snapshot" | "SettingsPanelSnapshot" => {
                Some(Self::SettingsPanelSnapshot)
            }
            "composer-read" | "ComposerRead" => Some(Self::ComposerRead),
            "composer-write" | "ComposerWrite" => Some(Self::ComposerWrite),
            "picker-send" | "PickerSend" => Some(Self::PickerSend),
            "upload-filename" | "UploadFilename" => Some(Self::UploadFilename),
            "discord-rest-read" | "DiscordRestRead" => Some(Self::DiscordRestRead),
            "discord-rest-write" | "DiscordRestWrite" => Some(Self::DiscordRestWrite),
            "discord-rest-intercept" | "DiscordRestIntercept" => Some(Self::DiscordRestIntercept),
            "attachment-fetch" | "AttachmentFetch" => Some(Self::AttachmentFetch),
            "discord-store-read" | "DiscordStoreRead" => Some(Self::DiscordStoreRead),
            "client-ui-policy" | "ClientUiPolicy" => Some(Self::ClientUiPolicy),
            "client-experiments" | "ClientExperiments" => Some(Self::ClientExperiments),
            "input-policy" | "InputPolicy" => Some(Self::InputPolicy),
            "typing-policy" | "TypingPolicy" => Some(Self::TypingPolicy),
            "message-alert-policy" | "MessageAlertPolicy" => Some(Self::MessageAlertPolicy),
            "presence-control" | "PresenceControl" => Some(Self::PresenceControl),
            "system-badge" | "SystemBadge" => Some(Self::SystemBadge),
            "clipboard-write" | "ClipboardWrite" => Some(Self::ClipboardWrite),
            "navigation" | "Navigation" => Some(Self::Navigation),
            "local-timezone" | "LocalTimezone" => Some(Self::LocalTimezone),
            "timers" | "Timers" => Some(Self::Timers),
            "media-control" | "MediaControl" => Some(Self::MediaControl),
            "rpc-ipc" | "RpcIpc" => Some(Self::RpcIpc),
            "local-notifier" | "LocalNotifier" => Some(Self::LocalNotifier),
            "telemetry-policy" | "TelemetryPolicy" => Some(Self::TelemetryPolicy),
            "http-fetch" | "HttpFetch" => Some(Self::HttpFetch),
            "message-actions" | "MessageActions" => Some(Self::MessageActions),
            "read-state-actions" | "ReadStateActions" => Some(Self::ReadStateActions),
            "keybind" | "Keybind" => Some(Self::Keybind),
            "downloads-write" | "DownloadsWrite" => Some(Self::DownloadsWrite),
            "client-policy" | "ClientPolicy" => Some(Self::ClientPolicy),
            _ => None,
        }
    }
}

/// Bitflag set matching WIT `flags implemented-hooks`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ImplementedHooks(u32);

impl ImplementedHooks {
    pub const EMPTY: Self = Self(0);
    pub const GATEWAY_EVENT: Self = Self(1 << 0);
    pub const OUTGOING_MESSAGE: Self = Self(1 << 1);
    pub const EDIT_MESSAGE: Self = Self(1 << 2);
    pub const INCOMING_MESSAGE: Self = Self(1 << 3);
    pub const VOICE_EVENT: Self = Self(1 << 4);
    pub const UI_ACTION: Self = Self(1 << 5);
    pub const TICK: Self = Self(1 << 6);
    pub const URL_EVAL: Self = Self(1 << 7);
    pub const UI_LAYOUT: Self = Self(1 << 8);
    pub const UI_TEXT: Self = Self(1 << 9);
    pub const UI_MOUSE: Self = Self(1 << 10);
    pub const PICKER_SEND: Self = Self(1 << 11);
    pub const UPLOAD_FILENAME: Self = Self(1 << 12);
    pub const ASYNC_CALLBACKS: Self = Self(1 << 13);
    pub const MENU_CONTRIBUTOR: Self = Self(1 << 14);
    pub const TIMER_CALLBACK: Self = Self(1 << 15);
    pub const HTTP_RESPONSE: Self = Self(1 << 16);
    pub const KEYBIND: Self = Self(1 << 17);
    pub const ALL_MASK: u32 = (1 << 18) - 1;

    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    pub const fn from_bits_truncate(bits: u32) -> Self {
        Self(bits & Self::ALL_MASK)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn has_unknown_bits(self) -> bool {
        (self.0 & !Self::ALL_MASK) != 0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

impl BitOr for ImplementedHooks {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for ImplementedHooks {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// ABI v2 plugin manifest embedding the complete `@0.1.0` manifest record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginManifestV2 {
    pub base: PluginManifest,
    pub needs_v2: Vec<GrantV2>,
    pub gateway_events: Vec<String>,
    pub hooks: ImplementedHooks,
}

/// Semantic or explicit RGBA color (`0xRRGGBBAA`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiColor {
    Rgba(u32),
    SemanticToken(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Failure,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UrlConfirmPolicy {
    pub trusted_domains: Vec<String>,
    pub trust_all_public_https: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenUrlRequest {
    pub url: String,
    pub scheme: String,
    pub host: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlConfirmPrompt {
    pub title: String,
    pub body: String,
    pub proceed_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum UrlVerdict {
    #[default]
    Pass,
    Rewrite(String),
    Confirm(UrlConfirmPrompt),
    Block,
}
