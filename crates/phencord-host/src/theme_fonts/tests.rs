use std::{
   collections::{
      HashMap,
      HashSet,
   },
   env,
   fs,
   path::PathBuf,
   sync::{
      Mutex,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
};

use phencord_common::PhencordPaths;
use phencord_themes::fonts::{
   FontFaceRule,
   FontFaceSrc,
   MAX_FONT_BYTES,
};

use super::*;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);
static TEST_LOCK: Mutex<()> = Mutex::new(());

struct TestStateGuard {
   _lock: std::sync::MutexGuard<'static, ()>,
}

impl TestStateGuard {
   fn lock() -> Self {
      let lock = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      let guard = Self { _lock: lock };
      Self::reset();
      guard
   }

   fn reset() {
      ALIAS_ACTIVE.store(false, Ordering::Release);
      ATTACH_DEFERRED.store(false, Ordering::Release);
      POISONED.store(false, Ordering::Release);
      ORIG_WINDOW_RESOLVE_FONT.store(0, Ordering::Release);
      ORIG_TEXT_RESOLVE_FONT.store(0, Ordering::Release);
      LAST_REGISTERED.store(0, Ordering::Relaxed);
      LAST_DEDUP.store(0, Ordering::Relaxed);
      ALIAS_MAP
         .write()
         .unwrap_or_else(PoisonError::into_inner)
         .clear();
      IN_RESOLVE_FONT.with(|flag| flag.set(false));
   }
}

impl Drop for TestStateGuard {
   fn drop(&mut self) {
      Self::reset();
   }
}

