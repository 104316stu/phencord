//! Plugin specifications, hook capabilities, settings schema types, and user ID state.

use std::sync::atomic::{AtomicU64, Ordering};

static CURRENT_USER_ID: AtomicU64 = AtomicU64::new(0);

/// Records the logged-in Discord user's snowflake ID (populated lazily from Gateway `READY`).
pub fn set_current_user_id(id: &str) {
    if let Ok(parsed) = id.trim().parse::<u64>() {
        if parsed != 0 {
            CURRENT_USER_ID.store(parsed, Ordering::Release);
        }
    }
}

/// Returns the logged-in Discord user's snowflake ID if known from Gateway `READY`.
pub fn current_user_id() -> Option<String> {
    let raw = CURRENT_USER_ID.load(Ordering::Acquire);
    (raw != 0).then(|| raw.to_string())
}

#[cfg(test)]
pub fn clear_current_user_id_for_tests() {
    CURRENT_USER_ID.store(0, Ordering::Release);
}

#[cfg(test)]
pub static THEME_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Bitmask of native runtime hooks a plugin subscribes to when enabled.
///
/// Phencord attaches each underlying hook lazily on first enabled subscriber, so disabled plugins
/// incur zero hook overhead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct HookCaps(pub u32);

impl HookCaps {
    pub const NONE: Self = Self(0);
    /// Inspect/mutate outgoing Discord message JSON (`create_msg` / `sched_msg`).
    pub const OUTGOING_MESSAGE: Self = Self(1 << 0);
    /// Inspect/mutate edited Discord message text (`PATCH /channels/{id}/messages/{id}`).
    pub const EDIT_MESSAGE: Self = Self(1 << 1);
    /// Inspect/mutate incoming Discord `Message` JSON (`from_str_Message`).
    pub const INCOMING_MESSAGE: Self = Self(1 << 2);
    /// Contribute live CSS rules and/or `ManaTheme` `SemanticColors` token overrides.
    pub const DYNAMIC_THEME: Self = Self(1 << 3);
    /// Emit desktop toast / in-app notifications.
    pub const NOTIFICATIONS: Self = Self(1 << 4);
    /// Persist structured per-plugin state in `<phencord_home>/plugin-data/<id>.json`.
    pub const LOCAL_STORE: Self = Self(1 << 5);
    /// Native Nitro / GoLive / Picker capability hooks (`FakeNitro`).
    pub const NITRO_CAPABILITIES: Self = Self(1 << 6);
    /// Intercept outbound typing indicator requests (`POST /channels/{id}/typing`).
    pub const TYPING: Self = Self(1 << 7);
    /// Intercept in-app sound & ringtone playback (`SecretRingToneEnabler`, `NotificationVolume`, `OnePingPerDM`).
    pub const SOUND: Self = Self(1 << 8);
    /// Intercept per-user/stream voice volume updates (`VolumeBooster`).
    pub const VOICE_VOLUME: Self = Self(1 << 9);
    /// Intercept voice call idle auto-disconnect timer (`DisableCallIdle`).
    pub const CALL_IDLE: Self = Self(1 << 10);
    /// Observe live Discord Gateway dispatch events (`RelationshipNotifier`, `CallTimer`, `VcNarrator`, etc.).
    pub const GATEWAY: Self = Self(1 << 11);
    /// Suppress OS dock / taskbar unread badges and flashes (`NoSystemBadge`).
    pub const SYSTEM_BADGE: Self = Self(1 << 12);
    /// Rewrite external URLs to native desktop app schemes (`OpenInApp`).
    pub const OPEN_URL: Self = Self(1 << 13);
    /// Intercept voice channel click-to-join (`VoiceChatDoubleClick`).
    pub const VOICE_JOIN: Self = Self(1 << 14);
    /// Unlock Discord's native Experiments, Build Overrides, and Developer Options tabs (`Experiments`).
    pub const EXPERIMENTS: Self = Self(1 << 15);
    /// Intercept outbound Gateway `PresenceUpdate` (`CustomIdle`, `IgnoreActivities`, `AutoDndWhilePlaying`, `GameActivityToggle`).
    pub const PRESENCE: Self = Self(1 << 16);
    /// Local Discord RPC IPC Rich Presence (`CustomRPC`, `MusicRichPresence`).
    pub const RPC_IPC: Self = Self(1 << 17);
    /// Always expand profile popout role lists (`AlwaysExpandRoles`).
    pub const EXPAND_ROLES: Self = Self(1 << 18);
    /// Disable CPU-intensive typing indicator dot animations (`NoTypingAnimation`).
    pub const TYPING_ANIMATION: Self = Self(1 << 19);
    /// Replace Discord's native loading quotes via `i18n::translate` (`LoadingQuotes`).
    pub const LOADING_QUOTES: Self = Self(1 << 20);
    /// Disable image attachment mosaic grid packing (`NoMosaic`).
    pub const NO_MOSAIC: Self = Self(1 << 21);
    /// See and change Discord's interface while it is laid out (`ui_targets`, `ui_text_scopes`).
    pub const UI: Self = Self(1 << 22);

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Official Vencord 21-tag taxonomy used by `Filter by Tags` in the Plugins UI.
pub const ALL_PLUGIN_TAGS: &[&str] = &[
    "Utility",
    "Appearance",
    "Chat",
    "Customisation",
    "Servers",
    "Media",
    "Emotes",
    "Notifications",
    "Shortcuts",
    "Voice",
    "Developers",
    "Friends",
    "Activity",
    "Roles",
    "Privacy",
    "Organisation",
    "Fun",
    "Accessibility",
    "Commands",
    "Console",
    "Reactions",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectChoice {
    pub label: &'static str,
    pub value: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub enum SettingKind {
    Bool {
        default: bool,
    },
    Select {
        default: &'static str,
        options: &'static [SelectChoice],
    },
    String {
        default: &'static str,
        placeholder: &'static str,
    },
    Number {
        default: f64,
        min: f64,
        max: f64,
        step: f64,
        unit: &'static str,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct SettingDef {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub kind: SettingKind,
    pub requires_restart: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PluginSpec {
    /// Canonical Vencord plugin ID (e.g. `"clearURLs"`, `"messageLogger"`, `"fakeNitro"`).
    pub id: &'static str,
    /// Display name matching Vencord 1-to-1.
    pub name: &'static str,
    /// One-line description matching Vencord 1-to-1.
    pub description: &'static str,
    /// Original Vencord author list.
    pub authors: &'static [&'static str],
    /// Subset of [`ALL_PLUGIN_TAGS`].
    pub tags: &'static [&'static str],
    /// Core/required plugin shown in the `Required Plugins` section (cannot be disabled).
    pub required: bool,
    /// Hidden from the main plugin grid (e.g. internal `_api/*` dependency or hidden utility).
    pub hidden: bool,
    /// Whether toggling this plugin prompts the amber `Restart required!` banner.
    pub requires_restart: bool,
    /// Default enabled state for fresh installations.
    pub default_enabled: bool,
    /// IDs of `_api/*` or helper plugins auto-enabled when this plugin is active.
    pub dependencies: &'static [&'static str],
    /// Lazy native hook capabilities requested ONLY when this plugin is enabled.
    pub capabilities: HookCaps,
    /// Auto-rendered native Discord settings modal controls.
    pub settings: &'static [SettingDef],
}
