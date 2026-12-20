//! `macos/aarch64` verified `WeakEntity<ChatPaneView>` -> `EntityMap::update`
//! -> `ChatPaneOps` dispatch helpers.

use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};

use super::{
   ChatPaneOpsAddrs,
   PaneOp,
};
use crate::actions::{
   abi::{
      self,
      OutBuf,
   },
   app::{
      PaneLayout,
      ResolvedActions,
   },
   workspace::{
      self,
      LivePane,
   },
};

pub(super) const CHAT_PANE_OPS_BYTES: usize = 0xB0;
const CHAT_PANE_OPS_OUT_BYTES: usize = 0xC0;
pub(super) const CHAT_PANE_OPS_REPLY_OFF: usize = 0x00;
pub(super) const CHAT_PANE_OPS_EDIT_OFF: usize = 0x10;

/// Exact `TypeId::of::<discord_desktop_chat::chat::pane::ChatPaneView>()` LE
/// bytes verified on Discord Phoenix `2.0.101686` (`0x10ed2bfb0`,
/// `0x10eec14e8`).
pub(super) const CHAT_PANE_VIEW_TYPEID: [u8; 16] = [
   0x7B, 0xE0, 0xF6, 0x02, 0x59, 0xE3, 0x89, 0x8A, 0xD9, 0x59, 0x0C, 0x6F, 0x70, 0xBB, 0xBD, 0x26,
];
pub(super) const CHAT_PANE_VIEW_NAME: &[u8] = b"discord_desktop_chat::chat::pane::ChatPaneView";
pub(super) const WEAK_ENTITY_SIZE: usize = 0x20;
pub(super) const WEAK_ENTITY_ALIGN: usize = 8;
const MAX_DECODE_INSNS: usize = 32;
const MAX_STUB_HOPS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VerifiedWeakPane {
   id_lo:    u32,
   id_hi:    u32,
   weak_ptr: usize,
   type_id:  [u8; 16],
}

pub(super) fn read_usize_le(buf: &[u8], off: usize) -> usize {
   let bytes: [u8; std::mem::size_of::<usize>()] = buf[off..off + std::mem::size_of::<usize>()]
      .try_into()
      .unwrap();
   usize::from_le_bytes(bytes)
}

/// Calls `App::try_global::<ChatPaneOps>(sret, app_ptr)` into a canary-guarded
/// `0xC0`-byte out-buffer and verifies slots `+0x00` (Reply) and `+0x10` (Edit)
/// match the scanned handler addresses (following up to [`MAX_STUB_HOPS`]
/// leading unconditional `b` stubs, matching `sigscan`'s `through_outlined`).
///
/// # Safety
/// Must be called on Discord's UI thread inside an `App` update wrapper with
/// a valid `app_ptr` and verified `ops` addresses.
unsafe fn read_verified_ops(app_ptr: usize, ops: ChatPaneOpsAddrs) -> Option<(usize, usize)> {
   // SAFETY: Slot pointers returned by Discord's `ChatPaneOps` table are
   // executable code in this process; `match_arm64_stub_target_with` only
   // dereferences `addr` when `addr != expected` and `addr` is 4-byte aligned.
   unsafe {
      read_verified_ops_with(app_ptr, ops, |addr| {
         Some(std::ptr::read(addr as *const u32))
      })
   }
}

pub(super) unsafe fn read_verified_ops_with(
   app_ptr: usize,
   ops: ChatPaneOpsAddrs,
   mut read_word: impl FnMut(usize) -> Option<u32>,
) -> Option<(usize, usize)> {
   if app_ptr < 0x10000 || ops.get_fn < 0x10000 {
      return None;
   }
   let mut out = OutBuf::<CHAT_PANE_OPS_OUT_BYTES>::new();
   const _: () = assert!(CHAT_PANE_OPS_BYTES <= CHAT_PANE_OPS_OUT_BYTES);
   // SAFETY: `ops.get_fn` is `App::try_global::<ChatPaneOps>(sret, app)` which
   // writes either `0` at `+0x00` (`None`) or the `0xB0`-byte singleton table
   // into `out.data`.
   unsafe { abi::call_sret_1(ops.get_fn, out.as_mut_ptr(), app_ptr) };
   if !out.check_canary("ChatPaneOps::try_global") {
      return None;
   }
   let reply_raw = read_usize_le(&out.data, CHAT_PANE_OPS_REPLY_OFF);
   let edit_raw = read_usize_le(&out.data, CHAT_PANE_OPS_EDIT_OFF);
   let reply_fn = match_arm64_stub_target_with(reply_raw, ops.reply_va, &mut read_word)?;
   let edit_fn = match_arm64_stub_target_with(edit_raw, ops.edit_va, &mut read_word)?;
   Some((reply_fn, edit_fn))
}

