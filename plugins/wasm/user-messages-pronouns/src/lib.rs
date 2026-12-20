//! WASM `@0.2.0` port of `UserMessagesPronouns` (`userMessagesPronouns`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod lenient;
pub mod parse;

use std::collections::{BTreeMap, VecDeque};

use parse::{
    build_pronoundb_url, clamp_tooltip, format_pronouns, is_snowflake, parse_incoming_meta,
    parse_pronoundb_v2, parse_user_profile_pronouns, sanitize_text, truncate_utf8_bytes,
    MAX_BATCH_IDS, MAX_MSG_AUTHORS, MAX_PENDING_QUEUE, MAX_PRONOUN_BYTES, MAX_PRONOUN_CACHE,
};
use phencord_sdk::{
    BoundedCache, Cx, CxV2, HostError, HttpMethod, HttpRequest, HttpResponseEvent, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, RestInterceptClass,
    RestInterceptEvent, RestResponse, RestRoute, Settings, UiColor, UiElement, UiLeafElement,
    UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget, UiTextSpec, Verdict,
};

const MAX_IN_FLIGHT_HTTP: usize = 2;
const RATE_LIMIT_BACKOFF_MS: u64 = 15_000;
const USERNAME_BADGES_PREFIX: &str = "username-badges-";

/// Exact 2 catalog settings from `plugins/catalog/entries_c.rs`.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct UserMessagesPronounsSettings {
    #[setting(
        key = "pronounsFormat",
        label = "Pronouns Format",
        description = "The format for pronouns to appear in chat",
        default = "LOWERCASE",
        options = [
            ("Lowercase", "LOWERCASE"),
            ("Capitalized", "CAPITALIZED"),
        ],
        requires_restart = false
    )]
    pub pronouns_format: String,
    #[setting(
        key = "showSelf",
        label = "Show Self",
        description = "Enable or disable showing pronouns for yourself",
        default = true,
        requires_restart = false
    )]
    pub show_self: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PronounSource {
    Discord,
    PronounDb,
}

#[derive(Clone, Debug)]
struct PronounEntry {
    text: Option<String>,
    source: PronounSource,
}

/// Verified `username-badges-*` UI target (single flat selector).
pub fn pronouns_ui_targets() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
        USERNAME_BADGES_PREFIX.to_owned(),
    ))]
}

/// Extracts a message snowflake from `username-badges-<msg_id>` (NEVER a `user_id`!).
pub fn parse_message_id_from_badge_anchor(raw: &str) -> Option<String> {
    let rest = raw.strip_prefix(USERNAME_BADGES_PREFIX)?;
    let head = rest.split(['-', '.']).next()?;
    is_snowflake(head).then(|| head.to_owned())
}

#[phencord_sdk::plugin_v2(
    id = "userMessagesPronouns",
    name = "UserMessagesPronouns",
    description = "Adds pronouns to chat user messages",
    authors = ["aerosstube"],
    tags = ["Chat", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, DynamicTheme, Time],
    needs_v2 = [HttpFetch, DiscordRestIntercept, DiscordRestRead, UiTapLayout],
    hooks = [IncomingMessage, UiLayout, AsyncCallbacks, HttpResponse],
)]
#[derive(Debug)]
pub struct UserMessagesPronouns {
    enabled: bool,
    msg_authors: BoundedCache<String>,
    pronouns: BoundedCache<PronounEntry>,
    queue: VecDeque<String>,
    pending_http: BTreeMap<u64, Vec<String>>,
    pending_rest: BTreeMap<u64, String>,
    backoff_until_ms: Option<u64>,
}

impl Default for UserMessagesPronouns {
    fn default() -> Self {
        Self {
            enabled: false,
            msg_authors: BoundedCache::new(MAX_MSG_AUTHORS),
            pronouns: BoundedCache::new(MAX_PRONOUN_CACHE),
            queue: VecDeque::new(),
            pending_http: BTreeMap::new(),
            pending_rest: BTreeMap::new(),
            backoff_until_ms: None,
        }
    }
}

impl UserMessagesPronouns {
    pub fn author_for_message(&self, msg_id: &str) -> Option<&str> {
        self.msg_authors.get(msg_id).map(String::as_str)
    }

    pub fn cached_pronouns(&self, user_id: &str) -> Option<&str> {
        self.pronouns
            .get(user_id)
            .and_then(|e| e.text.as_deref())
    }

