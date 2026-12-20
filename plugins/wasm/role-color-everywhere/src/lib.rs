//! WASM `@0.2.0` port of `RoleColorEverywhere` (`roleColorEverywhere`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod color;
mod css;
mod gateway;
mod roles;

pub use color::apply_saturation;
pub use css::{build_css, role_color_targets, role_color_text_scopes};
use gateway::{
    parse_u64_id, GuildDeletePayload, GuildPayload, MemberListUpdatePayload, MemberPayload,
    MessageCreatePayload, ReadyPayload, RoleDeletePayload, RoleEventPayload, TypingStartPayload,
};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue, Settings, TextContext, TextRunColor, UiColor, UiNodeSnapshot, UiOp, UiTextOp,
    UiTextSnapshot,
};
use roles::RoleCache;

const MAX_RUN_OPS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Settings)]
pub struct RoleColorEverywhereSettings {
    #[setting(
        key = "chatMentions",
        label = "Chat Mentions",
        description = "Show role colors in chat mentions (including in the message box)",
        default = true,
        requires_restart = true
    )]
    pub chat_mentions: bool,
    #[setting(
        key = "memberList",
        label = "Member List",
        description = "Show role colors in member list role headers",
        default = true,
        requires_restart = true
    )]
    pub member_list: bool,
    #[setting(
        key = "voiceUsers",
        label = "Voice Users",
        description = "Show role colors in the voice chat user list",
        default = true,
        requires_restart = true
    )]
    pub voice_users: bool,
    #[setting(
        key = "reactorsList",
        label = "Reactors List",
        description = "Show role colors in the reactors list",
        default = true,
        requires_restart = true
    )]
    pub reactors_list: bool,
    #[setting(
        key = "pollResults",
        label = "Poll Results",
        description = "Show role colors in the poll results",
        default = true,
        requires_restart = true
    )]
    pub poll_results: bool,
    #[setting(
        key = "colorChatMessages",
        label = "Color Chat Messages",
        description = "Color chat messages based on the author's role color",
        default = false,
        requires_restart = true
    )]
    pub color_chat_messages: bool,
    #[setting(
        key = "messageSaturation",
        label = "Message Saturation",
        description = "Intensity of message coloring.",
        default = 30.0,
        min = 0.0,
        max = 100.0,
        step = 1.0,
        unit = "%",
        requires_restart = false
    )]
    pub message_saturation: f64,
}

fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
    let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
    if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    head.parse::<u64>().ok().filter(|&n| n != 0)
}

fn find_path_id(path: &[String], prefixes: &[&str]) -> Option<u64> {
    for seg in path.iter().rev() {
        for prefix in prefixes {
            if let Some(id) = parse_prefixed_u64(seg, prefix) {
                return Some(id);
            }
        }
    }
    None
}

fn path_has_prefix(path: &[String], prefix: &str) -> bool {
    path.iter().any(|s| s.starts_with(prefix))
}

fn rgba(rgb: u32) -> UiColor {
    UiColor::Rgba(((rgb & 0x00FF_FFFF) << 8) | 0xFF)
}

#[phencord_sdk::plugin_v2(
    id = "roleColorEverywhere",
    name = "RoleColorEverywhere",
    description = "Adds the top role color anywhere possible",
    authors = ["aerosstube"],
    tags = ["Roles", "Appearance"],
    default_enabled = false,
    requires_restart = true,
    needs = [Gateway, DynamicTheme],
    needs_v2 = [UiTapLayout, UiTapText],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "GUILD_ROLE_CREATE",
        "GUILD_ROLE_UPDATE",
        "GUILD_ROLE_DELETE",
        "GUILD_MEMBER_UPDATE",
        "GUILD_MEMBER_LIST_UPDATE",
        "MESSAGE_CREATE",
        "TYPING_START",
    ],
    hooks = [GatewayEvent, UiLayout, UiText],
)]
#[derive(Debug, Default)]
pub struct RoleColorEverywhere {
    enabled: bool,
    cache: RoleCache,
    active_guild_id: Option<u64>,
}

