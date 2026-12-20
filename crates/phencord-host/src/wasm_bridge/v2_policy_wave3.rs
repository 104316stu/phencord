//! Lock-free Wave 3 declarative client UI policy aggregation and deferred
//! `oneko` overlay synchronization (flushed strictly outside `BRIDGE`).

#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{LazyLock, PoisonError, RwLock};

use phencord_backdrop::oneko::{OnekoConfig, clamp_speed, DEFAULT_SPEED};
use phencord_sdk::types::HostError;
use phencord_wasm_host::security_v2_wave3::{
    clamp_zoom_x100, sanitize_oneko_speed, validate_friend_sort_mode, MIN_ZOOM_X100,
};

#[derive(Default)]
struct Wave3PolicyStore {
    client_policies: Vec<(String, u32, Option<u32>, Option<u8>)>,
    oneko_configs: Vec<(String, bool, f32)>,
}

static STORE: LazyLock<RwLock<Wave3PolicyStore>> =
    LazyLock::new(|| RwLock::new(Wave3PolicyStore::default()));

static WAVE3_UI_BITS: AtomicU32 = AtomicU32::new(0);
static WAVE3_ZOOM_X100: AtomicU32 = AtomicU32::new(MIN_ZOOM_X100);
static WAVE3_FRIEND_SORT: AtomicU8 = AtomicU8::new(0);

static ONEKO_SYNC_DIRTY: AtomicBool = AtomicBool::new(false);
static ONEKO_ENABLED: AtomicBool = AtomicBool::new(false);
static ONEKO_SPEED_BITS: AtomicU32 = AtomicU32::new(DEFAULT_SPEED.to_bits());

#[cfg(test)]
static TEST_FLUSHED_ONEKO: LazyLock<std::sync::Mutex<Vec<OnekoConfig>>> =
    LazyLock::new(|| std::sync::Mutex::new(Vec::new()));

impl Wave3PolicyStore {
    fn sync_client_atomics(&self) -> bool {
        let prev_bits = WAVE3_UI_BITS.load(Ordering::Acquire);
        let mut bits = 0u32;
        let mut zoom = MIN_ZOOM_X100;
        let mut sort = 0u8;
        for &(_, b, z, s) in &self.client_policies {
            bits |= b;
            if let Some(zv) = z {
                zoom = zoom.max(clamp_zoom_x100(zv));
            }
            if let Some(sv) = s {
                if sv != 0 {
                    sort = sv;
                }
            }
        }
        WAVE3_UI_BITS.store(bits, Ordering::Release);
        WAVE3_ZOOM_X100.store(zoom, Ordering::Release);
        WAVE3_FRIEND_SORT.store(sort, Ordering::Release);
        crate::plugin_bus::set_policy_state(bits, zoom, sort);
        prev_bits != bits
    }

    fn sync_oneko_atomics(&self) {
        let prev_enabled = ONEKO_ENABLED.load(Ordering::Acquire);
        let prev_speed_bits = ONEKO_SPEED_BITS.load(Ordering::Acquire);
        let (next_enabled, next_speed) = match self.oneko_configs.iter().rev().find(|&&(_, e, _)| e)
        {
            Some(&(_, _, speed)) => (true, clamp_speed(speed)),
            None => (false, DEFAULT_SPEED),
        };
        let next_speed_bits = next_speed.to_bits();
        ONEKO_ENABLED.store(next_enabled, Ordering::Release);
        ONEKO_SPEED_BITS.store(next_speed_bits, Ordering::Release);
        if prev_enabled != next_enabled || prev_speed_bits != next_speed_bits {
            ONEKO_SYNC_DIRTY.store(true, Ordering::Release);
        }
    }
}

/// Lock-free aggregated Wave 3 client UI policy snapshot:
/// `(bits_or, max_zoom_x100, last_nonzero_friend_sort_mode)`.
#[inline]
#[allow(dead_code)]
pub(crate) fn client_ui_policy_snapshot() -> (u32, u32, u8) {
    (
        WAVE3_UI_BITS.load(Ordering::Acquire),
        WAVE3_ZOOM_X100.load(Ordering::Acquire),
        WAVE3_FRIEND_SORT.load(Ordering::Acquire),
    )
}

pub(super) fn set_wave3_client_policy(
    plugin_id: &str,
    bits: u32,
    zoom_x100: Option<u32>,
    friend_sort_mode: Option<u8>,
) -> Result<(), HostError> {
    let zoom = zoom_x100.map(clamp_zoom_x100);
    let sort = match friend_sort_mode {
        Some(m) => Some(validate_friend_sort_mode(m)?),
        None => None,
    };
    let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
    st.client_policies.retain(|(id, _, _, _)| id != plugin_id);
    if bits != 0 || zoom.is_some() || sort.is_some() {
        st.client_policies
            .push((plugin_id.to_owned(), bits, zoom, sort));
    }
    let changed_active = st.sync_client_atomics();
    drop(st);
    if changed_active {
        super::v2_backend_policy::mark_bus_sync_dirty();
    }
    Ok(())
}

pub(super) fn set_oneko_config(
    plugin_id: &str,
    enabled: bool,
    speed: f32,
) -> Result<(), HostError> {
    let clean_speed = clamp_speed(sanitize_oneko_speed(speed));
    let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
    st.oneko_configs.retain(|(id, _, _)| id != plugin_id);
    if enabled {
        st.oneko_configs
            .push((plugin_id.to_owned(), true, clean_speed));
    }
    st.sync_oneko_atomics();
    Ok(())
}

pub(super) fn revoke_plugin(plugin_id: &str) {
    let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
    let had_client = st.client_policies.iter().any(|(id, _, _, _)| id == plugin_id);
    let mut changed_active = false;
    if had_client {
        st.client_policies.retain(|(id, _, _, _)| id != plugin_id);
        changed_active = st.sync_client_atomics();
    }
    let had_oneko = st.oneko_configs.iter().any(|(id, _, _)| id == plugin_id);
    if had_oneko {
        st.oneko_configs.retain(|(id, _, _)| id != plugin_id);
        st.sync_oneko_atomics();
    }
    drop(st);
    if changed_active {
        super::v2_backend_policy::mark_bus_sync_dirty();
    }
}

/// Flushes deferred `oneko` overlay configuration updates.
/// Callers must NOT hold `BRIDGE`.
pub(super) fn flush_deferred_oneko_side_effects() {
    if !ONEKO_SYNC_DIRTY.swap(false, Ordering::AcqRel) {
        return;
    }
    let cfg = OnekoConfig {
        enabled: ONEKO_ENABLED.load(Ordering::Acquire),
        speed: f32::from_bits(ONEKO_SPEED_BITS.load(Ordering::Acquire)),
    }
    .sanitized();
    #[cfg(not(test))]
    phencord_backdrop::oneko::set_config(cfg);
    #[cfg(test)]
    TEST_FLUSHED_ONEKO
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(cfg);
}

#[cfg(test)]
pub(crate) fn take_flushed_oneko_for_tests() -> Vec<OnekoConfig> {
    std::mem::take(
        &mut *TEST_FLUSHED_ONEKO
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
    )
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
    let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
    *st = Wave3PolicyStore::default();
    let _ = st.sync_client_atomics();
    st.sync_oneko_atomics();
    drop(st);
    ONEKO_SYNC_DIRTY.store(false, Ordering::Release);
    let _ = take_flushed_oneko_for_tests();
}