    fn store_discord_pronouns(&mut self, uid: String, raw: Option<String>) {
        let clean = raw
            .map(|s| truncate_utf8_bytes(sanitize_text(&s).trim(), MAX_PRONOUN_BYTES))
            .filter(|s| !s.is_empty());
        if let Some(text) = clean {
            self.pronouns.insert(
                uid,
                PronounEntry {
                    text: Some(text),
                    source: PronounSource::Discord,
                },
            );
        }
    }

    fn enqueue_pronoundb_lookup(&mut self, uid: &str) {
        if !is_snowflake(uid)
            || self.pronouns.contains_key(uid)
            || self.queue.iter().any(|q| q == uid)
            || self
                .pending_http
                .values()
                .any(|batch| batch.iter().any(|id| id == uid))
            || self.queue.len() >= MAX_PENDING_QUEUE
        {
            return;
        }
        self.queue.push_back(uid.to_owned());
    }

    fn flush_pronoundb_queue(&mut self, cx: &mut CxV2<'_, UserMessagesPronounsSettings>) {
        if self.queue.is_empty() || self.pending_http.len() >= MAX_IN_FLIGHT_HTTP {
            return;
        }
        let now_ms = cx.time().now_ms().unwrap_or(0);
        if self.backoff_until_ms.is_some_and(|u| now_ms < u) {
            return;
        }
        let mut batch = Vec::new();
        while batch.len() < MAX_BATCH_IDS {
            let Some(uid) = self.queue.pop_front() else {
                break;
            };
            if !self.pronouns.contains_key(&uid) {
                batch.push(uid);
            }
        }
        let Some(url) = build_pronoundb_url(&batch) else {
            return;
        };
        if !cx.http().is_allowed_http_url(&url) {
            return;
        }
        let req = HttpRequest {
            method: HttpMethod::Get,
            url,
            headers: Vec::new(),
            body: None,
            timeout_ms: Some(6_000),
        };
        match cx.http().http_fetch(&req) {
            Ok(req_id) => {
                self.pending_http.insert(req_id, batch);
            }
            Err(HostError::LimitExceeded) => {
                self.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
            }
            Err(_) => {}
        }
    }

    /// Requests a native Discord `GetUserProfile` lookup as an optional explicit fallback.
    pub fn request_user_profile(
        &mut self,
        cx: &mut CxV2<'_, UserMessagesPronounsSettings>,
        user_id: &str,
    ) {
        if !self.enabled || !is_snowflake(user_id) || self.pending_rest.len() >= 8 {
            return;
        }
        if let Ok(req_id) = cx
            .rest()
            .rest_send(&RestRoute::GetUserProfile(user_id.to_owned(), None))
        {
            self.pending_rest.insert(req_id, user_id.to_owned());
        }
    }
}

impl Plugin for UserMessagesPronouns {
    type Settings = UserMessagesPronounsSettings;

    fn manifest() -> PluginManifest {
        UserMessagesPronouns::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
    }
}

impl PluginV2 for UserMessagesPronouns {
    fn manifest_v2() -> PluginManifestV2 {
        UserMessagesPronouns::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.backoff_until_ms = None;
        cx.rest()
            .subscribe_rest_responses(&[RestInterceptClass::UserProfile])?;
        cx.ui_tap().set_ui_targets(&pronouns_ui_targets())?;
        let _ = cx
            .ui()
            .set_css(".vc-pronouns-chip { font-size: 11px; opacity: 0.75; }");
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        let ids: Vec<u64> = self.pending_http.keys().copied().collect();
        for id in ids {
            let _ = cx.http().cancel_http(id);
        }
        let rest_ids: Vec<u64> = self.pending_rest.keys().copied().collect();
        for id in rest_ids {
            let _ = cx.rest().cancel_request(id);
        }
        self.pending_http.clear();
        self.pending_rest.clear();
        self.msg_authors.clear();
        self.pronouns.clear();
        self.queue.clear();
        self.backoff_until_ms = None;
        let _ = cx.rest().subscribe_rest_responses(&[]);
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui().clear_css();
    }

