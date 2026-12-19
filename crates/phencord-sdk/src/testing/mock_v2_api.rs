//! `HostApiV2` implementation for [`MockHostV2`].

#![forbid(unsafe_code)]

use crate::plugin_v2::HostApiV2;
use crate::testing::v2::MockHostV2;
use crate::types::HostError;
use crate::types_v2::{GrantV2, ToastKind, UrlConfirmPolicy};
use crate::types_v2_rest::{RestInterceptClass, RestRoute, StoreQuery, UploadFilenamePolicy};
use crate::types_v2_system::{
    AutoDndPolicy, ClientUiPolicyPatch, CustomIdlePolicy, CustomRpcSnapshot, LocalOverlayRequest,
    MediaCommand, MediaTrackSnapshot, MessageAlertPolicy, MusicRpcSnapshot, NavRoute,
    NavigateStatus, PresenceFilterPolicy, UserStatus,
};
use crate::types_v2_ui::{MenuKind, UiTarget};
use crate::types::Grant;

impl HostApiV2 for MockHostV2 {
    fn set_url_intercept_enabled(&mut self, enabled: bool) -> Result<(), HostError> {
        self.require_v2(GrantV2::OpenUrl, "set_url_intercept_enabled")?;
        self.url_intercept = enabled;
        Ok(())
    }
    fn set_url_confirm_policy(&mut self, policy: Option<&UrlConfirmPolicy>) -> Result<(), HostError> {
        self.require_v2(GrantV2::OpenUrl, "set_url_confirm_policy")?;
        self.url_confirm_policy = policy.cloned();
        Ok(())
    }
    fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
        self.require_v2(GrantV2::UiTapLayout, "set_ui_targets")?;
        self.ui_targets = targets.to_vec();
        Ok(())
    }
    fn set_ui_text_scopes(&mut self, scopes: &[UiTarget]) -> Result<(), HostError> {
        self.require_v2(GrantV2::UiTapText, "set_ui_text_scopes")?;
        self.ui_text_scopes = scopes.to_vec();
        Ok(())
    }
    fn notify_view(&mut self, view_id: u64) -> Result<(), HostError> {
        self.require_v2(GrantV2::UiTapLayout, "notify_view")?;
        self.notified_views.push(view_id);
        Ok(())
    }
    fn register_menu_contributor(&mut self, kinds: &[MenuKind]) -> Result<(), HostError> {
        self.require_v2(GrantV2::ContextMenus, "register_menu_contributor")?;
        self.menu_contributors = kinds.to_vec();
        Ok(())
    }
    fn unregister_menu_contributors(&mut self) -> Result<(), HostError> {
        self.require_v2(GrantV2::ContextMenus, "unregister_menu_contributors")?;
        self.menu_contributors.clear();
        Ok(())
    }
    fn publish_panel_snapshot(&mut self, panel_id: &str, json: &str) -> Result<(), HostError> {
        self.require_v2(GrantV2::SettingsPanelSnapshot, "publish_panel_snapshot")?;
        self.panel_snapshots.insert(panel_id.to_owned(), json.to_owned());
        Ok(())
    }
    fn clear_panel_snapshot(&mut self, panel_id: &str) -> Result<(), HostError> {
        self.require_v2(GrantV2::SettingsPanelSnapshot, "clear_panel_snapshot")?;
        self.panel_snapshots.remove(panel_id);
        Ok(())
    }
    fn request_composer_text(&mut self) -> Result<u64, HostError> {
        self.require_v2(GrantV2::ComposerRead, "request_composer_text")?;
        Ok(self.alloc_req_id())
    }
    fn composer_insert(&mut self, text: &str, focus: bool) -> Result<(), HostError> {
        self.require_v2(GrantV2::ComposerWrite, "composer_insert")?;
        self.composer_inserts.push((text.to_owned(), focus));
        Ok(())
    }
    fn composer_mention(&mut self, ch: &str, user: &str) -> Result<(), HostError> {
        self.require_v2(GrantV2::ComposerWrite, "composer_mention")?;
        self.composer_mentions.push((ch.to_owned(), user.to_owned()));
        Ok(())
    }
    fn set_picker_send_policy(&mut self, gif: bool, sticker: bool) -> Result<(), HostError> {
        self.require_v2(GrantV2::PickerSend, "set_picker_send_policy")?;
        self.picker_policy = (gif || sticker).then_some((gif, sticker));
        Ok(())
    }
    fn set_upload_filename_policy(&mut self, p: Option<&UploadFilenamePolicy>) -> Result<(), HostError> {
        self.require_v2(GrantV2::UploadFilename, "set_upload_filename_policy")?;
        self.upload_policy = p.cloned();
        Ok(())
    }
    fn set_upload_filename_callback(&mut self, enabled: bool) -> Result<(), HostError> {
        self.require_v2(GrantV2::UploadFilename, "set_upload_filename_callback")?;
        self.upload_callback = enabled;
        Ok(())
    }
    fn rest_send(&mut self, route: &RestRoute) -> Result<u64, HostError> {
        let need = match route {
            RestRoute::GetReactions(_) | RestRoute::GetAuthSessions | RestRoute::GetMessage(_) => {
                GrantV2::DiscordRestRead
            }
            RestRoute::PatchMessageEmbeds(_) | RestRoute::PatchGuildSettings(_) => {
                GrantV2::DiscordRestWrite
            }
        };
        self.require_v2(need, "rest_send")?;
        let id = self.alloc_req_id();
        self.rest_requests.push((id, route.clone()));
        Ok(id)
    }
    fn cancel_request(&mut self, req_id: u64) -> Result<(), HostError> {
        self.cancelled_requests.push(req_id);
        Ok(())
    }
    fn subscribe_rest_responses(&mut self, classes: &[RestInterceptClass]) -> Result<(), HostError> {
        self.require_v2(GrantV2::DiscordRestIntercept, "subscribe_rest_responses")?;
        self.rest_intercept_subs = classes.to_vec();
        Ok(())
    }
    fn is_valid_attachment_url(&mut self, url: &str) -> bool {
        url.starts_with("https://cdn.discordapp.com/")
            || url.starts_with("https://media.discordapp.net/")
    }
    fn fetch_attachment(&mut self, url: &str) -> Result<u64, HostError> {
        self.require_v2(GrantV2::AttachmentFetch, "fetch_attachment")?;
        let id = self.alloc_req_id();
        self.attachment_fetches.push((id, url.to_owned()));
        Ok(id)
    }
    fn store_read(&mut self, queries: &[StoreQuery]) -> Result<u64, HostError> {
        self.require_v2(GrantV2::DiscordStoreRead, "store_read")?;
        let id = self.alloc_req_id();
        self.store_reads.push((id, queries.to_vec()));
        Ok(id)
    }
    fn set_typing_suppression(&mut self, en: bool, excluded: &[String]) -> Result<(), HostError> {
        self.require_v2(GrantV2::TypingPolicy, "set_typing_suppression")?;
        self.typing_policy = (en || !excluded.is_empty()).then(|| (en, excluded.to_vec()));
        Ok(())
    }
    fn set_message_alert_mute(&mut self, p: Option<&MessageAlertPolicy>) -> Result<(), HostError> {
        self.require_v2(GrantV2::MessageAlertPolicy, "set_message_alert_mute")?;
        self.message_alert_policy = p.cloned();
        Ok(())
    }
    fn set_custom_idle_policy(
        &mut self,
        policy: Option<CustomIdlePolicy>,
    ) -> Result<(), HostError> {
        self.require_v2(GrantV2::PresenceControl, "set_custom_idle_policy")?;
        self.custom_idle_policy = policy;
        Ok(())
    }
    fn set_presence_filter(&mut self, p: Option<&PresenceFilterPolicy>) -> Result<(), HostError> {
        self.require_v2(GrantV2::PresenceControl, "set_presence_filter")?;
        self.presence_filter = p.cloned();
        Ok(())
    }
    fn set_auto_dnd_policy(&mut self, p: Option<&AutoDndPolicy>) -> Result<(), HostError> {
        self.require_v2(GrantV2::PresenceControl, "set_auto_dnd_policy")?;
        self.auto_dnd_policy = p.cloned();
        Ok(())
    }
    fn set_status(&mut self, status: UserStatus, ms: Option<u64>) -> Result<(), HostError> {
        self.require_v2(GrantV2::PresenceControl, "set_status")?;
        self.status_updates.push((status, ms));
        Ok(())
    }
    fn restore_status_on_disable(&mut self, status: Option<UserStatus>) -> Result<(), HostError> {
        self.require_v2(GrantV2::PresenceControl, "restore_status_on_disable")?;
        self.restore_status = status;
        Ok(())
    }
    fn request_presence_publish(&mut self) -> Result<(), HostError> {
        self.require_v2(GrantV2::PresenceControl, "request_presence_publish")?;
        self.presence_publishes += 1;
        Ok(())
    }
    fn own_rpc_app_ids(&mut self) -> Result<Vec<String>, HostError> {
        self.require_v2(GrantV2::PresenceControl, "own_rpc_app_ids")?;
        Ok(self.own_rpc_app_ids.clone())
    }
    fn set_client_ui_policy(&mut self, patch: &ClientUiPolicyPatch) -> Result<(), HostError> {
        self.require_v2(GrantV2::ClientUiPolicy, "set_client_ui_policy")?;
        self.client_ui_policies.insert(patch.key_name(), patch.clone());
        Ok(())
    }
    fn set_experiments_enabled(&mut self, en: bool) -> Result<(), HostError> {
        self.require_v2(GrantV2::ClientExperiments, "set_experiments_enabled")?;
        self.experiments_enabled = en;
        Ok(())
    }
    fn set_input_policy(&mut self, f1: Option<bool>, mid: Option<bool>) -> Result<(), HostError> {
        self.require_v2(GrantV2::InputPolicy, "set_input_policy")?;
        if let Some(v) = f1 {
            self.input_policy.0 = Some(v);
        }
        if let Some(v) = mid {
            self.input_policy.1 = Some(v);
        }
        Ok(())
    }
    fn set_system_badge_suppressed(&mut self, sup: bool) -> Result<(), HostError> {
        self.require_v2(GrantV2::SystemBadge, "set_system_badge_suppressed")?;
        self.system_badge_suppressed = sup;
        Ok(())
    }
    fn show_typed_toast(&mut self, body: &str, kind: ToastKind) -> Result<(), HostError> {
        if !self.v1.grants.contains(&Grant::Notifications) {
            self.permission_denials_v2.push("show_typed_toast".to_owned());
            return Err(HostError::PermissionDenied);
        }
        self.typed_toasts.push((body.to_owned(), kind));
        Ok(())
    }
    fn copy_text(&mut self, text: &str) -> Result<bool, HostError> {
        self.require_v2(GrantV2::ClipboardWrite, "copy_text")?;
        self.clipboard_writes.push(text.to_owned());
        Ok(true)
    }
    fn navigate(&mut self, route: &NavRoute) -> Result<NavigateStatus, HostError> {
        self.require_v2(GrantV2::Navigation, "navigate")?;
        self.navigations.push(route.clone());
        Ok(NavigateStatus::Navigated)
    }
    fn request_visible_channel(&mut self) -> Result<u64, HostError> {
        self.require_v2(GrantV2::Navigation, "request_visible_channel")?;
        Ok(self.alloc_req_id())
    }
    fn local_utc_offset_at(&mut self, _unix_secs: i64) -> Result<Option<i32>, HostError> {
        self.require_v2(GrantV2::LocalTimezone, "local_utc_offset_at")?;
        Ok(self.local_utc_offset_secs)
    }
    fn set_timer(&mut self, ms: u64, rep: bool) -> Result<u64, HostError> {
        self.require_v2(GrantV2::Timers, "set_timer")?;
        let id = self.alloc_timer_id();
        self.active_timers.insert(id, (ms, rep));
        Ok(id)
    }
    fn cancel_timer(&mut self, id: u64) -> Result<(), HostError> {
        self.require_v2(GrantV2::Timers, "cancel_timer")?;
        self.active_timers.remove(&id);
        self.cancelled_timers.push(id);
        Ok(())
    }
    fn get_media_snapshot(&mut self) -> Result<Option<MediaTrackSnapshot>, HostError> {
        self.require_v2(GrantV2::MediaControl, "get_media_snapshot")?;
        Ok(self.media_snapshot.clone())
    }
    fn request_media_refresh(&mut self) -> Result<(), HostError> {
        self.require_v2(GrantV2::MediaControl, "request_media_refresh")?;
        self.media_refreshes += 1;
        Ok(())
    }
    fn send_media_command(&mut self, cmd: MediaCommand) -> Result<(), HostError> {
        self.require_v2(GrantV2::MediaControl, "send_media_command")?;
        self.media_commands.push(cmd);
        Ok(())
    }
    fn update_custom_rpc(&mut self, s: Option<&CustomRpcSnapshot>) -> Result<(), HostError> {
        self.require_v2(GrantV2::RpcIpc, "update_custom_rpc")?;
        self.custom_rpc = s.cloned();
        Ok(())
    }
    fn update_music_rpc(&mut self, s: Option<&MusicRpcSnapshot>) -> Result<(), HostError> {
        self.require_v2(GrantV2::RpcIpc, "update_music_rpc")?;
        self.music_rpc = s.cloned();
        Ok(())
    }
    fn validate_listenbrainz_base(&mut self, url: &str) -> Result<Option<String>, HostError> {
        self.require_v2(GrantV2::RpcIpc, "validate_listenbrainz_base")?;
        let t = url.trim();
        if t.is_empty() {
            Ok(None)
        } else if t.starts_with("https://") {
            Ok(Some(t.trim_end_matches('/').to_owned()))
        } else {
            Err(HostError::InvalidArgument)
        }
    }
    fn send_local_overlay_notification(&mut self, r: &LocalOverlayRequest) -> Result<(), HostError> {
        self.require_v2(GrantV2::LocalNotifier, "send_local_overlay_notification")?;
        self.overlay_notifications.push(r.clone());
        Ok(())
    }
}