/// Checks whether `raw` equals `expected` directly or reaches `expected`
/// through up to [`MAX_STUB_HOPS`] leading unconditional AArch64 `b` stubs.
fn match_arm64_stub_target_with(
   raw: usize,
   expected: usize,
   read_word: &mut impl FnMut(usize) -> Option<u32>,
) -> Option<usize> {
   if raw == 0 || expected == 0 {
      return None;
   }
   let mut pc = raw;
   for _ in 0..=MAX_STUB_HOPS {
      if pc == expected {
         return Some(expected);
      }
      if pc < 0x10000 || !pc.is_multiple_of(4) {
         return None;
      }
      let insn = read_word(pc)?;
      if (insn & 0xFC00_0000) != 0x1400_0000 {
         return None;
      }
      pc = decode_arm64_imm26(pc, insn)?;
   }
   None
}

/// Decodes a signed 26-bit `b` / `bl` branch offset relative to `pc`.
fn decode_arm64_imm26(pc: usize, insn: u32) -> Option<usize> {
   let imm = (insn & 0x03FF_FFFF) as i32;
   let signed = (imm << 6) >> 6;
   let delta = (signed as isize).checked_mul(4)?;
   let target = pc.checked_add_signed(delta)?;
   (target >= 0x10000 && target.is_multiple_of(4)).then_some(target)
}

/// Scans up to [`MAX_DECODE_INSNS`] AArch64 instructions (following up to
/// [`MAX_STUB_HOPS`] leading unconditional `b` stubs) for the first `bl`
/// target, stopping at `ret` / `br` / non-leading `b`.
pub(super) fn decode_arm64_first_bl_with(
   fn_addr: usize,
   mut read_word: impl FnMut(usize) -> Option<u32>,
) -> Option<usize> {
   if fn_addr < 0x10000 || !fn_addr.is_multiple_of(4) {
      return None;
   }
   let mut pc = fn_addr;
   for _ in 0..MAX_STUB_HOPS {
      let first = read_word(pc)?;
      if (first & 0xFC00_0000) != 0x1400_0000 {
         break;
      }
      pc = decode_arm64_imm26(pc, first)?;
   }
   for idx in 0..MAX_DECODE_INSNS {
      let cur = pc.wrapping_add(idx * 4);
      let insn = read_word(cur)?;
      if (insn & 0xFC00_0000) == 0x9400_0000 {
         return decode_arm64_imm26(cur, insn);
      }
      if insn == 0xD65F_03C0
         || (insn & 0xFFFF_FC1F) == 0xD61F_0000
         || (insn & 0xFC00_0000) == 0x1400_0000
      {
         return None;
      }
   }
   None
}

/// Reads the first `bl` target of an AArch64 function, following up to
/// [`MAX_STUB_HOPS`] leading unconditional `b` stubs.
///
/// # Safety
/// `fn_addr` must point to readable executable code of a `dyn ChatPane` method.
unsafe fn decode_arm64_first_bl(fn_addr: usize) -> Option<usize> {
   // SAFETY: Caller guarantees `fn_addr` points to a live executable function;
   // `decode_arm64_first_bl_with` stops on `ret` / `br` / `b` before reading
   // past the function body.
   decode_arm64_first_bl_with(fn_addr, |addr| {
      Some(unsafe { std::ptr::read(addr as *const u32) })
   })
}

