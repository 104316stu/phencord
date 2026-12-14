//! Runtime per-platform and signature-scan plugin availability checks.
//!
//! Maps each built-in plugin's [`HookCaps`] and plugin-specific hook/platform requirements
//! against the running Discord binary's [`ScanReport`] and OS/architecture facts so cards never
//! claim a plugin works when this platform or Discord build lacks what it needs.

use std::sync::{LazyLock, PoisonError, RwLock};

use phencord_sigscan::ScanReport;

use super::api::{HookCaps, PluginSpec};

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

    /// Whether Phencord can post jobs/repaints onto Discord's UI thread on this OS.
    ///
    /// Linux has no UI-thread post (`native_input::schedule_ui_refresh` is a no-op), so the UI
    /// tap's refresh and plugins built on UI-thread scheduling do nothing there.
    pub const fn has_ui_thread_post(self) -> bool {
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

    /// Whether OS-level desktop bridges exist (`native_input`, `narrator`, `spotify`).
    pub const fn has_desktop_os_hooks(self) -> bool {
        matches!(self.os, TargetOs::Windows | TargetOs::MacOs)
    }
}

/// Snapshot of hook targets located in the running Discord binary's [`ScanReport`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanAvailability {
    pub access_gate: bool,
    pub mana_theme: bool,
    pub settings: bool,
    pub nitro_capabilities: bool,
    pub outgoing_message: bool,
    pub edit_message: bool,
    pub incoming_message: bool,
    pub trigger_typing: bool,
    pub sound_cmd_send: bool,
    pub remote_volume: bool,
    pub call_idle_poll: bool,
    pub gateway_dispatch: bool,
    pub voice_join_guard: bool,
    pub select_channel: bool,
    pub experiments_page_vis: bool,
    pub presence_update: bool,
    pub idle_task_poll: bool,
    pub expand_roles: bool,
    pub typing_animation: bool,
    pub translate_i18n: bool,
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
                    && m.semantic_table_bytes > 0
                    && (0x20..=0x400).contains(&m.mana_theme_bytes)
                    && (m.active_theme_rva.is_some() || m.global_theme_rva.is_some())
            }),
            settings: report.settings.is_ok(),
            ..Self::default()
        };

        if let Ok(fn_sigs) = &report.fake_nitro {
            out.nitro_capabilities = [
                fn_sigs.has_premium_feature_rva,
                fn_sigs.build_user_caps_rva,
                fn_sigs.can_stream_core_rva,
                fn_sigs.custom_themes_nitro_rva,
                fn_sigs.emoji_disabled_reason_rva,
                fn_sigs.sticker_pack_disabled_rva,
                fn_sigs.golive_promo_guard_rva,
                fn_sigs.sticker_send_reason_rva,
            ]
            .into_iter()
            .any(|r| r.is_some());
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
            out.gateway_dispatch = ph.gateway_dispatch_rva.is_some();
            out.voice_join_guard = ph.voice_join_guard_rva.is_some();
            out.select_channel = ph.client.select_channel_rva.is_some();
            out.experiments_page_vis = ph.experiments_page_vis_rva.is_some();
            out.presence_update = ph.presence_update_rva.is_some();
            out.idle_task_poll = ph.presence_loop.idle_task_poll_rva.is_some()
                && ph.presence_loop.idle_threshold_ms.is_some();
            out.expand_roles = ph.expand_roles_rva.is_some();
            out.typing_animation = ph.typing_dots_anim_patch.is_some()
                || ph.typing_dots_leaf_anim_patch.is_some();
            out.translate_i18n = ph.translate_i18n_rva.is_some();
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

    #[cfg(test)]
    pub const fn all_present() -> Self {
        Self {
            access_gate: true, mana_theme: true, settings: true, nitro_capabilities: true,
            outgoing_message: true, edit_message: true, incoming_message: true,
            trigger_typing: true, sound_cmd_send: true, remote_volume: true,
            call_idle_poll: true, gateway_dispatch: true, voice_join_guard: true,
            select_channel: true, experiments_page_vis: true, presence_update: true,
            idle_task_poll: true, expand_roles: true, typing_animation: true,
            translate_i18n: true, mosaic_layout: true, message_alert: true,
            streamer_mode: true, shell_execute_slots: true, taskbar_overlay_patch: true,
            tray_unread_patch: true, telemetry_science: true, telemetry_beaker: true,
            telemetry_metrics: true,
        }
    }
}

