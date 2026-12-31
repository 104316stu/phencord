//! Lock-free atomic fast-path flags, revocable per-plugin v0.2 registries,
//! in-flight request handles, and pluggable callback sinks for `wasm_v2_io`.

#![forbid(unsafe_code)]
// Glue entrypoints consumed by `wasm_bridge` after Stage 0C-1 merges.
#![cfg_attr(not(test), allow(dead_code))]

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
      HashMap,
      VecDeque,
   },
   sync::{
      Arc,
      LazyLock,
      Mutex,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicU32,
         AtomicU64,
         Ordering,
      },
   },
};

use phencord_sdk::{
   types::{
      HostError,
      UiActionEvent,
   },
   types_v2_rest::{
      AttachmentPayload,
      PickerSendEvent,
      PickerVerdict,
      RestInterceptEvent,
      RestResponse,
      StoreSnapshotEntry,
      UploadFilenamePolicy,
   },
   types_v2_ui::{
      DynamicMenuItem,
      MenuKind,
      MenuTarget,
      UiMouseEvent,
      UiMouseVerdict,
      UiNodeSnapshot,
      UiOp,
      UiTarget,
      UiTextOp,
      UiTextSnapshot,
   },
};
use phencord_wasm_host::security_v2::MAX_IN_FLIGHT_REQUESTS;

const MAX_MOUSE_SLOTS_PER_PLUGIN: usize = 256;

pub(crate) type OnUiCallback = Arc<dyn Fn(&str, &UiNodeSnapshot) -> Vec<UiOp> + Send + Sync>;
pub(crate) type OnUiTextCallback =
   Arc<dyn Fn(&str, &UiTextSnapshot) -> Vec<UiTextOp> + Send + Sync>;
pub(crate) type OnUiActionCallback = Arc<dyn Fn(&str, &UiActionEvent) + Send + Sync>;
pub(crate) type OnUiMouseCallback =
   Arc<dyn Fn(&str, &UiMouseEvent) -> UiMouseVerdict + Send + Sync>;
pub(crate) type HasUiMouseGrantCallback = Arc<dyn Fn(&str) -> bool + Send + Sync>;
pub(crate) type BuildMenuCallback =
   Arc<dyn Fn(&str, &MenuTarget) -> Vec<DynamicMenuItem> + Send + Sync>;
pub(crate) type OnMenuClickCallback = Arc<dyn Fn(&str, &str, &MenuTarget) + Send + Sync>;
pub(crate) type OnPickerSendCallback =
   Arc<dyn Fn(&str, &PickerSendEvent) -> PickerVerdict + Send + Sync>;
pub(crate) type RewriteFilenameCallback = Arc<dyn Fn(&str, &str) -> Option<String> + Send + Sync>;
pub(crate) type OnRestResponseCallback =
   Arc<dyn Fn(&str, u64, Result<RestResponse, HostError>) + Send + Sync>;
pub(crate) type OnRestInterceptCallback = Arc<dyn Fn(&str, &Arc<RestInterceptEvent>) + Send + Sync>;
pub(crate) type OnAttachmentResponseCallback =
   Arc<dyn Fn(&str, u64, Result<AttachmentPayload, HostError>) + Send + Sync>;
pub(crate) type OnStoreResponseCallback =
   Arc<dyn Fn(&str, u64, Result<Vec<StoreSnapshotEntry>, HostError>) + Send + Sync>;
pub(crate) type OnComposerTextCallback = Arc<dyn Fn(&str, u64, Option<String>) + Send + Sync>;
pub(crate) type OnVisibleChannelCallback = Arc<dyn Fn(&str, u64, Option<String>) + Send + Sync>;

