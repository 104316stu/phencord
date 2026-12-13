//! SilentTyping plugin.

use std::collections::HashSet;
use std::sync::{LazyLock, PoisonError, RwLock};

use crate::plugins::api::{
    parse_id_list, HookCaps, NativePlugin, PluginContext, PluginSpec, SettingDef, SettingKind,
};

// ---------------------------------------------------------------------------
// 15. SilentTyping
// ---------------------------------------------------------------------------

// Vencord's `showIcon` and `contextMenu` are not offered: Phencord adds no chat bar icon and no
// chat input context menu item.
static SILENT_TYPING_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "isEnabled",
        label: "Is Enabled",
        description: "Toggle functionality",
        kind: SettingKind::Bool { default: true },
        requires_restart: false,
    },
    SettingDef {
        key: "showTypingIn",
        label: "Show Typing In",
        description: "Comma-separated list of channel IDs to always show typing in",
        kind: SettingKind::String {
            default: "",
            placeholder: "channel_id_1, channel_id_2",
        },
        requires_restart: false,
    },
];

pub static SILENT_TYPING_SPEC: PluginSpec = PluginSpec {
    id: "silentTyping",
    name: "SilentTyping",
    description: "Hide that you are typing",
    authors: &["aerosstube"],
    tags: &["Chat", "Privacy"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::DYNAMIC_THEME.union(HookCaps::TYPING),
    settings: SILENT_TYPING_SETTINGS,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SilentTypingPolicy {
    pub active: bool,
    pub show_icon: bool,
    pub context_menu: bool,
    pub is_enabled: bool,
    pub excluded_locations: HashSet<String>,
}

impl SilentTypingPolicy {
    pub fn from_context(ctx: &PluginContext<'_>, active: bool) -> Self {
        let mut excluded_locations: HashSet<String> = parse_id_list(ctx.str("showTypingIn"))
            .into_iter()
            .map(str::to_owned)
            .collect();
        // Also honor legacy `disabledLocations` key if present in user config.
        let legacy = ctx
            .config
            .plugin_setting_str(SILENT_TYPING_SPEC.id, "disabledLocations", "");
        for id in parse_id_list(legacy) {
            excluded_locations.insert(id.to_owned());
        }
        Self {
            active,
            show_icon: ctx.bool("showIcon"),
            context_menu: ctx.bool("contextMenu"),
            is_enabled: ctx.bool("isEnabled"),
            excluded_locations,
        }
    }

    pub fn should_suppress(&self, channel_id: &str, guild_id: Option<&str>) -> bool {
        if !self.active || !self.is_enabled {
            return false;
        }
        let cid = channel_id.trim();
        if !cid.is_empty() && self.excluded_locations.contains(cid) {
            return false;
        }
        if let Some(gid) = guild_id.map(str::trim).filter(|s| !s.is_empty()) {
            if self.excluded_locations.contains(gid) {
                return false;
            }
        }
        true
    }
}

static SILENT_TYPING_STATE: LazyLock<RwLock<SilentTypingPolicy>> =
    LazyLock::new(|| RwLock::new(SilentTypingPolicy::default()));

/// Returns whether outbound typing indicators should be suppressed for `(channel_id, guild_id)`
/// according to the active `SilentTyping` policy.
pub fn should_suppress_typing(channel_id: &str, guild_id: Option<&str>) -> bool {
    SILENT_TYPING_STATE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .should_suppress(channel_id, guild_id)
}

/// Evaluates typing suppression directly against an explicit `PluginContext`.
pub fn should_suppress_typing_with_ctx(
    channel_id: &str,
    guild_id: Option<&str>,
    ctx: &PluginContext<'_>,
) -> bool {
    SilentTypingPolicy::from_context(ctx, true).should_suppress(channel_id, guild_id)
}

/// Returns a snapshot of the active `SilentTyping` policy (`showIcon`, `contextMenu`, `isEnabled`,
/// excluded channel/guild IDs).
pub fn silent_typing_policy() -> SilentTypingPolicy {
    SILENT_TYPING_STATE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Toggles the live `SilentTyping` suppression switch and returns the new `is_enabled` state.
pub fn silent_typing_toggle() -> bool {
    let mut st = SILENT_TYPING_STATE
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    st.is_enabled = !st.is_enabled;
    st.is_enabled
}

pub(super) struct SilentTypingPlugin;

impl NativePlugin for SilentTypingPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &SILENT_TYPING_SPEC
    }

    fn on_enable(&self, ctx: &PluginContext<'_>) {
        *SILENT_TYPING_STATE
            .write()
            .unwrap_or_else(PoisonError::into_inner) = SilentTypingPolicy::from_context(ctx, true);
        self.sync_theme(ctx);
    }

    fn on_settings_changed(&self, ctx: &PluginContext<'_>) {
        *SILENT_TYPING_STATE
            .write()
            .unwrap_or_else(PoisonError::into_inner) = SilentTypingPolicy::from_context(ctx, true);
        self.sync_theme(ctx);
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        *SILENT_TYPING_STATE
            .write()
            .unwrap_or_else(PoisonError::into_inner) = SilentTypingPolicy::default();
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        if !ctx.bool("showIcon") {
            return None;
        }
        Some(
            "/* Phencord: SilentTyping chatbar toggle icon */\n\
             .vc-silent-typing-icon { display: inline-flex; align-items: center; padding: 0 4px; }\n"
                .to_owned(),
        )
    }
}
