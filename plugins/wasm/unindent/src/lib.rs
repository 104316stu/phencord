//! WASM port of `Unindent` (`unindent`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{Cx, NoSettings, Plugin, PluginError, PluginManifest, Verdict};
use serde_json::Value;

const TAB_WIDTH: usize = 4;

#[phencord_sdk::plugin(
    id = "unindent",
    name = "Unindent",
    description = "Trims leading indentation from codeblocks",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, EditMessage],
)]
#[derive(Debug, Default)]
pub struct Unindent {
    enabled: bool,
}

fn leading_indent_cols(line: &str) -> usize {
    let mut cols = 0usize;
    for b in line.bytes() {
        match b {
            b' ' => cols += 1,
            b'\t' => cols += TAB_WIDTH,
            _ => break,
        }
    }
    cols
}

fn strip_leading_cols(line: &str, cols_to_strip: usize) -> String {
    let mut removed = 0usize;
    let mut byte_idx = 0usize;
    let bytes = line.as_bytes();
    while byte_idx < bytes.len() && removed < cols_to_strip {
        match bytes[byte_idx] {
            b' ' => {
                removed += 1;
                byte_idx += 1;
            }
            b'\t' => {
                if removed + TAB_WIDTH <= cols_to_strip {
                    removed += TAB_WIDTH;
                    byte_idx += 1;
                } else {
                    // Splitting a single leading tab for mixed space+tab blocks
                    // preserves any following tabs and interior tabs verbatim.
                    let remaining_spaces = (removed + TAB_WIDTH) - cols_to_strip;
                    byte_idx += 1;
                    let mut out = String::with_capacity(remaining_spaces + (line.len() - byte_idx));
                    for _ in 0..remaining_spaces {
                        out.push(' ');
                    }
                    out.push_str(&line[byte_idx..]);
                    return out;
                }
            }
            _ => break,
        }
    }
    line[byte_idx..].to_owned()
}

/// Counts single-line blockquote depth (`>` repeated with optional single space
/// after each `>`, excluding `>>>` multi-line quote openers) on the line prefix
/// immediately before an opening fence.
fn quote_prefix_depth(prefix: &str) -> usize {
    let bytes = prefix.as_bytes();
    if bytes.starts_with(b">>>") {
        return 0;
    }
    let mut idx = 0usize;
    let mut depth = 0usize;
    while idx < bytes.len() {
        if bytes[idx] == b'>' {
            depth += 1;
            idx += 1;
            if idx < bytes.len() && bytes[idx] == b' ' {
                idx += 1;
            }
        } else {
            return 0;
        }
    }
    depth
}

/// Strips exactly `depth` leading blockquote markers (`>` + optional single
/// space) from `line`, returning `(quote_prefix, code_remainder)` if the line
/// matches that quote depth.
fn split_quote_prefix(line: &str, depth: usize) -> Option<(&str, &str)> {
    if depth == 0 {
        return Some(("", line));
    }
    let bytes = line.as_bytes();
    let mut idx = 0usize;
    for _ in 0..depth {
        if idx >= bytes.len() || bytes[idx] != b'>' {
            return None;
        }
        idx += 1;
        if idx < bytes.len() && bytes[idx] == b' ' {
            idx += 1;
        }
    }
    Some((&line[..idx], &line[idx..]))
}

