//! Pure-safe adapters between frozen `@0.2.0` and `@0.3.0` WIT types for
//! `types-v2`, `host-urls`/`guest-urls`, and `host-ui-tap`/`guest-ui-tap`/
//! `guest-menus`.

#![forbid(unsafe_code)]

use crate::{
   bindings_v2::{
      exports::phencord::plugin0_2_0::{
         guest_menus as g2_menus,
         guest_ui_tap as g2_ui,
         guest_urls as g2_urls,
      },
      phencord::plugin0_2_0::{
         host_ui_tap as h2_ui,
         host_urls as h2_urls,
         types_v2 as t2,
      },
   },
   bindings_v3::{
      exports::phencord::plugin0_3_0::{
         guest_menus as g3_menus,
         guest_ui_tap as g3_ui,
         guest_urls as g3_urls,
      },
      phencord::plugin0_3_0::{
         host_ui_tap as h3_ui,
         host_urls as h3_urls,
         types_v2 as t3,
      },
   },
};

pub(crate) fn grant_v2_to_v3(g: t2::GrantV2) -> t3::GrantV2 {
   match g {
      t2::GrantV2::OpenUrl => t3::GrantV2::OpenUrl,
      t2::GrantV2::UiTapLayout => t3::GrantV2::UiTapLayout,
      t2::GrantV2::UiTapText => t3::GrantV2::UiTapText,
      t2::GrantV2::UiTapMouse => t3::GrantV2::UiTapMouse,
      t2::GrantV2::ContextMenus => t3::GrantV2::ContextMenus,
      t2::GrantV2::SettingsPanelSnapshot => t3::GrantV2::SettingsPanelSnapshot,
      t2::GrantV2::ComposerRead => t3::GrantV2::ComposerRead,
      t2::GrantV2::ComposerWrite => t3::GrantV2::ComposerWrite,
      t2::GrantV2::PickerSend => t3::GrantV2::PickerSend,
      t2::GrantV2::UploadFilename => t3::GrantV2::UploadFilename,
      t2::GrantV2::DiscordRestRead => t3::GrantV2::DiscordRestRead,
      t2::GrantV2::DiscordRestWrite => t3::GrantV2::DiscordRestWrite,
      t2::GrantV2::DiscordRestIntercept => t3::GrantV2::DiscordRestIntercept,
      t2::GrantV2::AttachmentFetch => t3::GrantV2::AttachmentFetch,
      t2::GrantV2::DiscordStoreRead => t3::GrantV2::DiscordStoreRead,
      t2::GrantV2::ClientUiPolicy => t3::GrantV2::ClientUiPolicy,
      t2::GrantV2::ClientExperiments => t3::GrantV2::ClientExperiments,
      t2::GrantV2::InputPolicy => t3::GrantV2::InputPolicy,
      t2::GrantV2::TypingPolicy => t3::GrantV2::TypingPolicy,
      t2::GrantV2::MessageAlertPolicy => t3::GrantV2::MessageAlertPolicy,
      t2::GrantV2::PresenceControl => t3::GrantV2::PresenceControl,
      t2::GrantV2::SystemBadge => t3::GrantV2::SystemBadge,
      t2::GrantV2::ClipboardWrite => t3::GrantV2::ClipboardWrite,
      t2::GrantV2::Navigation => t3::GrantV2::Navigation,
      t2::GrantV2::LocalTimezone => t3::GrantV2::LocalTimezone,
      t2::GrantV2::Timers => t3::GrantV2::Timers,
      t2::GrantV2::MediaControl => t3::GrantV2::MediaControl,
      t2::GrantV2::RpcIpc => t3::GrantV2::RpcIpc,
      t2::GrantV2::LocalNotifier => t3::GrantV2::LocalNotifier,
   }
}

