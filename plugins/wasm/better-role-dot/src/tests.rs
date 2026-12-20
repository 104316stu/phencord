//! Unit tests ported from native `BetterRoleDot` tests.

#[path = "tests_host.rs"] mod tests_host;

use phencord_sdk::{
   CxV2,
   DispatchPhase,
   Grant,
   GrantV2,
   ImplementedHooks,
   MouseButton,
   PluginV2,
   SettingValue,
   TextContext,
   UiAncestorInfo,
   UiColor,
   UiLeafTarget,
   UiMouseEvent,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
};
use tests_host::MockDotHost;

use crate::{
   BetterRoleDot,
   BetterRoleDotSettings,
   build_css,
   role_dot_copy_color,
   targets::{
      HOSTED_ROLES_MSG_ID,
      PB_ROLES_LIST_ID,
      TARGET_HOSTED_ROLE_DOT,
      TARGET_HOSTED_ROLE_DOT_PARENT,
      TARGET_PB_ROLES_LIST_WITHIN,
      TARGET_PROFILE_ROLES_WITHIN,
   },
};

fn anc(name: &str, num: Option<u64>) -> UiAncestorInfo {
   UiAncestorInfo {
      id_name:       Some(name.to_owned()),
      id_number:     num,
      automation_id: None,
      label:         None,
   }
}

fn auto_anc(auto: &str) -> UiAncestorInfo {
   UiAncestorInfo {
      id_name:       None,
      id_number:     None,
      automation_id: Some(auto.to_owned()),
      label:         None,
   }
}

fn dot_node(
   matched_target_idx: u16,
   id_name: Option<&str>,
   id_number: Option<u64>,
   background_rgba: Option<u32>,
   child_count: u32,
   label: Option<&str>,
   ancestors: Vec<UiAncestorInfo>,
) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle: 0,
      matched_target_idx,
      id_name: id_name.map(str::to_owned),
      id_number,
      automation_id: None,
      label: label.map(str::to_owned),
      child_count,
      background_rgba,
      view_id: None,
      nearest_id: None,
      ancestors,
   }
}

fn mouse_ev(action_id: &str, target_id: &str) -> UiMouseEvent {
   UiMouseEvent {
      action_id:    action_id.to_owned(),
      target_id:    Some(target_id.to_owned()),
      button:       MouseButton::Left,
      phase:        DispatchPhase::Bubble,
      shift:        false,
      ctrl:         false,
      alt:          false,
      meta:         false,
      payload_json: None,
      clicks:       1,
   }
}

fn text_snap(text: &str, path: &[&str], context: TextContext) -> UiTextSnapshot {
   UiTextSnapshot {
      matched_scope_idx: 0,
      text: text.to_owned(),
      context,
      has_plain_color: false,
      id_path: path.iter().map(|s| (*s).to_owned()).collect(),
      ancestor_divs: path.len() as u32,
      runs: vec![],
   }
}

#[test]
fn manifest_registers_pb_roles_list_and_css_honors_settings() {
   let m = BetterRoleDot::manifest_v2();
   assert_eq!(m.base.id, "betterRoleDot");
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.needs, vec![Grant::DynamicTheme, Grant::UiSurface]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::UiTapText,
      GrantV2::UiTapMouse,
      GrantV2::ClipboardWrite
   ]);
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::UI_TEXT));
   assert!(m.hooks.contains(ImplementedHooks::UI_MOUSE));
   for s in &m.base.settings {
      assert!(!s.requires_restart);
   }

   let mut host = MockDotHost::default();
   let mut p = BetterRoleDot::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert!(
      host
         .ui_targets
         .contains(&UiTarget::Within(UiLeafTarget::IdOrAutomation(
            PB_ROLES_LIST_ID.to_owned()
         )))
   );

   let default_settings = BetterRoleDotSettings {
      both_styles:                       false,
      copy_role_color_in_profile_popout: false,
   };
   assert_eq!(
      role_dot_copy_color(0x5865F2, false, default_settings).as_deref(),
      Some("#5865f2")
   );
   assert_eq!(role_dot_copy_color(0x5865F2, true, default_settings), None);
   assert!(!build_css(default_settings).contains("--phencord-role-dot-both-styles"));

   let enabled_settings = BetterRoleDotSettings {
      both_styles:                       true,
      copy_role_color_in_profile_popout: true,
   };
   assert_eq!(
      role_dot_copy_color(0x5865F2, true, enabled_settings).as_deref(),
      Some("#5865f2")
   );
   let css = build_css(enabled_settings);
   assert!(css.contains("--phencord-role-dot-both-styles: 1"));
   assert!(css.contains("--phencord-role-dot-popout-copy: 1"));
}

