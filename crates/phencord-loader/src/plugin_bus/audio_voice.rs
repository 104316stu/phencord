//! Native sound playback, voice volume booster, call idle, voice-join guard, and experiments detours.

use std::ffi::c_void;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::Ordering;

use super::{
    ACTIVE_CALL_IDLE, ACTIVE_EXPERIMENTS, ACTIVE_SOUND, ACTIVE_VOICE_JOIN, ACTIVE_VOICE_VOLUME,
    ORIG_CALL_IDLE_POLL, ORIG_EXPERIMENTS_PAGE_VIS, ORIG_SET_USER_VOLUME, ORIG_SOUND_CMD_SEND,
    ORIG_VOICE_JOIN_GUARD,
};

/// Evaluates active sound plugins (`SecretRingToneEnabler`, `OnePingPerDM`, `NotificationVolume`)
/// for an in-app sound playback command. Returns `(optional_new_static_name, effective_volume)`.
pub fn process_sound_play(name: &str, volume: f32) -> (Option<&'static str>, f32) {
    let mut next_name: Option<&'static str> = None;
    let mut next_vol = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let rt = crate::plugins::voice_audio::secret_ringtone_state();
    if rt.enabled && name.starts_with("call_ringing") {
        if rt.only_snow {
            if name != "call_ringing_snow_halation" {
                next_name = Some("call_ringing_snow_halation");
            }
        } else if name == "call_ringing" {
            next_name = Some("call_ringing_beat");
        }
    }

    if matches!(name, "message1" | "message2" | "message3" | "discodo")
        && crate::plugins::notifications_state::should_suppress_recent_dm_ping_sound()
    {
        return (next_name, 0.0);
    }

    let nv = crate::plugins::voice_audio::notification_volume_state();
    if nv.enabled {
        let factor = (nv.volume_percent / 100.0).clamp(0.0, 1.0) as f32;
        next_vol = (next_vol * factor).clamp(0.0, 1.0);
    }

    (next_name, next_vol)
}

#[repr(C, align(16))]
struct SoundCmdScratch([u8; 0x80]);

pub(super) unsafe extern "C" fn detour_send_sound_cmd(
    sret: *mut c_void,
    channel: *mut c_void,
    cmd: *mut u8,
) -> *mut c_void {
    let tramp = ORIG_SOUND_CMD_SEND.load(Ordering::Acquire);
    if tramp == 0 {
        return sret;
    }
    // SAFETY: `ORIG_SOUND_CMD_SEND` was published by `attach_sret_into` for `SoundCmd` sender.
    let orig: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut u8) -> *mut c_void =
        unsafe { std::mem::transmute(tramp) };

    if !ACTIVE_SOUND.load(Ordering::Relaxed) || cmd.is_null() {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, channel, cmd) };
        return sret;
    }

    // Tag `0` = `SoundCmd::Play { ..., name_ptr@+0x08, name_len@+0x10, volume_f32@+0x18 }`.
    // SAFETY: `cmd` is a non-null `SoundCmd` pointer passed by Discord Phoenix.
    let (name_ptr, name_len, orig_vol) = unsafe {
        if *cmd != 0 {
            orig(sret, channel, cmd);
            return sret;
        }
        (
            cmd.add(0x08).cast::<*const u8>().read_unaligned(),
            cmd.add(0x10).cast::<usize>().read_unaligned(),
            cmd.add(0x18).cast::<f32>().read_unaligned(),
        )
    };

    if name_ptr.is_null()
        || !(1..=64).contains(&name_len)
        || !orig_vol.is_finite()
        || !(0.0..=2.0).contains(&orig_vol)
    {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, channel, cmd) };
        return sret;
    }

    let rewrite = panic::catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `name_ptr`/`name_len` is a validated bounded static ASCII sound identifier.
        let bytes = unsafe { std::slice::from_raw_parts(name_ptr, name_len) };
        if !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
        {
            return None;
        }
        let name = std::str::from_utf8(bytes).ok()?;
        let (next_name, next_vol) = process_sound_play(name, orig_vol);
        let vol_changed = (next_vol - orig_vol).abs() > 1e-4;
        if next_name.is_some() || vol_changed {
            Some((next_name, next_vol))
        } else {
            None
        }
    }))
    .ok()
    .flatten();

    if let Some((next_name, next_vol)) = rewrite {
        const COPY_LEN: usize = if cfg!(target_os = "macos") { 0x70 } else { 0x80 };
        let mut copy = SoundCmdScratch([0u8; 0x80]);
        // SAFETY: `copy` is 16-byte aligned and sized >= `COPY_LEN`; replacing only the `&'static str`
        // name slice and `f32` volume before transferring ownership to `orig`.
        unsafe {
            std::ptr::copy_nonoverlapping(cmd, copy.0.as_mut_ptr(), COPY_LEN);
            if let Some(s) = next_name {
                copy.0
                    .as_mut_ptr()
                    .add(0x08)
                    .cast::<*const u8>()
                    .write_unaligned(s.as_ptr());
                copy.0
                    .as_mut_ptr()
                    .add(0x10)
                    .cast::<usize>()
                    .write_unaligned(s.len());
            }
            copy.0
                .as_mut_ptr()
                .add(0x18)
                .cast::<f32>()
                .write_unaligned(next_vol);
            orig(sret, channel, copy.0.as_mut_ptr());
        }
    } else {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, channel, cmd) };
    }
    sret
}