/// Pluggable dispatch callbacks registered by `wasm_bridge` after Stage 0C-1
/// merges (or by unit tests).
#[derive(Clone, Default)]
pub(crate) struct IoCallbacks {
   pub(crate) on_ui:                     Option<OnUiCallback>,
   pub(crate) on_ui_text:                Option<OnUiTextCallback>,
   pub(crate) on_ui_action:              Option<OnUiActionCallback>,
   pub(crate) on_ui_mouse_action:        Option<OnUiMouseCallback>,
   pub(crate) has_ui_mouse_grant:        Option<HasUiMouseGrantCallback>,
   pub(crate) has_message_actions_grant: Option<HasUiMouseGrantCallback>,
   pub(crate) build_menu_items:          Option<BuildMenuCallback>,
   pub(crate) on_menu_click:             Option<OnMenuClickCallback>,
   pub(crate) on_picker_send:            Option<OnPickerSendCallback>,
   pub(crate) rewrite_upload_name:       Option<RewriteFilenameCallback>,
   pub(crate) on_rest_response:          Option<OnRestResponseCallback>,
   pub(crate) on_rest_intercept:         Option<OnRestInterceptCallback>,
   pub(crate) on_attachment_response:    Option<OnAttachmentResponseCallback>,
   pub(crate) on_store_response:         Option<OnStoreResponseCallback>,
   #[allow(dead_code)]
   pub(crate) on_composer_text:          Option<OnComposerTextCallback>,
   pub(crate) on_visible_channel:        Option<OnVisibleChannelCallback>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RequestKind {
   Rest,
   Attachment,
   Download,
   StoreRead,
   #[allow(dead_code)]
   ComposerText,
   VisibleChannel,
}

pub(crate) struct InFlightRequest {
   pub(crate) plugin_id: String,
   pub(crate) cancelled: Arc<AtomicBool>,
   #[allow(dead_code)]
   pub(crate) kind:      RequestKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ActionKind {
   UiAction,
   UiMouse,
}

#[derive(Clone, Debug)]
pub(crate) struct BoundMouseAction {
   pub(crate) kind:         ActionKind,
   pub(crate) plugin_id:    String,
   pub(crate) action_id:    String,
   pub(crate) target_id:    Option<String>,
   pub(crate) payload_json: Option<String>,
   pub(crate) button:       phencord_sdk::types_v2_ui::MouseButton,
   pub(crate) phase:        phencord_sdk::types_v2_ui::DispatchPhase,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct MouseSlotKey {
   kind:         ActionKind,
   action_id:    String,
   target_id:    Option<String>,
   payload_json: Option<String>,
   button:       u8,
   phase:        u8,
}

#[derive(Default)]
struct PluginMouseSlots {
   key_to_slot: HashMap<MouseSlotKey, u64>,
   lru_order:   VecDeque<u64>,
}

fn wit_button_tag(button: phencord_sdk::types_v2_ui::MouseButton) -> u8 {
   match button {
      phencord_sdk::types_v2_ui::MouseButton::Left => 0,
      phencord_sdk::types_v2_ui::MouseButton::Right => 1,
      phencord_sdk::types_v2_ui::MouseButton::Middle => 2,
   }
}

fn wit_phase_tag(phase: phencord_sdk::types_v2_ui::DispatchPhase) -> u8 {
   match phase {
      phencord_sdk::types_v2_ui::DispatchPhase::Capture => 0,
      phencord_sdk::types_v2_ui::DispatchPhase::Bubble => 1,
   }
}

fn mouse_slot_key(action: &BoundMouseAction) -> MouseSlotKey {
   MouseSlotKey {
      kind:         action.kind,
      action_id:    action.action_id.clone(),
      target_id:    action.target_id.clone(),
      payload_json: action.payload_json.clone(),
      button:       wit_button_tag(action.button),
      phase:        wit_phase_tag(action.phase),
   }
}

#[derive(Default)]
pub(crate) struct IoState {
   pub(crate) ui_targets:         BTreeMap<String, Vec<UiTarget>>,
   pub(crate) ui_text_scopes:     BTreeMap<String, Vec<UiTarget>>,
   pub(crate) menu_contributors:  BTreeMap<String, Vec<MenuKind>>,
   pub(crate) picker_policies:    BTreeMap<String, (bool, bool)>,
   pub(crate) upload_policies:    BTreeMap<String, UploadFilenamePolicy>,
   pub(crate) upload_callbacks:   BTreeSet<String>,
   pub(crate) rest_subscriptions: BTreeMap<String, u32>,
   awaited_rest_readers:          BTreeSet<String>,
   pub(crate) in_flight:          BTreeMap<u64, InFlightRequest>,
   mouse_slots:                   HashMap<u64, BoundMouseAction>,
   mouse_by_plugin:               BTreeMap<String, PluginMouseSlots>,
}

static STATE: LazyLock<Mutex<IoState>> = LazyLock::new(|| Mutex::new(IoState::default()));
static CALLBACKS: LazyLock<RwLock<IoCallbacks>> =
   LazyLock::new(|| RwLock::new(IoCallbacks::default()));
static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_MOUSE_SLOT: AtomicU64 = AtomicU64::new(1);

// Lock-free fast-path flags: zero overhead on Discord's hot loops when false/0.
static HAS_UI_TARGETS: AtomicBool = AtomicBool::new(false);
static HAS_UI_TEXT_SCOPES: AtomicBool = AtomicBool::new(false);
static HAS_MENU_CONTRIBUTORS: AtomicBool = AtomicBool::new(false);
static HAS_MENU_P1_CONTRIBUTORS: AtomicBool = AtomicBool::new(false);
static HAS_MENU_P2_CONTRIBUTORS: AtomicBool = AtomicBool::new(false);
static HAS_EXPR_PICKER_CONTRIBUTORS: AtomicBool = AtomicBool::new(false);
static HAS_PICKER_GIF: AtomicBool = AtomicBool::new(false);
static HAS_PICKER_STICKER: AtomicBool = AtomicBool::new(false);
static HAS_UPLOAD_FILENAME_POLICY: AtomicBool = AtomicBool::new(false);
static HAS_UPLOAD_FILENAME_CALLBACK: AtomicBool = AtomicBool::new(false);
static SUBSCRIBED_REST_CLASSES: AtomicU32 = AtomicU32::new(0);

#[cfg(test)]
pub(crate) use super::deferred::dirty_io_flags_for_tests;
pub(crate) use super::deferred::{
   IO_DIRTY_BUS_RESYNC,
   IO_DIRTY_MENUS_EXPR_PICKER,
   IO_DIRTY_MENUS_P1,
   IO_DIRTY_MENUS_P2,
   IO_DIRTY_REST_SYNC,
   IO_DIRTY_UI_REFRESH,
   IO_DIRTY_UI_SYNC,
   flush_deferred_io_side_effects,
   mark_io_dirty,
};

#[inline]
pub(crate) fn has_ui_targets() -> bool {
   HAS_UI_TARGETS.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn has_ui_text_scopes() -> bool {
   HAS_UI_TEXT_SCOPES.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn has_any_ui_hook() -> bool {
   has_ui_targets() || has_ui_text_scopes()
}

#[inline]
pub(crate) fn has_menu_contributors() -> bool {
   HAS_MENU_CONTRIBUTORS.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn has_menu_p1_contributors() -> bool {
   HAS_MENU_P1_CONTRIBUTORS.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn has_menu_p2_contributors() -> bool {
   HAS_MENU_P2_CONTRIBUTORS.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn has_expr_picker_contributors() -> bool {
   HAS_EXPR_PICKER_CONTRIBUTORS.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn wants_gif_picker() -> bool {
   HAS_PICKER_GIF.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn wants_sticker_picker() -> bool {
   HAS_PICKER_STICKER.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn has_picker_intercept() -> bool {
   wants_gif_picker() || wants_sticker_picker()
}

#[inline]
pub(crate) fn has_upload_filename_policy() -> bool {
   HAS_UPLOAD_FILENAME_POLICY.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn has_upload_filename_callback() -> bool {
   HAS_UPLOAD_FILENAME_CALLBACK.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn has_upload_filename_hook() -> bool {
   has_upload_filename_policy() || has_upload_filename_callback()
}

#[inline]
pub(crate) fn subscribed_rest_classes() -> u32 {
   SUBSCRIBED_REST_CLASSES.load(Ordering::Relaxed)
}

pub(crate) fn lock_state() -> std::sync::MutexGuard<'static, IoState> {
   STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn callbacks() -> IoCallbacks {
   CALLBACKS
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
}

/// Returns whether `plugin_id` is allowed to attach or receive UI mouse
/// listeners. Delegates to `has_ui_mouse_grant` when registered; otherwise
/// leaves enforcement to Stage 0C-1's `GrantV2::UiTapMouse` callback gate.
pub(crate) fn plugin_allows_ui_mouse(plugin_id: &str) -> bool {
   match callbacks().has_ui_mouse_grant {
      Some(f) => f(plugin_id),
      None => true,
   }
}

/// Returns whether `plugin_id` holds `GrantV2::MessageActions`. Fails closed
/// (`false`) when no grant callback is registered so gesture tokens are never
/// minted without explicit host grant verification.
pub(crate) fn plugin_allows_message_actions(plugin_id: &str) -> bool {
   match callbacks().has_message_actions_grant {
      Some(f) => f(plugin_id),
      None => false,
   }
}

/// Replaces all pluggable dispatch callbacks (called once by `wasm_bridge`
/// after Stage 0C-1 merges, or by tests).
#[allow(dead_code)]
pub(crate) fn set_callbacks(next: IoCallbacks) {
   *CALLBACKS.write().unwrap_or_else(PoisonError::into_inner) = next;
}

/// Updates `CALLBACKS` atomically via closure `f`.
#[allow(dead_code)]
pub(crate) fn update_callbacks(f: impl FnOnce(&mut IoCallbacks)) {
   let mut guard = CALLBACKS.write().unwrap_or_else(PoisonError::into_inner);
   f(&mut guard);
}

pub(super) fn menu_kind_is_pipeline1(kind: MenuKind) -> bool {
   matches!(
      kind,
      MenuKind::Role
         | MenuKind::SearchResult
         | MenuKind::Guild
         | MenuKind::Message
         | MenuKind::Channel
         | MenuKind::ChatImage
   )
}

pub(super) fn menu_kind_is_pipeline2(kind: MenuKind) -> bool {
   matches!(
      kind,
      MenuKind::User | MenuKind::MediaViewer | MenuKind::ExpressionPicker
   )
}

pub(super) fn publish_ui_table(st: &IoState) {
   super::ui_table::publish(&st.ui_targets, &st.ui_text_scopes);
}

pub(super) fn publish_flags(st: &IoState) -> u32 {
   HAS_UI_TARGETS.store(!st.ui_targets.is_empty(), Ordering::Release);
   HAS_UI_TEXT_SCOPES.store(!st.ui_text_scopes.is_empty(), Ordering::Release);
   let has_menu = !st.menu_contributors.is_empty();
   let has_p1 = st
      .menu_contributors
      .values()
      .any(|kinds| kinds.iter().any(|&k| menu_kind_is_pipeline1(k)));
   let has_p2 = st
      .menu_contributors
      .values()
      .any(|kinds| kinds.iter().any(|&k| menu_kind_is_pipeline2(k)));
   let has_expr_picker = st
      .menu_contributors
      .values()
      .any(|kinds| kinds.contains(&MenuKind::ExpressionPicker));
   HAS_MENU_CONTRIBUTORS.store(has_menu, Ordering::Release);
   HAS_MENU_P1_CONTRIBUTORS.store(has_p1, Ordering::Release);
   HAS_MENU_P2_CONTRIBUTORS.store(has_p2, Ordering::Release);
   HAS_EXPR_PICKER_CONTRIBUTORS.store(has_expr_picker, Ordering::Release);
   let want_gif = st.picker_policies.values().any(|&(g, _)| g);
   let want_sticker = st.picker_policies.values().any(|&(_, s)| s);
   HAS_PICKER_GIF.store(want_gif, Ordering::Release);
   HAS_PICKER_STICKER.store(want_sticker, Ordering::Release);
   HAS_UPLOAD_FILENAME_POLICY.store(
      st.upload_policies.values().any(|p| p.anonymise_by_default),
      Ordering::Release,
   );
   HAS_UPLOAD_FILENAME_CALLBACK.store(!st.upload_callbacks.is_empty(), Ordering::Release);
   let mut combined = st.rest_subscriptions.values().fold(0u32, |acc, &m| acc | m);
   if !st.awaited_rest_readers.is_empty() {
      combined |= crate::rest_intercept::ALL_CLASSES_MASK;
   }
   SUBSCRIBED_REST_CLASSES.store(combined, Ordering::Release);
   combined
}

/// Names the plugins that may read REST answers and do not run yet. What they
/// will subscribe to is not known, so they get everything until they do.
pub(crate) fn set_awaited_rest_readers(plugin_ids: BTreeSet<String>) {
   let mut st = lock_state();
   if st.awaited_rest_readers == plugin_ids {
      return;
   }
   st.awaited_rest_readers = plugin_ids;
   let before = subscribed_rest_classes();
   if publish_flags(&st) != before {
      mark_io_dirty(IO_DIRTY_REST_SYNC);
   }
}

/// Allocates a new plugin-owned in-flight request handle, enforcing
/// `MAX_IN_FLIGHT_REQUESTS` per plugin.
pub(crate) fn alloc_request(
   plugin_id: &str,
   kind: RequestKind,
) -> Result<(u64, Arc<AtomicBool>), HostError> {
   let mut st = lock_state();
   let owned_count = st
      .in_flight
      .values()
      .filter(|entry| entry.plugin_id == plugin_id)
      .count();
   if owned_count >= MAX_IN_FLIGHT_REQUESTS {
      return Err(HostError::LimitExceeded);
   }
   let req_id = NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed);
   let cancelled = Arc::new(AtomicBool::new(false));
   st.in_flight.insert(req_id, InFlightRequest {
      plugin_id: plugin_id.to_owned(),
      cancelled: Arc::clone(&cancelled),
      kind,
   });
   Ok((req_id, cancelled))
}

/// Marks an in-flight request cancelled and removes it. Returns
/// `PermissionDenied` if owned by another plugin, or `Ok(())` if already done.
pub(crate) fn cancel_request(plugin_id: &str, req_id: u64) -> Result<(), HostError> {
   let mut st = lock_state();
   if let Some(existing) = st.in_flight.get(&req_id) {
      if existing.plugin_id != plugin_id {
         return Err(HostError::PermissionDenied);
      }
      existing.cancelled.store(true, Ordering::Release);
      st.in_flight.remove(&req_id);
   }
   Ok(())
}

/// Completes and removes `req_id`, returning `true` iff it was still tracked,
/// owned by `plugin_id`, and not cancelled.
pub(crate) fn finish_request(req_id: u64, plugin_id: &str) -> bool {
   let mut st = lock_state();
   let Some(entry) = st.in_flight.remove(&req_id) else {
      return false;
   };
   entry.plugin_id == plugin_id && !entry.cancelled.load(Ordering::Acquire)
}

/// Drops a queued/unstarted request handle without firing any callback.
pub(crate) fn abort_request(req_id: u64) {
   let mut st = lock_state();
   if let Some(entry) = st.in_flight.remove(&req_id) {
      entry.cancelled.store(true, Ordering::Release);
   }
}

/// Registers or reuses a content-addressed per-plugin mouse/button action slot
/// (bounded LRU per plugin so one plugin cannot evict another's live slots,
/// and repeated layout frames reuse the exact same `slot_id`).
pub(crate) fn register_mouse_action(action: BoundMouseAction) -> u64 {
   let mut st = lock_state();
   let IoState {
      mouse_slots,
      mouse_by_plugin,
      ..
   } = &mut *st;
   let key = mouse_slot_key(&action);
   let ps = mouse_by_plugin.entry(action.plugin_id.clone()).or_default();
   if let Some(&slot_id) = ps.key_to_slot.get(&key) {
      if ps.lru_order.back() != Some(&slot_id) {
         if let Some(pos) = ps.lru_order.iter().position(|&id| id == slot_id) {
            ps.lru_order.remove(pos);
         }
         ps.lru_order.push_back(slot_id);
      }
      return slot_id;
   }
   while ps.lru_order.len() >= MAX_MOUSE_SLOTS_PER_PLUGIN {
      let Some(oldest) = ps.lru_order.pop_front() else {
         break;
      };
      if let Some(old_action) = mouse_slots.remove(&oldest) {
         ps.key_to_slot.remove(&mouse_slot_key(&old_action));
      }
   }
   let slot_id = NEXT_MOUSE_SLOT.fetch_add(1, Ordering::Relaxed);
   ps.key_to_slot.insert(key, slot_id);
   ps.lru_order.push_back(slot_id);
   mouse_slots.insert(slot_id, action);
   slot_id
}

pub(crate) fn lookup_mouse_action(slot_id: u64) -> Option<BoundMouseAction> {
   lock_state().mouse_slots.get(&slot_id).cloned()
}

#[cfg(test)]
pub(crate) fn mouse_slot_count_for_plugin(plugin_id: &str) -> usize {
   lock_state()
      .mouse_by_plugin
      .get(plugin_id)
      .map_or(0, |ps| ps.lru_order.len())
}

pub(crate) fn subscribed_plugins_for_bit(bit: u32) -> Vec<String> {
   let st = lock_state();
   let subscribed = st
      .rest_subscriptions
      .iter()
      .filter(|&(_, &mask)| (mask & bit) != 0)
      .map(|(id, _)| id);
   let awaited = st
      .awaited_rest_readers
      .iter()
      .filter(|id| !st.rest_subscriptions.contains_key(*id));
   subscribed.chain(awaited).cloned().collect()
}

pub(crate) fn is_menu_contributor_active(plugin_id: &str, kind: MenuKind) -> bool {
   lock_state()
      .menu_contributors
      .get(plugin_id)
      .is_some_and(|kinds| kinds.contains(&kind))
}

/// Deterministically revokes every v0.2 UI/menu/composer/REST registration and
/// cancels all in-flight requests owned by `plugin_id`.
pub(crate) fn revoke_plugin(plugin_id: &str) {
   crate::sidebar_collapse::clear_plugin(plugin_id);
   super::http_fetch::revoke_http_plugin(plugin_id);
   let (prev_combined, combined, had_ui) = {
      let mut st = lock_state();
      let had_targets = st.ui_targets.remove(plugin_id).is_some();
      let had_scopes = st.ui_text_scopes.remove(plugin_id).is_some();
      let had_ui = had_targets || had_scopes;
      st.menu_contributors.remove(plugin_id);
      st.picker_policies.remove(plugin_id);
      st.upload_policies.remove(plugin_id);
      st.upload_callbacks.remove(plugin_id);
      st.rest_subscriptions.remove(plugin_id);
      st.in_flight.retain(|_, req| {
         if req.plugin_id == plugin_id {
            req.cancelled.store(true, Ordering::Release);
            false
         } else {
            true
         }
      });
      if let Some(ps) = st.mouse_by_plugin.remove(plugin_id) {
         for slot_id in ps.lru_order {
            st.mouse_slots.remove(&slot_id);
         }
      }
      if had_ui {
         publish_ui_table(&st);
      }
      let prev_combined = subscribed_rest_classes();
      let combined = publish_flags(&st);
      (prev_combined, combined, had_ui)
   };
   let mut dirty = 0u8;
   if combined != prev_combined {
      dirty |= IO_DIRTY_REST_SYNC;
   }
   if had_ui {
      dirty |= IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH;
   }
   mark_io_dirty(dirty);
}

/// Dispatches an async REST response to the registered callback sink.
pub(crate) fn dispatch_rest_response(
   plugin_id: &str,
   req_id: u64,
   res: Result<RestResponse, HostError>,
) {
   if let Some(cb) = callbacks().on_rest_response {
      cb(plugin_id, req_id, res);
   }
}

/// Dispatches an async CDN attachment response to the registered callback sink.
pub(crate) fn dispatch_attachment_response(
   plugin_id: &str,
   req_id: u64,
   res: Result<AttachmentPayload, HostError>,
) {
   if let Some(cb) = callbacks().on_attachment_response {
      cb(plugin_id, req_id, res);
   }
}

/// Dispatches an async store snapshot response to the registered callback sink.
pub(crate) fn dispatch_store_response(
   plugin_id: &str,
   req_id: u64,
   res: Result<Vec<StoreSnapshotEntry>, HostError>,
) {
   if let Some(cb) = callbacks().on_store_response {
      cb(plugin_id, req_id, res);
   }
}

/// Dispatches an async composer text response to the registered callback sink.
#[allow(dead_code)]
pub(crate) fn dispatch_composer_text(plugin_id: &str, req_id: u64, text: Option<String>) {
   if let Some(cb) = callbacks().on_composer_text {
      cb(plugin_id, req_id, text);
   }
}

/// Dispatches an async visible channel response to the registered callback
/// sink.
pub(crate) fn dispatch_visible_channel(plugin_id: &str, req_id: u64, channel_id: Option<String>) {
   if let Some(cb) = callbacks().on_visible_channel {
      cb(plugin_id, req_id, channel_id);
   }
}

/// Shared with `THEME_TEST_LOCK` because `wasm_bridge::reset_for_tests()`
/// (called by `THEME_TEST_LOCK` holders) resets `wasm_v2_io` and
/// `v2_policy_wave3` state. Lock order: `INPUT_TEST_LOCK` before
/// `THEME_TEST_LOCK` / `TEST_LOCK`.
#[cfg(test)]
pub(crate) use crate::plugins::api::THEME_TEST_LOCK as TEST_LOCK;

#[cfg(test)]
pub(crate) fn reset_for_tests() {
   super::deferred::clear_dirty_for_tests();
   {
      let mut st = lock_state();
      for req in st.in_flight.values() {
         req.cancelled.store(true, Ordering::Release);
      }
      *st = IoState::default();
      publish_ui_table(&st);
      let combined = publish_flags(&st);
      drop(st);
      super::deferred::sync_rest_mask(combined);
   }
   *CALLBACKS.write().unwrap_or_else(PoisonError::into_inner) = IoCallbacks::default();
}
