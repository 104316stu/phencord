//! WASM `@0.2.0` port of `NoPendingCount` (`noPendingCount`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, SettingValue,
    Settings, UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct NoPendingCountSettings {
    #[setting(
        key = "hideFriendRequestsCount",
        label = "Hide Friend Requests Count",
        description = "Hide incoming friend requests count",
        default = true,
        requires_restart = true
    )]
    pub hide_friend_requests_count: bool,
    #[setting(
        key = "hideMessageRequestsCount",
        label = "Hide Message Requests Count",
        description = "Hide message requests count",
        default = true,
        requires_restart = true
    )]
    pub hide_message_requests_count: bool,
    #[setting(
        key = "hidePremiumOffersCount",
        label = "Hide Premium Offers Count",
        description = "Hide nitro offers count",
        default = true,
        requires_restart = true
    )]
    pub hide_premium_offers_count: bool,
}

/// Builds DynamicTheme CSS rules for enabled pending-count suppression toggles.
pub fn build_css(settings: NoPendingCountSettings) -> Option<String> {
    if !settings.hide_friend_requests_count
        && !settings.hide_message_requests_count
        && !settings.hide_premium_offers_count
    {
        return None;
    }
    let mut css = String::from("/* Phencord: NoPendingCount */\n");
    if settings.hide_friend_requests_count {
        css.push_str(
            ":root { --phencord-hide-friend-requests-count: 1; }\n\
             [data-list-item-id*=\"___friends\"] [class*=\"numberBadge\"],\n\
             [aria-label*=\"Friend Requests\"] [class*=\"numberBadge\"],\n\
             [data-tab-id=\"PENDING\"] [class*=\"numberBadge\"] {\n\
                 display: none !important;\n\
             }\n",
        );
    }
    if settings.hide_message_requests_count {
        css.push_str(
            ":root { --phencord-hide-message-requests-count: 1; }\n\
             [data-list-item-id*=\"___message-requests\"] [class*=\"numberBadge\"],\n\
             a[href=\"/message-requests\"] [class*=\"numberBadge\"],\n\
             [aria-label*=\"Message Requests\"] [class*=\"numberBadge\"] {\n\
                 display: none !important;\n\
             }\n",
        );
    }
    if settings.hide_premium_offers_count {
        css.push_str(
            ":root { --phencord-hide-premium-offers-count: 1; }\n\
             [data-list-item-id*=\"___nitro\"] [class*=\"numberBadge\"],\n\
             a[href=\"/store\"] [class*=\"numberBadge\"],\n\
             [aria-label*=\"Nitro\"] [class*=\"numberBadge\"],\n\
             [class*=\"premiumTab\"] [class*=\"numberBadge\"] {\n\
                 display: none !important;\n\
             }\n",
        );
    }
    Some(css)
}

/// Builds `UiTapLayout` targets strictly for enabled pending-count categories.
pub fn pending_count_targets(settings: NoPendingCountSettings) -> Vec<UiTarget> {
    let mut targets = Vec::new();
    if settings.hide_friend_requests_count {
        targets.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "friend-requests-badge".to_owned(),
        )));
        targets.push(UiTarget::Within(UiLeafTarget::IdOrAutomation(
            "friend-requests".to_owned(),
        )));
    }
    if settings.hide_message_requests_count {
        targets.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "message-requests-badge".to_owned(),
        )));
        targets.push(UiTarget::Within(UiLeafTarget::IdOrAutomation(
            "message-requests".to_owned(),
        )));
    }
    if settings.hide_premium_offers_count {
        targets.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "nitro-badge".to_owned(),
        )));
        targets.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "premium-offers-badge".to_owned(),
        )));
        targets.push(UiTarget::Within(UiLeafTarget::IdOrAutomation(
            "nitro-tab".to_owned(),
        )));
        targets.push(UiTarget::Within(UiLeafTarget::IdOrAutomation(
            "store-tab".to_owned(),
        )));
    }
    targets
}

fn is_numeric_badge_label(label: &str) -> bool {
    let trimmed = label.trim();
    if trimmed.is_empty() || trimmed.len() > 6 {
        return false;
    }
    let digits = trimmed.strip_suffix('+').unwrap_or(trimmed);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

fn is_badge_token(s: &str) -> bool {
    let mut matched = false;
    for raw in s.split(['-', '_', '.', ':', ' ']) {
        if raw.is_empty() {
            continue;
        }
        let tok = raw.to_ascii_lowercase();
        if matches!(
            tok.as_str(),
            "account"
                | "discount"
                | "country"
                | "profile"
                | "role"
                | "staff"
                | "verified"
                | "achievement"
                | "hypesquad"
                | "early"
        ) {
            return false;
        }
        if matches!(tok.as_str(), "badge" | "numberbadge" | "count") {
            matched = true;
        }
    }
    matched
}

fn matches_direct_badge_prefix(s: &str, settings: NoPendingCountSettings) -> bool {
    (settings.hide_friend_requests_count && s.starts_with("friend-requests-badge"))
        || (settings.hide_message_requests_count && s.starts_with("message-requests-badge"))
        || (settings.hide_premium_offers_count
            && (s.starts_with("nitro-badge") || s.starts_with("premium-offers-badge")))
}

fn is_hideable_badge(node: &UiNodeSnapshot, settings: NoPendingCountSettings) -> bool {
    for cand in [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if matches_direct_badge_prefix(cand, settings) {
            return true;
        }
        if node.child_count <= 1 && is_badge_token(cand) {
            return true;
        }
    }
    node.child_count == 0
        && node
            .label
            .as_deref()
            .is_some_and(is_numeric_badge_label)
}

#[phencord_sdk::plugin_v2(
    id = "noPendingCount",
    name = "NoPendingCount",
    description = "Removes the ping count of incoming friend requests, message requests, and nitro offers.",
    authors = ["aerosstube"],
    tags = ["Notifications", "Appearance"],
    default_enabled = false,
    requires_restart = true,
    needs = [DynamicTheme],
    needs_v2 = [UiTapLayout],
    hooks = [UiLayout],
)]
#[derive(Debug, Default)]
pub struct NoPendingCount {
    enabled: bool,
}

impl NoPendingCount {
    fn sync(&self, cx: &mut CxV2<'_, NoPendingCountSettings>) -> Result<(), PluginError> {
        let s = *cx.settings();
        match build_css(s) {
            Some(css) => cx.ui().set_css(&css)?,
            None => cx.ui().clear_css()?,
        }
        cx.ui_tap().set_ui_targets(&pending_count_targets(s))?;
        Ok(())
    }
}

impl Plugin for NoPendingCount {
    type Settings = NoPendingCountSettings;

    fn manifest() -> PluginManifest {
        NoPendingCount::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for NoPendingCount {
    fn manifest_v2() -> PluginManifestV2 {
        NoPendingCount::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.sync(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui().clear_css();
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        let _ = self.sync(cx);
        let _ = cx.ui().request_refresh();
    }

    fn on_ui(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        node: &UiNodeSnapshot,
    ) -> Vec<UiOp> {
        if !self.enabled {
            return Vec::new();
        }
        if is_hideable_badge(node, *cx.settings()) {
            vec![UiOp::Hide]
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests;
