//! AutoDNDWhilePlaying and CustomIdle plugins.

use std::sync::{LazyLock, RwLock};

use serde_json::json;

use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, SelectChoice, SettingDef, SettingKind,
};

// ============================================================================
// 2. AutoDNDWhilePlaying
// ============================================================================

const AUTO_DND_STATUS_OPTIONS: &[SelectChoice] = &[
    SelectChoice {
        label: "Online",
        value: "online",
    },
    SelectChoice {
        label: "Idle",
        value: "idle",
    },
    SelectChoice {
        label: "Do Not Disturb",
        value: "dnd",
    },
    SelectChoice {
        label: "Invisible",
        value: "invisible",
    },
];

const AUTO_DND_SETTINGS: &[SettingDef] = &[SettingDef {
    key: "statusToSet",
    label: "Status To Set",
    description: "Status to set while playing a game",
    kind: SettingKind::Select {
        default: "dnd",
        options: AUTO_DND_STATUS_OPTIONS,
    },
    requires_restart: false,
}];

const AUTO_DND_SPEC: PluginSpec = PluginSpec {
    id: "autoDndWhilePlaying.discordDesktop",
    name: "AutoDNDWhilePlaying",
    description: "Automatically updates your online status (online, idle, dnd) when launching games",
    authors: &["aerosstube"],
    tags: &["Activity", "Utility"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::PRESENCE.union(HookCaps::LOCAL_STORE),
    settings: AUTO_DND_SETTINGS,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoDndState {
    pub enabled: bool,
    pub target_status: String,
    pub saved_status: Option<String>,
    pub active_status: String,
    pub running_games: Vec<String>,
}

static AUTO_DND_STATE: LazyLock<RwLock<AutoDndState>> =
    LazyLock::new(|| RwLock::new(AutoDndState::default()));

fn status_name_to_code(name: &str) -> u8 {
    match name {
        "online" => 0,
        "idle" => 1,
        "dnd" => 2,
        "invisible" => 3,
        _ => 2,
    }
}

/// Evaluates `AutoDNDWhilePlaying` for an outbound Gateway `PresenceUpdate`.
/// Returns `Some(status_code)` when a game activity is present and status should be overridden.
pub fn auto_dnd_status_override(has_playing_game: bool, current_status: u8) -> Option<u8> {
    if !has_playing_game || current_status == 3 || current_status == 4 {
        return None;
    }
    let st = AUTO_DND_STATE.read().ok()?;
    if !st.enabled {
        return None;
    }
    Some(status_name_to_code(&st.target_status))
}

/// Normalizes a Discord online status string to one of `online`, `idle`, `dnd`, `invisible`.
pub fn normalize_online_status(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "online" => "online",
        "idle" => "idle",
        "invisible" => "invisible",
        _ => "dnd",
    }
}

/// Computes the next client status and saved pre-game status when running games change.
pub fn resolve_auto_dnd_transition(
    running_games: &[&str],
    current_status: &str,
    saved_status: Option<&str>,
    target_status: &str,
) -> (String, Option<String>) {
    let target = normalize_online_status(target_status);
    let current = normalize_online_status(current_status);
    let has_games = running_games.iter().any(|g| !g.trim().is_empty());

    if has_games {
        let preserved = saved_status
            .map(normalize_online_status)
            .unwrap_or(current)
            .to_owned();
        (target.to_owned(), Some(preserved))
    } else if let Some(prev) = saved_status {
        (normalize_online_status(prev).to_owned(), None)
    } else {
        (current.to_owned(), None)
    }
}

pub(super) struct AutoDndWhilePlayingPlugin;

impl NativePlugin for AutoDndWhilePlayingPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &AUTO_DND_SPEC
    }

    fn on_enable(&self, ctx: &PluginContext<'_>) {
        let target = normalize_online_status(ctx.str("statusToSet"));
        if let Ok(mut st) = AUTO_DND_STATE.write() {
            st.enabled = true;
            st.target_status = target.to_owned();
            st.active_status = target.to_owned();
        }
        ctx.save_store(&json!({ "statusToSet": target }));
        crate::plugin_bus::request_presence_publish();
    }

    fn on_settings_changed(&self, ctx: &PluginContext<'_>) {
        let target = normalize_online_status(ctx.str("statusToSet"));
        if let Ok(mut st) = AUTO_DND_STATE.write() {
            st.target_status = target.to_owned();
            if !st.running_games.is_empty() {
                st.active_status = target.to_owned();
            }
        }
        ctx.save_store(&json!({ "statusToSet": target }));
        crate::plugin_bus::request_presence_publish();
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        if let Ok(mut st) = AUTO_DND_STATE.write() {
            st.enabled = false;
            if let Some(prev) = st.saved_status.take() {
                st.active_status = prev;
            }
            st.running_games.clear();
        }
        ctx.clear_css();
        crate::plugin_bus::request_presence_publish();
    }
}

// ============================================================================
// 7. CustomIdle
// ============================================================================

const CUSTOM_IDLE_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "idleTimeout",
        label: "Idle Timeout",
        description: "Minutes before Discord goes idle (0 to disable auto-idle)",
        kind: SettingKind::Number {
            default: 10.0,
            min: 0.0,
            max: 1440.0,
            step: 1.0,
            unit: "min",
        },
        requires_restart: false,
    },
];

const CUSTOM_IDLE_SPEC: PluginSpec = PluginSpec {
    id: "customIdle",
    name: "CustomIdle",
    description: "Allows you to set the time before Discord goes idle (or disable auto-idle)",
    authors: &["aerosstube"],
    tags: &["Activity", "Customisation"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::PRESENCE.union(HookCaps::LOCAL_STORE),
    settings: CUSTOM_IDLE_SETTINGS,
};

static ACTIVE_CUSTOM_IDLE: LazyLock<RwLock<Option<IdlePolicy>>> =
    LazyLock::new(|| RwLock::new(None));

/// Returns the active `CustomIdle` policy if enabled, or `None` when disabled.
pub fn active_custom_idle_policy() -> Option<IdlePolicy> {
    ACTIVE_CUSTOM_IDLE.read().ok().and_then(|g| *g)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdlePolicy {
    /// `None` means auto-idle is disabled (`idleTimeout == 0`).
    pub timeout_ms: Option<u64>,
}

/// Computes the active idle timeout policy from `CustomIdle` settings.
pub fn custom_idle_policy(ctx: &PluginContext<'_>) -> IdlePolicy {
    let minutes = ctx.f64("idleTimeout").max(0.0).round() as u64;
    let timeout_ms = if minutes == 0 {
        None
    } else {
        Some(minutes.saturating_mul(60_000))
    };
    IdlePolicy { timeout_ms }
}

pub(super) struct CustomIdlePlugin;

impl NativePlugin for CustomIdlePlugin {
    fn spec(&self) -> &'static PluginSpec {
        &CUSTOM_IDLE_SPEC
    }

    fn on_enable(&self, ctx: &PluginContext<'_>) {
        let policy = custom_idle_policy(ctx);
        if let Ok(mut g) = ACTIVE_CUSTOM_IDLE.write() {
            *g = Some(policy);
        }
        ctx.save_store(&json!({ "timeoutMs": policy.timeout_ms }));
    }

    fn on_settings_changed(&self, ctx: &PluginContext<'_>) {
        self.on_enable(ctx);
    }

    fn on_disable(&self, _ctx: &PluginContext<'_>) {
        if let Ok(mut g) = ACTIVE_CUSTOM_IDLE.write() {
            *g = None;
        }
    }
}
