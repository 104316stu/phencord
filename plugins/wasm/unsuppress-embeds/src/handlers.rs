//! Async REST, store permission, and visible-channel handlers for `UnsuppressEmbeds`.

#![forbid(unsafe_code)]

use phencord_sdk::{
    CxV2, HostError, NoSettings, PatchMessageEmbedsRoute, RestResponse, RestRoute, StoreQuery,
    StoreSnapshotEntry, ToastKind,
};

use crate::state::{
    evaluate_guild_perms, is_snowflake, ChannelPerm, ChannelSnap, PendingEmbedPatch,
    PendingStoreReq, MAX_PENDING_REQS, MSG_FLAG_SUPPRESS_EMBEDS,
};
use crate::UnsuppressEmbeds;

pub(crate) enum PermReqOutcome {
    Started,
    PermanentlyUnavailable,
    RetryLater,
}

impl UnsuppressEmbeds {
    pub(crate) fn request_channel_perm(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        ch_id: u64,
    ) -> PermReqOutcome {
        if self.cache.pending_store.len() >= MAX_PENDING_REQS {
            return PermReqOutcome::RetryLater;
        }
        let me = match cx.gateway().current_user_id() {
            Ok(Some(s)) => match s.parse::<u64>().ok().filter(|&n| n != 0) {
                Some(id) => id,
                None => return PermReqOutcome::RetryLater,
            },
            Ok(None) => return PermReqOutcome::RetryLater,
            Err(HostError::Unavailable) => return PermReqOutcome::PermanentlyUnavailable,
            Err(_) => return PermReqOutcome::RetryLater,
        };
        let req_id = match cx
            .rest()
            .store_read(&[StoreQuery::Channel(ch_id.to_string())])
        {
            Ok(id) => id,
            Err(HostError::Unavailable) => return PermReqOutcome::PermanentlyUnavailable,
            Err(_) => return PermReqOutcome::RetryLater,
        };
        self.cache.set_channel_perm(ch_id, ChannelPerm::Pending);
        self.cache.pending_store.insert(
            req_id,
            PendingStoreReq::Channel {
                generation: self.cache.generation,
                channel_id: ch_id,
                me,
            },
        );
        PermReqOutcome::Started
    }

