//! Extended ABI v2 input/output validators (RPC, policies, routes, queries, UI fields, menus).

#![forbid(unsafe_code)]

use phencord_sdk::types::HostError;
use phencord_sdk::types_v2::UiColor;
use phencord_sdk::types_v2_rest::StoreQuery;
use phencord_sdk::types_v2_system::{
    ClientUiPolicyPatch, CustomRpcSnapshot, MessageAlertPolicy, MusicRpcSnapshot, NavRoute,
    PresenceFilterPolicy,
};
use phencord_sdk::types_v2_ui::{DynamicMenuItem, UiLeafTarget, UiTarget};

use crate::security_v2::{
    has_ctrl_or_bidi, validate_listenbrainz_base, validate_public_https_url, MAX_URL_BYTES,
};
use crate::security_v2_ops::{
    is_valid_snowflake, MAX_MENU_LABEL_BYTES, MAX_MENU_SUBLABEL_BYTES, MAX_QUICK_REACTION_COUNT,
    MIN_QUICK_REACTION_COUNT,
};

pub const MAX_RPC_BUTTONS: usize = 2;
pub const MAX_RPC_TEXT_BYTES: usize = 256;
pub const MAX_UI_SELECTOR_BYTES: usize = 128;
pub const MAX_UI_ACTION_ID_BYTES: usize = 128;
pub const MAX_UI_PAYLOAD_BYTES: usize = 4 * 1024;
pub const MAX_UI_SEMANTIC_TOKEN_BYTES: usize = 128;
pub const MAX_UI_DIM_PX: f32 = 4_096.0;
pub const MAX_LOADING_QUOTE_BYTES: usize = 512;
pub const MAX_SUPER_REACTION_LIMIT: u32 = 64;
pub const MAX_PRESENCE_FILTER_ENTRIES: usize = 128;
pub const MAX_PRESENCE_FILTER_STR_BYTES: usize = 128;
pub const MAX_SETTINGS_SECTION_BYTES: usize = 128;

fn check_bounded_text(s: &str, max_bytes: usize, required: bool) -> Result<(), HostError> {
    if required && s.is_empty() {
        return Err(HostError::InvalidArgument);
    }
    if s.len() > max_bytes {
        return Err(HostError::LimitExceeded);
    }
    if has_ctrl_or_bidi(s) {
        return Err(HostError::InvalidArgument);
    }
    Ok(())
}

fn check_opt_text(s: Option<&str>, max_bytes: usize) -> Result<(), HostError> {
    if let Some(val) = s {
        check_bounded_text(val, max_bytes, false)?;
    }
    Ok(())
}

/// Validates a `CustomRpcSnapshot` (`<= 2` buttons, public HTTPS button URLs, `<= 256 B` strings).
pub fn validate_custom_rpc_snapshot(snap: &CustomRpcSnapshot) -> Result<(), HostError> {
    check_bounded_text(&snap.app_id, MAX_RPC_TEXT_BYTES, true)?;
    check_bounded_text(&snap.app_name, MAX_RPC_TEXT_BYTES, true)?;
    check_opt_text(snap.details.as_deref(), MAX_RPC_TEXT_BYTES)?;
    check_opt_text(snap.state.as_deref(), MAX_RPC_TEXT_BYTES)?;
    check_opt_text(snap.large_image_key.as_deref(), MAX_RPC_TEXT_BYTES)?;
    check_opt_text(snap.large_image_text.as_deref(), MAX_RPC_TEXT_BYTES)?;
    check_opt_text(snap.small_image_key.as_deref(), MAX_RPC_TEXT_BYTES)?;
    check_opt_text(snap.small_image_text.as_deref(), MAX_RPC_TEXT_BYTES)?;
    if snap.buttons.len() > MAX_RPC_BUTTONS {
        return Err(HostError::LimitExceeded);
    }
    for btn in &snap.buttons {
        check_bounded_text(&btn.label, MAX_RPC_TEXT_BYTES, true)?;
        validate_public_https_url(&btn.url, MAX_URL_BYTES)?;
    }
    Ok(())
}

