//! Bridge connecting `ui_tap` layout/text detours to `wasm_v2_io` via a
//! thread-local cached immutable [`WasmUiTable`] (zero `STATE.lock()` and zero
//! heap allocations on non-matching `Div` and text nodes).

use std::{
   cell::Cell,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::Arc,
   time::{
      Duration,
      Instant,
   },
};

use phencord_sdk::types_v2_ui::{
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
};
use phencord_wasm_host::security_v2_ops::MAX_UI_ANCESTORS;

use super::{
   super::{
      TapSyms,
      node::UiNode,
      raw::IdPath,
      table::{
         Hit,
         Learned,
         MAX_PARENT_LEVELS,
         Names,
      },
   },
   LOCAL,
   Local,
   frames::wrapper_depths,
};
use crate::{
   gpui::lost_message,
   plugins::api::MouseButton as HostMouseButton,
   wasm_v2_io::{
      self,
      WASM_UI_PLUGIN_SLOT,
      WasmUiHit,
      WasmUiTable,
      ui_bridge::{
         MAX_SNAPSHOT_STR_BYTES,
         bind_action_slot,
         clamp_utf8,
         convert_mouse_binding,
         convert_ui_element,
      },
   },
};

/// The gear beside the own name.
const SETTINGS_BUTTON: &str = "user-panel-settings";
const MAX_MATCH_ANCESTORS: usize = 64;
/// Virtualized GPUI list rows run back-to-back within one frame as
/// independent `stack_len == 0` roots; only reset `WASM_FRAME_OPS` on the
/// `workspace` root or after an inter-frame gap.
const FRAME_RESET_GAP: Duration = Duration::from_millis(8);

