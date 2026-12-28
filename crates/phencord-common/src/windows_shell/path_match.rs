//! Pure-safe Windows path normalization, matching, argument rewriting, and
//! Uninstall metadata formatting.

#[cfg(any(target_os = "windows", test))] use std::fs;
use std::path::{
   Path,
   PathBuf,
};

#[cfg(any(target_os = "windows", test))]
use super::{
   DISCORD_EXE_NAME,
   OLD_DEV_EXE_NAME,
};

/// Builds a Start Menu `.lnk` path under `%APPDATA%\Microsoft\Windows\Start
/// Menu\Programs`.
pub fn start_menu_shortcut_path_from(appdata: &Path, filename: &str) -> PathBuf {
   appdata
      .join("Microsoft")
      .join("Windows")
      .join("Start Menu")
      .join("Programs")
      .join(filename)
}

/// Strips the Windows extended-length path prefix (`\\?\` or `\\?\UNC\`)
/// produced by `std::fs::canonicalize` so spawned executables, registry
/// entries, and shortcuts receive standard Win32 paths.
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
   let raw = path.to_string_lossy();
   if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
      return PathBuf::from(format!(r"\\{unc}"));
   }
   if let Some(rest) = raw.strip_prefix(r"\\?\") {
      return PathBuf::from(rest);
   }
   path.to_path_buf()
}

/// Formats the Control Panel `UninstallString` invoking `phencord.exe uninstall
/// --app <exe>`.
pub fn format_uninstall_command(launcher_exe: &Path, phoenix_exe: &Path) -> String {
   let launcher = strip_verbatim_prefix(launcher_exe);
   let phoenix = strip_verbatim_prefix(phoenix_exe);
   format!(
      "\"{}\" uninstall --app \"{}\"",
      launcher.display(),
      phoenix.display()
   )
}

/// Picks the best `DisplayIcon` string (`app.ico` next to the binary if
/// present, else `<exe>,0`).
pub fn choose_display_icon(phoenix_exe: &Path) -> String {
   let clean_exe = strip_verbatim_prefix(phoenix_exe);
   if let Some(dir) = clean_exe.parent() {
      let ico = dir.join("app.ico");
      if ico.is_file() {
         return ico.display().to_string();
      }
   }
   format!("{},0", clean_exe.display())
}

/// Reads "Animation effects" out of `UserPreferencesMask`, where Windows keeps
/// such switches as bits.
#[cfg(any(target_os = "windows", test))]
pub(super) fn has_animations(preferences: &[u8]) -> bool {
   const CLIENT_AREA_ANIMATION: u8 = 0x02;
   preferences
      .get(4)
      .is_none_or(|switches| switches & CLIENT_AREA_ANIMATION != 0)
}

/// Expands `%VAR%` environment placeholders using `lookup`, leaving unknown or
/// malformed tokens intact.
#[cfg(any(target_os = "windows", test))]
pub(super) fn expand_env_vars_with<F>(raw: &str, mut lookup: F) -> String
where
   F: FnMut(&str) -> Option<String>,
{
   if !raw.contains('%') {
      return raw.to_owned();
   }
   let mut out = String::with_capacity(raw.len());
   let bytes = raw.as_bytes();
   let mut i = 0;
   while i < bytes.len() {
      if bytes[i] == b'%' {
         if let Some(rel_end) = raw[i + 1..].find('%') {
            let name = &raw[i + 1..i + 1 + rel_end];
            let valid_name = !name.is_empty()
               && !name
                  .bytes()
                  .any(|b| matches!(b, b'\\' | b'/' | b' ' | b'\t'));
            if valid_name {
               if let Some(val) = lookup(name) {
                  out.push_str(&val);
                  i += rel_end + 2;
                  continue;
               }
            }
            out.push('%');
            i += 1;
            continue;
         }
      }
      let ch = raw[i..].chars().next().unwrap_or_default();
      out.push(ch);
      i += ch.len_utf8();
   }
   out
}

#[cfg(any(target_os = "windows", test))]
fn expand_env_vars(raw: &str) -> String {
   expand_env_vars_with(raw, |name| {
      std::env::var_os(name)
         .filter(|v| !v.is_empty())
         .map(|v| v.to_string_lossy().into_owned())
   })
}

