//! WASM `@0.2.0` port of `EditUsers` (`editUsers`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
pub mod store;
mod ui;

use std::collections::BTreeMap;

use cache::{
    GuildPayload, MemberListUpdatePayload, MemberPayload, MessagePayload, ReadyPayload,
    UserIdentityCache,
};
use phencord_sdk::{
    deserialize_opt_id, Cx, CxV2, DynamicMenuItem, GatewayEvent, MenuKind, MenuTarget, NoSettings,
    Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, TextContext, ToastKind,
    UiColor, UiElement, UiLeafElement, UiNodeSnapshot, UiOp, UiTextOp, UiTextSnapshot, UiTextSpec,
    Verdict,
};
use serde::Deserialize;
pub use store::{
    encode_sharded_overrides, encode_single_shard, is_valid_snowflake, parse_edituser_command,
    parse_hex_color, rewrite_display_text, sanitize_text, shard_for_user, shard_key, truncate_utf8,
    validate_overrides_map, EditUserCommand, UserOverride, MAX_NAME_BYTES, MAX_OVERRIDES,
    MAX_SHARD_BYTES, MAX_TAG_BYTES, MAX_TOTAL_STORE_BYTES, STORE_SHARDS,
};
use ui::resolve_user_from_strings;
pub use ui::{edit_users_targets, edit_users_text_scopes};

const MENU_EDIT_ID: &str = "phencord-edit-users-edit";
const MENU_RESET_ID: &str = "phencord-edit-users-reset";
const MAX_NOTICE_BYTES: usize = 3_900;

const DYNAMIC_CSS: &str = "\
:root { --phencord-edit-users: 1; }\n\
.phencord-edit-users-label { font-weight: 600; margin-left: 4px; }\n";

#[derive(Debug, Default, Deserialize)]
struct OutgoingMsgPayload {
    #[serde(default)]
    content: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    channel_id: Option<String>,
}

#[phencord_sdk::plugin_v2(
    id = "editUsers",
    name = "EditUsers",
    description = "Customize how users appear in your Discord client.",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, OutgoingMessage, LocalStore, DynamicTheme, Notifications],
    needs_v2 = [UiTapLayout, UiTapText, ContextMenus],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_MEMBER_UPDATE",
        "GUILD_MEMBER_LIST_UPDATE",
        "MESSAGE_CREATE",
    ],
    hooks = [GatewayEvent, OutgoingMessage, UiLayout, UiText, MenuContributor],
)]
#[derive(Debug, Default)]
pub struct EditUsers {
    enabled: bool,
    overrides: BTreeMap<String, UserOverride>,
    shard_bytes: [usize; STORE_SHARDS],
    identities: UserIdentityCache,
}

impl EditUsers {
    pub fn override_for(&self, user_id: &str) -> Option<&UserOverride> {
        self.overrides.get(user_id)
    }