pub(crate) fn hooks_v2_to_v3(raw: t2::ImplementedHooks) -> t3::ImplementedHooks {
   let mut out = t3::ImplementedHooks::empty();
   for (old_flag, new_flag) in [
      (
         t2::ImplementedHooks::GATEWAY_EVENT,
         t3::ImplementedHooks::GATEWAY_EVENT,
      ),
      (
         t2::ImplementedHooks::OUTGOING_MESSAGE,
         t3::ImplementedHooks::OUTGOING_MESSAGE,
      ),
      (
         t2::ImplementedHooks::EDIT_MESSAGE,
         t3::ImplementedHooks::EDIT_MESSAGE,
      ),
      (
         t2::ImplementedHooks::INCOMING_MESSAGE,
         t3::ImplementedHooks::INCOMING_MESSAGE,
      ),
      (
         t2::ImplementedHooks::VOICE_EVENT,
         t3::ImplementedHooks::VOICE_EVENT,
      ),
      (
         t2::ImplementedHooks::UI_ACTION,
         t3::ImplementedHooks::UI_ACTION,
      ),
      (t2::ImplementedHooks::TICK, t3::ImplementedHooks::TICK),
      (
         t2::ImplementedHooks::URL_EVAL,
         t3::ImplementedHooks::URL_EVAL,
      ),
      (
         t2::ImplementedHooks::UI_LAYOUT,
         t3::ImplementedHooks::UI_LAYOUT,
      ),
      (t2::ImplementedHooks::UI_TEXT, t3::ImplementedHooks::UI_TEXT),
      (
         t2::ImplementedHooks::UI_MOUSE,
         t3::ImplementedHooks::UI_MOUSE,
      ),
      (
         t2::ImplementedHooks::PICKER_SEND,
         t3::ImplementedHooks::PICKER_SEND,
      ),
      (
         t2::ImplementedHooks::UPLOAD_FILENAME,
         t3::ImplementedHooks::UPLOAD_FILENAME,
      ),
      (
         t2::ImplementedHooks::ASYNC_CALLBACKS,
         t3::ImplementedHooks::ASYNC_CALLBACKS,
      ),
      (
         t2::ImplementedHooks::MENU_CONTRIBUTOR,
         t3::ImplementedHooks::MENU_CONTRIBUTOR,
      ),
      (
         t2::ImplementedHooks::TIMER_CALLBACK,
         t3::ImplementedHooks::TIMER_CALLBACK,
      ),
   ] {
      if raw.contains(old_flag) {
         out |= new_flag;
      }
   }
   out
}

pub(crate) fn manifest_v2_to_v3(m: t2::PluginManifestV2) -> t3::PluginManifestV2 {
   t3::PluginManifestV2 {
      base:           m.base,
      needs_v2:       m.needs_v2.into_iter().map(grant_v2_to_v3).collect(),
      gateway_events: m.gateway_events,
      hooks:          hooks_v2_to_v3(m.hooks),
   }
}

pub(crate) fn ui_color_v2_to_v3(c: t2::UiColor) -> t3::UiColor {
   match c {
      t2::UiColor::Rgba(v) => t3::UiColor::Rgba(v),
      t2::UiColor::SemanticToken(s) => t3::UiColor::SemanticToken(s),
   }
}

pub(crate) fn toast_kind_v2_to_v3(k: t2::ToastKind) -> t3::ToastKind {
   match k {
      t2::ToastKind::Info => t3::ToastKind::Info,
      t2::ToastKind::Success => t3::ToastKind::Success,
      t2::ToastKind::Warning => t3::ToastKind::Warning,
      t2::ToastKind::Failure => t3::ToastKind::Failure,
   }
}

pub(crate) fn url_confirm_policy_v2_to_v3(
   p: h2_urls::UrlConfirmPolicy,
) -> h3_urls::UrlConfirmPolicy {
   h3_urls::UrlConfirmPolicy {
      trusted_domains:        p.trusted_domains,
      trust_all_public_https: p.trust_all_public_https,
   }
}

pub(crate) fn open_url_req_v3_to_v2(r: &g3_urls::OpenUrlRequest) -> g2_urls::OpenUrlRequest {
   g2_urls::OpenUrlRequest {
      url:    r.url.clone(),
      scheme: r.scheme.clone(),
      host:   r.host.clone(),
   }
}

