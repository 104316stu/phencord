//! CLI entrypoint for building and packaging Phencord WASM Component plugins.

#![forbid(unsafe_code)]

use std::{
   env,
   fs,
   path::{
      Path,
      PathBuf,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_wasm_build::{
   ExtractedManifest,
   build_all_pilots_any,
   build_crate_to_component_any,
   read_package_name,
   validate_artifact_name,
   write_atomic,
   write_bundle_manifest_any,
};

const USAGE: &str = "\
Usage: phencord-wasm-build [OPTIONS]

Options:
  --out <dir>              Output directory for packaged .wasm files (default: target/wasm-plugins)
  --target-dir <dir>       Cargo target dir for wasm32 builds (default: target/wasm-plugins-build)
  --plugin <slug>          Build only the pilot plugin matching <slug> under plugins/wasm/
  --manifest-path <path>   Build a single crate directly from its Cargo.toml
  -h, --help               Print this help message
";

struct CliArgs {
   out_dir:       PathBuf,
   target_dir:    PathBuf,
   plugin_slug:   Option<String>,
   manifest_path: Option<PathBuf>,
}

fn parse_args() -> Result<Option<CliArgs>> {
   let mut out_dir = PathBuf::from("target/wasm-plugins");
   let mut target_dir = PathBuf::from("target/wasm-plugins-build");
   let mut plugin_slug = None;
   let mut manifest_path = None;

   let mut args = env::args().skip(1);
   while let Some(flag) = args.next() {
      match flag.as_str() {
         "-h" | "--help" => {
            print!("{USAGE}");
            return Ok(None);
         },
         "--out" => out_dir = PathBuf::from(next_value(&mut args, "--out")?),
         "--target-dir" => target_dir = PathBuf::from(next_value(&mut args, "--target-dir")?),
         "--plugin" => plugin_slug = Some(next_value(&mut args, "--plugin")?),
         "--manifest-path" => {
            manifest_path = Some(PathBuf::from(next_value(&mut args, "--manifest-path")?));
         },
         other => bail!("unknown argument `{other}`\n\n{USAGE}"),
      }
   }

   Ok(Some(CliArgs {
      out_dir,
      target_dir,
      plugin_slug,
      manifest_path,
   }))
}

fn next_value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String> {
   args
      .next()
      .with_context(|| format!("missing value for `{flag}`\n\n{USAGE}"))
}

fn report_built(path: &Path, byte_len: usize, manifest: &ExtractedManifest) {
   let kib = byte_len as f64 / 1024.0;
   let base = manifest.base();
   let mut all_grants: Vec<&str> = base.needs.iter().map(|g| g.as_str()).collect();
   if let ExtractedManifest::V2(m2) | ExtractedManifest::V3(m2) = manifest {
      all_grants.extend(m2.needs_v2.iter().map(|g| g.as_str()));
   }
   let grants = if all_grants.is_empty() {
      "none".to_owned()
   } else {
      all_grants.join(", ")
   };
   println!(
      "{} ({kib:.1} KiB) — id={} grants=[{grants}]",
      path.display(),
      base.id
   );
}

fn main() -> Result<()> {
   let Some(args) = parse_args()? else {
      return Ok(());
   };

   if let Some(slug) = args.plugin_slug.as_deref() {
      validate_artifact_name(slug, "plugin slug")?;
   }

   if let Some(manifest_path) = &args.manifest_path {
      let package_name = read_package_name(manifest_path)?;
      let stem = args
         .plugin_slug
         .as_deref()
         .or_else(|| {
            manifest_path
               .parent()
               .and_then(|p| p.file_name())
               .and_then(|n| n.to_str())
               .filter(|s| !s.is_empty())
         })
         .unwrap_or(&package_name);
      validate_artifact_name(stem, "output plugin name")?;
      let (bytes, manifest) =
         build_crate_to_component_any(manifest_path, &package_name, &args.target_dir)?;
      let out_path = args.out_dir.join(format!("{stem}.wasm"));
      write_atomic(&out_path, &bytes)?;
      write_bundle_manifest_any(
         &args.out_dir,
         &[(out_path.clone(), manifest.clone())],
         Some(env!("CARGO_PKG_VERSION")),
      )?;
      report_built(&out_path, bytes.len(), &manifest);
      return Ok(());
   }

   let workspace_root = env::current_dir().context("failed to determine current directory")?;
   let built = build_all_pilots_any(
      &workspace_root,
      &args.out_dir,
      &args.target_dir,
      args.plugin_slug.as_deref(),
   )?;
   for (out_path, manifest) in built {
      let byte_len = fs::metadata(&out_path)
         .map(|m| m.len() as usize)
         .unwrap_or(0);
      report_built(&out_path, byte_len, &manifest);
   }
   Ok(())
}
