//! Unit tests for `wasm_v2_io`: atomic fast-path flags, REST subscription
//! union & revocation, cross-OS `rest_drainer`, SSRF-safe `attachment_fetch`,
//! `ui_tap` op translation/bounds, menus, composer/picker/upload, `rest_send`,
//! `store_read`, and `ScanAvailability::rest_intercept`.

#![forbid(unsafe_code)]

use std::{
   io::{
      Read,
      Write,
   },
   net::{
      IpAddr,
      Ipv4Addr,
      Ipv6Addr,
      SocketAddr,
      TcpListener,
   },
   sync::{
      Arc,
      Mutex,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_sdk::{
   types::{
      HostError,
      UiActionEvent,
   },
   types_v2::UiColor as WitUiColor,
   types_v2_rest::{
      AttachmentPayload,
      FilenameAnonymiseMode,
      GetMessageRoute,
      GetReactionsRoute,
      GuildNotificationPatch,
      PatchGuildSettingsRoute,
      PatchMessageEmbedsRoute,
      PickerSendEvent,
      PickerVerdict,
      ReactionKind,
      RestInterceptClass,
      RestInterceptEvent,
      RestResponse,
      RestRoute,
      StoreQuery,
      StoreSnapshotEntry,
      UploadFilenamePolicy,
   },
   types_v2_ui::{
      DispatchPhase,
      DynamicMenuItem,
      MenuKind,
      MenuTarget,
      MouseButton,
      ParentTarget,
      TextContext,
      UiBoxSpec,
      UiButtonSpec,
      UiElement,
      UiIconButtonSpec,
      UiIconSpec,
      UiLeafElement,
      UiLeafTarget,
      UiMouseBinding,
      UiMouseEvent,
      UiMouseVerdict,
      UiNodeSnapshot,
      UiOp,
      UiTarget,
      UiTextOp,
      UiTextSnapshot,
   },
};
use phencord_wasm_host::security_v2::MAX_ATTACHMENT_BYTES;

use super::{
   IoCallbacks,
   attachment_fetch,
   backend,
   dispatch,
   rest_drainer,
   rest_store_bridge,
   state,
   ui_bridge,
};
use crate::{
   actions::tests_store::{
      MockStore,
      StoreActionsTestGuard,
   },
   plugins::api::{
      MOD_SHIFT,
      Ui,
      UiColor as HostUiColor,
      actions::{
         RestResponse as HostRestResponse,
         StoreChannel,
         StoreGuild,
         StoreMember,
         StoreReadState,
         StoreRelationship,
         StoreRole,
         StoreUser,
         StoreVoiceState,
      },
      menus::{
         MenuKind as HostMenuKind,
         MenuTarget as HostMenuTarget,
      },
   },
   rest_intercept::{
      ObservedRestEvent,
      RestInterceptClass as HostInterceptClass,
      push_observed_for_tests,
   },
};

struct ResetGuard {
   _lock: std::sync::MutexGuard<'static, ()>,
}

impl ResetGuard {
   fn new() -> Self {
      let lock = state::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
      state::reset_for_tests();
      Self { _lock: lock }
   }
}

impl Drop for ResetGuard {
   fn drop(&mut self) {
      state::reset_for_tests();
   }
}

fn wait_until(timeout: Duration, pred: impl Fn() -> bool) -> bool {
   let deadline = Instant::now() + timeout;
   while Instant::now() < deadline {
      if pred() {
         return true;
      }
      std::thread::sleep(Duration::from_millis(10));
   }
   pred()
}

fn spawn_http_once(status: &str, headers: &[(&str, &str)], body: Vec<u8>) -> String {
   let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
   let addr = listener.local_addr().expect("local addr");
   let status = status.to_owned();
   let headers: Vec<(String, String)> = headers
      .iter()
      .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
      .collect();
   std::thread::spawn(move || {
      if let Ok((mut stream, _)) = listener.accept() {
         let mut req_buf = [0u8; 1024];
         let _ = stream.read(&mut req_buf);
         let mut head = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
         for (k, v) in headers {
            head.push_str(&format!("{k}: {v}\r\n"));
         }
         head.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
         let _ = stream.write_all(head.as_bytes());
         let _ = stream.write_all(&body);
         let _ = stream.flush();
      }
   });
   format!("http://{addr}/test.bin")
}

#[test]
fn fast_path_flags_start_clear_and_revoke_cleanly() {
   let _g = ResetGuard::new();
   assert!(!state::has_ui_targets());
   assert!(!state::has_ui_text_scopes());
   assert!(!state::has_any_ui_hook());
   assert!(!state::has_menu_contributors());
   assert!(!state::has_menu_p1_contributors());
   assert!(!state::has_menu_p2_contributors());
   assert!(!state::has_picker_intercept());
   assert!(!state::has_upload_filename_hook());
   assert_eq!(state::subscribed_rest_classes(), 0);

   backend::set_ui_targets("p1", &[UiTarget::Leaf(UiLeafTarget::Id(
      "account-row".into(),
   ))])
   .unwrap();
   backend::set_ui_text_scopes("p1", &[UiTarget::Leaf(UiLeafTarget::IdPrefix(
      "message-row-".into(),
   ))])
   .unwrap();
   backend::register_menu_contributor("p1", &[MenuKind::Message, MenuKind::User]).unwrap();
   backend::set_picker_send_policy("p1", true, false).unwrap();
   backend::set_upload_filename_callback("p1", true).unwrap();
   backend::subscribe_rest_responses("p1", &[RestInterceptClass::ChannelMessages]).unwrap();

   assert!(state::has_ui_targets());
   assert!(state::has_ui_text_scopes());
   assert!(state::has_any_ui_hook());
   assert!(state::has_menu_contributors());
   assert!(state::has_menu_p1_contributors());
   assert!(state::has_menu_p2_contributors());
   assert!(state::wants_gif_picker());
   assert!(!state::wants_sticker_picker());
   assert!(state::has_upload_filename_callback());
   assert_eq!(
      state::subscribed_rest_classes(),
      HostInterceptClass::ChannelMessages.bit()
   );

   state::revoke_plugin("p1");

   assert!(!state::has_ui_targets());
   assert!(!state::has_ui_text_scopes());
   assert!(!state::has_any_ui_hook());
   assert!(!state::has_menu_contributors());
   assert!(!state::has_menu_p1_contributors());
   assert!(!state::has_menu_p2_contributors());
   assert!(!state::has_picker_intercept());
   assert!(!state::has_upload_filename_hook());
   assert_eq!(state::subscribed_rest_classes(), 0);
}

#[test]
fn rest_subscriptions_union_and_drainer_delivers_then_stops() {
   let _g = ResetGuard::new();
   assert!(!rest_drainer::is_drainer_running());

   let received: Arc<Mutex<Vec<(String, RestInterceptEvent)>>> = Arc::default();
   let rec_cb = Arc::clone(&received);
   state::set_callbacks(IoCallbacks {
      on_rest_intercept: Some(Arc::new(move |pid, ev| {
         rec_cb
            .lock()
            .unwrap()
            .push((pid.to_owned(), RestInterceptEvent::clone(ev)));
      })),
      ..IoCallbacks::default()
   });

   backend::subscribe_rest_responses("alpha", &[
      RestInterceptClass::ChannelMessages,
      RestInterceptClass::GuildProfile,
   ])
   .unwrap();
   backend::subscribe_rest_responses("beta", &[RestInterceptClass::GuildProfile]).unwrap();
   state::flush_deferred_io_side_effects();

   let expected_union =
      HostInterceptClass::ChannelMessages.bit() | HostInterceptClass::GuildProfile.bit();
   assert_eq!(state::subscribed_rest_classes(), expected_union);
   assert!(wait_until(
      Duration::from_secs(2),
      rest_drainer::is_drainer_running
   ));

   push_observed_for_tests(ObservedRestEvent {
      class:          HostInterceptClass::GuildProfile,
      status_code:    200,
      channel_id:     None,
      guild_id:       Some(123_456_789_012_345_678),
      sanitized_path: "/guilds/123456789012345678".into(),
      body_json:      r#"{"name":"Phencord"}"#.into(),
   });
   rest_drainer::notify_rest_observed();

   assert!(wait_until(Duration::from_secs(2), || {
      received.lock().unwrap().len() == 2
   }));
   {
      let got = received.lock().unwrap();
      let ids: Vec<&str> = got.iter().map(|(id, _)| id.as_str()).collect();
      assert_eq!(ids, vec!["alpha", "beta"]);
      assert_eq!(got[0].1.class, RestInterceptClass::GuildProfile);
      assert_eq!(got[0].1.guild_id.as_deref(), Some("123456789012345678"));
      assert_eq!(got[0].1.body_json, r#"{"name":"Phencord"}"#);
   }

   // Revoking alpha leaves beta subscribed, so drainer stays active.
   state::revoke_plugin("alpha");
   state::flush_deferred_io_side_effects();
   assert_eq!(
      state::subscribed_rest_classes(),
      HostInterceptClass::GuildProfile.bit()
   );
   assert!(rest_drainer::is_drainer_running());

   // Revoking beta drops union to 0 and stops drainer cleanly.
   state::revoke_plugin("beta");
   state::flush_deferred_io_side_effects();
   assert_eq!(state::subscribed_rest_classes(), 0);
   assert!(wait_until(Duration::from_secs(2), || {
      !rest_drainer::is_drainer_running()
   }));
}

#[test]
fn attachment_fetch_validates_ssrf_and_bounds_loopback_stream() {
   let _g = ResetGuard::new();

   for ok in [
      "https://cdn.discordapp.com/attachments/1/2/a.png",
      "https://media.discordapp.net/attachments/1/2/b.png",
      "https://cdn.discordapp.com:443/a.png",
   ] {
      assert!(backend::is_valid_attachment_url(ok), "expected valid: {ok}");
   }
   for bad in [
      "http://cdn.discordapp.com/a.png",
      "https://cdn.discord.com/icons/1/hash.png",
      "https://cdn.discordapp.com:8443/a.png",
      "https://user@cdn.discordapp.com/a.png",
      "https://cdn.discordapp.com.evil.com/a.png",
      "https://evil.example/a.png",
      "https://127.0.0.1/a.png",
      "https://[::1]/a.png",
      "https://localhost/a.png",
      "file:///etc/passwd",
   ] {
      assert!(
         !backend::is_valid_attachment_url(bad),
         "expected reject: {bad}"
      );
   }

   assert_eq!(
      backend::fetch_attachment("p1", "https://evil.example/a.png"),
      Err(HostError::InvalidArgument)
   );

   let blocked_ips = [
      IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
      IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
      IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
      IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)),
      IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
      IpAddr::V6(Ipv6Addr::LOCALHOST),
      IpAddr::V6("::ffff:127.0.0.1".parse().unwrap()),
      IpAddr::V6("fe80::1".parse().unwrap()),
      IpAddr::V6("fc00::1".parse().unwrap()),
   ];
   for ip in blocked_ips {
      let sa = SocketAddr::new(ip, 443);
      assert!(
         attachment_fetch::filter_public_socket_addrs([sa]).is_err(),
         "must block {ip}"
      );
   }
   let pub_sa = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(162, 159, 128, 232)), 443);
   assert_eq!(
      attachment_fetch::filter_public_socket_addrs([pub_sa]).unwrap(),
      vec![pub_sa]
   );

   // Real loopback server tests: ok, >512 KiB reject, 302 reject, cancel.
   let ok_url = spawn_http_once(
      "200 OK",
      &[("Content-Type", "image/png")],
      b"PNGDATA".to_vec(),
   );
   let ok = attachment_fetch::fetch_loopback_for_tests(
      &ok_url,
      MAX_ATTACHMENT_BYTES,
      &AtomicBool::new(false),
   )
   .unwrap();
   assert_eq!(ok.content_type.as_deref(), Some("image/png"));
   assert_eq!(ok.bytes, b"PNGDATA");

   let big_url = spawn_http_once(
      "200 OK",
      &[("Content-Type", "application/octet-stream")],
      vec![b'x'; MAX_ATTACHMENT_BYTES + 1],
   );
   assert_eq!(
      attachment_fetch::fetch_loopback_for_tests(
         &big_url,
         MAX_ATTACHMENT_BYTES,
         &AtomicBool::new(false),
      ),
      Err(HostError::LimitExceeded)
   );

   let redir_url = spawn_http_once(
      "302 Found",
      &[("Location", "http://127.0.0.1:9/secret")],
      Vec::new(),
   );
   assert_eq!(
      attachment_fetch::fetch_loopback_for_tests(
         &redir_url,
         MAX_ATTACHMENT_BYTES,
         &AtomicBool::new(false),
      ),
      Err(HostError::Unavailable)
   );

   let pre_cancelled = AtomicBool::new(true);
   let cursor = std::io::Cursor::new(vec![0u8; 64]);
   assert_eq!(
      attachment_fetch::read_bounded_cancelable(cursor, MAX_ATTACHMENT_BYTES, &pre_cancelled),
      Err(HostError::Unavailable)
   );

   // Cancel handle ownership & late-completion suppression.
   type AttachmentOut = Vec<(String, u64, Result<AttachmentPayload, HostError>)>;
   let delivered: Arc<Mutex<AttachmentOut>> = Arc::default();
   let del_cb = Arc::clone(&delivered);
   state::set_callbacks(IoCallbacks {
      on_attachment_response: Some(Arc::new(move |pid, req_id, res| {
         del_cb.lock().unwrap().push((pid.to_owned(), req_id, res));
      })),
      ..IoCallbacks::default()
   });
   let (req_id, flag) = state::alloc_request("owner", state::RequestKind::Attachment).unwrap();
   assert_eq!(
      backend::cancel_request("other", req_id),
      Err(HostError::PermissionDenied)
   );
   backend::cancel_request("owner", req_id).unwrap();
   assert!(flag.load(Ordering::Acquire));
   let late_url = spawn_http_once("200 OK", &[], b"late".to_vec());
   attachment_fetch::fetch_attachment_with_custom_agent_for_tests(
      "owner",
      &late_url,
      flag,
      req_id,
      MAX_ATTACHMENT_BYTES,
   )
   .unwrap();
   assert!(delivered.lock().unwrap().is_empty());
   assert_eq!(attachment_fetch::active_worker_count(), 0);
}

