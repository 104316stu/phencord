//! Pure-safe deterministic/host-time filename anonymisation helpers (no `RandomState`/`SystemTime`).

use phencord_sdk::{FilenameAnonymiseMode, UploadFilenamePolicy};

/// Maximum UTF-8 byte length matching host `security_v2_ops::MAX_UPLOAD_FILENAME_BYTES`.
pub const MAX_UPLOAD_FILENAME_BYTES: usize = 128;

fn is_forbidden_filename_char(c: char) -> bool {
    let code = c as u32;
    let is_bidi = matches!(
        code,
        0x202A..=0x202E | 0x2066..=0x2069 | 0x200E | 0x200F | 0x061C
    );
    c.is_control()
        || is_bidi
        || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn sanitize_extension(raw_ext: &str) -> String {
    let Some(after_dot) = raw_ext.strip_prefix('.') else {
        return String::new();
    };
    let cleaned: String = after_dot
        .chars()
        .filter(|&c| !is_forbidden_filename_char(c))
        .collect();
    let cleaned = cleaned.trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    if cleaned.is_empty() {
        String::new()
    } else {
        format!(".{cleaned}")
    }
}

fn fit_filename(spoiler: &str, stem: &str, ext: &str) -> String {
    let budget = MAX_UPLOAD_FILENAME_BYTES.saturating_sub(spoiler.len());
    if stem.len() + ext.len() <= budget {
        return format!("{spoiler}{stem}{ext}");
    }
    if !ext.is_empty() && ext.len() < budget {
        let stem_budget = budget - ext.len();
        let cut_stem = truncate_utf8(stem, stem_budget)
            .trim_end_matches(|c: char| c.is_whitespace() || c == '.');
        if !cut_stem.is_empty() {
            return format!("{spoiler}{cut_stem}{ext}");
        }
    }
    let combined = format!("{stem}{ext}");
    let cut = truncate_utf8(&combined, budget)
        .trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    if cut.is_empty() || cut == "." || cut == ".." {
        format!("{spoiler}image")
    } else {
        format!("{spoiler}{cut}")
    }
}

/// Sanitizes the configured `consistent` filename stem, capping to 128 B and falling back to `"image"`.
pub fn sanitize_consistent_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !is_forbidden_filename_char(c))
        .collect();
    let cleaned = cleaned.replace("..", "");
    let cleaned = cleaned.trim_matches(|c: char| c.is_whitespace() || c == '.');
    let cleaned = truncate_utf8(cleaned, MAX_UPLOAD_FILENAME_BYTES)
        .trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    if cleaned.is_empty() {
        "image".to_owned()
    } else {
        cleaned.to_owned()
    }
}

/// Splits an upload filename into `(spoiler_prefix, stem, extension)`.
pub fn split_filename_parts(filename: &str) -> (&str, &str, &str) {
    let (spoiler, rest) = match filename.strip_prefix("SPOILER_") {
        Some(r) => ("SPOILER_", r),
        None => ("", filename),
    };
    if let Some(dot) = rest.rfind('.') {
        let stem = &rest[..dot];
        let ext = &rest[dot..];
        if !stem.is_empty() && ext.len() > 1 && !ext.contains('/') && !ext.contains('\\') {
            return (spoiler, stem, ext);
        }
    }
    (spoiler, rest, "")
}

/// Parses the select setting value (`"0"`, `"1"`, `"2"`) into [`FilenameAnonymiseMode`].
pub fn parse_mode(method: &str) -> FilenameAnonymiseMode {
    match method.trim() {
        "1" => FilenameAnonymiseMode::Consistent,
        "2" => FilenameAnonymiseMode::Timestamp,
        _ => FilenameAnonymiseMode::RandomAlnum,
    }
}

/// Clamps `randomisedLength` to `1..=64` (default `7` for non-finite inputs).
pub fn clamp_random_len(raw: f64) -> usize {
    if !raw.is_finite() {
        return 7;
    }
    raw.round().clamp(1.0, 64.0) as usize
}

/// Builds the validated host push-policy snapshot from raw plugin settings.
pub fn build_upload_policy(
    anonymise_by_default: bool,
    method: &str,
    randomised_length: f64,
    consistent: &str,
) -> UploadFilenamePolicy {
    UploadFilenamePolicy {
        mode: parse_mode(method),
        name_length: clamp_random_len(randomised_length) as u8,
        consistent_name: sanitize_consistent_name(consistent),
        anonymise_by_default,
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3_u64);
    }
    hash
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15_u64);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9_u64);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb_u64);
    z ^ (z >> 31)
}

/// Generates an ASCII alphanumeric stem of length `len` using host time, sequence, and filename hash.
pub fn generate_alnum(len: usize, unix_ms: u64, now_ms: u64, seq: u64, orig_name: &str) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut seed = unix_ms
        ^ now_ms.rotate_left(17)
        ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15_u64)
        ^ fnv1a_64(orig_name.as_bytes());
    let mut out = String::with_capacity(len);
    for _ in 0..len {
        let idx = (splitmix64(&mut seed) as usize) % ALPHABET.len();
        out.push(ALPHABET[idx] as char);
    }
    out
}

/// Anonymises a single filename according to the active policy and host timestamps.
pub fn anonymise_filename(
    policy: &UploadFilenamePolicy,
    orig_name: &str,
    unix_ms: u64,
    now_ms: u64,
    seq: u64,
    ts_offset: u128,
) -> Option<String> {
    if !policy.anonymise_by_default || orig_name.is_empty() {
        return None;
    }
    let (spoiler, orig_stem, raw_ext) = split_filename_parts(orig_name);
    let ext = sanitize_extension(raw_ext);
    let consistent = sanitize_consistent_name(&policy.consistent_name);
    let rand_len = usize::from(policy.name_length).clamp(1, 64);

    let new_stem = match policy.mode {
        FilenameAnonymiseMode::Consistent => consistent,
        FilenameAnonymiseMode::Timestamp => (u128::from(unix_ms) + ts_offset).to_string(),
        FilenameAnonymiseMode::RandomAlnum => {
            let mut candidate = generate_alnum(rand_len, unix_ms, now_ms, seq, orig_name);
            let mut attempt = 1u64;
            while candidate == orig_stem && attempt <= 4 {
                candidate =
                    generate_alnum(rand_len, unix_ms, now_ms, seq.wrapping_add(attempt), orig_name);
                attempt += 1;
            }
            candidate
        }
    };
    let new_name = fit_filename(spoiler, &new_stem, &ext);
    (new_name != orig_name).then_some(new_name)
}
