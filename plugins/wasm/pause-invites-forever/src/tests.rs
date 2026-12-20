//! Unit tests for `PauseInvitesForever`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    Grant, GrantV2, HostError, ImplementedHooks, MenuKind, MenuTarget, RestResponse,
    RestRoute, ToastKind,
};

use crate::time::{extract_error_message, format_iso_utc};
use crate::{PauseInvitesForever, ITEM_PAUSE_INVITES, ITEM_RESUME_INVITES};

const GID: &str = "123456789012345678";

fn guild_target(kind: MenuKind, guild_id: Option<&str>) -> MenuTarget {
    MenuTarget {
        kind,
        guild_id: guild_id.map(str::to_owned),
        channel_id: None,
        message_id: None,
        user_id: None,
        role_id: None,
        query_text: None,
        url: None,
    }
}

#[test]
fn manifest_matches_catalog_exactly() {
    let m = PauseInvitesForever::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "pauseInvitesForever");
    assert_eq!(m.base.name, "PauseInvitesForever");
    assert_eq!(
        m.base.description,
        "Brings back the option to pause invites indefinitely that stupit Discord removed."
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Servers"]);
    assert!(!m.base.default_enabled);
    assert!(m.base.requires_restart);
    assert!(m.base.dependencies.is_empty());
    assert!(m.base.settings.is_empty());
    assert_eq!(m.base.needs, vec![Grant::Notifications, Grant::Time]);
    assert_eq!(
        m.needs_v2,
        vec![GrantV2::ContextMenus, GrantV2::DiscordRestWrite]
    );
    assert_eq!(
        m.hooks,
        ImplementedHooks::MENU_CONTRIBUTOR | ImplementedHooks::ASYNC_CALLBACKS
    );
}

#[test]
fn iso_utc_formatter_and_error_sanitizer_handle_edges() {
    assert_eq!(format_iso_utc(0).as_deref(), Some("1970-01-01T00:00:00Z"));
    assert_eq!(
        format_iso_utc(1_797_724_800).as_deref(),
        Some("2026-12-20T00:00:00Z")
    );
    let err = extract_error_message(r#"{"message":"bad\u202E\nvalue"}"#);
    assert_eq!(err.as_deref(), Some("badvalue"));
}

#[test]
fn pause_and_resume_dispatch_guild_incidents_and_handle_200_400_403() {
    let mut h = TestHarnessV2::<PauseInvitesForever>::new();
    h.host_mut().v1.unix_ms = 1_797_724_800_000;
    h.enable().unwrap();
    assert_eq!(h.host().menu_contributors, vec![MenuKind::Guild]);

    // Wrong menu kind or invalid guild ID yields no items.
    assert!(h
        .dispatch_build_menu_items(&guild_target(MenuKind::User, Some(GID)))
        .is_empty());
    assert!(h
        .dispatch_build_menu_items(&guild_target(MenuKind::Guild, Some("bad")))
        .is_empty());

    let target = guild_target(MenuKind::Guild, Some(GID));
    let items = h.dispatch_build_menu_items(&target);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].item_id, ITEM_PAUSE_INVITES);
    assert!(items[0].danger);
    assert_eq!(items[1].item_id, ITEM_RESUME_INVITES);

    // Pause invites sends max 23h59m ISO timestamp with dms_disabled_until = None.
    h.dispatch_menu_click(ITEM_PAUSE_INVITES, &target);
    assert_eq!(h.host().rest_requests.len(), 1);
    let (pause_req, pause_route) = h.host().rest_requests[0].clone();
    assert_eq!(
        pause_route,
        RestRoute::PutGuildIncidents(
            GID.to_owned(),
            Some("2026-12-20T23:59:00Z".to_owned()),
            None,
        )
    );
    // Duplicate click while in flight is suppressed.
    h.dispatch_menu_click(ITEM_RESUME_INVITES, &target);
    assert_eq!(h.host().rest_requests.len(), 1);

    h.dispatch_rest_response(
        pause_req,
        Ok(&RestResponse {
            status_code: 200,
            body_json: "{}".to_owned(),
        }),
    );
    assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Success);

    // Resume sends (None, None) and tests 400 error toast.
    h.dispatch_menu_click(ITEM_RESUME_INVITES, &target);
    let (resume_req, resume_route) = h.host().rest_requests[1].clone();
    assert_eq!(
        resume_route,
        RestRoute::PutGuildIncidents(GID.to_owned(), None, None)
    );
    h.dispatch_rest_response(
        resume_req,
        Ok(&RestResponse {
            status_code: 400,
            body_json: r#"{"message":"Invalid Form Body"}"#.to_owned(),
        }),
    );
    let (msg400, kind400) = h.host().typed_toasts.last().unwrap();
    assert_eq!(*kind400, ToastKind::Failure);
    assert!(msg400.contains("400") && msg400.contains("Invalid Form Body"));

    // 403 permission error toast.
    h.dispatch_menu_click(ITEM_PAUSE_INVITES, &target);
    let req403 = h.host().rest_requests[2].0;
    h.dispatch_rest_response(
        req403,
        Ok(&RestResponse {
            status_code: 403,
            body_json: "{}".to_owned(),
        }),
    );
    assert!(h.host().typed_toasts.last().unwrap().0.contains("403"));
    assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Failure);

    // Transport error + disable cancellation.
    h.dispatch_menu_click(ITEM_PAUSE_INVITES, &target);
    let req_err = h.host().rest_requests[3].0;
    h.dispatch_rest_response(req_err, Err(HostError::Unavailable));
    assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Failure);

    h.dispatch_menu_click(ITEM_RESUME_INVITES, &target);
    let req_cancel = h.host().rest_requests[4].0;
    h.disable();
    assert!(h.host().cancelled_requests.contains(&req_cancel));
    assert!(h.host().menu_contributors.is_empty());
}
