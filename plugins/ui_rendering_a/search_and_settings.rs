//! Native `betterSearch` (search query serialization policy + search-result UI actions) and
//! `betterSettings` (lazy floating motion fade bypass + settings section organization) plugins.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::plugins::api::actions::{self, ToastKind};
use crate::plugins::api::menus::{self, SearchQueryPolicy, SearchSortMode};
use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, SelectChoice, SettingDef, SettingKind, Ui,
    UiAction, UiNode, UiTarget,
};

// ---------------------------------------------------------------------------
// 6. BetterSearch
// ---------------------------------------------------------------------------

const BETTER_SEARCH_SORT_OPTIONS: &[SelectChoice] = &[
    SelectChoice {
        label: "Discord default",
        value: "default",
    },
    SelectChoice {
        label: "Newest first",
        value: "newest",
    },
    SelectChoice {
        label: "Oldest first",
        value: "oldest",
    },
    SelectChoice {
        label: "Most relevant",
        value: "relevant",
    },
];

const BETTER_SEARCH_NSFW_OPTIONS: &[SelectChoice] = &[
    SelectChoice {
        label: "Discord default",
        value: "default",
    },
    SelectChoice {
        label: "Include NSFW channels",
        value: "include",
    },
    SelectChoice {
        label: "Exclude NSFW channels",
        value: "exclude",
    },
];

const BETTER_SEARCH_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "defaultSort",
        label: "Default Sort Order",
        description: "Override the default sort order sent when searching messages",
        kind: SettingKind::Select {
            default: "default",
            options: BETTER_SEARCH_SORT_OPTIONS,
        },
        requires_restart: false,
    },
    SettingDef {
        key: "includeNsfw",
        label: "NSFW Results Filter",
        description: "Default NSFW inclusion filter when the search query leaves it unset",
        kind: SettingKind::Select {
            default: "default",
            options: BETTER_SEARCH_NSFW_OPTIONS,
        },
        requires_restart: false,
    },
    SettingDef {
        key: "showResultActions",
        label: "Quick Result Copy Button",
        description: "Show a quick Copy Message ID action on each search result row",
        kind: SettingKind::Bool { default: true },
        requires_restart: false,
    },
];

pub const BETTER_SEARCH_SPEC: PluginSpec = PluginSpec {
    id: "betterSearch",
    name: "BetterSearch",
    description: "Enhances message search with default sort/NSFW query options and quick search-result actions",
    authors: &["aerosstube"],
    tags: &["Utility"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::UI.union(HookCaps::DYNAMIC_THEME),
    settings: BETTER_SEARCH_SETTINGS,
};

/// Extended Discord channel search filter tokens unlocked by `BetterSearch`.
pub const EXTENDED_SEARCH_FILTERS: &[&str] = &[
    "from:",
    "mentions:",
    "has:",
    "before:",
    "during:",
    "after:",
    "in:",
    "pinned:",
    "author_type:",
];

pub(super) const SEARCH_RESULT_ROW: UiTarget = UiTarget::Id("search-result-row#{}");
const BETTER_SEARCH_TARGETS: &[UiTarget] = &[SEARCH_RESULT_ROW];
pub(super) const COPY_SEARCH_MSG_ID: u32 = 1;

/// Derives the active [`SearchQueryPolicy`] from `betterSearch` settings.
pub fn better_search_policy_from_ctx(ctx: &PluginContext<'_>) -> SearchQueryPolicy {
    let sort = match ctx.str("defaultSort") {
        "newest" => SearchSortMode::Newest,
        "oldest" => SearchSortMode::Oldest,
        "relevant" => SearchSortMode::Relevant,
        _ => SearchSortMode::Default,
    };
    let include_nsfw = match ctx.str("includeNsfw") {
        "include" => Some(true),
        "exclude" => Some(false),
        _ => None,
    };
    SearchQueryPolicy { include_nsfw, sort }
}

/// Builds the quick-copy button injected into `search-result-row#<id>` when enabled.
pub(super) fn search_result_action_button(msg_id: u64, show_actions: bool) -> Option<Ui> {
    if !show_actions || msg_id == 0 {
        return None;
    }
    Some(Ui::icon_button(
        "Copy",
        "Copy Message ID",
        UiAction::new(COPY_SEARCH_MSG_ID, msg_id),
    ))
}

fn sync_better_search_policy(ctx: &PluginContext<'_>) {
    let policy = better_search_policy_from_ctx(ctx);
    menus::set_search_query_policy("betterSearch", Some(policy));
}

pub struct BetterSearchPlugin;

impl NativePlugin for BetterSearchPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &BETTER_SEARCH_SPEC
    }

    fn on_enable(&self, ctx: &PluginContext<'_>) {
        sync_better_search_policy(ctx);
    }

    fn on_settings_changed(&self, ctx: &PluginContext<'_>) {
        sync_better_search_policy(ctx);
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        menus::unregister_plugin("betterSearch");
        ctx.clear_css();
    }

    fn ui_targets(&self) -> &'static [UiTarget] {
        BETTER_SEARCH_TARGETS
    }

    fn on_ui(&self, node: &mut UiNode<'_>, ctx: &PluginContext<'_>) {
        if node.target() != SEARCH_RESULT_ROW {
            return;
        }
        let Some(msg_id) = node.id_number() else {
            return;
        };
        if let Some(button) = search_result_action_button(msg_id, ctx.bool("showResultActions")) {
            let len = node.len();
            node.insert(len, &button);
        }
    }

    fn on_ui_action(&self, action: UiAction, _ctx: &PluginContext<'_>) {
        if action.key != COPY_SEARCH_MSG_ID || action.arg == 0 {
            return;
        }
        actions::copy_text(&action.arg.to_string());
        actions::toast("Copied message ID", ToastKind::Success);
    }

    fn dynamic_css(&self, _ctx: &PluginContext<'_>) -> Option<String> {
        Some(format!(
            "/* Phencord: BetterSearch */\n\
             :root {{\n\
               --phencord-better-search: 1;\n\
               --phencord-better-search-filter-count: {};\n\
             }}\n\
             [class*=\"searchFilter_\"],\n\
             [class*=\"searchAnswer_\"] {{\n\
               max-width: none;\n\
             }}\n\
             [class*=\"resultsGroup_\"] {{\n\
               max-height: 70vh;\n\
               overflow-y: auto;\n\
             }}\n",
            EXTENDED_SEARCH_FILTERS.len()
        ))
    }
}

