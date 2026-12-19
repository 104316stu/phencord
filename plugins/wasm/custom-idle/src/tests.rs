//! Unit tests for `CustomIdle` (`customIdle`).

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    CustomIdlePolicy, CxV2, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks, LogLevel,
    PluginV2, SettingReader,
};

use crate::{custom_idle_policy, CustomIdle, CustomIdleSettings, IdlePolicy};

struct IdleMockHost {
    inner: MockHost,
    idle_policy: Option<Option<CustomIdlePolicy>>,
    idle_updates: usize,
    next_timer: u64,
    timers: Vec<(u64, u64, bool)>,
    cancelled_timers: Vec<u64>,
}

impl IdleMockHost {
    fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<CustomIdle>(),
            idle_policy: None,
            idle_updates: 0,
            next_timer: 1,
            timers: Vec::new(),
            cancelled_timers: Vec::new(),
        }
    }
}

impl SettingReader for IdleMockHost {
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

impl HostApi for IdleMockHost {
    fn log(&mut self, l: LogLevel, m: &str) {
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
    fn is_own_account(&mut self, id: &str) -> Result<bool, HostError> {
        self.inner.is_own_account(id)
    }
    fn is_foreign_user(&mut self, id: &str) -> Result<bool, HostError> {
        self.inner.is_foreign_user(id)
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
    fn set_call_idle_policy(&mut self, a: bool, b: bool) -> Result<(), HostError> {
        self.inner.set_call_idle_policy(a, b)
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

impl HostApiV2 for IdleMockHost {
    fn set_custom_idle_policy(
        &mut self,
        policy: Option<CustomIdlePolicy>,
    ) -> Result<(), HostError> {
        self.idle_policy = Some(policy);
        self.idle_updates += 1;
        Ok(())
    }

    fn set_timer(&mut self, interval_ms: u64, repeating: bool) -> Result<u64, HostError> {
        let id = self.next_timer;
        self.next_timer += 1;
        self.timers.push((id, interval_ms, repeating));
        Ok(id)
    }

    fn cancel_timer(&mut self, timer_id: u64) -> Result<(), HostError> {
        self.cancelled_timers.push(timer_id);
        Ok(())
    }
}

#[test]
fn manifest_v2_and_policy_clamping_match_native() {
    let manifest = <CustomIdle as PluginV2>::manifest_v2();
    assert_eq!(manifest.base.id, "customIdle");
    assert_eq!(manifest.needs_v2, vec![GrantV2::PresenceControl, GrantV2::Timers]);
    assert!(manifest.hooks.contains(ImplementedHooks::TIMER_CALLBACK));
    assert_eq!(manifest.base.settings.len(), 1);
    assert_eq!(manifest.base.settings[0].key, "idleTimeout");

    assert_eq!(
        custom_idle_policy(&CustomIdleSettings { idle_timeout: 0.0 }),
        IdlePolicy { timeout_ms: None }
    );
    assert_eq!(
        custom_idle_policy(&CustomIdleSettings { idle_timeout: 10.0 }),
        IdlePolicy {
            timeout_ms: Some(600_000)
        }
    );
    assert_eq!(
        custom_idle_policy(&CustomIdleSettings { idle_timeout: 2000.0 }),
        IdlePolicy {
            timeout_ms: Some(86_400_000)
        }
    );
}

#[test]
fn syncs_policy_timer_store_and_cleans_up_on_disable() {
    let mut host = IdleMockHost::new();
    let mut plugin = CustomIdle::default();

    plugin.sync_with_host(&CustomIdleSettings { idle_timeout: 15.0 }, &mut host);
    assert_eq!(plugin.active_policy(), Some(IdlePolicy { timeout_ms: Some(900_000) }));
    assert_eq!(plugin.active_timer_id(), Some(1));
    assert_eq!(
        host.idle_policy,
        Some(Some(CustomIdlePolicy {
            disable_auto_idle: false,
            timeout_ms: 900_000,
        }))
    );
    assert_eq!(host.timers, vec![(1, 900_000, true)]);
    assert_eq!(host.inner.store.get("state").map(String::as_str), Some("{\"timeoutMs\":900000}"));

    // Timer tick re-applies active policy via PluginV2 + CxV2 and ignores wrong timer_id.
    let before = host.idle_updates;
    {
        let mut cx_v2 = CxV2::new(&mut host);
        plugin.on_timer(&mut cx_v2, 999, 1_000);
    }
    assert_eq!(host.idle_updates, before);
    {
        let mut cx_v2 = CxV2::new(&mut host);
        plugin.on_timer(&mut cx_v2, 1, 1_000);
    }
    assert_eq!(host.idle_updates, before + 1);

    // Switching to 0 disables auto-idle explicitly and cancels existing timer.
    plugin.sync_with_host(&CustomIdleSettings { idle_timeout: 0.0 }, &mut host);
    assert_eq!(host.cancelled_timers, vec![1]);
    assert_eq!(plugin.active_timer_id(), None);
    assert_eq!(
        host.idle_policy,
        Some(Some(CustomIdlePolicy {
            disable_auto_idle: true,
            timeout_ms: 0,
        }))
    );
    assert_eq!(host.inner.store.get("state").map(String::as_str), Some("{\"timeoutMs\":null}"));

    // Re-arm and verify disable clears policy and timer.
    plugin.sync_with_host(&CustomIdleSettings { idle_timeout: 5.0 }, &mut host);
    assert_eq!(plugin.active_timer_id(), Some(2));
    plugin.disable_with_host(&mut host);
    assert_eq!(host.cancelled_timers, vec![1, 2]);
    assert_eq!(host.idle_policy, Some(None));
    assert!(plugin.active_policy().is_none());
}