/// Validates and normalizes a `MusicRpcSnapshot`, routing `api_base` through SSRF checks.
pub fn validate_music_rpc_snapshot(
    snap: &MusicRpcSnapshot,
) -> Result<MusicRpcSnapshot, HostError> {
    check_bounded_text(&snap.provider, MAX_RPC_TEXT_BYTES, true)?;
    check_bounded_text(&snap.username, MAX_RPC_TEXT_BYTES, true)?;
    check_bounded_text(&snap.app_name, MAX_RPC_TEXT_BYTES, true)?;
    check_opt_text(snap.api_key.as_deref(), MAX_RPC_TEXT_BYTES)?;
    let api_base = match snap.api_base.as_deref() {
        Some(raw) => validate_listenbrainz_base(raw)?,
        None => None,
    };
    let mut normalized = snap.clone();
    normalized.api_base = api_base;
    Ok(normalized)
}

/// Validates `UiTarget` selectors (non-empty, `<= 128 B`, no NUL bytes).
pub fn validate_ui_targets(targets: &[UiTarget]) -> Result<(), HostError> {
    for target in targets {
        let leaf = match target {
            UiTarget::Leaf(l) | UiTarget::Within(l) => l,
            UiTarget::ParentOf(p) => &p.child,
        };
        let raw = match leaf {
            UiLeafTarget::Id(s)
            | UiLeafTarget::IdPrefix(s)
            | UiLeafTarget::Automation(s)
            | UiLeafTarget::AutomationPrefix(s)
            | UiLeafTarget::IdOrAutomation(s)
            | UiLeafTarget::IdOrAutomationPrefix(s)
            | UiLeafTarget::Label(s) => s,
        };
        if raw.is_empty() || raw.bytes().any(|b| b == 0) {
            return Err(HostError::InvalidArgument);
        }
        if raw.len() > MAX_UI_SELECTOR_BYTES {
            return Err(HostError::LimitExceeded);
        }
    }
    Ok(())
}

/// Validates `action_id`, optional `target_id`, and optional `payload_json` on UI ops/elements.
pub fn validate_ui_action_binding(
    action_id: &str,
    target_id: Option<&str>,
    payload_json: Option<&str>,
) -> Result<(), HostError> {
    if action_id.is_empty() || action_id.bytes().any(|b| b == 0) {
        return Err(HostError::InvalidArgument);
    }
    if action_id.len() > MAX_UI_ACTION_ID_BYTES {
        return Err(HostError::LimitExceeded);
    }
    if let Some(tid) = target_id {
        if tid.bytes().any(|b| b == 0) {
            return Err(HostError::InvalidArgument);
        }
        if tid.len() > MAX_UI_ACTION_ID_BYTES {
            return Err(HostError::LimitExceeded);
        }
    }
    if let Some(payload) = payload_json {
        if payload.len() > MAX_UI_PAYLOAD_BYTES {
            return Err(HostError::LimitExceeded);
        }
    }
    Ok(())
}

/// Validates optional `UiColor::SemanticToken` length and NUL safety.
pub fn validate_opt_color(color: Option<&UiColor>) -> Result<(), HostError> {
    if let Some(UiColor::SemanticToken(token)) = color {
        if token.is_empty() || token.bytes().any(|b| b == 0) {
            return Err(HostError::InvalidArgument);
        }
        if token.len() > MAX_UI_SEMANTIC_TOKEN_BYTES {
            return Err(HostError::LimitExceeded);
        }
    }
    Ok(())
}

/// Validates optional layout/font dimensions are finite, non-negative, and bounded.
pub fn validate_opt_dim(dim: Option<f32>) -> Result<(), HostError> {
    if let Some(v) = dim {
        if !v.is_finite() || v < 0.0 || v > MAX_UI_DIM_PX {
            return Err(HostError::InvalidArgument);
        }
    }
    Ok(())
}

/// Validates a guest-returned `DynamicMenuItem`.
pub fn is_valid_dynamic_menu_item(item: &DynamicMenuItem) -> bool {
    !item.item_id.is_empty()
        && item.item_id.len() <= MAX_UI_ACTION_ID_BYTES
        && !item.item_id.bytes().any(|b| b == 0)
        && item.label.len() <= MAX_MENU_LABEL_BYTES
        && item
            .sublabel
            .as_deref()
            .is_none_or(|s| s.len() <= MAX_MENU_SUBLABEL_BYTES)
}