impl RoleColorEverywhere {
    pub fn member_color(&self, guild_id: u64, user_id: u64) -> Option<u32> {
        self.cache.member_color(guild_id, user_id)
    }

    pub fn role_header_color(&self, guild_id: Option<u64>, header_text: &str) -> Option<u32> {
        self.cache.role_header_color(guild_id, header_text)
    }

    fn sync_ui(&self, cx: &mut CxV2<'_, RoleColorEverywhereSettings>) {
        let s = *cx.settings();
        match build_css(s) {
            Some(css) => {
                let _ = cx.ui().set_css(&css);
            }
            None => {
                let _ = cx.ui().clear_css();
            }
        }
        let _ = cx.ui_tap().set_ui_targets(&role_color_targets(s));
        let _ = cx.ui_tap().set_ui_text_scopes(&role_color_text_scopes(s));
    }

    fn resolve_guild_from_path(&self, path: &[String]) -> Option<u64> {
        if let Some(gid) = find_path_id(path, &["guild-", "rail-guild-"]) {
            return Some(gid);
        }
        if let Some(cid) = find_path_id(path, &["chat-rows-", "chat-rows#", "chat-rows:"]) {
            if let Some(gid) = self.cache.guild_for_channel(cid) {
                return Some(gid);
            }
        }
        self.active_guild_id
    }

    fn tint_mention_runs(
        &self,
        gid: Option<u64>,
        snap: &UiTextSnapshot,
        require_at: bool,
    ) -> Vec<UiTextOp> {
        let mut ops = Vec::new();
        for run in &snap.runs {
            if ops.len() >= MAX_RUN_OPS {
                break;
            }
            let start = run.start_byte as usize;
            let end = run.end_byte as usize;
            let Some(slice) = snap.text.get(start..end) else {
                continue;
            };
            if require_at && !slice.trim_start().starts_with('@') {
                continue;
            }
            if let Some(rgb) = self.cache.color_for_name(gid, slice) {
                ops.push(UiTextOp::SetRunColor(TextRunColor {
                    run_index: run.run_index,
                    color: rgba(rgb),
                }));
            }
        }
        ops
    }
}

impl Plugin for RoleColorEverywhere {
    type Settings = RoleColorEverywhereSettings;

