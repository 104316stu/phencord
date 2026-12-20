//! Allocation-minimal raw-JSON top-level `"content"` string field replacer
//! (zero `serde_json::Value` DOM parsing).

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

/// Scans past a JSON string starting at the opening `"` byte, returning the
/// index immediately after the closing `"`.
fn scan_json_string(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// Finds the byte range `(start..end)` (including quotes) of the top-level
/// `"content"` field when its value is a JSON string.
fn find_top_level_content_span(json: &str) -> Option<(usize, usize)> {
    let bytes = json.as_bytes();
    let mut i = skip_ws(bytes, 0);
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    i = skip_ws(bytes, i + 1);
    if bytes.get(i) == Some(&b'}') {
        return None;
    }
    loop {
        if bytes.get(i) != Some(&b'"') {
            return None;
        }
        let key_end = scan_json_string(bytes, i)?;
        let is_content = &json[i..key_end] == "\"content\"";
        i = skip_ws(bytes, key_end);
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i = skip_ws(bytes, i + 1);
        let val_start = i;
        let val_end = match bytes.get(i)? {
            b'"' => {
                let end = scan_json_string(bytes, i)?;
                if is_content {
                    return Some((val_start, end));
                }
                end
            }
            b'{' | b'[' => skip_composite(bytes, i)?,
            _ => {
                let mut end = i;
                while end < bytes.len()
                    && !matches!(bytes[end], b',' | b'}' | b' ' | b'\t' | b'\r' | b'\n')
                {
                    end += 1;
                }
                end
            }
        };
        i = skip_ws(bytes, val_end);
        match bytes.get(i) {
            Some(b',') => i = skip_ws(bytes, i + 1),
            _ => return None,
        }
    }
}

fn skip_composite(bytes: &[u8], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i = scan_json_string(bytes, i)?;
                continue;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Replaces the top-level `"content"` string value in `payload_json` using
/// `rewrite`, preserving every other field byte-for-byte.
pub fn rewrite_json_content<F>(payload_json: &str, rewrite: F) -> Option<String>
where
    F: FnOnce(&str) -> Option<String>,
{
    let (start, end) = find_top_level_content_span(payload_json)?;
    let decoded: String = serde_json::from_str(&payload_json[start..end]).ok()?;
    let updated = rewrite(&decoded)?;
    let encoded = serde_json::to_string(&updated).ok()?;
    let mut out = String::with_capacity(
        payload_json
            .len()
            .saturating_sub(end - start)
            .saturating_add(encoded.len()),
    );
    out.push_str(&payload_json[..start]);
    out.push_str(&encoded);
    out.push_str(&payload_json[end..]);
    Some(out)
}
