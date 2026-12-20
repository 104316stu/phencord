//! Safe conversions for ABI v2 UI tap, declarative widget tree, mouse, and menu
//! types.

#![forbid(unsafe_code)]

use phencord_sdk::types_v2_ui as st;

use crate::{
   bindings_v3::{
      exports::phencord::plugin0_3_0::{
         guest_menus as wg_menus,
         guest_ui_tap as wg_ui,
      },
      phencord::plugin0_3_0::host_ui_tap as wh_ui,
   },
   convert_v2::ui_color_from_wit,
};

pub(crate) fn ui_leaf_target_from_wit(t: wh_ui::UiLeafTarget) -> st::UiLeafTarget {
   match t {
      wh_ui::UiLeafTarget::Id(s) => st::UiLeafTarget::Id(s),
      wh_ui::UiLeafTarget::IdPrefix(s) => st::UiLeafTarget::IdPrefix(s),
      wh_ui::UiLeafTarget::Automation(s) => st::UiLeafTarget::Automation(s),
      wh_ui::UiLeafTarget::AutomationPrefix(s) => st::UiLeafTarget::AutomationPrefix(s),
      wh_ui::UiLeafTarget::IdOrAutomation(s) => st::UiLeafTarget::IdOrAutomation(s),
      wh_ui::UiLeafTarget::IdOrAutomationPrefix(s) => st::UiLeafTarget::IdOrAutomationPrefix(s),
      wh_ui::UiLeafTarget::Label(s) => st::UiLeafTarget::Label(s),
   }
}

pub(crate) fn ui_target_from_wit(t: wh_ui::UiTarget) -> st::UiTarget {
   match t {
      wh_ui::UiTarget::Leaf(l) => st::UiTarget::Leaf(ui_leaf_target_from_wit(l)),
      wh_ui::UiTarget::ParentOf(p) => {
         st::UiTarget::ParentOf(st::ParentTarget {
            child: ui_leaf_target_from_wit(p.child),
            depth: p.depth.clamp(1, 4),
         })
      },
      wh_ui::UiTarget::Within(l) => st::UiTarget::Within(ui_leaf_target_from_wit(l)),
   }
}

pub(crate) fn menu_kind_from_wit(k: wh_ui::MenuKind) -> st::MenuKind {
   match k {
      wh_ui::MenuKind::Role => st::MenuKind::Role,
      wh_ui::MenuKind::SearchResult => st::MenuKind::SearchResult,
      wh_ui::MenuKind::Guild => st::MenuKind::Guild,
      wh_ui::MenuKind::Message => st::MenuKind::Message,
      wh_ui::MenuKind::User => st::MenuKind::User,
      wh_ui::MenuKind::Channel => st::MenuKind::Channel,
      wh_ui::MenuKind::ChatImage => st::MenuKind::ChatImage,
      wh_ui::MenuKind::MediaViewer => st::MenuKind::MediaViewer,
      wh_ui::MenuKind::ExpressionPicker => st::MenuKind::ExpressionPicker,
   }
}

pub(crate) fn menu_kind_to_wit(k: st::MenuKind) -> wh_ui::MenuKind {
   match k {
      st::MenuKind::Role => wh_ui::MenuKind::Role,
      st::MenuKind::SearchResult => wh_ui::MenuKind::SearchResult,
      st::MenuKind::Guild => wh_ui::MenuKind::Guild,
      st::MenuKind::Message => wh_ui::MenuKind::Message,
      st::MenuKind::User => wh_ui::MenuKind::User,
      st::MenuKind::Channel => wh_ui::MenuKind::Channel,
      st::MenuKind::ChatImage => wh_ui::MenuKind::ChatImage,
      st::MenuKind::MediaViewer => wh_ui::MenuKind::MediaViewer,
      st::MenuKind::ExpressionPicker => wh_ui::MenuKind::ExpressionPicker,
   }
}

