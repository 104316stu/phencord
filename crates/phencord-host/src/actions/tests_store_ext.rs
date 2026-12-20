//! Unit tests for guarded `2.0.101686` `StoreUser` and `StoreChannel`
//! extension decoders (`banner`, `avatar_decoration_asset`, `icon`, and
//! `permission_overwrites`).

use super::{
   store_addrs::ResolvedStoreActions,
   store_read::read_channel,
   store_read_ext::{
      copy_opt_box_str,
      copy_strict_arc_str,
      copy_strict_opt_string,
      read_channel_dm_icon,
      read_channel_permission_overwrites,
      read_user_avatar_decoration_asset,
      read_user_banner,
   },
};
use crate::plugins::api::actions::StorePermissionOverwrite;

#[repr(C, align(8))]
struct AlignedBuf<const N: usize>([u8; N]);

impl<const N: usize> AlignedBuf<N> {
   const fn zeroed() -> Self {
      Self([0u8; N])
   }

   fn write_usize(&mut self, off: usize, val: usize) {
      self.0[off..off + 8].copy_from_slice(&val.to_le_bytes());
   }

   fn write_u64(&mut self, off: usize, val: u64) {
      self.0[off..off + 8].copy_from_slice(&val.to_le_bytes());
   }
}

static mut FAKE_CHANNEL_ENTRY: usize = 0;

unsafe extern "C" fn fake_channel_get(_map: usize, _id: *const u64) -> usize {
   // SAFETY: single-threaded test sets `FAKE_CHANNEL_ENTRY` before calling
   // `read_channel`.
   unsafe { FAKE_CHANNEL_ENTRY }
}

#[test]
fn user_banner_and_avatar_decoration_decoders_guard_null_niche_bounds_and_utf8() {
   let banner_bytes = b"a_banner_hash";
   let invalid_utf8 = [0xFFu8, 0xFE, 0xFD];
   let asset_bytes = b"deco_asset_1";

   // `Option<Box<str>>` (banner @ +0x50): valid, null, low ptr, empty, >4096,
   // invalid UTF-8.
   let mut user = AlignedBuf::<0x90>::zeroed();
   user.write_usize(0x50, banner_bytes.as_ptr() as usize);
   user.write_usize(0x58, banner_bytes.len());

   let mut dec = AlignedBuf::<0x40>::zeroed();
   dec.write_usize(0x20, 32); // cap
   dec.write_usize(0x28, asset_bytes.as_ptr() as usize); // ptr
   dec.write_usize(0x30, asset_bytes.len()); // len
   user.write_usize(0x60, dec.0.as_ptr() as usize);

   // SAFETY: synthetic aligned buffers stay alive across reads.
   unsafe {
      assert_eq!(
         read_user_banner(user.0.as_ptr() as usize).as_deref(),
         Some("a_banner_hash")
      );
      assert_eq!(
         read_user_avatar_decoration_asset(user.0.as_ptr() as usize).as_deref(),
         Some("deco_asset_1")
      );

      // Invalid banner cases.
      user.write_usize(0x50, 0);
      assert_eq!(read_user_banner(user.0.as_ptr() as usize), None);
      user.write_usize(0x50, 0x100);
      assert_eq!(read_user_banner(user.0.as_ptr() as usize), None);
      user.write_usize(0x50, banner_bytes.as_ptr() as usize);
      user.write_usize(0x58, 0);
      assert_eq!(read_user_banner(user.0.as_ptr() as usize), None);
      user.write_usize(0x58, 4097);
      assert_eq!(read_user_banner(user.0.as_ptr() as usize), None);
      user.write_usize(0x50, invalid_utf8.as_ptr() as usize);
      user.write_usize(0x58, invalid_utf8.len());
      assert_eq!(read_user_banner(user.0.as_ptr() as usize), None);
      assert_eq!(copy_opt_box_str(user.0.as_ptr() as usize + 1), None);

      // Invalid decoration cases: cap == usize::MAX niche, len > cap,
      // invalid UTF-8, null dec_ptr, unaligned dec_ptr.
      dec.write_usize(0x20, usize::MAX);
      assert_eq!(
         read_user_avatar_decoration_asset(user.0.as_ptr() as usize),
         None
      );
      dec.write_usize(0x20, 4);
      dec.write_usize(0x30, asset_bytes.len());
      assert_eq!(
         read_user_avatar_decoration_asset(user.0.as_ptr() as usize),
         None
      );
      dec.write_usize(0x20, 32);
      dec.write_usize(0x28, invalid_utf8.as_ptr() as usize);
      dec.write_usize(0x30, invalid_utf8.len());
      assert_eq!(
         read_user_avatar_decoration_asset(user.0.as_ptr() as usize),
         None
      );
      user.write_usize(0x60, 0);
      assert_eq!(
         read_user_avatar_decoration_asset(user.0.as_ptr() as usize),
         None
      );
      user.write_usize(0x60, dec.0.as_ptr() as usize + 1);
      assert_eq!(
         read_user_avatar_decoration_asset(user.0.as_ptr() as usize),
         None
      );
      assert_eq!(copy_strict_opt_string(dec.0.as_ptr() as usize + 1), None);
   }
}