#[test]
fn attaches_click_listener_and_copies_hex_color() {
   let mut host = MockDotHost::default();
   let mut p = BetterRoleDot::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let ops = p.on_ui(
      &mut CxV2::new(&mut host),
      &dot_node(
         4,
         Some("role-dot-130000000000000001"),
         None,
         Some(0x2ECC_71FF),
         0,
         None,
         vec![anc("msg", Some(130000000000000001))],
      ),
   );
   assert!(matches!(ops.as_slice(), [
      UiOp::AttachClick(_),
      UiOp::AttachMouseDown(_)
   ]));

   let no_bg = p.on_ui(
      &mut CxV2::new(&mut host),
      &dot_node(
         4,
         Some("role-dot-130000000000000002"),
         None,
         None,
         0,
         None,
         vec![],
      ),
   );
   assert!(no_bg.is_empty());

   let verdict = p.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_ev("role-dot-copy", "#2ecc71"),
   );
   assert!(!verdict.stop_propagation);
   assert_eq!(host.clipboard, vec!["#2ecc71"]);

   p.on_ui_mouse_action(&mut CxV2::new(&mut host), &mouse_ev("unknown", "#2ecc71"));
   p.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_ev("role-dot-copy", "#000000"),
   );
   assert_eq!(host.clipboard.len(), 1);
}

#[test]
fn gates_profile_popout_supports_both_styles_and_2_0_101686_message_row() {
   let mut host = MockDotHost::default();
   let mut p = BetterRoleDot::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let popout_node = dot_node(
      10,
      Some("pb-role-1-2-3"),
      None,
      Some(0x3498_DBFF),
      0,
      None,
      vec![auto_anc(PB_ROLES_LIST_ID)],
   );
   assert!(p.on_ui(&mut CxV2::new(&mut host), &popout_node).is_empty());

   host.settings.insert(
      "copyRoleColorInProfilePopout".into(),
      SettingValue::Bool(true),
   );
   host
      .settings
      .insert("bothStyles".into(), SettingValue::Bool(true));
   assert!(matches!(
      p.on_ui(&mut CxV2::new(&mut host), &popout_node).as_slice(),
      [UiOp::AttachClick(_), UiOp::AttachMouseDown(_)]
   ));

   let _ = p.on_ui(
      &mut CxV2::new(&mut host),
      &dot_node(
         4,
         Some("role-dot-42"),
         None,
         Some(0xE74C_3CFF),
         0,
         None,
         vec![auto_anc("message-row-42")],
      ),
   );
   let name_ops = p.on_ui_text(
      &mut CxV2::new(&mut host),
      &text_snap(
         "Dave",
         &["message-row-42", "name-42"],
         TextContext::MessageAuthor,
      ),
   );
   assert_eq!(name_ops, vec![UiTextOp::SetColor(UiColor::Rgba(
      0xE74C_3CFF
   ))]);

   let body_ops = p.on_ui_text(
      &mut CxV2::new(&mut host),
      &text_snap(
         "Hello world",
         &["message-row-42", "message-content-42"],
         TextContext::Unknown,
      ),
   );
   assert!(body_ops.is_empty());

   // 2.0.101686 author anchors + dotted chat-row-<id>.* paths +
   // TextContext::MessageAuthor on `el`.
   let dotted_id = 140_000_000_000_000_011u64;
   let _ = p.on_ui(
      &mut CxV2::new(&mut host),
      &dot_node(
         4,
         Some("role-dot-11"),
         None,
         Some(0x9B59_B6FF),
         0,
         None,
         vec![auto_anc(&format!(
            "chat-row-{dotted_id}.3.0.0.0.0.ktext-0.1"
         ))],
      ),
   );
   let msg_author = format!("message-author-{dotted_id}");
   let msg_styled = format!("message-styled-name-{dotted_id}");
   for (tail, ctx) in [
      ("author", TextContext::Unknown),
      (msg_author.as_str(), TextContext::Unknown),
      (msg_styled.as_str(), TextContext::Unknown),
      ("el", TextContext::MessageAuthor),
   ] {
      let ops = p.on_ui_text(
         &mut CxV2::new(&mut host),
         &text_snap(
            "Dave",
            &[&format!("chat-row-{dotted_id}.3.0.0.0.0.ktext-0.1"), tail],
            ctx,
         ),
      );
      assert_eq!(
         ops,
         vec![UiTextOp::SetColor(UiColor::Rgba(0x9B59_B6FF))],
         "tail={tail}"
      );
   }
   assert!(
      p.on_ui_text(
         &mut CxV2::new(&mut host),
         &text_snap(
            "Dave",
            &["chat-row-140000000000000011.3.0", "el"],
            TextContext::Unknown
         ),
      )
      .is_empty()
   );

   p.apply_disable(&mut CxV2::new(&mut host));
   let cleared = p.on_ui_text(
      &mut CxV2::new(&mut host),
      &text_snap(
         "Dave",
         &["message-row-42", "name-42"],
         TextContext::MessageAuthor,
      ),
   );
   assert!(cleared.is_empty());
}

