//! Allowlisted global keybind registry, held action-key tracking, and
//! single-use gesture tokens.
//!
//! Strictly excludes printable keys and text so subscribers never receive raw
//! keystrokes, characters, or typing cadence.

use std::{
   collections::BTreeMap,
   ops::{
      BitAnd,
      BitOr,
      BitOrAssign,
   },
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicU32,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

/// Maximum number of keybind chords a single plugin may register.
pub const MAX_KEYBINDS_PER_PLUGIN: usize = 8;

/// Lifetime of a minted single-use gesture token.
pub const GESTURE_TOKEN_TTL: Duration = Duration::from_millis(2_000);

/// Number of unconsumed gesture tokens retained in the anti-replay ring buffer.
pub const GESTURE_TOKEN_SLOTS: usize = 16;

/// Closed allowlist of non-printable navigation, editing, and function keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum KeyCode {
   ArrowUp,
   ArrowDown,
   Escape,
   Backspace,
   Delete,
   Enter,
   Tab,
   F1,
   F2,
   F3,
   F4,
   F5,
   F6,
   F7,
   F8,
   F9,
   F10,
   F11,
   F12,
}

/// Modifier key bitmask (`PLATFORM` maps to Command on macOS and Win on
/// Windows).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModifierMask(u8);

#[allow(dead_code)]
impl ModifierMask {
   pub const NONE: Self = Self(0);
   pub const CTRL: Self = Self(1 << 0);
   pub const SHIFT: Self = Self(1 << 1);
   pub const ALT: Self = Self(1 << 2);
   pub const PLATFORM: Self = Self(1 << 3);
   pub const ALL: Self = Self(Self::CTRL.0 | Self::SHIFT.0 | Self::ALT.0 | Self::PLATFORM.0);

   pub const fn from_bits_truncate(bits: u8) -> Self {
      Self(bits & Self::ALL.0)
   }

   pub const fn bits(self) -> u8 {
      self.0
   }

   pub const fn is_empty(self) -> bool {
      self.0 == 0
   }

   pub const fn contains(self, other: Self) -> bool {
      (self.0 & other.0) == other.0
   }

   pub const fn intersects(self, other: Self) -> bool {
      (self.0 & other.0) != 0
   }

   pub const fn union(self, other: Self) -> Self {
      Self((self.0 | other.0) & Self::ALL.0)
   }

   pub fn set(&mut self, other: Self, pressed: bool) {
      if pressed {
         self.0 |= other.0 & Self::ALL.0;
      } else {
         self.0 &= !other.0;
      }
   }
}

impl BitOr for ModifierMask {
   type Output = Self;

   fn bitor(self, rhs: Self) -> Self {
      self.union(rhs)
   }
}

impl BitOrAssign for ModifierMask {
   fn bitor_assign(&mut self, rhs: Self) {
      self.0 = (self.0 | rhs.0) & Self::ALL.0;
   }
}

impl BitAnd for ModifierMask {
   type Output = Self;

   fn bitand(self, rhs: Self) -> Self {
      Self(self.0 & rhs.0)
   }
}

/// Allowlisted non-printable key paired with its modifier mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyChord {
   pub key:       KeyCode,
   pub modifiers: ModifierMask,
}

impl KeyChord {
   pub const fn new(key: KeyCode, modifiers: ModifierMask) -> Self {
      Self {
         key,
         modifiers: ModifierMask::from_bits_truncate(modifiers.bits()),
      }
   }
}

/// Action keys tracked in [`HELD_ACTION_KEYS`] for click-scoped checks such as
/// Backspace+click message deletion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum HeldActionKey {
   Backspace = 1 << 0,
   Shift     = 1 << 1,
   Ctrl      = 1 << 2,
   Alt       = 1 << 3,
   Platform  = 1 << 4,
}

const MODIFIER_HELD_MASK: u32 = HeldActionKey::Shift as u32
   | HeldActionKey::Ctrl as u32
   | HeldActionKey::Alt as u32
   | HeldActionKey::Platform as u32;

/// Lock-free bitmask of physically held action keys; cleared on focus loss.
pub static HELD_ACTION_KEYS: AtomicU32 = AtomicU32::new(0);

static SENSITIVE_INPUT_DEPTH: AtomicU32 = AtomicU32::new(0);

fn update_atomic_u32(atom: &AtomicU32, mut f: impl FnMut(u32) -> Option<u32>) -> bool {
   let mut cur = atom.load(Ordering::Acquire);
   loop {
      let Some(next) = f(cur) else {
         return false;
      };
      match atom.compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire) {
         Ok(_) => return true,
         Err(actual) => cur = actual,
      }
   }
}