    pub fn override_count(&self) -> usize {
        self.overrides.len()
    }

    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.load_from_store(cx);
        cx.ui().set_css(DYNAMIC_CSS)?;
        cx.ui_tap().set_ui_targets(&edit_users_targets())?;
        cx.ui_tap().set_ui_text_scopes(&edit_users_text_scopes())?;
        cx.ui_tap().register_menu_contributor(&[MenuKind::User])?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        self.enabled = false;
        self.identities.clear();
        let _ = cx.ui_tap().unregister_menu_contributors();
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui_tap().set_ui_text_scopes(&[]);
        let _ = cx.ui().clear_css();
    }

    fn load_from_store(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        let mut merged = BTreeMap::new();
        let mut sizes = [0usize; STORE_SHARDS];
        let mut total_bytes = 0usize;
        for (idx, slot) in sizes.iter_mut().enumerate() {
            let key = shard_key(idx);
            let Ok(Some(raw)) = cx.store().get(&key) else {
                continue;
            };
            if raw.len() > MAX_SHARD_BYTES {
                continue;
            }
            let next_total = total_bytes.saturating_add(raw.len());
            if next_total > MAX_TOTAL_STORE_BYTES {
                break;
            }
            let Ok(parsed) = serde_json::from_str::<BTreeMap<String, UserOverride>>(&raw) else {
                continue;
            };
            total_bytes = next_total;
            *slot = raw.len();
            for (id, ov) in parsed {
                if shard_for_user(&id) == idx {
                    merged.insert(id, ov);
                }
            }
        }
        self.shard_bytes = sizes;
        self.overrides = validate_overrides_map(merged);
    }

    fn persist_user_shard(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        user_id: &str,
    ) -> Result<(), &'static str> {
        let bucket = shard_for_user(user_id);
        let key = shard_key(bucket);
        match encode_single_shard(bucket, &self.overrides, &self.shard_bytes)? {
            Some(json) => {
                cx.store()
                    .set(&key, &json)
                    .map_err(|_| "Failed to save overrides to LocalStore.")?;
                self.shard_bytes[bucket] = json.len();
            }
            None => {
                cx.store()
                    .remove(&key)
                    .map_err(|_| "Failed to remove override shard from LocalStore.")?;
                self.shard_bytes[bucket] = 0;
            }
        }
        Ok(())
    }

    fn upsert_override(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        channel_id: Option<&str>,
        user_id: String,
        patch: UserOverride,
        success_msg: String,
    ) {
        if !self.overrides.contains_key(&user_id) && self.overrides.len() >= MAX_OVERRIDES {
            self.notify(
                cx,
                channel_id,
                "Cannot add override: max 512 users reached.",
                ToastKind::Failure,
            );
            return;
        }
        let prev = self.overrides.get(&user_id).cloned();
        let entry = UserOverride {
            name: patch
                .name
                .or_else(|| prev.as_ref().and_then(|p| p.name.clone())),
            tag: patch
                .tag
                .or_else(|| prev.as_ref().and_then(|p| p.tag.clone())),
            color: patch.color.or_else(|| prev.as_ref().and_then(|p| p.color)),
        };
        self.overrides.insert(user_id.clone(), entry);
        if let Err(err) = self.persist_user_shard(cx, &user_id) {
            match prev {
                Some(old) => {
                    self.overrides.insert(user_id, old);
                }
                None => {
                    self.overrides.remove(&user_id);
                }
            }
            self.notify(cx, channel_id, err, ToastKind::Failure);
            return;
        }
        let _ = cx.ui().request_refresh();
        self.notify(cx, channel_id, &success_msg, ToastKind::Success);
    }

    fn notify(&self, cx: &mut CxV2<'_, NoSettings>, channel_id: Option<&str>, msg: &str, kind: ToastKind) {
        let bounded = truncate_utf8(msg, MAX_NOTICE_BYTES);
        if let Some(ch) = channel_id.filter(|s| is_valid_snowflake(s)) {
            let _ = cx.messages().emit_local_notice(ch, bounded);
        } else if let Ok(Some(ch)) = cx.messages().active_channel_id() {
            if is_valid_snowflake(&ch) {
                let _ = cx.messages().emit_local_notice(&ch, bounded);
            }
        }
        let _ = cx.system().show_typed_toast(bounded, kind);
    }

    fn run_command(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        cmd: EditUserCommand,
        channel_id: Option<&str>,
    ) {
        match cmd {
            EditUserCommand::Set { user_id, name, color } => {
                let msg = match color {
                    Some(rgb) => format!("Updated user {user_id} -> {name} (#{rgb:06x})."),
                    None => format!("Updated user {user_id} -> {name}."),
                };
                let patch = UserOverride {
                    name: Some(name),
                    tag: None,
                    color,
                };
                self.upsert_override(cx, channel_id, user_id, patch, msg);
            }
            EditUserCommand::Tag { user_id, tag, color } => {
                let msg = format!("Tagged user {user_id} with [{tag}].");
                let patch = UserOverride {
                    name: None,
                    tag: Some(tag),
                    color,
                };
                self.upsert_override(cx, channel_id, user_id, patch, msg);
            }
            EditUserCommand::Clear { user_id } => {
                let removed = self.overrides.remove(&user_id);
                if removed.is_none() {
                    self.notify(
                        cx,
                        channel_id,
                        &format!("No override saved for user {user_id}."),
                        ToastKind::Info,
                    );
                    return;
                }
                if let Err(err) = self.persist_user_shard(cx, &user_id) {
                    if let Some(old) = removed {
                        self.overrides.insert(user_id, old);
                    }
                    self.notify(cx, channel_id, err, ToastKind::Failure);
                    return;
                }
                let _ = cx.ui().request_refresh();
                self.notify(
                    cx,
                    channel_id,
                    &format!("Cleared override for user {user_id}."),
                    ToastKind::Success,
                );
            }
            EditUserCommand::List => {
                if self.overrides.is_empty() {
                    self.notify(cx, channel_id, "No user overrides configured.", ToastKind::Info);
                    return;
                }
                let mut out = format!("User overrides ({}/{}):", self.overrides.len(), MAX_OVERRIDES);
                for (id, ov) in &self.overrides {
                    let label = ov.format_label().unwrap_or_else(|| "(color only)".to_owned());
                    let line = match ov.color_hex() {
                        Some(hex) => format!("\n- {id}: {label} ({hex})"),
                        None => format!("\n- {id}: {label}"),
                    };
                    if out.len() + line.len() > MAX_NOTICE_BYTES {
                        out.push_str("\n... (truncated)");
                        break;
                    }
                    out.push_str(&line);
                }
                self.notify(cx, channel_id, &out, ToastKind::Info);
            }
            EditUserCommand::Invalid(msg) => {
                self.notify(cx, channel_id, &msg, ToastKind::Warning);
            }
        }
    }
}

