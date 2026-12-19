//! `anonymiseFileNames` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod naming;
mod state;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_security;

use phencord_sdk::{
    read_bool, read_number, read_string, validate_select, Cx, CxV2, NumberRange, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, SelectChoice, SelectSpec, SettingDef,
    SettingKind, SettingReader, SettingValue, Settings, StringSpec, UploadFilenamePolicy, Verdict,
};
use serde_json::Value;

use crate::naming::{anonymise_filename, build_upload_policy};
use crate::state::SlotRenameCache;

const METHOD_OPTIONS: &[&str] = &["0", "1", "2"];

fn read_method_tolerant(reader: &dyn SettingReader) -> String {
    if let Some(s) = reader.get_string("method") {
        return validate_select(s.trim(), "0", METHOD_OPTIONS);
    }
    // Accept legacy configs where `method` was stored as a JSON integer (0/1/2).
    if let Some(n) = reader.get_number("method") {
        if n == 1.0 {
            return "1".to_owned();
        }
        if n == 2.0 {
            return "2".to_owned();
        }
    }
    "0".to_owned()
}

/// Settings schema for `anonymiseFileNames`.
#[derive(Clone, Debug, PartialEq)]
pub struct AnonymiseFileNamesSettings {
    pub anonymise_by_default: bool,
    pub method: String,
    pub randomised_length: f64,
    pub consistent: String,
}

