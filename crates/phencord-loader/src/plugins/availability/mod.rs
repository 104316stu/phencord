//! Runtime per-platform and signature-scan plugin availability evaluation and caching.
//!
//! Computes each built-in plugin's availability and optional partial-availability modal note
//! once against the running Discord binary's [`ScanReport`] and OS/architecture facts, then
//! caches the results so Settings UI cards do zero per-frame recomputation.

mod rules;

use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use phencord_sigscan::ScanReport;

use super::api::PluginSpec;
use super::registry::{canonical_plugin_id, FAKENITRO_SPEC, REGISTRY};
use super::support::{static_plugin_support, PluginSupport};

#[cfg(test)]
pub(super) use rules::evaluate;
#[cfg(test)]
pub(super) use rules::CAP_SCAN_CHECKS;

/// Target operating system for per-platform availability rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetOs {
    Windows,
    MacOs,
    Linux,
    Other,
}

impl TargetOs {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::MacOs => "macOS",
            Self::Linux => "Linux",
            Self::Other => "this platform",
        }
    }

    pub const fn unavailable_badge(self) -> &'static str {
        match self {
            Self::Windows => "Not available on Windows",
            Self::MacOs => "Not available on macOS",
            Self::Linux => "Not available on Linux",
            Self::Other => "Not available on this platform",
        }
    }
}

/// Target CPU architecture for ABI-specific hook layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetArch {
    X64,
    Arm64,
    Other,
}

/// Why a plugin cannot run on the current platform or Discord build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnavailabilityKind {
    /// One or more required hooks/offsets were not found in the running Discord binary.
    Scan,
    /// The required OS-level integration or UI-thread bridge does not exist on this OS.
    Os,
    /// An ABI-specific struct layout has not been verified for this OS + CPU architecture.
    Arch,
}

/// OS + CPU architecture evaluated against per-platform plugin rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetPlatform {
    pub os: TargetOs,
    pub arch: TargetArch,
}

impl TargetPlatform {
    #[cfg(test)]
    pub const WINDOWS_X64: Self = Self { os: TargetOs::Windows, arch: TargetArch::X64 };
    #[cfg(test)]
    pub const WINDOWS_ARM64: Self = Self { os: TargetOs::Windows, arch: TargetArch::Arm64 };
    #[cfg(test)]
    pub const MACOS_ARM64: Self = Self { os: TargetOs::MacOs, arch: TargetArch::Arm64 };
    #[cfg(test)]
    pub const MACOS_X64: Self = Self { os: TargetOs::MacOs, arch: TargetArch::X64 };
    #[cfg(test)]
    pub const LINUX_X64: Self = Self { os: TargetOs::Linux, arch: TargetArch::X64 };
    #[cfg(test)]
    pub const LINUX_ARM64: Self = Self { os: TargetOs::Linux, arch: TargetArch::Arm64 };

    /// Compile-time target platform of this loader build.
    pub const fn current() -> Self {
        let os = if cfg!(target_os = "windows") {
            TargetOs::Windows
        } else if cfg!(target_os = "macos") {
            TargetOs::MacOs
        } else if cfg!(target_os = "linux") {
            TargetOs::Linux
        } else {
            TargetOs::Other
        };
        let arch = if cfg!(target_arch = "x86_64") {
            TargetArch::X64
        } else if cfg!(target_arch = "aarch64") {
            TargetArch::Arm64
        } else {
            TargetArch::Other
        };
        Self { os, arch }
    }

    /// Whether OS-level desktop hooks and UI-thread scheduling exist on this OS
    /// (`native_input`, UI tap refresh, `narrator`, `spotify`, OS toasts, `open_in_app`, `system_badge`).
    pub const fn has_desktop_os_hooks(self) -> bool {
        matches!(self.os, TargetOs::Windows | TargetOs::MacOs)
    }

    /// Whether `SoundCmd::Play` (one-shot sound) field offsets are verified on this target
    /// (`plugin_bus::audio_voice::ONE_SHOT`).
    pub const fn has_one_shot_sound_layout(self) -> bool {
        matches!(
            (self.os, self.arch),
            (TargetOs::Windows, TargetArch::X64) | (TargetOs::MacOs, TargetArch::Arm64)
        )
    }

    /// Human-readable OS + architecture name for architecture-gated rules.
    pub const fn arch_label(self) -> &'static str {
        match (self.os, self.arch) {
            (TargetOs::Windows, TargetArch::Arm64) => "Windows arm64",
            (TargetOs::Windows, TargetArch::X64) => "Windows x64",
            (TargetOs::MacOs, TargetArch::X64) => "Intel Mac",
            (TargetOs::MacOs, TargetArch::Arm64) => "Apple Silicon Mac",
            _ => self.os.label(),
        }
    }

    /// Card pill and modal heading text matching the scope of `kind`.
    pub const fn unavailable_badge(self, kind: UnavailabilityKind) -> &'static str {
        match kind {
            UnavailabilityKind::Arch => match (self.os, self.arch) {
                (TargetOs::Windows, TargetArch::Arm64) => "Not available on Windows arm64",
                (TargetOs::MacOs, TargetArch::X64) => "Not available on Intel Mac",
                _ => self.os.unavailable_badge(),
            },
            UnavailabilityKind::Scan | UnavailabilityKind::Os => self.os.unavailable_badge(),
        }
    }
}

