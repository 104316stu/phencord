//! Unit tests for `BetterSearch` policy sync, CSS, targets, and quick-copy action.

#![forbid(unsafe_code)]

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    ClientUiPolicyPatch, CxV2, Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks,
    PluginV2, SearchQueryPolicy, SettingReader, ToastKind, UiActionEvent, UiElement,
    UiIconButtonSpec, UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget,
};

use crate::{
    better_search_targets, derive_search_policy, dynamic_css, search_result_action_button,
    BetterSearch, BetterSearchSettings, SearchSortMode, ACTION_COPY_SEARCH_MSG_ID,
};

struct TestHostV2 {
    inner: MockHost,
    ui_targets: Vec<UiTarget>,
    policies: Vec<ClientUiPolicyPatch>,
    copied: Vec<String>,
    copy_result: Result<bool, HostError>,
    toasts: Vec<(String, ToastKind)>,
}

impl TestHostV2 {
    fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<BetterSearch>(),
            ui_targets: Vec::new(),
            policies: Vec::new(),
            copied: Vec::new(),
            copy_result: Ok(true),
            toasts: Vec::new(),
        }
    }
}

impl SettingReader for TestHostV2 {
    fn get_bool(&self, k: &str) -> Option<bool> {
        self.inner.get_bool(k)
    }
    fn get_string(&self, k: &str) -> Option<String> {
        self.inner.get_string(k)
    }
    fn get_number(&self, k: &str) -> Option<f64> {
        self.inner.get_number(k)
    }
}

impl HostApi for TestHostV2 {
    fn log(&mut self, l: phencord_sdk::LogLevel, m: &str) {
        self.inner.log(l, m);
    }
    fn now_ms(&mut self) -> Result<u64, HostError> {
        self.inner.now_ms()
    }
    fn unix_ms(&mut self) -> Result<u64, HostError> {
        self.inner.unix_ms()
    }
    fn store_get(&mut self, k: &str) -> Result<Option<String>, HostError> {
        self.inner.store_get(k)
    }
    fn store_set(&mut self, k: &str, v: &str) -> Result<(), HostError> {
        self.inner.store_set(k, v)
    }
    fn store_remove(&mut self, k: &str) -> Result<(), HostError> {
        self.inner.store_remove(k)
    }
    fn store_clear(&mut self) -> Result<(), HostError> {
        self.inner.store_clear()
    }
    fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.current_user_id()
    }
    fn is_own_account(&mut self, u: &str) -> Result<bool, HostError> {
        self.inner.is_own_account(u)
    }
    fn is_foreign_user(&mut self, u: &str) -> Result<bool, HostError> {
        self.inner.is_foreign_user(u)
    }
    fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_channel_id()
    }
    fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_guild_id()
    }
    fn emit_local_notice(&mut self, c: &str, b: &str) -> Result<(), HostError> {
        self.inner.emit_local_notice(c, b)
    }
    fn set_call_idle_policy(&mut self, d: bool, a: bool) -> Result<(), HostError> {
        self.inner.set_call_idle_policy(d, a)
    }
    fn set_notification_volume_scale(&mut self, s: Option<f32>) -> Result<(), HostError> {
        self.inner.set_notification_volume_scale(s)
    }
    fn set_volume_boost(&mut self, m: Option<f64>) -> Result<(), HostError> {
        self.inner.set_volume_boost(m)
    }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
        self.inner.os_double_click_ms()
    }
    fn request_streamer_mode(&mut self, e: bool) -> Result<(), HostError> {
        self.inner.request_streamer_mode(e)
    }
    fn narrator_speak(&mut self, u: &phencord_sdk::NarratorUtterance) -> Result<(), HostError> {
        self.inner.narrator_speak(u)
    }
    fn narrator_stop(&mut self) -> Result<(), HostError> {
        self.inner.narrator_stop()
    }
    fn show_toast(&mut self, t: &str, b: &str) -> Result<(), HostError> {
        self.inner.show_toast(t, b)
    }
    fn upsert_badge(&mut self, b: &phencord_sdk::UiBadge) -> Result<(), HostError> {
        self.inner.upsert_badge(b)
    }
    fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_badge(id)
    }
    fn upsert_panel_item(&mut self, i: &phencord_sdk::UiPanelItem) -> Result<(), HostError> {
        self.inner.upsert_panel_item(i)
    }
    fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_panel_item(id)
    }
    fn register_menu_item(&mut self, i: &phencord_sdk::UiMenuItem) -> Result<(), HostError> {
        self.inner.register_menu_item(i)
    }
    fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.unregister_menu_item(id)
    }
    fn set_css(&mut self, css: &str) -> Result<(), HostError> {
        self.inner.set_css(css)
    }
    fn clear_css(&mut self) -> Result<(), HostError> {
        self.inner.clear_css()
    }
    fn set_semantic_tokens(&mut self, t: &[phencord_sdk::ThemeToken]) -> Result<(), HostError> {
        self.inner.set_semantic_tokens(t)
    }
    fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
        self.inner.clear_semantic_tokens()
    }
    fn request_refresh(&mut self) -> Result<(), HostError> {
        self.inner.request_refresh()
    }
}