static RUNTIME_SCAN: LazyLock<RwLock<Option<ScanAvailability>>> =
    LazyLock::new(|| RwLock::new(None));

#[cfg(test)]
static TEST_PLATFORM_OVERRIDE: LazyLock<RwLock<Option<TargetPlatform>>> =
    LazyLock::new(|| RwLock::new(None));

/// Records the live Discord binary's signature scan for runtime plugin availability checks.
#[cfg_attr(test, allow(dead_code))]
pub fn set_runtime_scan(report: &ScanReport) {
    let snapshot = ScanAvailability::from_report(report);
    *RUNTIME_SCAN.write().unwrap_or_else(PoisonError::into_inner) = Some(snapshot);
}

pub(super) fn current_scan() -> Option<ScanAvailability> {
    *RUNTIME_SCAN.read().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn current_platform() -> TargetPlatform {
    #[cfg(test)]
    if let Some(p) = *TEST_PLATFORM_OVERRIDE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
    {
        return p;
    }
    TargetPlatform::current()
}

#[cfg(test)]
pub fn set_runtime_scan_for_tests(scan: Option<ScanAvailability>) {
    *RUNTIME_SCAN.write().unwrap_or_else(PoisonError::into_inner) = scan;
}

#[cfg(test)]
pub fn set_platform_for_tests(platform: Option<TargetPlatform>) {
    *TEST_PLATFORM_OVERRIDE
        .write()
        .unwrap_or_else(PoisonError::into_inner) = platform;
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
    set_runtime_scan_for_tests(None);
    set_platform_for_tests(None);
}

type CapCheck = (HookCaps, fn(&ScanAvailability) -> bool, &'static str);

/// Maps each scan-backed [`HookCaps`] bit to the [`ScanAvailability`] check it attaches from.
const CAP_SCAN_CHECKS: &[CapCheck] = &[
    (HookCaps::OUTGOING_MESSAGE, |s| s.outgoing_message, "outgoing message hook"),
    (HookCaps::EDIT_MESSAGE, |s| s.edit_message, "edit message hook"),
    (HookCaps::INCOMING_MESSAGE, |s| s.incoming_message, "incoming message hook"),
    (HookCaps::NITRO_CAPABILITIES, |s| s.nitro_capabilities, "Nitro capability hooks"),
    (HookCaps::TYPING, |s| s.trigger_typing, "typing trigger hook"),
    (HookCaps::SOUND, |s| s.sound_cmd_send, "sound command hook"),
    (HookCaps::VOICE_VOLUME, |s| s.remote_volume, "remote voice volume hook"),
    (HookCaps::CALL_IDLE, |s| s.call_idle_poll, "call idle hook"),
    (HookCaps::GATEWAY, |s| s.gateway_dispatch, "Gateway dispatch hook"),
    (HookCaps::VOICE_JOIN, |s| s.voice_join_guard, "voice join guard hook"),
    (HookCaps::VOICE_JOIN, |s| s.select_channel, "channel select hook"),
    (HookCaps::EXPERIMENTS, |s| s.experiments_page_vis, "experiments visibility hook"),
    (HookCaps::EXPAND_ROLES, |s| s.expand_roles, "expand roles hook"),
    (HookCaps::TYPING_ANIMATION, |s| s.typing_animation, "typing animation patch"),
    (HookCaps::LOADING_QUOTES, |s| s.translate_i18n, "i18n translate hook"),
    (HookCaps::NO_MOSAIC, |s| s.mosaic_layout, "mosaic layout hooks"),
    (HookCaps::MESSAGE_ALERT, |s| s.message_alert, "message alert hook"),
    (HookCaps::STREAMER_MODE, |s| s.streamer_mode, "streamer mode hooks"),
];

fn push_unique(out: &mut Vec<&'static str>, label: &'static str) {
    if !out.contains(&label) {
        out.push(label);
    }
}

/// Single mapping from a plugin's [`HookCaps`] and plugin-specific targets to every missing
/// platform fact or signature-scan hook on `(platform, scan)`.
pub(super) fn missing_requirements(
    spec: &PluginSpec,
    platform: TargetPlatform,
    scan: Option<&ScanAvailability>,
) -> Vec<&'static str> {
    let mut missing = Vec::new();
    let caps = spec.capabilities;

    // 1. Plugin-specific platform facts and dedicated hook targets.
    match spec.id {
        "noMiddleClickPaste" if platform.os != TargetOs::Linux => {
            push_unique(&mut missing, "only available on Linux");
        }
        "noF1" if !platform.has_desktop_os_hooks() => {
            push_unique(&mut missing, "OS keyboard hook");
        }
        "vcNarrator" if !platform.has_desktop_os_hooks() => {
            push_unique(&mut missing, "OS speech synthesis backend");
        }
        "spotifyControls" if !platform.has_desktop_os_hooks() || !platform.has_ui_thread_post() => {
            push_unique(&mut missing, "OS Spotify media bridge");
        }
        "notificationVolume" | "onePingPerDM" if !platform.has_one_shot_sound_layout() => {
            push_unique(&mut missing, "one-shot sound layout");
        }
        "clientTheme" if scan.is_some_and(|s| !s.mana_theme) => {
            push_unique(&mut missing, "ManaTheme hook");
        }
        "customIdle" if scan.is_some_and(|s| !s.idle_task_poll) => {
            push_unique(&mut missing, "idle task poll hook");
        }
        "messageLogger" | "messageLatency" if scan.is_some_and(|s| !s.gateway_dispatch) => {
            push_unique(&mut missing, "Gateway dispatch hook");
        }
        "_core/accessGate" if scan.is_some_and(|s| !s.access_gate) => {
            push_unique(&mut missing, "access gate evaluators");
        }
        "_core/noTrack" => {
            if let Some(s) = scan {
                if !s.telemetry_science {
                    push_unique(&mut missing, "/science upload hook");
                }
                if !s.telemetry_beaker {
                    push_unique(&mut missing, "/beaker upload hook");
                }
                if !s.telemetry_metrics {
                    push_unique(&mut missing, "/metrics/v2 upload hook");
                }
            }
        }
        "_core/settings" if scan.is_some_and(|s| !s.settings) => {
            push_unique(&mut missing, "Settings UI hooks");
        }
        _ => {}
    }

    // 2. OS-dependent capabilities (`OPEN_URL` and `SYSTEM_BADGE` use ObjC on macOS, scan on Windows).
    if caps.contains(HookCaps::OPEN_URL) {
        match platform.os {
            TargetOs::MacOs => {}
            TargetOs::Windows if scan.is_some_and(|s| !s.shell_execute_slots) => {
                push_unique(&mut missing, "ShellExecuteW import slot");
            }
            TargetOs::Windows => {}
            TargetOs::Linux | TargetOs::Other => push_unique(&mut missing, "OS external URL hook"),
        }
    }
    if caps.contains(HookCaps::SYSTEM_BADGE) {
        match platform.os {
            TargetOs::MacOs => {}
            TargetOs::Windows => {
                if let Some(s) = scan {
                    if !s.taskbar_overlay_patch {
                        push_unique(&mut missing, "taskbar overlay patch");
                    }
                    if !s.tray_unread_patch {
                        push_unique(&mut missing, "tray unread icon patch");
                    }
                }
            }
            TargetOs::Linux | TargetOs::Other => push_unique(&mut missing, "OS system badge hook"),
        }
    }

    // 3. Scan-backed `HookCaps` requirements (`customIdle` uses `idle_task_poll`, not `presence_update`).
    let Some(s) = scan else {
        return missing;
    };
    if caps.contains(HookCaps::PRESENCE) && spec.id != "customIdle" && !s.presence_update {
        push_unique(&mut missing, "presence update hook");
    }
    for &(cap, check, label) in CAP_SCAN_CHECKS {
        if caps.contains(cap) && !check(s) {
            push_unique(&mut missing, label);
        }
    }
    missing
}

/// Formats missing requirements into a concise tooltip/notice string, or `None` when all are met.
pub(super) fn missing_summary(
    spec: &PluginSpec,
    platform: TargetPlatform,
    scan: Option<&ScanAvailability>,
) -> Option<String> {
    let missing = missing_requirements(spec, platform, scan);
    if missing.is_empty() {
        return None;
    }
    if missing == ["only available on Linux"] {
        return Some("Only available on Linux".to_owned());
    }
    Some(format!("Missing: {}", missing.join(", ")))
}
