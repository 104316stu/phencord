//! Lock-free-when-empty hot-path query functions reading `v2_policy_state`.
//!
//! Several getters are consumed by Stage 0C-2 UI/action hooks and upcoming
//! `plugins/wasm/*` integrations.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   sync::{
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
   },
};

static ACTIVE_GATEWAY_EVENTS_MASK: AtomicU64 = AtomicU64::new(0);
/// An activity was held back for a plugin that did not run yet.
static ACTIVITY_HELD_BACK: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
use phencord_sdk::types_v2_system::{
   CustomRpcSnapshot,
   MusicRpcSnapshot,
};
use phencord_sdk::{
   types_v2::GrantV2,
   types_v2_system::{
      ClientUiPolicyPatch,
      MessageAlertPolicy,
      SearchQueryPolicy,
      ShowAllButtonsConfig,
      SuperReactionConfig,
      UserStatus,
   },
};
use phencord_wasm_host::security_v2::{
   MAX_URL_BYTES,
   is_public_hostname,
   parse_safe_url,
};

use super::{
   super::registry::awaits_plugin_with,
   AUTO_DND_ACTIVE,
   CUSTOM_IDLE_ACTIVE,
   EXPERIMENTS_ACTIVE,
   INPUT_NO_F1,
   INPUT_NO_MIDDLE_CLICK,
   MESSAGE_ALERT_ACTIVE,
   PRESENCE_FILTER_ACTIVE,
   STORE,
   SYSTEM_BADGE_SUPPRESSED,
   TYPING_POLICY_ACTIVE,
   UI_BIT_ALWAYS_EXPAND_ROLES,
   UI_BIT_LOADING_QUOTE,
   UI_BIT_MOTION_FADE,
   UI_BIT_NO_MASKED_URL_PASTE,
   UI_BIT_NO_MOSAIC,
   UI_BIT_NO_UNBLOCK_TO_JUMP,
   UI_BIT_QUICK_REACTION_COUNT,
   UI_BIT_SEARCH_QUERY,
   UI_BIT_SHOW_ALL_BUTTONS,
   UI_BIT_SUPER_REACTION,
   UI_BIT_TYPING_ANIMATION,
   UI_POLICY_BITS,
   URL_CONFIRM_POLICY_ACTIVE,
   URL_INTERCEPT_ACTIVE,
};

const fn user_status_to_code(status: UserStatus) -> u8 {
   match status {
      UserStatus::Online => 0,
      UserStatus::Idle => 1,
      UserStatus::Dnd => 2,
      UserStatus::Invisible => 3,
   }
}

const fn code_to_user_status(code: u8) -> Option<UserStatus> {
   match code {
      0 => Some(UserStatus::Online),
      1 => Some(UserStatus::Idle),
      2 => Some(UserStatus::Dnd),
      3 => Some(UserStatus::Invisible),
      _ => None,
   }
}

#[inline]
pub(crate) fn is_url_intercept_active() -> bool {
   URL_INTERCEPT_ACTIVE.load(Ordering::Acquire)
}

/// Returns `true` when an active `url-confirm-policy` explicitly skips link
/// confirmation for `raw_url`. Never bypasses blocked schemes or private IPs.
pub(crate) fn should_skip_url_confirm(raw_url: &str) -> bool {
   if !URL_CONFIRM_POLICY_ACTIVE.load(Ordering::Acquire) {
      return false;
   }
   let Ok(parsed) = parse_safe_url(raw_url, MAX_URL_BYTES) else {
      return false;
   };
   if parsed.scheme != "https" || parsed.has_userinfo {
      return false;
   }
   let Some(host) = parsed.host.filter(|h| is_public_hostname(h)) else {
      return false;
   };
   let lower_host = host.to_ascii_lowercase();
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   st.url_confirm_policies
      .values()
      .any(|p| p.trust_all_public_https || p.trusted_domains.iter().any(|d| d == &lower_host))
}

/// Also `true` until a plugin that may hide typing runs.
#[inline]
pub(crate) fn should_suppress_typing(channel_id: &str, guild_id: Option<&str>) -> bool {
   if awaits_plugin_with(GrantV2::TypingPolicy) {
      return true;
   }
   if !TYPING_POLICY_ACTIVE.load(Ordering::Acquire) {
      return false;
   }
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   st.typing_policies.values().any(|p| {
      p.enabled
         && !p.excluded_channels.contains(channel_id)
         && !guild_id.is_some_and(|g| p.excluded_channels.contains(g))
   })
}

#[inline]
pub(crate) fn is_message_alert_active() -> bool {
   MESSAGE_ALERT_ACTIVE.load(Ordering::Acquire)
}