#[test]
fn channel_icon_and_permission_overwrites_decode_and_reject_mismatches() {
   let mut icon_arc = AlignedBuf::<0x30>::zeroed();
   icon_arc.0[0x10..0x18].copy_from_slice(b"grp_icon");

   let mut bad_utf8_arc = AlignedBuf::<0x30>::zeroed();
   bad_utf8_arc.0[0x10..0x13].copy_from_slice(&[0xFF, 0xFE, 0xFD]);

   let mut ext_dm = AlignedBuf::<0x60>::zeroed();
   ext_dm.write_usize(0x40, icon_arc.0.as_ptr() as usize);
   ext_dm.write_usize(0x48, 8);

   // Build 3 permission overwrite entries (stride 0x20): tags 0, 1, and 2->5.
   let mut ow_vec = AlignedBuf::<{ 0x20 * 3 }>::zeroed();
   ow_vec.write_u64(0x00, 1001);
   ow_vec.write_u64(0x08, 0x10);
   ow_vec.write_u64(0x10, 0x20);
   ow_vec.0[0x18] = 0;

   ow_vec.write_u64(0x20, 2002);
   ow_vec.write_u64(0x28, 0x40);
   ow_vec.write_u64(0x30, 0x80);
   ow_vec.0[0x38] = 1;

   ow_vec.write_u64(0x40, 3003);
   ow_vec.write_u64(0x48, 0x01);
   ow_vec.write_u64(0x50, 0x02);
   ow_vec.0[0x58] = 2;
   ow_vec.0[0x59] = 5;

   let mut ow_arc = AlignedBuf::<0x30>::zeroed();
   ow_arc.write_usize(0x18, ow_vec.0.as_ptr() as usize);
   ow_arc.write_usize(0x20, 3);

   let mut chan = AlignedBuf::<0xD0>::zeroed();
   chan.write_u64(0x58, 777_888_999);
   chan.write_usize(0x78, ow_arc.0.as_ptr() as usize);
   chan.write_usize(0x90, ext_dm.0.as_ptr() as usize);
   chan.0[0xBC] = 3; // group DM

   // SAFETY: synthetic aligned buffers stay alive across reads.
   unsafe {
      assert_eq!(
         read_channel_dm_icon(ext_dm.0.as_ptr() as usize).as_deref(),
         Some("grp_icon")
      );
      let ows = read_channel_permission_overwrites(chan.0.as_ptr() as usize);
      assert_eq!(ows, vec![
         StorePermissionOverwrite {
            id:    1001,
            kind:  0,
            allow: 0x10,
            deny:  0x20,
         },
         StorePermissionOverwrite {
            id:    2002,
            kind:  1,
            allow: 0x40,
            deny:  0x80,
         },
         StorePermissionOverwrite {
            id:    3003,
            kind:  5,
            allow: 0x01,
            deny:  0x02,
         },
      ]);

      // Full `read_channel` integration check.
      FAKE_CHANNEL_ENTRY = chan.0.as_ptr() as usize;
      let addrs = ResolvedStoreActions {
         channels_off: Some(0),
         channel_get:  Some(fake_channel_get as *const () as usize),
         ..Default::default()
      };
      let ch = read_channel(0x20_0000, &addrs, 777_888_999).expect("channel");
      assert_eq!(ch.icon.as_deref(), Some("grp_icon"));
      assert_eq!(ch.permission_overwrites.len(), 3);

      // Invalid icon UTF-8 & unaligned pointer.
      ext_dm.write_usize(0x40, bad_utf8_arc.0.as_ptr() as usize);
      ext_dm.write_usize(0x48, 3);
      assert_eq!(read_channel_dm_icon(ext_dm.0.as_ptr() as usize), None);
      assert_eq!(copy_strict_arc_str(ext_dm.0.as_ptr() as usize + 1), None);
      assert_eq!(read_channel_dm_icon(0), None);

      // Overwrite guard failures: len > 128, kind_tag > 2, id == 0, len == 0.
      ow_arc.write_usize(0x20, 129);
      assert!(read_channel_permission_overwrites(chan.0.as_ptr() as usize).is_empty());
      ow_arc.write_usize(0x20, 3);
      ow_vec.0[0x18] = 3;
      assert!(read_channel_permission_overwrites(chan.0.as_ptr() as usize).is_empty());
      ow_vec.0[0x18] = 0;
      ow_vec.write_u64(0x00, 0);
      assert!(read_channel_permission_overwrites(chan.0.as_ptr() as usize).is_empty());
      ow_arc.write_usize(0x20, 0);
      assert!(read_channel_permission_overwrites(chan.0.as_ptr() as usize).is_empty());
   }
}
