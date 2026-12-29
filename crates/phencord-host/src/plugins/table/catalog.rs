//! Built-in 142-plugin catalog loader and `docs/PLUGINS.md` promise parser.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   fs,
   path::{
      Path,
      PathBuf,
   },
};

use phencord_sdk::{
   types::Grant,
   types_v2::GrantV2,
};
use serde::{
   Deserialize,
   Serialize,
};

use crate::plugins::registry::FAKENITRO_SPEC;

/// Promise level declared in `docs/PLUGINS.md` for one `(plugin, system)` cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PromisedMark {
   Full,
   Part,
   None,
}

impl PromisedMark {
   pub(crate) const fn is_promised(self) -> bool {
      !matches!(self, Self::None)
   }

   pub(crate) const fn as_str(self) -> &'static str {
      match self {
         Self::Full => "works",
         Self::Part => "partly",
         Self::None => "none",
      }
   }
}

/// Promises from `docs/PLUGINS.md` across the 4 documented systems.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PromisedRow {
   pub(crate) win_x64:   PromisedMark,
   pub(crate) osx_arm64: PromisedMark,
   pub(crate) osx_x64:   PromisedMark,
   pub(crate) linux_x64: PromisedMark,
}

impl PromisedRow {
   pub(crate) fn for_target(self, target_id: &str) -> Option<PromisedMark> {
      match target_id {
         "win-x64" => Some(self.win_x64),
         "osx-arm64" => Some(self.osx_arm64),
         "osx-x64" => Some(self.osx_x64),
         "linux-x64" => Some(self.linux_x64),
         _ => None,
      }
   }
}

/// Static metadata for one of the 142 built-in plugins (native `FakeNitro` +
/// 141 WASM plugins).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BuiltInPlugin {
   pub(crate) id:        String,
   pub(crate) name:      String,
   pub(crate) is_native: bool,
   pub(crate) needs:     Vec<Grant>,
   pub(crate) needs_v2:  Vec<GrantV2>,
   pub(crate) promised:  PromisedRow,
}

pub(crate) fn repo_root() -> PathBuf {
   Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
   let mut entries: Vec<PathBuf> = fs::read_dir(dir)
      .map_err(|e| format!("failed to read {}: {e}", dir.display()))?
      .filter_map(|e| e.ok().map(|entry| entry.path()))
      .collect();
   entries.sort();
   for path in entries {
      if path.is_dir() {
         collect_rs_files(&path, out)?;
      } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
         out.push(path);
      }
   }
   Ok(())
}

/// Extracts the argument body of `#[plugin(...)]` / `#[plugin_v2(...)]` (or
/// `phencord_sdk::` prefixed).
fn find_plugin_attr_body(src: &str) -> Option<&str> {
   let markers = [
      "#[phencord_sdk::plugin_v2(",
      "#[phencord_sdk::plugin(",
      "#[plugin_v2(",
      "#[plugin(",
   ];
   let mut found: Option<usize> = None;
   for marker in markers {
      if let Some(pos) = src.find(marker) {
         let start = pos + marker.len();
         if found.is_none_or(|prev| start < prev) {
            found = Some(start);
         }
      }
   }
   let start = found?;
   let bytes = src.as_bytes();
   let mut i = start;
   let mut depth = 1usize;
   let mut in_str = false;
   let mut escaped = false;
   while i < bytes.len() {
      let b = bytes[i];
      if in_str {
         if escaped {
            escaped = false;
         } else if b == b'\\' {
            escaped = true;
         } else if b == b'"' {
            in_str = false;
         }
      } else {
         match b {
            b'"' => in_str = true,
            b'(' => depth += 1,
            b')' => {
               depth -= 1;
               if depth == 0 {
                  return Some(&src[start..i]);
               }
            },
            _ => {},
         }
      }
      i += 1;
   }
   None
}

fn extract_quoted_field(body: &str, key: &str) -> Option<String> {
   for line in body.lines() {
      let trimmed = line.trim();
      let Some(rest) = trimmed.strip_prefix(key) else {
         continue;
      };
      let rest = rest.trim_start();
      let Some(rest) = rest.strip_prefix('=') else {
         continue;
      };
      let rest = rest.trim_start();
      if let Some(after_quote) = rest.strip_prefix('"') {
         let mut out = String::new();
         let mut chars = after_quote.chars();
         while let Some(c) = chars.next() {
            if c == '\\' {
               if let Some(next) = chars.next() {
                  out.push(next);
               }
            } else if c == '"' {
               return Some(out);
            } else {
               out.push(c);
            }
         }
      }
   }
   None
}

fn extract_ident_list(body: &str, key: &str) -> Vec<String> {
   let mut search = body;
   while let Some(pos) = search.find(key) {
      let before_ok = pos == 0
         || !search.as_bytes()[pos - 1].is_ascii_alphanumeric()
            && search.as_bytes()[pos - 1] != b'_';
      let after = &search[pos + key.len()..];
      let trimmed = after.trim_start();
      if before_ok {
         if let Some(rest) = trimmed.strip_prefix('=') {
            let rest = rest.trim_start();
            if let Some(inner_start) = rest.strip_prefix('[') {
               if let Some(end) = inner_start.find(']') {
                  return inner_start[..end]
                     .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                     .filter(|tok| !tok.is_empty())
                     .map(str::to_owned)
                     .collect();
               }
            }
         }
      }
      search = after;
   }
   Vec::new()
}