    pub(crate) fn dispatch_toggle_patch(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        channel_id: &str,
        msg_id: u64,
        new_flags: u64,
        was_suppressed: bool,
    ) {
        let msg_id_str = msg_id.to_string();
        if !is_snowflake(channel_id) || !is_snowflake(&msg_id_str) {
            let _ = cx
                .system()
                .show_typed_toast("Could not resolve message channel", ToastKind::Failure);
            return;
        }
        if self.cache.pending_rest.values().any(|p| p.msg_id == msg_id) {
            return;
        }
        if self.cache.pending_rest.len() >= MAX_PENDING_REQS {
            let _ = cx
                .system()
                .show_typed_toast("Could not toggle embeds right now", ToastKind::Failure);
            return;
        }
        let route = RestRoute::PatchMessageEmbeds(PatchMessageEmbedsRoute {
            channel_id: channel_id.to_owned(),
            message_id: msg_id_str,
            suppress_embeds: (new_flags & MSG_FLAG_SUPPRESS_EMBEDS) != 0,
        });
        match cx.rest().rest_send(&route) {
            Ok(req_id) => {
                self.cache.pending_rest.insert(
                    req_id,
                    PendingEmbedPatch {
                        msg_id,
                        channel_id: channel_id.to_owned(),
                        new_flags,
                        was_suppressed,
                    },
                );
            }
            Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Could not toggle embeds right now", ToastKind::Failure);
            }
        }
    }

    pub(crate) fn handle_rest_response(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        let Some(pending) = self.cache.pending_rest.remove(&req_id) else {
            return;
        };
        match res {
            Ok(resp) if (200..300).contains(&resp.status_code) => {
                self.cache.update_channel_and_flags(
                    pending.msg_id,
                    &pending.channel_id,
                    pending.new_flags,
                );
                let _ = cx.ui().request_refresh();
                let msg = if pending.was_suppressed {
                    "Unsuppressed embeds"
                } else {
                    "Suppressed embeds"
                };
                let _ = cx.system().show_typed_toast(msg, ToastKind::Success);
            }
            _ => {
                let msg = if pending.was_suppressed {
                    "Failed to unsuppress embeds"
                } else {
                    "Failed to suppress embeds"
                };
                let _ = cx.system().show_typed_toast(msg, ToastKind::Failure);
            }
        }
    }

    pub(crate) fn handle_store_response(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        req_id: u64,
        res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
        let Some(pending) = self.cache.pending_store.remove(&req_id) else {
            return;
        };
        match pending {
            PendingStoreReq::Channel {
                generation,
                channel_id,
                me,
            } => {
                if self.cache.generation != generation {
                    return;
                }
                if let Err(err) = res {
                    if matches!(err, HostError::Unavailable) {
                        self.cache
                            .set_channel_perm(channel_id, ChannelPerm::Unavailable);
                        let _ = cx.ui().request_refresh();
                    } else {
                        self.cache.remove_channel_perm(channel_id);
                        self.cache.defer_perm_retry(channel_id);
                    }
                    return;
                }
                let ch_json = res
                    .ok()
                    .and_then(|list| list.iter().find(|e| e.query_index == 0 && e.found))
                    .and_then(|e| e.snapshot_json.as_deref());
                let Some(ch) = ch_json.and_then(|s| serde_json::from_str::<ChannelSnap>(s).ok())
                else {
                    self.cache
                        .set_channel_perm(channel_id, ChannelPerm::Unavailable);
                    let _ = cx.ui().request_refresh();
                    return;
                };
                let Some(guild_id) = ch
                    .guild_id
                    .as_deref()
                    .and_then(|s| s.parse::<u64>().ok())
                    .filter(|&n| n != 0)
                else {
                    self.cache.set_channel_perm(channel_id, ChannelPerm::Denied);
                    let _ = cx.ui().request_refresh();
                    return;
                };
                let gid = guild_id.to_string();
                let queries = [
                    StoreQuery::Guild(gid.clone()),
                    StoreQuery::GuildRoles(gid.clone()),
                    StoreQuery::Member(gid, me.to_string()),
                ];
                match cx.rest().store_read(&queries) {
                    Ok(next_req) => {
                        self.cache.pending_store.insert(
                            next_req,
                            PendingStoreReq::GuildPerms {
                                generation,
                                channel_id,
                                guild_id,
                                me,
                            },
                        );
                    }
                    Err(HostError::Unavailable) => {
                        self.cache
                            .set_channel_perm(channel_id, ChannelPerm::Unavailable);
                        let _ = cx.ui().request_refresh();
                    }
                    Err(_) => {
                        self.cache.remove_channel_perm(channel_id);
                        self.cache.defer_perm_retry(channel_id);
                    }
                }
            }
            PendingStoreReq::GuildPerms {
                generation,
                channel_id,
                guild_id,
                me,
            } => {
                if self.cache.generation != generation {
                    return;
                }
                if let Err(err) = res {
                    if matches!(err, HostError::Unavailable) {
                        self.cache
                            .set_channel_perm(channel_id, ChannelPerm::Unavailable);
                        let _ = cx.ui().request_refresh();
                    } else {
                        self.cache.remove_channel_perm(channel_id);
                        self.cache.defer_perm_retry(channel_id);
                    }
                    return;
                }
                let perm = match res.ok().and_then(|e| evaluate_guild_perms(e, guild_id, me)) {
                    Some(true) => ChannelPerm::Allowed,
                    Some(false) => ChannelPerm::Denied,
                    None => ChannelPerm::Unavailable,
                };
                self.cache.set_channel_perm(channel_id, perm);
                let _ = cx.ui().request_refresh();
            }
        }
    }

    pub(crate) fn handle_visible_channel(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        req_id: u64,
        channel_id: Option<&str>,
    ) {
        let Some(pending) = self.cache.pending_channel.remove(&req_id) else {
            return;
        };
        if let Some(cid) = channel_id.filter(|s| is_snowflake(s)) {
            self.dispatch_toggle_patch(
                cx,
                cid,
                pending.msg_id,
                pending.new_flags,
                pending.was_suppressed,
            );
        } else {
            let _ = cx
                .system()
                .show_typed_toast("Could not resolve message channel", ToastKind::Failure);
        }
    }
}