/// Computes the effective voice user/stream volume percentage honoring `VolumeBooster`.
///
/// - When disabled: preserves stock Discord `0.0..=200.0%`.
/// - When enabled with multiplier `m` (`1..=5x`): keeps `0..=100%` unchanged and smoothly maps
///   `100..=200%` up to `100..=(200 * m)%` (capped at `1000%`).
pub fn apply_volume_booster(volume: f32) -> f32 {
    if !volume.is_finite() {
        return 0.0;
    }
    let st = crate::plugins::voice_audio::volume_booster_state();
    if !st.enabled {
        return volume.clamp(0.0, 200.0);
    }
    let mult = (st.multiplier.clamp(1.0, 5.0)) as f32;
    if volume <= 100.0 {
        volume.max(0.0)
    } else {
        (100.0 + (volume - 100.0) * (2.0 * mult - 1.0)).clamp(0.0, 1000.0)
    }
}

pub(super) unsafe extern "C" fn detour_set_user_volume(
    this: *mut c_void,
    is_stream: u8,
    user_id: u64,
    volume: f32,
) {
    let tramp = ORIG_SET_USER_VOLUME.load(Ordering::Acquire);
    if tramp == 0 {
        return;
    }
    let effective = if ACTIVE_VOICE_VOLUME.load(Ordering::Relaxed) {
        panic::catch_unwind(|| apply_volume_booster(volume))
            .unwrap_or_else(|_| volume.clamp(0.0, 200.0))
    } else {
        volume.clamp(0.0, 200.0)
    };
    // SAFETY: `ORIG_SET_USER_VOLUME` was published by `attach_into` for `set_user_volume`.
    let orig: unsafe extern "C" fn(*mut c_void, u8, u64, f32) =
        unsafe { std::mem::transmute(tramp) };
    // SAFETY: Forwarding host arguments with clamped/boosted volume to the trampoline.
    unsafe { orig(this, is_stream, user_id, effective) };
}

