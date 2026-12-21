//! Unit tests for `actions::chat_ops` fail-closed guards, `EntityMap::update`
//! decoding, and verified `ChatPaneOps` invocation setup.

use super::*;

#[test]
fn chat_ops_fails_closed_without_sigs_or_ids() {
   let _g = super::super::tests::ACTIONS_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   super::super::tests::reset_hooks_to_real();
   app::reset_runtime_for_tests();
   reset_for_tests();

   assert!(!is_available());
   assert!(!start_reply(
      130_000_000_000_000_001,
      200_000_000_000_000_001,
      None,
      true
   ));
   assert!(!start_edit(
      130_000_000_000_000_001,
      200_000_000_000_000_001
   ));

   // Partial sigs (including missing chat_pane_view_typeid_rva) stay
   // uninitialized.
   let missing_view_tid = Wave3HookSigs {
      chat_pane_ops_typeid_rva: Some(0x20000),
      chat_pane_ops_get_rva: Some(0x30000),
      chat_pane_reply_rva: Some(0x40000),
      chat_pane_edit_rva: Some(0x50000),
      ..Wave3HookSigs::default()
   };
   // SAFETY: Missing view TypeId fails closed without reading memory.
   unsafe { init(0, &missing_view_tid) };
   assert!(chat_ops_addrs().is_none());

   let mut fake_view_tid = [
      0x51u8, 0x75, 0x1A, 0x87, 0x62, 0x99, 0x7A, 0x93, 0x4C, 0x88, 0xFD, 0xDF, 0x59, 0x87, 0x59,
      0xC3,
   ];
   let tid_base = (&raw mut fake_view_tid) as usize;
   let partial = Wave3HookSigs {
      chat_pane_view_typeid_rva: Some(0),
      chat_pane_ops_typeid_rva: Some(0x20000),
      chat_pane_ops_get_rva: Some(0x30000),
      chat_pane_reply_rva: Some(0x40000),
      chat_pane_edit_rva: None,
      ..Wave3HookSigs::default()
   };
   // SAFETY: Incomplete sigs fail closed without reading memory.
   unsafe { init(tid_base, &partial) };
   assert!(chat_ops_addrs().is_none());

   // Identical reply & edit pointers fail closed.
   let dup = Wave3HookSigs {
      chat_pane_view_typeid_rva: Some(0),
      chat_pane_ops_typeid_rva: Some(0x20000),
      chat_pane_ops_get_rva: Some(0x30000),
      chat_pane_reply_rva: Some(0x40000),
      chat_pane_edit_rva: Some(0x40000),
      ..Wave3HookSigs::default()
   };
   // SAFETY: Equal reply/edit addresses fail closed without reading memory.
   unsafe { init(tid_base, &dup) };
   assert!(chat_ops_addrs().is_none());

   // Full sigs without app / pane layout still fail closed.
   let full = Wave3HookSigs {
      chat_pane_view_typeid_rva: Some(0),
      chat_pane_ops_typeid_rva: Some(0x20000),
      chat_pane_ops_get_rva: Some(0x30000),
      chat_pane_reply_rva: Some(0x40000),
      chat_pane_edit_rva: Some(0x50000),
      ..Wave3HookSigs::default()
   };
   // SAFETY: Stored pointers are never dereferenced without pane addrs;
   // `tid_base` points to the 16-byte stack `fake_view_tid`.
   unsafe { init(tid_base, &full) };
   assert!(!is_available());
   assert!(!start_reply(0, 200_000_000_000_000_001, None, true));
   assert!(!start_reply(130_000_000_000_000_001, 0, None, true));
   assert!(!start_reply(
      130_000_000_000_000_001,
      200_000_000_000_000_001,
      None,
      true
   ));
   assert!(!start_edit(
      130_000_000_000_000_001,
      200_000_000_000_000_001
   ));
   reset_for_tests();
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod mac_arm64 {
   use std::sync::{
      Mutex,
      atomic::AtomicUsize,
   };

   use super::{
      arm64::*,
      *,
   };
   use crate::actions::{
      app::ResolvedActions,
      tests::ACTIONS_TEST_LOCK,
      tests_ffi_heap,
      workspace::LivePane,
   };

   const TEST_CHANNEL: u64 = 130_000_000_000_000_077;
   const TEST_VIEW_TYPEID: [u8; 16] = [
      0x51, 0x75, 0x1A, 0x87, 0x62, 0x99, 0x7A, 0x93, 0x4C, 0x88, 0xFD, 0xDF, 0x59, 0x87, 0x59,
      0xC3,
   ];
   const TEST_MESSAGE: u64 = 200_000_000_000_000_088;
   const TEST_APP: usize = 0x20000;
   const TEST_WINDOW: usize = 0x30000;
   const TEST_ENTITY_MAP_OFF: usize = 0x28;
   const WRONG_TYPEID: [u8; 16] = [0xAA; 16];

   static MOCK_REPLY_SLOT: AtomicUsize = AtomicUsize::new(0);
   static MOCK_EDIT_SLOT: AtomicUsize = AtomicUsize::new(0);
   static MOCK_VIEW_PTR: AtomicUsize = AtomicUsize::new(0);
   static MOCK_VIEW_VT: AtomicUsize = AtomicUsize::new(0);
   static MOCK_LEASE_VT: AtomicUsize = AtomicUsize::new(0);
   static MOCK_CHANNEL_TAG: AtomicUsize = AtomicUsize::new(1);
   static MOCK_CHANNEL_LO: AtomicUsize = AtomicUsize::new(TEST_CHANNEL as usize);
   static MOCK_READ_CALLS: AtomicUsize = AtomicUsize::new(0);
   static MOCK_UPDATE_CALLS: AtomicUsize = AtomicUsize::new(0);
   static MOCK_WEAK_COUNTS: [AtomicUsize; 2] = [AtomicUsize::new(1), AtomicUsize::new(2)];
   type ReplyCall = (usize, u64, u8, u8, usize, [u8; 0x28]);
   type EditCall = (usize, u64, usize, [u8; 0x28]);

   static CAPTURED_REPLIES: Mutex<Vec<ReplyCall>> = Mutex::new(Vec::new());
   static CAPTURED_EDITS: Mutex<Vec<EditCall>> = Mutex::new(Vec::new());
   static OBSERVED_WEAK_DURING_OP: AtomicUsize = AtomicUsize::new(0);

   #[repr(C)]
   struct MockOpsTable([u8; CHAT_PANE_OPS_BYTES]);

   extern "C" fn mock_get_ops(_app: usize) -> MockOpsTable {
      let reply = MOCK_REPLY_SLOT.load(Ordering::Acquire);
      let edit = MOCK_EDIT_SLOT.load(Ordering::Acquire);
      let mut buf = [0u8; CHAT_PANE_OPS_BYTES];
      buf[CHAT_PANE_OPS_REPLY_OFF..CHAT_PANE_OPS_REPLY_OFF + 8]
         .copy_from_slice(&reply.to_le_bytes());
      buf[CHAT_PANE_OPS_EDIT_OFF..CHAT_PANE_OPS_EDIT_OFF + 8].copy_from_slice(&edit.to_le_bytes());
      MockOpsTable(buf)
   }

   // 24-byte struct guarantees AAPCS64 indirect return (`sret` in `x8`),
   // matching Discord's `Any::type_id(&self)` convention.
   #[repr(C)]
   struct TypeIdSret([u8; 24]);

   extern "C" fn mock_chat_pane_type_id(_self: usize) -> TypeIdSret {
      let mut b = [0u8; 24];
      b[0..16].copy_from_slice(&TEST_VIEW_TYPEID);
      TypeIdSret(b)
   }

   extern "C" fn mock_wrong_type_id(_self: usize) -> TypeIdSret {
      let mut b = [0u8; 24];
      b[0..16].copy_from_slice(&WRONG_TYPEID);
      TypeIdSret(b)
   }

   #[repr(C)]
   struct WordPair(usize, usize);

   extern "C" fn mock_pane_channel(_pane: usize, _app: usize) -> WordPair {
      WordPair(
         MOCK_CHANNEL_TAG.load(Ordering::Acquire),
         MOCK_CHANNEL_LO.load(Ordering::Acquire),
      )
   }

   extern "C" fn mock_entity_read(_map: usize, _lo: usize, _hi: usize) -> WordPair {
      MOCK_READ_CALLS.fetch_add(1, Ordering::AcqRel);
      WordPair(
         MOCK_VIEW_PTR.load(Ordering::Acquire),
         MOCK_VIEW_VT.load(Ordering::Acquire),
      )
   }

   extern "C" fn mock_reply_fn(
      view: usize,
      msg_id: u64,
      should_mention: u8,
      show_toggle: u8,
      win: usize,
      cx: *mut u8,
   ) {
      OBSERVED_WEAK_DURING_OP.store(
         MOCK_WEAK_COUNTS[1].load(Ordering::Acquire),
         Ordering::Release,
      );
      assert!(
         (cx as usize).is_multiple_of(8),
         "Context<ChatPaneView> must be 8-byte aligned"
      );
      let mut cx_bytes = [0u8; 0x28];
      // SAFETY: `invoke_chat_pane_op` passes a valid 0x28-byte aligned struct.
      unsafe { std::ptr::copy_nonoverlapping(cx, cx_bytes.as_mut_ptr(), 0x28) };
      CAPTURED_REPLIES
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .push((view, msg_id, should_mention, show_toggle, win, cx_bytes));
   }

   extern "C" fn mock_edit_fn(view: usize, msg_id: u64, win: usize, cx: *mut u8) {
      OBSERVED_WEAK_DURING_OP.store(
         MOCK_WEAK_COUNTS[1].load(Ordering::Acquire),
         Ordering::Release,
      );
      assert!(
         (cx as usize).is_multiple_of(8),
         "Context<ChatPaneView> must be 8-byte aligned"
      );
      let mut cx_bytes = [0u8; 0x28];
      // SAFETY: `invoke_chat_pane_op` passes a valid 0x28-byte aligned struct.
      unsafe { std::ptr::copy_nonoverlapping(cx, cx_bytes.as_mut_ptr(), 0x28) };
      CAPTURED_EDITS
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .push((view, msg_id, win, cx_bytes));
   }

   extern "C" fn mock_entity_map_update(
      app_ptr: usize,
      _eid: *const u32,
      name_ptr: *const u8,
      name_len: usize,
      env: *mut UpdateClosureEnv,
      vtable: *const UpdateClosureVtable,
   ) {
      MOCK_UPDATE_CALLS.fetch_add(1, Ordering::AcqRel);
      // SAFETY: Test verifies exact type name slice passed by
      // `dispatch_pane_op`.
      let name = unsafe { std::slice::from_raw_parts(name_ptr, name_len) };
      assert_eq!(name, CHAT_PANE_VIEW_NAME);
      let vt = unsafe { &*vtable };
      assert_eq!(vt.size, std::mem::size_of::<UpdateClosureEnv>());
      assert_eq!(vt.align, std::mem::align_of::<UpdateClosureEnv>());
      let leased_ptr = MOCK_VIEW_PTR.load(Ordering::Acquire);
      let leased_vt = MOCK_LEASE_VT.load(Ordering::Acquire);
      unsafe { (vt.call_mut)(env, leased_ptr, leased_vt, app_ptr) };
   }

   fn reset_mocks() {
      MOCK_REPLY_SLOT.store(mock_reply_fn as *const () as usize, Ordering::Release);
      MOCK_EDIT_SLOT.store(mock_edit_fn as *const () as usize, Ordering::Release);
      MOCK_VIEW_PTR.store(0x40000, Ordering::Release);
      MOCK_CHANNEL_TAG.store(1, Ordering::Release);
      MOCK_CHANNEL_LO.store(TEST_CHANNEL as usize, Ordering::Release);
      MOCK_READ_CALLS.store(0, Ordering::Release);
      MOCK_UPDATE_CALLS.store(0, Ordering::Release);
      MOCK_WEAK_COUNTS[0].store(1, Ordering::Release);
      MOCK_WEAK_COUNTS[1].store(2, Ordering::Release);
      OBSERVED_WEAK_DURING_OP.store(0, Ordering::Release);
      CAPTURED_REPLIES
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .clear();
      CAPTURED_EDITS
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .clear();
   }

   #[repr(C, align(8))]
   struct FakeWeakObj {
      id_lo:    u32,
      id_hi:    u32,
      weak_ptr: usize,
      type_id:  [u8; 16],
   }

   fn make_test_addrs() -> (ResolvedActions, ChatPaneOpsAddrs) {
      let mut a = tests_ffi_heap::wrapper_addrs();
      a.entity_map_read = Some(mock_entity_read as *const () as usize);
      a.entity_map_off = Some(TEST_ENTITY_MAP_OFF);
      a.workspace_panes_off = Some(0xFA8);
      a.panes_host_list_slot = Some(0x38);
      a.chat_pane_channel_slot = Some(0x48);
      a.chat_pane_in_window_slot = Some(0x90);
      a.chat_pane_insert_slot = Some(0xD0);
      a.chat_pane_get_text_slot = Some(0x120);
      a.chat_pane_replace_slot = Some(0x128);
      let ops = ChatPaneOpsAddrs {
         typeid_va:   0x20000,
         view_typeid: TEST_VIEW_TYPEID,
         get_fn:      mock_get_ops as *const () as usize,
         reply_va:    mock_reply_fn as *const () as usize,
         edit_va:     mock_edit_fn as *const () as usize,
      };
      (a, ops)
   }

   #[test]
   fn read_verified_ops_checks_null_stub_and_slot_mismatch() {
      let _g = ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let ops = ChatPaneOpsAddrs {
         typeid_va:   0x20000,
         view_typeid: TEST_VIEW_TYPEID,
         get_fn:      mock_get_ops as *const () as usize,
         reply_va:    0x40000,
         edit_va:     0x50000,
      };
      MOCK_REPLY_SLOT.store(0, Ordering::Release);
      MOCK_EDIT_SLOT.store(0, Ordering::Release);
      // SAFETY: Calls our own mock with non-null sentinel `app_ptr`.
      assert_eq!(
         unsafe { read_verified_ops_with(TEST_APP, ops, |_| None) },
         None
      );

      MOCK_REPLY_SLOT.store(0x40000, Ordering::Release);
      MOCK_EDIT_SLOT.store(0x50008, Ordering::Release);
      // SAFETY: Same mock call; mismatch fails closed without reading memory.
      assert_eq!(
         unsafe { read_verified_ops_with(TEST_APP, ops, |_| None) },
         None
      );

      // Direct exact match -> Some((reply_va, edit_va)).
      MOCK_EDIT_SLOT.store(0x50000, Ordering::Release);
      // SAFETY: Exact match returns without calling `read_word`.
      assert_eq!(
         unsafe { read_verified_ops_with(TEST_APP, ops, |_| None) },
         Some((0x40000, 0x50000))
      );

      // Discord 1-instruction `b` stub (like `0x1042a17c4 -> 0x103f03710`).
      MOCK_REPLY_SLOT.store(0x60000, Ordering::Release);
      MOCK_EDIT_SLOT.store(0x60004, Ordering::Release);
      // `b -0x20000` (imm26 = -0x8000 = 0x03FF_8000) -> 0x40000.
      // `b -0x10004` (imm26 = -0x4001 = 0x03FF_BFFF) -> 0x50000.
      let read_stub = |addr: usize| {
         match addr {
            0x60000 => Some(0x1400_0000 | 0x03FF_8000),
            0x60004 => Some(0x1400_0000 | 0x03FF_BFFF),
            _ => None,
         }
      };
      // SAFETY: Stub decoder reads only our pure closure.
      assert_eq!(
         unsafe { read_verified_ops_with(TEST_APP, ops, read_stub) },
         Some((0x40000, 0x50000))
      );

      // Stub targeting wrong handler still fails closed.
      let read_bad_stub = |addr: usize| {
         match addr {
            0x60000 => Some(0x1400_0000 | 0x03FF_8000),
            0x60004 => Some(0x1400_0000 | 0x03FF_BFFE),
            _ => None,
         }
      };
      // SAFETY: Pure closure only.
      assert_eq!(
         unsafe { read_verified_ops_with(TEST_APP, ops, read_bad_stub) },
         None
      );
   }

   #[test]
   fn decode_arm64_first_bl_handles_stubs_signed_offsets_and_mismatch() {
      fn read_slice(base: usize, words: &[u32]) -> impl Fn(usize) -> Option<u32> + '_ {
         move |addr: usize| {
            let off = addr.checked_sub(base)?;
            if !off.is_multiple_of(4) {
               return None;
            }
            words.get(off / 4).copied()
         }
      }
      // `bl +0x100` (imm26 = 0x40) -> 0x100004 + 0x100 = 0x100104.
      let words_fwd = [0xD503_201Fu32, 0x9400_0040];
      assert_eq!(
         decode_arm64_first_bl_with(0x10_0000, read_slice(0x10_0000, &words_fwd)),
         Some(0x10_0104)
      );
      // `bl -0x20` (imm26 = -8 = 0x03FF_FFF8) -> 0x100000 - 0x20 = 0x0FFFE0.
      let words_back = [0x97FF_FFF8u32];
      assert_eq!(
         decode_arm64_first_bl_with(0x10_0000, read_slice(0x10_0000, &words_back)),
         Some(0x0F_FFE0)
      );
      // Leading unconditional `b +0x10` stub followed by `bl +0x100`.
      let stub_and_body = [0x1400_0004u32, 0, 0, 0, 0x9400_0040];
      assert_eq!(
         decode_arm64_first_bl_with(0x10_0000, read_slice(0x10_0000, &stub_and_body)),
         Some(0x10_0110)
      );
      // Stops on `ret` and non-leading `b` before scanning past function
      // boundary.
      let words_ret = [0xD65F_03C0u32, 0x9400_0040];
      assert_eq!(
         decode_arm64_first_bl_with(0x10_0000, read_slice(0x10_0000, &words_ret)),
         None
      );
      let words_mid_b = [0xD503_201Fu32, 0x1400_0004, 0x9400_0040];
      assert_eq!(
         decode_arm64_first_bl_with(0x10_0000, read_slice(0x10_0000, &words_mid_b)),
         None
      );
      // `insert_slot` and `replace_slot` must agree on the exact target.
      assert_eq!(
         match_entity_map_update_pair(1, 2, |id| {
            if id == 1 {
               Some(0x10_0100)
            } else {
               Some(0x10_0200)
            }
         }),
         None
      );
      assert_eq!(
         match_entity_map_update_pair(1, 2, |_| Some(0x10_0100)),
         Some(0x10_0100)
      );
   }

   #[test]
   fn try_clone_weak_ref_rejects_zero_and_overflow() {
      let _g = ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let counts = [AtomicUsize::new(1), AtomicUsize::new(0)];
      // SAFETY: Points at our own aligned `[AtomicUsize; 2]`.
      assert!(!unsafe { try_clone_weak_ref(counts.as_ptr() as usize) });
      counts[1].store(isize::MAX as usize, Ordering::Release);
      // SAFETY: Same aligned mock buffer.
      assert!(!unsafe { try_clone_weak_ref(counts.as_ptr() as usize) });
      counts[1].store(2, Ordering::Release);
      // SAFETY: Valid weak count increments to 3 and drops back to 2.
      assert!(unsafe { try_clone_weak_ref(counts.as_ptr() as usize) });
      assert_eq!(counts[1].load(Ordering::Acquire), 3);
      {
         let _guard = WeakRefGuard(counts.as_ptr() as usize);
      }
      assert_eq!(counts[1].load(Ordering::Acquire), 2);
   }

   #[test]
   fn dispatch_pane_op_rejects_non_chat_panes_and_wires_reply_and_edit() {
      let _g = ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      reset_mocks();

      let (a, ops) = make_test_addrs();
      let layout = a.pane_layout().expect("valid test pane layout");
      let mut good_view_vt = [0usize; 4];
      good_view_vt[3] = mock_chat_pane_type_id as *const () as usize;
      let mut bad_view_vt = [0usize; 4];
      bad_view_vt[3] = mock_wrong_type_id as *const () as usize;
      MOCK_VIEW_VT.store(good_view_vt.as_ptr() as usize, Ordering::Release);
      MOCK_LEASE_VT.store(good_view_vt.as_ptr() as usize, Ordering::Release);

      let mut pane_vt = [0usize; 0x130 / 8];
      pane_vt[1] = WEAK_ENTITY_SIZE;
      pane_vt[2] = WEAK_ENTITY_ALIGN;
      pane_vt[layout.channel_slot / 8] = mock_pane_channel as *const () as usize;

      let weak_obj = FakeWeakObj {
         id_lo:    7,
         id_hi:    3,
         weak_ptr: MOCK_WEAK_COUNTS.as_ptr() as usize,
         type_id:  TEST_VIEW_TYPEID,
      };
      let pane = LivePane {
         pane_obj:   &raw const weak_obj as usize,
         pane_vt:    pane_vt.as_ptr() as usize,
         window_ptr: TEST_WINDOW,
      };
      let upd = mock_entity_map_update as *const () as usize;

      // 1. Non-WeakEntity pane size -> rejected before touching EntityMap.
      pane_vt[1] = 0x30;
      // SAFETY: Uses local mock structs and functions.
      assert!(!unsafe {
         dispatch_pane_op(TEST_APP, &a, ops, pane, upd, TEST_CHANNEL, PaneOp::Edit {
            message_id: TEST_MESSAGE,
         })
      });
      pane_vt[1] = WEAK_ENTITY_SIZE;
      assert_eq!(MOCK_READ_CALLS.load(Ordering::Acquire), 0);
      assert_eq!(MOCK_UPDATE_CALLS.load(Ordering::Acquire), 0);

      // 2. Wrong TypeId embedded in pane_obj -> rejected before EntityMap.
      let wrong_obj = FakeWeakObj {
         id_lo:    7,
         id_hi:    3,
         weak_ptr: MOCK_WEAK_COUNTS.as_ptr() as usize,
         type_id:  WRONG_TYPEID,
      };
      let wrong_pane = LivePane {
         pane_obj:   &raw const wrong_obj as usize,
         pane_vt:    pane_vt.as_ptr() as usize,
         window_ptr: TEST_WINDOW,
      };
      // SAFETY: Local mocks only.
      assert!(!unsafe {
         dispatch_pane_op(
            TEST_APP,
            &a,
            ops,
            wrong_pane,
            upd,
            TEST_CHANNEL,
            PaneOp::Edit {
               message_id: TEST_MESSAGE,
            },
         )
      });
      assert_eq!(MOCK_READ_CALLS.load(Ordering::Acquire), 0);

      // 3. Channel mismatch -> rejected before EntityMap.
      // SAFETY: Local mocks only.
      assert!(!unsafe {
         dispatch_pane_op(
            TEST_APP,
            &a,
            ops,
            pane,
            upd,
            TEST_CHANNEL + 1,
            PaneOp::Edit {
               message_id: TEST_MESSAGE,
            },
         )
      });
      assert_eq!(MOCK_READ_CALLS.load(Ordering::Acquire), 0);

      // 4. EntityMap::read returns wrong TypeId -> rejected before update.
      MOCK_VIEW_VT.store(bad_view_vt.as_ptr() as usize, Ordering::Release);
      // SAFETY: Local mocks only.
      assert!(!unsafe {
         dispatch_pane_op(TEST_APP, &a, ops, pane, upd, TEST_CHANNEL, PaneOp::Edit {
            message_id: TEST_MESSAGE,
         })
      });
      assert_eq!(MOCK_READ_CALLS.load(Ordering::Acquire), 1);
      assert_eq!(MOCK_UPDATE_CALLS.load(Ordering::Acquire), 0);
      MOCK_VIEW_VT.store(good_view_vt.as_ptr() as usize, Ordering::Release);

      // 5. EntityMap::update leases wrong TypeId -> call_mut fails closed.
      MOCK_LEASE_VT.store(bad_view_vt.as_ptr() as usize, Ordering::Release);
      // SAFETY: Local mocks only.
      assert!(!unsafe {
         dispatch_pane_op(TEST_APP, &a, ops, pane, upd, TEST_CHANNEL, PaneOp::Edit {
            message_id: TEST_MESSAGE,
         })
      });
      assert_eq!(MOCK_UPDATE_CALLS.load(Ordering::Acquire), 1);
      assert!(CAPTURED_EDITS.lock().unwrap().is_empty());
      MOCK_LEASE_VT.store(good_view_vt.as_ptr() as usize, Ordering::Release);

      // 6. Valid Reply (mention = true -> w2=1, w3=1; mention = false -> w2=0,
      //    w3=1).
      // SAFETY: Local mocks only.
      assert!(unsafe {
         dispatch_pane_op(TEST_APP, &a, ops, pane, upd, TEST_CHANNEL, PaneOp::Reply {
            message_id: TEST_MESSAGE,
            author_id:  None,
            mention:    true,
         })
      });
      assert_eq!(OBSERVED_WEAK_DURING_OP.load(Ordering::Acquire), 3);
      assert_eq!(MOCK_WEAK_COUNTS[1].load(Ordering::Acquire), 2);
      // SAFETY: Local mocks only.
      assert!(unsafe {
         dispatch_pane_op(TEST_APP, &a, ops, pane, upd, TEST_CHANNEL, PaneOp::Reply {
            message_id: TEST_MESSAGE + 1,
            author_id:  None,
            mention:    false,
         })
      });
      assert_eq!(MOCK_WEAK_COUNTS[1].load(Ordering::Acquire), 2);

      let replies = CAPTURED_REPLIES.lock().unwrap();
      assert_eq!(replies.len(), 2);
      assert_eq!(replies[0].1, TEST_MESSAGE);
      assert_eq!((replies[0].2, replies[0].3), (1, 1));
      assert_eq!(replies[0].4, TEST_WINDOW);
      assert_eq!(read_usize_le(&replies[0].5, 0), TEST_APP);
      assert_eq!(&replies[0].5[8..12], &7u32.to_le_bytes());
      assert_eq!(&replies[0].5[12..16], &3u32.to_le_bytes());
      assert_eq!(
         read_usize_le(&replies[0].5, 16),
         MOCK_WEAK_COUNTS.as_ptr() as usize
      );
      assert_eq!(&replies[0].5[24..40], &TEST_VIEW_TYPEID);
      assert_eq!(replies[1].1, TEST_MESSAGE + 1);
      assert_eq!((replies[1].2, replies[1].3), (0, 1));
      drop(replies);

      // 7. Valid Edit.
      // SAFETY: Local mocks only.
      assert!(unsafe {
         dispatch_pane_op(TEST_APP, &a, ops, pane, upd, TEST_CHANNEL, PaneOp::Edit {
            message_id: TEST_MESSAGE,
         })
      });
      assert_eq!(MOCK_WEAK_COUNTS[1].load(Ordering::Acquire), 2);
      let edits = CAPTURED_EDITS.lock().unwrap();
      assert_eq!(edits.len(), 1);
      assert_eq!(edits[0].0, 0x40000);
      assert_eq!(edits[0].1, TEST_MESSAGE);
      assert_eq!(edits[0].2, TEST_WINDOW);
      assert_eq!(&edits[0].3[24..40], &TEST_VIEW_TYPEID);
   }
}
