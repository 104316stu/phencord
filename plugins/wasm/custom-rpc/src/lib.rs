//! WASM Component v0.2 port of `CustomRPC` (`customRPC`).
//!
//! Replaces OS RPC IPC and config cloning with typed WIT v0.2
//! `host-system::update-custom-rpc`.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod builder;
mod spec;
mod url_guard;

pub use builder::{
    build_custom_rpc, build_custom_rpc_activity, build_custom_rpc_snapshot, dynamic_css,
    snapshot_to_activity_json, validate_snowflake,
};
use phencord_sdk::{
    CustomRpcSnapshot, Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue,
};
pub use spec::CustomRpcSettings;

const STORE_KEY_ACTIVITY: &str = "activity";

#[phencord_sdk::plugin_v2(
    id = "customRPC",
    name = "CustomRPC",
    description = "Add a fully customisable Rich Presence (Game status) to your Discord profile",
    authors = ["aerosstube"],
    tags = ["Activity", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    deps = ["_api/userSettings"],
    needs = [DynamicTheme, LocalStore, Notifications, Time],
    needs_v2 = [RpcIpc],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct CustomRpc {
    enabled: bool,
    app_opened_ms: Option<u64>,
    last_notice: String,
    pending_snapshot: Option<Option<CustomRpcSnapshot>>,
    last_published_snapshot: Option<Option<CustomRpcSnapshot>>,
}

impl CustomRpc {
    /// Returns the most recently built snapshot awaiting or sent to `host-system::rpc-ipc`.
    pub fn pending_snapshot(&self) -> Option<&Option<CustomRpcSnapshot>> {
        self.pending_snapshot.as_ref()
    }

    fn show_notice_once(&mut self, cx: &mut Cx<'_, CustomRpcSettings>, notice: &str) {
        if self.last_notice == notice {
            return;
        }
        notice.clone_into(&mut self.last_notice);
        if !notice.is_empty() {
            cx.log().warn(&format!("CustomRPC: {notice}"));
            let _ = cx.ui().show_toast("CustomRPC", notice);
        }
    }

    fn rebuild_and_stage(&mut self, cx: &mut Cx<'_, CustomRpcSettings>) {
        if let Some(css) = dynamic_css(cx.settings()) {
            let _ = cx.ui().set_css(&css);
        } else {
            let _ = cx.ui().clear_css();
        }

        let now_ms = cx.time().unix_ms().unwrap_or(0);
        let started_ms = *self.app_opened_ms.get_or_insert(now_ms);
        let mut notes = Vec::new();
        let built = build_custom_rpc_snapshot(cx.settings(), started_ms, now_ms, &mut notes);
        if let Err(reason) = &built {
            notes.insert(0, reason.clone());
        }
        let notice = notes.join(". ");
        self.show_notice_once(cx, &notice);

        match built {
            Ok(Some(snapshot)) => {
                if let Ok(json) = serde_json::to_string(&snapshot_to_activity_json(&snapshot)) {
                    let _ = cx.store().set(STORE_KEY_ACTIVITY, &json);
                }
                self.pending_snapshot = Some(Some(snapshot));
            }
            _ => {
                self.pending_snapshot = Some(None);
            }
        }
    }

    /// Flushes any staged snapshot to `host-system::rpc-ipc`.
    pub fn sync_v2(&mut self, cx: &mut CxV2<'_, CustomRpcSettings>) {
        let Some(next) = self.pending_snapshot.take() else {
            return;
        };
        if self.last_published_snapshot.as_ref() == Some(&next) {
            return;
        }
        if cx.system().update_custom_rpc(next.as_ref()).is_ok() {
            self.last_published_snapshot = Some(next);
        } else {
            self.pending_snapshot = Some(next);
        }
    }
}

impl Plugin for CustomRpc {
    type Settings = CustomRpcSettings;

    fn manifest() -> PluginManifest {
        CustomRpc::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.app_opened_ms = Some(cx.time().unix_ms().unwrap_or(0));
        self.rebuild_and_stage(cx);
        Ok(())
    }

    fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        self.last_notice.clear();
        self.pending_snapshot = None;
        self.last_published_snapshot = None;
        let _ = cx.ui().clear_css();
    }

    fn on_setting_changed(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        self.rebuild_and_stage(cx);
    }
}

impl PluginV2 for CustomRpc {
    fn manifest_v2() -> PluginManifestV2 {
        CustomRpc::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.with_v1(|v1| self.enable(v1))?;
        self.sync_v2(cx);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        let _ = cx.system().update_custom_rpc(None);
        cx.with_v1(|v1| self.disable(v1));
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        value: &SettingValue,
    ) {
        cx.with_v1(|v1| self.on_setting_changed(v1, key, value));
        if self.enabled {
            self.sync_v2(cx);
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_guard;
