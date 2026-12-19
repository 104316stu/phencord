#![forbid(unsafe_code)]
//! Pure-safe `@font-face` source parsing, local-only path validation, and
//! SFNT/TTC `name` table reader.

use std::collections::HashSet;

#[cfg(test)] mod tests;

/// Maximum accepted local font file size (64 MiB per spec).
pub const MAX_FONT_BYTES: usize = 64 * 1024 * 1024;
/// Maximum `@font-face` declarations collected per mode.
pub const MAX_FONT_FACES: usize = 16;

const MAX_TTC_FONTS: u32 = 64;
const MAX_SFNT_TABLES: u16 = 1024;
const MAX_NAME_RECORDS: u16 = 4096;
const MAX_NAME_RECORD_BYTES: usize = 1024;
const MAX_FAMILIES: usize = 128;

/// Validated `@font-face` `src` target (local-only; remote URLs are rejected).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontFaceSrc {
   Local(String),
   File(String),
}

/// One validated `@font-face` declaration collected from a stylesheet mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFaceRule {
   pub family: String,
   pub src:    FontFaceSrc,
   pub line:   usize,
}

/// Standard Apple MacRoman mapping for bytes `0x80..=0xFF`.
const MAC_ROMAN_HIGH: [char; 128] = [
   'Ä', 'Å', 'Ç', 'É', 'Ñ', 'Ö', 'Ü', 'á', 'à', 'â', 'ä', 'ã', 'å', 'ç', 'é', 'è', 'ê', 'ë', 'í',
   'ì', 'î', 'ï', 'ñ', 'ó', 'ò', 'ô', 'ö', 'õ', 'ú', 'ù', 'û', 'ü', '†', '°', '¢', '£', '§', '•',
   '¶', 'ß', '®', '©', '™', '´', '¨', '≠', 'Æ', 'Ø', '∞', '±', '≤', '≥', '¥', 'µ', '∂', '∑', '∏',
   'π', '∫', 'ª', 'º', 'Ω', 'æ', 'ø', '¿', '¡', '¬', '√', 'ƒ', '≈', '∆', '«', '»', '…', '\u{00A0}',
   'À', 'Ã', 'Õ', 'Œ', 'œ', '–', '—', '“', '”', '‘', '’', '÷', '◊', 'ÿ', 'Ÿ', '\u{2044}', '€', '‹',
   '›', 'ﬁ', 'ﬂ', '‡', '·', '‚', '„', '‰', 'Â', 'Ê', 'Á', 'Ë', 'È', 'Í', 'Î', 'Ï', 'Ì', 'Ó', 'Ô',
   '\u{F8FF}', 'Ò', 'Ú', 'Û', 'Ù', 'ı', 'ˆ', '˜', '¯', '˘', '˙', '˚', '¸', '˝', '˛', 'ˇ',
];

/// Validates a relative local font path inside the themes directory and
/// normalizes leading `./` segments.
pub fn validate_font_rel_path(raw: &str) -> Result<String, &'static str> {
   let s = raw.trim();
   if s.is_empty() {
      return Err("font path is empty");
   }
   if s.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7F) {
      return Err("font path contains NUL or ASCII control character");
   }

   let lower = s.to_ascii_lowercase();
   if lower.starts_with("http://") || lower.starts_with("https://") {
      return Err("remote http/https font URLs are not allowed");
   }
   if lower.starts_with("data:") {
      return Err("data: font URIs are not allowed");
   }
   if lower.starts_with("file://") {
      return Err("file:// font URIs are not allowed");
   }
   if lower.contains("://") || lower.starts_with("blob:") || lower.starts_with("javascript:") {
      return Err("URI schemes are not allowed in font paths");
   }
   if s.starts_with("//") {
      return Err("protocol-relative font URLs are not allowed");
   }
   if s.starts_with('/') {
      return Err("absolute font paths are not allowed");
   }
   if s.contains('\\') {
      return Err("backslashes are not allowed in font paths");
   }

   let bytes = s.as_bytes();
   if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
      return Err("Windows drive prefixes are not allowed in font paths");
   }
   if s.contains(':') {
      return Err("colons are not allowed in font paths");
   }

   let mut cur = s;
   while let Some(rest) = cur.strip_prefix("./") {
      cur = rest;
   }
   if cur.is_empty() || cur.ends_with('/') {
      return Err("font path must point to a file");
   }

   let mut normalized = Vec::new();
   for seg in cur.split('/') {
      if seg.is_empty() {
         return Err("font path contains empty segment");
      }
      if seg == ".." {
         return Err("parent traversal '..' is not allowed in font paths");
      }
      if seg != "." {
         normalized.push(seg);
      }
   }
   if normalized.is_empty() {
      return Err("font path must point to a file");
   }
   Ok(normalized.join("/"))
}