    fn on_incoming_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        let Some(meta) = parse_incoming_meta(payload_json) else {
            return Verdict::Pass;
        };
        let (Some(msg_id), Some(author_id)) = (
            meta.msg_id.filter(|s| is_snowflake(s)),
            meta.author_id.filter(|s| is_snowflake(s)),
        ) else {
            return Verdict::Pass;
        };
        self.msg_authors.insert(msg_id, author_id.clone());
        if meta.pronouns.as_deref().is_some_and(|s| !s.trim().is_empty()) {
            self.store_discord_pronouns(author_id, meta.pronouns);
            return Verdict::Pass;
        }
        if !cx.settings().show_self && cx.gateway().is_own_account(&author_id).unwrap_or(false) {
            return Verdict::Pass;
        }
        self.enqueue_pronoundb_lookup(&author_id);
        self.flush_pronoundb_queue(cx);
        Verdict::Pass
    }

    fn on_rest_intercept(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        if !self.enabled || ev.class != RestInterceptClass::UserProfile {
            return Verdict::Pass;
        }
        if let Some((uid, pronouns)) = parse_user_profile_pronouns(&ev.body_json) {
            if pronouns.is_some() {
                self.store_discord_pronouns(uid, pronouns);
                let _ = cx.ui().request_refresh();
            } else if !self.pronouns.contains_key(&uid) {
                self.enqueue_pronoundb_lookup(&uid);
                self.flush_pronoundb_queue(cx);
            }
        }
        Verdict::Pass
    }

    fn on_rest_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        let Some(uid) = self.pending_rest.remove(&req_id) else {
            return;
        };
        if !self.enabled {
            return;
        }
        if let Ok(resp) = res {
            if (200..300).contains(&resp.status_code) {
                if let Some((parsed_uid, pronouns)) = parse_user_profile_pronouns(&resp.body_json) {
                    if pronouns.is_some() {
                        self.store_discord_pronouns(parsed_uid, pronouns);
                        let _ = cx.ui().request_refresh();
                        return;
                    }
                }
            }
        }
        self.enqueue_pronoundb_lookup(&uid);
        self.flush_pronoundb_queue(cx);
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled {
            return Vec::new();
        }
        let anchor = node.id_name.as_deref().or(node.automation_id.as_deref());
        // Strictly map `username-badges-<msg_id>` via `msg_authors`; NEVER treat suffix as `user_id`!
        let Some(msg_id) = anchor.and_then(parse_message_id_from_badge_anchor) else {
            return Vec::new();
        };
        let Some(user_id) = self.msg_authors.get(&msg_id).cloned() else {
            return Vec::new();
        };
        let show_self = cx.settings().show_self;
        if !show_self && cx.gateway().is_own_account(&user_id).unwrap_or(false) {
            return Vec::new();
        }
        let Some(entry) = self.pronouns.get(&user_id) else {
            self.enqueue_pronoundb_lookup(&user_id);
            self.flush_pronoundb_queue(cx);
            return Vec::new();
        };
        let Some(raw_text) = entry.text.as_deref() else {
            return Vec::new();
        };
        let formatted = format_pronouns(raw_text, &cx.settings().pronouns_format);
        if formatted.is_empty() {
            return Vec::new();
        }
        let source_label = match entry.source {
            PronounSource::Discord => "Discord profile",
            PronounSource::PronounDb => "PronounDB",
        };
        let tip = clamp_tooltip(&format!("Pronouns ({source_label}): {formatted}"));
        vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(
            UiTextSpec {
                text: formatted,
                color: Some(UiColor::SemanticToken("muted".to_owned())),
                font_size_px: Some(11.0),
                bold: false,
                tooltip: Some(tip),
            },
        )))]
    }

    fn on_http_response(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &HttpResponseEvent) {
        let Some(batch) = self.pending_http.remove(&ev.req_id) else {
            return;
        };
        if !self.enabled {
            return;
        }
        if ev.status == 429 || matches!(ev.error, Some(HostError::LimitExceeded)) {
            let now_ms = cx.time().now_ms().unwrap_or(0);
            self.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
            return;
        }
        let mut updated = false;
        if ev.error.is_none() && (200..300).contains(&ev.status) {
            let parsed = parse_pronoundb_v2(&ev.body);
            let mut seen = BTreeMap::new();
            for (uid, pr) in parsed {
                seen.insert(uid, pr);
            }
            for uid in batch {
                let keep_discord = self
                    .pronouns
                    .get(&uid)
                    .is_some_and(|e| e.source == PronounSource::Discord && e.text.is_some());
                if keep_discord {
                    continue;
                }
                let text = seen.remove(&uid).flatten();
                if text.is_some() {
                    updated = true;
                }
                self.pronouns.insert(
                    uid,
                    PronounEntry {
                        text,
                        source: PronounSource::PronounDb,
                    },
                );
            }
        }
        if updated {
            let _ = cx.ui().request_refresh();
        }
        self.flush_pronoundb_queue(cx);
    }
}

#[cfg(test)]
mod tests;