    fn manifest() -> PluginManifest {
        RoleColorEverywhere::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for RoleColorEverywhere {
    fn manifest_v2() -> PluginManifestV2 {
        RoleColorEverywhere::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        let s = *cx.settings();
        if let Some(css) = build_css(s) {
            cx.ui().set_css(&css)?;
        }
        cx.ui_tap().set_ui_targets(&role_color_targets(s))?;
        cx.ui_tap().set_ui_text_scopes(&role_color_text_scopes(s))?;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.cache.clear_all();
        self.active_guild_id = None;
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui_tap().set_ui_text_scopes(&[]);
        let _ = cx.ui().clear_css();
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        self.sync_ui(cx);
        let _ = cx.ui().request_refresh();
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "READY" => {
                if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
                    self.cache.ingest_ready(&ready);
                }
            }
            "GUILD_CREATE" => {
                if let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) {
                    self.cache.ingest_guild(&guild);
                }
            }
            "GUILD_DELETE" => {
                if let Ok(del) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json) {
                    if del.unavailable != Some(true) {
                        if let Some(gid) = parse_u64_id(del.id.as_deref()) {
                            self.cache.remove_guild(gid);
                        }
                    }
                }
            }
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
                if let Ok(ev) = serde_json::from_str::<RoleEventPayload>(&event.payload_json) {
                    if let (Some(gid), Some(role)) = (parse_u64_id(ev.guild_id.as_deref()), &ev.role)
                    {
                        self.cache.ingest_role(gid, role);
                        self.cache.recompute_guild_member_colors(gid);
                        let _ = cx.ui().request_refresh();
                    }
                }
            }
            "GUILD_ROLE_DELETE" => {
                if let Ok(ev) = serde_json::from_str::<RoleDeletePayload>(&event.payload_json) {
                    if let (Some(gid), Some(rid)) = (
                        parse_u64_id(ev.guild_id.as_deref()),
                        parse_u64_id(ev.role_id.as_deref()),
                    ) {
                        self.cache.remove_role(gid, rid);
                        let _ = cx.ui().request_refresh();
                    }
                }
            }
            // Note: `GUILD_MEMBER_ADD` is accepted here defensively though the manifest declares
            // only events in `ALLOWED_GATEWAY_EVENTS` (`GUILD_MEMBER_UPDATE`, `GUILD_MEMBER_LIST_UPDATE`).
            "GUILD_MEMBER_UPDATE" | "GUILD_MEMBER_ADD" => {
                if let Ok(member) = serde_json::from_str::<MemberPayload>(&event.payload_json) {
                    if let Some(gid) = parse_u64_id(member.guild_id.as_deref()) {
                        self.cache.ingest_member(gid, None, &member);
                    }
                }
            }
            "GUILD_MEMBER_LIST_UPDATE" => {
                if let Ok(list) = serde_json::from_str::<MemberListUpdatePayload>(&event.payload_json)
                {
                    self.cache.ingest_member_list(&list);
                }
            }
            "MESSAGE_CREATE" => {
                if let Ok(msg) = serde_json::from_str::<MessageCreatePayload>(&event.payload_json) {
                    self.cache.ingest_message(&msg);
                }
            }
            "TYPING_START" => {
                if let Ok(typing) = serde_json::from_str::<TypingStartPayload>(&event.payload_json)
                {
                    if let (Some(gid), Some(member)) =
                        (parse_u64_id(typing.guild_id.as_deref()), &typing.member)
                    {
                        self.cache
                            .ingest_member(gid, parse_u64_id(typing.user_id.as_deref()), member);
                    }
                }
            }
            _ => {}
        }
    }

    fn on_ui(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        node: &UiNodeSnapshot,
    ) -> Vec<UiOp> {
        if !self.enabled {
            return Vec::new();
        }
        // Learn active guild from layout snapshots without injecting intrusive child widgets.
        for cand in node
            .id_name
            .as_deref()
            .into_iter()
            .chain(node.automation_id.as_deref())
            .chain(node.ancestors.iter().flat_map(|a| {
                a.id_name
                    .as_deref()
                    .into_iter()
                    .chain(a.automation_id.as_deref())
            }))
        {
            if let Some(gid) = parse_prefixed_u64(cand, "guild-")
                .or_else(|| parse_prefixed_u64(cand, "rail-guild-"))
            {
                self.active_guild_id = Some(gid);
                break;
            }
            if let Some(cid) = parse_prefixed_u64(cand, "chat-rows-") {
                if let Some(gid) = self.cache.guild_for_channel(cid) {
                    self.active_guild_id = Some(gid);
                    break;
                }
            }
        }
        Vec::new()
    }

    fn on_ui_text(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        snap: &UiTextSnapshot,
    ) -> Vec<UiTextOp> {
        if !self.enabled {
            return Vec::new();
        }
        let s = *cx.settings();
        let gid = self.resolve_guild_from_path(&snap.id_path);
        match snap.context {
            TextContext::RolePill => {
                if !s.member_list {
                    return Vec::new();
                }
                self.cache
                    .role_header_color(gid, &snap.text)
                    .map(|rgb| vec![UiTextOp::SetColor(rgba(rgb))])
                    .unwrap_or_default()
            }
            TextContext::MemberList => {
                if !s.member_list {
                    return Vec::new();
                }
                if path_has_prefix(&snap.id_path, "role-header-") {
                    return self
                        .cache
                        .role_header_color(gid, &snap.text)
                        .map(|rgb| vec![UiTextOp::SetColor(rgba(rgb))])
                        .unwrap_or_default();
                }
                if let (Some(g), Some(uid)) = (
                    gid,
                    find_path_id(&snap.id_path, &["member-row-", "member-styled-name-"]),
                ) {
                    if let Some(rgb) = self.cache.member_color(g, uid) {
                        return vec![UiTextOp::SetColor(rgba(rgb))];
                    }
                }
                self.cache
                    .color_for_name(gid, &snap.text)
                    .map(|rgb| vec![UiTextOp::SetColor(rgba(rgb))])
                    .unwrap_or_default()
            }
            TextContext::TypingBar => {
                if !s.chat_mentions && !s.voice_users && !s.member_list {
                    return Vec::new();
                }
                if !snap.runs.is_empty() {
                    return self.tint_mention_runs(gid, snap, false);
                }
                self.cache
                    .color_for_name(gid, &snap.text)
                    .map(|rgb| vec![UiTextOp::SetColor(rgba(rgb))])
                    .unwrap_or_default()
            }
            TextContext::MessageAuthor | TextContext::ReplyAuthor => {
                if !s.chat_mentions && !s.color_chat_messages {
                    return Vec::new();
                }
                if let Some(mid) =
                    find_path_id(&snap.id_path, &["message-row-", "message-header-", "message-author-"])
                {
                    if let Some(rgb) = self.cache.message_author_color(mid) {
                        return vec![UiTextOp::SetColor(rgba(rgb))];
                    }
                }
                self.cache
                    .color_for_name(gid, &snap.text)
                    .map(|rgb| vec![UiTextOp::SetColor(rgba(rgb))])
                    .unwrap_or_default()
            }
            TextContext::Unknown => {
                if path_has_prefix(&snap.id_path, "role-header-") {
                    return s
                        .member_list
                        .then(|| self.cache.role_header_color(gid, &snap.text))
                        .flatten()
                        .map(|rgb| vec![UiTextOp::SetColor(rgba(rgb))])
                        .unwrap_or_default();
                }
                if path_has_prefix(&snap.id_path, "voice-user-") {
                    return s
                        .voice_users
                        .then(|| self.cache.color_for_name(gid, &snap.text))
                        .flatten()
                        .map(|rgb| vec![UiTextOp::SetColor(rgba(rgb))])
                        .unwrap_or_default();
                }
                if path_has_prefix(&snap.id_path, "reactor-") {
                    return s
                        .reactors_list
                        .then(|| self.cache.color_for_name(gid, &snap.text))
                        .flatten()
                        .map(|rgb| vec![UiTextOp::SetColor(rgba(rgb))])
                        .unwrap_or_default();
                }
                if path_has_prefix(&snap.id_path, "poll-") {
                    return s
                        .poll_results
                        .then(|| self.cache.color_for_name(gid, &snap.text))
                        .flatten()
                        .map(|rgb| vec![UiTextOp::SetColor(rgba(rgb))])
                        .unwrap_or_default();
                }
                if s.color_chat_messages && path_has_prefix(&snap.id_path, "message-content-") {
                    if let Some(mid) =
                        find_path_id(&snap.id_path, &["message-content-", "message-row-"])
                    {
                        if let Some(base_rgb) = self.cache.message_author_color(mid) {
                            let scaled = apply_saturation(base_rgb, s.message_saturation);
                            return vec![UiTextOp::SetColor(rgba(scaled))];
                        }
                    }
                }
                if s.chat_mentions {
                    if !snap.runs.is_empty() {
                        let ops = self.tint_mention_runs(gid, snap, true);
                        if !ops.is_empty() {
                            return ops;
                        }
                    }
                    if snap.text.starts_with('@') {
                        return self
                            .cache
                            .color_for_name(gid, &snap.text)
                            .map(|rgb| vec![UiTextOp::SetColor(rgba(rgb))])
                            .unwrap_or_default();
                    }
                }
                Vec::new()
            }
            TextContext::ProfileHeader | TextContext::ChannelName => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests;
