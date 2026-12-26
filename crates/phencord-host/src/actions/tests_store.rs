//! Unit tests and test harness for store, REST, ops, and files actions:
//! hook-scope guards, macOS current-user verification, owned-copy isolation,
//! fail-closed checks, and error decoding.

use std::{
   collections::BTreeMap,
   path::PathBuf,
   sync::{
      Arc,
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU8,
         Ordering,
      },
   },
};

use super::{
   app,
   files,
   files::{
      validate_attachment_url,
      validate_download_filename,
   },
   jobs,
   ops,
   rest,
   rest_decode::{
      decode_http_error,
      validate_rest_path,
   },
   store,
   store::{
      StoreBackend,
      deferred_from_hook_count,
      enter_hook_scope,
      execute_read_under_guard,
      refused_in_hook_count,
      reset_store_state_for_tests,
      validate_current_user_gate,
   },
   store_addrs::{
      ResolvedStoreActions,
      set_store_addrs_for_tests,
   },
   tests,
};
use crate::plugins::api::actions::{
   Method,
   RestError,
   RestResponse,
   Status,
   StatusDuration,
   StoreChannel,
   StoreGuild,
   StoreMember,
   StoreReadState,
   StoreRelationship,
   StoreRole,
   StoreUser,
   StoreView,
   StoreVoiceState,
};

#[derive(Default)]
pub(crate) struct MockStore {
   pub current_user:  Option<StoreUser>,
   pub users:         BTreeMap<u64, StoreUser>,
   pub channels:      BTreeMap<u64, StoreChannel>,
   pub guilds:        BTreeMap<u64, StoreGuild>,
   pub members:       BTreeMap<(u64, u64), StoreMember>,
   pub roles:         BTreeMap<u64, Vec<StoreRole>>,
   pub relationships: Vec<StoreRelationship>,
   pub read_states:   BTreeMap<u64, StoreReadState>,
   pub voice_states:  BTreeMap<u64, Vec<StoreVoiceState>>,
   pub voice_guilds:  BTreeMap<u64, Vec<u64>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecordedRestCall {
   pub method:  Method,
   pub path:    String,
   pub body:    Option<String>,
   pub slot_id: u64,
}

#[derive(Default)]
pub(super) struct StoreHarness {
   pub mock_store:           Option<MockStore>,
   pub rest_calls:           Vec<RecordedRestCall>,
   pub fetch_calls:          Vec<(String, u64)>,
   pub intercept_rest:       bool,
   pub intercept_fetch:      bool,
   pub fake_save_result:     Option<Option<PathBuf>>,
   pub mac_enforce_override: Option<bool>,
}

pub(super) static HARNESS: LazyLock<Mutex<StoreHarness>> =
   LazyLock::new(|| Mutex::new(StoreHarness::default()));

/// Serializes store/REST/ops/files tests alongside `tests::ACTIONS_TEST_LOCK`.
/// `env` MUST be declared before `_lock` so `EnvGuard::drop` completes before
/// releasing the mutex.
pub(crate) struct StoreActionsTestGuard {
   env:   tests::EnvGuard,
   _lock: std::sync::MutexGuard<'static, ()>,
}

#[allow(dead_code)]
impl StoreActionsTestGuard {
   pub(crate) fn new() -> Self {
      let lock = tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let env = tests::EnvGuard::full();
      *HARNESS.lock().unwrap_or_else(PoisonError::into_inner) = StoreHarness::default();
      reset_store_state_for_tests();
      rest::reset_rest_slots_for_tests();
      files::reset_fetch_slots_for_tests();
      set_store_addrs_for_tests(None);
      Self { _lock: lock, env }
   }

   pub(crate) fn set_full_addrs(&self) {
      set_store_addrs_for_tests(Some(full_store_addrs()));
   }
   pub(crate) fn set_visible_channel(&self, ch: Option<u64>) {
      self.env.set_visible_channel(ch);
   }
   pub(crate) fn set_plugin_active(&self, id: &'static str, active: bool) {
      tests::set_fake_plugin_active(id, active);
   }
   pub(crate) fn arm_inline_drain_on_next_post(&self) {
      tests::set_drain_once_on_post(true);
   }
   pub(crate) fn drain(&self) {
      self.env.drain();
   }
   pub(crate) fn take_action_calls(&self) -> Vec<(String, String)> {
      self.env.take_calls()
   }