thread_local! {
   static WASM_FRAME_OPS: Cell<usize> = const { Cell::new(0) };
   static WASM_FRAME_RESET_AT: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub(super) fn reset_frame_ops_if_root(stack_len: usize, is_workspace_root: bool) {
   if !wasm_v2_io::has_ui_targets() {
      return;
   }
   if is_workspace_root {
      WASM_FRAME_OPS.with(|c| c.set(0));
      WASM_FRAME_RESET_AT.with(|c| c.set(Some(Instant::now())));
      return;
   }
   if stack_len == 0 {
      let now = Instant::now();
      let should_reset = WASM_FRAME_RESET_AT.with(|last| {
         match last.get() {
            None => true,
            Some(prev) => now.saturating_duration_since(prev) >= FRAME_RESET_GAP,
         }
      });
      if should_reset {
         WASM_FRAME_OPS.with(|c| c.set(0));
         WASM_FRAME_RESET_AT.with(|c| c.set(Some(now)));
      }
   }
}

/// Returns the thread-local cached [`WasmUiTable`], refreshing only when
/// `wasm_v2_io::ui_table_generation()` advances (single atomic load on steady
/// frames).
pub(super) fn wasm_table() -> Option<Arc<WasmUiTable>> {
   let gen = wasm_v2_io::ui_table_generation();
   LOCAL.with_borrow_mut(|l| {
      if l.wasm_gen != gen {
         l.wasm_table = wasm_v2_io::ui_table();
         l.wasm_learned.clear();
         l.wasm_gen = gen;
      }
      l.wasm_table.clone()
   })
}

fn each_div_and_wrapper_name(
   names: Names<'_>,
   path: Option<IdPath>,
   live_stack: Option<IdPath>,
   outer_depth: Option<usize>,
   f: &mut impl FnMut(Names<'_>),
) {
   f(names);
   let (src, range) = match (path, live_stack, outer_depth) {
      (Some(p), _, o) => (Some(p), wrapper_depths(p.len(), o)),
      (None, Some(sp), Some(from)) if from < sp.len() => (Some(sp), from..sp.len()),
      _ => (None, 0..0),
   };
   if let Some(p) = src {
      for i in range {
         // SAFETY: `p` is live for the layout of this `Div` and `i < p.len()`.
         if let Some(w) = unsafe { p.get(i) } {
            f(Names {
               id: Some(w.name),
               ..Names::default()
            });
         }
      }
   }
}

fn learn_wasm(
   learned: &mut Learned,
   table: &WasmUiTable,
   up: &[Option<u64>; MAX_PARENT_LEVELS],
   inner_hits: &[WasmUiHit],
) -> bool {
   let mut new = false;
   for (level, key) in up.iter().enumerate() {
      let Some(key) = *key else {
         break;
      };
      let mut at: Vec<Hit> = Vec::new();
      for &ih in inner_hits {
         if let Some(parent) = table.parent_hits.get(usize::from(ih.target_idx)) {
            if parent.depth == level + 1 {
               let h = Hit {
                  slot:   parent.hit.plugin_idx,
                  target: usize::from(parent.hit.target_idx),
               };
               if !at.contains(&h) {
                  at.push(h);
               }
            }
         }
      }
      if !at.is_empty() {
         new |= learned.learn(key, &at);
      }
   }
   new
}

/// Evaluates `WasmUiTable` against one laid-out `Div` using thread-local
/// scratch buffers (zero `STATE.lock()` and zero heap allocations when no
/// target matches).
#[allow(clippy::too_many_arguments)]
pub(super) fn eval_wasm_div(
   local: &mut Local,
   wtable: &WasmUiTable,
   names: Names<'_>,
   path: Option<IdPath>,
   live_stack: Option<IdPath>,
   outer_depth: Option<usize>,
   key: u64,
   up: &[Option<u64>; MAX_PARENT_LEVELS],
   parent_wasm_scopes: Option<u64>,
   parent_wasm_within: Option<u64>,
) -> (u64, u64, Vec<WasmUiHit>, bool) {
   local.wasm_hits.clear();
   local.wasm_scratch.clear();

   each_div_and_wrapper_name(names, path, live_stack, outer_depth, &mut |n| {
      wtable
         .direct
         .find(n.id, n.automation, n.label, &mut local.wasm_hits);
   });

   if let Some(learned) = local.wasm_learned.get(key) {
      for &h in learned {
         local.wasm_hits.push(WasmUiHit {
            plugin_idx: h.slot,
            target_idx: u16::try_from(h.target).unwrap_or(u16::MAX),
         });
      }
   }

   if !wtable.inner.is_empty() {
      each_div_and_wrapper_name(names, path, live_stack, outer_depth, &mut |n| {
         wtable
            .inner
            .find(n.id, n.automation, n.label, &mut local.wasm_scratch);
      });
      if !local.wasm_scratch.is_empty()
         && learn_wasm(&mut local.wasm_learned, wtable, up, &local.wasm_scratch)
      {
         super::super::refresh::learned(Instant::now());
      }
   }

   let wasm_scopes = if wtable.scopes.is_empty() || wtable.scopes_overflow {
      0
   } else {
      let mut own = 0u64;
      each_div_and_wrapper_name(names, path, live_stack, outer_depth, &mut |n| {
         own |= wtable.scope_mask(n.id, n.automation, n.label, &mut local.wasm_scratch);
      });
      let inherited = match parent_wasm_scopes {
         Some(mask) => mask,
         None => {
            path
               .or(live_stack)
               .into_iter()
               .flat_map(|p| {
                  let end = if path.is_some() {
                     p.len().saturating_sub(1)
                  } else {
                     p.len()
                  };
                  // SAFETY: `p` is live for this layout pass and `i < end <=
                  // len`.
                  (0..end).filter_map(move |i| unsafe { p.get(i) })
               })
               .fold(0u64, |mask, a| {
                  mask | wtable.scope_mask(Some(a.name), None, None, &mut local.wasm_scratch)
               })
         },
      };
      inherited | own
   };

   let wasm_within = if wtable.within.is_empty() || wtable.within_overflow {
      0
   } else {
      let mut own_within = 0u64;
      each_div_and_wrapper_name(names, path, live_stack, outer_depth, &mut |n| {
         own_within |= wtable.within_mask(n.id, n.automation, n.label, &mut local.wasm_scratch);
      });
      let inherited_within = match parent_wasm_within {
         Some(mask) => mask,
         None => {
            path
               .or(live_stack)
               .into_iter()
               .flat_map(|p| {
                  let end = if path.is_some() {
                     p.len().saturating_sub(1)
                  } else {
                     p.len()
                  };
                  // SAFETY: `p` is live for this layout pass and `i < end <=
                  // len`.
                  (0..end).filter_map(move |i| unsafe { p.get(i) })
               })
               .fold(0u64, |mask, a| {
                  mask | wtable.within_mask(Some(a.name), None, None, &mut local.wasm_scratch)
               })
         },
      };
      inherited_within | own_within
   };

   let mut wm = wasm_within;
   while wm != 0 {
      let bit = wm.trailing_zeros() as usize;
      if let Some(&hit) = wtable.within_hits.get(bit) {
         local.wasm_hits.push(hit);
      }
      wm &= wm - 1;
   }

   let out_hits = if local.wasm_hits.is_empty() {
      Vec::new()
   } else {
      local.wasm_hits.sort_unstable();
      local.wasm_hits.dedup();
      local.wasm_hits.clone()
   };
   (wasm_scopes, wasm_within, out_hits, wtable.within_overflow)
}

/// The component around the text of a message, its id follows.
const MESSAGE_TEXT: &str = "message-content-";

fn build_node_snapshot(node: &UiNode<'_>, matched_target_idx: u16) -> UiNodeSnapshot {
   let mut ancestors: Vec<UiAncestorInfo> = node
      .ancestor_infos()
      .take(MAX_UI_ANCESTORS)
      .map(|a| {
         UiAncestorInfo {
            id_name:       a.id_name.map(|s| clamp_utf8(s, MAX_SNAPSHOT_STR_BYTES)),
            id_number:     a.id_number,
            automation_id: a
               .automation_id
               .map(|s| clamp_utf8(s, MAX_SNAPSHOT_STR_BYTES)),
            label:         a.label.map(|s| clamp_utf8(s, MAX_SNAPSHOT_STR_BYTES)),
         }
      })
      .collect();
   // Tells what is in the text of a message, such as a time, from its media.
   if let Some(text) = node.component_id(MESSAGE_TEXT) {
      if ancestors.len() == MAX_UI_ANCESTORS {
         ancestors.pop();
      }
      ancestors.push(UiAncestorInfo {
         id_name:       Some(clamp_utf8(text, MAX_SNAPSHOT_STR_BYTES)),
         id_number:     None,
         automation_id: None,
         label:         None,
      });
   }
   UiNodeSnapshot {
      node_handle: 0,
      matched_target_idx,
      id_name: node
         .id_name()
         .map(|s| clamp_utf8(s, MAX_SNAPSHOT_STR_BYTES)),
      id_number: node.id_number(),
      automation_id: node
         .automation_id()
         .map(|s| clamp_utf8(s, MAX_SNAPSHOT_STR_BYTES)),
      label: node.label().map(|s| clamp_utf8(s, MAX_SNAPSHOT_STR_BYTES)),
      child_count: u32::try_from(node.len()).unwrap_or(u32::MAX),
      background_rgba: node.background().map(|rgb| (rgb << 8) | 0xFF),
      view_id: node.view_id(),
      nearest_id: node
         .nearest_id()
         .map(|s| clamp_utf8(s, MAX_SNAPSHOT_STR_BYTES)),
      ancestors,
   }
}

/// Background of a deleted message: Discord's `red-430` at 15 %.
const DELETED_OVERLAY: u32 = 0xF047_4726;

fn is_overlay(op: &UiOp) -> bool {
   matches!(op, UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(i)))
      if i.icon_name == "KeepDeleted:overlay")
}