/// Modal note shown when a plugin stays `Native` and activates with part of its hooks missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartialNotice {
    pub title: Cow<'static, str>,
    pub body: Cow<'static, str>,
}

/// Snapshot of hook targets located in the running Discord binary's [`ScanReport`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanAvailability {
    pub access_gate: bool,
    pub mana_theme: bool,
    pub settings: bool,
    pub ui_tap_div: bool,
    pub ui_tap_text: bool,
    pub ui_tap_display: bool,
    pub nitro_premium_feature: bool,
    pub nitro_user_caps: bool,
    pub nitro_stream_quality: bool,
    pub nitro_golive_promo: bool,
    pub nitro_custom_themes: bool,
    pub nitro_emoji_picker: bool,
    pub nitro_sticker_picker: bool,
    pub nitro_sticker_check: bool,
    pub nitro_embed_perms: bool,
    pub outgoing_message: bool,
    pub edit_message: bool,
    pub incoming_message: bool,
    pub trigger_typing: bool,
    pub sound_cmd_send: bool,
    pub remote_volume: bool,
    pub call_idle_poll: bool,
    pub afk_move: bool,
    pub afk_disconnect: bool,
    pub gateway_dispatch: bool,
    pub voice_join_guard: bool,
    pub select_channel: bool,
    pub experiments_page_vis: bool,
    pub presence_update: bool,
    pub idle_task_poll: bool,
    pub presence_force_publish: bool,
    pub expand_roles: bool,
    pub typing_animation: bool,
    pub translate_i18n: bool,
    pub loading_quote_branch: bool,
    pub mosaic_layout: bool,
    pub message_alert: bool,
    pub streamer_mode: bool,
    pub shell_execute_slots: bool,
    pub taskbar_overlay_patch: bool,
    pub tray_unread_patch: bool,
    pub telemetry_science: bool,
    pub telemetry_beaker: bool,
    pub telemetry_metrics: bool,
}