fn temp_paths(label: &str) -> (PathBuf, PhencordPaths) {
   let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
   let base = env::temp_dir().join(format!(
      "phencord-theme-fonts-test-{label}-{}-{seq}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&base);
   let root = base.join("phencord");
   let paths = PhencordPaths::from_root(root);
   paths.ensure_dirs().unwrap();
   (base, paths)
}

fn build_minimal_ttf(family: &str) -> Vec<u8> {
   let utf16: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
   let storage_off = 6usize + 12;
   let mut name_table = Vec::new();
   name_table.extend_from_slice(&0u16.to_be_bytes()); // format 0
   name_table.extend_from_slice(&1u16.to_be_bytes()); // count = 1
   name_table.extend_from_slice(&(storage_off as u16).to_be_bytes());
   name_table.extend_from_slice(&3u16.to_be_bytes()); // Windows platform
   name_table.extend_from_slice(&1u16.to_be_bytes()); // Unicode BMP
   name_table.extend_from_slice(&0x0409u16.to_be_bytes()); // en-US
   name_table.extend_from_slice(&1u16.to_be_bytes()); // nameID 1 (Family)
   name_table.extend_from_slice(&(utf16.len() as u16).to_be_bytes());
   name_table.extend_from_slice(&0u16.to_be_bytes()); // string offset
   name_table.extend_from_slice(&utf16);

   let mut out = Vec::new();
   out.extend_from_slice(&[0, 1, 0, 0]); // TTF sfntVersion
   out.extend_from_slice(&1u16.to_be_bytes()); // numTables
   out.extend_from_slice(&16u16.to_be_bytes()); // searchRange
   out.extend_from_slice(&0u16.to_be_bytes()); // entrySelector
   out.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
   let table_off = out.len() + 16;
   out.extend_from_slice(b"name");
   out.extend_from_slice(&0u32.to_be_bytes());
   out.extend_from_slice(&(table_off as u32).to_be_bytes());
   out.extend_from_slice(&(name_table.len() as u32).to_be_bytes());
   out.extend_from_slice(&name_table);
   out
}

fn make_font_buf_inline(family: &str) -> [u8; FONT_SIZE] {
   assert!(family.len() <= SharedString::MAX_INLINE);
   let mut font = [0u8; FONT_SIZE];
   font[0] = family.len() as u8;
   font[1..1 + family.len()].copy_from_slice(family.as_bytes());
   fill_font_tail(&mut font);
   font
}

fn make_font_buf_static(family: &str) -> [u8; FONT_SIZE] {
   let mut font = [0u8; FONT_SIZE];
   font[0] = SharedString::STATIC;
   font[8..16].copy_from_slice(&(family.as_ptr() as usize).to_ne_bytes());
   font[16..24].copy_from_slice(&family.len().to_ne_bytes());
   fill_font_tail(&mut font);
   font
}

fn make_font_buf_arc(family: &str) -> (Vec<u8>, [u8; FONT_SIZE]) {
   let mut inner = vec![0u8; ARC_DATA_OFF + family.len()];
   inner[0..8].copy_from_slice(&1usize.to_ne_bytes()); // strong count
   inner[8..16].copy_from_slice(&1usize.to_ne_bytes()); // weak count
   inner[ARC_DATA_OFF..].copy_from_slice(family.as_bytes());

   let mut font = [0u8; FONT_SIZE];
   font[0] = SharedString::ARC;
   font[8..16].copy_from_slice(&(inner.as_ptr() as usize).to_ne_bytes());
   font[16..24].copy_from_slice(&family.len().to_ne_bytes());
   fill_font_tail(&mut font);
   (inner, font)
}

fn fill_font_tail(font: &mut [u8; FONT_SIZE]) {
   // Distinctive bytes for features, fallbacks, weight (700.0), style (1).
   font[0x18..0x20].copy_from_slice(&0x0102_0304_0506_0708u64.to_ne_bytes());
   font[0x20..0x28].copy_from_slice(&0x1112_1314_1516_1718u64.to_ne_bytes());
   font[0x28..0x2C].copy_from_slice(&700.0f32.to_ne_bytes());
   font[0x2C] = 1;
}

#[test]
fn rejects_remote_url_traversal_symlinks_oversize_woff2_and_corrupt() {
   let (base, paths) = temp_paths("reject");
   let fonts_dir = paths.themes_dir.join("fonts");
   fs::create_dir_all(&fonts_dir).unwrap();

   let valid_ttf = build_minimal_ttf("Figtree");
   let real_file = fonts_dir.join("Figtree.ttf");
   fs::write(&real_file, &valid_ttf).unwrap();

   let outside_file = base.join("outside.ttf");
   fs::write(&outside_file, &valid_ttf).unwrap();

   // Remote URL & traversal rejected immediately by validate_font_rel_path.
   assert!(
      load::read_local_font_bounded(&paths, "https://evil.example/f.ttf", MAX_FONT_BYTES).is_err()
   );
   assert!(load::read_local_font_bounded(&paths, "../outside.ttf", MAX_FONT_BYTES).is_err());
   assert!(
      load::read_local_font_bounded(&paths, "fonts/../../outside.ttf", MAX_FONT_BYTES).is_err()
   );

   // Oversized file rejected via configurable max_bytes limit.
   assert!(
      load::read_local_font_bounded(&paths, "fonts/Figtree.ttf", valid_ttf.len() - 1).is_err()
   );
   assert_eq!(
      load::read_local_font_bounded(&paths, "fonts/Figtree.ttf", valid_ttf.len()).unwrap(),
      valid_ttf
   );

   #[cfg(unix)]
   {
      use std::os::unix::fs::symlink;

      let escape_link = fonts_dir.join("escape.ttf");
      symlink(&outside_file, &escape_link).unwrap();
      assert!(load::read_local_font_bounded(&paths, "fonts/escape.ttf", MAX_FONT_BYTES).is_err());

      // Even a symlink staying inside `themes_dir` must be rejected.
      let internal_link = fonts_dir.join("internal.ttf");
      symlink(&real_file, &internal_link).unwrap();
      assert!(load::read_local_font_bounded(&paths, "fonts/internal.ttf", MAX_FONT_BYTES).is_err());

      // Symlinked directory inside `themes_dir` must be rejected too.
      let outside_dir = base.join("outside_dir");
      fs::create_dir_all(&outside_dir).unwrap();
      fs::write(outside_dir.join("dir_font.ttf"), &valid_ttf).unwrap();
      let dir_link = paths.themes_dir.join("linked_dir");
      symlink(&outside_dir, &dir_link).unwrap();
      assert!(
         load::read_local_font_bounded(&paths, "linked_dir/dir_font.ttf", MAX_FONT_BYTES).is_err()
      );
   }

   // WOFF2 and corrupt bytes rejected by sync_rules before calling register.
   fs::write(
      fonts_dir.join("bad.woff2"),
      b"wOF2\x00\x01\x00\x00\x00\x00\x00\x00",
   )
   .unwrap();
   fs::write(fonts_dir.join("corrupt.ttf"), b"not-a-font-file").unwrap();

   let rules = vec![
      FontFaceRule {
         family: "gg sans".to_owned(),
         src:    FontFaceSrc::File("https://evil.example/a.ttf".to_owned()),
         line:   1,
      },
      FontFaceRule {
         family: "gg sans".to_owned(),
         src:    FontFaceSrc::File("../outside.ttf".to_owned()),
         line:   2,
      },
      FontFaceRule {
         family: "gg sans".to_owned(),
         src:    FontFaceSrc::File("fonts/bad.woff2".to_owned()),
         line:   3,
      },
      FontFaceRule {
         family: "gg sans".to_owned(),
         src:    FontFaceSrc::File("fonts/corrupt.ttf".to_owned()),
         line:   4,
      },
   ];
   let seen = Mutex::new(HashSet::new());
   let mut reg_calls = 0usize;
   let report = load::sync_rules(&paths, &rules, MAX_FONT_BYTES, &seen, |_| {
      reg_calls += 1;
      Ok(true)
   });
   assert_eq!(reg_calls, 0);
   assert_eq!(report.failed, 4);
   assert!(report.aliases.is_empty());

   let _ = fs::remove_dir_all(&base);
}

#[test]
fn deduplicates_registration_by_sha256_and_preserves_aliases() {
   let (base, paths) = temp_paths("dedup");
   let fonts_dir = paths.themes_dir.join("fonts");
   fs::create_dir_all(&fonts_dir).unwrap();

   let figtree = build_minimal_ttf("Figtree");
   fs::write(fonts_dir.join("Figtree-Regular.ttf"), &figtree).unwrap();
   fs::write(fonts_dir.join("Figtree-Copy.ttf"), &figtree).unwrap();

   let rules = vec![
      FontFaceRule {
         family: "gg sans".to_owned(),
         src:    FontFaceSrc::File("fonts/Figtree-Regular.ttf".to_owned()),
         line:   2,
      },
      FontFaceRule {
         family: "ABC Ginto Normal".to_owned(),
         src:    FontFaceSrc::File("fonts/Figtree-Copy.ttf".to_owned()),
         line:   6,
      },
   ];
   let seen = Mutex::new(HashSet::new());
   let mut reg_calls = 0usize;

   let first = load::sync_rules(&paths, &rules, MAX_FONT_BYTES, &seen, |_| {
      reg_calls += 1;
      Ok(true)
   });
   assert_eq!(reg_calls, 1);
   assert_eq!(first.registered, 1);
   assert_eq!(first.skipped_dedup, 1);
   assert_eq!(
      first.aliases.get("gg sans").map(String::as_str),
      Some("Figtree")
   );
   assert_eq!(
      first.aliases.get("abc ginto normal").map(String::as_str),
      Some("Figtree")
   );

   // Second sync (simulating hot-reload) registers 0 times and keeps aliases.
   let second = load::sync_rules(&paths, &rules, MAX_FONT_BYTES, &seen, |_| {
      reg_calls += 1;
      Ok(true)
   });
   assert_eq!(reg_calls, 1);
   assert_eq!(second.registered, 0);
   assert_eq!(second.skipped_dedup, 2);
   assert_eq!(
      second.aliases.get("gg sans").map(String::as_str),
      Some("Figtree")
   );
   assert_eq!(
      second.aliases.get("abc ginto normal").map(String::as_str),
      Some("Figtree")
   );

   // Exact and ASCII-case-insensitive SFNT matches produce no alias entry
   // (so resolve_font stays unhooked).
   for declared in ["Figtree", "figtree"] {
      let exact = vec![FontFaceRule {
         family: declared.to_owned(),
         src:    FontFaceSrc::File("fonts/Figtree-Regular.ttf".to_owned()),
         line:   1,
      }];
      let exact_rep = load::sync_rules(&paths, &exact, MAX_FONT_BYTES, &seen, |_| {
         reg_calls += 1;
         Ok(true)
      });
      assert_eq!(reg_calls, 1);
      assert!(exact_rep.aliases.is_empty(), "declared={declared}");
   }

   let _ = fs::remove_dir_all(&base);
}

#[test]
fn failed_and_unsupported_registration_do_not_dedup_or_alias() {
   let (base, paths) = temp_paths("regfail");
   let fonts_dir = paths.themes_dir.join("fonts");
   fs::create_dir_all(&fonts_dir).unwrap();
   fs::write(fonts_dir.join("Inter.ttf"), build_minimal_ttf("Inter")).unwrap();

   let rules = vec![FontFaceRule {
      family: "gg sans".to_owned(),
      src:    FontFaceSrc::File("fonts/Inter.ttf".to_owned()),
      line:   1,
   }];
   let seen = Mutex::new(HashSet::new());

   let failed = load::sync_rules(&paths, &rules, MAX_FONT_BYTES, &seen, |_| {
      Err("boom".to_owned())
   });
   assert_eq!(failed.failed, 1);
   assert!(failed.aliases.is_empty());
   assert!(seen.lock().unwrap().is_empty());

   let unsupported = load::sync_rules(&paths, &rules, MAX_FONT_BYTES, &seen, |_| Ok(false));
   assert_eq!(unsupported.skipped_unsupported, 1);
   assert!(unsupported.aliases.is_empty());
   assert!(seen.lock().unwrap().is_empty());

   let _ = fs::remove_dir_all(&base);
}

#[test]
fn local_remapping_covers_discord_builtin_families_without_hijacking_others() {
   let (base, paths) = temp_paths("local");
   let rules = vec![
      // Real midnight-tokyo-night.theme.css pattern.
      FontFaceRule {
         family: "gg sans".to_owned(),
         src:    FontFaceSrc::Local("Figtree".to_owned()),
         line:   1,
      },
      FontFaceRule {
         family: "ABC Ginto Normal".to_owned(),
         src:    FontFaceSrc::Local("Figtree".to_owned()),
         line:   2,
      },
      FontFaceRule {
         family: "ABC Ginto Nord".to_owned(),
         src:    FontFaceSrc::Local("Figtree Display".to_owned()),
         line:   3,
      },
      FontFaceRule {
         family: "gg sans mono".to_owned(),
         src:    FontFaceSrc::Local("JetBrains Mono".to_owned()),
         line:   4,
      },
   ];
   let seen = Mutex::new(HashSet::new());
   let report = load::sync_rules(&paths, &rules, MAX_FONT_BYTES, &seen, |_| {
      panic!("local() must never invoke OS font registration");
   });
   let aliases: HashMap<String, InternedSharedString> = report
      .aliases
      .iter()
      .map(|(k, v)| {
         (
            k.clone(),
            InternedSharedString::try_new(v).expect("interned"),
         )
      })
      .collect();

   for (query, expected) in [
      ("gg sans", "Figtree"),
      ("GG Sans", "Figtree"),
      ("abc ginto normal", "Figtree"),
      ("ABC GINTO NORD", "Figtree Display"),
      ("gg sans mono", "JetBrains Mono"),
   ] {
      let font = make_font_buf_inline(query);
      let copy = unsafe { rewrite_font_copy(font.as_ptr(), &aliases) }.expect("remapped");
      assert_eq!(
         unsafe { read_shared_string_slice(copy.0.as_ptr()) },
         Some(expected)
      );
   }

   // Undeclared families stay untouched.
   for untouched in ["Menlo", "ABC Ginto", "Helvetica Neue"] {
      let font = make_font_buf_inline(untouched);
      assert!(unsafe { rewrite_font_copy(font.as_ptr(), &aliases) }.is_none());
   }

   let _ = fs::remove_dir_all(&base);
}

#[test]
fn rewrite_font_copy_handles_inline_static_and_arc_without_mutating_caller() {
   let long_target = "A Very Long Custom Display Font Family Name";
   let mut aliases = HashMap::new();
   aliases.insert(
      "gg sans".to_owned(),
      InternedSharedString::try_new("Figtree").expect("interned"),
   );
   aliases.insert(
      "long original font family name".to_owned(),
      InternedSharedString::try_new(long_target).expect("interned"),
   );

   // 1. Inline input (<= 23 B) -> inline output.
   let inline_font = make_font_buf_inline("gg sans");
   let inline_orig = inline_font;
   let copy = unsafe { rewrite_font_copy(inline_font.as_ptr(), &aliases) }.expect("inline remap");
   assert_eq!(inline_font, inline_orig, "caller buffer must never mutate");
   assert_eq!(
      unsafe { read_shared_string_slice(copy.0.as_ptr()) },
      Some("Figtree")
   );
   assert_eq!(&copy.0[0x18..], &inline_orig[0x18..]);

   // 2. Static input (0x18) -> static output.
   let static_name = "Long Original Font Family Name";
   let static_font = make_font_buf_static(static_name);
   let static_orig = static_font;
   let copy = unsafe { rewrite_font_copy(static_font.as_ptr(), &aliases) }.expect("static remap");
   assert_eq!(static_font, static_orig);
   assert_eq!(copy.0[0], SharedString::STATIC);
   assert_eq!(
      unsafe { read_shared_string_slice(copy.0.as_ptr()) },
      Some(long_target)
   );
   assert_eq!(&copy.0[0x18..], &static_orig[0x18..]);

   // 3. Arc input (0x19) -> inline output.
   let (_arc_backing, arc_font) = make_font_buf_arc("GG Sans");
   let arc_orig = arc_font;
   let copy = unsafe { rewrite_font_copy(arc_font.as_ptr(), &aliases) }.expect("arc remap");
   assert_eq!(arc_font, arc_orig);
   assert_eq!(
      unsafe { read_shared_string_slice(copy.0.as_ptr()) },
      Some("Figtree")
   );
   assert_eq!(&copy.0[0x18..], &arc_orig[0x18..]);
}

#[test]
fn read_shared_string_slice_validates_bounds_and_tags() {
   unsafe {
      assert_eq!(read_shared_string_slice(std::ptr::null()), None);
      let empty = [0u8; SHARED_STRING_SIZE];
      assert_eq!(read_shared_string_slice(empty.as_ptr()), Some(""));

      let max_inline_str = "12345678901234567890123";
      let max_inline = make_font_buf_inline(max_inline_str);
      assert_eq!(
         read_shared_string_slice(max_inline.as_ptr()),
         Some(max_inline_str)
      );

      let none_tag = [0xFFu8; SHARED_STRING_SIZE];
      assert_eq!(read_shared_string_slice(none_tag.as_ptr()), None);

      let bad_tag = [0x1Au8; SHARED_STRING_SIZE];
      assert_eq!(read_shared_string_slice(bad_tag.as_ptr()), None);

      // Static with null pointer and non-zero len.
      let mut null_static = [0u8; SHARED_STRING_SIZE];
      null_static[0] = SharedString::STATIC;
      null_static[16..24].copy_from_slice(&4usize.to_ne_bytes());
      assert_eq!(read_shared_string_slice(null_static.as_ptr()), None);

      // Arc with null inner pointer.
      let mut null_arc = [0u8; SHARED_STRING_SIZE];
      null_arc[0] = SharedString::ARC;
      null_arc[16..24].copy_from_slice(&4usize.to_ne_bytes());
      assert_eq!(read_shared_string_slice(null_arc.as_ptr()), None);

      // Oversized static length.
      let sample = "abcd";
      let mut huge_len = [0u8; SHARED_STRING_SIZE];
      huge_len[0] = SharedString::STATIC;
      huge_len[8..16].copy_from_slice(&(sample.as_ptr() as usize).to_ne_bytes());
      huge_len[16..24].copy_from_slice(&(MAX_FAMILY_LEN + 1).to_ne_bytes());
      assert_eq!(read_shared_string_slice(huge_len.as_ptr()), None);

      // Invalid UTF-8 inline bytes.
      let mut bad_utf8 = [0u8; SHARED_STRING_SIZE];
      bad_utf8[0] = 2;
      bad_utf8[1] = 0xFF;
      bad_utf8[2] = 0xFE;
      assert_eq!(read_shared_string_slice(bad_utf8.as_ptr()), None);
   }
}

#[test]
fn empty_font_faces_sync_attaches_zero_hooks() {
   let _guard = TestStateGuard::lock();
   let (base, paths) = temp_paths("empty");
   // ThemeEngine has no active theme loaded in unit test process.
   assert!(ThemeEngine::global().active_font_faces().is_empty());
   sync(&paths);
   assert_eq!(ORIG_WINDOW_RESOLVE_FONT.load(Ordering::Acquire), 0);
   assert_eq!(ORIG_TEXT_RESOLVE_FONT.load(Ordering::Acquire), 0);
   assert!(!ALIAS_ACTIVE.load(Ordering::Acquire));
   let _ = fs::remove_dir_all(&base);
}

#[test]
fn sync_with_empty_and_noop_rules_attaches_zero_hooks() {
   let _guard = TestStateGuard::lock();
   let (base, paths) = temp_paths("mf6");
   let fonts_dir = paths.themes_dir.join("fonts");
   fs::create_dir_all(&fonts_dir).unwrap();
   fs::write(fonts_dir.join("Figtree.ttf"), build_minimal_ttf("Figtree")).unwrap();

   let syms = Some(FontSyms {
      window_resolve_font: Some(0x1000),
      text_resolve_font:   Some(0x2000),
   });

   // (a) Empty rules attach zero hooks even when both symbols are present.
   let mut attach_calls = 0usize;
   sync_with(&paths, &[], syms, |_, _, _, _| {
      attach_calls += 1;
      true
   });
   assert_eq!(attach_calls, 0);
   assert!(!ALIAS_ACTIVE.load(Ordering::Acquire));
   assert!(!ATTACH_DEFERRED.load(Ordering::Acquire));

   // (b1) Non-empty local() rule that maps a family to itself yields empty
   // aliases.
   let self_local = [FontFaceRule {
      family: "Figtree".to_owned(),
      src:    FontFaceSrc::Local("Figtree".to_owned()),
      line:   1,
   }];
   sync_with(&paths, &self_local, syms, |_, _, _, _| {
      attach_calls += 1;
      true
   });
   assert_eq!(attach_calls, 0);
   assert!(!ALIAS_ACTIVE.load(Ordering::Acquire));

   // (b2) Non-empty file rules whose SFNT family matches verbatim or
   // ASCII-case-insensitively yield an empty alias map and zero hook attaches.
   let seen = Mutex::new(HashSet::new());
   for declared in ["Figtree", "figtree"] {
      let rules = [FontFaceRule {
         family: declared.to_owned(),
         src:    FontFaceSrc::File("fonts/Figtree.ttf".to_owned()),
         line:   1,
      }];
      sync_with_inner(
         &paths,
         &rules,
         syms,
         &seen,
         |_| Ok(true),
         false,
         true,
         |_, _, _, _| {
            attach_calls += 1;
            true
         },
      );
      assert_eq!(attach_calls, 0, "declared={declared}");
      assert!(!ALIAS_ACTIVE.load(Ordering::Acquire));
   }

   // Positive control: distinct declared family attaches both hooks.
   let remap_rules = [FontFaceRule {
      family: "gg sans".to_owned(),
      src:    FontFaceSrc::File("fonts/Figtree.ttf".to_owned()),
      line:   1,
   }];
   assert!(sync_with_inner(
      &paths,
      &remap_rules,
      syms,
      &seen,
      |_| Ok(true),
      false,
      true,
      |_, _, _, slot| {
         attach_calls += 1;
         slot.store(0xDEAD, Ordering::Release);
         true
      },
   ));
   assert_eq!(attach_calls, 2);
   assert!(ALIAS_ACTIVE.load(Ordering::Acquire));

   // Re-syncing identical rules with hooks already attached returns `false`.
   assert!(!sync_with_inner(
      &paths,
      &remap_rules,
      syms,
      &seen,
      |_| Ok(true),
      false,
      true,
      |_, _, _, _| {
         attach_calls += 1;
         true
      },
   ));
   assert_eq!(attach_calls, 2);

   // Clearing active rules returns `true`; clearing again returns `false`.
   assert!(sync_with(&paths, &[], syms, |_, _, _, _| true));
   assert!(!sync_with(&paths, &[], syms, |_, _, _, _| true));

   let _ = fs::remove_dir_all(&base);
}

#[test]
fn local_self_alias_trims_and_ignores_ascii_case() {
   let (base, paths) = temp_paths("local_self");
   let rules = vec![FontFaceRule {
      family: " figtree ".to_owned(),
      src:    FontFaceSrc::Local("Figtree".to_owned()),
      line:   1,
   }];
   let seen = Mutex::new(HashSet::new());
   let report = load::sync_rules(&paths, &rules, MAX_FONT_BYTES, &seen, |_| {
      panic!("local() must never invoke OS font registration");
   });
   assert!(report.aliases.is_empty());

   let override_rules = vec![
      FontFaceRule {
         family: "Figtree".to_owned(),
         src:    FontFaceSrc::Local("Other".to_owned()),
         line:   1,
      },
      FontFaceRule {
         family: " figtree ".to_owned(),
         src:    FontFaceSrc::Local("Figtree".to_owned()),
         line:   2,
      },
   ];
   let override_report = load::sync_rules(&paths, &override_rules, MAX_FONT_BYTES, &seen, |_| {
      panic!("local() must never invoke OS font registration");
   });
   assert!(override_report.aliases.is_empty());

   let _ = fs::remove_dir_all(&base);
}

#[test]
fn on_ui_thread_preserves_registered_and_dedup_health_counts() {
   let _guard = TestStateGuard::lock();
   let (base, paths) = temp_paths("ui_health");
   let fonts_dir = paths.themes_dir.join("fonts");
   fs::create_dir_all(&fonts_dir).unwrap();
   fs::write(fonts_dir.join("Figtree.ttf"), build_minimal_ttf("Figtree")).unwrap();

   let syms = Some(FontSyms {
      window_resolve_font: Some(0x1000),
      text_resolve_font:   Some(0x2000),
   });
   let rules = [FontFaceRule {
      family: "gg sans".to_owned(),
      src:    FontFaceSrc::File("fonts/Figtree.ttf".to_owned()),
      line:   1,
   }];
   let seen = Mutex::new(HashSet::new());

   assert!(sync_with_inner(
      &paths,
      &rules,
      syms,
      &seen,
      |_| Ok(true),
      true,
      true,
      |_, _, _, _| true,
   ));
   assert!(ATTACH_DEFERRED.load(Ordering::Acquire));

   assert!(on_ui_thread_with(syms, false, |_, _, _, slot| {
      slot.store(0xDEAD, Ordering::Release);
      true
   }));
   let detail = health::snapshot()
      .subsystems
      .get("theme_fonts")
      .expect("theme_fonts health")
      .detail
      .clone();
   assert!(
      detail.contains("registered=1 dedup=0 aliases=1 win=true text=true"),
      "unexpected health detail: {detail}"
   );
   assert!(!on_ui_thread_with(syms, false, |_, _, _, _| true));

   let _ = fs::remove_dir_all(&base);
}

#[test]
fn sync_with_defers_off_ui_thread_and_gates_intel_macos() {
   let _guard = TestStateGuard::lock();
   let (base, paths) = temp_paths("defer_intel");
   let fonts_dir = paths.themes_dir.join("fonts");
   fs::create_dir_all(&fonts_dir).unwrap();
   fs::write(fonts_dir.join("Figtree.ttf"), build_minimal_ttf("Figtree")).unwrap();

   let syms = Some(FontSyms {
      window_resolve_font: Some(0x1000),
      text_resolve_font:   Some(0x2000),
   });
   let rules = [FontFaceRule {
      family: "gg sans".to_owned(),
      src:    FontFaceSrc::File("fonts/Figtree.ttf".to_owned()),
      line:   1,
   }];

   // Off the UI thread: registers font file, defers inline hook attach.
   let seen = Mutex::new(HashSet::new());
   let mut reg_calls = 0usize;
   let mut attach_calls = 0usize;
   sync_with_inner(
      &paths,
      &rules,
      syms,
      &seen,
      |_| {
         reg_calls += 1;
         Ok(true)
      },
      true,
      true,
      |_, _, _, _| {
         attach_calls += 1;
         true
      },
   );
   assert_eq!(reg_calls, 1);
   assert_eq!(attach_calls, 0);
   assert!(ATTACH_DEFERRED.load(Ordering::Acquire));
   assert!(!ALIAS_ACTIVE.load(Ordering::Acquire));

   // Intel macOS gate: still registers font file, attaches zero hooks.
   let seen_intel = Mutex::new(HashSet::new());
   let mut intel_reg = 0usize;
   sync_with_inner(
      &paths,
      &rules,
      syms,
      &seen_intel,
      |_| {
         intel_reg += 1;
         Ok(true)
      },
      false,
      false,
      |_, _, _, _| {
         attach_calls += 1;
         true
      },
   );
   assert_eq!(intel_reg, 1);
   assert_eq!(attach_calls, 0);
   assert!(!ATTACH_DEFERRED.load(Ordering::Acquire));
   assert!(!ALIAS_ACTIVE.load(Ordering::Acquire));

   let _ = fs::remove_dir_all(&base);
}

#[test]
fn aligned_font_copy_is_8_byte_aligned() {
   use std::cell::RefCell;

   thread_local! {
      static SEEN_ALIGN: RefCell<Option<(usize, String)>> = const { RefCell::new(None) };
   }

   unsafe extern "C-unwind" fn capture_orig(_this: *mut c_void, font: *const u8) -> usize {
      let fam = unsafe { read_shared_string_slice(font) }
         .unwrap_or("")
         .to_owned();
      SEEN_ALIGN.with(|slot| *slot.borrow_mut() = Some((font as usize, fam)));
      7
   }

   let _guard = TestStateGuard::lock();
   assert_eq!(std::mem::align_of::<AlignedFont>(), 8);
   assert_eq!(std::mem::size_of::<AlignedFont>(), FONT_SIZE);

   ALIAS_MAP.write().unwrap().insert(
      "gg sans".to_owned(),
      InternedSharedString::try_new("Figtree").expect("interned"),
   );
   ALIAS_ACTIVE.store(true, Ordering::Release);

   // Force an intentionally unaligned caller input buffer.
   let mut unaligned = [0u8; FONT_SIZE + 8];
   let font = make_font_buf_inline("gg sans");
   let start = usize::from((unaligned.as_ptr() as usize).is_multiple_of(8));
   assert_ne!((unaligned.as_ptr() as usize + start) % 8, 0);
   unaligned[start..start + FONT_SIZE].copy_from_slice(&font);

   SEEN_ALIGN.with(|slot| *slot.borrow_mut() = None);
   let rc = unsafe {
      call_with_remap(
         capture_orig,
         std::ptr::null_mut(),
         unaligned.as_ptr().add(start),
      )
   };
   assert_eq!(rc, 7);
   let (ptr, fam) = SEEN_ALIGN
      .with(|slot| slot.borrow_mut().take())
      .expect("orig called");
   assert_eq!(ptr % 8, 0, "forwarded &Font pointer must be 8-byte aligned");
   assert_eq!(fam, "Figtree");
}

#[test]
fn resolve_font_depth_guard_prevents_ping_pong_chaining() {
   use std::cell::RefCell;

   thread_local! {
      static WINDOW_SEEN: RefCell<Option<String>> = const { RefCell::new(None) };
      static TEXT_SEEN: RefCell<Option<(String, bool)>> = const { RefCell::new(None) };
      static PANIC_IN_ORIG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
   }

   unsafe extern "C-unwind" fn fake_text_orig(_this: *mut c_void, font: *const u8) -> usize {
      let fam = unsafe { read_shared_string_slice(font) }
         .unwrap_or("")
         .to_owned();
      let depth = IN_RESOLVE_FONT.with(std::cell::Cell::get);
      TEXT_SEEN.with(|slot| *slot.borrow_mut() = Some((fam, depth)));
      22
   }

   unsafe extern "C-unwind" fn fake_window_orig(this: *mut c_void, font: *const u8) -> usize {
      if PANIC_IN_ORIG.with(std::cell::Cell::get) {
         panic!("simulated orig unwind");
      }
      let fam = unsafe { read_shared_string_slice(font) }
         .unwrap_or("")
         .to_owned();
      WINDOW_SEEN.with(|slot| *slot.borrow_mut() = Some(fam));
      // Simulate WindowTextSystem cache miss delegating to TextSystem.
      unsafe { text_resolve_font_detour(this, font) }
   }

   let _guard = TestStateGuard::lock();
   {
      let mut map = ALIAS_MAP.write().unwrap();
      map.insert(
         "a".to_owned(),
         InternedSharedString::try_new("b").expect("interned"),
      );
      map.insert(
         "b".to_owned(),
         InternedSharedString::try_new("c").expect("interned"),
      );
   }
   ORIG_WINDOW_RESOLVE_FONT.store(fake_window_orig as *const () as usize, Ordering::Release);
   ORIG_TEXT_RESOLVE_FONT.store(fake_text_orig as *const () as usize, Ordering::Release);
   ALIAS_ACTIVE.store(true, Ordering::Release);

   WINDOW_SEEN.with(|slot| *slot.borrow_mut() = None);
   TEXT_SEEN.with(|slot| *slot.borrow_mut() = None);
   PANIC_IN_ORIG.with(|flag| flag.set(false));

   let font_a = make_font_buf_inline("a");
   let rc = unsafe { window_resolve_font_detour(std::ptr::null_mut(), font_a.as_ptr()) };
   assert_eq!(rc, 22);
   assert_eq!(
      WINDOW_SEEN.with(|slot| slot.borrow_mut().take()),
      Some("b".to_owned())
   );
   assert_eq!(
      TEXT_SEEN.with(|slot| slot.borrow_mut().take()),
      Some(("b".to_owned(), true)),
      "nested text_resolve_font_detour must pass 'b' through without chaining to 'c'"
   );
   assert!(!IN_RESOLVE_FONT.with(std::cell::Cell::get));

   // Standalone text_resolve_font_detour still remaps 'b' -> 'c'.
   let font_b = make_font_buf_inline("b");
   let _ = unsafe { text_resolve_font_detour(std::ptr::null_mut(), font_b.as_ptr()) };
   assert_eq!(
      TEXT_SEEN.with(|slot| slot.borrow_mut().take()),
      Some(("c".to_owned(), true))
   );
   assert!(!IN_RESOLVE_FONT.with(std::cell::Cell::get));

   // Unwinding out of `orig` resets `IN_RESOLVE_FONT` via Drop.
   PANIC_IN_ORIG.with(|flag| flag.set(true));
   let unwound = catch_unwind(AssertUnwindSafe(|| unsafe {
      window_resolve_font_detour(std::ptr::null_mut(), font_a.as_ptr())
   }));
   assert!(unwound.is_err());
   assert!(!IN_RESOLVE_FONT.with(std::cell::Cell::get));
   PANIC_IN_ORIG.with(|flag| flag.set(false));
}

#[cfg(target_os = "macos")]
#[test]
fn coretext_rejects_invalid_buffer_cleanly() {
   let err = register::register_font_bytes(b"definitely-not-a-valid-font");
   assert!(
      err.is_err(),
      "expected CoreText rejection for invalid bytes"
   );
}