#[test]
fn ui_tap_matching_op_bounds_and_action_slot_roundtrip() {
   let _g = ResetGuard::new();

   backend::set_ui_targets("p1", &[
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("message-row-".into())),
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Label("Reply".into()),
         depth: 99,
      }),
      UiTarget::Within(UiLeafTarget::Id("account-row".into())),
   ])
   .unwrap();
   assert_eq!(
      backend::set_ui_targets("p1", &vec![
         UiTarget::Leaf(UiLeafTarget::Id("x".into()));
         33
      ]),
      Err(HostError::LimitExceeded)
   );

   let hits = dispatch::match_ui_targets(None, Some("message-row-12345"), None, &[(
      Some("account-row"),
      None,
      None,
   )]);
   assert_eq!(hits, vec![("p1".to_owned(), 0), ("p1".to_owned(), 2)]);

   // Check icon allowlist and conversion.
   assert!(ui_bridge::allowlisted_icon_name("Copy").is_some());
   assert!(ui_bridge::allowlisted_icon_name("NotARealIcon").is_none());
   assert!(
      ui_bridge::convert_ui_element(
         "p1",
         &UiElement::Leaf(UiLeafElement::Icon(UiIconSpec {
            icon_name: "EvilUnknown".into(),
            size_px:   Some(16.0),
            color:     None,
            tooltip:   None,
         }))
      )
      .is_none()
   );
   let icon = |tooltip: Option<&str>| {
      let icon = UiIconSpec {
         icon_name: "Clock".into(),
         size_px:   None,
         color:     None,
         tooltip:   tooltip.map(str::to_owned),
      };
      ui_bridge::convert_ui_element("p1", &UiElement::Leaf(UiLeafElement::Icon(icon))).unwrap()
   };
   assert!(matches!(icon(Some("Late")), Ui::Tooltip { text, .. } if text == "Late"));
   for none in [None, Some(" ")] {
      assert!(matches!(icon(none), Ui::Icon { .. }));
   }
   let btn = ui_bridge::convert_ui_element(
      "p1",
      &UiElement::Leaf(UiLeafElement::Button(UiButtonSpec {
         action_id:    "click-me".into(),
         label:        "Click".into(),
         tooltip:      None,
         target_id:    Some("msg-1".into()),
         payload_json: Some("{}".into()),
      })),
   )
   .unwrap();
   assert!(matches!(btn, Ui::Button { .. }));

   // Action slot roundtrip + op bounds.
   let mouse_seen: Arc<Mutex<Vec<(String, UiMouseEvent)>>> = Arc::default();
   let mouse_cb = Arc::clone(&mouse_seen);
   state::set_callbacks(IoCallbacks {
      on_ui: Some(Arc::new(|_, _| vec![UiOp::Hide; 17])), // exceeds 16/node
      on_ui_text: Some(Arc::new(|_, _| {
         vec![UiTextOp::SetColor(WitUiColor::Rgba(0xFF00_00FF)); 65] // exceeds 64
      })),
      on_ui_mouse_action: Some(Arc::new(move |pid, ev| {
         mouse_cb.lock().unwrap().push((pid.to_owned(), ev.clone()));
         UiMouseVerdict {
            stop_propagation: true,
         }
      })),
      ..IoCallbacks::default()
   });

   let dummy_node = UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some("account-row".into()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         Some("account-row".into()),
      ancestors:          Vec::new(),
   };
   let mut used = 0usize;
   assert!(dispatch::dispatch_on_ui("p1", &dummy_node, &mut used).is_empty());

   let dummy_text = UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "hello".into(),
      context:           TextContext::MessageAuthor,
      has_plain_color:   true,
      id_path:           Vec::new(),
      ancestor_divs:     1,
      runs:              Vec::new(),
   };
   assert!(dispatch::dispatch_on_ui_text("p1", &dummy_text).is_empty());

   let binding = UiMouseBinding {
      action_id:    "open-raw".into(),
      button:       MouseButton::Right,
      phase:        DispatchPhase::Capture,
      target_id:    Some("m42".into()),
      payload_json: Some(r#"{"x":1}"#.into()),
   };
   let mut host_mouse = ui_bridge::convert_mouse_binding("p1", &binding);
   host_mouse.action.modifiers = MOD_SHIFT;
   dispatch::dispatch_ui_action(host_mouse.action);
   let got = mouse_seen.lock().unwrap();
   assert_eq!(got.len(), 1);
   assert_eq!(got[0].0, "p1");
   assert_eq!(got[0].1.action_id, "open-raw");
   assert_eq!(got[0].1.button, MouseButton::Right);
   assert_eq!(got[0].1.phase, DispatchPhase::Capture);
   assert!(got[0].1.shift);
   assert!(!got[0].1.ctrl);
}