impl HostApiV2 for TestHostV2 {
    fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
        self.ui_targets = targets.to_vec();
        Ok(())
    }
    fn set_client_ui_policy(&mut self, patch: &ClientUiPolicyPatch) -> Result<(), HostError> {
        self.policies.push(patch.clone());
        Ok(())
    }
    fn copy_text(&mut self, text: &str) -> Result<bool, HostError> {
        self.copied.push(text.to_owned());
        self.copy_result
    }
    fn show_typed_toast(&mut self, body: &str, kind: ToastKind) -> Result<(), HostError> {
        self.toasts.push((body.to_owned(), kind));
        Ok(())
    }
}

#[test]
fn wires_query_policy_hot_reload_css_and_copy_button() {
    let m = <BetterSearch as PluginV2>::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "betterSearch");
    assert_eq!(
        m.base.needs,
        vec![Grant::DynamicTheme, Grant::Notifications, Grant::UiSurface]
    );
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::UiTapLayout,
            GrantV2::ClipboardWrite,
            GrantV2::ClientUiPolicy
        ]
    );
    assert_eq!(
        m.hooks,
        ImplementedHooks::UI_LAYOUT | ImplementedHooks::UI_ACTION
    );
    assert_eq!(m.base.settings.len(), 3);
    assert_eq!(
        better_search_targets(),
        vec![
            UiTarget::Leaf(UiLeafTarget::IdOrAutomation("search-result-row".to_owned())),
            UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
                "search-result-row-".to_owned()
            )),
        ]
    );
    assert!(dynamic_css().contains("--phencord-better-search-filter-count: 9;"));

    let default_settings = BetterSearchSettings {
        default_sort: "default".to_owned(),
        include_nsfw: "default".to_owned(),
        show_result_actions: true,
    };
    assert_eq!(
        derive_search_policy(&default_settings),
        (SearchSortMode::Default, None, None)
    );

    let mut host = TestHostV2::new();
    host.inner.set_string("defaultSort", "oldest");
    host.inner.set_string("includeNsfw", "include");
    let mut plugin = BetterSearch::default();
    plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
    assert_eq!(host.ui_targets.len(), 2);
    assert!(host.inner.css.is_some());
    assert_eq!(
        host.policies.last(),
        Some(&ClientUiPolicyPatch::SearchQueryPolicy(Some(
            SearchQueryPolicy {
                strip_default_filters: false,
                preserve_user_filters: true,
                include_nsfw: Some(true),
                default_sort: Some(1),
            }
        )))
    );

    host.inner.set_string("defaultSort", "newest");
    host.inner.set_string("includeNsfw", "default");
    plugin.apply_setting_change(&mut CxV2::new(&mut host), "defaultSort");
    assert_eq!(
        host.policies.last(),
        Some(&ClientUiPolicyPatch::SearchQueryPolicy(Some(
            SearchQueryPolicy {
                strip_default_filters: false,
                preserve_user_filters: true,
                include_nsfw: None,
                default_sort: Some(0),
            }
        )))
    );

    host.inner.set_string("defaultSort", "relevant");
    host.inner.set_string("includeNsfw", "exclude");
    plugin.apply_setting_change(&mut CxV2::new(&mut host), "includeNsfw");
    assert_eq!(
        host.policies.last(),
        Some(&ClientUiPolicyPatch::SearchQueryPolicy(Some(
            SearchQueryPolicy {
                strip_default_filters: true,
                preserve_user_filters: true,
                include_nsfw: Some(false),
                default_sort: Some(2),
            }
        )))
    );

    let policies_before = host.policies.len();
    host.inner.set_bool("showResultActions", false);
    plugin.apply_setting_change(&mut CxV2::new(&mut host), "showResultActions");
    assert_eq!(host.policies.len(), policies_before);
    assert_eq!(host.inner.refresh_requests, 1);
    host.inner.set_bool("showResultActions", true);

    assert_eq!(search_result_action_button(0, true), None);
    assert_eq!(search_result_action_button(123456, false), None);
    assert_eq!(
        search_result_action_button(123456, true),
        Some(UiElement::Leaf(UiLeafElement::IconButton(
            UiIconButtonSpec {
                action_id: ACTION_COPY_SEARCH_MSG_ID.to_owned(),
                icon_name: "Copy".to_owned(),
                tooltip: Some("Copy Message ID".to_owned()),
                target_id: Some("123456".to_owned()),
                payload_json: None,
                color: None,
                active: false,
            }
        )))
    );

    // Matches both named-int `id_number` and `2.0.101686` `search-result-row-<id>`.
    let node_prefixed = UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 1,
        id_name: None,
        id_number: None,
        automation_id: Some("search-result-row-123456".to_owned()),
        label: None,
        child_count: 1,
        background_rgba: None,
        view_id: None,
        nearest_id: None,
        ancestors: Vec::new(),
    };
    assert_eq!(
        plugin.on_ui(&mut CxV2::new(&mut host), &node_prefixed),
        vec![UiOp::PushElement(
            search_result_action_button(123456, true).unwrap()
        )]
    );

    plugin.handle_ui_action(
        &mut CxV2::new(&mut host),
        &UiActionEvent {
            action_id: ACTION_COPY_SEARCH_MSG_ID.to_owned(),
            target_id: Some("123456".to_owned()),
            payload_json: None,
        },
    );
    assert_eq!(host.copied, vec!["123456".to_owned()]);
    assert!(host
        .toasts
        .iter()
        .any(|(b, k)| b == "Copied message ID" && *k == ToastKind::Success));

    // Failed clipboard write shows Failure toast instead of Success.
    host.toasts.clear();
    host.copy_result = Ok(false);
    plugin.handle_ui_action(
        &mut CxV2::new(&mut host),
        &UiActionEvent {
            action_id: ACTION_COPY_SEARCH_MSG_ID.to_owned(),
            target_id: Some("123456".to_owned()),
            payload_json: None,
        },
    );
    assert!(host
        .toasts
        .iter()
        .any(|(b, k)| b == "Failed to copy message ID" && *k == ToastKind::Failure));
    assert!(!host.toasts.iter().any(|(_, k)| *k == ToastKind::Success));

    host.toasts.clear();
    host.copy_result = Err(HostError::Unavailable);
    plugin.handle_ui_action(
        &mut CxV2::new(&mut host),
        &UiActionEvent {
            action_id: ACTION_COPY_SEARCH_MSG_ID.to_owned(),
            target_id: Some("123456".to_owned()),
            payload_json: None,
        },
    );
    assert!(host
        .toasts
        .iter()
        .any(|(b, k)| b == "Failed to copy message ID" && *k == ToastKind::Failure));

    plugin.apply_disable(&mut CxV2::new(&mut host));
    assert!(host.ui_targets.is_empty());
    assert!(host.inner.css.is_none());
    assert_eq!(
        host.policies.last(),
        Some(&ClientUiPolicyPatch::SearchQueryPolicy(None))
    );
}
