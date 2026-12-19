//! WASM v0.2 port of `BetterSessions` (`betterSessions`).
//! Replaces native `std::thread` polling with host-managed `set_timer` / `on_timer`.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod settings;
mod store;

use std::collections::{BTreeSet, VecDeque};

use phencord_sdk::{
    Cx, CxV2, GatewayEvent, HostApiV2, HostError, LogLevel, Plugin, PluginError, PluginManifest,
    PluginManifestV2, PluginV2, RestResponse, RestRoute, SettingValue, ToastKind,
};
pub use settings::{
    BetterSessionsSettings, BETTER_SESSIONS_MIN_POLL_MINUTES, BETTER_SESSIONS_MIN_POLL_MS,
};
use settings::BETTER_SESSIONS_CSS;
pub use store::{parse_auth_sessions_response, SessionSnapshot};
use store::{
    cap_btree_before_insert, format_new_sessions_toast, truncate_chars, BetterSessionsPersisted,
    ReadySessionPayload, MAX_CUSTOM_NAMES, MAX_LABEL_CHARS, MAX_OWN_SESSION_IDS, STORE_KEY,
};

#[derive(Default)]
struct RestOutcome {
    store_json: Option<String>,
    toast: Option<(String, ToastKind)>,
    log: Option<(LogLevel, String)>,
}

#[phencord_sdk::plugin_v2(
    id = "betterSessions",
    name = "BetterSessions",
    description = "Polls your active Discord sessions in the background (at most every 5 minutes) and alerts you with a toast when a new login is detected.",
    authors = ["aerosstube"],
    tags = ["Notifications", "Customisation", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Time, LocalStore, Notifications, DynamicTheme],
    needs_v2 = [DiscordRestRead, Timers],
    gateway_events = ["READY", "SESSIONS_REPLACE"],
    hooks = [GatewayEvent, AsyncCallbacks, TimerCallback],
)]
#[derive(Debug, Default)]
pub struct BetterSessions {
    active: bool,
    background_check: bool,
    check_interval_ms: u64,
    data: BetterSessionsPersisted,
    own_session_ids: BTreeSet<String>,
    own_order: VecDeque<String>,
    ready_seen: bool,
    next_allowed_poll_ms: u64,
    in_flight_req_id: Option<u64>,
    timer_id: Option<u64>,
}

impl BetterSessions {
    pub fn poll_in_flight(&self) -> bool {
        self.in_flight_req_id.is_some()
    }

    pub fn active_timer_id(&self) -> Option<u64> {
        self.timer_id
    }

    pub fn check_interval_ms(&self) -> u64 {
        self.check_interval_ms
    }

    pub fn known_session_count(&self) -> usize {
        self.data.known_sessions.len()
    }