fn parse_mark(cell: &str) -> Option<PromisedMark> {
   match cell.trim() {
      "✓" => Some(PromisedMark::Full),
      "part" => Some(PromisedMark::Part),
      "-" => Some(PromisedMark::None),
      _ => None,
   }
}

/// Parses every plugin row in `docs/PLUGINS.md` into `name -> PromisedRow`.
pub(crate) fn parse_plugins_md(text: &str) -> Result<BTreeMap<String, PromisedRow>, String> {
   let mut out = BTreeMap::new();
   for line in text.lines() {
      let Some(rest) = line.strip_prefix("| **") else {
         continue;
      };
      let Some((name, after_name)) = rest.split_once("** |") else {
         continue;
      };
      let cols: Vec<&str> = after_name
         .trim()
         .trim_end_matches('|')
         .split('|')
         .map(str::trim)
         .collect();
      if cols.len() < 5 {
         continue;
      }
      let n = cols.len();
      let (Some(win_x64), Some(osx_arm64), Some(osx_x64), Some(linux_x64)) = (
         parse_mark(cols[n - 4]),
         parse_mark(cols[n - 3]),
         parse_mark(cols[n - 2]),
         parse_mark(cols[n - 1]),
      ) else {
         return Err(format!("could not parse marks for plugin {name:?}: {line}"));
      };
      if out
         .insert(name.to_owned(), PromisedRow {
            win_x64,
            osx_arm64,
            osx_x64,
            linux_x64,
         })
         .is_some()
      {
         return Err(format!("duplicate plugin row in docs/PLUGINS.md: {name}"));
      }
   }
   Ok(out)
}

/// Loads all 142 built-in plugins (`FakeNitro` + `plugins/wasm/*`) paired with
/// their promises from `docs/PLUGINS.md`.
pub(crate) fn load_catalog_from(root: &Path) -> Result<Vec<BuiltInPlugin>, String> {
   let docs_path = root.join("docs/PLUGINS.md");
   let docs_text = fs::read_to_string(&docs_path)
      .map_err(|e| format!("failed to read {}: {e}", docs_path.display()))?;
   let promises = parse_plugins_md(&docs_text)?;

   let fn_promised = *promises
      .get(FAKENITRO_SPEC.name)
      .ok_or_else(|| format!("docs/PLUGINS.md missing {}", FAKENITRO_SPEC.name))?;
   let mut plugins = vec![BuiltInPlugin {
      id:        FAKENITRO_SPEC.id.to_owned(),
      name:      FAKENITRO_SPEC.name.to_owned(),
      is_native: true,
      needs:     Vec::new(),
      needs_v2:  Vec::new(),
      promised:  fn_promised,
   }];

   let wasm_dir = root.join("plugins/wasm");
   let mut dirs: Vec<PathBuf> = fs::read_dir(&wasm_dir)
      .map_err(|e| format!("failed to read {}: {e}", wasm_dir.display()))?
      .filter_map(|e| e.ok().map(|entry| entry.path()))
      .filter(|p| p.is_dir())
      .collect();
   dirs.sort();

   for dir in dirs {
      let src_dir = dir.join("src");
      if !src_dir.is_dir() {
         continue;
      }
      let mut rs_files = Vec::new();
      collect_rs_files(&src_dir, &mut rs_files)?;
      let mut parsed: Option<(String, String, Vec<Grant>, Vec<GrantV2>)> = None;
      for path in rs_files {
         let src = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
         let Some(body) = find_plugin_attr_body(&src) else {
            continue;
         };
         let id = extract_quoted_field(body, "id")
            .ok_or_else(|| format!("{}: plugin attribute missing id", path.display()))?;
         let name = extract_quoted_field(body, "name")
            .ok_or_else(|| format!("{}: plugin attribute missing name", path.display()))?;
         let mut needs = Vec::new();
         for raw in extract_ident_list(body, "needs") {
            let grant = Grant::parse_name(&raw)
               .ok_or_else(|| format!("{}: unknown Grant {raw:?}", path.display()))?;
            needs.push(grant);
         }
         let mut needs_v2 = Vec::new();
         for raw in extract_ident_list(body, "needs_v2") {
            let grant = GrantV2::parse_name(&raw)
               .ok_or_else(|| format!("{}: unknown GrantV2 {raw:?}", path.display()))?;
            needs_v2.push(grant);
         }
         parsed = Some((id, name, needs, needs_v2));
         break;
      }
      let (id, name, needs, needs_v2) =
         parsed.ok_or_else(|| format!("{}: no #[plugin] attribute found", dir.display()))?;
      let promised = *promises
         .get(&name)
         .ok_or_else(|| format!("docs/PLUGINS.md missing row for built-in plugin {name:?}"))?;
      plugins.push(BuiltInPlugin {
         id,
         name,
         is_native: false,
         needs,
         needs_v2,
         promised,
      });
   }

   if plugins.len() != promises.len() {
      return Err(format!(
         "built-in plugin count ({}) != docs/PLUGINS.md rows ({})",
         plugins.len(),
         promises.len()
      ));
   }
   plugins.sort_by(|a, b| {
      a.name
         .to_ascii_lowercase()
         .cmp(&b.name.to_ascii_lowercase())
         .then_with(|| a.id.cmp(&b.id))
   });
   Ok(plugins)
}
