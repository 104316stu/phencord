//! Unit tests for `PreviewMessage` manifest parity, markdown rendering, and
//! composer flow.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   ImplementedHooks,
   ParentTarget,
   ToastKind,
   UiActionEvent,
   UiElement,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   testing::TestHarnessV2,
};

use crate::{
   ACTION_PREVIEW,
   MAX_PREVIEW_OUTPUT_BYTES,
   PANEL_ID,
   PreviewMessage,
   render_message_preview,
};

fn composer_node() -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            None,
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        5,
      background_rgba:    None,
      view_id:            Some(7),
      nearest_id:         Some("composer-scroller".to_owned()),
      ancestors:          Vec::new(),
   }
}

fn preview_action() -> UiActionEvent {
   UiActionEvent {
      action_id:    ACTION_PREVIEW.to_owned(),
      target_id:    None,
      payload_json: None,
   }
}

#[test]
fn manifest_matches_catalog_and_declares_minimal_grants() {
   let m = PreviewMessage::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "previewMessage");
   assert_eq!(m.base.name, "PreviewMessage");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Chat", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![
      Grant::Notifications,
      Grant::UiSurface,
      Grant::Time,
   ]);
   assert!(!m.base.needs.contains(&Grant::OutgoingMessage));
   assert!(!m.hooks.contains(ImplementedHooks::OUTGOING_MESSAGE));
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::ComposerRead,
      GrantV2::SettingsPanelSnapshot,
   ]);
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
}

#[test]
fn injects_preview_button_using_allowlisted_eye_icon() {
   let mut harness = TestHarnessV2::<PreviewMessage>::new();
   harness.enable().expect("enable");
   // The row with the gift, GIF and emoji buttons.
   let row = UiTarget::ParentOf(ParentTarget {
      child: UiLeafTarget::Id("emoji-tooltip".to_owned()),
      depth: 1,
   });
   assert_eq!(harness.host().ui_targets, [row]);

   let ops = harness.dispatch_ui(&composer_node());
   assert_eq!(ops.len(), 1);
   match &ops[0] {
      UiOp::InsertElement(UiInsert {
         index: 0,
         element: UiElement::Leaf(UiLeafElement::IconButton(spec)),
      }) => {
         assert_eq!(spec.action_id, ACTION_PREVIEW);
         assert_eq!(spec.icon_name, "Eye");
         assert_eq!(spec.tooltip.as_deref(), Some("Preview message"));
      },
      other => panic!("expected Eye IconButton, got {other:?}"),
   }
   let nobody_may_write = UiNodeSnapshot {
      child_count: 0,
      ..composer_node()
   };
   assert!(harness.dispatch_ui(&nobody_may_write).is_empty());

   harness.disable();
   assert!(harness.host().ui_targets.is_empty());
   assert!(!harness.host().panel_snapshots.contains_key(PANEL_ID));
   assert!(harness.dispatch_ui(&composer_node()).is_empty());
}

#[test]
fn renders_markdown_spoilers_code_mentions_links_and_timestamps() {
   let input = "# Hello **world** and *friends*\n\
                 Check `snake_case_var` and ||hidden **secret**|| with ~~old~~ text\n\
                 > quoted <@123456789012345678> <#223456789012345678> <@&323456789012345678>\n\
                 Time <t:1700000000:R> <:wave:423456789012345678> [docs](https://example.com)\n\
                 ```rust\n\
                 let x = **not_bold**;\n\
                 ```";
   let rendered = render_message_preview(input).expect("preview");
   assert!(rendered.has_formatting);
   assert_eq!(rendered.code_blocks, 1);
   assert_eq!(rendered.spoilers, 1);
   assert_eq!(rendered.mentions, 3);
   assert_eq!(rendered.timestamps, 1);
   assert!(!rendered.truncated);
   assert!(rendered.preview.contains("▸ Hello world and friends"));
   assert!(rendered.preview.contains("«snake_case_var»"));
   assert!(rendered.preview.contains("[spoiler: hidden secret]"));
   assert!(rendered.preview.contains("~old~"));
   assert!(rendered.preview.contains("│ quoted @123456789012345678"));
   assert!(rendered.preview.contains("#223456789012345678"));
   assert!(rendered.preview.contains("@role-323456789012345678"));
   assert!(rendered.preview.contains("2023-11-14 22:13 UTC (relative)"));
   assert!(rendered.preview.contains(":wave:"));
   assert!(rendered.preview.contains("docs (https://example.com)"));
   assert!(
      rendered
         .preview
         .contains("[code: rust]\n  let x = **not_bold**;\n[/code]")
   );
}

