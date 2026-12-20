//! WASM `@0.2.0` port of `petpet` (`petpet`) with pure-Rust PNG decoding and GIF89a encoding.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod command;
mod gateway;
pub mod gif_encode;
pub mod image_decode;
mod inflate;
pub mod sprite;

use std::collections::{HashMap, VecDeque};

pub use command::{
    build_avatar_url, is_valid_discord_cdn_url, parse_petpet_command, validate_snowflake,
    PetpetRequest,
};
use command::{is_valid_avatar_hash, may_contain_command};
use gateway::{AvatarUser, GuildCreatePayload, ReadyPayload, MAX_AVATAR_CACHE};
pub use gif_encode::{
    build_global_palette, clamp_resolution, delay_ms_to_cs, encode_animated_gif,
    generate_petpet_gif, quantize_rgba, GeneratedGif, DEFAULT_DELAY_MS, DEFAULT_RESOLUTION,
    MAX_DELAY_MS, MAX_GIF_BYTES, MAX_RESOLUTION, MIN_DELAY_MS, MIN_RESOLUTION, TRANSPARENT_INDEX,
};
pub use image_decode::{decode_png, DecodedImage, MAX_IDAT_BYTES, MAX_SOURCE_DIM};
use phencord_sdk::{
    deserialize_opt_id, AttachmentPayload, BoundedCache, Cx, CxV2, GatewayEvent, HostError,
    NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, StoreQuery,
    StoreSnapshotEntry, ToastKind, Verdict,
};
use serde::{Deserialize, Serialize};
pub use sprite::{build_hand_sprite, render_petpet_frames, FRAME_COUNT};

const MAX_PENDING_REQUESTS: usize = 4;
const STORE_KEY_LAST_GIF: &str = "last_gif";

pub(crate) fn download_filename(fallback_user_id: Option<&str>) -> String {
    match fallback_user_id.and_then(validate_snowflake) {
        Some(uid) => format!("petpet-{uid}.gif"),
        None => "petpet.gif".to_owned(),
    }
}

#[derive(Clone, Debug)]
struct PendingJob {
    target: String,
    channel_id: Option<String>,
    delay_ms: u32,
    resolution: u16,
    fallback_user_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct LastGifMeta {
    target: String,
    width: u16,
    height: u16,
    delay_cs: u16,
    frame_count: u8,
    byte_len: usize,
    checksum: u64,
}

#[derive(Debug, Default, Deserialize)]
struct OutgoingCommandPayload {
    #[serde(default)]
    content: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    channel_id: Option<String>,
}

#[phencord_sdk::plugin_v2(
    id = "petpet",
    name = "petpet",
    description = "Adds a /petpet slash command to create headpet gifs from any image",
    authors = ["aerosstube"],
    tags = ["Fun", "Commands"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, OutgoingMessage, Notifications, LocalStore],
    needs_v2 = [DiscordStoreRead, AttachmentFetch, DownloadsWrite],
    gateway_events = ["READY", "GUILD_CREATE"],
    hooks = [GatewayEvent, OutgoingMessage, AsyncCallbacks],
)]
#[derive(Debug)]
pub struct Petpet {
    enabled: bool,
    avatars: BoundedCache<String>,
    pending_store: HashMap<u64, PendingJob>,
    pending_store_order: VecDeque<u64>,
    pending_fetch: HashMap<u64, PendingJob>,
    pending_fetch_order: VecDeque<u64>,
    last_gif: Option<GeneratedGif>,
}

impl Default for Petpet {
    fn default() -> Self {
        Self {
            enabled: false,
            avatars: BoundedCache::new(MAX_AVATAR_CACHE),
            pending_store: HashMap::new(),
            pending_store_order: VecDeque::new(),
            pending_fetch: HashMap::new(),
            pending_fetch_order: VecDeque::new(),
            last_gif: None,
        }
    }
}

impl Petpet {
    pub fn avatar_cache_len(&self) -> usize {
        self.avatars.len()
    }

    pub fn last_generated_gif(&self) -> Option<&GeneratedGif> {
        self.last_gif.as_ref()
    }

    fn cache_avatar_user(&mut self, user: &AvatarUser) {
        if let (Some(id), Some(hash)) = (user.id.as_deref(), user.avatar.as_deref()) {
            if let Some(valid_id) = validate_snowflake(id) {
                if is_valid_avatar_hash(hash) {
                    self.avatars.insert(valid_id.to_owned(), hash.to_owned());
                }
            }
        }
    }

