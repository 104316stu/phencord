//! Controllable ABI v2 state and helper methods for [`crate::MockHostBackend`].

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use phencord_sdk::types_v2::{ToastKind, UrlConfirmPolicy};
use phencord_sdk::types_v2_rest::{RestInterceptClass, RestRoute, StoreQuery, UploadFilenamePolicy};
use phencord_sdk::types_v2_system::{
    AutoDndPolicy, ClientUiPolicyPatch, CustomIdlePolicy, CustomRpcSnapshot, LocalOverlayRequest,
    MediaCommand, MediaTrackSnapshot, MessageAlertPolicy, MusicRpcSnapshot, NavRoute,
    PresenceFilterPolicy, UserStatus,
};
use phencord_sdk::types_v2_ui::{MenuKind, UiTarget};

/// Recorded ABI v2 calls and controllable mock responses stored inside [`crate::MockHostState`].
#[derive(Clone, Debug, Default)]
pub struct MockHostStateV2 {
    pub next_req_id: u64,
    pub next_timer_id: u64,
    pub local_utc_offset_secs: Option<i32>,
    pub media_snapshot: Option<MediaTrackSnapshot>,
    pub own_rpc_app_ids: Vec<String>,

    pub url_intercept: BTreeMap<String, bool>,
    pub url_confirm_policies: BTreeMap<String, UrlConfirmPolicy>,
    pub ui_targets: BTreeMap<String, Vec<UiTarget>>,
    pub ui_text_scopes: BTreeMap<String, Vec<UiTarget>>,
    pub notified_views: Vec<(String, u64)>,
    pub menu_contributors: BTreeMap<String, Vec<MenuKind>>,
    pub panel_snapshots: BTreeMap<String, BTreeMap<String, String>>,
    pub composer_inserts: Vec<(String, String, bool)>,
    pub composer_mentions: Vec<(String, String, String)>,
    pub picker_policies: BTreeMap<String, (bool, bool)>,
    pub upload_policies: BTreeMap<String, UploadFilenamePolicy>,
    pub upload_callbacks: BTreeMap<String, bool>,
    pub rest_requests: Vec<(String, u64, RestRoute)>,
    pub cancelled_requests: Vec<(String, u64)>,
    pub rest_intercept_subs: BTreeMap<String, Vec<RestInterceptClass>>,
    pub attachment_fetches: Vec<(String, u64, String)>,
    pub store_reads: Vec<(String, u64, Vec<StoreQuery>)>,
    pub typing_policies: BTreeMap<String, (bool, Vec<String>)>,
    pub message_alert_policies: BTreeMap<String, MessageAlertPolicy>,
    pub custom_idle_policies: BTreeMap<String, CustomIdlePolicy>,
    pub presence_filters: BTreeMap<String, PresenceFilterPolicy>,
    pub auto_dnd_policies: BTreeMap<String, AutoDndPolicy>,
    pub status_updates: Vec<(String, UserStatus, Option<u64>)>,
    pub restore_statuses: BTreeMap<String, UserStatus>,
    pub presence_publishes: Vec<String>,
    pub client_ui_policies: BTreeMap<String, BTreeMap<&'static str, ClientUiPolicyPatch>>,
    pub experiments_enabled: BTreeMap<String, bool>,
    pub input_policies: BTreeMap<String, (Option<bool>, Option<bool>)>,
    pub system_badges_suppressed: BTreeMap<String, bool>,
    pub typed_toasts: Vec<(String, String, ToastKind)>,
    pub clipboard_writes: Vec<(String, String)>,
    pub navigations: Vec<(String, NavRoute)>,
    pub active_timers: BTreeMap<String, BTreeMap<u64, (u64, bool)>>,
    pub cancelled_timers: Vec<(String, u64)>,
    pub media_refreshes: Vec<String>,
    pub media_commands: Vec<(String, MediaCommand)>,
    pub custom_rpcs: BTreeMap<String, CustomRpcSnapshot>,
    pub music_rpcs: BTreeMap<String, MusicRpcSnapshot>,
    pub overlay_notifications: Vec<(String, LocalOverlayRequest)>,
    pub revoked_v2_plugins: Vec<String>,
}

impl MockHostStateV2 {
    pub(crate) fn alloc_req_id(&mut self) -> u64 {
        self.next_req_id = self.next_req_id.saturating_add(1);
        self.next_req_id
    }

    pub(crate) fn alloc_timer_id(&mut self) -> u64 {
        self.next_timer_id = self.next_timer_id.saturating_add(1);
        self.next_timer_id
    }

    pub(crate) fn revoke(&mut self, plugin_id: &str) {
        self.url_intercept.remove(plugin_id);
        self.url_confirm_policies.remove(plugin_id);
        self.ui_targets.remove(plugin_id);
        self.ui_text_scopes.remove(plugin_id);
        self.menu_contributors.remove(plugin_id);
        self.panel_snapshots.remove(plugin_id);
        self.picker_policies.remove(plugin_id);
        self.upload_policies.remove(plugin_id);
        self.upload_callbacks.remove(plugin_id);
        self.rest_intercept_subs.remove(plugin_id);
        self.typing_policies.remove(plugin_id);
        self.message_alert_policies.remove(plugin_id);
        self.custom_idle_policies.remove(plugin_id);
        self.presence_filters.remove(plugin_id);
        self.auto_dnd_policies.remove(plugin_id);
        self.restore_statuses.remove(plugin_id);
        self.client_ui_policies.remove(plugin_id);
        self.experiments_enabled.remove(plugin_id);
        self.input_policies.remove(plugin_id);
        self.system_badges_suppressed.remove(plugin_id);
        self.active_timers.remove(plugin_id);
        self.custom_rpcs.remove(plugin_id);
        self.music_rpcs.remove(plugin_id);
        self.revoked_v2_plugins.push(plugin_id.to_owned());
    }
}