pub(crate) fn url_verdict_v2_to_v3(v: g2_urls::UrlVerdict) -> g3_urls::UrlVerdict {
   match v {
      g2_urls::UrlVerdict::Pass => g3_urls::UrlVerdict::Pass,
      g2_urls::UrlVerdict::Rewrite(u) => g3_urls::UrlVerdict::Rewrite(u),
      g2_urls::UrlVerdict::Confirm(p) => {
         g3_urls::UrlVerdict::Confirm(g3_urls::UrlConfirmPrompt {
            title:       p.title,
            body:        p.body,
            proceed_url: p.proceed_url,
         })
      },
      g2_urls::UrlVerdict::Block => g3_urls::UrlVerdict::Block,
   }
}

fn leaf_target_v2_to_v3(t: h2_ui::UiLeafTarget) -> h3_ui::UiLeafTarget {
   match t {
      h2_ui::UiLeafTarget::Id(s) => h3_ui::UiLeafTarget::Id(s),
      h2_ui::UiLeafTarget::IdPrefix(s) => h3_ui::UiLeafTarget::IdPrefix(s),
      h2_ui::UiLeafTarget::Automation(s) => h3_ui::UiLeafTarget::Automation(s),
      h2_ui::UiLeafTarget::AutomationPrefix(s) => h3_ui::UiLeafTarget::AutomationPrefix(s),
      h2_ui::UiLeafTarget::IdOrAutomation(s) => h3_ui::UiLeafTarget::IdOrAutomation(s),
      h2_ui::UiLeafTarget::IdOrAutomationPrefix(s) => h3_ui::UiLeafTarget::IdOrAutomationPrefix(s),
      h2_ui::UiLeafTarget::Label(s) => h3_ui::UiLeafTarget::Label(s),
   }
}

pub(crate) fn ui_target_v2_to_v3(t: h2_ui::UiTarget) -> h3_ui::UiTarget {
   match t {
      h2_ui::UiTarget::Leaf(l) => h3_ui::UiTarget::Leaf(leaf_target_v2_to_v3(l)),
      h2_ui::UiTarget::ParentOf(p) => {
         h3_ui::UiTarget::ParentOf(h3_ui::ParentTarget {
            child: leaf_target_v2_to_v3(p.child),
            depth: p.depth,
         })
      },
      h2_ui::UiTarget::Within(l) => h3_ui::UiTarget::Within(leaf_target_v2_to_v3(l)),
   }
}

pub(crate) fn menu_kind_v2_to_v3(k: h2_ui::MenuKind) -> h3_ui::MenuKind {
   match k {
      h2_ui::MenuKind::Role => h3_ui::MenuKind::Role,
      h2_ui::MenuKind::SearchResult => h3_ui::MenuKind::SearchResult,
      h2_ui::MenuKind::Guild => h3_ui::MenuKind::Guild,
      h2_ui::MenuKind::Message => h3_ui::MenuKind::Message,
      h2_ui::MenuKind::User => h3_ui::MenuKind::User,
      h2_ui::MenuKind::Channel => h3_ui::MenuKind::Channel,
   }
}

fn menu_kind_v3_to_v2(k: h3_ui::MenuKind) -> Option<h2_ui::MenuKind> {
   match k {
      h3_ui::MenuKind::Role => Some(h2_ui::MenuKind::Role),
      h3_ui::MenuKind::SearchResult => Some(h2_ui::MenuKind::SearchResult),
      h3_ui::MenuKind::Guild => Some(h2_ui::MenuKind::Guild),
      h3_ui::MenuKind::Message => Some(h2_ui::MenuKind::Message),
      h3_ui::MenuKind::User => Some(h2_ui::MenuKind::User),
      h3_ui::MenuKind::Channel => Some(h2_ui::MenuKind::Channel),
      h3_ui::MenuKind::ChatImage
      | h3_ui::MenuKind::MediaViewer
      | h3_ui::MenuKind::ExpressionPicker => None,
   }
}

pub(crate) fn ui_node_snapshot_v3_to_v2(n: &g3_ui::UiNodeSnapshot) -> g2_ui::UiNodeSnapshot {
   g2_ui::UiNodeSnapshot {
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
         .map(|a| {
            g2_ui::UiAncestorInfo {
               id_name:       a.id_name.clone(),
               id_number:     a.id_number,
               automation_id: a.automation_id.clone(),
               label:         a.label.clone(),
            }
         })
         .collect(),
   }
}

