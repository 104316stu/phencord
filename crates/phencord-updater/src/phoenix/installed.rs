//! What an installed copy of Discord Phoenix says about itself.

use std::{
   fs,
   path::Path,
};

use serde_json::Value;

use super::validate_discord_channel;
use crate::github::parse_phoenix_version;

/// Version and channel of the copy with the program `exe`, as far as the files
/// of Discord beside it tell them.
pub fn installed_build(exe: &Path) -> (Option<String>, Option<String>) {
   let Some(dir) = exe.parent() else {
      return (None, None);
   };
   let above = dir.parent().unwrap_or(dir);
   let read =
      |path: &Path| -> Option<Value> { serde_json::from_str(&fs::read_to_string(path).ok()?).ok() };
   let text = |value: &Value, key: &str| Some(value.get(key)?.as_str()?.trim().to_owned());
   let channel_of = |value: &Value, key: &str| {
      let channel = text(value, key)?;
      validate_discord_channel(&channel).ok().map(str::to_owned)
   };

   let mut version = None;
   let mut channel = None;
   // In `Contents/Resources` on macOS.
   for path in [
      above.join("Resources/build_info.json"),
      dir.join("build_info.json"),
      above.join("resources/build_info.json"),
   ] {
      let Some(info) = read(&path) else {
         continue;
      };
      version =
         version.or_else(|| text(&info, "version").filter(|v| parse_phoenix_version(v).is_some()));
      channel = channel
         .or_else(|| channel_of(&info, "releaseChannel"))
         .or_else(|| channel_of(&info, "channel"));
   }
   // On Windows and Linux at the top of the copy.
   for path in [
      dir.join("discord-packaging.json"),
      above.join("discord-packaging.json"),
   ] {
      channel = channel.or_else(|| channel_of(&read(&path)?, "channel"));
   }
   (version, channel)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_copy_tells_its_version_and_channel_wherever_discord_puts_the_files() {
      let root = std::env::temp_dir().join(format!("phencord-installed-{}", std::process::id()));
      let info = r#"{"releaseChannel": "stable", "version": "2.0.102170"}"#;
      let packaging = r#"{"bundle_id": "com.hnc.Discord", "channel": "development"}"#;
      let some = |text: &str| Some(text.to_owned());
      for (exe, files, told) in [
         (
            "Contents/MacOS/Discord",
            vec![("Contents/Resources/build_info.json", info)],
            (some("2.0.102170"), some("stable")),
         ),
         (
            "Discord.exe",
            vec![("discord-packaging.json", packaging)],
            (None, some("development")),
         ),
         (
            "bin/discord-phoenix",
            vec![("discord-packaging.json", packaging)],
            (None, some("development")),
         ),
         // The program itself is nearer to the truth than its package.
         (
            "Discord.exe",
            vec![
               ("build_info.json", info),
               ("discord-packaging.json", packaging),
            ],
            (some("2.0.102170"), some("stable")),
         ),
         (
            "Discord.exe",
            vec![(
               "build_info.json",
               r#"{"releaseChannel": "../stable", "version": "soon"}"#,
            )],
            (None, None),
         ),
         (
            "Discord.exe",
            vec![("build_info.json", "not json")],
            (None, None),
         ),
         ("Discord.exe", vec![], (None, None)),
      ] {
         let _ = fs::remove_dir_all(&root);
         for (path, text) in &files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
         }
         assert_eq!(installed_build(&root.join(exe)), told, "{exe} {files:?}");
      }
      let _ = fs::remove_dir_all(&root);
   }
}
