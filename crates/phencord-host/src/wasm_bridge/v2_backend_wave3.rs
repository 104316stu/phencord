//! Decoupled bridge connecting `native_input::keybinds` to active WASM v0.2
//! plugins with click-scoped held-key oracle protection.

#![forbid(unsafe_code)]

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::{LazyLock, PoisonError, RwLock};

use phencord_sdk::types::HostError;
use phencord_sdk::types_v2_wave3::{
    ChordKey, HeldActionKey, KeyChord, KeyModifiers, KeybindEvent,
};
use phencord_wasm_host::security_v2_wave3::validate_keybinds;

use crate::native_input::keybinds::{
    self, HeldActionKey as HostHeldKey, KeyChord as HostKeyChord, KeyCode as HostKeyCode,
    ModifierMask,
};

static KEYBIND_SUBS: LazyLock<RwLock<BTreeMap<String, Vec<HostKeyChord>>>> =
    LazyLock::new(|| RwLock::new(BTreeMap::new()));

thread_local! {
    static MOUSE_ACTION_SCOPE_DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// Scoped guard enabling `is-action-key-held` strictly inside active
/// `on-ui-mouse-action` execution (blocks background polling as a keylogger).
pub(super) struct MouseActionScopeGuard;

impl Drop for MouseActionScopeGuard {
    fn drop(&mut self) {
        MOUSE_ACTION_SCOPE_DEPTH.with(|c| c.set(c.get().saturating_sub(1)));
    }
}

pub(super) fn enter_mouse_action_scope() -> MouseActionScopeGuard {
    MOUSE_ACTION_SCOPE_DEPTH.with(|c| c.set(c.get().saturating_add(1)));
    MouseActionScopeGuard
}

fn chord_key_to_host(key: ChordKey) -> HostKeyCode {
    match key {
        ChordKey::ArrowUp => HostKeyCode::ArrowUp,
        ChordKey::ArrowDown => HostKeyCode::ArrowDown,
        ChordKey::Escape => HostKeyCode::Escape,
        ChordKey::Backspace => HostKeyCode::Backspace,
        ChordKey::Delete => HostKeyCode::Delete,
        ChordKey::Enter => HostKeyCode::Enter,
        ChordKey::Tab => HostKeyCode::Tab,
        ChordKey::F1 => HostKeyCode::F1,
        ChordKey::F2 => HostKeyCode::F2,
        ChordKey::F3 => HostKeyCode::F3,
        ChordKey::F4 => HostKeyCode::F4,
        ChordKey::F5 => HostKeyCode::F5,
        ChordKey::F6 => HostKeyCode::F6,
        ChordKey::F7 => HostKeyCode::F7,
        ChordKey::F8 => HostKeyCode::F8,
        ChordKey::F9 => HostKeyCode::F9,
        ChordKey::F10 => HostKeyCode::F10,
        ChordKey::F11 => HostKeyCode::F11,
        ChordKey::F12 => HostKeyCode::F12,
    }
}

fn chord_key_from_host(key: HostKeyCode) -> ChordKey {
    match key {
        HostKeyCode::ArrowUp => ChordKey::ArrowUp,
        HostKeyCode::ArrowDown => ChordKey::ArrowDown,
        HostKeyCode::Escape => ChordKey::Escape,
        HostKeyCode::Backspace => ChordKey::Backspace,
        HostKeyCode::Delete => ChordKey::Delete,
        HostKeyCode::Enter => ChordKey::Enter,
        HostKeyCode::Tab => ChordKey::Tab,
        HostKeyCode::F1 => ChordKey::F1,
        HostKeyCode::F2 => ChordKey::F2,
        HostKeyCode::F3 => ChordKey::F3,
        HostKeyCode::F4 => ChordKey::F4,
        HostKeyCode::F5 => ChordKey::F5,
        HostKeyCode::F6 => ChordKey::F6,
        HostKeyCode::F7 => ChordKey::F7,
        HostKeyCode::F8 => ChordKey::F8,
        HostKeyCode::F9 => ChordKey::F9,
        HostKeyCode::F10 => ChordKey::F10,
        HostKeyCode::F11 => ChordKey::F11,
        HostKeyCode::F12 => ChordKey::F12,
    }
}

fn key_chord_to_host(chord: KeyChord) -> HostKeyChord {
    HostKeyChord::new(
        chord_key_to_host(chord.key),
        ModifierMask::from_bits_truncate(chord.modifiers.bits()),
    )
}

fn key_chord_from_host(chord: HostKeyChord) -> KeyChord {
    KeyChord {
        key: chord_key_from_host(chord.key),
        modifiers: KeyModifiers::from_bits_truncate(chord.modifiers.bits()),
    }
}

fn held_key_to_host(key: HeldActionKey) -> HostHeldKey {
    match key {
        HeldActionKey::Backspace => HostHeldKey::Backspace,
        HeldActionKey::Shift => HostHeldKey::Shift,
        HeldActionKey::Ctrl => HostHeldKey::Ctrl,
        HeldActionKey::Alt => HostHeldKey::Alt,
        HeldActionKey::Meta => HostHeldKey::Platform,
    }
}

pub(super) fn set_keybinds(plugin_id: &str, chords: &[KeyChord]) -> Result<(), HostError> {
    let validated = validate_keybinds(chords)?;
    let host_chords: Vec<HostKeyChord> = validated.into_iter().map(key_chord_to_host).collect();
    keybinds::set_plugin_keybinds(plugin_id, host_chords.clone())
        .map_err(|_| HostError::InvalidArgument)?;
    let mut subs = KEYBIND_SUBS.write().unwrap_or_else(PoisonError::into_inner);
    if host_chords.is_empty() {
        subs.remove(plugin_id);
    } else {
        subs.insert(plugin_id.to_owned(), host_chords);
    }
    Ok(())
}

pub(super) fn clear_plugin_keybinds(plugin_id: &str) {
    let mut subs = KEYBIND_SUBS.write().unwrap_or_else(PoisonError::into_inner);
    subs.remove(plugin_id);
    drop(subs);
    keybinds::clear_plugin_keybinds(plugin_id);
}

pub(super) fn is_action_key_held(_plugin_id: &str, key: HeldActionKey) -> Result<bool, HostError> {
    if MOUSE_ACTION_SCOPE_DEPTH.with(Cell::get) == 0 {
        return Ok(false);
    }
    Ok(keybinds::is_action_key_held(held_key_to_host(key)))
}

fn on_os_keybind(chord: HostKeyChord) {
    let subscribers: Vec<String> = {
        let subs = KEYBIND_SUBS.read().unwrap_or_else(PoisonError::into_inner);
        subs.iter()
            .filter(|(_, list)| list.contains(&chord))
            .map(|(id, _)| id.clone())
            .collect()
    };
    let sdk_chord = key_chord_from_host(chord);
    for plugin_id in subscribers {
        let Some(tok) = keybinds::mint_gesture_token(&plugin_id) else {
            log::warn!(
                "keybinds: OS CSPRNG unavailable; dropping gesture dispatch for '{plugin_id}'"
            );
            continue;
        };
        let ev = KeybindEvent {
            chord: sdk_chord,
            gesture_token: tok.0,
        };
        super::v2_dispatch::dispatch_keybind(&plugin_id, &ev);
    }
}

pub(super) fn register_keybind_dispatch() {
    keybinds::set_dispatch_callback(on_os_keybind);
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
    let ids: Vec<String> = {
        let mut subs = KEYBIND_SUBS.write().unwrap_or_else(PoisonError::into_inner);
        let keys = subs.keys().cloned().collect();
        subs.clear();
        keys
    };
    for id in ids {
        keybinds::clear_plugin_keybinds(&id);
    }
    MOUSE_ACTION_SCOPE_DEPTH.with(|c| c.set(0));
}
