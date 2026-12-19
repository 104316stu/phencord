#![forbid(unsafe_code)]

use super::*;

struct NameRec<'a> {
   platform: u16,
   encoding: u16,
   language: u16,
   name_id:  u16,
   bytes:    &'a [u8],
}

fn utf16_be(s: &str) -> Vec<u8> {
   s.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

fn build_name_table(records: &[NameRec<'_>]) -> Vec<u8> {
   let storage_off = 6usize + records.len() * 12;
   let mut out = Vec::new();
   out.extend_from_slice(&0u16.to_be_bytes()); // format 0
   out.extend_from_slice(&(records.len() as u16).to_be_bytes());
   out.extend_from_slice(&(storage_off as u16).to_be_bytes());

   let mut strings = Vec::new();
   for rec in records {
      let off = strings.len() as u16;
      strings.extend_from_slice(rec.bytes);
      out.extend_from_slice(&rec.platform.to_be_bytes());
      out.extend_from_slice(&rec.encoding.to_be_bytes());
      out.extend_from_slice(&rec.language.to_be_bytes());
      out.extend_from_slice(&rec.name_id.to_be_bytes());
      out.extend_from_slice(&(rec.bytes.len() as u16).to_be_bytes());
      out.extend_from_slice(&off.to_be_bytes());
   }
   out.extend_from_slice(&strings);
   out
}

fn build_sfnt_with_offset(magic: &[u8; 4], name_table: &[u8], file_off: usize) -> Vec<u8> {
   let mut out = Vec::new();
   out.extend_from_slice(magic);
   out.extend_from_slice(&1u16.to_be_bytes()); // numTables
   out.extend_from_slice(&16u16.to_be_bytes()); // searchRange
   out.extend_from_slice(&0u16.to_be_bytes()); // entrySelector
   out.extend_from_slice(&0u16.to_be_bytes()); // rangeShift

   let table_abs_off = file_off + out.len() + 16;
   out.extend_from_slice(b"name");
   out.extend_from_slice(&0u32.to_be_bytes()); // checkSum
   out.extend_from_slice(&(table_abs_off as u32).to_be_bytes());
   out.extend_from_slice(&(name_table.len() as u32).to_be_bytes());
   out.extend_from_slice(name_table);
   out
}

fn build_sfnt(magic: &[u8; 4], name_table: &[u8]) -> Vec<u8> {
   build_sfnt_with_offset(magic, name_table, 0)
}

fn build_ttc(fonts: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
   let header_len = 12 + fonts.len() * 4;
   let mut out = Vec::new();
   out.extend_from_slice(b"ttcf");
   out.extend_from_slice(&1u16.to_be_bytes()); // majorVersion
   out.extend_from_slice(&0u16.to_be_bytes()); // minorVersion
   out.extend_from_slice(&(fonts.len() as u32).to_be_bytes());

   let mut bodies = Vec::new();
   for (magic, name_table) in fonts {
      let off = header_len + bodies.len();
      out.extend_from_slice(&(off as u32).to_be_bytes());
      bodies.extend_from_slice(&build_sfnt_with_offset(magic, name_table, off));
   }
   out.extend_from_slice(&bodies);
   out
}

#[test]
fn validates_local_relative_font_paths_and_rejects_unsafe_forms() {
   assert_eq!(
      validate_font_rel_path("fonts/Figtree.ttf").unwrap(),
      "fonts/Figtree.ttf"
   );
   assert_eq!(
      validate_font_rel_path("./fonts/Figtree.ttf").unwrap(),
      "fonts/Figtree.ttf"
   );
   assert_eq!(
      validate_font_rel_path("././fonts/sub/./Figtree.otf").unwrap(),
      "fonts/sub/Figtree.otf"
   );
   assert_eq!(
      validate_font_rel_path("fonts/foo..bar.ttf").unwrap(),
      "fonts/foo..bar.ttf"
   );
   assert_eq!(
      validate_font_rel_path("Figtree.ttf").unwrap(),
      "Figtree.ttf"
   );

   let rejected = [
      "",
      "   ",
      ".",
      "./",
      "fonts/",
      "https://example.com/font.ttf",
      "http://example.com/font.ttf",
      "HTTPS://example.com/font.ttf",
      "data:font/ttf;base64,AAAA",
      "DATA:font/otf;base64,BBBB",
      "file:///etc/fonts/a.ttf",
      "ftp://example.com/a.ttf",
      "blob:https://example.com/id",
      "//cdn.example.com/font.ttf",
      "/abs/font.ttf",
      "C:\\font.ttf",
      "c:font.ttf",
      "fonts\\font.ttf",
      "..",
      "../escape.ttf",
      "fonts/../../escape.ttf",
      "fonts/a\0b.ttf",
      "fonts/a\nb.ttf",
      "fonts/a\x7fb.ttf",
      "fonts//a.ttf",
      "fonts/a.ttf:stream",
   ];
   for raw in rejected {
      assert!(
         validate_font_rel_path(raw).is_err(),
         "expected rejection for '{raw}'"
      );
   }
}

#[test]
fn parses_font_face_src_local_and_file_with_optional_format() {
   assert_eq!(
      parse_font_face_src(r#"local("Figtree")"#).unwrap(),
      FontFaceSrc::Local("Figtree".to_owned())
   );
   assert_eq!(
      parse_font_face_src("local('DM Sans')").unwrap(),
      FontFaceSrc::Local("DM Sans".to_owned())
   );
   assert_eq!(
      parse_font_face_src("LOCAL(Inter)").unwrap(),
      FontFaceSrc::Local("Inter".to_owned())
   );
   assert_eq!(
      parse_font_face_src(r#"local("Font (Pro)")"#).unwrap(),
      FontFaceSrc::Local("Font (Pro)".to_owned())
   );
   assert_eq!(
      parse_font_face_src(r#"url("./fonts/Figtree.ttf") format("truetype")"#).unwrap(),
      FontFaceSrc::File("fonts/Figtree.ttf".to_owned())
   );
   assert_eq!(
      parse_font_face_src("URL('fonts/Figtree.otf') format('opentype')").unwrap(),
      FontFaceSrc::File("fonts/Figtree.otf".to_owned())
   );
   assert_eq!(
      parse_font_face_src("url(fonts/Plain.ttf)").unwrap(),
      FontFaceSrc::File("fonts/Plain.ttf".to_owned())
   );

   let invalid = [
      "",
      r#"local("")"#,
      r#"local("Figtree')"#,
      r#"local("A"), url("b.ttf")"#,
      r#"url("https://example.com/a.ttf")"#,
      r#"url("data:font/ttf;base64,AAA")"#,
      r#"url("file:///tmp/a.ttf")"#,
      r#"url("../escape.ttf")"#,
      r#"url("/abs/font.ttf")"#,
      r#"url("C:\font.ttf")"#,
      r#"url("a.ttf") format()"#,
      r#"url("a.ttf") format("truetype") extra"#,
      r#"url("a.ttf") junk"#,
      "invalid-src",
   ];
   for raw in invalid {
      assert!(
         parse_font_face_src(raw).is_err(),
         "expected parse_font_face_src error for '{raw}'"
      );
   }
}

#[test]
fn extracts_families_from_ttf_otf_and_ttc_with_dedup_and_encodings() {
   // TTF with UTF-16BE platform 3 enc 1, preferring nameID 16 over nameID 1.
   let n_id1 = utf16_be("Inter SemiBold");
   let n_id16 = utf16_be("Inter");
   let n_id1_dup = utf16_be("Inter");
   let ttf_name = build_name_table(&[
      NameRec {
         platform: 3,
         encoding: 1,
         language: 0x0409,
         name_id:  1,
         bytes:    &n_id1,
      },
      NameRec {
         platform: 3,
         encoding: 1,
         language: 0x0409,
         name_id:  16,
         bytes:    &n_id16,
      },
      NameRec {
         platform: 0,
         encoding: 3,
         language: 0,
         name_id:  1,
         bytes:    &n_id1_dup,
      },
   ]);
   let ttf = build_sfnt(&[0, 1, 0, 0], &ttf_name);
   assert_eq!(extract_sfnt_families(&ttf).unwrap(), vec![
      "Inter".to_owned(),
      "Inter SemiBold".to_owned()
   ]);

   // Apple `true` TTF with MacRoman encoding (0x8E => 'é').
   let mac_name = build_name_table(&[NameRec {
      platform: 1,
      encoding: 0,
      language: 0,
      name_id:  1,
      bytes:    b"Caf\x8e Sans",
   }]);
   let mac_ttf = build_sfnt(b"true", &mac_name);
   assert_eq!(extract_sfnt_families(&mac_ttf).unwrap(), vec![
      "Café Sans".to_owned()
   ]);

   // OTF (`OTTO`) with platform 3 encoding 10 (UTF-16BE full Unicode).
   let otf_fam = utf16_be("Figtree");
   let otf_name = build_name_table(&[NameRec {
      platform: 3,
      encoding: 10,
      language: 0x0409,
      name_id:  1,
      bytes:    &otf_fam,
   }]);
   let otf = build_sfnt(b"OTTO", &otf_name);
   assert_eq!(extract_sfnt_families(&otf).unwrap(), vec![
      "Figtree".to_owned()
   ]);

   // TTC containing both TTF and OTF subfonts (deduplicated preserving order).
   let ttc = build_ttc(&[(&[0, 1, 0, 0], &ttf_name), (b"OTTO", &otf_name)]);
   assert_eq!(extract_sfnt_families(&ttc).unwrap(), vec![
      "Inter".to_owned(),
      "Inter SemiBold".to_owned(),
      "Figtree".to_owned()
   ]);
}

#[test]
fn rejects_woff_woff2_truncated_and_crafted_sfnt_inputs() {
   let woff = b"wOFF\x00\x01\x00\x00\x00\x00\x00\x00";
   assert!(extract_sfnt_families(woff).unwrap_err().contains("WOFF"));

   let woff2 = b"wOF2\x00\x01\x00\x00\x00\x00\x00\x00";
   assert!(extract_sfnt_families(woff2).unwrap_err().contains("WOFF2"));

   assert!(extract_sfnt_families(&[]).is_err());
   assert!(extract_sfnt_families(b"AB").is_err());
   assert!(extract_sfnt_families(b"PK\x03\x04\x00\x00\x00\x00").is_err());
   assert!(extract_sfnt_families(&[0, 1, 0, 0]).is_err());

   // TTC with 0 and 65 (> MAX_TTC_FONTS) subfonts.
   let mut ttc_zero = Vec::new();
   ttc_zero.extend_from_slice(b"ttcf");
   ttc_zero.extend_from_slice(&1u16.to_be_bytes());
   ttc_zero.extend_from_slice(&0u16.to_be_bytes());
   ttc_zero.extend_from_slice(&0u32.to_be_bytes());
   assert!(extract_sfnt_families(&ttc_zero).is_err());

   let mut ttc_many = Vec::new();
   ttc_many.extend_from_slice(b"ttcf");
   ttc_many.extend_from_slice(&1u16.to_be_bytes());
   ttc_many.extend_from_slice(&0u16.to_be_bytes());
   ttc_many.extend_from_slice(&65u32.to_be_bytes());
   assert!(extract_sfnt_families(&ttc_many).is_err());

   // Out-of-bounds `name` table offset in SFNT directory.
   let mut oob_dir = vec![0, 1, 0, 0, 0, 1, 0, 16, 0, 0, 0, 0];
   oob_dir.extend_from_slice(b"name");
   oob_dir.extend_from_slice(&0u32.to_be_bytes());
   oob_dir.extend_from_slice(&9999u32.to_be_bytes());
   oob_dir.extend_from_slice(&16u32.to_be_bytes());
   assert!(extract_sfnt_families(&oob_dir).is_err());

   // Out-of-bounds `name` record string offset.
   let mut bad_rec = Vec::new();
   bad_rec.extend_from_slice(&0u16.to_be_bytes());
   bad_rec.extend_from_slice(&1u16.to_be_bytes());
   bad_rec.extend_from_slice(&18u16.to_be_bytes()); // storage_off
   bad_rec.extend_from_slice(&3u16.to_be_bytes()); // platform
   bad_rec.extend_from_slice(&1u16.to_be_bytes()); // encoding
   bad_rec.extend_from_slice(&0x0409u16.to_be_bytes());
   bad_rec.extend_from_slice(&1u16.to_be_bytes()); // name_id
   bad_rec.extend_from_slice(&100u16.to_be_bytes()); // len past end
   bad_rec.extend_from_slice(&0u16.to_be_bytes()); // off
   let oob_str = build_sfnt(&[0, 1, 0, 0], &bad_rec);
   assert!(extract_sfnt_families(&oob_str).is_err());

   // Odd-length UTF-16BE string.
   let odd_utf16 = build_name_table(&[NameRec {
      platform: 3,
      encoding: 1,
      language: 0x0409,
      name_id:  1,
      bytes:    &[0x00, 0x41, 0x00],
   }]);
   let odd_ttf = build_sfnt(&[0, 1, 0, 0], &odd_utf16);
   assert!(extract_sfnt_families(&odd_ttf).is_err());

   // Missing `name` table.
   let mut no_name = vec![0, 1, 0, 0, 0, 1, 0, 16, 0, 0, 0, 0];
   no_name.extend_from_slice(b"head");
   no_name.extend_from_slice(&[0u8; 12]);
   assert!(extract_sfnt_families(&no_name).is_err());

   // Overflowing `name` table offset + len.
   let mut ovf = vec![0, 1, 0, 0, 0, 1, 0, 16, 0, 0, 0, 0];
   ovf.extend_from_slice(b"name");
   ovf.extend_from_slice(&0u32.to_be_bytes());
   ovf.extend_from_slice(&u32::MAX.to_be_bytes());
   ovf.extend_from_slice(&10u32.to_be_bytes());
   assert!(extract_sfnt_families(&ovf).is_err());
}

fn build_ttc_duplicate_offsets(subfont_count: u32, name_table: &[u8]) -> Vec<u8> {
   let sfnt_off = 12usize + (subfont_count as usize) * 4;
   let mut out = Vec::new();
   out.extend_from_slice(b"ttcf");
   out.extend_from_slice(&1u16.to_be_bytes());
   out.extend_from_slice(&0u16.to_be_bytes());
   out.extend_from_slice(&subfont_count.to_be_bytes());
   for _ in 0..subfont_count {
      out.extend_from_slice(&(sfnt_off as u32).to_be_bytes());
   }
   out.extend_from_slice(&build_sfnt_with_offset(&[0, 1, 0, 0], name_table, sfnt_off));
   out
}

#[test]
fn bounds_crafted_ttc_duplicate_offsets_and_overlapping_name_records() {
   use std::time::Instant;

   // Bomb 1: 64 duplicate TTC offsets pointing to 4096 MacRoman nameID=16
   // records all referencing the same 65535-byte slice filled with 0xDB ('€').
   let count = MAX_NAME_RECORDS as usize;
   let storage_off = 6usize + count * 12;
   let mut oversized_table = Vec::with_capacity(storage_off + 65535);
   oversized_table.extend_from_slice(&0u16.to_be_bytes());
   oversized_table.extend_from_slice(&MAX_NAME_RECORDS.to_be_bytes());
   oversized_table.extend_from_slice(&(storage_off as u16).to_be_bytes());
   for _ in 0..count {
      oversized_table.extend_from_slice(&1u16.to_be_bytes()); // Mac
      oversized_table.extend_from_slice(&0u16.to_be_bytes()); // MacRoman
      oversized_table.extend_from_slice(&0u16.to_be_bytes()); // language
      oversized_table.extend_from_slice(&16u16.to_be_bytes()); // nameID 16
      oversized_table.extend_from_slice(&65535u16.to_be_bytes()); // str_len
      oversized_table.extend_from_slice(&0u16.to_be_bytes()); // str_off
   }
   oversized_table.resize(storage_off + 65535, 0xDB);
   let bomb_ttc = build_ttc_duplicate_offsets(MAX_TTC_FONTS, &oversized_table);

   let t0 = Instant::now();
   let err = extract_sfnt_families(&bomb_ttc).expect_err("all records exceed cap");
   assert!(err.contains("no supported family names"), "{err}");
   assert!(
      t0.elapsed().as_millis() < 2000,
      "oversized TTC bomb took too long: {:?}",
      t0.elapsed()
   );

   // Bomb 2: 64 duplicate TTC offsets with 4096 distinct sliding-window
   // MacRoman records at MAX_NAME_RECORD_BYTES, capped at MAX_FAMILIES.
   let storage_len = count + MAX_NAME_RECORD_BYTES;
   let mut sliding_table = Vec::with_capacity(storage_off + storage_len);
   sliding_table.extend_from_slice(&0u16.to_be_bytes());
   sliding_table.extend_from_slice(&MAX_NAME_RECORDS.to_be_bytes());
   sliding_table.extend_from_slice(&(storage_off as u16).to_be_bytes());
   for idx in 0..count {
      sliding_table.extend_from_slice(&1u16.to_be_bytes());
      sliding_table.extend_from_slice(&0u16.to_be_bytes());
      sliding_table.extend_from_slice(&0u16.to_be_bytes());
      sliding_table.extend_from_slice(&16u16.to_be_bytes());
      sliding_table.extend_from_slice(&(MAX_NAME_RECORD_BYTES as u16).to_be_bytes());
      sliding_table.extend_from_slice(&(idx as u16).to_be_bytes());
   }
   let mut lcg = 0x1234_5678u32;
   for _ in 0..storage_len {
      lcg = lcg.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
      sliding_table.push(b'A' + ((lcg >> 24) % 26) as u8);
   }
   let sliding_ttc = build_ttc_duplicate_offsets(MAX_TTC_FONTS, &sliding_table);

   let t1 = Instant::now();
   let fams = extract_sfnt_families(&sliding_ttc).expect("bounded families");
   assert!(
      t1.elapsed().as_millis() < 2000,
      "sliding-window TTC bomb took too long: {:?}",
      t1.elapsed()
   );
   assert_eq!(fams.len(), MAX_FAMILIES);
   assert!(fams.iter().all(|f| f.len() == MAX_NAME_RECORD_BYTES));

   // Valid family is preserved even when paired with an oversized record.
   let oversized = vec![0x41u8; MAX_NAME_RECORD_BYTES + 1];
   let mixed_name = build_name_table(&[
      NameRec {
         platform: 1,
         encoding: 0,
         language: 0,
         name_id:  16,
         bytes:    &oversized,
      },
      NameRec {
         platform: 1,
         encoding: 0,
         language: 0,
         name_id:  1,
         bytes:    b"SafeFont",
      },
   ]);
   let mixed_ttc = build_ttc_duplicate_offsets(4, &mixed_name);
   assert_eq!(extract_sfnt_families(&mixed_ttc).unwrap(), vec![
      "SafeFont".to_owned()
   ]);
}