/// Parses an `@font-face` `font-family` value preserving original casing.
pub(crate) fn parse_font_face_family(raw: &str) -> Result<String, &'static str> {
   let trimmed = raw.trim();
   if trimmed.is_empty() {
      return Err("empty font-family");
   }
   let unquoted = strip_matching_quotes(trimmed)?;
   let cleaned = unquoted.trim();
   if cleaned.is_empty() {
      return Err("empty font-family");
   }
   if cleaned.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7F) {
      return Err("font-family contains NUL or ASCII control character");
   }
   Ok(cleaned.to_owned())
}

/// Parses a single `@font-face` `src` descriptor (`local(...)` or
/// `url(...) [format(...)]`), enforcing [`validate_font_rel_path`] on file
/// sources.
pub fn parse_font_face_src(val: &str) -> Result<FontFaceSrc, &'static str> {
   let trimmed = val.trim();
   if trimmed.is_empty() {
      return Err("empty @font-face src");
   }
   if trimmed.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7F) {
      return Err("@font-face src contains NUL or ASCII control character");
   }

   if let Some(after_fn) = strip_ascii_prefix(trimmed, "local(") {
      let (inner, rest) = take_paren_arg(after_fn)?;
      if !rest.trim().is_empty() {
         return Err("unexpected trailing tokens after local(...)");
      }
      let name = strip_matching_quotes(inner.trim())?.trim();
      if name.is_empty() {
         return Err("empty local() font name");
      }
      return Ok(FontFaceSrc::Local(name.to_owned()));
   }

   if let Some(after_fn) = strip_ascii_prefix(trimmed, "url(") {
      let (inner, rest) = take_paren_arg(after_fn)?;
      let raw_target = strip_matching_quotes(inner.trim())?;
      let rel = validate_font_rel_path(raw_target)?;

      let tail = rest.trim();
      if !tail.is_empty() {
         let Some(after_fmt) = strip_ascii_prefix(tail, "format(") else {
            return Err("unexpected trailing tokens after url(...)");
         };
         let (fmt_inner, fmt_rest) = take_paren_arg(after_fmt)?;
         if !fmt_rest.trim().is_empty() {
            return Err("unexpected trailing tokens after format(...)");
         }
         let fmt_name = strip_matching_quotes(fmt_inner.trim())?.trim();
         if fmt_name.is_empty() {
            return Err("empty format() hint in @font-face src");
         }
      }
      return Ok(FontFaceSrc::File(rel));
   }

   Err("@font-face src must be local(...) or url(...)")
}

fn strip_ascii_prefix<'a>(s: &'a str, prefix_lower: &str) -> Option<&'a str> {
   let head = s.get(..prefix_lower.len())?;
   head
      .eq_ignore_ascii_case(prefix_lower)
      .then_some(&s[prefix_lower.len()..])
}