/// Requires `insert_fn` and `replace_fn` to resolve to the exact same
/// `EntityMap::update` target.
pub(super) fn match_entity_map_update_pair(
   insert_fn: usize,
   replace_fn: usize,
   mut decode: impl FnMut(usize) -> Option<usize>,
) -> Option<usize> {
   let ins_upd = decode(insert_fn)?;
   let rep_upd = decode(replace_fn)?;
   (ins_upd == rep_upd).then_some(ins_upd)
}

/// Derives `EntityMap::update` from `ChatPane::insert` and `ChatPane::replace`,
/// requiring both vtable slots to call the exact same target.
///
/// # Safety
/// `pane_vt` must be a valid `dyn ChatPane` vtable and `layout` must be
/// scanner-verified.
pub(super) unsafe fn resolve_entity_map_update(
   pane_vt: usize,
   layout: PaneLayout,
) -> Option<usize> {
   if pane_vt < 0x10000 || !pane_vt.is_multiple_of(8) {
      return None;
   }
   // SAFETY: `insert_slot` and `replace_slot` are validated `dyn ChatPane`
   // method slots.
   unsafe {
      let insert_fn = *((pane_vt + layout.insert_slot) as *const usize);
      let replace_fn = *((pane_vt + layout.replace_slot) as *const usize);
      match_entity_map_update_pair(insert_fn, replace_fn, |addr| decode_arm64_first_bl(addr))
   }
}

/// Validates that `pane` holds a live `WeakEntity<ChatPaneView>` (`size =
/// 0x20`, `align = 8`, exact `CHAT_PANE_VIEW_TYPEID` at `+0x10..+0x20`).
///
/// # Safety
/// `pane` must come from `workspace::with_visible_pane` inside an `App` update
/// wrapper on the UI thread.
unsafe fn verify_weak_chat_pane(pane: LivePane) -> Option<VerifiedWeakPane> {
   if pane.pane_obj < 0x10000
      || pane.pane_vt < 0x10000
      || pane.window_ptr < 0x10000
      || !pane.pane_obj.is_multiple_of(WEAK_ENTITY_ALIGN)
      || !pane.pane_vt.is_multiple_of(8)
   {
      return None;
   }
   // SAFETY: Reading the standard Rust vtable header (`size` at `+0x08`,
   // `align` at `+0x10`) before inspecting `pane.pane_obj`.
   let (pane_size, pane_align) = unsafe {
      (
         *((pane.pane_vt + 0x08) as *const usize),
         *((pane.pane_vt + 0x10) as *const usize),
      )
   };
   if pane_size != WEAK_ENTITY_SIZE || pane_align != WEAK_ENTITY_ALIGN {
      return None;
   }
   // SAFETY: Verified `pane.pane_obj` is 8-byte aligned and 0x20 bytes wide.
   let (id_lo, id_hi, weak_ptr, type_id) = unsafe {
      let mut tid = [0u8; 16];
      std::ptr::copy_nonoverlapping((pane.pane_obj + 0x10) as *const u8, tid.as_mut_ptr(), 16);
      (
         *(pane.pane_obj as *const u32),
         *((pane.pane_obj + 0x04) as *const u32),
         *((pane.pane_obj + 0x08) as *const usize),
         tid,
      )
   };
   if type_id != CHAT_PANE_VIEW_TYPEID
      || weak_ptr < 0x10000
      || weak_ptr == usize::MAX
      || !weak_ptr.is_multiple_of(8)
   {
      return None;
   }
   Some(VerifiedWeakPane {
      id_lo,
      id_hi,
      weak_ptr,
      type_id,
   })
}

/// Calls `Any::type_id(&self)` (`view_vt + 0x18`, `sret` in `x8` on AAPCS64).
///
/// # Safety
/// `view_ptr` and `view_vt` must be a valid `(data, vtable)` pair from GPUI's
/// `EntityMap`.
unsafe fn read_any_type_id(view_ptr: usize, view_vt: usize) -> Option<[u8; 16]> {
   if view_ptr < 0x10000 || view_vt < 0x10000 || !view_vt.is_multiple_of(8) {
      return None;
   }
   // SAFETY: Slot `+0x18` on a `dyn Any` vtable is `Any::type_id`.
   let type_id_fn = unsafe { *((view_vt + 0x18) as *const usize) };
   if type_id_fn < 0x10000 {
      return None;
   }
   let mut out = OutBuf::<0x20>::new();
   // SAFETY: `TypeId` is returned indirectly via `x8` on Discord Phoenix arm64.
   unsafe { abi::call_sret_1(type_id_fn, out.as_mut_ptr(), view_ptr) };
   if !out.check_canary("Any::type_id") {
      return None;
   }
   out.data[0..16].try_into().ok()
}