#[test]
fn menus_composer_picker_and_upload_filename_adapters() {
   let _g = ResetGuard::new();

   let clicks: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
   let clicks_cb = Arc::clone(&clicks);
   state::set_callbacks(IoCallbacks {
      build_menu_items: Some(Arc::new(|_, _| {
         vec![
            DynamicMenuItem {
               item_id:  "copy-id".into(),
               label:    "Copy ID".into(),
               sublabel: None,
               danger:   true,
               disabled: false,
            },
            DynamicMenuItem {
               item_id:  "disabled-item".into(),
               label:    "Hidden".into(),
               sublabel: None,
               danger:   false,
               disabled: true,
            },
         ]
      })),
      on_menu_click: Some(Arc::new(move |pid, item_id, _| {
         clicks_cb
            .lock()
            .unwrap()
            .push((pid.to_owned(), item_id.to_owned()));
      })),
      on_picker_send: Some(Arc::new(|_, ev| {
         match ev {
            PickerSendEvent::GifUrl(u) => PickerVerdict::InsertIntoComposer(u.clone()),
            PickerSendEvent::StickerId(_) => PickerVerdict::Block,
         }
      })),
      rewrite_upload_name: Some(Arc::new(|_, _| Some("../../CON.txt\u{202E}".into()))),
      ..IoCallbacks::default()
   });

   assert_eq!(
      backend::register_menu_contributor("m1", &[
         MenuKind::Role,
         MenuKind::Guild,
         MenuKind::Message,
         MenuKind::User,
         MenuKind::Channel,
      ]),
      Err(HostError::LimitExceeded)
   );
   backend::register_menu_contributor("m1", &[MenuKind::Message]).unwrap();
   let target = HostMenuTarget::new(HostMenuKind::Message);
   let items = dispatch::collect_menu_items(&target);
   assert_eq!(items.len(), 1);
   assert!(items[0].danger);
   (items[0].on_click)(target.clone());
   assert_eq!(*clicks.lock().unwrap(), vec![(
      "m1".into(),
      "copy-id".into()
   )]);

   // Explicit unregister clears menu contributor without revoking other slots.
   backend::unregister_menu_contributors("m1").unwrap();
   assert!(!state::has_menu_contributors());
   (items[0].on_click)(target.clone());
   assert_eq!(clicks.lock().unwrap().len(), 1);

   // Re-register then full revoke also clears click handlers.
   backend::register_menu_contributor("m1", &[MenuKind::Message]).unwrap();
   state::revoke_plugin("m1");
   (items[0].on_click)(target);
   assert_eq!(clicks.lock().unwrap().len(), 1);

   // Composer bounds & snowflake checks.
   assert_eq!(
      backend::composer_insert("c1", &"a".repeat(4097), true),
      Err(HostError::LimitExceeded)
   );
   assert_eq!(
      backend::composer_mention("c1", "not-a-snowflake", "123456789012345678"),
      Err(HostError::InvalidArgument)
   );

   // Picker send verdicts.
   backend::set_picker_send_policy("c1", true, true).unwrap();
   assert_eq!(
      dispatch::eval_picker_send(&PickerSendEvent::GifUrl("https://tenor.com/x.gif".into())),
      PickerVerdict::InsertIntoComposer("https://tenor.com/x.gif".into())
   );
   assert_eq!(
      dispatch::eval_picker_send(&PickerSendEvent::StickerId("99".into())),
      PickerVerdict::Block
   );

   // Upload filename callback sanitization (rejects DOS device "CON.txt") falls
   // back to push policy.
   backend::set_upload_filename_callback("c1", true).unwrap();
   backend::set_upload_filename_policy(
      "c1",
      Some(&UploadFilenamePolicy {
         mode:                 FilenameAnonymiseMode::Consistent,
         name_length:          8,
         consistent_name:      "redacted".into(),
         anonymise_by_default: true,
      }),
   )
   .unwrap();
   assert_eq!(
      dispatch::rewrite_upload_filename("secret.png").as_deref(),
      Some("redacted.png")
   );
}