fn take_paren_arg(after_open: &str) -> Result<(&str, &str), &'static str> {
   let bytes = after_open.as_bytes();
   let mut quote: Option<u8> = None;
   let mut i = 0usize;
   while i < bytes.len() {
      let b = bytes[i];
      match quote {
         Some(q) => {
            if b == q {
               quote = None;
            }
         },
         None => {
            if b == b'"' || b == b'\'' {
               quote = Some(b);
            } else if b == b')' {
               return Ok((&after_open[..i], &after_open[i + 1..]));
            }
         },
      }
      i += 1;
   }
   Err("unclosed '(' or quote in @font-face src")
}

fn strip_matching_quotes(s: &str) -> Result<&str, &'static str> {
   let bytes = s.as_bytes();
   if bytes.is_empty() {
      return Ok(s);
   }
   let first = bytes[0];
   if first == b'"' || first == b'\'' {
      if bytes.len() < 2 || bytes[bytes.len() - 1] != first {
         return Err("mismatched or unclosed quote");
      }
      let inner = &s[1..s.len() - 1];
      if inner.as_bytes().contains(&first) {
         return Err("unexpected quote inside quoted value");
      }
      return Ok(inner);
   }
   if bytes.contains(&b'"') || bytes.contains(&b'\'') {
      return Err("unexpected quote in unquoted value");
   }
   Ok(s)
}

#[derive(Default)]
struct FamilyCollector {
   preferred:     Vec<String>,
   preferred_set: HashSet<String>,
   fallback:      Vec<String>,
   fallback_set:  HashSet<String>,
}

impl FamilyCollector {
   fn preferred_full(&self) -> bool {
      self.preferred_set.len() >= MAX_FAMILIES
   }

   fn is_category_full(&self, name_id: u16) -> bool {
      if name_id == 16 {
         self.preferred_full()
      } else {
         self.preferred_full() || self.fallback_set.len() >= MAX_FAMILIES
      }
   }

   fn push(&mut self, name_id: u16, name: &str) {
      if name_id == 16 {
         if self.preferred_set.len() < MAX_FAMILIES && !self.preferred_set.contains(name) {
            self.preferred_set.insert(name.to_owned());
            self.preferred.push(name.to_owned());
         }
      } else if self.fallback_set.len() < MAX_FAMILIES
         && !self.preferred_set.contains(name)
         && !self.fallback_set.contains(name)
      {
         self.fallback_set.insert(name.to_owned());
         self.fallback.push(name.to_owned());
      }
   }

   fn into_vec(self) -> Vec<String> {
      let mut out = self.preferred;
      let remaining = MAX_FAMILIES.saturating_sub(out.len());
      if remaining > 0 {
         out.extend(
            self
               .fallback
               .into_iter()
               .filter(|name| !self.preferred_set.contains(name))
               .take(remaining),
         );
      }
      out
   }
}