// ---------------------------------------------------------------------------
// 7. BetterSettings
// ---------------------------------------------------------------------------

const BETTER_SETTINGS_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "disableFade",
        label: "Disable Fade",
        description: "Disable floating overlay and modal crossfade animations",
        kind: SettingKind::Bool { default: true },
        requires_restart: false,
    },
    SettingDef {
        key: "organizeMenu",
        label: "Organize Menu",
        description: "Organizes Settings sections into clean thematic categories",
        kind: SettingKind::Bool { default: true },
        requires_restart: false,
    },
    SettingDef {
        key: "eagerLoad",
        label: "Eager Load",
        description: "Removes the loading delay when opening the Settings menu",
        kind: SettingKind::Bool { default: true },
        requires_restart: false,
    },
];

pub const BETTER_SETTINGS_SPEC: PluginSpec = PluginSpec {
    id: "betterSettings",
    name: "BetterSettings",
    description: "Enhances your settings-menu-opening experience by disabling floating fade animations and organizing sections",
    authors: &["aerosstube"],
    tags: &["Appearance", "Customisation", "Organisation"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::DYNAMIC_THEME,
    settings: BETTER_SETTINGS_SETTINGS,
};

static ORGANIZE_SETTINGS_MENU: AtomicBool = AtomicBool::new(false);

/// Canonical category buckets used when `betterSettings.organizeMenu` is enabled.
#[allow(dead_code)]
pub const ORGANIZED_SETTINGS_GROUPS: &[(&str, &[&str])] = &[
    ("User Settings", &["My Account", "Profiles", "Privacy & Safety", "Authorized Apps", "Devices"]),
    ("App Settings", &["Appearance", "Accessibility", "Voice & Video", "Text & Images", "Notifications", "Keybinds", "Language"]),
    ("Phencord", &["Phencord", "Plugins", "Themes", "Updater", "Cloud", "Backup & Restore"]),
];

/// Returns whether `betterSettings` currently has Settings section organization active.
#[allow(dead_code)]
pub fn organize_settings_menu_enabled() -> bool {
    ORGANIZE_SETTINGS_MENU.load(Ordering::Acquire)
}

/// Maps a Discord or Phencord Settings section label to its organized category name.
#[allow(dead_code)]
pub fn settings_section_group(section_label: &str) -> Option<&'static str> {
    let trimmed = section_label.trim();
    for &(group, items) in ORGANIZED_SETTINGS_GROUPS {
        if items.iter().any(|s| s.eq_ignore_ascii_case(trimmed)) {
            return Some(group);
        }
    }
    None
}

fn sync_better_settings(ctx: &PluginContext<'_>) {
    menus::set_motion_fade_disabled("betterSettings", ctx.bool("disableFade"));
    ORGANIZE_SETTINGS_MENU.store(ctx.bool("organizeMenu"), Ordering::Release);
}

pub struct BetterSettingsPlugin;

impl NativePlugin for BetterSettingsPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &BETTER_SETTINGS_SPEC
    }

    fn on_enable(&self, ctx: &PluginContext<'_>) {
        sync_better_settings(ctx);
    }

    fn on_settings_changed(&self, ctx: &PluginContext<'_>) {
        sync_better_settings(ctx);
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        menus::unregister_plugin("betterSettings");
        ORGANIZE_SETTINGS_MENU.store(false, Ordering::Release);
        ctx.clear_css();
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        let disable_fade = ctx.bool("disableFade");
        let organize_menu = ctx.bool("organizeMenu");
        let eager_load = ctx.bool("eagerLoad");

        let mut css = format!(
            "/* Phencord: BetterSettings */\n\
             :root {{\n\
               --phencord-better-settings-disable-fade: {};\n\
               --phencord-better-settings-organize-menu: {};\n\
               --phencord-better-settings-eager-load: {};\n\
             }}\n",
            u8::from(disable_fade),
            u8::from(organize_menu),
            u8::from(eager_load),
        );

        if disable_fade {
            css.push_str(
                "[class*=\"layers_\"] > [class*=\"layer_\"],\n\
                 [class*=\"standardSidebarView_\"] {\n\
                   transition: none !important;\n\
                   animation: none !important;\n\
                 }\n",
            );
        }
        if organize_menu {
            css.push_str(
                "[id=\"user-settings-cog\"] [role=\"group\"] {\n\
                   padding-block: 4px;\n\
                   border-bottom: 1px solid var(--background-modifier-accent, rgba(255,255,255,0.08));\n\
                 }\n",
            );
        }
        if eager_load {
            css.push_str(
                "[class*=\"standardSidebarView_\"] [class*=\"sidebarRegion_\"],\n\
                 [class*=\"standardSidebarView_\"] [class*=\"contentRegion_\"] {\n\
                   content-visibility: visible;\n\
                 }\n",
            );
        }

        Some(css)
    }
}