/// Remembers whether the message of a row is marked, for its pictures.
fn mark_deleted(row: &UiNodeSnapshot, ops: &[UiOp]) {
   let id = row.id_number;
   if let Some(id) = id.filter(|_| row.id_name.as_deref() == Some("msg")) {
      if crate::theme_paint::gray::mark(id, ops.iter().any(is_overlay)) {
         crate::theme_paint::hook_pictures();
      }
   }
}

/// What plugins have done to an element so far.
#[derive(Default)]
struct Done {
   /// Counts what they put at the start of it: the next one goes behind, so
   /// that the buttons in the chat bar are in the order of Vencord, by the
   /// names of the plugins.
   at_start: usize,
   /// Nobody else may add anything.
   closed:   bool,
}

/// Runs what a plugin wants done to `node`.
fn apply_ui_ops(plugin_id: &str, node: &mut UiNode<'_>, ops: Vec<UiOp>, done: &mut Done) {
   for op in ops {
      match op {
         UiOp::Hide => {
            let _ = node.hide();
         },
         UiOp::RemoveChild(idx) => {
            let _ = node.remove(idx as usize);
         },
         UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(i)))
            if plugin_id == crate::gpui::HISTORY_PLUGIN && i.icon_name == "History:row" =>
         {
            if let Some(row) = crate::gpui::build_history_row() {
               node.push_own(row);
            }
         },
         // The plugin interface has no operation for a background yet.
         UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(i)))
            if plugin_id == "keepDeleted" && i.icon_name == "KeepDeleted:overlay" =>
         {
            node.fill(DELETED_OVERLAY);
         },
         // The toolbar of a deleted message has only the button after this.
         UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(i)))
            if plugin_id == "keepDeleted" && i.icon_name == "KeepDeleted:only" =>
         {
            while !node.is_empty() && node.remove(node.len() - 1) {}
            done.closed = true;
         },
         UiOp::PushElement(UiElement::Column(message))
            if plugin_id == "keepDeleted" && lost_message::is_one(&message) =>
         {
            if let Some(elem) = lost_message::build(&message) {
               let _ = node.push_element(elem);
            }
         },
         UiOp::PushElement(el) => {
            if let Some(ui) = convert_ui_element(plugin_id, &el) {
               let _ = node.push(&ui);
            }
         },
         UiOp::InsertElement(ins) => {
            if let Some(ui) = convert_ui_element(plugin_id, &ins.element) {
               let index = match ins.index {
                  0 => done.at_start,
                  index => index as usize,
               };
               let is_in = match crate::gpui::chat_button_extra(plugin_id, &ins.element) {
                  Some(extra) => node.insert_chat_button(index, &ui, extra),
                  None => node.insert(index, &ui),
               };
               if ins.index == 0 && is_in {
                  done.at_start += 1;
               }
            }
         },
         UiOp::AttachClick(b) => {
            let action = bind_action_slot(
               wasm_v2_io::ActionKind::UiMouse,
               plugin_id,
               &b.action_id,
               b.target_id.as_deref(),
               b.payload_json.as_deref(),
               b.button,
               b.phase,
            );
            let host_btn = wasm_v2_io::ui_bridge::convert_mouse_button(b.button);
            match host_btn {
               HostMouseButton::Right => {
                  let _ = node.on_right_click(action);
               },
               HostMouseButton::Middle => {
                  let _ = node.on_middle_click(action);
               },
               _ => {
                  let _ = node.on_click(action);
               },
            }
         },
         UiOp::AttachMouseDown(b) => {
            let mouse_action = convert_mouse_binding(plugin_id, &b);
            let _ = node.on_mouse_down(mouse_action);
         },
         UiOp::AttachRightClick(b) => {
            let action = bind_action_slot(
               wasm_v2_io::ActionKind::UiMouse,
               plugin_id,
               &b.action_id,
               b.target_id.as_deref(),
               b.payload_json.as_deref(),
               b.button,
               b.phase,
            );
            let _ = node.on_right_click(action);
         },
      }
   }
}