fn ui_leaf_v2_to_v3(el: g2_ui::UiLeafElement) -> g3_ui::UiLeafElement {
   match el {
      g2_ui::UiLeafElement::Text(t) => {
         g3_ui::UiLeafElement::Text(g3_ui::UiTextSpec {
            text:         t.text,
            color:        t.color.map(ui_color_v2_to_v3),
            font_size_px: t.font_size_px,
            bold:         t.bold,
            tooltip:      t.tooltip,
         })
      },
      g2_ui::UiLeafElement::Icon(i) => {
         g3_ui::UiLeafElement::Icon(g3_ui::UiIconSpec {
            icon_name: i.icon_name,
            size_px:   i.size_px,
            color:     i.color.map(ui_color_v2_to_v3),
            tooltip:   i.tooltip,
         })
      },
      g2_ui::UiLeafElement::IconButton(b) => {
         g3_ui::UiLeafElement::IconButton(g3_ui::UiIconButtonSpec {
            action_id:    b.action_id,
            icon_name:    b.icon_name,
            tooltip:      b.tooltip,
            target_id:    b.target_id,
            payload_json: b.payload_json,
            color:        b.color.map(ui_color_v2_to_v3),
            active:       b.active,
         })
      },
      g2_ui::UiLeafElement::Button(b) => {
         g3_ui::UiLeafElement::Button(g3_ui::UiButtonSpec {
            action_id:    b.action_id,
            label:        b.label,
            tooltip:      b.tooltip,
            target_id:    b.target_id,
            payload_json: b.payload_json,
         })
      },
   }
}

fn ui_element_v2_to_v3(el: g2_ui::UiElement) -> g3_ui::UiElement {
   let conv_box = |b: g2_ui::UiBoxSpec| {
      g3_ui::UiBoxSpec {
         gap_px:     b.gap_px,
         padding_px: b.padding_px,
         children:   b.children.into_iter().map(ui_leaf_v2_to_v3).collect(),
      }
   };
   match el {
      g2_ui::UiElement::Leaf(l) => g3_ui::UiElement::Leaf(ui_leaf_v2_to_v3(l)),
      g2_ui::UiElement::Row(b) => g3_ui::UiElement::Row(conv_box(b)),
      g2_ui::UiElement::Column(b) => g3_ui::UiElement::Column(conv_box(b)),
   }
}

fn mouse_btn_v2_to_v3(b: g2_ui::MouseButton) -> g3_ui::MouseButton {
   match b {
      g2_ui::MouseButton::Left => g3_ui::MouseButton::Left,
      g2_ui::MouseButton::Right => g3_ui::MouseButton::Right,
      g2_ui::MouseButton::Middle => g3_ui::MouseButton::Middle,
   }
}

fn mouse_btn_v3_to_v2(b: g3_ui::MouseButton) -> g2_ui::MouseButton {
   match b {
      g3_ui::MouseButton::Left => g2_ui::MouseButton::Left,
      g3_ui::MouseButton::Right => g2_ui::MouseButton::Right,
      g3_ui::MouseButton::Middle => g2_ui::MouseButton::Middle,
   }
}

fn phase_v2_to_v3(p: g2_ui::DispatchPhase) -> g3_ui::DispatchPhase {
   match p {
      g2_ui::DispatchPhase::Capture => g3_ui::DispatchPhase::Capture,
      g2_ui::DispatchPhase::Bubble => g3_ui::DispatchPhase::Bubble,
   }
}

fn phase_v3_to_v2(p: g3_ui::DispatchPhase) -> g2_ui::DispatchPhase {
   match p {
      g3_ui::DispatchPhase::Capture => g2_ui::DispatchPhase::Capture,
      g3_ui::DispatchPhase::Bubble => g2_ui::DispatchPhase::Bubble,
   }
}

fn mouse_binding_v2_to_v3(b: g2_ui::UiMouseBinding) -> g3_ui::UiMouseBinding {
   g3_ui::UiMouseBinding {
      action_id:    b.action_id,
      button:       mouse_btn_v2_to_v3(b.button),
      phase:        phase_v2_to_v3(b.phase),
      target_id:    b.target_id,
      payload_json: b.payload_json,
   }
}