/// Scoped guard that suppresses keybind dispatch while a password or other
/// sensitive input field is active.
#[allow(dead_code)]
pub struct SensitiveInputGuard {
   active: bool,
}

#[allow(dead_code)]
impl SensitiveInputGuard {
   pub fn enter() -> Self {
      Self {
         active: update_atomic_u32(&SENSITIVE_INPUT_DEPTH, |cur| cur.checked_add(1)),
      }
   }
}

impl Drop for SensitiveInputGuard {
   fn drop(&mut self) {
      if self.active {
         let _ = update_atomic_u32(&SENSITIVE_INPUT_DEPTH, |cur| cur.checked_sub(1));
      }
   }
}

/// Returns `true` while any [`SensitiveInputGuard`] is held.
pub fn is_sensitive_input_active() -> bool {
   SENSITIVE_INPUT_DEPTH.load(Ordering::Acquire) != 0
}

/// Opaque single-use token proving a destructive action originated from a
/// recent user keybind or click gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GestureToken(pub u64);

struct GestureSlot {
   plugin_id: String,
   token:     u64,
   minted_at: Instant,
}

struct GestureStore {
   slots: [Option<GestureSlot>; GESTURE_TOKEN_SLOTS],
   head:  usize,
}

impl GestureStore {
   const fn new() -> Self {
      Self {
         slots: [const { None }; GESTURE_TOKEN_SLOTS],
         head:  0,
      }
   }

   fn insert(&mut self, plugin_id: &str, token: u64, now: Instant) {
      self.slots[self.head] = Some(GestureSlot {
         plugin_id: plugin_id.to_owned(),
         token,
         minted_at: now,
      });
      self.head = (self.head + 1) % GESTURE_TOKEN_SLOTS;
   }

   fn consume(&mut self, plugin_id: &str, token: u64, now: Instant) -> bool {
      if token == 0 || plugin_id.is_empty() {
         return false;
      }
      for entry in &mut self.slots {
         // Check ownership before comparing the token so wrong-plugin callers
         // never consume another plugin's slot.
         let matches = entry
            .as_ref()
            .is_some_and(|slot| slot.plugin_id == plugin_id && slot.token == token);
         if matches {
            if let Some(slot) = entry.take() {
               return now.saturating_duration_since(slot.minted_at) < GESTURE_TOKEN_TTL;
            }
         }
      }
      false
   }

   #[cfg(test)]
   fn clear(&mut self) {
      self.slots = [const { None }; GESTURE_TOKEN_SLOTS];
      self.head = 0;
   }
}

const MAX_ZERO_RETRIES: usize = 8;

static GESTURE_STORE: Mutex<GestureStore> = Mutex::new(GestureStore::new());

fn next_nonzero_token() -> Option<u64> {
   let mut buf = [0u8; 8];
   for _ in 0..MAX_ZERO_RETRIES {
      getrandom::getrandom(&mut buf).ok()?;
      let candidate = u64::from_ne_bytes(buf);
      if candidate != 0 {
         return Some(candidate);
      }
   }
   None
}

pub(super) fn mint_gesture_token_at(plugin_id: &str, now: Instant) -> Option<GestureToken> {
   if plugin_id.is_empty() {
      return None;
   }
   let token = next_nonzero_token()?;
   let mut store = GESTURE_STORE.lock().unwrap_or_else(PoisonError::into_inner);
   store.insert(plugin_id, token, now);
   Some(GestureToken(token))
}

pub(super) fn consume_gesture_token_at(plugin_id: &str, token: u64, now: Instant) -> bool {
   if token == 0 || plugin_id.is_empty() {
      return false;
   }
   let mut store = GESTURE_STORE.lock().unwrap_or_else(PoisonError::into_inner);
   store.consume(plugin_id, token, now)
}

/// Mints a `plugin_id`-bound single-use gesture token valid for
/// [`GESTURE_TOKEN_TTL`], returning `None` if `plugin_id` is empty or the OS
/// CSPRNG fails.
pub fn mint_gesture_token(plugin_id: &str) -> Option<GestureToken> {
   mint_gesture_token_at(plugin_id, Instant::now())
}

/// Consumes `token` only if it was recently minted for `plugin_id` and has not
/// expired or been used.
#[allow(dead_code)]
pub fn consume_gesture_token(plugin_id: &str, token: u64) -> bool {
   consume_gesture_token_at(plugin_id, token, Instant::now())
}

/// Callback invoked off-lock when an allowlisted subscribed chord matches.
/// Subscribers mint their own `plugin_id`-bound [`GestureToken`].
pub type DispatchCallback = fn(KeyChord);