pub(crate) fn ui_node_snapshot_to_wit(n: &st::UiNodeSnapshot) -> wg_ui::UiNodeSnapshot {
   wg_ui::UiNodeSnapshot {
      node_handle:        n.node_handle,
      matched_target_idx: n.matched_target_idx,
      id_name:            n.id_name.clone(),
      id_number:          n.id_number,
      automation_id:      n.automation_id.clone(),
      label:              n.label.clone(),
      child_count:        n.child_count,
      background_rgba:    n.background_rgba,
      view_id:            n.view_id,
      nearest_id:         n.nearest_id.clone(),
      ancestors:          n
         .ancestors
         .iter()
         .take(crate::security_v2_ops::MAX_UI_ANCESTORS)
         .map(|a| {
            wg_ui::UiAncestorInfo {
               id_name:       a.id_name.clone(),
               id_number:     a.id_number,
               automation_id: a.automation_id.clone(),
               label:         a.label.clone(),
            }
         })
         .collect(),
   }
}

fn ui_leaf_from_wit(el: wg_ui::UiLeafElement) -> st::UiLeafElement {
   match el {
      wg_ui::UiLeafElement::Text(t) => {
         st::UiLeafElement::Text(st::UiTextSpec {
            text:         t.text,
            color:        t.color.map(ui_color_from_wit),
            font_size_px: t.font_size_px,
            bold:         t.bold,
            tooltip:      t.tooltip,
         })
      },
      wg_ui::UiLeafElement::Icon(i) => {
         st::UiLeafElement::Icon(st::UiIconSpec {
            icon_name: i.icon_name,
            size_px:   i.size_px,
            color:     i.color.map(ui_color_from_wit),
            tooltip:   i.tooltip,
         })
      },
      wg_ui::UiLeafElement::IconButton(b) => {
         st::UiLeafElement::IconButton(st::UiIconButtonSpec {
            action_id:    b.action_id,
            icon_name:    b.icon_name,
            tooltip:      b.tooltip,
            target_id:    b.target_id,
            payload_json: b.payload_json,
            color:        b.color.map(ui_color_from_wit),
            active:       b.active,
         })
      },
      wg_ui::UiLeafElement::Button(b) => {
         st::UiLeafElement::Button(st::UiButtonSpec {
            action_id:    b.action_id,
            label:        b.label,
            tooltip:      b.tooltip,
            target_id:    b.target_id,
            payload_json: b.payload_json,
         })
      },
   }
}

fn ui_element_from_wit(el: wg_ui::UiElement) -> st::UiElement {
   let conv_box = |b: wg_ui::UiBoxSpec| {
      st::UiBoxSpec {
         gap_px:     b.gap_px,
         padding_px: b.padding_px,
         children:   b.children.into_iter().map(ui_leaf_from_wit).collect(),
      }
   };
   match el {
      wg_ui::UiElement::Leaf(l) => st::UiElement::Leaf(ui_leaf_from_wit(l)),
      wg_ui::UiElement::Row(b) => st::UiElement::Row(conv_box(b)),
      wg_ui::UiElement::Column(b) => st::UiElement::Column(conv_box(b)),
   }
}

fn mouse_btn_from_wit(b: wg_ui::MouseButton) -> st::MouseButton {
   match b {
      wg_ui::MouseButton::Left => st::MouseButton::Left,
      wg_ui::MouseButton::Right => st::MouseButton::Right,
      wg_ui::MouseButton::Middle => st::MouseButton::Middle,
   }
}

fn phase_from_wit(p: wg_ui::DispatchPhase) -> st::DispatchPhase {
   match p {
      wg_ui::DispatchPhase::Capture => st::DispatchPhase::Capture,
      wg_ui::DispatchPhase::Bubble => st::DispatchPhase::Bubble,
   }
}

fn mouse_binding_from_wit(b: wg_ui::UiMouseBinding) -> st::UiMouseBinding {
   st::UiMouseBinding {
      action_id:    b.action_id,
      button:       mouse_btn_from_wit(b.button),
      phase:        phase_from_wit(b.phase),
      target_id:    b.target_id,
      payload_json: b.payload_json,
   }
}

pub(crate) fn ui_op_from_wit(op: wg_ui::UiOp) -> st::UiOp {
   match op {
      wg_ui::UiOp::Hide => st::UiOp::Hide,
      wg_ui::UiOp::RemoveChild(i) => st::UiOp::RemoveChild(i),
      wg_ui::UiOp::PushElement(el) => st::UiOp::PushElement(ui_element_from_wit(el)),
      wg_ui::UiOp::InsertElement(ins) => {
         st::UiOp::InsertElement(st::UiInsert {
            index:   ins.index,
            element: ui_element_from_wit(ins.element),
         })
      },
      wg_ui::UiOp::AttachClick(b) => st::UiOp::AttachClick(mouse_binding_from_wit(b)),
      wg_ui::UiOp::AttachMouseDown(b) => st::UiOp::AttachMouseDown(mouse_binding_from_wit(b)),
      wg_ui::UiOp::AttachRightClick(b) => st::UiOp::AttachRightClick(mouse_binding_from_wit(b)),
   }
}