pub(crate) fn ui_op_v2_to_v3(op: g2_ui::UiOp) -> g3_ui::UiOp {
   match op {
      g2_ui::UiOp::Hide => g3_ui::UiOp::Hide,
      g2_ui::UiOp::RemoveChild(i) => g3_ui::UiOp::RemoveChild(i),
      g2_ui::UiOp::PushElement(el) => g3_ui::UiOp::PushElement(ui_element_v2_to_v3(el)),
      g2_ui::UiOp::InsertElement(ins) => {
         g3_ui::UiOp::InsertElement(g3_ui::UiInsert {
            index:   ins.index,
            element: ui_element_v2_to_v3(ins.element),
         })
      },
      g2_ui::UiOp::AttachClick(b) => g3_ui::UiOp::AttachClick(mouse_binding_v2_to_v3(b)),
      g2_ui::UiOp::AttachMouseDown(b) => g3_ui::UiOp::AttachMouseDown(mouse_binding_v2_to_v3(b)),
   }
}

pub(crate) fn ui_text_snapshot_v3_to_v2(s: &g3_ui::UiTextSnapshot) -> g2_ui::UiTextSnapshot {
   let context = match s.context {
      g3_ui::TextContext::Unknown => g2_ui::TextContext::Unknown,
      g3_ui::TextContext::MessageAuthor => g2_ui::TextContext::MessageAuthor,
      g3_ui::TextContext::MemberList => g2_ui::TextContext::MemberList,
      g3_ui::TextContext::TypingBar => g2_ui::TextContext::TypingBar,
      g3_ui::TextContext::RolePill => g2_ui::TextContext::RolePill,
      g3_ui::TextContext::ReplyAuthor => g2_ui::TextContext::ReplyAuthor,
      g3_ui::TextContext::ProfileHeader => g2_ui::TextContext::ProfileHeader,
      g3_ui::TextContext::ChannelName => g2_ui::TextContext::ChannelName,
   };
   g2_ui::UiTextSnapshot {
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
            g2_ui::TextRunSpan {
               run_index:  r.run_index,
               start_byte: r.start_byte,
               end_byte:   r.end_byte,
               color_rgba: r.color_rgba,
            }
         })
         .collect(),
   }
}

pub(crate) fn ui_text_op_v2_to_v3(op: g2_ui::UiTextOp) -> g3_ui::UiTextOp {
   match op {
      g2_ui::UiTextOp::SetColor(c) => g3_ui::UiTextOp::SetColor(ui_color_v2_to_v3(c)),
      g2_ui::UiTextOp::SetRunColor(r) => {
         g3_ui::UiTextOp::SetRunColor(g3_ui::TextRunColor {
            run_index: r.run_index,
            color:     ui_color_v2_to_v3(r.color),
         })
      },
   }
}

pub(crate) fn ui_mouse_event_v3_to_v2(e: &g3_ui::UiMouseEvent) -> g2_ui::UiMouseEvent {
   g2_ui::UiMouseEvent {
      action_id:    e.action_id.clone(),
      target_id:    e.target_id.clone(),
      button:       mouse_btn_v3_to_v2(e.button),
      phase:        phase_v3_to_v2(e.phase),
      shift:        e.shift,
      ctrl:         e.ctrl,
      alt:          e.alt,
      meta:         e.meta,
      payload_json: e.payload_json.clone(),
   }
}

/// Returns `None` for `@0.3.0`-only menu kinds that frozen `@0.2.0` cannot
/// represent.
pub(crate) fn menu_target_v3_to_v2(t: &g3_menus::MenuTarget) -> Option<g2_menus::MenuTarget> {
   Some(g2_menus::MenuTarget {
      kind:       menu_kind_v3_to_v2(t.kind)?,
      guild_id:   t.guild_id.clone(),
      channel_id: t.channel_id.clone(),
      message_id: t.message_id.clone(),
      user_id:    t.user_id.clone(),
      role_id:    t.role_id.clone(),
      query_text: t.query_text.clone(),
   })
}

pub(crate) fn dynamic_menu_item_v2_to_v3(
   i: g2_menus::DynamicMenuItem,
) -> g3_menus::DynamicMenuItem {
   g3_menus::DynamicMenuItem {
      item_id:  i.item_id,
      label:    i.label,
      sublabel: i.sublabel,
      danger:   i.danger,
      disabled: i.disabled,
   }
}