    fn insert_own_session(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
            return;
        }
        if self.own_session_ids.contains(trimmed) {
            return;
        }
        while self.own_session_ids.len() >= MAX_OWN_SESSION_IDS {
            let Some(oldest) = self.own_order.pop_front() else {
                break;
            };
            self.own_session_ids.remove(&oldest);
        }
        let owned = truncate_chars(trimmed, MAX_LABEL_CHARS);
        self.own_order.push_back(owned.clone());
        self.own_session_ids.insert(owned);
    }

    pub fn set_custom_name(&mut self, id_hash: &str, custom_name: &str, host: &mut dyn HostApiV2) {
        let trimmed = custom_name.trim();
        if trimmed.is_empty() {
            self.data.custom_names.remove(id_hash);
        } else {
            cap_btree_before_insert(&mut self.data.custom_names, id_hash, MAX_CUSTOM_NAMES);
            self.data
                .custom_names
                .insert(id_hash.to_owned(), truncate_chars(trimmed, MAX_LABEL_CHARS));
        }
        if let Some(json) = self.data.encode_bounded() {
            let _ = host.store_set(STORE_KEY, &json);
        }
    }

    pub fn display_name(&self, id_hash: &str, fallback: &str) -> String {
        self.data
            .custom_names
            .get(id_hash)
            .cloned()
            .unwrap_or_else(|| fallback.to_owned())
    }

    fn sync_timer(&mut self, host: &mut dyn HostApiV2) {
        if let Some(old) = self.timer_id.take() {
            let _ = host.cancel_timer(old);
        }
        if self.active && self.background_check {
            let interval = self.check_interval_ms.max(BETTER_SESSIONS_MIN_POLL_MS);
            if let Ok(id) = host.set_timer(interval, true) {
                self.timer_id = Some(id);
            }
        }
    }

    fn sync_state(
        &mut self,
        settings: &BetterSessionsSettings,
        load_persisted: bool,
        host: &mut dyn HostApiV2,
    ) {
        self.active = true;
        self.background_check = settings.background_check;
        self.check_interval_ms = settings.check_interval_ms();
        if load_persisted {
            if let Ok(Some(raw)) = host.store_get(STORE_KEY) {
                if let Ok(mut parsed) = serde_json::from_str::<BetterSessionsPersisted>(&raw) {
                    parsed.enforce_caps();
                    self.data = parsed;
                }
            }
        }
        let _ = host.set_css(BETTER_SESSIONS_CSS);
        self.sync_timer(host);
    }

    fn poll_if_due_with(
        &mut self,
        now_ms: u64,
        send: impl FnOnce(&RestRoute) -> Result<u64, HostError>,
        warn: impl FnOnce(&str),
    ) -> bool {
        if !self.active
            || !self.background_check
            || !self.ready_seen
            || self.in_flight_req_id.is_some()
            || now_ms < self.next_allowed_poll_ms
        {
            return false;
        }
        let prev_next = self.next_allowed_poll_ms;
        let interval = self.check_interval_ms.max(BETTER_SESSIONS_MIN_POLL_MS);
        self.next_allowed_poll_ms = now_ms.saturating_add(interval);
        match send(&RestRoute::GetAuthSessions) {
            Ok(req_id) => {
                self.in_flight_req_id = Some(req_id);
                true
            }
            Err(err) => {
                self.next_allowed_poll_ms = prev_next;
                warn(&format!(
                    "betterSessions: could not enqueue GET /auth/sessions: {err:?}"
                ));
                false
            }
        }
    }

    pub fn poll_if_due(&mut self, now_ms: u64, host: &mut dyn HostApiV2) -> bool {
        let mut warn = None;
        let sent = self.poll_if_due_with(
            now_ms,
            |route| host.rest_send(route),
            |msg| warn = Some(msg.to_owned()),
        );
        if let Some(msg) = warn {
            host.log(LogLevel::Warn, &msg);
        }
        sent
    }

    pub fn enable_with_host(
        &mut self,
        settings: &BetterSessionsSettings,
        host: &mut dyn HostApiV2,
    ) -> Result<(), PluginError> {
        self.sync_state(settings, true, host);
        let mono_ms = host.now_ms().unwrap_or(0);
        let _ = self.poll_if_due(mono_ms, host);
        Ok(())
    }

    pub fn on_setting_changed_with_host(
        &mut self,
        settings: &BetterSessionsSettings,
        host: &mut dyn HostApiV2,
    ) {
        self.sync_state(settings, false, host);
    }

    pub fn on_gateway_event_with_host(
        &mut self,
        event: &GatewayEvent,
        host: &mut dyn HostApiV2,
    ) {
        // Filter event.name strictly BEFORE any JSON deserialization.
        match event.name.as_str() {
            "READY" => {
                if !self.active {
                    return;
                }
                let Ok(data) = serde_json::from_str::<ReadySessionPayload>(&event.payload_json)
                else {
                    return;
                };
                if let Some(id) = data.auth_session_id_hash.as_deref() {
                    self.insert_own_session(id);
                }
                if let Some(id) = data.session_id.as_deref() {
                    self.insert_own_session(id);
                }
                self.ready_seen = true;
            }
            "SESSIONS_REPLACE" => {
                if !self.active || !self.ready_seen {
                    return;
                }
            }
            _ => return,
        }
        let mono_ms = host.now_ms().unwrap_or(0);
        let _ = self.poll_if_due(mono_ms, host);
    }

    fn handle_rest_response(
        &mut self,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
        mono_ms: u64,
        unix_ms: u64,
    ) -> RestOutcome {
        let mut out = RestOutcome::default();
        if self.in_flight_req_id != Some(req_id) {
            return out;
        }
        self.in_flight_req_id = None;
        if !self.active {
            return out;
        }
        match res {
            Ok(resp) if (200..300).contains(&resp.status_code) => {
                if let Some(snaps) = parse_auth_sessions_response(resp.body_json.as_bytes(), unix_ms)
                {
                    let (newly, changed) = self.data.reconcile(&snaps, &self.own_session_ids);
                    if changed {
                        out.store_json = self.data.encode_bounded();
                    }
                    if self.background_check && !newly.is_empty() {
                        out.toast = Some((format_new_sessions_toast(&newly), ToastKind::Info));
                    }
                    out.log = Some((
                        LogLevel::Info,
                        format!(
                            "betterSessions: polled /auth/sessions ({} total, {} new)",
                            snaps.len(),
                            newly.len()
                        ),
                    ));
                }
            }
            Ok(resp) if resp.status_code == 429 => {
                self.next_allowed_poll_ms = self
                    .next_allowed_poll_ms
                    .max(mono_ms.saturating_add(BETTER_SESSIONS_MIN_POLL_MS));
                out.log = Some((
                    LogLevel::Warn,
                    "betterSessions: GET /auth/sessions -> HTTP 429 rate limited".to_owned(),
                ));
            }
            Ok(resp) => {
                out.log = Some((
                    LogLevel::Warn,
                    format!("betterSessions: GET /auth/sessions -> HTTP {}", resp.status_code),
                ));
            }
            Err(HostError::LimitExceeded) => {
                self.next_allowed_poll_ms = self
                    .next_allowed_poll_ms
                    .max(mono_ms.saturating_add(BETTER_SESSIONS_MIN_POLL_MS));
                out.log = Some((
                    LogLevel::Warn,
                    "betterSessions: GET /auth/sessions hit host rate limit".to_owned(),
                ));
            }
            Err(err) => {
                out.log = Some((
                    LogLevel::Warn,
                    format!("betterSessions: GET /auth/sessions failed: {err:?}"),
                ));
            }
        }
        out
    }

    pub fn on_rest_response_with_host(
        &mut self,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
        host: &mut dyn HostApiV2,
    ) {
        let out = self.handle_rest_response(
            req_id,
            res,
            host.now_ms().unwrap_or(0),
            host.unix_ms().unwrap_or(0),
        );
        if let Some(json) = out.store_json {
            let _ = host.store_set(STORE_KEY, &json);
        }
        if let Some((body, kind)) = out.toast {
            let _ = host.show_typed_toast(&body, kind);
        }
        if let Some((lvl, msg)) = out.log {
            host.log(lvl, &msg);
        }
    }

    pub fn on_timer_with_host(&mut self, timer_id: u64, now_ms: u64, host: &mut dyn HostApiV2) {
        if self.timer_id == Some(timer_id) {
            let _ = self.poll_if_due(now_ms, host);
        }
    }

    pub fn disable_with_host(&mut self, host: &mut dyn HostApiV2) {
        self.active = false;
        self.next_allowed_poll_ms = 0;
        if let Some(req_id) = self.in_flight_req_id.take() {
            let _ = host.cancel_request(req_id);
        }
        if let Some(timer_id) = self.timer_id.take() {
            let _ = host.cancel_timer(timer_id);
        }
        // Retained in memory only; WasmPluginHost drops the WASM Store across disable/enable.
        self.data = BetterSessionsPersisted::default();
        let _ = host.clear_css();
        let _ = host.clear_semantic_tokens();
    }
}

