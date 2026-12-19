//! `experiments` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::BTreeMap;

use phencord_sdk::{
    Cx, CxV2, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
};
use serde_json::json;

pub const EXPERIMENTS_CSS: &str = "/* Phencord: Experiments developer diagnostics indicator */\n\
:root { --phencord-experiments-panel: 1; }\n";
const MAX_EXPERIMENT_OVERRIDES: usize = 256;
const MAX_EXPERIMENT_ID_BYTES: usize = 128;
const STORE_KEY_STATE: &str = "state";

/// Enables access to Experiments and other dev-only features in Discord.
#[phencord_sdk::plugin_v2(
    id = "experiments",
    name = "Experiments",
    description = "Enable Access to Experiments & other dev-only features in Discord!",
    authors = ["aerosstube"],
    tags = ["Developers", "Utility"],
    needs = [DynamicTheme, LocalStore],
    needs_v2 = [ClientExperiments],
)]
#[derive(Default)]
pub struct ExperimentsPlugin {
    active: bool,
    overrides: BTreeMap<String, i32>,
}

impl ExperimentsPlugin {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn dynamic_css(&self) -> &'static str {
        EXPERIMENTS_CSS
    }

    /// Records a local client-side developer experiment bucket override (capped at 256 entries).
    pub fn set_local_experiment_bucket(&mut self, experiment_id: &str, bucket: i32) {
        let key = experiment_id.trim();
        if key.is_empty() || key.len() > MAX_EXPERIMENT_ID_BYTES {
            return;
        }
        if !self.overrides.contains_key(key) && self.overrides.len() >= MAX_EXPERIMENT_OVERRIDES {
            let _ = self.overrides.pop_first();
        }
        self.overrides.insert(key.to_owned(), bucket);
    }

    /// Reads a local client-side developer experiment bucket override if set.
    pub fn get_local_experiment_bucket(&self, experiment_id: &str) -> Option<i32> {
        self.overrides.get(experiment_id.trim()).copied()
    }

    /// Clears all local client-side developer experiment overrides.
    pub fn clear_local_experiment_buckets(&mut self) {
        self.overrides.clear();
    }
}

impl Plugin for ExperimentsPlugin {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        ExperimentsPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ExperimentsPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        ExperimentsPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.system().set_experiments_enabled(true)?;
        if let Err(err) = cx.ui().set_css(EXPERIMENTS_CSS) {
            let _ = cx.system().set_experiments_enabled(false);
            return Err(err.into());
        }
        let payload = json!({
            "developerUiVisible": true,
            "overrides": self.overrides,
        })
        .to_string();
        if let Err(err) = cx.store().set(STORE_KEY_STATE, &payload) {
            let _ = cx.ui().clear_css();
            let _ = cx.system().set_experiments_enabled(false);
            return Err(err.into());
        }
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        self.clear_local_experiment_buckets();
        let _ = cx.system().set_experiments_enabled(false);
        let _ = cx.ui().clear_css();
        let payload = json!({ "developerUiVisible": false }).to_string();
        let _ = cx.store().set(STORE_KEY_STATE, &payload);
    }
}

#[cfg(test)]
mod tests;
