//! `sret` detour on the function that draws an avatar with its status dot
//! (`colorSighted`). The dot of everybody becomes the plain round one that
//! Discord draws for "online", in the color of the real status. Nothing about
//! the status itself changes, only the properties of this one drawing.

use std::{
   ffi::c_void,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

use super::{
   retry::SyncOutcome,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
   wave3_policy::{
      POLICY_COLOR_SIGHTED,
      is_policy_enabled,
   },
};

const ONLINE: u8 = 0;
/// `0xRRGGBBAA` of idle, do not disturb, offline and streaming. The first three
/// are the colors the plugin gives the rest of Discord, see its
/// `COLOR_SIGHTED_CSS`.
const COLORS: [u32; 4] = [0xF0B2_32FF, 0xF23F_43FF, 0x8084_8EFF, 0x5936_95FF];

static ORIG_AVATAR_RENDER: AtomicUsize = AtomicUsize::new(0);
static STATUS_OFF: AtomicUsize = AtomicUsize::new(0);
static MOBILE_OFF: AtomicUsize = AtomicUsize::new(0);
static COLOR_OFF: AtomicUsize = AtomicUsize::new(0);

type AvatarRenderFn = unsafe extern "C" fn(*mut u8, *mut u8, *mut c_void, *mut c_void) -> *mut u8;

/// Attaches the detour while `colorSighted` is on.
///
/// # Safety
/// `sigs.avatar_render_rva`, when present, must be the validated function in
/// the image loaded at `base_live`.
pub(super) unsafe fn install_avatar_render_hook(
   summary: &mut Wave3InstallSummary,
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
   only_active: bool,
) {
   let (Some(status), Some(mobile), Some(color)) = (
      sigs.avatar_status_off,
      sigs.avatar_mobile_off,
      sigs.avatar_color_off,
   ) else {
      return;
   };
   STATUS_OFF.store(status, Ordering::Release);
   MOBILE_OFF.store(mobile, Ordering::Release);
   COLOR_OFF.store(color, Ordering::Release);
   // SAFETY: `avatar_render_rva` is the verified painter, the fields were read
   // out of its own code.
   unsafe {
      attach_if_needed(
         summary,
         !only_active || is_policy_enabled(POLICY_COLOR_SIGHTED),
         base_live,
         sigs.avatar_render_rva,
         detour_avatar_render as *const () as usize,
         &ORIG_AVATAR_RENDER,
         true,
         outcome,
      );
   }
}

unsafe extern "C" fn detour_avatar_render(
   out: *mut u8,
   props: *mut u8,
   window: *mut c_void,
   cx: *mut c_void,
) -> *mut u8 {
   let tramp = ORIG_AVATAR_RENDER.load(Ordering::Acquire);
   if tramp == 0 {
      return out;
   }
   if !props.is_null() && is_policy_enabled(POLICY_COLOR_SIGHTED) {
      // SAFETY: Discord hands over the properties of this one avatar, the
      // fields lie inside them.
      unsafe { make_plain_dot(props) };
   }
   // SAFETY: Published by `attach_sret_into` for the avatar painter.
   let orig: AvatarRenderFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments.
   unsafe { orig(out, props, window, cx) }
}

/// # Safety
/// `props` must point to live avatar properties laid out as `STATUS_OFF`,
/// `MOBILE_OFF` and `COLOR_OFF` say.
unsafe fn make_plain_dot(props: *mut u8) {
   // SAFETY: Upheld by the caller.
   unsafe {
      let status = props.add(STATUS_OFF.load(Ordering::Acquire));
      let mobile = props.add(MOBILE_OFF.load(Ordering::Acquire));
      let color = props.add(COLOR_OFF.load(Ordering::Acquire)).cast::<u32>();
      let shown = match status.read() {
         ONLINE => None,
         other => {
            match COLORS.get(usize::from(other) - 1) {
               Some(&rgba) => Some(rgba),
               // No dot, or a status this list does not know.
               None => return,
            }
         },
      };
      mobile.write(0);
      if let Some(rgba) = shown {
         status.write(ONLINE);
         // An avatar that brings its own color keeps it.
         if color.read_unaligned() == 0 {
            color.write_unaligned(1);
            color.add(1).write_unaligned(rgba);
         }
      }
   }
}

#[cfg(test)]
#[path = "avatar_render_hook_tests.rs"]
mod tests;