#[test]
fn preserves_snake_case_identifiers_without_italicizing() {
   let rendered = render_message_preview("foo_bar_baz and _italic_").expect("preview");
   assert!(rendered.preview.contains("foo_bar_baz and italic"));
}

#[test]
fn handles_empty_and_whitespace_drafts_cleanly() {
   assert!(render_message_preview("").is_none());
   assert!(render_message_preview("   \n\t  ").is_none());

   let mut harness = TestHarnessV2::<PreviewMessage>::new();
   harness.host_mut().v1.active_channel_id = Some("100000000000000001".to_owned());
   harness.enable().expect("enable");

   harness.dispatch_ui_action(&preview_action());
   harness.dispatch_composer_text(1, Some("   \n "));

   assert!(harness.plugin().last_preview().is_none());
   assert!(!harness.host().panel_snapshots.contains_key(PANEL_ID));
   assert!(harness.host().v1.local_notices.is_empty());
   assert_eq!(harness.host().typed_toasts.len(), 1);
   assert_eq!(harness.host().typed_toasts[0].1, ToastKind::Info);
   assert!(harness.host().typed_toasts[0].0.contains("empty"));

   // Missing composer text (`None`) behaves the same.
   harness.dispatch_ui_action(&preview_action());
   harness.dispatch_composer_text(2, None);
   assert!(harness.plugin().last_preview().is_none());
   assert_eq!(harness.host().typed_toasts.len(), 2);
}

#[test]
fn full_preview_flow_publishes_panel_notice_and_toast_and_ignores_stale_req() {
   let mut harness = TestHarnessV2::<PreviewMessage>::new();
   harness.host_mut().v1.active_channel_id = Some("100000000000000001".to_owned());
   harness.host_mut().v1.now_ms = 1_000;
   harness.enable().expect("enable");

   harness.dispatch_ui_action(&preview_action());
   harness.dispatch_ui_action(&preview_action());
   // Stale/unknown request id must be ignored and keep the pending read alive.
   harness.dispatch_composer_text(999, Some("stale"));
   assert!(harness.plugin().last_preview().is_none());

   harness.dispatch_composer_text(1, Some("**Ship** `it` ||now||"));
   let preview = harness.plugin().last_preview().expect("preview");
   assert_eq!(preview.preview, "Ship «it» [spoiler: now]");

   let panel_json = harness
      .host()
      .panel_snapshots
      .get(PANEL_ID)
      .expect("panel snapshot");
   let panel: serde_json::Value = serde_json::from_str(panel_json).expect("valid json");
   assert_eq!(panel["preview"], "Ship «it» [spoiler: now]");
   assert_eq!(panel["spoilers"], 1);

   assert!(harness.host().v1.local_notices.is_empty());
   assert_eq!(harness.host().typed_toasts.len(), 1);
   assert!(
      harness.host().typed_toasts[0]
         .0
         .contains("Ship «it» [spoiler: now]")
   );
}

#[test]
fn truncates_oversized_unicode_draft_on_char_boundary() {
   let draft = "🚀".repeat(1_500);
   let rendered = render_message_preview(&draft).expect("preview");
   assert!(rendered.truncated);
   assert!(rendered.preview.len() <= MAX_PREVIEW_OUTPUT_BYTES);
   assert!(std::str::from_utf8(rendered.preview.as_bytes()).is_ok());
}