/// Extracts deduplicated font family names (preferring nameID 16 Typographic
/// Family, then nameID 1 Font Family) from TTF, OTF, or TTC bytes.
///
/// Explicitly rejects WOFF, WOFF2, and unknown headers. Uses checked arithmetic
/// and slice bounds checks everywhere so crafted inputs never panic.
pub fn extract_sfnt_families(bytes: &[u8]) -> Result<Vec<String>, &'static str> {
   if bytes.len() > MAX_FONT_BYTES {
      return Err("font file exceeds 64 MiB limit");
   }
   let magic = bytes
      .get(0..4)
      .ok_or("font data is truncated (missing header)")?;

   if magic == b"wOFF" {
      return Err("WOFF fonts are not supported; convert to TTF, OTF, or TTC");
   }
   if magic == b"wOF2" {
      return Err("WOFF2 fonts are not supported; convert to TTF, OTF, or TTC");
   }

   let mut families = FamilyCollector::default();

   if magic == b"ttcf" {
      let major = read_u16_be(bytes, 4).ok_or("TTC header is truncated")?;
      if major != 1 && major != 2 {
         return Err("unsupported TTC header version");
      }
      let num_fonts = read_u32_be(bytes, 8).ok_or("TTC header is truncated")?;
      if num_fonts == 0 {
         return Err("TTC collection contains no fonts");
      }
      if num_fonts > MAX_TTC_FONTS {
         return Err("TTC collection exceeds 64 subfont limit");
      }
      let mut seen_offsets = HashSet::new();
      for i in 0..num_fonts {
         if families.preferred_full() {
            break;
         }
         let entry_off = (i as usize)
            .checked_mul(4)
            .and_then(|n| 12usize.checked_add(n))
            .ok_or("TTC offset table overflow")?;
         let sfnt_off = read_u32_be(bytes, entry_off).ok_or("TTC offset table is truncated")?;
         let sfnt_off = usize::try_from(sfnt_off).map_err(|_| "TTC subfont offset overflow")?;
         if !seen_offsets.insert(sfnt_off) {
            continue;
         }
         read_sfnt_families(bytes, sfnt_off, &mut families)?;
      }
   } else if is_sfnt_magic(magic) {
      read_sfnt_families(bytes, 0, &mut families)?;
   } else {
      return Err("unrecognized font header (expected TTF, OTF, or TTC)");
   }

   let out = families.into_vec();
   if out.is_empty() {
      return Err("font contains no supported family names");
   }
   Ok(out)
}

fn is_sfnt_magic(magic: &[u8]) -> bool {
   matches!(magic, [0, 1, 0, 0] | b"true" | b"OTTO")
}

fn read_sfnt_families(
   bytes: &[u8],
   sfnt_off: usize,
   families: &mut FamilyCollector,
) -> Result<(), &'static str> {
   let magic_end = sfnt_off
      .checked_add(4)
      .ok_or("SFNT header offset overflow")?;
   let magic = bytes
      .get(sfnt_off..magic_end)
      .ok_or("SFNT header out of bounds")?;
   if !is_sfnt_magic(magic) {
      return Err("invalid SFNT subfont magic");
   }

   let num_tables_off = sfnt_off
      .checked_add(4)
      .ok_or("SFNT header offset overflow")?;
   let num_tables = read_u16_be(bytes, num_tables_off).ok_or("SFNT header is truncated")?;
   if num_tables > MAX_SFNT_TABLES {
      return Err("SFNT table count exceeds limit");
   }
   let dir_start = sfnt_off
      .checked_add(12)
      .ok_or("SFNT directory offset overflow")?;
   let dir_len = (num_tables as usize)
      .checked_mul(16)
      .ok_or("SFNT directory size overflow")?;
   let dir_end = dir_start
      .checked_add(dir_len)
      .ok_or("SFNT directory end overflow")?;
   if dir_end > bytes.len() {
      return Err("SFNT table directory is truncated");
   }

   let mut name_table_range = None;
   for idx in 0..(num_tables as usize) {
      let rec_off = idx
         .checked_mul(16)
         .and_then(|n| dir_start.checked_add(n))
         .ok_or("SFNT table record overflow")?;
      let tag = bytes
         .get(rec_off..rec_off + 4)
         .ok_or("SFNT table record out of bounds")?;
      if tag == b"name" {
         let off = read_u32_be(bytes, rec_off + 8).ok_or("SFNT name record truncated")?;
         let len = read_u32_be(bytes, rec_off + 12).ok_or("SFNT name record truncated")?;
         let start = usize::try_from(off).map_err(|_| "SFNT name table offset overflow")?;
         let size = usize::try_from(len).map_err(|_| "SFNT name table length overflow")?;
         let end = start
            .checked_add(size)
            .ok_or("SFNT name table end overflow")?;
         name_table_range = Some((start, end));
         break;
      }
   }

   let (start, end) = name_table_range.ok_or("SFNT font is missing a 'name' table")?;
   let table = bytes
      .get(start..end)
      .ok_or("SFNT 'name' table is out of bounds")?;
   parse_name_table(table, families)
}

