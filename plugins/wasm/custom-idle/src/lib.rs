//! WASM v0.2 port of `CustomIdle` (`customIdle`).
//! Uses `host-presence` policy + host-managed `guest-timers` (zero `std::thread`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    CustomIdlePolicy, Cx, CxV2, HostApiV2, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, SettingValue, Settings,
};
use serde_json::json;

const MIN_IDLE_TIMEOUT_MS: u64 = 60_000;
const MAX_IDLE_TIMEOUT_MS: u64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Settings)]
pub struct CustomIdleSettings {
    #[setting(
        key = "idleTimeout",
        label = "Idle Timeout",
        description = "Minutes before Discord goes idle (0 to disable auto-idle)",
        default = 10.0,
        min = 0.0,
        max = 1440.0,
        step = 1.0,
        unit = "min"
    )]
    pub idle_timeout: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdlePolicy {
    /// `None` means auto-idle is disabled (`idleTimeout == 0`).
    pub timeout_ms: Option<u64>,
}

impl IdlePolicy {
    pub fn to_host_policy(self) -> CustomIdlePolicy {
        match self.timeout_ms {
            Some(ms) => CustomIdlePolicy {
                disable_auto_idle: false,
                timeout_ms: ms,
            },
            None => CustomIdlePolicy {
                disable_auto_idle: true,
                timeout_ms: 0,
            },
        }
    }
}

/// Computes the active idle timeout policy from `CustomIdle` settings.
pub fn custom_idle_policy(settings: &CustomIdleSettings) -> IdlePolicy {
    let minutes = settings.idle_timeout.max(0.0).round() as u64;
    let timeout_ms = if minutes == 0 {
        None
    } else {
        Some(
            minutes
                .saturating_mul(60_000)
                .clamp(MIN_IDLE_TIMEOUT_MS, MAX_IDLE_TIMEOUT_MS),
        )
    };
    IdlePolicy { timeout_ms }
}

#[phencord_sdk::plugin_v2(
    id = "customIdle",
    name = "CustomIdle",
    description = "Allows you to set the time before Discord goes idle (or disable auto-idle)",
    authors = ["aerosstube"],
    tags = ["Activity", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [LocalStore],
    needs_v2 = [PresenceControl, Timers],
    hooks = [TimerCallback],
)]
#[derive(Debug, Default)]
pub struct CustomIdle {
    active_policy: Option<IdlePolicy>,
    timer_id: Option<u64>,
}

impl CustomIdle {
    pub fn active_policy(&self) -> Option<IdlePolicy> {
        self.active_policy
    }

    pub fn active_timer_id(&self) -> Option<u64> {
        self.timer_id
    }

    pub fn sync_with_host(&mut self, settings: &CustomIdleSettings, host: &mut dyn HostApiV2) {
        let policy = custom_idle_policy(settings);
        self.active_policy = Some(policy);
        if let Some(old) = self.timer_id.take() {
            let _ = host.cancel_timer(old);
        }
        let _ = host.set_custom_idle_policy(Some(policy.to_host_policy()));
        if let Some(ms) = policy.timeout_ms {
            if let Ok(id) = host.set_timer(ms, true) {
                self.timer_id = Some(id);
            }
        }
        let _ = host.store_set("state", &json!({ "timeoutMs": policy.timeout_ms }).to_string());
    }

    pub fn on_timer_with_host(&mut self, timer_id: u64, host: &mut dyn HostApiV2) {
        if self.timer_id != Some(timer_id) {
            return;
        }
        if let Some(policy) = self.active_policy {
            let _ = host.set_custom_idle_policy(Some(policy.to_host_policy()));
        }
    }

    pub fn disable_with_host(&mut self, host: &mut dyn HostApiV2) {
        self.active_policy = None;
        if let Some(old) = self.timer_id.take() {
            let _ = host.cancel_timer(old);
        }
        let _ = host.set_custom_idle_policy(None);
    }
}

impl Plugin for CustomIdle {
    type Settings = CustomIdleSettings;

    fn manifest() -> PluginManifest {
        CustomIdle::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for CustomIdle {
    fn manifest_v2() -> PluginManifestV2 {
        CustomIdle::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let policy = custom_idle_policy(cx.settings());
        self.active_policy = Some(policy);
        if let Some(old) = self.timer_id.take() {
            let _ = cx.system().cancel_timer(old);
        }
        let _ = cx
            .presence()
            .set_custom_idle_policy(Some(policy.to_host_policy()));
        if let Some(ms) = policy.timeout_ms {
            if let Ok(id) = cx.system().set_timer(ms, true) {
                self.timer_id = Some(id);
            }
        }
        let _ = cx
            .store()
            .set("state", &json!({ "timeoutMs": policy.timeout_ms }).to_string());
        Ok(())
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        let _ = self.enable_v2(cx);
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active_policy = None;
        if let Some(old) = self.timer_id.take() {
            let _ = cx.system().cancel_timer(old);
        }
        let _ = cx.presence().set_custom_idle_policy(None);
    }

    fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, _now_ms: u64) {
        if self.timer_id != Some(timer_id) {
            return;
        }
        if let Some(policy) = self.active_policy {
            let _ = cx
                .presence()
                .set_custom_idle_policy(Some(policy.to_host_policy()));
        }
    }
}

#[cfg(test)]
mod tests;