/// Returns `true` when a WASM plugin explicitly mutes message alerts for
/// `channel_id`. Global policies (`channel_to_affect == ""`) defer per-message
/// mute decisions to `on_voice_event(SoundPlay)`.
#[inline]
pub(crate) fn should_mute_message_alert(channel_id: u64) -> bool {
   if !MESSAGE_ALERT_ACTIVE.load(Ordering::Acquire) {
      return false;
   }
   let ch = channel_id.to_string();
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   st.message_alert_policies
      .values()
      .any(|p| p.enabled && !p.channel_to_affect.is_empty() && p.channel_to_affect == ch)
}

pub(crate) fn message_alert_policy_for(channel_id: u64) -> Option<MessageAlertPolicy> {
   if !MESSAGE_ALERT_ACTIVE.load(Ordering::Acquire) {
      return None;
   }
   let ch = channel_id.to_string();
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   st.message_alert_policies
      .values()
      .find(|p| p.enabled && p.channel_to_affect == ch)
      .or_else(|| {
         st.message_alert_policies
            .values()
            .find(|p| p.enabled && p.channel_to_affect.is_empty())
      })
      .cloned()
}

/// Also `true` until a plugin that may hide activities runs. Discord sends its
/// presence again after that, see [`publish_held_back_activity`].
pub(crate) fn should_filter_outbound_activity(kind: u8, name: &str, app_id: Option<u64>) -> bool {
   // Custom Status is not an activity to hide.
   if kind != 4 && awaits_plugin_with(GrantV2::PresenceControl) {
      ACTIVITY_HELD_BACK.store(true, Ordering::SeqCst);
      // Unless the plugin came just now and nobody would look at the mark.
      if awaits_plugin_with(GrantV2::PresenceControl) {
         return true;
      }
   }
   if !PRESENCE_FILTER_ACTIVE.load(Ordering::Acquire) {
      return false;
   }
   let lower_name = name.trim().to_ascii_lowercase();
   let id_str = app_id.map(|id| id.to_string());
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   st.presence_filters.values().any(|p| {
      if (p.hide_all_games && kind == 0)
         || (p.ignore_playing && kind == 0)
         || (p.ignore_streaming && kind == 1)
         || (p.ignore_listening && kind == 2)
         || (p.ignore_watching && kind == 3)
         || (p.ignore_competing && kind == 5)
      {
         return true;
      }
      if kind == 4 || (p.ignored_app_ids.is_empty() && p.ignored_names.is_empty()) {
         return false;
      }
      let match_id = id_str
         .as_deref()
         .is_some_and(|id| p.ignored_app_ids.iter().any(|entry| entry == id));
      let match_name = !lower_name.is_empty()
         && p
            .ignored_names
            .iter()
            .any(|entry| entry.eq_ignore_ascii_case(&lower_name));
      let listed = match_id || match_name;
      if p.whitelist_mode { !listed } else { listed }
   })
}

/// Has Discord send the activities that waited for a plugin.
pub(in crate::wasm_bridge) fn publish_held_back_activity() {
   if ACTIVITY_HELD_BACK.swap(false, Ordering::SeqCst) {
      crate::plugin_bus::request_presence_publish();
   }
}

pub(crate) fn auto_dnd_status_override(has_playing_game: bool, current_status: u8) -> Option<u8> {
   if !AUTO_DND_ACTIVE.load(Ordering::Acquire) || !has_playing_game {
      return None;
   }
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   let policy = st.auto_dnd_policies.values().find(|p| p.enabled)?;
   if policy.exclude_invisible && (current_status == 3 || current_status == 4) {
      return None;
   }
   Some(user_status_to_code(policy.target_status))
}

pub(crate) fn auto_dnd_on_presence_game(
   has_playing_game: bool,
   raw_status_code: u8,
) -> Option<UserStatus> {
   if !AUTO_DND_ACTIVE.load(Ordering::Acquire) {
      return None;
   }
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   let policy = st.auto_dnd_policies.values().find(|p| p.enabled)?.clone();
   if has_playing_game && !st.auto_dnd_runtime.playing {
      st.auto_dnd_runtime.playing = true;
      let target_code = user_status_to_code(policy.target_status);
      if (policy.exclude_invisible && (raw_status_code == 3 || raw_status_code == 4))
         || raw_status_code == target_code
      {
         st.auto_dnd_runtime.saved_status = None;
         None
      } else {
         st.auto_dnd_runtime.saved_status = Some(raw_status_code);
         Some(policy.target_status)
      }
   } else if !has_playing_game && st.auto_dnd_runtime.playing {
      st.auto_dnd_runtime.playing = false;
      st.auto_dnd_runtime
         .saved_status
         .take()
         .and_then(code_to_user_status)
   } else {
      None
   }
}

