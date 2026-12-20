//! WASM `@0.2.0` port of `ValidUser` (`validUser`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod mentions;
mod parse;

pub use cache::{
    is_valid_snowflake, NegativeCache, UserEntry, UserLruCache, UserState, ERROR_TTL_MS,
    MAX_IN_FLIGHT_READS, MAX_NEGATIVE_ENTRIES, MAX_USERS, NEGATIVE_TTL_MS,
};
pub use mentions::{
    extract_id_from_path, extract_mention_target_id, find_mentions, MentionKind, MentionSpan,
};
use cache::PendingUserRead;
use mentions::{build_resolved_annotation, replace_mention_spans};
use parse::{
    parse_bounded_channel_messages, GuildCreatePayload, GuildMemberListUpdatePayload,
    MessageUsersPayload, ReadyPayload, UserProfilePayload, WireMember, WireUser,
};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, HostError, NoSettings, Plugin, PluginError, PluginManifest,
    PluginManifestV2, PluginV2, RestInterceptClass, RestInterceptEvent, RestResponse, RestRoute,
    StoreQuery, StoreSnapshotEntry, TextRunColor, UiColor, UiLeafTarget, UiNodeSnapshot, UiOp,
    UiTarget, UiTextOp, UiTextSnapshot, Verdict,
};

const MAX_UI_TEXT_OPS: usize = 16;

/// Targets `message-content-*` and `mention-*` nodes via `element_id` or `automation_id`.
pub fn valid_user_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "message-content-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("mention-".to_owned())),
    ]
}

