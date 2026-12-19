//! Unit tests for `CharacterCounter` tiers, polling throttle, pane switching, and errors.

#![forbid(unsafe_code)]

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    CxV2, Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks, PluginV2,
    SettingReader, UiAncestorInfo, UiColor, UiElement, UiLeafElement, UiLeafTarget,
    UiNodeSnapshot, UiOp, UiTarget, UiTextSpec,
};

use crate::{
    character_counter_badge, character_counter_targets, evaluate_char_count, CharacterCounter,
};

struct TestHostV2 {
    inner: MockHost,
    ui_targets: Vec<UiTarget>,
    composer_reqs: Vec<u64>,
    next_req: u64,
    composer_available: bool,
}

impl TestHostV2 {
    fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<CharacterCounter>(),
            ui_targets: Vec::new(),
            composer_reqs: Vec::new(),
            next_req: 1,
            composer_available: true,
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
        // Mirrors real host `REFRESH_GRANTS_V2`: `GrantV2::UiTapLayout` authorizes `request_refresh`.
        self.inner.refresh_requests += 1;
        Ok(())
    }
}

impl HostApiV2 for TestHostV2 {
    fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
        self.ui_targets = targets.to_vec();
        Ok(())
    }
    fn request_composer_text(&mut self) -> Result<u64, HostError> {
        if !self.composer_available {
            return Err(HostError::Unavailable);
        }
        let id = self.next_req;
        self.next_req += 1;
        self.composer_reqs.push(id);
        Ok(id)
    }
}

fn text_badge(text: &str, color: UiColor, bold: bool) -> UiElement {
    UiElement::Leaf(UiLeafElement::Text(UiTextSpec {
        text: text.to_owned(),
        color: Some(color),
        font_size_px: Some(11.0),
        bold,
        tooltip: None,
    }))
}

#[test]
fn renders_badge_tiers_and_tracks_live_composer_text() {
    let m = <CharacterCounter as PluginV2>::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "characterCounter");
    assert_eq!(m.base.needs, vec![Grant::Time]);
    assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout, GrantV2::ComposerRead]);
    assert_eq!(
        m.hooks,
        ImplementedHooks::UI_LAYOUT | ImplementedHooks::ASYNC_CALLBACKS
    );
    assert_eq!(
        character_counter_targets(),
        vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            "composer-area".to_owned()
        ))]
    );

    assert_eq!(character_counter_badge(0, true), None);
    assert_eq!(
        character_counter_badge(42, true),
        Some(text_badge(
            "42 / 2000",
            UiColor::SemanticToken("muted".to_owned()),
            false
        ))
    );
    assert_eq!(
        character_counter_badge(1550, true),
        Some(text_badge("1550 / 2000", UiColor::Rgba(0xFAA6_1AFF), false))
    );
    assert_eq!(
        character_counter_badge(1900, true),
        Some(text_badge("1900 / 2000", UiColor::Rgba(0xF047_47FF), true))
    );
    assert_eq!(
        character_counter_badge(2050, false),
        Some(text_badge(
            "2050 / 2000",
            UiColor::SemanticToken("muted".to_owned()),
            true
        ))
    );
    assert_eq!(evaluate_char_count("abc", true).remaining, 1997);

    let mut host = TestHostV2::new();
    let mut plugin = CharacterCounter::default();
    plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
    assert_eq!(host.ui_targets.len(), 1);

    assert!(plugin.poll_live_composer_count_at(&mut CxV2::new(&mut host), 100, false));
    // Duplicate poll while in-flight suppressed even when force = true.
    assert!(!plugin.poll_live_composer_count_at(&mut CxV2::new(&mut host), 500, true));
    let r1 = host.composer_reqs.remove(0);
    plugin.on_composer_text(&mut CxV2::new(&mut host), r1, Some("helloworldx"));
    assert_eq!(plugin.last_observed_char_count(), 11);
    assert_eq!(host.inner.refresh_requests, 1);

    // Inside 150 ms throttle window -> skipped.
    assert!(!plugin.poll_live_composer_count_at(&mut CxV2::new(&mut host), 240, false));
    // After 150 ms -> polls again.
    assert!(plugin.poll_live_composer_count_at(&mut CxV2::new(&mut host), 250, false));
    let r2 = host.composer_reqs.remove(0);
    // Stale req_id must not overwrite count or clear in_flight_req.
    plugin.on_composer_text(&mut CxV2::new(&mut host), r1, Some("stale"));
    assert_eq!(plugin.last_observed_char_count(), 11);
    assert!(!plugin.poll_live_composer_count_at(&mut CxV2::new(&mut host), 500, true));
    plugin.on_composer_text(
        &mut CxV2::new(&mut host),
        r2,
        Some("phencord_mac_arm64_replace+inserted @Ally"),
    );
    assert_eq!(plugin.last_observed_char_count(), 41);

    // Switching pane via `on_ui` forces an immediate poll and emits the badge.
    host.inner.now_ms = 260;
    let node = UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: None,
        id_number: None,
        automation_id: Some("composer-area".to_owned()),
        label: None,
        child_count: 1,
        background_rgba: None,
        view_id: None,
        nearest_id: None,
        ancestors: vec![UiAncestorInfo {
            id_name: Some("chat-pane".to_owned()),
            id_number: None,
            automation_id: None,
            label: Some("general".to_owned()),
        }],
    };
    let ops = plugin.on_ui(&mut CxV2::new(&mut host), &node);
    assert!(matches!(ops.as_slice(), [UiOp::PushElement(_)]));
    let r3 = host.composer_reqs.remove(0);
    plugin.on_composer_text(&mut CxV2::new(&mut host), r3, None);
    assert_eq!(plugin.last_observed_char_count(), 0);

    // Unavailable composer records last_poll_ms so errors do not spam every frame.
    host.composer_available = false;
    assert!(!plugin.poll_live_composer_count_at(&mut CxV2::new(&mut host), 500, false));
    host.composer_available = true;
    assert!(!plugin.poll_live_composer_count_at(&mut CxV2::new(&mut host), 550, false));
    assert!(plugin.poll_live_composer_count_at(&mut CxV2::new(&mut host), 650, false));
    let r4 = host.composer_reqs.remove(0);

    plugin.apply_disable(&mut CxV2::new(&mut host));
    // Late response after disable must be ignored.
    plugin.on_composer_text(&mut CxV2::new(&mut host), r4, Some("late"));
    assert_eq!(plugin.last_observed_char_count(), 0);
    assert!(host.ui_targets.is_empty());
}