/// Returns `Some(None)` when auto-idle is disabled, `Some(Some(ms))` for a
/// custom timeout, or `None` when no WASM plugin owns idle policy.
#[inline]
pub(crate) fn active_custom_idle_timeout_ms() -> Option<Option<u64>> {
   if !CUSTOM_IDLE_ACTIVE.load(Ordering::Acquire) {
      return None;
   }
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   if st
      .custom_idle_policies
      .iter()
      .any(|(_, p)| p.disable_auto_idle)
   {
      return Some(None);
   }
   st.custom_idle_policies
      .last()
      .map(|(_, p)| Some(p.timeout_ms))
}

#[inline]
pub(crate) fn is_no_mosaic_active() -> bool {
   (UI_POLICY_BITS.load(Ordering::Acquire) & UI_BIT_NO_MOSAIC) != 0
}
#[inline]
pub(crate) fn is_motion_fade_disabled() -> bool {
   (UI_POLICY_BITS.load(Ordering::Acquire) & UI_BIT_MOTION_FADE) != 0
}
#[inline]
pub(crate) fn is_no_unblock_to_jump_active() -> bool {
   (UI_POLICY_BITS.load(Ordering::Acquire) & UI_BIT_NO_UNBLOCK_TO_JUMP) != 0
}
#[inline]
pub(crate) fn is_no_masked_url_paste_active() -> bool {
   (UI_POLICY_BITS.load(Ordering::Acquire) & UI_BIT_NO_MASKED_URL_PASTE) != 0
}
#[inline]
pub(crate) fn is_typing_animation_disabled() -> bool {
   (UI_POLICY_BITS.load(Ordering::Acquire) & UI_BIT_TYPING_ANIMATION) != 0
}
#[inline]
pub(crate) fn is_always_expand_roles_active() -> bool {
   (UI_POLICY_BITS.load(Ordering::Acquire) & UI_BIT_ALWAYS_EXPAND_ROLES) != 0
}

pub(crate) fn show_all_message_buttons_policy() -> Option<ShowAllButtonsConfig> {
   if (UI_POLICY_BITS.load(Ordering::Acquire) & UI_BIT_SHOW_ALL_BUTTONS) == 0 {
      return None;
   }
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   match st.find_ui_patch("show-all-message-buttons") {
      Some(ClientUiPolicyPatch::ShowAllMessageButtons(cfg)) => cfg.clone(),
      _ => None,
   }
}

pub(crate) fn active_loading_quote_static() -> Option<&'static str> {
   if (UI_POLICY_BITS.load(Ordering::Acquire) & UI_BIT_LOADING_QUOTE) == 0 {
      return None;
   }
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   let quote = match st.find_ui_patch("loading-quote") {
      Some(ClientUiPolicyPatch::LoadingQuote(Some(q))) => q.clone(),
      _ => return None,
   };
   st.intern_quote(&quote)
}

pub(crate) fn search_query_policy() -> Option<SearchQueryPolicy> {
   if (UI_POLICY_BITS.load(Ordering::Acquire) & UI_BIT_SEARCH_QUERY) == 0 {
      return None;
   }
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   match st.find_ui_patch("search-query-policy") {
      Some(ClientUiPolicyPatch::SearchQueryPolicy(cfg)) => cfg.clone(),
      _ => None,
   }
}

pub(crate) fn quick_reaction_count() -> Option<u32> {
   if (UI_POLICY_BITS.load(Ordering::Acquire) & UI_BIT_QUICK_REACTION_COUNT) == 0 {
      return None;
   }
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   match st.find_ui_patch("quick-reaction-count") {
      Some(ClientUiPolicyPatch::QuickReactionCount(count)) => *count,
      _ => None,
   }
}

pub(crate) fn super_reaction_policy() -> Option<SuperReactionConfig> {
   if (UI_POLICY_BITS.load(Ordering::Acquire) & UI_BIT_SUPER_REACTION) == 0 {
      return None;
   }
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   match st.find_ui_patch("super-reaction-policy") {
      Some(ClientUiPolicyPatch::SuperReactionPolicy(cfg)) => cfg.clone(),
      _ => None,
   }
}