#[test]
fn one_message_is_taken_out_of_the_list_discord_answers_with() {
   let answer = |status_code: u16, body_json: &str| {
      rest_store_bridge::pick_message("20", RestResponse {
         status_code,
         body_json: body_json.to_owned(),
      })
   };
   let found = answer(200, r#"[{"id":"19"},{"id":"20","content":"hi"}]"#).body_json;
   assert_eq!(
      serde_json::from_str::<serde_json::Value>(&found).unwrap(),
      serde_json::json!({ "id": "20", "content": "hi" })
   );
   // The nearest message stands in for one that is gone.
   assert_eq!(answer(200, r#"[{"id":"19"}]"#).status_code, 404);
   assert_eq!(answer(200, "[]").status_code, 404);
   let refused = answer(403, r#"{"code":50001}"#);
   assert_eq!(
      (refused.status_code, refused.body_json.as_str()),
      (403, r#"{"code":50001}"#)
   );
}

#[test]
fn a_plugin_reads_the_message_it_has_asked_for() {
   use phencord_plugin_translate::Translate;
   use phencord_sdk::testing::TestHarnessV2;

   const MESSAGE: &str = "234567890123456789";
   let mut plugin = TestHarnessV2::<Translate>::new();
   plugin.enable().unwrap();
   plugin.dispatch_menu_click("translate.msg", &MenuTarget {
      kind:       MenuKind::Message,
      guild_id:   None,
      channel_id: Some("123456789012345678".into()),
      message_id: Some(MESSAGE.into()),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   });
   let (request, _) = plugin.host().rest_requests[0].clone();
   let page = format!(r#"[{{"id":"{MESSAGE}","content":"bonjour"}}]"#);
   let answer = rest_store_bridge::pick_message(MESSAGE, RestResponse {
      status_code: 200,
      body_json:   page,
   });
   plugin.dispatch_rest_response(request, Ok(&answer));
   let asked = &plugin.host().http_requests;
   assert!(asked.len() == 1 && asked[0].1.url.ends_with("q=bonjour"));
}

#[test]
fn rest_send_store_read_and_scan_availability_rest_intercept() {
   let _g = ResetGuard::new();
   let actions_guard = StoreActionsTestGuard::new();
   actions_guard.set_full_addrs();
   actions_guard.enable_rest_intercept();

   let (m, p, b) =
      rest_store_bridge::build_rest_request(&RestRoute::GetReactions(GetReactionsRoute {
         channel_id: "123456789012345678".into(),
         message_id: "234567890123456789".into(),
         emoji:      "🔥".into(),
         limit:      50,
         kind:       ReactionKind::Burst,
      }))
      .unwrap();
   assert_eq!(m, crate::plugins::api::actions::Method::Get);
   assert_eq!(
      p,
      "/channels/123456789012345678/messages/234567890123456789/reactions/%F0%9F%94%A5?limit=50&type=1"
   );
   assert!(b.is_none());

   let (m2, p2, b2) = rest_store_bridge::build_rest_request(&RestRoute::PatchMessageEmbeds(
      PatchMessageEmbedsRoute {
         channel_id:      "123456789012345678".into(),
         message_id:      "234567890123456789".into(),
         suppress_embeds: true,
      },
   ))
   .unwrap();
   assert_eq!(m2, crate::plugins::api::actions::Method::Patch);
   assert_eq!(
      p2,
      "/channels/123456789012345678/messages/234567890123456789"
   );
   assert_eq!(b2, Some(serde_json::json!({ "flags": 4 })));

   let (_, gp, gb) = rest_store_bridge::build_rest_request(&RestRoute::PatchGuildSettings(
      PatchGuildSettingsRoute {
         guild_id: "345678901234567890".into(),
         patch:    GuildNotificationPatch {
            muted: Some(true),
            ..GuildNotificationPatch::default()
         },
      },
   ))
   .unwrap();
   assert_eq!(gp, "/users/@me/guilds/345678901234567890/settings");
   assert_eq!(gb, Some(serde_json::json!({ "muted": true })));

   type RestOut = Vec<(u64, Result<RestResponse, HostError>)>;
   type StoreOut = Vec<Result<Vec<StoreSnapshotEntry>, HostError>>;
   let rest_out: Arc<Mutex<RestOut>> = Arc::default();
   let rest_cb = Arc::clone(&rest_out);
   let store_out: Arc<Mutex<StoreOut>> = Arc::default();
   let store_cb = Arc::clone(&store_out);
   state::set_callbacks(IoCallbacks {
      on_rest_response: Some(Arc::new(move |_, id, res| {
         rest_cb.lock().unwrap().push((id, res));
      })),
      on_store_response: Some(Arc::new(move |_, _, res| {
         store_cb.lock().unwrap().push(res);
      })),
      ..IoCallbacks::default()
   });

   let req1 = backend::rest_send(
      "r1",
      &RestRoute::GetMessage(GetMessageRoute {
         channel_id: "123456789012345678".into(),
         message_id: "234567890123456789".into(),
      }),
   )
   .unwrap();
   actions_guard.drain();
   let calls = actions_guard.take_rest_calls();
   assert_eq!(calls.len(), 1);
   assert_eq!(
      calls[0].path,
      "/channels/123456789012345678/messages?limit=1&around=234567890123456789"
   );
   actions_guard.deliver_rest(
      calls[0].slot_id,
      Ok(HostRestResponse {
         status: 200,
         body:   br#"[{"id":"234567890123456789"}]"#.to_vec(),
      }),
   );
   actions_guard.drain();
   {
      let got = rest_out.lock().unwrap();
      assert_eq!(got.len(), 1);
      assert_eq!(got[0].0, req1);
      assert_eq!(
         got[0].1.as_ref().unwrap().body_json,
         r#"{"id":"234567890123456789"}"#
      );
   }

   // Cancelled REST request discards late response.
   let req2 = backend::rest_send("r1", &RestRoute::GetAuthSessions).unwrap();
   actions_guard.drain();
   let calls2 = actions_guard.take_rest_calls();
   backend::cancel_request("r1", req2).unwrap();
   actions_guard.deliver_rest(
      calls2[0].slot_id,
      Ok(HostRestResponse {
         status: 200,
         body:   b"{}".to_vec(),
      }),
   );
   actions_guard.drain();
   assert_eq!(rest_out.lock().unwrap().len(), 1);

   // Store read serialization across all 10 StoreQuery variants.
   let mut mock = MockStore::default();
   let gid = 111_111_111_111_111_111u64;
   let cid = 222_222_222_222_222_222u64;
   let uid = 333_333_333_333_333_333u64;
   let rid = 444_444_444_444_444_444u64;
   mock.users.insert(uid, StoreUser {
      id:                      uid,
      username:                "alice".into(),
      global_name:             Some("Alice".into()),
      avatar:                  None,
      banner:                  None,
      avatar_decoration_asset: None,
      bot:                     false,
      discriminator:           "0".into(),
      public_flags:            0,
   });
   mock.guilds.insert(gid, StoreGuild {
      id: gid,
      name: "TestGuild".into(),
      owner_id: uid,
      ..StoreGuild::default()
   });
   mock.channels.insert(cid, StoreChannel {
      id: cid,
      guild_id: Some(gid),
      name: Some("general".into()),
      ..StoreChannel::default()
   });
   mock.members.insert((gid, uid), StoreMember {
      user_id: uid,
      nick: Some("Ali".into()),
      roles: vec![rid],
      ..StoreMember::default()
   });
   mock.roles.insert(gid, vec![StoreRole {
      id: rid,
      name: "Mod".into(),
      ..StoreRole::default()
   }]);
   mock.relationships.push(StoreRelationship {
      user_id: uid,
      kind: 1,
      ..StoreRelationship::default()
   });
   mock.read_states.insert(cid, StoreReadState {
      channel_id: cid,
      mention_count: 3,
      ..StoreReadState::default()
   });
   mock.voice_states.insert(gid, vec![StoreVoiceState {
      user_id:     uid,
      channel_id:  cid,
      self_mute:   true,
      self_stream: false,
   }]);
   actions_guard.set_mock_store(mock);

   assert_eq!(
      backend::store_read("s1", &[]),
      Err(HostError::InvalidArgument)
   );
   let queries = vec![
      StoreQuery::User(uid.to_string()),
      StoreQuery::Member(gid.to_string(), uid.to_string()),
      StoreQuery::Role(gid.to_string(), rid.to_string()),
      StoreQuery::Guild(gid.to_string()),
      StoreQuery::GuildRoles(gid.to_string()),
      StoreQuery::Channel(cid.to_string()),
      StoreQuery::Relationship(uid.to_string()),
      StoreQuery::ReadState(cid.to_string()),
      StoreQuery::VoiceState(gid.to_string(), uid.to_string()),
      StoreQuery::GuildList,
      StoreQuery::User("999999999999999999".into()),
   ];
   let _sreq = backend::store_read("s1", &queries).unwrap();
   actions_guard.drain();
   let entries = store_out.lock().unwrap().pop().unwrap().unwrap();
   assert_eq!(entries.len(), 11);
   assert!(
      entries[..10]
         .iter()
         .all(|e| e.found && e.snapshot_json.is_some())
   );
   assert!(!entries[10].found && entries[10].snapshot_json.is_none());
   assert!(
      entries[0]
         .snapshot_json
         .as_deref()
         .unwrap()
         .contains("\"alice\"")
   );
}

#[test]
fn rest_drainer_no_deadlock_with_bridge_lock_and_reentrant_subscribe() {
   let _g = ResetGuard::new();
   let bridge_lock: Arc<Mutex<()>> = Arc::default();
   let seen: Arc<std::sync::atomic::AtomicUsize> = Arc::default();

   let bl_cb = Arc::clone(&bridge_lock);
   let seen_cb = Arc::clone(&seen);
   state::set_callbacks(IoCallbacks {
      on_rest_intercept: Some(Arc::new(move |_pid, _ev| {
         let n = {
            let _bg = bl_cb.lock().unwrap_or_else(|e| e.into_inner());
            let n = seen_cb.fetch_add(1, Ordering::AcqRel);
            if n == 0 {
               let _ = backend::subscribe_rest_responses("reentrant", &[
                  RestInterceptClass::ChannelMessages,
               ]);
            }
            n
         };
         if n == 0 {
            state::flush_deferred_io_side_effects();
         }
      })),
      ..IoCallbacks::default()
   });

   let done = Arc::new(AtomicBool::new(false));
   let done_bg = Arc::clone(&done);
   let bl_bg = Arc::clone(&bridge_lock);
   let handle = std::thread::spawn(move || {
      for i in 0..40 {
         {
            let _bg = bl_bg.lock().unwrap_or_else(|e| e.into_inner());
            let classes = if i % 2 == 0 {
               &[RestInterceptClass::ChannelMessages][..]
            } else {
               &[]
            };
            backend::subscribe_rest_responses("p-race", classes).unwrap();
            if i % 2 == 0 {
               push_observed_for_tests(ObservedRestEvent {
                  class:          HostInterceptClass::ChannelMessages,
                  status_code:    200,
                  channel_id:     Some(123_456_789_012_345_678),
                  guild_id:       None,
                  sanitized_path: "/channels/123456789012345678/messages".into(),
                  body_json:      "[]".into(),
               });
               rest_drainer::notify_rest_observed();
            }
         }
         state::flush_deferred_io_side_effects();
         std::thread::yield_now();
      }
      done_bg.store(true, Ordering::Release);
   });

   assert!(wait_until(Duration::from_secs(5), || {
      done.load(Ordering::Acquire)
   }));
   handle.join().unwrap();
   state::revoke_plugin("p-race");
   state::revoke_plugin("reentrant");
   state::flush_deferred_io_side_effects();
   assert!(wait_until(Duration::from_secs(2), || {
      !rest_drainer::is_drainer_running()
   }));
}

#[test]
fn resync_desired_caps_preserves_fakenitro_and_picker_tracks_independently() {
   use crate::plugins::api::HookCaps;
   let _g = ResetGuard::new();

   // Simulate FakeNitro enabling OUTGOING | EDIT | INCOMING (not in native
   // REGISTRY).
   let fn_caps = HookCaps::OUTGOING_MESSAGE
      .union(HookCaps::EDIT_MESSAGE)
      .union(HookCaps::INCOMING_MESSAGE);
   crate::plugin_bus::ensure_caps(fn_caps);
   assert!(crate::plugin_bus::is_outgoing_active_for_tests());

   // Enable GIF then Sticker independently and verify sync predicate.
   assert!(backend::should_sync_picker_hooks(false, false, true, false));
   assert!(backend::should_sync_picker_hooks(true, false, true, true));
   assert!(backend::should_sync_picker_hooks(false, true, true, true));
   assert!(!backend::should_sync_picker_hooks(true, false, true, false));

   backend::set_picker_send_policy("gif", true, false).unwrap();
   assert!(state::wants_gif_picker() && !state::wants_sticker_picker());
   backend::set_picker_send_policy("st", false, true).unwrap();
   assert!(state::wants_gif_picker() && state::wants_sticker_picker());
   backend::set_upload_filename_callback("up", true).unwrap();

   crate::plugin_bus::resync_desired_caps();
   assert!(
      crate::plugin_bus::is_outgoing_active_for_tests(),
      "FakeNitro OUTGOING_MESSAGE must remain active after resync_desired_caps"
   );

   // Oversized InsertIntoComposer fails open to Pass.
   state::set_callbacks(IoCallbacks {
      on_picker_send: Some(Arc::new(|_, _| {
         PickerVerdict::InsertIntoComposer("x".repeat(5000))
      })),
      ..IoCallbacks::default()
   });
   assert_eq!(
      dispatch::eval_picker_send(&PickerSendEvent::GifUrl("https://tenor.com/a.gif".into())),
      PickerVerdict::Pass
   );

   crate::plugin_bus::ensure_caps(HookCaps::NONE);
}

#[test]
fn mouse_slots_content_addressed_and_per_plugin_isolated() {
   let _g = ResetGuard::new();
   let binding = UiMouseBinding {
      action_id:    "copy".into(),
      button:       MouseButton::Left,
      phase:        DispatchPhase::Bubble,
      target_id:    Some("msg-1".into()),
      payload_json: Some(r#"{"k":1}"#.into()),
   };
   let first = ui_bridge::convert_mouse_binding("stable", &binding)
      .action
      .arg;
   for _ in 0..500 {
      let again = ui_bridge::convert_mouse_binding("stable", &binding)
         .action
         .arg;
      assert_eq!(again, first, "identical binding must reuse slot_id");
   }
   assert_eq!(state::mouse_slot_count_for_plugin("stable"), 1);

   // Spamming 300 distinct buttons from plugin "noisy" caps at 256 and never
   // evicts plugin "stable"'s live slot.
   for i in 0..300 {
      let b = UiMouseBinding {
         action_id:    format!("act-{i}"),
         button:       MouseButton::Left,
         phase:        DispatchPhase::Bubble,
         target_id:    Some(format!("row-{i}")),
         payload_json: None,
      };
      let _ = ui_bridge::convert_mouse_binding("noisy", &b);
   }
   assert_eq!(state::mouse_slot_count_for_plugin("noisy"), 256);
   assert!(state::lookup_mouse_action(first).is_some());
}

#[test]
fn wasm_ui_button_dispatch_unique_ids_grant_gate_and_stop_propagation() {
   let _g = ResetGuard::new();
   let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
   let seen_cb = Arc::clone(&seen);
   state::set_callbacks(IoCallbacks {
      has_ui_mouse_grant: Some(Arc::new(|pid| pid == "granted")),
      on_ui_mouse_action: Some(Arc::new(move |pid, ev| {
         seen_cb
            .lock()
            .unwrap()
            .push((pid.to_owned(), ev.action_id.clone()));
         UiMouseVerdict {
            stop_propagation: ev.action_id == "stop",
         }
      })),
      ..IoCallbacks::default()
   });

   let a1 = ui_bridge::bind_action_slot(
      state::ActionKind::UiMouse,
      "granted",
      "stop",
      Some("t1"),
      None,
      MouseButton::Left,
      DispatchPhase::Bubble,
   );
   let a2 = ui_bridge::bind_action_slot(
      state::ActionKind::UiMouse,
      "granted",
      "pass",
      Some("t2"),
      None,
      MouseButton::Left,
      DispatchPhase::Bubble,
   );
   let id1 = crate::gpui::ui_button_element_id_for_tests(super::WASM_UI_PLUGIN_SLOT, a1);
   let id2 = crate::gpui::ui_button_element_id_for_tests(super::WASM_UI_PLUGIN_SLOT, a2);
   assert_ne!(id1, id2);
   assert_eq!(
      id1,
      crate::gpui::ui_button_element_id_for_tests(super::WASM_UI_PLUGIN_SLOT, a1)
   );

   // Dispatch via GPUI button callback AND via plugins::call_on_ui_action.
   crate::gpui::dispatch_ui_click_for_tests(super::WASM_UI_PLUGIN_SLOT as u32, a1);
   crate::plugins::call_on_ui_action(super::WASM_UI_PLUGIN_SLOT, a2);
   assert_eq!(*seen.lock().unwrap(), vec![
      ("granted".into(), "stop".into()),
      ("granted".into(), "pass".into()),
   ]);
   assert!(dispatch::dispatch_ui_action(a1));
   assert!(!dispatch::dispatch_ui_action(a2));

   // Denied grant rejects AttachClick ops AND blocks dispatch_ui_action.
   let denied = ui_bridge::bind_action_slot(
      state::ActionKind::UiMouse,
      "denied",
      "stop",
      None,
      None,
      MouseButton::Left,
      DispatchPhase::Bubble,
   );
   assert!(!dispatch::dispatch_ui_action(denied));
   state::update_callbacks(|cb| {
      cb.on_ui = Some(Arc::new(|_, _| {
         vec![UiOp::AttachClick(UiMouseBinding {
            action_id:    "x".into(),
            button:       MouseButton::Left,
            phase:        DispatchPhase::Bubble,
            target_id:    None,
            payload_json: None,
         })]
      }));
   });
   let snap = UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            None,
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   };
   let mut used = 0;
   assert!(dispatch::dispatch_on_ui("denied", &snap, &mut used).is_empty());
   assert_eq!(
      dispatch::dispatch_on_ui("granted", &snap, &mut used).len(),
      1
   );
}

#[test]
fn attachment_fetch_enforces_overall_deadline_and_https_only() {
   let listener = TcpListener::bind("127.0.0.1:0").unwrap();
   let addr = listener.local_addr().unwrap();
   let server = std::thread::spawn(move || {
      if let Ok((mut stream, _)) = listener.accept() {
         let mut req = [0u8; 512];
         let _ = stream.read(&mut req);
         let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n");
         for _ in 0..20 {
            if stream.write_all(b"x").is_err() {
               break;
            }
            let _ = stream.flush();
            std::thread::sleep(Duration::from_millis(60));
         }
      }
   });
   let url = format!("http://{addr}/slow.bin");
   let start = Instant::now();
   let res = attachment_fetch::fetch_loopback_with_timeout_for_tests(
      &url,
      Duration::from_millis(200),
      MAX_ATTACHMENT_BYTES,
      &AtomicBool::new(false),
   );
   assert_eq!(res, Err(HostError::Internal));
   assert!(start.elapsed() < Duration::from_secs(2));
   let _ = server.join();

   assert_eq!(
      attachment_fetch::cdn_agent_rejects_http_for_tests("http://127.0.0.1:9/x"),
      Err(HostError::Internal)
   );
}

#[test]
fn store_read_caps_lists_and_enforces_entry_and_batch_byte_limits() {
   let _g = ResetGuard::new();
   let gid = 111_111_111_111_111_111u64;
   let mock = MockStore {
      roles: [(
         gid,
         (1..=1000u64)
            .map(|i| {
               StoreRole {
                  id: i,
                  name: format!("r{i}"),
                  ..StoreRole::default()
               }
            })
            .collect(),
      )]
      .into_iter()
      .collect(),
      guilds: (1..=700u64)
         .map(|g| {
            let id = if g == 1 { gid } else { g };
            (id, StoreGuild {
               id,
               name: "g".into(),
               channel_ids: (1..=700).collect(),
               ..StoreGuild::default()
            })
         })
         .collect(),
      members: [((gid, 555), StoreMember {
         user_id: 555,
         roles: (1..=400).collect(),
         ..StoreMember::default()
      })]
      .into_iter()
      .collect(),
      ..MockStore::default()
   };
   let view =
      crate::plugins::api::actions::StoreView::new(crate::actions::StoreBackend::Mock(&mock));
   let raw = rest_store_bridge::snapshot_store_queries(&view, &[
      StoreQuery::GuildRoles(gid.to_string()),
      StoreQuery::Role(gid.to_string(), "999".into()),
      StoreQuery::Guild(gid.to_string()),
      StoreQuery::GuildList,
      StoreQuery::Member(gid.to_string(), "555".into()),
   ]);
   let serialized = rest_store_bridge::serialize_store_snapshots(raw).unwrap();
   let roles_json: Vec<serde_json::Value> =
      serde_json::from_str(serialized[0].snapshot_json.as_deref().unwrap()).unwrap();
   assert_eq!(roles_json.len(), rest_store_bridge::MAX_GUILD_ROLES);
   assert!(
      serialized[1].found,
      "single Role lookup must still find role 999"
   );
   let guild_json: serde_json::Value =
      serde_json::from_str(serialized[2].snapshot_json.as_deref().unwrap()).unwrap();
   assert_eq!(
      guild_json["channel_ids"].as_array().unwrap().len(),
      rest_store_bridge::MAX_GUILD_CHANNELS
   );
   let guild_list: Vec<String> =
      serde_json::from_str(serialized[3].snapshot_json.as_deref().unwrap()).unwrap();
   assert_eq!(guild_list.len(), rest_store_bridge::MAX_GUILD_LIST);
   let member_json: serde_json::Value =
      serde_json::from_str(serialized[4].snapshot_json.as_deref().unwrap()).unwrap();
   assert_eq!(
      member_json["roles"].as_array().unwrap().len(),
      rest_store_bridge::MAX_MEMBER_ROLES
   );

   // Oversized single entry (> 256 KiB) rejected.
   let huge_role = StoreRole {
      id: 1,
      name: "a".repeat(2000),
      ..StoreRole::default()
   };
   let oversized = vec![rest_store_bridge::RawStoreResult::GuildRoles(vec![
      huge_role;
      200
   ])];
   assert_eq!(
      rest_store_bridge::serialize_store_snapshots(oversized),
      Err(HostError::LimitExceeded)
   );

   // Oversized batch total (> 1 MiB) rejected.
   let big_200k = StoreRole {
      id: 1,
      name: "b".repeat(200_000),
      ..StoreRole::default()
   };
   let huge_batch = vec![rest_store_bridge::RawStoreResult::Role(Some(big_200k)); 6];
   assert_eq!(
      rest_store_bridge::serialize_store_snapshots(huge_batch),
      Err(HostError::LimitExceeded)
   );
}

#[test]
fn upload_filename_policy_strict_lazy_and_preserves_extension() {
   let _g = ResetGuard::new();
   assert_eq!(
      backend::set_upload_filename_policy(
         "p1",
         Some(&UploadFilenamePolicy {
            mode:                 FilenameAnonymiseMode::Consistent,
            name_length:          8,
            consistent_name:      "..CON".into(),
            anonymise_by_default: true,
         }),
      ),
      Err(HostError::InvalidArgument)
   );

   // anonymise_by_default == false leaves hook flag false.
   backend::set_upload_filename_policy(
      "p1",
      Some(&UploadFilenamePolicy {
         mode:                 FilenameAnonymiseMode::Consistent,
         name_length:          8,
         consistent_name:      "safe".into(),
         anonymise_by_default: false,
      }),
   )
   .unwrap();
   assert!(!state::has_upload_filename_policy());
   assert!(!state::has_upload_filename_hook());

   // name_length == 128 preserves `.png` extension within 128 bytes.
   let long_pol = UploadFilenamePolicy {
      mode:                 FilenameAnonymiseMode::RandomAlnum,
      name_length:          128,
      consistent_name:      String::new(),
      anonymise_by_default: true,
   };
   let renamed = ui_bridge::apply_upload_filename_policy(&long_pol, "secret.png").unwrap();
   assert!(
      renamed.ends_with(".png"),
      "expected .png preserved: {renamed}"
   );
   assert!(renamed.len() <= 128);

   // name_length == 3 always yields a valid sanitized filename.
   let short_pol = UploadFilenamePolicy {
      mode:                 FilenameAnonymiseMode::RandomAlnum,
      name_length:          3,
      consistent_name:      String::new(),
      anonymise_by_default: true,
   };
   for _ in 0..50 {
      assert!(ui_bridge::apply_upload_filename_policy(&short_pol, "a.jpg").is_some());
   }
}

#[test]
fn parent_of_child_helper_and_wasm_ui_table_indexing() {
   let _g = ResetGuard::new();
   let parent = ParentTarget {
      child: UiLeafTarget::Label("Reply".into()),
      depth: 2,
   };
   assert!(ui_bridge::matches_parent_of_child(
      &parent,
      None,
      None,
      Some("Reply"),
      2
   ));
   assert!(!ui_bridge::matches_parent_of_child(
      &parent,
      None,
      None,
      Some("Reply"),
      1
   ));
   assert!(!ui_bridge::matches_parent_of_child(
      &parent,
      None,
      None,
      Some("Other"),
      2
   ));

   let before = super::ui_table_generation();
   backend::set_ui_targets("p1", &[
      UiTarget::Leaf(UiLeafTarget::Id("tb-pins".into())),
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Label("Reply".into()),
         depth: 9,
      }),
      UiTarget::Within(UiLeafTarget::Id("Hosted<RolesMsg>".into())),
   ])
   .unwrap();
   backend::set_ui_text_scopes("p1", &[UiTarget::Leaf(UiLeafTarget::Id("msg".into()))]).unwrap();
   assert!(super::ui_table_generation() > before);
   // The same again keeps what was learned about the elements of Discord.
   let before = super::ui_table_generation();
   backend::set_ui_text_scopes("p1", &[UiTarget::Leaf(UiLeafTarget::Id("msg".into()))]).unwrap();
   assert_eq!(super::ui_table_generation(), before);
   let table = super::ui_table().unwrap();
   assert_eq!(table.parent_hits.len(), 1);
   assert_eq!(table.parent_hits[0].depth, 4);
   let mut scratch = Vec::new();
   table.direct.find(Some("tb-pins"), None, None, &mut scratch);
   assert_eq!(scratch.len(), 1);
   assert_eq!(
      table.within_mask(Some("Hosted<RolesMsg>"), None, None, &mut scratch),
      1
   );
   assert_eq!(table.scope_mask(Some("msg"), None, None, &mut scratch), 1);
}

#[test]
fn a_plugin_names_a_person_or_a_role_and_gets_only_pictures_of_discord() {
   let picture = |name: &str| {
      let icon = UiElement::Leaf(UiLeafElement::Icon(UiIconSpec {
         icon_name: name.into(),
         size_px:   Some(20.0),
         color:     None,
         tooltip:   None,
      }));
      match ui_bridge::convert_ui_element("typingTweaks", &icon) {
         Some(Ui::Picture {
            url,
            size: 20.0,
            round,
         }) => {
            assert_eq!(round, name.starts_with("avatar:"), "{name}");
            Some(url)
         },
         None => None,
         other => panic!("{other:?}"),
      }
   };
   assert_eq!(
      picture("avatar:110000000000000002/a_0af9").as_deref(),
      Some("https://cdn.discordapp.com/avatars/110000000000000002/a_0af9.png?size=32")
   );
   // (110000000000000002 >> 22) % 6
   assert_eq!(
      picture("avatar:110000000000000002").as_deref(),
      Some("https://cdn.discordapp.com/embed/avatars/3.png")
   );
   assert_eq!(
      picture("role-icon:140000000000000002/0af9").as_deref(),
      Some("https://cdn.discordapp.com/role-icons/140000000000000002/0af9.png?size=32")
   );
   for name in [
      "role-icon:140000000000000002",
      "role-icon:1/../../x",
      "icon:1/a",
      "avatar:",
      "avatar:1/",
      "avatar:1/../../x",
      "avatar:1/a.png?x=",
      "avatar:1/a/b",
      "avatar:+1/a",
      "avatar:x/a",
      "avatar:99999999999999999999999/a",
   ] {
      assert_eq!(picture(name), None, "{name}");
   }
}

#[test]
fn color_state_and_padding_of_an_element_reach_the_window() {
   let _g = ResetGuard::new();
   let button = |color: Option<WitUiColor>, active| {
      let spec = UiIconButtonSpec {
         action_id: "mute".into(),
         icon_name: "Bell".into(),
         tooltip: None,
         target_id: None,
         payload_json: None,
         color,
         active,
      };
      match ui_bridge::convert_ui_element(
         "silentMessageToggle",
         &UiElement::Leaf(UiLeafElement::IconButton(spec)),
      ) {
         Some(Ui::IconButton { color, .. }) => color,
         other => panic!("{other:?}"),
      }
   };
   assert_eq!(button(None, false), None);
   assert_eq!(button(None, true), Some(HostUiColor::Strong));
   let red = Some(WitUiColor::SemanticToken("status-danger".into()));
   assert_eq!(button(red, true), Some(HostUiColor::Error));

   let boxed = |padding_px| {
      UiBoxSpec {
         gap_px: None,
         padding_px,
         children: Vec::new(),
      }
   };
   for (px, want) in [(None, 0.0), (Some(6.0), 6.0)] {
      for element in [UiElement::Row(boxed(px)), UiElement::Column(boxed(px))] {
         match ui_bridge::convert_ui_element("reviewDB", &element) {
            Some(Ui::Row { padding, .. } | Ui::Column { padding, .. }) => assert_eq!(padding, want),
            other => panic!("{other:?}"),
         }
      }
   }
}

#[test]
fn button_and_icon_button_route_to_ui_action_without_ui_mouse_grant() {
   let _g = ResetGuard::new();
   let actions_seen: Arc<Mutex<Vec<(String, UiActionEvent)>>> = Arc::default();
   let mouse_seen: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
   let actions_cb = Arc::clone(&actions_seen);
   let mouse_cb = Arc::clone(&mouse_seen);
   state::set_callbacks(IoCallbacks {
      has_ui_mouse_grant: Some(Arc::new(|pid| pid == "mouse-only")),
      on_ui_action: Some(Arc::new(move |pid, ev| {
         actions_cb
            .lock()
            .unwrap()
            .push((pid.to_owned(), ev.clone()));
      })),
      on_ui_mouse_action: Some(Arc::new(move |pid, ev| {
         mouse_cb
            .lock()
            .unwrap()
            .push((pid.to_owned(), ev.action_id.clone()));
         UiMouseVerdict {
            stop_propagation: true,
         }
      })),
      ..IoCallbacks::default()
   });

   let button = ui_bridge::convert_ui_element(
      "quickMention",
      &UiElement::Leaf(UiLeafElement::Button(UiButtonSpec {
         action_id:    "shared".into(),
         label:        "Mention".into(),
         tooltip:      None,
         target_id:    Some("123456789012345678".into()),
         payload_json: Some(r#"{"from":"button"}"#.into()),
      })),
   )
   .unwrap();
   let Ui::Button {
      action: btn_action, ..
   } = button
   else {
      panic!("expected Ui::Button");
   };

   let icon_button = ui_bridge::convert_ui_element(
      "quickMention",
      &UiElement::Leaf(UiLeafElement::IconButton(UiIconButtonSpec {
         action_id:    "quick_mention".into(),
         icon_name:    "At".into(),
         tooltip:      Some("Mention".into()),
         target_id:    Some("234567890123456789".into()),
         payload_json: None,
         color:        None,
         active:       false,
      })),
   )
   .unwrap();
   let Ui::IconButton {
      icon,
      action: icon_btn_action,
      ..
   } = icon_button
   else {
      panic!("expected Ui::IconButton");
   };
   assert_eq!(icon, "At");

   // Mouse binding with identical tuple must get a distinct slot and still
   // enforce GrantV2::UiTapMouse.
   let mouse_denied = ui_bridge::convert_mouse_binding("quickMention", &UiMouseBinding {
      action_id:    "shared".into(),
      button:       MouseButton::Left,
      phase:        DispatchPhase::Bubble,
      target_id:    Some("123456789012345678".into()),
      payload_json: Some(r#"{"from":"button"}"#.into()),
   });
   assert_ne!(btn_action.arg, mouse_denied.action.arg);

   let mouse_granted = ui_bridge::convert_mouse_binding("mouse-only", &UiMouseBinding {
      action_id:    "role-dot".into(),
      button:       MouseButton::Left,
      phase:        DispatchPhase::Bubble,
      target_id:    None,
      payload_json: None,
   });

   assert!(!dispatch::dispatch_ui_action(btn_action));
   assert!(!dispatch::dispatch_ui_action(icon_btn_action));
   assert!(!dispatch::dispatch_ui_action(mouse_denied.action));
   assert!(dispatch::dispatch_ui_action(mouse_granted.action));

   let got_actions = actions_seen.lock().unwrap();
   assert_eq!(got_actions.len(), 2);
   assert_eq!(got_actions[0].0, "quickMention");
   assert_eq!(got_actions[0].1.action_id, "shared");
   assert_eq!(
      got_actions[0].1.target_id.as_deref(),
      Some("123456789012345678")
   );
   assert_eq!(
      got_actions[0].1.payload_json.as_deref(),
      Some(r#"{"from":"button"}"#)
   );
   assert_eq!(got_actions[1].0, "quickMention");
   assert_eq!(got_actions[1].1.action_id, "quick_mention");
   assert_eq!(
      got_actions[1].1.target_id.as_deref(),
      Some("234567890123456789")
   );
   assert_eq!(got_actions[1].1.payload_json, None);

   assert_eq!(*mouse_seen.lock().unwrap(), vec![(
      "mouse-only".to_owned(),
      "role-dot".to_owned(),
   )]);
}

#[test]
fn allowlisted_icons_cover_at_and_all_wasm_plugin_icons() {
   for icon in [
      "At",
      "AngleBrackets",
      "BellSlash",
      "Calendar",
      "ChevronSmallLeft",
      "Browser",
      "Clock",
      "Copy",
      "Crown",
      "Eye",
      "EyeSlash",
      "Folder",
      "Keyboard",
      "PaperClock",
      "MobilePhone",
      "Screen",
      "VoiceNormal",
   ] {
      assert_eq!(
         ui_bridge::allowlisted_icon_name(icon),
         Some(icon),
         "icon {icon:?} emitted by a WASM plugin must be allowlisted"
      );
   }
   assert!(ui_bridge::allowlisted_icon_name("NotARealIcon").is_none());
}

#[test]
fn deferred_io_side_effects_mark_dirty_and_flush_cleanly() {
   let _g = ResetGuard::new();
   assert_eq!(state::dirty_io_flags_for_tests(), 0);
   assert!(!rest_drainer::is_drainer_running());

   backend::set_ui_targets("p1", &[UiTarget::Leaf(UiLeafTarget::Id("row".into()))]).unwrap();
   assert_eq!(
      state::dirty_io_flags_for_tests(),
      state::IO_DIRTY_UI_SYNC | state::IO_DIRTY_UI_REFRESH
   );
   state::flush_deferred_io_side_effects();
   assert_eq!(state::dirty_io_flags_for_tests(), 0);

   backend::set_ui_text_scopes("p1", &[UiTarget::Leaf(UiLeafTarget::Id("msg".into()))]).unwrap();
   assert_eq!(
      state::dirty_io_flags_for_tests(),
      state::IO_DIRTY_UI_SYNC | state::IO_DIRTY_UI_REFRESH
   );
   state::flush_deferred_io_side_effects();
   assert_eq!(state::dirty_io_flags_for_tests(), 0);

   backend::register_menu_contributor("p1", &[MenuKind::Message, MenuKind::User]).unwrap();
   assert_eq!(
      state::dirty_io_flags_for_tests(),
      state::IO_DIRTY_MENUS_P1 | state::IO_DIRTY_MENUS_P2
   );
   state::flush_deferred_io_side_effects();
   assert_eq!(state::dirty_io_flags_for_tests(), 0);

   backend::set_picker_send_policy("p1", true, false).unwrap();
   assert_eq!(
      state::dirty_io_flags_for_tests(),
      state::IO_DIRTY_BUS_RESYNC
   );
   state::flush_deferred_io_side_effects();
   assert_eq!(state::dirty_io_flags_for_tests(), 0);

   backend::set_upload_filename_callback("p1", true).unwrap();
   assert_eq!(
      state::dirty_io_flags_for_tests(),
      state::IO_DIRTY_BUS_RESYNC
   );
   state::flush_deferred_io_side_effects();
   assert_eq!(state::dirty_io_flags_for_tests(), 0);

   backend::subscribe_rest_responses("p1", &[RestInterceptClass::ChannelMessages]).unwrap();
   assert_eq!(state::dirty_io_flags_for_tests(), state::IO_DIRTY_REST_SYNC);
   assert!(
      !rest_drainer::is_drainer_running(),
      "subscribe_rest_responses must not spawn drainer synchronously"
   );
   state::flush_deferred_io_side_effects();
   assert_eq!(state::dirty_io_flags_for_tests(), 0);
   assert!(wait_until(
      Duration::from_secs(2),
      rest_drainer::is_drainer_running
   ));

   state::revoke_plugin("p1");
   assert_eq!(
      state::dirty_io_flags_for_tests(),
      state::IO_DIRTY_REST_SYNC | state::IO_DIRTY_UI_SYNC | state::IO_DIRTY_UI_REFRESH
   );
   assert!(
      rest_drainer::is_drainer_running(),
      "revoke_plugin must defer drainer stop until flush"
   );
   state::flush_deferred_io_side_effects();
   assert_eq!(state::dirty_io_flags_for_tests(), 0);
   assert!(wait_until(Duration::from_secs(2), || {
      !rest_drainer::is_drainer_running()
   }));
}

#[test]
fn plugins_learn_why_discord_refused_a_request() {
   use serde_json::json;

   use crate::plugins::api::actions::{
      RestError,
      RestResponse as ApiResponse,
   };
   let answer = |res| {
      backend::rest_answer(res).map(|answer| {
         let body: serde_json::Value = serde_json::from_str(&answer.body_json).unwrap();
         (answer.status_code, body)
      })
   };
   let refused = RestError::Api {
      code:    50013,
      message: "Missing Permissions".to_owned(),
      status:  403,
   };
   assert_eq!(
      answer(Err(refused)),
      Ok((
         403,
         json!({ "code": 50013, "message": "Missing Permissions" })
      ))
   );
   assert_eq!(
      answer(Err(RestError::Status(502, "Bad Gateway".to_owned()))),
      Ok((502, json!({ "message": "Bad Gateway" })))
   );
   assert_eq!(
      answer(Err(RestError::RateLimited { retry_after: 1.5 })),
      Ok((429, json!({ "retry_after": 1.5 })))
   );
   assert_eq!(
      answer(Ok(ApiResponse {
         status: 200,
         body:   b"{}".to_vec(),
      })),
      Ok((200, json!({})))
   );
   assert_eq!(answer(Err(RestError::Transport)), Err(HostError::Internal));
}