/// Atomically clones the weak ref count at `[weak_ptr + 8]`, failing closed if
/// the count is zero or near `isize::MAX`.
///
/// # Safety
/// `weak_ptr` must be a live `EntityRefCounts` `Weak` inner pointer.
pub(super) unsafe fn try_clone_weak_ref(weak_ptr: usize) -> bool {
   if weak_ptr < 0x10000 || weak_ptr == usize::MAX || !weak_ptr.is_multiple_of(8) {
      return false;
   }
   // SAFETY: Mirrors `workspace::release_weak_entity_ref`; `[weak_ptr + 8]` is
   // the `AtomicUsize` weak counter kept live while `App` holds the entity.
   let weak_count = unsafe { &*(weak_ptr.wrapping_add(8) as *const AtomicUsize) };
   let mut cur = weak_count.load(Ordering::Acquire);
   loop {
      if cur == 0 || cur >= isize::MAX as usize {
         return false;
      }
      match weak_count.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire) {
         Ok(_) => return true,
         Err(next) => cur = next,
      }
   }
}

pub(super) struct WeakRefGuard(pub(super) usize);

impl Drop for WeakRefGuard {
   fn drop(&mut self) {
      // SAFETY: Matched 1-to-1 with a successful `try_clone_weak_ref`.
      unsafe { workspace::release_weak_entity_ref(self.0) };
   }
}

#[repr(C)]
pub(super) struct UpdateClosureEnv {
   weak:       VerifiedWeakPane,
   window_ptr: usize,
   reply_fn:   usize,
   edit_fn:    usize,
   op:         PaneOp,
   dispatched: bool,
}

#[repr(C)]
pub(super) struct UpdateClosureVtable {
   pub(super) drop_fn:   usize,
   pub(super) size:      usize,
   pub(super) align:     usize,
   pub(super) call_once: unsafe extern "C" fn(*mut UpdateClosureEnv, usize, usize, usize),
   pub(super) call_mut:  unsafe extern "C" fn(*mut UpdateClosureEnv, usize, usize, usize),
}

unsafe extern "C" fn invoke_chat_pane_op(
   env: *mut UpdateClosureEnv,
   view_ptr: usize,
   view_vt: usize,
   app_ptr: usize,
) {
   if env.is_null() || app_ptr < 0x10000 {
      return;
   }
   // SAFETY: Called synchronously by `EntityMap::update` while `ChatPaneView`
   // is leased exclusively out of `EntityMap` and `env` lives on our stack.
   let env = unsafe { &mut *env };
   if unsafe { read_any_type_id(view_ptr, view_vt) } != Some(CHAT_PANE_VIEW_TYPEID) {
      return;
   }
   if !unsafe { try_clone_weak_ref(env.weak.weak_ptr) } {
      return;
   }
   let _weak_guard = WeakRefGuard(env.weak.weak_ptr);

   // Build `&mut Context<ChatPaneView>`: `{ app_ptr (+0x00), WeakEntity
   // (+0x08..+0x28) }` with 8-byte alignment matching GPUI's ABI.
   #[repr(C, align(8))]
   struct RawChatPaneContext {
      app_ptr:  usize,
      id_lo:    u32,
      id_hi:    u32,
      weak_ptr: usize,
      type_id:  [u8; 16],
   }
   const _: () = assert!(std::mem::size_of::<RawChatPaneContext>() == 0x28);
   const _: () = assert!(std::mem::align_of::<RawChatPaneContext>() >= 8);
   let mut cx = RawChatPaneContext {
      app_ptr,
      id_lo: env.weak.id_lo,
      id_hi: env.weak.id_hi,
      weak_ptr: env.weak.weak_ptr,
      type_id: env.weak.type_id,
   };
   let cx_ptr = (&raw mut cx).cast::<u8>();

   // SAFETY: Verified `ChatPaneOps` handlers from `read_verified_ops`:
   // - Reply (`+0x00`, `0x3f03710`): `(view, msg_id, should_mention,
   //   show_mention_toggle, window, cx)`. `w3 = 1` matches Discord's
   //   Shift+Reply (`w2 = 0, w3 = 1`) and Reply (`w2 = 1, w3 = 1`).
   // - Edit (`+0x10`, `0x3f028e0`): `(view, msg_id, window, cx)`.
   unsafe {
      match env.op {
         PaneOp::Reply {
            message_id,
            mention,
            ..
         } => {
            let reply: unsafe extern "C" fn(usize, u64, u8, u8, usize, *mut u8) =
               std::mem::transmute(env.reply_fn);
            reply(
               view_ptr,
               message_id,
               u8::from(mention),
               1,
               env.window_ptr,
               cx_ptr,
            );
         },
         PaneOp::Edit { message_id } => {
            let edit: unsafe extern "C" fn(usize, u64, usize, *mut u8) =
               std::mem::transmute(env.edit_fn);
            edit(view_ptr, message_id, env.window_ptr, cx_ptr);
         },
      }
   }
   env.dispatched = true;
}

