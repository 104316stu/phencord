//! WASM v0.2 port of `IgnoreActivities` (`ignoreActivities`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::BTreeSet;

use phencord_sdk::{
    Cx, CxV2, HostApiV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    PresenceFilterPolicy, SettingValue, Settings,
};
use serde_json::{json, Value};

const MAX_FILTER_ENTRIES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct IgnoreActivitiesSettings {
    #[setting(
        key = "importCustomRPC",
        label = "Import Custom RPC",
        description = "Treat the CustomRPC application ID as if it were in Ids List",
        default = false
    )]
    pub import_custom_rpc: bool,
    #[setting(
        key = "listMode",
        label = "List Mode",
        description = "Change the mode of the filter list",
        default = "0",
        options = [("Whitelist", "0"), ("Blacklist", "1")]
    )]
    pub list_mode: String,
    #[setting(
        key = "idsList",
        label = "Ids List",
        description = "Application IDs or names, separated by commas. Whitelist: only these are shown. Blacklist: these are hidden",
        default = "",
        placeholder = "Comma-separated application IDs or names"
    )]
    pub ids_list: String,
    #[setting(
        key = "ignorePlaying",
        label = "Ignore Playing",
        description = "Ignore all playing activities (These are usually game and RPC activities)",
        default = false
    )]
    pub ignore_playing: bool,
    #[setting(
        key = "ignoreStreaming",
        label = "Ignore Streaming",
        description = "Ignore all streaming activities",
        default = false
    )]
    pub ignore_streaming: bool,
    #[setting(
        key = "ignoreListening",
        label = "Ignore Listening",
        description = "Ignore all listening activities (These are usually Spotify activities)",
        default = false
    )]
    pub ignore_listening: bool,
    #[setting(
        key = "ignoreWatching",
        label = "Ignore Watching",
        description = "Ignore all watching activities",
        default = false
    )]
    pub ignore_watching: bool,
    #[setting(
        key = "ignoreCompeting",
        label = "Ignore Competing",
        description = "Ignore all competing activities (These are normally special game activities)",
        default = false
    )]
    pub ignore_competing: bool,
    #[setting(
        key = "ignoredActivities",
        label = "Ignored Activities",
        description = "Application IDs or names that are always hidden",
        default = "[]",
        placeholder = "JSON array of ignored activity IDs or names"
    )]
    pub ignored_activities: String,
}

fn parse_name_list(raw: &str) -> BTreeSet<String> {
    raw.split([',', ';', '\n'])
        .map(|entry| entry.trim().to_ascii_lowercase())
        .filter(|entry| !entry.is_empty())
        .take(MAX_FILTER_ENTRIES)
        .collect()
}

fn parse_id_list_legacy(raw: &str) -> BTreeSet<String> {
    raw.split(|c: char| c == ',' || c == ';' || c == '\n' || c.is_whitespace())
        .map(|entry| entry.trim().to_ascii_lowercase())
        .filter(|entry| !entry.is_empty())
        .take(MAX_FILTER_ENTRIES)
        .collect()
}

fn collect_ignored_entry(item: &Value, set: &mut BTreeSet<String>) {
    if set.len() >= MAX_FILTER_ENTRIES {
        return;
    }
    if let Some(s) = item.as_str() {
        let t = s.trim();
        if !t.is_empty() {
            set.insert(t.to_ascii_lowercase());
        }
    } else if let Some(obj) = item.as_object() {
        for field in ["id", "application_id", "name"] {
            if set.len() >= MAX_FILTER_ENTRIES {
                break;
            }
            if let Some(s) = obj.get(field).and_then(Value::as_str) {
                let t = s.trim();
                if !t.is_empty() {
                    set.insert(t.to_ascii_lowercase());
                }
            }
        }
    }
}

fn parse_ignored_activities_set(raw_str: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let trimmed = raw_str.trim();
    if trimmed.is_empty() || trimmed == "[]" {
        return set;
    }
    if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(trimmed) {
        for item in arr {
            collect_ignored_entry(&item, &mut set);
        }
    } else {
        set.extend(parse_name_list(trimmed));
    }
    set
}

fn split_ids_and_names(entries: &BTreeSet<String>) -> (Vec<String>, Vec<String>) {
    let mut app_ids = Vec::new();
    let mut names = Vec::new();
    for entry in entries {
        if (17..=22).contains(&entry.len()) && entry.bytes().all(|b| b.is_ascii_digit()) {
            if app_ids.len() < MAX_FILTER_ENTRIES {
                app_ids.push(entry.clone());
            }
        } else if names.len() < MAX_FILTER_ENTRIES {
            names.push(entry.clone());
        }
    }
    (app_ids, names)
}