impl Plugin for BetterSessions {
    type Settings = BetterSessionsSettings;

    fn manifest() -> PluginManifest {
        BetterSessions::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for BetterSessions {
    fn manifest_v2() -> PluginManifestV2 {
        BetterSessions::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let settings = *cx.settings();
        self.active = true;
        self.background_check = settings.background_check;
        self.check_interval_ms = settings.check_interval_ms();
        if let Ok(Some(raw)) = cx.store().get(STORE_KEY) {
            if let Ok(mut parsed) = serde_json::from_str::<BetterSessionsPersisted>(&raw) {
                parsed.enforce_caps();
                self.data = parsed;
            }
        }
        let _ = cx.ui().set_css(BETTER_SESSIONS_CSS);
        if let Some(old) = self.timer_id.take() {
            let _ = cx.system().cancel_timer(old);
        }
        if self.active && self.background_check {
            let interval = self.check_interval_ms.max(BETTER_SESSIONS_MIN_POLL_MS);
            if let Ok(id) = cx.system().set_timer(interval, true) {
                self.timer_id = Some(id);
            }
        }
        let mono_ms = cx.time().now_ms().unwrap_or(0);
        let mut warn_out = None;
        let _ = self.poll_if_due_with(
            mono_ms,
            |route| cx.rest().rest_send(route),
            |msg| warn_out = Some(msg.to_owned()),
        );
        if let Some(msg) = warn_out {
            cx.log().warn(&msg);
        }
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        self.next_allowed_poll_ms = 0;
        if let Some(req_id) = self.in_flight_req_id.take() {
            let _ = cx.rest().cancel_request(req_id);
        }
        if let Some(timer_id) = self.timer_id.take() {
            let _ = cx.system().cancel_timer(timer_id);
        }
        self.data = BetterSessionsPersisted::default();
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _k: &str,
        _v: &SettingValue,
    ) {
        let settings = *cx.settings();
        self.active = true;
        self.background_check = settings.background_check;
        self.check_interval_ms = settings.check_interval_ms();
        let _ = cx.ui().set_css(BETTER_SESSIONS_CSS);
        if let Some(old) = self.timer_id.take() {
            let _ = cx.system().cancel_timer(old);
        }
        if self.active && self.background_check {
            let interval = self.check_interval_ms.max(BETTER_SESSIONS_MIN_POLL_MS);
            if let Ok(id) = cx.system().set_timer(interval, true) {
                self.timer_id = Some(id);
            }
        }
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        match event.name.as_str() {
            "READY" => {
                if !self.active {
                    return;
                }
                let Ok(data) = serde_json::from_str::<ReadySessionPayload>(&event.payload_json)
                else {
                    return;
                };
                if let Some(id) = data.auth_session_id_hash.as_deref() {
                    self.insert_own_session(id);
                }
                if let Some(id) = data.session_id.as_deref() {
                    self.insert_own_session(id);
                }
                self.ready_seen = true;
            }
            "SESSIONS_REPLACE" => {
                if !self.active || !self.ready_seen {
                    return;
                }
            }
            _ => return,
        }
        let mono_ms = cx.time().now_ms().unwrap_or(0);
        let mut warn_out = None;
        let _ = self.poll_if_due_with(
            mono_ms,
            |route| cx.rest().rest_send(route),
            |msg| warn_out = Some(msg.to_owned()),
        );
        if let Some(msg) = warn_out {
            cx.log().warn(&msg);
        }
    }

    fn on_rest_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        let out = self.handle_rest_response(
            req_id,
            res,
            cx.time().now_ms().unwrap_or(0),
            cx.time().unix_ms().unwrap_or(0),
        );
        if let Some(json) = out.store_json {
            let _ = cx.store().set(STORE_KEY, &json);
        }
        if let Some((body, kind)) = out.toast {
            let _ = cx.system().show_typed_toast(&body, kind);
        }
        if let Some((lvl, msg)) = out.log {
            match lvl {
                LogLevel::Warn => cx.log().warn(&msg),
                _ => cx.log().info(&msg),
            }
        }
    }

    fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, now_ms: u64) {
        if self.timer_id != Some(timer_id) {
            return;
        }
        let mut warn_out: Option<String> = None;
        let _ = self.poll_if_due_with(
            now_ms,
            |route| cx.rest().rest_send(route),
            |msg| warn_out = Some(msg.to_owned()),
        );
        if let Some(msg) = warn_out {
            cx.log().warn(&msg);
        }
    }
}

#[cfg(test)]
mod tests;
