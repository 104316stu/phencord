//! Unit tests ported from native `FullSearchContext` tests.

use phencord_sdk::{
    CxV2, Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks, LogLevel, MenuKind,
    MenuTarget, NarratorUtterance, NavRoute, NavigateStatus, PluginV2, SettingReader, StoreQuery,
    StoreSnapshotEntry, ThemeToken, ToastKind, UiBadge, UiMenuItem, UiPanelItem,
};
use serde_json::json;

use crate::{full_search_context_actions, FullSearchContext};

#[derive(Default)]
struct MockSearchHost {
    menus: Vec<MenuKind>,
    clipboard: Vec<String>,
    copy_ok: Option<Result<bool, HostError>>,
    toasts: Vec<(String, ToastKind)>,
    navigations: Vec<NavRoute>,
    store_reads: Vec<(u64, Vec<StoreQuery>)>,
    cancelled: Vec<u64>,
    css: Option<String>,
    next_req_id: u64,
}

impl SettingReader for MockSearchHost {
    fn get_bool(&self, _: &str) -> Option<bool> {
        None
    }
    fn get_string(&self, _: &str) -> Option<String> {
        None
    }
    fn get_number(&self, _: &str) -> Option<f64> {
        None
    }
}

impl HostApi for MockSearchHost {
    fn log(&mut self, _: LogLevel, _: &str) {}
    fn now_ms(&mut self) -> Result<u64, HostError> {
        Ok(0)
    }
    fn unix_ms(&mut self) -> Result<u64, HostError> {
        Ok(0)
    }
    fn store_get(&mut self, _: &str) -> Result<Option<String>, HostError> {
        Ok(None)
    }
    fn store_set(&mut self, _: &str, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn store_remove(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn store_clear(&mut self) -> Result<(), HostError> {
        Ok(())
    }
    fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
        Ok(None)
    }
    fn is_own_account(&mut self, _: &str) -> Result<bool, HostError> {
        Ok(false)
    }
    fn is_foreign_user(&mut self, _: &str) -> Result<bool, HostError> {
        Ok(false)
    }
    fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
        Ok(None)
    }
    fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
        Ok(None)
    }
    fn emit_local_notice(&mut self, _: &str, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn set_call_idle_policy(&mut self, _: bool, _: bool) -> Result<(), HostError> {
        Ok(())
    }
    fn set_notification_volume_scale(&mut self, _: Option<f32>) -> Result<(), HostError> {
        Ok(())
    }
    fn set_volume_boost(&mut self, _: Option<f64>) -> Result<(), HostError> {
        Ok(())
    }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
        Ok(None)
    }
    fn request_streamer_mode(&mut self, _: bool) -> Result<(), HostError> {
        Ok(())
    }
    fn narrator_speak(&mut self, _: &NarratorUtterance) -> Result<(), HostError> {
        Ok(())
    }
    fn narrator_stop(&mut self) -> Result<(), HostError> {
        Ok(())
    }
    fn show_toast(&mut self, _: &str, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn upsert_badge(&mut self, _: &UiBadge) -> Result<(), HostError> {
        Ok(())
    }
    fn remove_badge(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn upsert_panel_item(&mut self, _: &UiPanelItem) -> Result<(), HostError> {
        Ok(())
    }
    fn remove_panel_item(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn register_menu_item(&mut self, _: &UiMenuItem) -> Result<(), HostError> {
        Ok(())
    }
    fn unregister_menu_item(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn set_css(&mut self, css: &str) -> Result<(), HostError> {
        self.css = Some(css.to_owned());
        Ok(())
    }
    fn clear_css(&mut self) -> Result<(), HostError> {
        self.css = None;
        Ok(())
    }
    fn set_semantic_tokens(&mut self, _: &[ThemeToken]) -> Result<(), HostError> {
        Ok(())
    }
    fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
        Ok(())
    }
    fn request_refresh(&mut self) -> Result<(), HostError> {
        Ok(())
    }
}

impl HostApiV2 for MockSearchHost {
    fn register_menu_contributor(&mut self, kinds: &[MenuKind]) -> Result<(), HostError> {
        self.menus = kinds.to_vec();
        Ok(())
    }
    fn unregister_menu_contributors(&mut self) -> Result<(), HostError> {
        self.menus.clear();
        Ok(())
    }
    fn copy_text(&mut self, text: &str) -> Result<bool, HostError> {
        if let Some(res) = self.copy_ok {
            return res;
        }
        self.clipboard.push(text.to_owned());
        Ok(true)
    }
    fn show_typed_toast(&mut self, body: &str, kind: ToastKind) -> Result<(), HostError> {
        self.toasts.push((body.to_owned(), kind));
        Ok(())
    }
    fn navigate(&mut self, route: &NavRoute) -> Result<NavigateStatus, HostError> {
        self.navigations.push(route.clone());
        Ok(NavigateStatus::Navigated)
    }
    fn store_read(&mut self, queries: &[StoreQuery]) -> Result<u64, HostError> {
        self.next_req_id += 1;
        self.store_reads.push((self.next_req_id, queries.to_vec()));
        Ok(self.next_req_id)
    }
    fn cancel_request(&mut self, req_id: u64) -> Result<(), HostError> {
        self.cancelled.push(req_id);
        Ok(())
    }
}

#[test]
fn adds_copy_jump_and_raw_items_and_cleans_up_on_disable() {
    let m = FullSearchContext::manifest_v2();
    assert_eq!(m.base.id, "fullSearchContext");
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.needs, vec![Grant::DynamicTheme, Grant::Notifications]);
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::ContextMenus,
            GrantV2::ClipboardWrite,
            GrantV2::Navigation,
            GrantV2::DiscordStoreRead
        ]
    );
    assert!(m.hooks.contains(ImplementedHooks::MENU_CONTRIBUTOR));
    assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));

    let actions = full_search_context_actions(true, false);
    assert!(actions.contains(&"edit-message"));
    assert!(actions.contains(&"delete-message"));
    assert!(!actions.contains(&"pin-message"));

    let mut host = MockSearchHost::default();
    let mut p = FullSearchContext::default();
    p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
    assert_eq!(host.menus, vec![MenuKind::SearchResult]);
    assert!(host.css.is_some());

    let mid = "140000000000999111";
    let cid = "130000000000000777";
    let gid = "110000000000000555";
    let uid = "100000000000333444";
    let target = MenuTarget {
        kind: MenuKind::SearchResult,
        message_id: Some(mid.to_owned()),
        channel_id: Some(cid.to_owned()),
        guild_id: Some(gid.to_owned()),
        user_id: Some(uid.to_owned()),
        role_id: None,
        query_text: None,
        url: None,
    };
    let bad_target = MenuTarget {
        message_id: Some("999111".to_owned()),
        channel_id: Some("777".to_owned()),
        user_id: Some("333".to_owned()),
        ..target.clone()
    };
    assert!(p.build_menu_items(&mut CxV2::new(&mut host), &bad_target).is_empty());
    assert!(crate::search_result_raw_json(&bad_target).is_none());

    let items = p.build_menu_items(&mut CxV2::new(&mut host), &target);
    let ids: Vec<&str> = items.iter().map(|i| i.item_id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "phencord-fsc-copy-link",
            "phencord-fsc-jump",
            "phencord-fsc-copy-msg-id",
            "phencord-fsc-view-raw",
            "phencord-fsc-copy-author-id",
        ]
    );

    // Copy Message Link + failure toast when copy_text returns Err.
    p.on_menu_click(&mut CxV2::new(&mut host), "phencord-fsc-copy-link", &target);
    assert_eq!(
        host.clipboard,
        vec![format!("https://discord.com/channels/{gid}/{cid}/{mid}")]
    );
    host.toasts.clear();
    host.copy_ok = Some(Err(HostError::Unavailable));
    p.on_menu_click(&mut CxV2::new(&mut host), "phencord-fsc-copy-msg-id", &target);
    assert!(matches!(host.toasts.as_slice(), [(_, ToastKind::Failure)]));
    host.copy_ok = None;

    // Jump to Message validates channel in store and navigates to exact GuildMessage/DmMessage.
    p.on_menu_click(&mut CxV2::new(&mut host), "phencord-fsc-jump", &target);
    let (req_id, q) = host.store_reads.pop().unwrap();
    assert_eq!(q, vec![StoreQuery::Channel(cid.to_owned())]);
    p.on_store_response(
        &mut CxV2::new(&mut host),
        req_id,
        Ok(&[StoreSnapshotEntry {
            query_index: 0,
            found: true,
            snapshot_json: Some(json!({ "id": cid, "guild_id": gid }).to_string()),
        }]),
    );
    assert_eq!(
        host.navigations,
        vec![NavRoute::GuildMessage(gid.to_owned(), cid.to_owned(), mid.to_owned())]
    );

    host.navigations.clear();
    p.on_menu_click(&mut CxV2::new(&mut host), "phencord-fsc-jump", &target);
    let (dm_req, _) = host.store_reads.pop().unwrap();
    p.on_store_response(
        &mut CxV2::new(&mut host),
        dm_req,
        Ok(&[StoreSnapshotEntry {
            query_index: 0,
            found: true,
            snapshot_json: Some(json!({ "id": cid }).to_string()),
        }]),
    );
    assert_eq!(
        host.navigations,
        vec![NavRoute::DmMessage(cid.to_owned(), mid.to_owned())]
    );

    // View Raw enriches with channel and author store metadata.
    host.clipboard.clear();
    p.on_menu_click(&mut CxV2::new(&mut host), "phencord-fsc-view-raw", &target);
    let (raw_req, raw_q) = host.store_reads.pop().unwrap();
    assert_eq!(
        raw_q,
        vec![StoreQuery::Channel(cid.to_owned()), StoreQuery::User(uid.to_owned())]
    );
    p.on_store_response(
        &mut CxV2::new(&mut host),
        raw_req,
        Ok(&[
            StoreSnapshotEntry {
                query_index: 0,
                found: true,
                snapshot_json: Some(json!({ "guild_id": gid, "name": "general", "type": 0 }).to_string()),
            },
            StoreSnapshotEntry {
                query_index: 1,
                found: true,
                snapshot_json: Some(json!({ "username": "alice", "global_name": "Alice" }).to_string()),
            },
        ]),
    );
    assert!(
        host.clipboard[0].contains(mid)
            && host.clipboard[0].contains(uid)
            && host.clipboard[0].contains("\"general\"")
            && host.clipboard[0].contains("\"Alice\"")
    );

    p.apply_disable(&mut CxV2::new(&mut host));
    assert!(host.menus.is_empty());
    assert!(host.css.is_none());
}