/// Validates a `store-read` batch (non-empty, valid snowflakes).
pub fn validate_store_queries(queries: &[StoreQuery]) -> Result<(), HostError> {
    if queries.is_empty() {
        return Err(HostError::InvalidArgument);
    }
    for q in queries {
        let valid = match q {
            StoreQuery::User(id)
            | StoreQuery::Guild(id)
            | StoreQuery::GuildRoles(id)
            | StoreQuery::Channel(id)
            | StoreQuery::Relationship(id)
            | StoreQuery::ReadState(id) => is_valid_snowflake(id),
            StoreQuery::Member(a, b) | StoreQuery::Role(a, b) | StoreQuery::VoiceState(a, b) => {
                is_valid_snowflake(a) && is_valid_snowflake(b)
            }
            StoreQuery::GuildList => true,
        };
        if !valid {
            return Err(HostError::InvalidArgument);
        }
    }
    Ok(())
}

/// Validates a typed `NavRoute`.
pub fn validate_nav_route(route: &NavRoute) -> Result<(), HostError> {
    match route {
        NavRoute::GuildChannel(g, c) | NavRoute::DmMessage(g, c) => {
            if !is_valid_snowflake(g) || !is_valid_snowflake(c) {
                return Err(HostError::InvalidArgument);
            }
        }
        NavRoute::DmChannel(c) => {
            if !is_valid_snowflake(c) {
                return Err(HostError::InvalidArgument);
            }
        }
        NavRoute::GuildMessage(g, c, m) => {
            if !is_valid_snowflake(g) || !is_valid_snowflake(c) || !is_valid_snowflake(m) {
                return Err(HostError::InvalidArgument);
            }
        }
        NavRoute::SettingsSection(s) => {
            if s.is_empty()
                || s.bytes()
                    .any(|b| !(0x20..=0x7E).contains(&b))
            {
                return Err(HostError::InvalidArgument);
            }
            if s.len() > MAX_SETTINGS_SECTION_BYTES {
                return Err(HostError::LimitExceeded);
            }
        }
    }
    Ok(())
}

/// Validates and clamps a `ClientUiPolicyPatch`.
pub fn validate_client_ui_policy_patch(
    patch: ClientUiPolicyPatch,
) -> Result<ClientUiPolicyPatch, HostError> {
    match patch {
        ClientUiPolicyPatch::QuickReactionCount(Some(c)) => {
            Ok(ClientUiPolicyPatch::QuickReactionCount(Some(
                c.clamp(MIN_QUICK_REACTION_COUNT, MAX_QUICK_REACTION_COUNT),
            )))
        }
        ClientUiPolicyPatch::LoadingQuote(Some(q)) => {
            if q.len() > MAX_LOADING_QUOTE_BYTES {
                return Err(HostError::LimitExceeded);
            }
            Ok(ClientUiPolicyPatch::LoadingQuote(Some(q)))
        }
        ClientUiPolicyPatch::SearchQueryPolicy(Some(ref cfg)) => {
            if cfg.default_sort.is_some_and(|s| s > 2) {
                return Err(HostError::InvalidArgument);
            }
            Ok(patch)
        }
        ClientUiPolicyPatch::SuperReactionPolicy(Some(mut cfg)) => {
            cfg.super_reaction_playing_limit =
                cfg.super_reaction_playing_limit.min(MAX_SUPER_REACTION_LIMIT);
            Ok(ClientUiPolicyPatch::SuperReactionPolicy(Some(cfg)))
        }
        other => Ok(other),
    }
}

/// Validates a `PresenceFilterPolicy` (bounded entry counts and string lengths).
pub fn validate_presence_filter_policy(policy: &PresenceFilterPolicy) -> Result<(), HostError> {
    if policy.ignored_app_ids.len() > MAX_PRESENCE_FILTER_ENTRIES
        || policy.ignored_names.len() > MAX_PRESENCE_FILTER_ENTRIES
    {
        return Err(HostError::LimitExceeded);
    }
    for id in &policy.ignored_app_ids {
        check_bounded_text(id, MAX_PRESENCE_FILTER_STR_BYTES, true)?;
    }
    for name in &policy.ignored_names {
        check_bounded_text(name, MAX_PRESENCE_FILTER_STR_BYTES, true)?;
    }
    Ok(())
}

/// Validates a `MessageAlertPolicy` (`channel_to_affect` must be a valid snowflake when non-empty).
pub fn validate_message_alert_policy(policy: &MessageAlertPolicy) -> Result<(), HostError> {
    if !policy.channel_to_affect.is_empty() && !is_valid_snowflake(&policy.channel_to_affect) {
        return Err(HostError::InvalidArgument);
    }
    Ok(())
}