#[phencord_sdk::plugin_v2(
    id = "validUser",
    name = "ValidUser",
    description = "Fix mentions for unknown users showing up as '@unknown-user' (hover over a mention to fix it)",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Time, UiSurface],
    needs_v2 = [UiTapLayout, UiTapText, DiscordRestIntercept, DiscordStoreRead, DiscordRestRead],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_MEMBER_UPDATE",
        "GUILD_MEMBER_LIST_UPDATE",
        "MESSAGE_CREATE",
        "MESSAGE_UPDATE",
    ],
    hooks = [GatewayEvent, UiLayout, UiText, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ValidUser {
    enabled: bool,
    state: UserState,
}

impl ValidUser {
    pub fn state(&self) -> &UserState {
        &self.state
    }

    pub fn lookup_display_name(&mut self, user_id: &str) -> Option<&str> {
        self.state.users.get_touch(user_id).map(UserEntry::display_name)
    }

    fn enqueue_rest_get_user(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        user_id: &str,
        now_ms: u64,
        generation: u64,
    ) {
        if self.state.pending_rest.len() >= cache::MAX_PENDING_READS {
            self.state.in_flight.remove(user_id);
            self.state
                .negative
                .insert(user_id.to_owned(), now_ms, ERROR_TTL_MS);
            return;
        }
        match cx.rest().rest_send(&RestRoute::GetUser(user_id.to_owned())) {
            Ok(req_id) => {
                self.state.pending_rest.insert(
                    req_id,
                    PendingUserRead {
                        user_id: user_id.to_owned(),
                        generation,
                    },
                );
            }
            Err(_) => {
                self.state.in_flight.remove(user_id);
                self.state
                    .negative
                    .insert(user_id.to_owned(), now_ms, ERROR_TTL_MS);
            }
        }
    }

    fn maybe_request_user(&mut self, cx: &mut CxV2<'_, NoSettings>, user_id: &str, now_ms: u64) {
        if !self.state.can_query_store(user_id, now_ms) {
            return;
        }
        self.state.in_flight.insert(user_id.to_owned());
        let generation = self.state.generation;
        match cx.rest().store_read(&[StoreQuery::User(user_id.to_owned())]) {
            Ok(req_id) => {
                self.state.pending.insert(
                    req_id,
                    PendingUserRead {
                        user_id: user_id.to_owned(),
                        generation,
                    },
                );
            }
            Err(_) => {
                self.enqueue_rest_get_user(cx, user_id, now_ms, generation);
            }
        }
    }

    fn resolve_or_fetch(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        user_id: &str,
        now_ms: u64,
    ) -> Option<(String, String, String)> {
        if let Some(entry) = self.state.users.get_touch(user_id) {
            return Some((
                user_id.to_owned(),
                entry.display_name().to_owned(),
                entry.username.clone(),
            ));
        }
        self.maybe_request_user(cx, user_id, now_ms);
        None
    }

    fn push_text_ops_for_span(
        snap: &UiTextSnapshot,
        span: &MentionSpan,
        color: &UiColor,
        ops: &mut Vec<UiTextOp>,
    ) {
        let mut matched_run = false;
        for run in &snap.runs {
            if ops.len() >= MAX_UI_TEXT_OPS {
                return;
            }
            let r_start = run.start_byte as usize;
            let r_end = run.end_byte as usize;
            if r_start < span.end_byte && r_end > span.start_byte {
                ops.push(UiTextOp::SetRunColor(TextRunColor {
                    run_index: run.run_index,
                    color: color.clone(),
                }));
                matched_run = true;
            }
        }
        if !matched_run && ops.len() < MAX_UI_TEXT_OPS && snap.runs.is_empty() {
            ops.push(UiTextOp::SetColor(color.clone()));
        }
    }
}

impl Plugin for ValidUser {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        ValidUser::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ValidUser {
    fn manifest_v2() -> PluginManifestV2 {
        ValidUser::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.state.clear();
        let targets = valid_user_targets();
        cx.ui_tap().set_ui_targets(&targets)?;
        cx.ui_tap().set_ui_text_scopes(&targets)?;
        cx.rest().subscribe_rest_responses(&[
            RestInterceptClass::UserProfile,
            RestInterceptClass::ChannelMessages,
        ])?;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.state.clear();
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui_tap().set_ui_text_scopes(&[]);
        let _ = cx.rest().subscribe_rest_responses(&[]);
    }

    fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        // Check event.name strictly BEFORE deserializing; zero serde_json::Value DOM.
        match event.name.as_str() {
            "READY" => {
                if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
                    if let Some(me) = ready.user.as_ref() {
                        me.apply(&mut self.state);
                    }
                    for user in &ready.users {
                        user.apply(&mut self.state);
                    }
                    for guild in &ready.guilds {
                        for member in &guild.members {
                            if let Some(user) = member.user.as_ref() {
                                user.apply(&mut self.state);
                            }
                        }
                    }
                }
            }
            "GUILD_CREATE" => {
                if let Ok(guild) = serde_json::from_str::<GuildCreatePayload>(&event.payload_json) {
                    for member in &guild.members {
                        if let Some(user) = member.user.as_ref() {
                            user.apply(&mut self.state);
                        }
                    }
                }
            }
            "GUILD_MEMBER_UPDATE" => {
                if let Ok(member) = serde_json::from_str::<WireMember>(&event.payload_json) {
                    if let Some(user) = member.user.as_ref() {
                        user.apply(&mut self.state);
                    }
                }
            }
            "GUILD_MEMBER_LIST_UPDATE" => {
                if let Ok(list) =
                    serde_json::from_str::<GuildMemberListUpdatePayload>(&event.payload_json)
                {
                    for op in &list.ops {
                        if let Some(user) = op
                            .item
                            .as_ref()
                            .and_then(|i| i.member.as_ref())
                            .and_then(|m| m.user.as_ref())
                        {
                            user.apply(&mut self.state);
                        }
                        for item in &op.items {
                            if let Some(user) = item.member.as_ref().and_then(|m| m.user.as_ref()) {
                                user.apply(&mut self.state);
                            }
                        }
                    }
                }
            }
            "MESSAGE_CREATE" | "MESSAGE_UPDATE" => {
                if let Ok(msg) = serde_json::from_str::<MessageUsersPayload>(&event.payload_json) {
                    msg.apply(&mut self.state);
                }
            }
            _ => {}
        }
    }

    fn on_rest_intercept(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        if !self.enabled || !(200..300).contains(&ev.status_code) {
            return Verdict::Pass;
        }
        match ev.class {
            RestInterceptClass::UserProfile => {
                if let Ok(profile) = serde_json::from_str::<UserProfilePayload>(&ev.body_json) {
                    profile.apply(&mut self.state);
                }
            }
            RestInterceptClass::ChannelMessages => {
                for msg in parse_bounded_channel_messages(&ev.body_json) {
                    msg.apply(&mut self.state);
                }
            }
            _ => {}
        }
        Verdict::Pass
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || node.matched_target_idx > 1 {
            return Vec::new();
        }
        let now_ms = cx.time().now_ms().unwrap_or(0);
        let mut resolved = Vec::new();

        if let Some(label) = node.label.as_deref() {
            for span in find_mentions(label) {
                match span.kind {
                    MentionKind::UserId(uid) => {
                        if let Some(item) = self.resolve_or_fetch(cx, &uid, now_ms) {
                            if !resolved.iter().any(|(id, _, _)| id == &item.0) {
                                resolved.push(item);
                            }
                        }
                    }
                    MentionKind::UnknownPlaceholder => {
                        if let Some(uid) = extract_mention_target_id(node) {
                            if let Some(item) = self.resolve_or_fetch(cx, &uid, now_ms) {
                                if !resolved.iter().any(|(id, _, _)| id == &item.0) {
                                    resolved.push(item);
                                }
                            }
                        }
                    }
                }
                if resolved.len() >= 4 {
                    break;
                }
            }
        }

        if resolved.is_empty() && node.matched_target_idx == 1 {
            if let Some(uid) = extract_mention_target_id(node) {
                if let Some(item) = self.resolve_or_fetch(cx, &uid, now_ms) {
                    resolved.push(item);
                }
            }
        }

        build_resolved_annotation(&resolved)
            .map(|el| vec![UiOp::PushElement(el)])
            .unwrap_or_default()
    }

    fn on_ui_text(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        snap: &UiTextSnapshot,
    ) -> Vec<UiTextOp> {
        if !self.enabled || snap.matched_scope_idx > 1 {
            return Vec::new();
        }
        let mentions = find_mentions(&snap.text);
        if mentions.is_empty() {
            return Vec::new();
        }
        let now_ms = cx.time().now_ms().unwrap_or(0);
        let link_color = UiColor::SemanticToken("link".to_owned());
        let mut ops = Vec::new();
        let mut replacements = Vec::new();

        for span in &mentions {
            let target_id = match &span.kind {
                MentionKind::UserId(uid) => Some(uid.clone()),
                MentionKind::UnknownPlaceholder => extract_id_from_path(&snap.id_path),
            };
            if let Some(uid) = target_id {
                if let Some((_, display, _)) = self.resolve_or_fetch(cx, &uid, now_ms) {
                    replacements.push((span.start_byte, span.end_byte, display));
                    Self::push_text_ops_for_span(snap, span, &link_color, &mut ops);
                }
            }
            if ops.len() >= MAX_UI_TEXT_OPS {
                break;
            }
        }
        if ops.len() < MAX_UI_TEXT_OPS {
            if let Some(updated) = replace_mention_spans(&snap.text, &replacements) {
                ops.push(UiTextOp::SetText(updated));
            }
        }
        ops
    }

    fn on_store_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
        let Some(pending) = self.state.pending.remove(&req_id) else {
            return;
        };
        if self.state.generation != pending.generation || !self.enabled {
            self.state.in_flight.remove(&pending.user_id);
            return;
        }
        if let Ok(entries) = res {
            if let Some(json) = entries
                .first()
                .filter(|entry| entry.found)
                .and_then(|entry| entry.snapshot_json.as_deref())
            {
                if let Ok(user) = serde_json::from_str::<WireUser>(json) {
                    let uid = user.id.as_deref().unwrap_or(&pending.user_id);
                    self.state.in_flight.remove(&pending.user_id);
                    self.state.upsert_user(
                        uid,
                        user.username.as_deref(),
                        user.global_name.as_deref(),
                    );
                    let _ = cx.ui().request_refresh();
                    return;
                }
            }
        }
        let now_ms = cx.time().now_ms().unwrap_or(0);
        self.enqueue_rest_get_user(cx, &pending.user_id, now_ms, pending.generation);
    }

    fn on_rest_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        let Some(pending) = self.state.pending_rest.remove(&req_id) else {
            return;
        };
        self.state.in_flight.remove(&pending.user_id);
        if self.state.generation != pending.generation || !self.enabled {
            return;
        }
        let now_ms = cx.time().now_ms().unwrap_or(0);
        match res {
            Ok(resp) if (200..=299).contains(&resp.status_code) => {
                if let Ok(user) = serde_json::from_str::<WireUser>(&resp.body_json) {
                    let uid = user.id.as_deref().unwrap_or(&pending.user_id);
                    self.state.upsert_user(
                        uid,
                        user.username.as_deref(),
                        user.global_name.as_deref(),
                    );
                    let _ = cx.ui().request_refresh();
                    return;
                }
                self.state
                    .negative
                    .insert(pending.user_id, now_ms, ERROR_TTL_MS);
            }
            Ok(resp) if resp.status_code == 404 => {
                self.state
                    .negative
                    .insert(pending.user_id, now_ms, NEGATIVE_TTL_MS);
            }
            _ => {
                self.state
                    .negative
                    .insert(pending.user_id, now_ms, ERROR_TTL_MS);
            }
        }
    }
}

#[cfg(test)]
mod tests;
