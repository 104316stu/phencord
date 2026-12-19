//! WASM `@0.2.0` port of `BetterSearch` (`betterSearch`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    ClientUiPolicyPatch, Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, SearchQueryPolicy, SettingValue, Settings, ToastKind, UiActionEvent, UiElement,
    UiIconButtonSpec, UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget,
};

pub const ACTION_COPY_SEARCH_MSG_ID: &str = "copy_search_msg_id";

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchSortMode {
    Default,
    Newest,
    Oldest,
    Relevant,
}

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct BetterSearchSettings {
    #[setting(
        key = "defaultSort",
        label = "Default Sort Order",
        description = "Override the default sort order sent when searching messages",
        default = "default",
        options = [
            ("Discord default", "default"),
            ("Newest first", "newest"),
            ("Oldest first", "oldest"),
            ("Most relevant", "relevant"),
        ]
    )]
    pub default_sort: String,
    #[setting(
        key = "includeNsfw",
        label = "NSFW Results Filter",
        description = "Default NSFW inclusion filter when the search query leaves it unset",
        default = "default",
        options = [
            ("Discord default", "default"),
            ("Include NSFW channels", "include"),
            ("Exclude NSFW channels", "exclude"),
        ]
    )]
    pub include_nsfw: String,
    #[setting(
        key = "showResultActions",
        label = "Quick Result Copy Button",
        description = "Show a quick Copy Message ID action on each search result row",
        default = true
    )]
    pub show_result_actions: bool,
}

/// Targets `search-result-row` (bare named-int or `search-result-row-<id>`) via `id` or `automation_id`.
pub fn better_search_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            "search-result-row".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "search-result-row-".to_owned(),
        )),
    ]
}

pub fn dynamic_css() -> String {
    format!(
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
    )
}

/// Derives sort mode, NSFW flag, and ABI v2 `SearchQueryPolicy` from current settings.
pub fn derive_search_policy(
    settings: &BetterSearchSettings,
) -> (SearchSortMode, Option<bool>, Option<SearchQueryPolicy>) {
    let sort = match settings.default_sort.as_str() {
        "newest" => SearchSortMode::Newest,
        "oldest" => SearchSortMode::Oldest,
        "relevant" => SearchSortMode::Relevant,
        _ => SearchSortMode::Default,
    };
    let include_nsfw = match settings.include_nsfw.as_str() {
        "include" => Some(true),
        "exclude" => Some(false),
        _ => None,
    };
    let default_sort = match sort {
        SearchSortMode::Newest => Some(0),
        SearchSortMode::Oldest => Some(1),
        SearchSortMode::Relevant => Some(2),
        SearchSortMode::Default => None,
    };
    let policy = if sort == SearchSortMode::Default && include_nsfw.is_none() {
        None
    } else {
        Some(SearchQueryPolicy {
            strip_default_filters: include_nsfw == Some(false),
            preserve_user_filters: true,
            include_nsfw,
            default_sort,
        })
    };
    (sort, include_nsfw, policy)
}

/// Builds the quick-copy button injected into a search result row when enabled.
pub fn search_result_action_button(msg_id: u64, show_actions: bool) -> Option<UiElement> {
    if !show_actions || msg_id == 0 {
        return None;
    }
    Some(UiElement::Leaf(UiLeafElement::IconButton(
        UiIconButtonSpec {
            action_id: ACTION_COPY_SEARCH_MSG_ID.to_owned(),
            icon_name: "Copy".to_owned(),
            tooltip: Some("Copy Message ID".to_owned()),
            target_id: Some(msg_id.to_string()),
            payload_json: None,
            color: None,
            active: false,
        },
    )))
}

fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
    let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
    if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    head.parse::<u64>().ok().filter(|&n| n != 0)
}

fn extract_search_msg_id(node: &UiNodeSnapshot) -> Option<u64> {
    node.id_number
        .filter(|&n| n != 0)
        .or_else(|| {
            node.id_name
                .as_deref()
                .and_then(|s| parse_prefixed_u64(s, "search-result-row-"))
        })
        .or_else(|| {
            node.automation_id
                .as_deref()
                .and_then(|s| parse_prefixed_u64(s, "search-result-row-"))
        })
}

#[phencord_sdk::plugin_v2(
    id = "betterSearch",
    name = "BetterSearch",
    description = "Enhances message search with default sort/NSFW query options and quick search-result actions",
    authors = ["aerosstube"],
    tags = ["Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme, Notifications, UiSurface],
    needs_v2 = [UiTapLayout, ClipboardWrite, ClientUiPolicy],
    hooks = [UiLayout, UiAction],
)]
#[derive(Debug, Default)]
pub struct BetterSearch {
    enabled: bool,
}

impl BetterSearch {
    fn sync_policy(&self, cx: &mut CxV2<'_, BetterSearchSettings>) {
        let (_, _, policy) = derive_search_policy(cx.settings());
        let _ = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::SearchQueryPolicy(policy));
    }

    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, BetterSearchSettings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.sync_policy(cx);
        cx.ui().set_css(&dynamic_css())?;
        cx.ui_tap().set_ui_targets(&better_search_targets())?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, BetterSearchSettings>) {
        self.enabled = false;
        let _ = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::SearchQueryPolicy(None));
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui().clear_css();
    }

    pub fn apply_setting_change(
        &mut self,
        cx: &mut CxV2<'_, BetterSearchSettings>,
        key: &str,
    ) {
        if !self.enabled {
            return;
        }
        if key == "showResultActions" {
            let _ = cx.ui().request_refresh();
        } else {
            self.sync_policy(cx);
        }
    }

    pub fn handle_ui_action(
        &mut self,
        cx: &mut CxV2<'_, BetterSearchSettings>,
        action: &UiActionEvent,
    ) {
        if !self.enabled || action.action_id != ACTION_COPY_SEARCH_MSG_ID {
            return;
        }
        let Some(id_str) = action
            .target_id
            .as_deref()
            .filter(|s| s.parse::<u64>().is_ok_and(|n| n != 0))
        else {
            return;
        };
        if cx.system().copy_text(id_str).unwrap_or(false) {
            let _ = cx
                .system()
                .show_typed_toast("Copied message ID", ToastKind::Success);
        } else {
            let _ = cx
                .system()
                .show_typed_toast("Failed to copy message ID", ToastKind::Failure);
        }
    }
}

impl Plugin for BetterSearch {
    type Settings = BetterSearchSettings;

    fn manifest() -> PluginManifest {
        BetterSearch::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for BetterSearch {
    fn manifest_v2() -> PluginManifestV2 {
        BetterSearch::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        self.apply_setting_change(cx, key);
    }

    fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
        self.handle_ui_action(cx, action);
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || node.matched_target_idx > 1 {
            return Vec::new();
        }
        let Some(msg_id) = extract_search_msg_id(node) else {
            return Vec::new();
        };
        let show = cx.settings().show_result_actions;
        search_result_action_button(msg_id, show)
            .map(|el| vec![UiOp::PushElement(el)])
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