/// Trims common leading indentation across lines in `body`, preserving literal
/// tabs and handling fenced code blocks inside Markdown blockquotes (`> `).
fn unindent_body(body: &str, quote_depth: usize) -> String {
    let lines: Vec<&str> = body.split('\n').collect();
    if lines.is_empty() {
        return body.to_owned();
    }

    // When a code block sits inside a blockquote, strip matching quote prefixes
    // per line while keeping any trailing quote-prefix-only line immediately
    // preceding the closing fence intact.
    let mut effective_depth = quote_depth;
    if effective_depth > 0 {
        let all_match = lines
            .iter()
            .all(|line| line.is_empty() || split_quote_prefix(line, effective_depth).is_some());
        if !all_match {
            effective_depth = 0;
        }
    }

    let last_idx = lines.len() - 1;
    let mut split_lines: Vec<(&str, &str, bool)> = Vec::with_capacity(lines.len());
    for (idx, &line) in lines.iter().enumerate() {
        if effective_depth > 0 {
            if let Some((qpref, rest)) = split_quote_prefix(line, effective_depth) {
                let is_closing_prefix =
                    idx == last_idx && rest.bytes().all(|b| b == b' ' || b == b'\t');
                split_lines.push((qpref, rest, is_closing_prefix));
            } else {
                split_lines.push(("", line, false));
            }
        } else {
            let is_closing_ws = idx == last_idx && line.bytes().all(|b| b == b' ' || b == b'\t');
            split_lines.push(("", line, is_closing_ws));
        }
    }

    let min_cols = split_lines
        .iter()
        .filter(|(_, code, is_closing)| !*is_closing && code.chars().any(|c| !c.is_whitespace()))
        .map(|(_, code, _)| leading_indent_cols(code))
        .min()
        .unwrap_or(0);

    if min_cols == 0 {
        return body.to_owned();
    }

    let mut out = String::with_capacity(body.len());
    for (idx, &(qpref, code, is_closing)) in split_lines.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(qpref);
        if is_closing {
            out.push_str(code);
        } else {
            out.push_str(&strip_leading_cols(code, min_cols));
        }
    }
    out
}

/// Trims common leading indentation inside every fenced Markdown code block (```...```).
pub fn unindent_codeblocks(text: &str) -> Option<String> {
    if !text.contains("```") {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    let mut changed = false;

    while i < bytes.len() {
        if bytes[i] == b'`' {
            let mut ticks = 0usize;
            while i + ticks < bytes.len() && bytes[i + ticks] == b'`' {
                ticks += 1;
            }
            if ticks >= 3 {
                let line_start = text[..i].rfind('\n').map_or(0, |p| p + 1);
                let quote_depth = quote_prefix_depth(&text[line_start..i]);
                let open_end = i + ticks;
                let mut j = open_end;
                let mut close_pos = None;
                while j < bytes.len() {
                    if bytes[j] == b'`' {
                        let mut c = 0usize;
                        while j + c < bytes.len() && bytes[j + c] == b'`' {
                            c += 1;
                        }
                        if c == ticks {
                            close_pos = Some(j);
                            break;
                        }
                        j += c;
                    } else {
                        j += 1;
                    }
                }
                if let Some(cpos) = close_pos {
                    let inner = &text[open_end..cpos];
                    let fence = &text[i..open_end];
                    out.push_str(fence);
                    if let Some(nl) = inner.find('\n') {
                        let header = &inner[..nl];
                        let is_lang_tag = !header.contains(' ') && !header.contains('\t');
                        if is_lang_tag {
                            out.push_str(header);
                            out.push('\n');
                            let body = &inner[nl + 1..];
                            let unindented = unindent_body(body, quote_depth);
                            if unindented != body {
                                changed = true;
                            }
                            out.push_str(&unindented);
                        } else {
                            let unindented = unindent_body(inner, quote_depth);
                            if unindented != inner {
                                changed = true;
                            }
                            out.push_str(&unindented);
                        }
                    } else {
                        out.push_str(inner);
                    }
                    out.push_str(fence);
                    i = cpos + ticks;
                    continue;
                }
            }
            out.push_str(&text[i..i + ticks]);
            i += ticks;
            continue;
        }
        let Some(ch) = text[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }

    if changed && out != text {
        Some(out)
    } else {
        None
    }
}

impl Plugin for Unindent {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        Unindent::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
    }

    fn on_outgoing_message(
        &mut self,
        _cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(content) = msg.get("content").and_then(Value::as_str) else {
            return Verdict::Pass;
        };
        let Some(updated) = unindent_codeblocks(content) else {
            return Verdict::Pass;
        };
        if updated == content {
            return Verdict::Pass;
        }
        let Some(obj) = msg.as_object_mut() else {
            return Verdict::Pass;
        };
        obj.insert("content".to_owned(), Value::String(updated));
        serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
    }

    fn on_edit_message(&mut self, _cx: &mut Cx<'_, Self::Settings>, content: &str) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        unindent_codeblocks(content).map_or(Verdict::Pass, Verdict::Modified)
    }
}

#[cfg(test)]
mod tests;