#[inline]
pub(crate) fn is_experiments_enabled() -> bool {
   EXPERIMENTS_ACTIVE.load(Ordering::Acquire)
}
#[inline]
pub(crate) fn is_no_f1_active() -> bool {
   INPUT_NO_F1.load(Ordering::Acquire)
}
#[inline]
pub(crate) fn is_no_middle_click_paste_active() -> bool {
   INPUT_NO_MIDDLE_CLICK.load(Ordering::Acquire)
}
/// Also `true` until a plugin that may hide the badge runs.
#[inline]
pub(crate) fn should_suppress_system_badge() -> bool {
   SYSTEM_BADGE_SUPPRESSED.load(Ordering::Acquire) || awaits_plugin_with(GrantV2::SystemBadge)
}

pub(crate) fn get_panel_snapshot(plugin_id: &str, panel_id: &str) -> Option<String> {
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   st.panel_snapshots.get(plugin_id)?.get(panel_id).cloned()
}

pub(crate) fn all_panel_snapshots() -> BTreeMap<(String, String), String> {
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   let mut out = BTreeMap::new();
   for (pid, panels) in &st.panel_snapshots {
      for (panel_id, json) in panels {
         out.insert((pid.clone(), panel_id.clone()), json.clone());
      }
   }
   out
}

#[cfg(test)]
pub(crate) fn rpc_snapshots_for_tests() -> (Option<CustomRpcSnapshot>, Option<MusicRpcSnapshot>) {
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   (
      st.custom_rpc_snapshots.last().map(|(_, s)| s.clone()),
      st.music_rpc_snapshots.last().map(|(_, s)| s.clone()),
   )
}

/// Maps an allowlisted Gateway dispatch name (`ALLOWED_GATEWAY_EVENTS`) to a
/// unique bit in `ACTIVE_GATEWAY_EVENTS_MASK`.
pub(crate) fn gateway_event_bit(event: &str) -> Option<u64> {
   let idx: u32 = match event {
      "READY" => 0,
      "READY_SUPPLEMENTAL" => 1,
      "GUILD_CREATE" => 2,
      "GUILD_UPDATE" => 3,
      "GUILD_DELETE" => 4,
      "GUILD_MEMBER_UPDATE" => 5,
      "GUILD_MEMBER_LIST_UPDATE" => 6,
      "GUILD_ROLE_CREATE" => 7,
      "GUILD_ROLE_UPDATE" => 8,
      "GUILD_ROLE_DELETE" => 9,
      "CHANNEL_CREATE" => 10,
      "CHANNEL_UPDATE" => 11,
      "CHANNEL_DELETE" => 12,
      "CALL_CREATE" => 13,
      "CALL_UPDATE" => 14,
      "CALL_DELETE" => 15,
      "VOICE_STATE_UPDATE" => 16,
      "VOICE_STATE_UPDATE_BATCH" => 17,
      "STREAM_CREATE" => 18,
      "STREAM_DELETE" => 19,
      "PRESENCE_UPDATE" => 20,
      "MESSAGE_CREATE" => 21,
      "MESSAGE_UPDATE" => 22,
      "MESSAGE_DELETE" => 23,
      "MESSAGE_REACTION_ADD" => 24,
      "MESSAGE_REACTION_REMOVE" => 25,
      "MESSAGE_REACTION_REMOVE_ALL" => 26,
      "MESSAGE_REACTION_REMOVE_EMOJI" => 27,
      "RELATIONSHIP_ADD" => 28,
      "RELATIONSHIP_REMOVE" => 29,
      "RELATIONSHIP_UPDATE" => 30,
      "USER_SETTINGS_PROTO_UPDATE" => 31,
      "SESSIONS_REPLACE" => 32,
      "TYPING_START" => 33,
      "GUILD_MEMBER_ADD" => 34,
      "USER_UPDATE" => 35,
      "PHENCORD_MESSAGE_PAGE" => 36,
      _ => return None,
   };
   Some(1u64 << idx)
}

pub(in crate::wasm_bridge) fn compute_gateway_events_mask(events: &BTreeSet<String>) -> u64 {
   events
      .iter()
      .filter_map(|e| gateway_event_bit(e))
      .fold(0u64, |acc, bit| acc | bit)
}

pub(in crate::wasm_bridge) fn set_active_gateway_events_mask(mask: u64) {
   ACTIVE_GATEWAY_EVENTS_MASK.store(mask, Ordering::Release);
}

/// Fast lock-free check whether any active WASM v0.2 plugin subscribed to
/// `event` in `manifest-v2.gateway-events`.
#[inline]
pub(crate) fn is_gateway_event_observed(event: &str) -> bool {
   let mask = ACTIVE_GATEWAY_EVENTS_MASK.load(Ordering::Acquire);
   mask != 0 && gateway_event_bit(event).is_some_and(|bit| (mask & bit) != 0)
}