#[derive(Default)]
struct RegistryInner {
   by_plugin:         BTreeMap<String, Vec<KeyChord>>,
   subscribed_chords: Vec<KeyChord>,
   dispatch_cb:       Option<DispatchCallback>,
}

impl RegistryInner {
   fn rebuild_subscribed(&mut self) {
      self.subscribed_chords.clear();
      for chords in self.by_plugin.values() {
         for &chord in chords {
            if !self.subscribed_chords.contains(&chord) {
               self.subscribed_chords.push(chord);
            }
         }
      }
   }
}

/// Thread-safe registry mapping plugin IDs to allowlisted keybind chords.
pub struct KeybindRegistry {
   inner:           RwLock<RegistryInner>,
   has_subscribers: AtomicBool,
}

impl Default for KeybindRegistry {
   fn default() -> Self {
      Self::new()
   }
}

#[allow(dead_code)]
impl KeybindRegistry {
   pub const fn new() -> Self {
      Self {
         inner:           RwLock::new(RegistryInner {
            by_plugin:         BTreeMap::new(),
            subscribed_chords: Vec::new(),
            dispatch_cb:       None,
         }),
         has_subscribers: AtomicBool::new(false),
      }
   }

   /// Replaces `plugin_id`'s keybinds atomically; an empty list removes it.
   pub fn set_plugin_keybinds(&self, plugin_id: &str, chords: Vec<KeyChord>) -> Result<(), String> {
      if plugin_id.trim().is_empty() {
         return Err("plugin_id must not be empty".to_owned());
      }
      if chords.len() > MAX_KEYBINDS_PER_PLUGIN {
         return Err(format!(
            "plugin '{plugin_id}' exceeds max {MAX_KEYBINDS_PER_PLUGIN} keybinds (got {})",
            chords.len()
         ));
      }
      let mut normalized = Vec::with_capacity(chords.len());
      for chord in chords {
         let clean = KeyChord::new(chord.key, chord.modifiers);
         if !normalized.contains(&clean) {
            normalized.push(clean);
         }
      }
      let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
      if normalized.is_empty() {
         inner.by_plugin.remove(plugin_id);
      } else {
         inner.by_plugin.insert(plugin_id.to_owned(), normalized);
      }
      inner.rebuild_subscribed();
      self
         .has_subscribers
         .store(!inner.subscribed_chords.is_empty(), Ordering::Release);
      Ok(())
   }

   /// Removes all keybinds registered by `plugin_id`.
   pub fn clear_plugin_keybinds(&self, plugin_id: &str) {
      let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
      if inner.by_plugin.remove(plugin_id).is_some() {
         inner.rebuild_subscribed();
         self
            .has_subscribers
            .store(!inner.subscribed_chords.is_empty(), Ordering::Release);
      }
   }

   /// Lock-free check indicating whether at least one plugin has a keybind.
   #[inline]
   pub fn has_any_subscribers(&self) -> bool {
      self.has_subscribers.load(Ordering::Acquire)
   }

   /// Registers the global dispatch callback invoked on matching chords.
   pub fn set_dispatch_callback(&self, cb: DispatchCallback) {
      let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
      inner.dispatch_cb = Some(cb);
   }

   /// Clears the dispatch callback.
   pub fn clear_dispatch_callback(&self) {
      let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
      inner.dispatch_cb = None;
   }

   fn try_lookup_dispatch(&self, chord: KeyChord) -> Option<DispatchCallback> {
      let inner = self.inner.try_read().ok()?;
      if inner.subscribed_chords.contains(&chord) {
         inner.dispatch_cb
      } else {
         None
      }
   }

   #[cfg(test)]
   fn reset(&self) {
      let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
      inner.by_plugin.clear();
      inner.subscribed_chords.clear();
      inner.dispatch_cb = None;
      self.has_subscribers.store(false, Ordering::Release);
   }
}

static REGISTRY: LazyLock<KeybindRegistry> = LazyLock::new(KeybindRegistry::new);

/// Replaces `plugin_id`'s global keybinds; an empty list removes the plugin.
#[allow(dead_code)]
pub fn set_plugin_keybinds(plugin_id: &str, chords: Vec<KeyChord>) -> Result<(), String> {
   REGISTRY.set_plugin_keybinds(plugin_id, chords)
}

/// Removes all global keybinds registered by `plugin_id`.
#[allow(dead_code)]
pub fn clear_plugin_keybinds(plugin_id: &str) {
   REGISTRY.clear_plugin_keybinds(plugin_id);
}

/// Lock-free fast-path check for whether any plugin subscribes to keybinds.
#[inline]
pub fn has_any_subscribers() -> bool {
   REGISTRY.has_any_subscribers()
}