pub(crate) fn ui_text_snapshot_to_wit(s: &st::UiTextSnapshot) -> wg_ui::UiTextSnapshot {
   let context = match s.context {
      st::TextContext::Unknown => wg_ui::TextContext::Unknown,
      st::TextContext::MessageAuthor => wg_ui::TextContext::MessageAuthor,
      st::TextContext::MemberList => wg_ui::TextContext::MemberList,
      st::TextContext::TypingBar => wg_ui::TextContext::TypingBar,
      st::TextContext::RolePill => wg_ui::TextContext::RolePill,
      st::TextContext::ReplyAuthor => wg_ui::TextContext::ReplyAuthor,
      st::TextContext::ProfileHeader => wg_ui::TextContext::ProfileHeader,
      st::TextContext::ChannelName => wg_ui::TextContext::ChannelName,
   };
   wg_ui::UiTextSnapshot {
      matched_scope_idx: s.matched_scope_idx,
      text: s.text.clone(),
      context,
      has_plain_color: s.has_plain_color,
      id_path: s.id_path.clone(),
      ancestor_divs: s.ancestor_divs,
      runs: s
         .runs
         .iter()
         .map(|r| {
            wg_ui::TextRunSpan {
               run_index:  r.run_index,
               start_byte: r.start_byte,
               end_byte:   r.end_byte,
               color_rgba: r.color_rgba,
            }
         })
         .collect(),
   }
}

pub(crate) fn ui_text_op_from_wit(op: wg_ui::UiTextOp) -> st::UiTextOp {
   match op {
      wg_ui::UiTextOp::SetColor(c) => st::UiTextOp::SetColor(ui_color_from_wit(c)),
      wg_ui::UiTextOp::SetRunColor(r) => {
         st::UiTextOp::SetRunColor(st::TextRunColor {
            run_index: r.run_index,
            color:     ui_color_from_wit(r.color),
         })
      },
      wg_ui::UiTextOp::SetText(s) => st::UiTextOp::SetText(s),
   }
}

pub(crate) fn ui_mouse_event_to_wit(e: &st::UiMouseEvent) -> wg_ui::UiMouseEvent {
   let button = match e.button {
      st::MouseButton::Left => wg_ui::MouseButton::Left,
      st::MouseButton::Right => wg_ui::MouseButton::Right,
      st::MouseButton::Middle => wg_ui::MouseButton::Middle,
   };
   let phase = match e.phase {
      st::DispatchPhase::Capture => wg_ui::DispatchPhase::Capture,
      st::DispatchPhase::Bubble => wg_ui::DispatchPhase::Bubble,
   };
   wg_ui::UiMouseEvent {
      action_id: e.action_id.clone(),
      target_id: e.target_id.clone(),
      button,
      phase,
      shift: e.shift,
      ctrl: e.ctrl,
      alt: e.alt,
      meta: e.meta,
      payload_json: e.payload_json.clone(),
      clicks: e.clicks,
   }
}

pub(crate) fn menu_target_to_wit(t: &st::MenuTarget) -> wg_menus::MenuTarget {
   wg_menus::MenuTarget {
      kind:       menu_kind_to_wit(t.kind),
      guild_id:   t.guild_id.clone(),
      channel_id: t.channel_id.clone(),
      message_id: t.message_id.clone(),
      user_id:    t.user_id.clone(),
      role_id:    t.role_id.clone(),
      query_text: t.query_text.clone(),
      url:        t.url.clone(),
   }
}

pub(crate) fn dynamic_menu_item_from_wit(i: wg_menus::DynamicMenuItem) -> st::DynamicMenuItem {
   st::DynamicMenuItem {
      item_id:  i.item_id,
      label:    i.label,
      sublabel: i.sublabel,
      danger:   i.danger,
      disabled: i.disabled,
   }
}