fn parse_name_table(table: &[u8], families: &mut FamilyCollector) -> Result<(), &'static str> {
   let format = read_u16_be(table, 0).ok_or("SFNT 'name' table header is truncated")?;
   if format != 0 && format != 1 {
      return Err("unsupported SFNT 'name' table format");
   }
   let count = read_u16_be(table, 2).ok_or("SFNT 'name' table header is truncated")?;
   if count > MAX_NAME_RECORDS {
      return Err("SFNT 'name' table record count exceeds limit");
   }
   let storage_off = read_u16_be(table, 4).ok_or("SFNT 'name' table header is truncated")? as usize;
   let storage = table
      .get(storage_off..)
      .ok_or("SFNT 'name' string storage is out of bounds")?;

   let recs_len = (count as usize)
      .checked_mul(12)
      .ok_or("SFNT 'name' records size overflow")?;
   let recs_end = 6usize
      .checked_add(recs_len)
      .ok_or("SFNT 'name' records end overflow")?;
   if recs_end > table.len() {
      return Err("SFNT 'name' records are truncated");
   }

   for idx in 0..(count as usize) {
      if families.preferred_full() {
         break;
      }
      let rec_off = idx
         .checked_mul(12)
         .and_then(|n| 6usize.checked_add(n))
         .ok_or("SFNT 'name' record offset overflow")?;
      let platform = read_u16_be(table, rec_off).ok_or("SFNT 'name' record truncated")?;
      let encoding = read_u16_be(table, rec_off + 2).ok_or("SFNT 'name' record truncated")?;
      let name_id = read_u16_be(table, rec_off + 6).ok_or("SFNT 'name' record truncated")?;
      let str_len = read_u16_be(table, rec_off + 8).ok_or("SFNT 'name' record truncated")? as usize;
      let str_off =
         read_u16_be(table, rec_off + 10).ok_or("SFNT 'name' record truncated")? as usize;

      let str_end = str_off
         .checked_add(str_len)
         .ok_or("SFNT 'name' string offset overflow")?;
      let raw = storage
         .get(str_off..str_end)
         .ok_or("SFNT 'name' string is out of bounds")?;

      if name_id != 1 && name_id != 16 {
         continue;
      }
      if str_len > MAX_NAME_RECORD_BYTES || families.is_category_full(name_id) {
         continue;
      }

      let decoded = match (platform, encoding) {
         (0, _) | (3, 1 | 10) => decode_utf16_be(raw)?,
         (1, 0) => decode_mac_roman(raw),
         _ => continue,
      };
      let cleaned = decoded.trim_matches(|c: char| c == '\0' || c.is_whitespace());
      if cleaned.is_empty() {
         continue;
      }
      families.push(name_id, cleaned);
   }
   Ok(())
}

fn decode_utf16_be(raw: &[u8]) -> Result<String, &'static str> {
   if !raw.len().is_multiple_of(2) {
      return Err("malformed odd-length UTF-16BE string in SFNT 'name' table");
   }
   let units = raw
      .as_chunks::<2>()
      .0
      .iter()
      .map(|&pair| u16::from_be_bytes(pair));
   Ok(char::decode_utf16(units)
      .map(|res| res.unwrap_or('\u{FFFD}'))
      .collect())
}

fn decode_mac_roman(raw: &[u8]) -> String {
   raw.iter()
      .map(|&b| {
         if b < 0x80 {
            b as char
         } else {
            MAC_ROMAN_HIGH[(b - 0x80) as usize]
         }
      })
      .collect()
}

fn read_u16_be(bytes: &[u8], off: usize) -> Option<u16> {
   let end = off.checked_add(2)?;
   let slice = bytes.get(off..end)?;
   Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32_be(bytes: &[u8], off: usize) -> Option<u32> {
   let end = off.checked_add(4)?;
   let slice = bytes.get(off..end)?;
   Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
