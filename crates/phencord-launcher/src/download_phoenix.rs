//! `phencord download-phoenix` CLI parser and runner with optional
//! pinned-archive overrides.

use std::{
   fs,
   io,
   path::{
      Component,
      Path,
      PathBuf,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_common::{
   PhencordPaths,
   discord::DISCORD_CHANNEL,
};
use phencord_updater::{
   PhoenixManifest,
   current_discord_arch,
   current_discord_platform,
   download_and_extract_phoenix,
   download_and_install_phoenix,
   fetch_phoenix_manifest_for_channel,
   phoenix::{
      build_pinned_manifest,
      validate_platform_arch,
   },
   validate_discord_channel,
};

use crate::ensure_starter_assets;

#[derive(Debug, PartialEq, Eq)]
struct DownloadPhoenixArgs {
   out:      Option<PathBuf>,
   platform: String,
   arch:     String,
   channel:  String,
   pinned:   Option<PhoenixManifest>,
}

fn print_download_usage() {
   println!(
      "Usage:\n  \
         phencord download-phoenix [--out <dir>] [--platform <osx|win|linux>] \
         [--arch <arm64|x64>] [--channel <stable|development|canary|ptb>] (default: {DISCORD_CHANNEL})\n  \
         phencord download-phoenix [--out <dir>] [--platform <osx|win|linux>] \
         [--arch <arm64|x64>] --url <https://...> --sha256 <64-hex> --size <bytes>"
   );
}

fn format_version_label(version: &str) -> String {
   if version == "pinned" {
      "pinned build".to_owned()
   } else {
      format!("v{version}")
   }
}

fn next_value<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str> {
   if *i + 1 >= args.len() {
      bail!("missing value for {flag}");
   }
   let val = args[*i + 1].as_str();
   *i += 2;
   Ok(val)
}

fn set_once<T>(slot: &mut Option<T>, value: T, flag: &str) -> Result<()> {
   if slot.is_some() {
      bail!("duplicate argument: {flag}");
   }
   *slot = Some(value);
   Ok(())
}

fn validate_out_syntax(raw: &Path) -> Result<()> {
   let text = raw.to_string_lossy();
   if text.is_empty() {
      bail!("--out path must not be empty");
   }
   let is_sep = |c: char| c == '/' || (cfg!(windows) && c == '\\');
   let trimmed = text.trim_end_matches(is_sep);
   if trimmed.is_empty() {
      bail!("--out path must not be a filesystem root");
   }
   let last_seg = trimmed.rsplit(is_sep).next().unwrap_or(trimmed);
   if matches!(last_seg, "." | "..") {
      bail!("--out path must not end with '.' or '..'");
   }
   if !matches!(raw.components().next_back(), Some(Component::Normal(_))) {
      bail!("--out path must refer to a directory name, not a root");
   }
   Ok(())
}

fn resolve_out_dir(raw: &Path, cwd: &Path) -> Result<PathBuf> {
   validate_out_syntax(raw)?;
   let mut dest = if raw.is_absolute() {
      PathBuf::new()
   } else {
      cwd.to_path_buf()
   };
   // Rebuilding from components strips trailing slashes so POSIX rename()
   // cannot follow a symlink.
   for comp in raw.components() {
      dest.push(comp.as_os_str());
   }
   if !matches!(dest.components().next_back(), Some(Component::Normal(_))) {
      bail!("--out path must refer to a directory name, not a root");
   }
   match fs::symlink_metadata(&dest) {
      Ok(meta) => {
         if meta.file_type().is_symlink() {
            bail!(
               "refusing to use symlink as --out destination: {}",
               dest.display()
            );
         }
         if !meta.is_dir() {
            bail!(
               "refusing to use non-directory as --out destination: {}",
               dest.display()
            );
         }
      },
      Err(err) if err.kind() == io::ErrorKind::NotFound => {},
      Err(err) => {
         return Err(err).with_context(|| format!("failed to inspect --out {}", dest.display()));
      },
   }
   Ok(dest)
}

fn parse_download_args(args: &[String]) -> Result<Option<DownloadPhoenixArgs>> {
   if args.iter().any(|a| a == "-h" || a == "--help") {
      print_download_usage();
      return Ok(None);
   }

   let host_plat = current_discord_platform();
   let host_arch = current_discord_arch();
   let mut out: Option<PathBuf> = None;
   let mut platform: Option<String> = None;
   let mut arch: Option<String> = None;
   let mut channel: Option<String> = None;
   let mut url: Option<String> = None;
   let mut sha256: Option<String> = None;
   let mut size: Option<u64> = None;

   let mut i = 0;
   while i < args.len() {
      match args[i].as_str() {
         "--out" => {
            let val = PathBuf::from(next_value(args, &mut i, "--out")?);
            validate_out_syntax(&val)?;
            set_once(&mut out, val, "--out")?;
         },
         "--platform" => {
            let val = next_value(args, &mut i, "--platform")?
               .trim()
               .to_ascii_lowercase();
            set_once(&mut platform, val, "--platform")?;
         },
         "--arch" => {
            let val = next_value(args, &mut i, "--arch")?
               .trim()
               .to_ascii_lowercase();
            set_once(&mut arch, val, "--arch")?;
         },
         "--channel" => {
            let val = next_value(args, &mut i, "--channel")?.to_owned();
            set_once(&mut channel, val, "--channel")?;
         },
         "--url" => {
            let val = next_value(args, &mut i, "--url")?.to_owned();
            set_once(&mut url, val, "--url")?;
         },
         "--sha256" => {
            let val = next_value(args, &mut i, "--sha256")?.to_owned();
            set_once(&mut sha256, val, "--sha256")?;
         },
         "--size" => {
            let raw = next_value(args, &mut i, "--size")?;
            let parsed = raw
               .parse::<u64>()
               .with_context(|| format!("invalid --size value: {raw:?}"))?;
            set_once(&mut size, parsed, "--size")?;
         },
         other => bail!("unknown argument: {other}"),
      }
   }

   let platform = platform.unwrap_or_else(|| host_plat.to_owned());
   let arch = arch.unwrap_or_else(|| host_arch.to_owned());
   validate_platform_arch(&platform, &arch)?;

   let has_pin_flag = url.is_some() || sha256.is_some() || size.is_some();
   if channel.is_some() && has_pin_flag {
      bail!("--channel cannot be combined with pinned flags (--url, --sha256, --size)");
   }
   let channel =
      validate_discord_channel(channel.as_deref().unwrap_or(DISCORD_CHANNEL))?.to_owned();

   let pinned = match (url, sha256, size) {
      (Some(url), Some(sha256), Some(size)) => {
         Some(build_pinned_manifest(
            "pinned", &platform, &arch, &url, &sha256, size,
         )?)
      },
      (None, None, None) => None,
      _ => bail!("--url, --sha256, and --size must all be provided together"),
   };

   if out.is_none() && (platform != host_plat || arch != host_arch) {
      bail!(
         "cross-platform download ({platform}/{arch}) requires --out <dir> so the host installation is not modified"
      );
   }

   Ok(Some(DownloadPhoenixArgs {
      out,
      platform,
      arch,
      channel,
      pinned,
   }))
}

fn dispatch_download_phoenix<FManifest, FManaged, FExtract, FInstall>(
   parsed: DownloadPhoenixArgs,
   cwd: &Path,
   fetch_manifest: FManifest,
   resolve_managed: FManaged,
   extract_fn: FExtract,
   install_fn: FInstall,
) -> Result<PathBuf>
where
   FManifest: FnOnce(&str, &str, &str) -> Result<PhoenixManifest>,
   FManaged: FnOnce() -> Result<PathBuf>,
   FExtract: FnOnce(&PhoenixManifest, &Path) -> Result<PathBuf>,
   FInstall: FnOnce(&PhoenixManifest, &Path) -> Result<PathBuf>,
{
   let dest_out = parsed
      .out
      .as_deref()
      .map(|raw| resolve_out_dir(raw, cwd))
      .transpose()?;
   let manifest = match parsed.pinned {
      Some(manifest) => manifest,
      None => {
         println!(
            "Checking official Discord Phoenix manifest ({}/{}, channel={})...",
            parsed.platform, parsed.arch, parsed.channel
         );
         fetch_manifest(&parsed.platform, &parsed.arch, &parsed.channel)?
      },
   };
   let label = format_version_label(&manifest.version);
   println!(
      "Resolved Discord Phoenix {label} ({:.1} MiB, sha256={}...)",
      manifest.size as f64 / (1024.0 * 1024.0),
      &manifest.sha256[..12]
   );
   let installed = if let Some(dest) = dest_out {
      println!(
         "Downloading, verifying SHA-256, and extracting into {}...",
         dest.display()
      );
      extract_fn(&manifest, &dest)?
   } else {
      let managed = resolve_managed()?;
      println!("Downloading, verifying SHA-256, and installing Discord Phoenix...");
      install_fn(&manifest, &managed)?
   };
   println!("Discord Phoenix {label} ready at {}", installed.display());
   Ok(installed)
}

pub(crate) fn cmd_download_phoenix(args: &[String]) -> Result<()> {
   let Some(parsed) = parse_download_args(args)? else {
      return Ok(());
   };
   let cwd = std::env::current_dir().context("failed to determine current directory")?;
   dispatch_download_phoenix(
      parsed,
      &cwd,
      fetch_phoenix_manifest_for_channel,
      || {
         let paths = PhencordPaths::resolve()?;
         ensure_starter_assets(&paths)?;
         Ok(paths.root.join("phoenix"))
      },
      download_and_extract_phoenix,
      download_and_install_phoenix,
   )?;
   Ok(())
}

#[cfg(test)]
mod tests {
   use super::*;

   fn vec_s(items: &[&str]) -> Vec<String> {
      items.iter().map(|s| (*s).to_owned()).collect()
   }

   #[test]
   fn parses_zero_args_with_host_defaults() {
      let parsed = parse_download_args(&[]).unwrap().unwrap();
      assert_eq!(parsed.out, None);
      assert_eq!(parsed.platform, current_discord_platform());
      assert_eq!(parsed.arch, current_discord_arch());
      assert_eq!(parsed.channel, DISCORD_CHANNEL);
      assert_eq!(parsed.pinned, None);
   }

   #[test]
   fn parses_help_flag_and_channel_normalization() {
      assert_eq!(parse_download_args(&vec_s(&["--help"])).unwrap(), None);
      assert_eq!(parse_download_args(&vec_s(&["-h"])).unwrap(), None);
      let parsed = parse_download_args(&vec_s(&["--channel", "Canary"]))
         .unwrap()
         .unwrap();
      assert_eq!(parsed.channel, "canary");
      assert_eq!(format_version_label("pinned"), "pinned build");
      assert_eq!(format_version_label("2.0.101686"), "v2.0.101686");
   }

   #[test]
   fn parses_valid_pinned_cross_target_args() {
      let sha = "CD".repeat(32);
      let url =
         "https://development.dl2.discordapp.net/distro/phoenix/development/win/x64/1/full.distro";
      let args = vec_s(&[
         "--platform",
         "WIN",
         "--arch",
         "X64",
         "--url",
         url,
         "--sha256",
         &sha,
         "--size",
         "4096",
         "--out",
         "/tmp/phoenix-win",
      ]);
      let parsed = parse_download_args(&args).unwrap().unwrap();
      assert_eq!(parsed.platform, "win");
      assert_eq!(parsed.arch, "x64");
      assert_eq!(parsed.out, Some(PathBuf::from("/tmp/phoenix-win")));
      let pin = parsed.pinned.unwrap();
      assert_eq!(pin.url, url);
      assert_eq!(pin.sha256, "cd".repeat(32));
      assert_eq!(pin.size, 4096);
   }

   #[test]
   fn rejects_invalid_flags_partial_pins_duplicates_and_bad_values() {
      let sha = "ab".repeat(32);
      let url = "https://dl.discordapp.net/distro/full.distro";
      let cases: &[&[&str]] = &[
         &["--platform"],
         &["--platform", "solaris", "--out", "/tmp/x"],
         &["--arch", "x86_64", "--out", "/tmp/x"],
         &["--channel", "alpha", "--out", "/tmp/x"],
         &[
            "--channel",
            "canary",
            "--url",
            url,
            "--sha256",
            &sha,
            "--size",
            "10",
            "--out",
            "/tmp/x",
         ],
         &["--out", ""],
         &["--out", "/"],
         &["--out", "."],
         &["--out", ".."],
         &["--out", "foo/."],
         &["--out", "foo/.."],
         &["--bogus"],
         &["--url", url, "--out", "/tmp/x"],
         &["--url", url, "--sha256", &sha, "--out", "/tmp/x"],
         &[
            "--url",
            "https://evil.example/full.distro",
            "--sha256",
            &sha,
            "--size",
            "10",
            "--out",
            "/tmp/x",
         ],
         &[
            "--url", url, "--sha256", "not-hex", "--size", "10", "--out", "/tmp/x",
         ],
         &[
            "--url", url, "--sha256", &sha, "--size", "0", "--out", "/tmp/x",
         ],
         &[
            "--url", url, "--sha256", &sha, "--size", "abc", "--out", "/tmp/x",
         ],
         &["--out", "/tmp/a", "--out", "/tmp/b"],
         &["--platform", "osx", "--platform", "win", "--out", "/tmp/a"],
         &["--arch", "x64", "--arch", "arm64", "--out", "/tmp/a"],
         &["--channel", "ptb", "--channel", "stable"],
         &[
            "--url", url, "--url", url, "--sha256", &sha, "--size", "10", "--out", "/tmp/a",
         ],
      ];
      for case in cases {
         assert!(
            parse_download_args(&vec_s(case)).is_err(),
            "expected error for {case:?}"
         );
      }

      let host_plat = current_discord_platform();
      let host_arch = current_discord_arch();
      let foreign_plat = if host_plat == "win" { "linux" } else { "win" };
      let foreign_arch = if host_arch == "x64" { "arm64" } else { "x64" };
      assert!(parse_download_args(&vec_s(&["--platform", foreign_plat])).is_err());
      assert!(parse_download_args(&vec_s(&["--arch", foreign_arch])).is_err());
      assert!(parse_download_args(&vec_s(&["--platform", host_plat, "--arch", host_arch])).is_ok());
   }

   #[test]
   fn dispatches_out_dir_to_extract_and_none_to_managed_install() {
      let base = std::env::temp_dir().join(format!("phencord-dl-test-{}", std::process::id()));
      let _ = fs::remove_dir_all(&base);
      fs::create_dir_all(&base).unwrap();
      let reg_file = base.join("regular-file");
      fs::write(&reg_file, b"nope").unwrap();

      let manifest = PhoenixManifest {
         version:  "2.0.101686".to_owned(),
         platform: current_discord_platform().to_owned(),
         arch:     current_discord_arch().to_owned(),
         url:      "https://dl.discordapp.net/distro/full.distro".to_owned(),
         sha256:   "ab".repeat(32),
         size:     1024,
      };

      // Single-segment relative --out absolutizes against cwd and calls extract
      // (kills M8d).
      let mut extracted_to = None;
      let mut installed_to = None;
      let args_out = parse_download_args(&vec_s(&["--out", "phoenix-rel"]))
         .unwrap()
         .unwrap();
      let res = dispatch_download_phoenix(
         args_out,
         &base,
         |_, _, _| Ok(manifest.clone()),
         || bail!("managed dir should not be resolved when --out is set"),
         |_, dest| {
            extracted_to = Some(dest.to_path_buf());
            Ok(dest.to_path_buf())
         },
         |_, dst| {
            installed_to = Some(dst.to_path_buf());
            Ok(dst.to_path_buf())
         },
      )
      .unwrap();
      assert_eq!(res, base.join("phoenix-rel"));
      assert_eq!(extracted_to, Some(base.join("phoenix-rel")));
      assert_eq!(installed_to, None);

      // No --out calls managed install and never extract.
      let mut extracted_none = false;
      let mut installed_managed = None;
      let args_none = parse_download_args(&[]).unwrap().unwrap();
      dispatch_download_phoenix(
         args_none,
         &base,
         |_, _, _| Ok(manifest.clone()),
         || Ok(base.join("managed")),
         |_, _| {
            extracted_none = true;
            bail!("extract should not be called without --out")
         },
         |_, dst| {
            installed_managed = Some(dst.to_path_buf());
            Ok(dst.to_path_buf())
         },
      )
      .unwrap();
      assert!(!extracted_none);
      assert_eq!(installed_managed, Some(base.join("managed")));

      // Regular file and symlink destinations must be rejected before download.
      assert!(resolve_out_dir(&reg_file, &base).is_err());
      #[cfg(unix)]
      {
         let sym = base.join("sym-dir");
         let sym_dangling = base.join("sym-dangling");
         let real = base.join("real");
         fs::create_dir_all(&real).unwrap();
         std::os::unix::fs::symlink(&real, &sym).unwrap();
         std::os::unix::fs::symlink(base.join("missing"), &sym_dangling).unwrap();
         assert!(resolve_out_dir(&sym, &base).is_err());
         assert!(resolve_out_dir(&PathBuf::from(format!("{}/", sym.display())), &base).is_err());
         assert!(resolve_out_dir(&sym_dangling, &base).is_err());
      }

      let _ = fs::remove_dir_all(&base);
   }
}