pub(super) unsafe extern "C" fn detour_call_idle_poll(pin: *mut c_void, cx: *mut c_void) -> u8 {
    let tramp = ORIG_CALL_IDLE_POLL.load(Ordering::Acquire);
    if tramp == 0 {
        return 1;
    }
    if ACTIVE_CALL_IDLE.load(Ordering::Relaxed)
        && crate::plugins::voice_audio::call_idle_policy().suppress_dm_disconnect
    {
        // `Poll::Pending` = 1 on both ARM64 & Win64 `Future::poll` -> suppresses idle kick.
        return 1;
    }
    // SAFETY: `ORIG_CALL_IDLE_POLL` was published by `attach_into` for `call_idle_poll`.
    let orig: unsafe extern "C" fn(*mut c_void, *mut c_void) -> u8 =
        unsafe { std::mem::transmute(tramp) };
    // SAFETY: Forwarding original host `Future::poll` arguments to the trampoline.
    unsafe { orig(pin, cx) }
}

pub(super) unsafe extern "C" fn detour_voice_join_guard(
    window: *mut c_void,
    channel_id: u64,
    flag: u8,
    app: *mut c_void,
) -> u8 {
    let tramp = ORIG_VOICE_JOIN_GUARD.load(Ordering::Acquire);
    if tramp == 0 {
        return 0;
    }
    // SAFETY: `ORIG_VOICE_JOIN_GUARD` was published by `attach_into` for `voice_join_guard`.
    let orig: unsafe extern "C" fn(*mut c_void, u64, u8, *mut c_void) -> u8 =
        unsafe { std::mem::transmute(tramp) };
    // Run Discord's original check first so already-connected channels still switch views cleanly.
    // SAFETY: Forwarding original host arguments to the trampoline.
    let already_connected = unsafe { orig(window, channel_id, flag, app) };
    if already_connected != 0 {
        return already_connected;
    }
    if ACTIVE_VOICE_JOIN.load(Ordering::Relaxed) && channel_id != 0 {
        let allow_join = panic::catch_unwind(|| {
            let cid = channel_id.to_string();
            crate::plugins::voice_audio::should_join_voice_channel_click(&cid)
        })
        .unwrap_or(true);
        if !allow_join {
            // Returning `1` cleanly skips the join closure on single click.
            return 1;
        }
    }
    0
}

/// Settings page Phoenix Dev. Its body checks staff again and stays empty on other accounts.
const PHOENIX_DEV_PAGE: u8 = 24;

/// Flags `is_page_visible` gets for `page`. Bit 0 ("is staff") unlocks Discord's built-in
/// Experiments, Build Overrides and Developer Options pages while preserving platform checks
/// for Clips/Overlay/etc. Phoenix Dev keeps the real flags.
fn experiments_page_flags(page: u8, flags: u64, active: bool) -> u64 {
    if active && page != PHOENIX_DEV_PAGE {
        flags | 1
    } else {
        flags
    }
}

pub(super) unsafe extern "C" fn detour_experiments_page_vis(page: u8, flags: u64) -> u8 {
    let tramp = ORIG_EXPERIMENTS_PAGE_VIS.load(Ordering::Acquire);
    if tramp == 0 {
        return 0;
    }
    // SAFETY: `ORIG_EXPERIMENTS_PAGE_VIS` was published by `attach_into` for `is_page_visible`.
    let orig: unsafe extern "C" fn(u8, u64) -> u8 = unsafe { std::mem::transmute(tramp) };
    let effective_flags =
        experiments_page_flags(page, flags, ACTIVE_EXPERIMENTS.load(Ordering::Relaxed));
    // SAFETY: Forwarding `page` and updated visibility flags to the trampoline.
    unsafe { orig(page, effective_flags) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experiments_unlock_staff_pages_but_not_phoenix_dev() {
        for page in [21, 22, 23] {
            assert_eq!(experiments_page_flags(page, 0x100, true), 0x101);
            assert_eq!(experiments_page_flags(page, 0x100, false), 0x100);
        }
        assert_eq!(experiments_page_flags(PHOENIX_DEV_PAGE, 0x100, true), 0x100);
        assert_eq!(experiments_page_flags(PHOENIX_DEV_PAGE, 1 << 32, true), 1 << 32);
    }
}