   pub(crate) fn set_mock_store(&self, mock: MockStore) {
      HARNESS
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .mock_store = Some(mock);
   }

   pub(crate) fn enable_rest_intercept(&self) {
      HARNESS
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .intercept_rest = true;
   }

   pub(crate) fn enable_fetch_intercept(&self) {
      HARNESS
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .intercept_fetch = true;
   }

   pub(crate) fn take_rest_calls(&self) -> Vec<RecordedRestCall> {
      std::mem::take(
         &mut HARNESS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .rest_calls,
      )
   }

   pub(crate) fn take_fetch_calls(&self) -> Vec<(String, u64)> {
      std::mem::take(
         &mut HARNESS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fetch_calls,
      )
   }

   pub(crate) fn deliver_rest(&self, slot_id: u64, res: Result<RestResponse, RestError>) {
      rest::deliver_rest_for_tests(slot_id, res);
   }

   pub(crate) fn deliver_fetch(&self, slot_id: u64, res: Result<(String, Vec<u8>), ()>) {
      files::deliver_fetch_for_tests(slot_id, res);
   }
}

impl Drop for StoreActionsTestGuard {
   fn drop(&mut self) {
      *HARNESS.lock().unwrap_or_else(PoisonError::into_inner) = StoreHarness::default();
      reset_store_state_for_tests();
      rest::reset_rest_slots_for_tests();
      files::reset_fetch_slots_for_tests();
      set_store_addrs_for_tests(None);
   }
}

pub(super) fn has_mock_store() -> bool {
   HARNESS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .mock_store
      .is_some()
}

pub(super) fn run_mock_store_read<R>(f: impl FnOnce(&StoreView<'_>) -> R) -> Option<R> {
   let h = HARNESS.lock().unwrap_or_else(PoisonError::into_inner);
   let mock = h.mock_store.as_ref()?;
   if h.mac_enforce_override == Some(true) {
      let ready_uid = crate::plugins::api::current_user_id();
      let store_uid = mock.current_user.as_ref().map(|u| u.id);
      if ready_uid.is_none() || store_uid != ready_uid {
         return None;
      }
   }
   let view = StoreView::new(StoreBackend::Mock(mock));
   Some(f(&view))
}

pub(super) fn intercept_rest(method: Method, path: &str, body: Option<&str>, slot_id: u64) -> bool {
   let mut h = HARNESS.lock().unwrap_or_else(PoisonError::into_inner);
   if !h.intercept_rest {
      return false;
   }
   h.rest_calls.push(RecordedRestCall {
      method,
      path: path.to_owned(),
      body: body.map(str::to_owned),
      slot_id,
   });
   true
}

pub(super) fn intercept_fetch_attachment(url: &str, slot_id: u64) -> bool {
   let mut h = HARNESS.lock().unwrap_or_else(PoisonError::into_inner);
   if !h.intercept_fetch {
      return false;
   }
   h.fetch_calls.push((url.to_owned(), slot_id));
   true
}

pub(super) fn intercept_save_to_downloads(_name: &str, _bytes: &[u8]) -> Option<Option<PathBuf>> {
   HARNESS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .fake_save_result
      .clone()
}

pub(super) fn full_store_addrs() -> ResolvedStoreActions {
   ResolvedStoreActions {
      request: Some(0x2001),
      options_default: Some(0x2002),
      options_drop: Some(0x2003),
      boxed_future_drop: Some(0x2004),
      response_drop: Some(0x2005),
      json_parse: Some(0x2006),
      json_value_drop: Some(0x2007),
      http_error_drop: Some(0x2008),
      client_spawn: Some(0x2009),
      join_handle_drop: Some(0x200A),
      client_http_off: Some(0x790),
      client_store_off: Some(0x798),
      read_lock: Some(0x2010),
      read_unlock: Some(0x2011),
      user_get: Some(0x2012),
      channel_get: Some(0x2013),
      guild_get: Some(0x2014),
      current_user_off: Some(0x1450),
      users_off: Some(0x1A90),
      channels_off: Some(0x1AD0),
      guilds_off: Some(0xAC40),
      read_states_off: Some(0xAD80),
      relationships_off: Some(0xADD0),
      voice_guilds_off: Some(0x2DD0),
      save_to_downloads: Some(0x2020),
      fetch_attachment: Some(0x2021),
      mark_channel_read_spawn: Some(0x2022),
      mark_channel_read_detach: Some(0x2023),
      mark_channel_read_fut_size: Some(0x198),
      mark_guilds_read_spawn: Some(0x2024),
      mark_guilds_read_detach: Some(0x2025),
      mark_guilds_read_fut_size: Some(0x48),
      pick_status: Some(0x2026),
      status_label: Some(0x2027),
      ..ResolvedStoreActions::default()
   }
}

#[test]
fn read_inside_hook_is_deferred_and_direct_execution_refused() {
   let g = StoreActionsTestGuard::new();
   g.set_full_addrs();
   let mut mock = MockStore::default();
   mock.guilds.insert(101, StoreGuild {
      id: 101,
      name: "Lab".to_owned(),
      member_count: 34,
      ..Default::default()
   });
   g.set_mock_store(mock);

   let ran_sync = Arc::new(AtomicBool::new(false));
   let got_name = Arc::new(Mutex::new(None::<String>));
   {
      let _hook = enter_hook_scope();
      let core = app::addrs_if_ready().unwrap();
      let st = store::store_addrs().unwrap();
      let refused = execute_read_under_guard(|v| v.guild_ids(), 0x10_0000, &core, &st);
      assert_eq!(refused, None);
      assert!(refused_in_hook_count() >= 1);

      let r = Arc::clone(&ran_sync);
      let gn = Arc::clone(&got_name);
      assert!(store::read(
         move |v| {
            r.store(true, Ordering::SeqCst);
            v.guild(101).map(|g| g.name)
         },
         move |res| {
            *gn.lock().unwrap() = res.flatten();
         },
      ));
      assert!(
         !ran_sync.load(Ordering::SeqCst),
         "read() must NEVER run synchronously inside a hook"
      );
      assert!(deferred_from_hook_count() >= 1);
   }

   jobs::on_ui_thread();
   assert!(ran_sync.load(Ordering::SeqCst));
   assert_eq!(got_name.lock().unwrap().as_deref(), Some("Lab"));
}

#[test]
fn store_view_returns_owned_copies_independent_of_backing_store() {
   let g = StoreActionsTestGuard::new();
   g.set_full_addrs();
   let mut mock = MockStore::default();
   mock.guilds.insert(77, StoreGuild {
      id: 77,
      name: "Original Guild".to_owned(),
      owner_id: 5,
      member_count: 34,
      channel_ids: vec![11, 12],
      ..Default::default()
   });
   mock.roles.insert(77, vec![StoreRole {
      id:            9,
      name:          "Admin".to_owned(),
      permissions:   8,
      icon:          Some("abcdef123456".to_owned()),
      unicode_emoji: Some("\u{1F525}".to_owned()),
      color:         0xE74C3C,
      primary_color: 0xE74C3C,
      position:      3,
      hoist:         true,
   }]);
   g.set_mock_store(mock);

   let captured = Arc::new(Mutex::new(None::<(StoreGuild, Vec<StoreRole>)>));
   let cap_clone = Arc::clone(&captured);
   assert!(store::read(
      |v| (v.guild(77).unwrap(), v.roles(77)),
      move |res| {
         *cap_clone.lock().unwrap() = res;
      },
   ));
   jobs::on_ui_thread();

   g.set_mock_store(MockStore::default());
   let (guild, roles) = captured
      .lock()
      .unwrap()
      .clone()
      .expect("snapshot delivered");
   assert_eq!(guild.name, "Original Guild");
   assert_eq!(guild.channel_ids, vec![11, 12]);
   assert_eq!(roles.len(), 1);
   assert_eq!(roles[0].name, "Admin");
   assert_eq!(roles[0].icon.as_deref(), Some("abcdef123456"));
   assert_eq!(roles[0].unicode_emoji.as_deref(), Some("\u{1F525}"));
}

#[test]
fn read_roles_decodes_icon_and_unicode_emoji_from_raw_table() {
   #[repr(C, align(8))]
   struct FakeArcStr<const N: usize> {
      strong: usize,
      weak:   usize,
      bytes:  [u8; N],
   }

   #[repr(C, align(8))]
   struct FakeRawTable {
      ctrl:   usize,
      mask:   usize,
      growth: usize,
      items:  usize,
   }

   #[repr(C, align(8))]
   struct FakeArcTable {
      strong: usize,
      weak:   usize,
      table:  FakeRawTable,
   }

   let name_arc = FakeArcStr {
      strong: 1,
      weak:   1,
      bytes:  *b"Mod",
   };
   let icon_arc = FakeArcStr {
      strong: 1,
      weak:   1,
      bytes:  *b"hash999",
   };
   let emoji_arc = FakeArcStr {
      strong: 1,
      weak:   1,
      bytes:  *b"\xF0\x9F\x9B\xA1",
   };

   // 2 role buckets (`stride = 0x98`) immediately preceding `ctrl` (`mask=1`).
   let mut role_buf = vec![0u8; 2 * 0x98 + 2];
   let ctrl_ptr = role_buf.as_mut_ptr() as usize + 2 * 0x98;
   // Bucket i=0 sits at `ctrl - 0x98`, bucket i=1 at `ctrl - 2 * 0x98`.
   let b0 = ctrl_ptr - 0x98;
   let b1 = ctrl_ptr - 2 * 0x98;
   let write_u64 = |addr: usize, v: u64| unsafe { (addr as *mut u64).write_unaligned(v) };
   let write_usize = |addr: usize, v: usize| unsafe { (addr as *mut usize).write_unaligned(v) };
   let write_u32 = |addr: usize, v: u32| unsafe { (addr as *mut u32).write_unaligned(v) };
   let write_u8 = |addr: usize, v: u8| unsafe { (addr as *mut u8).write_unaligned(v) };

   write_u64(b0, 1001);
   write_usize(b0 + 0x18, &raw const name_arc as usize);
   write_usize(b0 + 0x20, 3);
   write_u64(b0 + 0x30, 8);
   write_usize(b0 + 0x38, &raw const icon_arc as usize);
   write_usize(b0 + 0x40, 7);
   write_usize(b0 + 0x48, &raw const emoji_arc as usize);
   write_usize(b0 + 0x50, 4);
   write_u32(b0 + 0x88, 0x123456);
   write_u32(b0 + 0x8C, 0x654321);
   write_u32(b0 + 0x90, 5);
   write_u8(b0 + 0x94, 1);

   // Bucket 1: empty icon (`len = 0`) and null `unicode_emoji` (`arc = 0`).
   write_u64(b1, 1002);
   write_usize(b1 + 0x18, &raw const name_arc as usize);
   write_usize(b1 + 0x20, 3);
   write_usize(b1 + 0x38, &raw const icon_arc as usize);
   write_usize(b1 + 0x40, 0);
   write_u32(b1 + 0x90, 2);

   write_u8(ctrl_ptr, 0x01);
   write_u8(ctrl_ptr + 1, 0x02);

   let arc_table = FakeArcTable {
      strong: 1,
      weak:   1,
      table:  FakeRawTable {
         ctrl:   ctrl_ptr,
         mask:   1,
         growth: 0,
         items:  2,
      },
   };

   let mut guild_buf = vec![0u8; 2 * 0x3C0 + 2];
   let gctrl = guild_buf.as_mut_ptr() as usize + 2 * 0x3C0;
   let gb0 = gctrl - 0x3C0;
   write_u64(gb0, 777);
   write_usize(gb0 + 0x2E8, &raw const arc_table as usize);
   write_u8(gctrl, 0x01);
   write_u8(gctrl + 1, 0x80);

   #[repr(C, align(8))]
   struct FakeState {
      guilds: FakeRawTable,
   }
   let state = FakeState {
      guilds: FakeRawTable {
         ctrl:   gctrl,
         mask:   1,
         growth: 0,
         items:  1,
      },
   };
   let addrs = ResolvedStoreActions {
      guilds_off: Some(0),
      guild_get_takes_state_and_id: true,
      guild_bucket_stride: 0x3C0,
      ..ResolvedStoreActions::default()
   };

   // SAFETY: Synthetic `FakeState`, `FakeRawTable`, and `FakeArcStr` remain
   // pinned on the stack for the duration of `read_roles`.
   let roles = unsafe { super::store_read::read_roles(&raw const state as usize, &addrs, 777) };
   assert_eq!(roles.len(), 2);
   assert_eq!(roles[0].id, 1001);
   assert_eq!(roles[0].name, "Mod");
   assert_eq!(roles[0].icon.as_deref(), Some("hash999"));
   assert_eq!(roles[0].unicode_emoji.as_deref(), Some("\u{1F6E1}"));
   assert_eq!(roles[0].color, 0x123456);
   assert_eq!(roles[0].primary_color, 0x654321);
   assert_eq!(roles[0].position, 5);
   assert!(roles[0].hoist);

   assert_eq!(roles[1].id, 1002);
   assert_eq!(roles[1].icon, None);
   assert_eq!(roles[1].unicode_emoji, None);
}

#[test]
fn rest_and_store_and_ops_fail_closed_when_addresses_missing() {
   let g = StoreActionsTestGuard::new();
   set_store_addrs_for_tests(Some(ResolvedStoreActions::default()));
   g.enable_rest_intercept();

   assert!(!rest::rest(Method::Get, "/auth/sessions", None, |_| {
      panic!("must not run")
   }));
   assert!(!store::read(|v| v.guild_ids(), |_| panic!("must not run")));
   assert!(!ops::mark_channel_read(123));
   assert!(!ops::mark_guilds_read(&[123]));
   assert!(!ops::set_status(Status::Dnd, None));
   assert!(!files::fetch_attachment(
      "https://cdn.discordapp.com/a.png",
      |_| panic!("must not run")
   ));
   assert_eq!(files::save_to_downloads("ok.txt", b"hi"), None);
   assert_eq!(jobs::pending_len(), 0);

   let mut partial = full_store_addrs();
   partial.request = None;
   set_store_addrs_for_tests(Some(partial));
   assert!(!rest::rest(
      Method::Patch,
      "/users/@me/guilds/1/settings",
      None,
      |_| {}
   ));
   assert_eq!(jobs::pending_len(), 0);
   assert!(g.take_rest_calls().is_empty());
}

#[test]
fn mac_current_user_gate_blocks_before_ready_and_disables_permanently_on_mismatch() {
   let state = AtomicU8::new(0);
   assert!(!validate_current_user_gate(true, &state, None, || Some(42)));
   assert_eq!(state.load(Ordering::Acquire), 0);

   assert!(!validate_current_user_gate(true, &state, Some(42), || {
      Some(999)
   }));
   assert_eq!(state.load(Ordering::Acquire), 2);
   assert!(!validate_current_user_gate(true, &state, Some(42), || {
      Some(42)
   }));

   let state_ok = AtomicU8::new(0);
   assert!(validate_current_user_gate(
      true,
      &state_ok,
      Some(42),
      || Some(42)
   ));
   assert_eq!(state_ok.load(Ordering::Acquire), 1);
   assert!(validate_current_user_gate(
      true,
      &state_ok,
      Some(42),
      || panic!("verified state must not re-read")
   ));

   let state_win = AtomicU8::new(0);
   assert!(validate_current_user_gate(false, &state_win, None, || None));
}

#[test]
fn path_filename_url_and_http_error_validation() {
   assert!(validate_rest_path("/auth/sessions"));
   assert!(validate_rest_path("/users/@me/guilds/123/settings"));
   assert!(!validate_rest_path("users/@me"));
   assert!(!validate_rest_path("/api/v9/auth/sessions"));
   assert!(!validate_rest_path("/users/@me\r\nX-Inject: 1"));

   assert!(validate_download_filename("report.txt"));
   assert!(!validate_download_filename(".."));
   assert!(!validate_download_filename("foo..bar.txt"));
   assert!(!validate_download_filename("../escape.txt"));
   assert!(!validate_download_filename("dir/file.txt"));
   assert!(!validate_download_filename("dir\\file.txt"));
   assert!(!validate_download_filename("C:evil.txt"));

   assert!(validate_attachment_url(
      "https://cdn.discordapp.com/attachments/1/2/a.png"
   ));
   assert!(!validate_attachment_url("http://cdn.discordapp.com/a.png"));
   assert!(!validate_attachment_url("file:///etc/passwd"));
   assert!(!validate_attachment_url("https://example.com/a b"));

   let mut api_err = [0u64; 15];
   api_err[0] = 1;
   api_err[1] = 50001;
   api_err[14] = 403;
   assert_eq!(
      decode_http_error(&api_err, |_, _| "Missing Access".to_owned()),
      RestError::Api {
         code:    50001,
         message: "Missing Access".to_owned(),
         status:  403,
      }
   );

   let mut status_err = [0u64; 15];
   status_err[0] = 0;
   status_err[14] = 500;
   assert_eq!(
      decode_http_error(&status_err, |_, _| "boom".to_owned()),
      RestError::Status(500, "boom".to_owned())
   );

   let mut rl_err = [0u64; 15];
   rl_err[0] = 7;
   rl_err[6] = 2.5f64.to_bits();
   assert_eq!(
      decode_http_error(&rl_err, |_, _| String::new()),
      RestError::RateLimited { retry_after: 2.5 }
   );

   let mut net_err = [0u64; 15];
   net_err[0] = 4;
   assert_eq!(
      decode_http_error(&net_err, |_, _| String::new()),
      RestError::Transport
   );
}

#[test]
fn ops_and_rest_happy_paths_enqueue_and_deliver_on_ui_thread() {
   let g = StoreActionsTestGuard::new();
   g.set_full_addrs();
   g.enable_rest_intercept();

   let got = Arc::new(Mutex::new(None::<RestResponse>));
   let got_c = Arc::clone(&got);
   assert!(rest::rest(
      Method::Patch,
      "/users/@me/guilds/42/settings",
      Some(serde_json::json!({ "muted": true })),
      move |res| {
         *got_c.lock().unwrap() = res.ok();
      },
   ));
   assert!(ops::mark_channel_read(9001));
   assert!(ops::mark_guilds_read(&[10, 20]));
   assert!(ops::set_status(Status::Dnd, Some(StatusDuration::Hour1)));
   jobs::on_ui_thread();

   let calls = g.take_rest_calls();
   assert_eq!(calls.len(), 1);
   assert_eq!(calls[0].method, Method::Patch);
   assert_eq!(calls[0].path, "/users/@me/guilds/42/settings");

   g.deliver_rest(
      calls[0].slot_id,
      Ok(RestResponse {
         status: 200,
         body:   b"{}".to_vec(),
      }),
   );
   g.drain();
   assert_eq!(got.lock().unwrap().as_ref().map(|r| r.status), Some(200));

   let recorded = g.take_action_calls();
   assert!(recorded.contains(&("mark_channel_read".to_owned(), "9001".to_owned())));
   assert!(recorded.contains(&("mark_guilds_read".to_owned(), "10,20".to_owned())));
   assert!(recorded.contains(&("set_status".to_owned(), "2:1".to_owned())));

   g.enable_fetch_intercept();
   HARNESS.lock().unwrap().fake_save_result =
      Some(Some(PathBuf::from("/tmp/Downloads/sample.png")));
   let fetched = Arc::new(Mutex::new(None::<(String, Vec<u8>)>));
   let fetched_c = Arc::clone(&fetched);
   assert!(files::fetch_attachment(
      "https://cdn.discordapp.com/attachments/1/2/sample.png",
      move |res| {
         *fetched_c.lock().unwrap() = res.ok();
      },
   ));
   g.drain();
   let fetch_slot = g.take_fetch_calls()[0].1;
   files::deliver_fetch_for_tests(fetch_slot, Ok(("sample.png".to_owned(), vec![1, 2, 3])));
   g.drain();
   assert_eq!(
      *fetched.lock().unwrap(),
      Some(("sample.png".to_owned(), vec![1, 2, 3]))
   );
   assert_eq!(
      files::save_to_downloads("sample.png", &[1, 2, 3]),
      Some(PathBuf::from("/tmp/Downloads/sample.png"))
   );
}

#[test]
fn mark_channel_read_fails_closed_for_oversized_101991_struct_future() {
   let g = StoreActionsTestGuard::new();
   g.set_full_addrs();
   let core = app::addrs_if_ready().unwrap();
   let mut st = full_store_addrs();
   assert!(st.has_mark_channel(&core));
   st.mark_channel_read_fut_size = Some(0xBD8);
   assert!(!st.has_mark_channel(&core));
   set_store_addrs_for_tests(Some(st));
   assert!(!ops::mark_channel_read(12345));
}

#[test]
fn mark_guilds_read_fails_closed_for_101991_future_layout() {
   let g = StoreActionsTestGuard::new();
   g.set_full_addrs();
   let core = app::addrs_if_ready().unwrap();
   let mut st = full_store_addrs();
   st.mark_guilds_read_fut_size = Some(0x48);
   assert!(st.has_mark_guilds(&core));
   st.mark_guilds_read_fut_size = Some(0x118);
   assert!(!st.has_mark_guilds(&core));
   // Discord's own function knows its layout.
   let by_fn = ResolvedStoreActions {
      mark_guilds_read_fn: Some(0x2026),
      mark_guilds_read_spawn: None,
      mark_guilds_read_detach: None,
      mark_guilds_read_fut_size: None,
      ..st
   };
   assert!(by_fn.has_mark_guilds(&core));
   set_store_addrs_for_tests(Some(st));
   assert!(!ops::mark_guilds_read(&[1]));
}