impl ScanAvailability {
    /// Derives hook availability directly from the signature scan of the running Discord binary.
    pub fn from_report(report: &ScanReport) -> Self {
        let mut out = Self {
            access_gate: report
                .access_gate
                .as_ref()
                .is_ok_and(|g| !g.evaluator_rvas.is_empty()),
            mana_theme: report.mana_theme.as_ref().is_ok_and(|m| {
                m.semantic_get_mut_rva.is_some()
                    && (1..=0x4000).contains(&m.semantic_table_bytes)
                    && (0x20..=0x400).contains(&m.mana_theme_bytes)
                    && (m.active_theme_rva.is_some() || m.global_theme_rva.is_some())
            }),
            settings: report.settings.is_ok(),
            ..Self::default()
        };

        if let Ok(gpui) = &report.gpui {
            out.ui_tap_div = gpui.ui_tap.is_some() && gpui.div_interactivity_rva.is_some();
            out.ui_tap_text = gpui.ui_tap.and_then(|t| t.text_model_rva).is_some();
            out.ui_tap_display = gpui.style.as_ref().and_then(|s| s.display).is_some();
        }

        if let Ok(fn_sigs) = &report.fake_nitro {
            out.nitro_premium_feature = fn_sigs.has_premium_feature_rva.is_some();
            out.nitro_user_caps = fn_sigs.build_user_caps_rva.is_some();
            out.nitro_stream_quality = fn_sigs.can_stream_core_rva.is_some();
            out.nitro_golive_promo = fn_sigs.golive_promo_guard_rva.is_some();
            out.nitro_custom_themes = fn_sigs.custom_themes_nitro_rva.is_some();
            out.nitro_emoji_picker = fn_sigs.emoji_disabled_reason_rva.is_some();
            out.nitro_sticker_picker = fn_sigs.sticker_pack_disabled_rva.is_some();
            out.nitro_sticker_check = fn_sigs.sticker_send_reason_rva.is_some();
            out.nitro_embed_perms =
                fn_sigs.emoji_ctx_builder_rva.is_some() && fn_sigs.channel_perms_rva.is_some();
            out.outgoing_message = fn_sigs.parse_json_value_rva.is_some()
                && (fn_sigs.create_message_to_value_rva.is_some()
                    || fn_sigs.sched_message_to_value_rva.is_some());
            out.edit_message = fn_sigs.edit_message_poll_rva.is_some()
                && fn_sigs.json_str_to_value_rva.is_some();
            out.incoming_message = fn_sigs.from_str_message_rva.is_some();
            out.trigger_typing = fn_sigs.trigger_typing_rva.is_some();
        }

        if let Ok(ph) = &report.plugin_hooks {
            out.sound_cmd_send = ph.sound_cmd_send_rva.is_some();
            out.remote_volume = ph.client.remote_volume_rva.is_some();
            out.call_idle_poll = ph.call_idle_poll_rva.is_some();
            out.afk_move = ph.client.afk_move_rva.is_some();
            out.afk_disconnect = ph.client.afk_disconnect_rva.is_some();
            out.gateway_dispatch = ph.gateway_dispatch_rva.is_some();
            out.voice_join_guard = ph.voice_join_guard_rva.is_some();
            out.select_channel = ph.client.select_channel_rva.is_some();
            out.experiments_page_vis = ph.experiments_page_vis_rva.is_some();
            out.presence_update = ph.presence_update_rva.is_some();
            out.idle_task_poll = ph.presence_loop.idle_task_poll_rva.is_some()
                && ph.presence_loop.idle_threshold_ms.is_some();
            out.presence_force_publish = ph.presence_loop.note_activity_rva.is_some()
                && ph.presence_loop.presence_publish_rva.is_some();
            out.expand_roles = ph.expand_roles_rva.is_some();
            out.typing_animation = ph.typing_dots_anim_patch.is_some()
                || ph.typing_dots_leaf_anim_patch.is_some();
            out.translate_i18n = ph.translate_i18n_rva.is_some();
            out.loading_quote_branch = ph.loading_quote_branch_patch.is_some();
            out.mosaic_layout = ph.mosaic_layout_rva.is_some()
                && ph.mosaic_single_row_rva.is_some()
                && ph.mosaic_row_grow_rva.is_some();
            out.message_alert = ph.client.message_alert_rva.is_some();
            out.streamer_mode = ph.client.streamer_set_rva.is_some()
                && ph.client.streamer_get_rva.is_some()
                && ph.client.voice_tick_rva.is_some();
            out.shell_execute_slots = !ph.shell_execute_slot_rvas.is_empty();
            out.taskbar_overlay_patch = ph.taskbar_overlay_patch.is_some();
            out.tray_unread_patch = ph.tray_unread_patch.is_some();
            out.telemetry_science = ph.telemetry.science.is_some();
            out.telemetry_beaker = ph.telemetry.beaker.is_some();
            out.telemetry_metrics = ph.telemetry.metrics.is_some();
        }
        out
    }

    /// Whether at least one of FakeNitro's 8 functional Nitro bypass hooks was located.
    /// (`nitro_embed_perms` alone only observes channel permissions and unlocks no Nitro features.)
    pub const fn has_any_core_nitro_hook(&self) -> bool {
        self.nitro_premium_feature
            || self.nitro_user_caps
            || self.nitro_stream_quality
            || self.nitro_golive_promo
            || self.nitro_custom_themes
            || self.nitro_emoji_picker
            || self.nitro_sticker_picker
            || self.nitro_sticker_check
    }

    #[cfg(test)]
    pub const fn all_present() -> Self {
        Self {
            access_gate: true, mana_theme: true, settings: true, ui_tap_div: true,
            ui_tap_text: true, ui_tap_display: true,
            nitro_premium_feature: true, nitro_user_caps: true, nitro_stream_quality: true,
            nitro_golive_promo: true, nitro_custom_themes: true, nitro_emoji_picker: true,
            nitro_sticker_picker: true, nitro_sticker_check: true, nitro_embed_perms: true,
            outgoing_message: true, edit_message: true, incoming_message: true,
            trigger_typing: true, sound_cmd_send: true, remote_volume: true,
            call_idle_poll: true, afk_move: true, afk_disconnect: true,
            gateway_dispatch: true, voice_join_guard: true, select_channel: true,
            experiments_page_vis: true, presence_update: true, idle_task_poll: true,
            presence_force_publish: true, expand_roles: true, typing_animation: true,
            translate_i18n: true, loading_quote_branch: true, mosaic_layout: true,
            message_alert: true, streamer_mode: true, shell_execute_slots: true,
            taskbar_overlay_patch: true, tray_unread_patch: true,
            telemetry_science: true, telemetry_beaker: true, telemetry_metrics: true,
        }
    }

    #[cfg(test)]
    pub fn clear_all_nitro_hooks(&mut self) {
        self.nitro_premium_feature = false;
        self.nitro_user_caps = false;
        self.nitro_stream_quality = false;
        self.nitro_golive_promo = false;
        self.nitro_custom_themes = false;
        self.nitro_emoji_picker = false;
        self.nitro_sticker_picker = false;
        self.nitro_sticker_check = false;
        self.nitro_embed_perms = false;
    }
}