static UPDATE_CLOSURE_VTABLE: UpdateClosureVtable = UpdateClosureVtable {
   drop_fn:   0,
   size:      std::mem::size_of::<UpdateClosureEnv>(),
   align:     std::mem::align_of::<UpdateClosureEnv>(),
   call_once: invoke_chat_pane_op,
   call_mut:  invoke_chat_pane_op,
};

/// Verifies `pane` is a `ChatPaneView` matching `channel_id`, verifies
/// `ChatPaneOps`, and runs `op` through `EntityMap::update`.
///
/// # Safety
/// Must be called on Discord's UI thread inside an `App` update wrapper with
/// validated `a`, `layout`, `ops`, `pane`, and `update_fn`.
pub(super) unsafe fn dispatch_pane_op(
   app_ptr: usize,
   a: &ResolvedActions,
   ops: ChatPaneOpsAddrs,
   pane: LivePane,
   update_fn: usize,
   channel_id: u64,
   op: PaneOp,
) -> bool {
   let (Some(layout), Some(entity_read_fn), Some(entity_map_off)) =
      (a.pane_layout(), a.entity_map_read, a.entity_map_off)
   else {
      return false;
   };
   if update_fn < 0x10000 {
      return false;
   }
   // SAFETY: Pre-validated preconditions.
   unsafe {
      let Some(weak) = verify_weak_chat_pane(pane) else {
         return false;
      };
      let ch_fn = *((pane.pane_vt + layout.channel_slot) as *const usize);
      if ch_fn < 0x10000 {
         return false;
      }
      let (tag, ch) = abi::call_ret2_2(ch_fn, pane.pane_obj, app_ptr);
      if tag == 0 || (ch as u64) != channel_id {
         return false;
      }
      let (view_ptr, view_vt) = abi::call_ret2_3(
         entity_read_fn,
         app_ptr + entity_map_off,
         weak.id_lo as usize,
         weak.id_hi as usize,
      );
      if view_ptr == 0 || read_any_type_id(view_ptr, view_vt) != Some(CHAT_PANE_VIEW_TYPEID) {
         return false;
      }
      let Some((reply_fn, edit_fn)) = read_verified_ops(app_ptr, ops) else {
         return false;
      };
      let mut env = UpdateClosureEnv {
         weak,
         window_ptr: pane.window_ptr,
         reply_fn,
         edit_fn,
         op,
         dispatched: false,
      };
      let eid = [weak.id_lo, weak.id_hi];
      let update: unsafe extern "C" fn(
         usize,
         *const u32,
         *const u8,
         usize,
         *mut UpdateClosureEnv,
         *const UpdateClosureVtable,
      ) = std::mem::transmute(update_fn);
      update(
         app_ptr,
         eid.as_ptr(),
         CHAT_PANE_VIEW_NAME.as_ptr(),
         CHAT_PANE_VIEW_NAME.len(),
         &raw mut env,
         &raw const UPDATE_CLOSURE_VTABLE,
      );
      env.dispatched
   }
}