/// Installs the callback invoked when an allowlisted subscribed chord fires.
#[allow(dead_code)]
pub fn set_dispatch_callback(cb: DispatchCallback) {
   REGISTRY.set_dispatch_callback(cb);
}

/// Clears the global keybind dispatch callback.
#[allow(dead_code)]
pub fn clear_dispatch_callback() {
   REGISTRY.clear_dispatch_callback();
}

fn modifiers_to_held_mask(modifiers: ModifierMask) -> u32 {
   let mut mask = 0u32;
   if modifiers.contains(ModifierMask::SHIFT) {
      mask |= HeldActionKey::Shift as u32;
   }
   if modifiers.contains(ModifierMask::CTRL) {
      mask |= HeldActionKey::Ctrl as u32;
   }
   if modifiers.contains(ModifierMask::ALT) {
      mask |= HeldActionKey::Alt as u32;
   }
   if modifiers.contains(ModifierMask::PLATFORM) {
      mask |= HeldActionKey::Platform as u32;
   }
   mask
}

/// Returns `true` if `key` is currently held down.
#[allow(dead_code)]
#[inline]
pub fn is_action_key_held(key: HeldActionKey) -> bool {
   (HELD_ACTION_KEYS.load(Ordering::Acquire) & (key as u32)) != 0
}

/// Updates the held state for a single [`HeldActionKey`].
#[inline]
pub fn set_action_key_held(key: HeldActionKey, held: bool) {
   let bit = key as u32;
   let cur = HELD_ACTION_KEYS.load(Ordering::Acquire);
   if ((cur & bit) != 0) == held {
      return;
   }
   if held {
      HELD_ACTION_KEYS.fetch_or(bit, Ordering::Release);
   } else {
      HELD_ACTION_KEYS.fetch_and(!bit, Ordering::Release);
   }
}

/// Clears all tracked held action keys (e.g., on focus loss or deactivation).
#[cfg_attr(
   not(any(target_os = "macos", target_os = "windows", test)),
   allow(dead_code)
)]
#[inline]
pub fn clear_all_held_keys() {
   HELD_ACTION_KEYS.store(0, Ordering::Release);
}

/// Updates modifier bits in [`HELD_ACTION_KEYS`] without disturbing
/// `Backspace`.
#[inline]
pub fn handle_os_flags_changed(modifiers: ModifierMask) {
   let new_mods = modifiers_to_held_mask(modifiers);
   let cur = HELD_ACTION_KEYS.load(Ordering::Acquire);
   if (cur & MODIFIER_HELD_MASK) == new_mods {
      return;
   }
   let _ = update_atomic_u32(&HELD_ACTION_KEYS, |v| {
      Some((v & !MODIFIER_HELD_MASK) | new_mods)
   });
}

/// Records held-key state for an OS key-down event without dispatching
/// keybinds.
#[inline]
pub(super) fn record_os_key_down(key: KeyCode, modifiers: ModifierMask) {
   if key == KeyCode::Backspace {
      set_action_key_held(HeldActionKey::Backspace, true);
   }
   handle_os_flags_changed(modifiers);
}

/// Dispatches an allowlisted chord if subscribed and not suppressed by input,
/// sensitive-field, or Settings focus guards.
pub(super) fn dispatch_os_key_down(chord: KeyChord) -> bool {
   if !has_any_subscribers() {
      return false;
   }
   if super::has_any_focus() || is_sensitive_input_active() || crate::settings::is_open() {
      return false;
   }
   let clean = KeyChord::new(chord.key, chord.modifiers);
   let Some(cb) = REGISTRY.try_lookup_dispatch(clean) else {
      return false;
   };
   let _ = catch_unwind(AssertUnwindSafe(|| cb(clean)));
   true
}

/// Handles an OS key-down event: updates held state and dispatches if eligible.
#[allow(dead_code)]
pub fn handle_os_key_down(chord: KeyChord) -> bool {
   record_os_key_down(chord.key, chord.modifiers);
   dispatch_os_key_down(chord)
}

/// Handles an OS key-up event for an allowlisted key.
#[cfg_attr(
   not(any(target_os = "macos", target_os = "windows", test)),
   allow(dead_code)
)]
#[inline]
pub fn handle_os_key_up(key: KeyCode) {
   if key == KeyCode::Backspace {
      set_action_key_held(HeldActionKey::Backspace, false);
   }
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   REGISTRY.reset();
   clear_all_held_keys();
   SENSITIVE_INPUT_DEPTH.store(0, Ordering::Release);
   GESTURE_STORE
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
}