/// Strips `\\?\` / `\\?\UNC\`, expands `%VAR%`, normalizes separators and
/// `.`/`..` segments, drops trailing separators (except drive root), and folds
/// case for Windows path comparisons.
#[cfg(any(target_os = "windows", test))]
pub(super) fn lexical_normalize_win_path(raw: &str) -> String {
   let trimmed = raw.trim();
   if trimmed.is_empty() {
      return String::new();
   }
   let stripped = if let Some(unc) = trimmed.strip_prefix(r"\\?\UNC\") {
      format!(r"\\{unc}")
   } else if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
      rest.to_owned()
   } else {
      trimmed.to_owned()
   };
   let expanded = expand_env_vars(&stripped);
   let unified = expanded.replace('/', "\\");

   let (prefix, rest) = if let Some(after_unc) = unified.strip_prefix(r"\\") {
      let mut parts = after_unc.split('\\').filter(|s| !s.is_empty());
      match (parts.next(), parts.next()) {
         (Some(server), Some(share)) => {
            let pfx = format!(r"\\{server}\{share}");
            let tail: Vec<&str> = parts.collect();
            return finish_normalized(&pfx, true, &tail);
         },
         _ => return unified.trim_end_matches('\\').to_lowercase(),
      }
   } else if unified.len() >= 2
      && unified.as_bytes()[0].is_ascii_alphabetic()
      && unified.as_bytes()[1] == b':'
   {
      let drive = &unified[..2];
      let after = &unified[2..];
      let anchored = after.starts_with('\\');
      let tail: Vec<&str> = after.split('\\').filter(|s| !s.is_empty()).collect();
      return finish_normalized(drive, anchored, &tail);
   } else {
      let anchored = unified.starts_with('\\');
      ("", (anchored, unified.as_str()))
   };

   let tail: Vec<&str> = rest.1.split('\\').filter(|s| !s.is_empty()).collect();
   finish_normalized(prefix, rest.0, &tail)
}

#[cfg(any(target_os = "windows", test))]
fn finish_normalized(prefix: &str, anchored: bool, parts: &[&str]) -> String {
   let mut stack: Vec<&str> = Vec::with_capacity(parts.len());
   for &part in parts {
      match part {
         "" | "." => {},
         ".." => {
            if stack.last().is_some_and(|&top| top != "..") {
               stack.pop();
            } else if !anchored {
               stack.push("..");
            }
         },
         other => stack.push(other),
      }
   }
   let mut out = String::new();
   out.push_str(prefix);
   if anchored {
      out.push('\\');
   }
   out.push_str(&stack.join("\\"));
   out.to_lowercase()
}

/// Resolves an existing path—or, when the leaf file has been removed, its
/// existing parent directory—via `fs::canonicalize` so 8.3 short paths and
/// long paths inside the same folder compare equal.
#[cfg(any(target_os = "windows", test))]
pub(super) fn canonical_parent_win_path(path: &Path) -> PathBuf {
   let stripped = strip_verbatim_prefix(path);
   let expanded_str = expand_env_vars(&stripped.to_string_lossy());
   let expanded = PathBuf::from(expanded_str);
   if let Ok(canon) = fs::canonicalize(&expanded) {
      return strip_verbatim_prefix(&canon);
   }
   if let (Some(parent), Some(name)) = (expanded.parent(), expanded.file_name()) {
      if !parent.as_os_str().is_empty() {
         if let Ok(canon_parent) = fs::canonicalize(parent) {
            return strip_verbatim_prefix(&canon_parent).join(name);
         }
      }
   }
   expanded
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn normalize_win_path_key(path: &Path) -> String {
   let resolved = canonical_parent_win_path(path);
   lexical_normalize_win_path(&resolved.to_string_lossy())
}

/// Case- and separator-insensitive Windows path equality that still matches
/// after `old_exe` has been removed from an existing install directory.
#[cfg(any(target_os = "windows", test))]
pub(super) fn paths_match_win(a: &Path, b: &Path) -> bool {
   let ka = normalize_win_path_key(a);
   let kb = normalize_win_path_key(b);
   !ka.is_empty() && ka == kb
}

/// Returns `true` when `path` is strictly inside `dir` (respecting directory
/// boundaries so `phoenix-other` never matches `phoenix`).
#[cfg(any(target_os = "windows", test))]
pub(super) fn path_is_inside_dir(path: &Path, dir: &Path) -> bool {
   let kp = normalize_win_path_key(path);
   let kd = normalize_win_path_key(dir);
   if kp.is_empty() || kd.is_empty() {
      return false;
   }
   if kd.ends_with('\\') {
      kp.len() > kd.len() && kp.starts_with(&kd)
   } else {
      kp.len() > kd.len() && kp.starts_with(&kd) && kp.as_bytes()[kd.len()] == b'\\'
   }
}

/// Returns `true` when `path` ends with a Discord Phoenix Windows executable
/// name (`Discord.exe` or `DiscordDevelopment.exe`).
#[cfg(any(target_os = "windows", test))]
pub(super) fn is_phoenix_exe_name(path: &Path) -> bool {
   path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
      n.eq_ignore_ascii_case(DISCORD_EXE_NAME) || n.eq_ignore_ascii_case(OLD_DEV_EXE_NAME)
   })
}