#[derive(Clone, Debug, Default)]
struct RuntimeState {
    enabled: bool,
    import_custom_rpc: bool,
    ignore_playing: bool,
    ignore_streaming: bool,
    ignore_listening: bool,
    ignore_watching: bool,
    ignore_competing: bool,
    blacklist_mode: bool,
    ignored_set: BTreeSet<String>,
    ids_list: BTreeSet<String>,
    own_rpc_ids: BTreeSet<String>,
}

/// Evaluates whether a Discord activity JSON payload should be hidden.
pub fn should_ignore_activity(activity: &Value, settings: &IgnoreActivitiesSettings) -> bool {
    let act_type = activity.get("type").and_then(Value::as_u64).unwrap_or(0);
    let type_ignored = match act_type {
        0 => settings.ignore_playing,
        1 => settings.ignore_streaming,
        2 => settings.ignore_listening,
        3 => settings.ignore_watching,
        5 => settings.ignore_competing,
        _ => false,
    };
    if type_ignored {
        return true;
    }

    let app_id = activity
        .get("application_id")
        .or_else(|| activity.get("id"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let name = activity
        .get("name")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();

    let ignored_set = parse_ignored_activities_set(&settings.ignored_activities);
    if (!app_id.is_empty() && ignored_set.contains(&app_id))
        || (!name.is_empty() && ignored_set.contains(&name))
    {
        return true;
    }

    let ids_list = parse_id_list_legacy(&settings.ids_list);
    if ids_list.is_empty() {
        return false;
    }

    let in_list = (!app_id.is_empty() && ids_list.contains(&app_id))
        || (!name.is_empty() && ids_list.contains(&name));
    match settings.list_mode.trim() {
        "1" => in_list,
        _ => !in_list,
    }
}

/// Filters a slice of Discord activity payloads using `IgnoreActivities` settings.
pub fn filter_activities(
    activities: &[Value],
    settings: &IgnoreActivitiesSettings,
) -> Vec<Value> {
    activities
        .iter()
        .filter(|act| !should_ignore_activity(act, settings))
        .cloned()
        .collect()
}

#[phencord_sdk::plugin_v2(
    id = "ignoreActivities",
    name = "IgnoreActivities",
    description = "Hides activities from your status for other people (you still see them yourself). Hide whole activity types, or pick activities by application ID or name with the lists below",
    authors = ["aerosstube"],
    tags = ["Activity", "Privacy", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    deps = ["_api/userSettings"],
    needs = [LocalStore],
    needs_v2 = [PresenceControl],
)]
#[derive(Debug, Default)]
pub struct IgnoreActivities {
    rt: RuntimeState,
}

impl IgnoreActivities {
    /// Builds the push-based host `PresenceFilterPolicy` including `whitelist_mode`.
    /// When `listMode` is Whitelist (`"0"`) and `idsList` (plus imported RPC IDs) is empty,
    /// `whitelist_mode` stays `false` so `ignoredActivities` entries are not inverted.
    pub fn build_policy(&self) -> PresenceFilterPolicy {
        let whitelist_mode = !self.rt.blacklist_mode
            && (!self.rt.ids_list.is_empty()
                || (self.rt.import_custom_rpc && !self.rt.own_rpc_ids.is_empty()));
        let mut combined = BTreeSet::new();
        if whitelist_mode {
            for id in &self.rt.ids_list {
                if !self.rt.ignored_set.contains(id) && combined.len() < MAX_FILTER_ENTRIES {
                    combined.insert(id.clone());
                }
            }
            if self.rt.import_custom_rpc {
                for id in &self.rt.own_rpc_ids {
                    if !self.rt.ignored_set.contains(id) && combined.len() < MAX_FILTER_ENTRIES {
                        combined.insert(id.clone());
                    }
                }
            }
        } else {
            combined = self.rt.ignored_set.clone();
            if self.rt.blacklist_mode {
                for id in &self.rt.ids_list {
                    if combined.len() < MAX_FILTER_ENTRIES {
                        combined.insert(id.clone());
                    }
                }
                if self.rt.import_custom_rpc {
                    for id in &self.rt.own_rpc_ids {
                        if combined.len() < MAX_FILTER_ENTRIES {
                            combined.insert(id.clone());
                        }
                    }
                }
            }
        }
        let (ignored_app_ids, ignored_names) = split_ids_and_names(&combined);
        PresenceFilterPolicy {
            hide_all_games: false,
            ignore_playing: self.rt.ignore_playing,
            ignore_streaming: self.rt.ignore_streaming,
            ignore_listening: self.rt.ignore_listening,
            ignore_watching: self.rt.ignore_watching,
            ignore_competing: self.rt.ignore_competing,
            ignored_app_ids,
            ignored_names,
            whitelist_mode,
        }
    }

    pub fn should_filter_outbound_activity(
        &self,
        kind: u8,
        name: &str,
        app_id: Option<u64>,
    ) -> bool {
        if !self.rt.enabled {
            return false;
        }
        let type_ignored = match kind {
            0 => self.rt.ignore_playing,
            1 => self.rt.ignore_streaming,
            2 => self.rt.ignore_listening,
            3 => self.rt.ignore_watching,
            5 => self.rt.ignore_competing,
            _ => false,
        };
        if type_ignored {
            return true;
        }
        // Custom Status (`kind == 4`) is never hidden by `ignoredActivities` / `idsList`.
        if kind == 4 {
            return false;
        }
        let lower = name.trim().to_ascii_lowercase();
        let id = app_id.map(|id| id.to_string());
        let listed_in = |set: &BTreeSet<String>| {
            (!lower.is_empty() && set.contains(&lower))
                || id.as_ref().is_some_and(|id| set.contains(id))
        };
        if listed_in(&self.rt.ignored_set) {
            return true;
        }
        let imported = self.rt.import_custom_rpc
            && id.as_ref().is_some_and(|id| self.rt.own_rpc_ids.contains(id));
        if self.rt.ids_list.is_empty() && !imported {
            return false;
        }
        let in_list = imported || listed_in(&self.rt.ids_list);
        if self.rt.blacklist_mode {
            in_list
        } else {
            !in_list
        }
    }

    fn update_runtime_state(
        &mut self,
        settings: &IgnoreActivitiesSettings,
        own_rpc_ids: BTreeSet<String>,
    ) {
        let mode = settings.list_mode.trim();
        self.rt = RuntimeState {
            enabled: true,
            import_custom_rpc: settings.import_custom_rpc,
            ignore_playing: settings.ignore_playing,
            ignore_streaming: settings.ignore_streaming,
            ignore_listening: settings.ignore_listening,
            ignore_watching: settings.ignore_watching,
            ignore_competing: settings.ignore_competing,
            blacklist_mode: mode == "1",
            ignored_set: parse_ignored_activities_set(&settings.ignored_activities),
            ids_list: parse_name_list(&settings.ids_list),
            own_rpc_ids,
        };
    }

    pub fn sync_with_host(
        &mut self,
        settings: &IgnoreActivitiesSettings,
        host: &mut dyn HostApiV2,
    ) {
        let own_rpc_ids = if settings.import_custom_rpc {
            host.own_rpc_app_ids()
                .unwrap_or_default()
                .into_iter()
                .map(|id| id.trim().to_ascii_lowercase())
                .filter(|id| !id.is_empty())
                .take(MAX_FILTER_ENTRIES)
                .collect()
        } else {
            BTreeSet::new()
        };

        self.update_runtime_state(settings, own_rpc_ids);
        let mode = settings.list_mode.trim();
        let policy = self.build_policy();
        let _ = host.set_presence_filter(Some(&policy));
        let _ = host.store_set(
            "state",
            &json!({
                "listMode": mode,
                "importCustomRPC": settings.import_custom_rpc,
            })
            .to_string(),
        );
        let _ = host.request_presence_publish();
    }

    pub fn disable_with_host(&mut self, host: &mut dyn HostApiV2) {
        self.rt = RuntimeState::default();
        let _ = host.set_presence_filter(None);
        let _ = host.request_presence_publish();
    }
}

impl Plugin for IgnoreActivities {
    type Settings = IgnoreActivitiesSettings;

    fn manifest() -> PluginManifest {
        IgnoreActivities::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for IgnoreActivities {
    fn manifest_v2() -> PluginManifestV2 {
        IgnoreActivities::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let settings = cx.settings().clone();
        let own_rpc_ids = if settings.import_custom_rpc {
            cx.presence()
                .own_rpc_app_ids()
                .unwrap_or_default()
                .into_iter()
                .map(|id| id.trim().to_ascii_lowercase())
                .filter(|id| !id.is_empty())
                .take(MAX_FILTER_ENTRIES)
                .collect()
        } else {
            BTreeSet::new()
        };
        self.update_runtime_state(&settings, own_rpc_ids);
        let policy = self.build_policy();
        let _ = cx.presence().set_presence_filter(Some(&policy));
        let _ = cx.store().set(
            "state",
            &json!({
                "listMode": settings.list_mode.trim(),
                "importCustomRPC": settings.import_custom_rpc,
            })
            .to_string(),
        );
        let _ = cx.presence().request_presence_publish();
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
        self.rt = RuntimeState::default();
        let _ = cx.presence().set_presence_filter(None);
        let _ = cx.presence().request_presence_publish();
    }
}

#[cfg(test)]
mod tests;