impl Settings for AnonymiseFileNamesSettings {
    fn schema() -> Vec<SettingDef> {
        vec![
            SettingDef {
                key: "anonymiseByDefault".to_owned(),
                label: "Anonymise By Default".to_owned(),
                description: "Whether to anonymise file names by default".to_owned(),
                kind: SettingKind::Bool(true),
                requires_restart: false,
            },
            SettingDef {
                key: "method".to_owned(),
                label: "Method".to_owned(),
                description: "Anonymising method".to_owned(),
                kind: SettingKind::Select(SelectSpec {
                    default_val: "0".to_owned(),
                    options: vec![
                        SelectChoice {
                            label: "Random Characters".to_owned(),
                            value: "0".to_owned(),
                        },
                        SelectChoice {
                            label: "Consistent".to_owned(),
                            value: "1".to_owned(),
                        },
                        SelectChoice {
                            label: "Timestamp".to_owned(),
                            value: "2".to_owned(),
                        },
                    ],
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "randomisedLength".to_owned(),
                label: "Randomised Length".to_owned(),
                description: "Random characters length".to_owned(),
                kind: SettingKind::Number(NumberRange {
                    default_val: 7.0,
                    min: 1.0,
                    max: 64.0,
                    step: 1.0,
                    unit: String::new(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "consistent".to_owned(),
                label: "Consistent".to_owned(),
                description: "Consistent filename".to_owned(),
                kind: SettingKind::String(StringSpec {
                    default_val: "image".to_owned(),
                    placeholder: "image".to_owned(),
                }),
                requires_restart: false,
            },
        ]
    }

    fn load(reader: &dyn SettingReader) -> Self {
        Self {
            anonymise_by_default: read_bool(reader, "anonymiseByDefault", true),
            method: read_method_tolerant(reader),
            randomised_length: read_number(reader, "randomisedLength", 7.0, 1.0, 64.0),
            consistent: read_string(reader, "consistent", "image"),
        }
    }
}

impl Default for AnonymiseFileNamesSettings {
    fn default() -> Self {
        Self {
            anonymise_by_default: true,
            method: "0".to_owned(),
            randomised_length: 7.0,
            consistent: "image".to_owned(),
        }
    }
}

/// Anonymises uploaded filenames via host upload-filename policy, callback, and outgoing hook.
#[phencord_sdk::plugin_v2(
    id = "anonymiseFileNames",
    name = "AnonymiseFileNames",
    description = "Anonymise uploaded file names",
    authors = ["aerosstube"],
    tags = ["Privacy", "Utility"],
    needs = [OutgoingMessage, Time],
    needs_v2 = [UploadFilename],
    hooks = [OutgoingMessage, UploadFilename],
)]
#[derive(Default)]
pub struct AnonymiseFileNamesPlugin {
    cache: SlotRenameCache,
    seq: u64,
}

impl AnonymiseFileNamesPlugin {
    fn policy_from(settings: &AnonymiseFileNamesSettings) -> UploadFilenamePolicy {
        build_upload_policy(
            settings.anonymise_by_default,
            &settings.method,
            settings.randomised_length,
            &settings.consistent,
        )
    }

    #[cfg(test)]
    pub(crate) fn slot_rename_key_count(&self) -> usize {
        self.cache.key_count()
    }
}

impl Plugin for AnonymiseFileNamesPlugin {
    type Settings = AnonymiseFileNamesSettings;

    fn manifest() -> PluginManifest {
        AnonymiseFileNamesPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.cache.clear();
        Ok(())
    }

    fn on_setting_changed(
        &mut self,
        _cx: &mut Cx<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if matches!(
            key,
            "anonymiseByDefault" | "method" | "randomisedLength" | "consistent"
        ) {
            self.cache.clear();
        }
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.cache.clear();
    }

    fn on_outgoing_message(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        let policy = Self::policy_from(cx.settings());
        if !policy.anonymise_by_default || !payload_json.contains("\"attachments\"") {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(attachments) = msg.get_mut("attachments").and_then(Value::as_array_mut) else {
            return Verdict::Pass;
        };
        if attachments.is_empty() {
            return Verdict::Pass;
        }

        let now_ms = cx.time().now_ms().unwrap_or(0);
        let unix_ms = cx.time().unix_ms().unwrap_or(0);
        let mut modified = false;

        for (idx, att) in attachments.iter_mut().enumerate() {
            let Some(obj) = att.as_object_mut() else {
                continue;
            };
            let Some(orig_name) = obj
                .get("filename")
                .and_then(Value::as_str)
                .map(str::to_owned)
            else {
                continue;
            };
            if orig_name.is_empty() || self.cache.is_already_generated(&orig_name, now_ms) {
                continue;
            }
            let mapped = self.cache.take_slot_rename(&orig_name, now_ms);
            let next_name = match mapped {
                Some(n) => Some(n),
                None => {
                    let seq = self.seq;
                    self.seq = self.seq.wrapping_add(1);
                    anonymise_filename(&policy, &orig_name, unix_ms, now_ms, seq, idx as u128)
                }
            };
            if let Some(new_name) = next_name {
                if new_name != orig_name {
                    obj.insert("filename".to_owned(), Value::String(new_name));
                    modified = true;
                }
            }
        }

        if modified {
            serde_json::to_string(&msg)
                .map(Verdict::Modified)
                .unwrap_or(Verdict::Pass)
        } else {
            Verdict::Pass
        }
    }
}

impl PluginV2 for AnonymiseFileNamesPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        AnonymiseFileNamesPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.cache.clear();
        let policy = Self::policy_from(cx.settings());
        cx.composer().set_upload_filename_policy(Some(&policy))?;
        cx.composer()
            .set_upload_filename_callback(policy.anonymise_by_default)?;
        Ok(())
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if !matches!(
            key,
            "anonymiseByDefault" | "method" | "randomisedLength" | "consistent"
        ) {
            return;
        }
        self.cache.clear();
        let policy = Self::policy_from(cx.settings());
        let _ = cx.composer().set_upload_filename_policy(Some(&policy));
        let _ = cx
            .composer()
            .set_upload_filename_callback(policy.anonymise_by_default);
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.cache.clear();
        let _ = cx.composer().set_upload_filename_callback(false);
        let _ = cx.composer().set_upload_filename_policy(None);
    }

    fn rewrite_upload_filename(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        original_name: &str,
    ) -> Option<String> {
        if original_name.is_empty() {
            return None;
        }
        let policy = Self::policy_from(cx.settings());
        let now_ms = cx.time().now_ms().unwrap_or(0);
        let unix_ms = cx.time().unix_ms().unwrap_or(0);
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        let new_name =
            anonymise_filename(&policy, original_name, unix_ms, now_ms, seq, u128::from(seq))?;
        self.cache
            .remember_slot_rename(original_name, &new_name, now_ms);
        Some(new_name)
    }
}