/// Invokes native UI plugins matched on a laid-out `Div`.
///
/// # Safety
/// `div`, `inter`, `ancestors`, `path`, and `stack_path` must stay live for the
/// duration of this call.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn call_native_ui_plugins(
   table: &super::super::table::Table,
   syms: &'static TapSyms,
   div: *mut u8,
   inter: *mut u8,
   path: Option<IdPath>,
   stack_path: Option<IdPath>,
   ancestors: &[*mut u8],
   outer: Option<IdPath>,
   hits: &[Hit],
) {
   let around = path.map(IdPath::without_last).or(stack_path).or(outer);
   for &hit in hits {
      let plugin = table.plugins[hit.slot];
      // SAFETY: `div` and `inter` stay live until `orig` lays `div` out.
      let mut node = unsafe {
         UiNode::new(
            div,
            inter,
            table.target(hit),
            plugin.index,
            syms,
            ancestors,
            path,
            around,
         )
      };
      let result = catch_unwind(AssertUnwindSafe(|| {
         crate::plugins::call_on_ui(plugin.index, &mut node, &table.config);
      }));
      if result.is_err() {
         log::warn!("ui_tap: plugin #{} panicked in on_ui", plugin.index);
      }
   }
}

/// Dispatches matched WASM v0.2 `WasmUiHit`s on a laid-out `Div` (only called
/// when at least one hit matched or `within_overflow` requires ancestor scan).
///
/// # Safety
/// `div`, `inter`, `ancestors`, `path`, and `stack_path` must stay live for the
/// duration of this call.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn call_wasm_ui_hits(
   wtable: &WasmUiTable,
   syms: &'static TapSyms,
   div: *mut u8,
   inter: *mut u8,
   path: Option<IdPath>,
   stack_path: Option<IdPath>,
   ancestors: &[*mut u8],
   outer: Option<IdPath>,
   mut hits: Vec<WasmUiHit>,
   check_within_overflow: bool,
) {
   let around = path.map(IdPath::without_last).or(stack_path).or(outer);
   if check_within_overflow {
      // SAFETY: `div` and `inter` are live for this call.
      let probe = unsafe {
         UiNode::new(
            div,
            inter,
            crate::plugins::api::UiTarget::Id(""),
            WASM_UI_PLUGIN_SLOT,
            syms,
            ancestors,
            path,
            around,
         )
      };
      let mut scratch = Vec::new();
      wtable.within.find(
         probe.id_name(),
         probe.automation_id(),
         probe.label(),
         &mut scratch,
      );
      for a in probe.ancestor_infos().take(MAX_MATCH_ANCESTORS) {
         wtable
            .within
            .find(a.id_name, a.automation_id, a.label, &mut scratch);
      }
      if let Some(p) = path.or(stack_path).or(outer) {
         for i in 0..p.len() {
            // SAFETY: `p` is live for this layout pass and `i < p.len()`.
            if let Some(id) = unsafe { p.get(i) } {
               wtable.within.find(Some(id.name), None, None, &mut scratch);
            }
         }
      }
      for h in scratch {
         if let Some(&real) = wtable.within_hits.get(usize::from(h.target_idx)) {
            hits.push(real);
         }
      }
      hits.sort_unstable();
      hits.dedup();
   }

   let mut done = Done::default();
   for hit in hits {
      if done.closed {
         break;
      }
      let Some(plugin_id) = wtable.plugin_id(hit.plugin_idx) else {
         continue;
      };
      // SAFETY: `div`/`inter` stay live and unborrowed until `orig` runs.
      let mut node = unsafe {
         UiNode::new(
            div,
            inter,
            crate::plugins::api::UiTarget::Id(""),
            WASM_UI_PLUGIN_SLOT,
            syms,
            ancestors,
            path,
            around,
         )
      };
      let snap = build_node_snapshot(&node, hit.target_idx);
      if crate::wasm_bridge::is_toolbox_plugin(plugin_id)
         && snap.automation_id.as_deref() == Some(SETTINGS_BUTTON)
      {
         // SAFETY: `inter` is live and not laid out yet.
         unsafe { super::super::listen::keep_settings_click(inter, syms) };
      }
      let mut frame_ops = WASM_FRAME_OPS.with(Cell::get);
      let res = catch_unwind(AssertUnwindSafe(|| {
         let ops = wasm_v2_io::dispatch_on_ui(plugin_id, &snap, &mut frame_ops);
         WASM_FRAME_OPS.with(|c| c.set(frame_ops));
         if plugin_id == "keepDeleted" {
            mark_deleted(&snap, &ops);
         }
         if !ops.is_empty() {
            apply_ui_ops(plugin_id, &mut node, ops, &mut done);
         }
      }));
      if res.is_err() {
         log::warn!("ui_tap: WASM plugin `{plugin_id}` panicked in on_ui");
      }
   }
}