impl Plugin for EditUsers {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        EditUsers::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for EditUsers {
    fn manifest_v2() -> PluginManifestV2 {
        EditUsers::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "READY" => {
                if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
                    self.identities.ingest_ready(&ready);
                }
            }
            "GUILD_CREATE" => {
                if let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) {
                    self.identities.ingest_guild(&guild);
                }
            }
            "GUILD_MEMBER_UPDATE" => {
                if let Ok(member) = serde_json::from_str::<MemberPayload>(&event.payload_json) {
                    self.identities.ingest_member(&member);
                }
            }
            "GUILD_MEMBER_LIST_UPDATE" => {
                if let Ok(list) = serde_json::from_str::<MemberListUpdatePayload>(&event.payload_json)
                {
                    self.identities.ingest_member_list(&list);
                }
            }
            "MESSAGE_CREATE" => {
                if let Ok(msg) = serde_json::from_str::<MessagePayload>(&event.payload_json) {
                    self.identities.ingest_message(&msg);
                }
            }
            _ => {}
        }
    }

    fn on_outgoing_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled || !payload_json.contains("/edituser") {
            return Verdict::Pass;
        }
        let Ok(msg) = serde_json::from_str::<OutgoingMsgPayload>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(content) = msg.content.as_deref() else {
            return Verdict::Pass;
        };
        let Some(cmd) = parse_edituser_command(content) else {
            return Verdict::Pass;
        };
        self.run_command(cx, cmd, msg.channel_id.as_deref());
        Verdict::Block
    }

    fn build_menu_items(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if !self.enabled || target.kind != MenuKind::User {
            return Vec::new();
        }
        let Some(uid) = target.user_id.as_deref().filter(|s| is_valid_snowflake(s)) else {
            return Vec::new();
        };
        let mut items = vec![DynamicMenuItem {
            item_id: MENU_EDIT_ID.to_owned(),
            label: "Edit User".to_owned(),
            sublabel: Some("Use /edituser set <id> <name> [color]".to_owned()),
            danger: false,
            disabled: false,
        }];
        if self.overrides.contains_key(uid) {
            items.push(DynamicMenuItem {
                item_id: MENU_RESET_ID.to_owned(),
                label: "Reset User".to_owned(),
                sublabel: Some("Remove local name/tag/color override".to_owned()),
                danger: true,
                disabled: false,
            });
        }
        items
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        target: &MenuTarget,
    ) {
        if !self.enabled || target.kind != MenuKind::User {
            return;
        }
        let Some(uid) = target.user_id.as_deref().filter(|s| is_valid_snowflake(s)) else {
            return;
        };
        match item_id {
            MENU_EDIT_ID => {
                let msg = format!("Run: /edituser set {uid} <name> [#RRGGBB]");
                self.notify(cx, target.channel_id.as_deref(), &msg, ToastKind::Info);
            }
            MENU_RESET_ID => {
                self.run_command(
                    cx,
                    EditUserCommand::Clear {
                        user_id: uid.to_owned(),
                    },
                    target.channel_id.as_deref(),
                );
            }
            _ => {}
        }
    }

    fn on_ui(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        node: &UiNodeSnapshot,
    ) -> Vec<UiOp> {
        if !self.enabled || self.overrides.is_empty() {
            return Vec::new();
        }
        let uid = resolve_user_from_strings(
            node.id_name
                .as_deref()
                .into_iter()
                .chain(node.automation_id.as_deref())
                .chain(node.ancestors.iter().flat_map(|a| {
                    a.id_name
                        .as_deref()
                        .into_iter()
                        .chain(a.automation_id.as_deref())
                })),
            &self.identities,
        );
        let Some(ov) = uid.as_deref().and_then(|id| self.overrides.get(id)) else {
            return Vec::new();
        };
        let Some(label) = ov.format_label() else {
            return Vec::new();
        };
        let color = ov
            .color
            .map(|rgb| UiColor::Rgba(((rgb & 0x00FF_FFFF) << 8) | 0xFF));
        vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(
            UiTextSpec {
                text: format!(" ({label})"),
                color,
                font_size_px: Some(12.0),
                bold: true,
                tooltip: Some("Local EditUsers override".to_owned()),
            },
        )))]
    }

    fn on_ui_text(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        snap: &UiTextSnapshot,
    ) -> Vec<UiTextOp> {
        if !self.enabled || self.overrides.is_empty() {
            return Vec::new();
        }
        if !matches!(
            snap.context,
            TextContext::MessageAuthor | TextContext::ReplyAuthor | TextContext::MemberList
        ) {
            return Vec::new();
        }
        let uid = resolve_user_from_strings(snap.id_path.iter().map(String::as_str), &self.identities)
            .or_else(|| self.identities.user_id_for_name(&snap.text).map(str::to_owned));
        let Some(ov) = uid.as_deref().and_then(|id| self.overrides.get(id)) else {
            return Vec::new();
        };
        let mut ops = Vec::new();
        if let Some(rgb) = ov.color {
            ops.push(UiTextOp::SetColor(UiColor::Rgba(
                ((rgb & 0x00FF_FFFF) << 8) | 0xFF,
            )));
        }
        if ov.name.is_some() || ov.tag.is_some() {
            let rewritten = rewrite_display_text(&snap.text, ov);
            if rewritten != snap.text {
                ops.push(UiTextOp::SetText(rewritten));
            }
        }
        ops
    }
}

#[cfg(test)]
mod tests;