#[derive(Clone, Debug)]
pub(super) struct CachedEntry {
    pub(super) support: PluginSupport,
    pub(super) partial: Option<PartialNotice>,
}

struct AvailabilityCache {
    fakenitro: CachedEntry,
    plugins: Vec<CachedEntry>,
}

impl AvailabilityCache {
    fn build(platform: TargetPlatform, scan: Option<&ScanAvailability>) -> Self {
        let compute = |spec: &PluginSpec| {
            let base = static_plugin_support(spec.id);
            if !base.is_working() {
                return CachedEntry {
                    support: base,
                    partial: None,
                };
            }
            let eval = rules::evaluate(spec, platform, scan);
            match eval.unavailable {
                Some(reason) => CachedEntry {
                    support: PluginSupport::UnavailableOnPlatform {
                        platform: reason.platform,
                        kind: reason.kind,
                        missing: reason.missing,
                    },
                    partial: None,
                },
                None => CachedEntry {
                    support: PluginSupport::Native,
                    partial: eval.partial,
                },
            }
        };
        let fakenitro = compute(&FAKENITRO_SPEC);
        let plugins = REGISTRY.plugins.iter().map(|p| compute(p.spec())).collect();
        Self { fakenitro, plugins }
    }
}

static RUNTIME_SCAN: LazyLock<RwLock<Option<ScanAvailability>>> =
    LazyLock::new(|| RwLock::new(None));
static CACHE: LazyLock<RwLock<Option<Arc<AvailabilityCache>>>> =
    LazyLock::new(|| RwLock::new(None));
static CACHE_BUILDS: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
static TEST_PLATFORM_OVERRIDE: LazyLock<RwLock<Option<TargetPlatform>>> =
    LazyLock::new(|| RwLock::new(None));

fn current_platform() -> TargetPlatform {
    #[cfg(test)]
    if let Some(p) = *TEST_PLATFORM_OVERRIDE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
    {
        return p;
    }
    TargetPlatform::current()
}

fn current_scan() -> Option<ScanAvailability> {
    *RUNTIME_SCAN.read().unwrap_or_else(PoisonError::into_inner)
}

fn rebuild_cache() {
    let platform = current_platform();
    let scan = current_scan();
    let built = Arc::new(AvailabilityCache::build(platform, scan.as_ref()));
    *CACHE.write().unwrap_or_else(PoisonError::into_inner) = Some(built);
    CACHE_BUILDS.fetch_add(1, Ordering::AcqRel);
}

fn cache_snapshot() -> Arc<AvailabilityCache> {
    if let Some(existing) = CACHE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
    {
        return Arc::clone(existing);
    }
    let platform = current_platform();
    let scan = current_scan();
    let mut guard = CACHE.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = guard.as_ref() {
        return Arc::clone(existing);
    }
    let built = Arc::new(AvailabilityCache::build(platform, scan.as_ref()));
    *guard = Some(Arc::clone(&built));
    CACHE_BUILDS.fetch_add(1, Ordering::AcqRel);
    built
}

/// Records the live Discord binary's signature scan and precomputes cached plugin availability.
pub fn set_runtime_scan(report: &ScanReport) {
    let snapshot = ScanAvailability::from_report(report);
    *RUNTIME_SCAN.write().unwrap_or_else(PoisonError::into_inner) = Some(snapshot);
    rebuild_cache();
}

/// O(1) lookup of a plugin's cached runtime support and optional partial modal notice.
pub(super) fn cached_entry(plugin_id: &str) -> Option<CachedEntry> {
    let cid = canonical_plugin_id(plugin_id);
    let cache = cache_snapshot();
    if cid == FAKENITRO_SPEC.id {
        return Some(cache.fakenitro.clone());
    }
    let &idx = REGISTRY.by_id.get(cid)?;
    cache.plugins.get(idx).cloned()
}

#[cfg(test)]
pub(super) fn cache_build_count() -> u64 {
    CACHE_BUILDS.load(Ordering::Acquire)
}

#[cfg(test)]
pub(super) fn set_runtime_scan_for_tests(scan: Option<ScanAvailability>) {
    *RUNTIME_SCAN.write().unwrap_or_else(PoisonError::into_inner) = scan;
    *CACHE.write().unwrap_or_else(PoisonError::into_inner) = None;
}

#[cfg(test)]
pub(super) fn set_platform_for_tests(platform: Option<TargetPlatform>) {
    *TEST_PLATFORM_OVERRIDE
        .write()
        .unwrap_or_else(PoisonError::into_inner) = platform;
    *CACHE.write().unwrap_or_else(PoisonError::into_inner) = None;
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
    set_runtime_scan_for_tests(None);
    set_platform_for_tests(None);
}