    fn notify(cx: &mut CxV2<'_, NoSettings>, channel_id: Option<&str>, msg: &str, kind: ToastKind) {
        let _ = cx.system().show_typed_toast(msg, kind);
        if let Some(cid) = channel_id {
            let _ = cx.messages().emit_local_notice(cid, msg);
        }
    }

    fn enqueue_fetch(&mut self, cx: &mut CxV2<'_, NoSettings>, url: &str, job: PendingJob) {
        if !is_valid_discord_cdn_url(url) || !cx.rest().is_valid_attachment_url(url) {
            Self::notify(
                cx,
                job.channel_id.as_deref(),
                "Invalid or unsupported Discord CDN image URL",
                ToastKind::Failure,
            );
            return;
        }
        match cx.rest().fetch_attachment(url) {
            Ok(req_id) => {
                while self.pending_fetch.len() >= MAX_PENDING_REQUESTS {
                    let Some(old) = self.pending_fetch_order.pop_front() else {
                        break;
                    };
                    if self.pending_fetch.remove(&old).is_some() {
                        let _ = cx.rest().cancel_request(old);
                    }
                }
                self.pending_fetch_order.push_back(req_id);
                self.pending_fetch.insert(req_id, job);
            }
            Err(_) => {
                Self::notify(
                    cx,
                    job.channel_id.as_deref(),
                    "Could not fetch image right now",
                    ToastKind::Failure,
                );
            }
        }
    }

    fn enqueue_store_lookup(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        user_id: String,
        job: PendingJob,
    ) {
        match cx.rest().store_read(&[StoreQuery::User(user_id.clone())]) {
            Ok(req_id) => {
                while self.pending_store.len() >= MAX_PENDING_REQUESTS {
                    let Some(old) = self.pending_store_order.pop_front() else {
                        break;
                    };
                    if self.pending_store.remove(&old).is_some() {
                        let _ = cx.rest().cancel_request(old);
                    }
                }
                self.pending_store_order.push_back(req_id);
                self.pending_store.insert(req_id, job);
            }
            Err(_) => {
                let cached_hash = self.avatars.get(&user_id).map(String::as_str);
                if let Some(url) = build_avatar_url(&user_id, cached_hash) {
                    self.enqueue_fetch(cx, &url, job);
                } else {
                    Self::notify(
                        cx,
                        job.channel_id.as_deref(),
                        "Could not resolve user avatar",
                        ToastKind::Failure,
                    );
                }
            }
        }
    }
}

impl Plugin for Petpet {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        Petpet::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for Petpet {
    fn manifest_v2() -> PluginManifestV2 {
        Petpet::manifest_v2()
    }

    fn enable_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.avatars.clear();
        for req_id in self.pending_store_order.drain(..) {
            let _ = cx.rest().cancel_request(req_id);
        }
        self.pending_store.clear();
        for req_id in self.pending_fetch_order.drain(..) {
            let _ = cx.rest().cancel_request(req_id);
        }
        self.pending_fetch.clear();
        self.last_gif = None;
    }

    fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "READY" => {
                if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
                    if let Some(ref me) = ready.user {
                        self.cache_avatar_user(me);
                    }
                    for user in &ready.users {
                        self.cache_avatar_user(user);
                    }
                }
            }
            "GUILD_CREATE" => {
                if let Ok(guild) = serde_json::from_str::<GuildCreatePayload>(&event.payload_json) {
                    for member in &guild.members {
                        if let Some(ref user) = member.user {
                            self.cache_avatar_user(user);
                        }
                    }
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
        if !self.enabled || !may_contain_command(payload_json) {
            return Verdict::Pass;
        }
        let Ok(payload) = serde_json::from_str::<OutgoingCommandPayload>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(content) = payload.content.as_deref() else {
            return Verdict::Pass;
        };
        let channel_id = payload
            .channel_id
            .or_else(|| cx.messages().active_channel_id().ok().flatten());
        let req = match parse_petpet_command(content) {
            Ok(Some(req)) => req,
            Ok(None) => return Verdict::Pass,
            Err(err_msg) => {
                Self::notify(cx, channel_id.as_deref(), err_msg, ToastKind::Failure);
                return Verdict::Block;
            }
        };

        if let Some(url) = req.url {
            let job = PendingJob {
                target: url.clone(),
                channel_id,
                delay_ms: req.delay_ms,
                resolution: req.resolution,
                fallback_user_id: req.user_id,
            };
            self.enqueue_fetch(cx, &url, job);
            return Verdict::Block;
        }

        let target_uid = req
            .user_id
            .or_else(|| cx.gateway().current_user_id().ok().flatten());
        let Some(uid) = target_uid
            .as_deref()
            .and_then(validate_snowflake)
            .map(str::to_owned)
        else {
            Self::notify(
                cx,
                channel_id.as_deref(),
                "Provide a user ID/mention or Discord CDN image URL",
                ToastKind::Failure,
            );
            return Verdict::Block;
        };

        let job = PendingJob {
            target: uid.clone(),
            channel_id,
            delay_ms: req.delay_ms,
            resolution: req.resolution,
            fallback_user_id: Some(uid.clone()),
        };
        self.enqueue_store_lookup(cx, uid, job);
        Verdict::Block
    }

    fn on_store_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
        let Some(job) = self.pending_store.remove(&req_id) else {
            return;
        };
        self.pending_store_order.retain(|&id| id != req_id);
        let Some(uid) = job.fallback_user_id.clone() else {
            return;
        };
        let mut avatar_hash = res
            .ok()
            .and_then(|entries| entries.first())
            .filter(|e| e.found)
            .and_then(|e| e.snapshot_json.as_deref())
            .and_then(|raw| serde_json::from_str::<AvatarUser>(raw).ok())
            .and_then(|u| u.avatar);
        if avatar_hash.as_deref().is_none_or(|h| !is_valid_avatar_hash(h)) {
            avatar_hash = self.avatars.get(&uid).cloned();
        }
        match build_avatar_url(&uid, avatar_hash.as_deref()) {
            Some(url) => self.enqueue_fetch(cx, &url, job),
            None => Self::notify(
                cx,
                job.channel_id.as_deref(),
                "Could not resolve avatar URL",
                ToastKind::Failure,
            ),
        }
    }

    fn on_attachment_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&AttachmentPayload, HostError>,
    ) {
        let Some(job) = self.pending_fetch.remove(&req_id) else {
            return;
        };
        self.pending_fetch_order.retain(|&id| id != req_id);
        let Ok(payload) = res else {
            Self::notify(
                cx,
                job.channel_id.as_deref(),
                "Failed to fetch image for /petpet",
                ToastKind::Failure,
            );
            return;
        };
        let decoded = match decode_png(&payload.bytes) {
            Ok(img) => img,
            Err(err) => {
                Self::notify(
                    cx,
                    job.channel_id.as_deref(),
                    &format!("Cannot decode image: {err}"),
                    ToastKind::Failure,
                );
                return;
            }
        };
        let gif = match generate_petpet_gif(&decoded, u32::from(job.resolution), job.delay_ms) {
            Ok(gif) => gif,
            Err(err) => {
                Self::notify(
                    cx,
                    job.channel_id.as_deref(),
                    &format!("Cannot encode petpet.gif: {err}"),
                    ToastKind::Failure,
                );
                return;
            }
        };
        let meta = LastGifMeta {
            target: job.target,
            width: gif.width,
            height: gif.height,
            delay_cs: gif.delay_cs,
            frame_count: gif.frame_count,
            byte_len: gif.bytes.len(),
            checksum: gif.checksum,
        };
        if let Ok(json) = serde_json::to_string(&meta) {
            let _ = cx.store().set(STORE_KEY_LAST_GIF, &json);
        }
        let filename = download_filename(job.fallback_user_id.as_deref());
        let saved = matches!(
            cx.actions().save_bytes_to_downloads(&filename, &gif.bytes),
            Ok(true)
        );
        let msg = if saved {
            format!(
                "Saved {filename} to Downloads ({}x{}, {} frames, {} bytes)",
                gif.width,
                gif.height,
                gif.frame_count,
                gif.bytes.len()
            )
        } else {
            format!(
                "Generated {filename} ({}x{}, {} frames, {} bytes) — could not save to Downloads",
                gif.width,
                gif.height,
                gif.frame_count,
                gif.bytes.len()
            )
        };
        self.last_gif = Some(gif);
        Self::notify(
            cx,
            job.channel_id.as_deref(),
            &msg,
            if saved {
                ToastKind::Success
            } else {
                ToastKind::Warning
            },
        );
    }
}

#[cfg(test)]
mod tests;