/// Returns `true` when `path` points to or inside stock regular Discord
/// (`%LOCALAPPDATA%\Discord`).
#[cfg(any(target_os = "windows", test))]
pub(super) fn is_stock_regular_discord_path(path: &Path, local_appdata: Option<&Path>) -> bool {
   let Some(local) = local_appdata.filter(|p| !p.as_os_str().is_empty()) else {
      return false;
   };
   let stock_dir = local.join("Discord");
   paths_match_win(path, &stock_dir) || path_is_inside_dir(path, &stock_dir)
}

#[cfg(any(target_os = "windows", test))]
fn win_char_eq(a: char, b: char) -> bool {
   let norm = |c: char| if c == '/' { '\\' } else { c };
   norm(a).to_lowercase().eq(norm(b).to_lowercase())
}

#[cfg(any(target_os = "windows", test))]
fn is_arg_before_boundary(ch: Option<char>) -> bool {
   ch.is_none_or(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '='))
}

#[cfg(any(target_os = "windows", test))]
fn is_arg_after_boundary(ch: Option<char>) -> bool {
   ch.is_none_or(|c| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';'))
}

#[cfg(any(target_os = "windows", test))]
fn replace_one_needle_in_args(args: &str, needle: &str, replacement: &str) -> Option<String> {
   let hay: Vec<(usize, char)> = args.char_indices().collect();
   let pat: Vec<char> = needle.chars().collect();
   if pat.is_empty() || hay.len() < pat.len() {
      return None;
   }
   let mut out = String::with_capacity(args.len());
   let mut replaced = false;
   let mut last_byte = 0usize;
   let mut i = 0usize;
   while i + pat.len() <= hay.len() {
      let before = i.checked_sub(1).map(|idx| hay[idx].1);
      let after = hay.get(i + pat.len()).map(|&(_, c)| c);
      let matches = is_arg_before_boundary(before)
         && is_arg_after_boundary(after)
         && pat
            .iter()
            .enumerate()
            .all(|(k, &pc)| win_char_eq(hay[i + k].1, pc));
      if matches {
         let start_byte = hay[i].0;
         let end_byte = hay
            .get(i + pat.len())
            .map(|&(b, _)| b)
            .unwrap_or(args.len());
         out.push_str(&args[last_byte..start_byte]);
         out.push_str(replacement);
         last_byte = end_byte;
         replaced = true;
         i += pat.len();
      } else {
         i += 1;
      }
   }
   if !replaced {
      return None;
   }
   out.push_str(&args[last_byte..]);
   Some(out)
}

/// Rewrites path-bounded references to `old_exe` inside shortcut `Arguments`
/// to `new_exe`, returning `None` when `args` does not reference `old_exe`.
#[cfg(any(target_os = "windows", test))]
pub(super) fn replace_path_in_args(args: &str, old_exe: &Path, new_exe: &Path) -> Option<String> {
   if args.trim().is_empty() {
      return None;
   }
   let clean_old = strip_verbatim_prefix(old_exe)
      .to_string_lossy()
      .into_owned();
   let canon_old = canonical_parent_win_path(old_exe)
      .to_string_lossy()
      .into_owned();
   let replacement = strip_verbatim_prefix(new_exe)
      .to_string_lossy()
      .into_owned();

   let mut current = args.to_owned();
   let mut changed = false;
   for needle in [clean_old.as_str(), canon_old.as_str()] {
      if let Some(updated) = replace_one_needle_in_args(&current, needle, &replacement) {
         current = updated;
         changed = true;
      }
   }
   changed.then_some(current)
}

/// Extracts the registered Discord install directory from HKCU Uninstall
/// registry values (`InstallLocation`, falling back to `DisplayIcon` or
/// `UninstallString`'s `--app` target).
#[cfg(any(target_os = "windows", test))]
pub(super) fn extract_app_dir_from_uninstall_values(
   install_location: Option<&str>,
   display_icon: Option<&str>,
   uninstall_cmd: Option<&str>,
) -> Option<PathBuf> {
   if let Some(loc) = install_location.map(str::trim).filter(|s| !s.is_empty()) {
      return Some(strip_verbatim_prefix(Path::new(loc)));
   }
   if let Some(icon) = display_icon.map(str::trim).filter(|s| !s.is_empty()) {
      let path_part = match icon.rsplit_once(',') {
         Some((p, idx)) if !idx.is_empty() && idx.bytes().all(|b| b.is_ascii_digit()) => p,
         _ => icon,
      };
      if let Some(parent) = Path::new(path_part.trim().trim_matches('"')).parent() {
         if !parent.as_os_str().is_empty() {
            return Some(strip_verbatim_prefix(parent));
         }
      }
   }
   if let Some(cmd) = uninstall_cmd {
      if let Some(pos) = cmd.find("--app \"") {
         let after = &cmd[pos + "--app \"".len()..];
         if let Some(end) = after.find('"') {
            if let Some(parent) = Path::new(&after[..end]).parent() {
               if !parent.as_os_str().is_empty() {
                  return Some(strip_verbatim_prefix(parent));
               }
            }
         }
      }
   }
   None
}