#[test]
fn attaches_click_on_hosted_role_dot_wrapper_and_matches_popout_dot_only() {
   let mut host = MockDotHost::default();
   let mut p = BetterRoleDot::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let inner = p.on_ui(
      &mut CxV2::new(&mut host),
      &dot_node(
         TARGET_HOSTED_ROLE_DOT,
         None,
         None,
         Some(0x2ECC_71FF),
         0,
         None,
         vec![anc("msg", Some(77)), anc("el", Some(9632017673654971199))],
      ),
   );
   assert!(inner.is_empty());

   let wrapper = p.on_ui(
      &mut CxV2::new(&mut host),
      &dot_node(
         TARGET_HOSTED_ROLE_DOT_PARENT,
         Some("el"),
         Some(9632017673654971199),
         None,
         1,
         None,
         vec![anc("msg", Some(77))],
      ),
   );
   assert!(matches!(wrapper.as_slice(), [
      UiOp::AttachClick(_),
      UiOp::AttachMouseDown(_)
   ]));

   let popout_anc = vec![
      anc("profile-body", None),
      anc(HOSTED_ROLES_MSG_ID, None),
      anc("el", Some(5_961_109_052_761_576_391)),
      anc("el", Some(42_000_000_000_000_001)),
   ];
   let valid_dot = dot_node(
      TARGET_PROFILE_ROLES_WITHIN,
      None,
      None,
      Some(0x2ECC_71FF),
      0,
      None,
      popout_anc.clone(),
   );
   assert!(p.on_ui(&mut CxV2::new(&mut host), &valid_dot).is_empty());

   host.settings.insert(
      "copyRoleColorInProfilePopout".into(),
      SettingValue::Bool(true),
   );
   assert!(matches!(
      p.on_ui(&mut CxV2::new(&mut host), &valid_dot).as_slice(),
      [UiOp::AttachMouseDown(_)]
   ));
   // pb-roles-list works without legacy numbered `el` ancestor.
   let pb_dot = dot_node(
      TARGET_PB_ROLES_LIST_WITHIN,
      None,
      None,
      Some(0x2ECC_71FF),
      0,
      None,
      vec![anc(PB_ROLES_LIST_ID, None)],
   );
   assert!(matches!(
      p.on_ui(&mut CxV2::new(&mut host), &pb_dot).as_slice(),
      [UiOp::AttachMouseDown(_)]
   ));

   // Named pill, multi-child card, labelled button, and unrelated profile node
   // are ignored.
   assert!(
      p.on_ui(
         &mut CxV2::new(&mut host),
         &dot_node(
            TARGET_PROFILE_ROLES_WITHIN,
            Some("el"),
            None,
            Some(0x2ECC_71FF),
            2,
            None,
            popout_anc.clone()
         )
      )
      .is_empty()
   );
   assert!(
      p.on_ui(
         &mut CxV2::new(&mut host),
         &dot_node(
            TARGET_PROFILE_ROLES_WITHIN,
            None,
            None,
            Some(0x2ECC_71FF),
            2,
            None,
            popout_anc.clone()
         )
      )
      .is_empty()
   );
   assert!(
      p.on_ui(
         &mut CxV2::new(&mut host),
         &dot_node(
            TARGET_PROFILE_ROLES_WITHIN,
            None,
            None,
            Some(0x2ECC_71FF),
            0,
            Some("View All Roles"),
            popout_anc
         )
      )
      .is_empty()
   );
   assert!(
      p.on_ui(
         &mut CxV2::new(&mut host),
         &dot_node(
            TARGET_PROFILE_ROLES_WITHIN,
            None,
            None,
            Some(0x2ECC_71FF),
            0,
            None,
            vec![anc("profile-body", None), anc("el", Some(99))]
         )
      )
      .is_empty()
   );

   let v = p.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_ev("role-dot-popout-copy", "#2ecc71"),
   );
   assert!(v.stop_propagation);
   assert_eq!(host.clipboard, vec!["#2ecc71"]);

   // When popout copy is disabled, stop_propagation must be false.
   host.settings.insert(
      "copyRoleColorInProfilePopout".into(),
      SettingValue::Bool(false),
   );
   let v_disabled = p.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_ev("role-dot-popout-copy", "#2ecc71"),
   );
   assert!(!v_disabled.stop_propagation);
   assert_eq!(host.clipboard.len(), 1);
}
