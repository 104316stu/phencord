//! Batched workspace Cargo builds (partitioned by dependency feature sets to
//! prevent cross-ABI feature unification) and parallel component packaging for
//! pilot plugins.

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
      HashMap,
      HashSet,
   },
   ffi::OsString,
   fs,
   path::{
      Path,
      PathBuf,
   },
   process::Command,
   sync::atomic::{
      AtomicBool,
      AtomicUsize,
      Ordering,
   },
   thread,
};

use anyhow::{
   Context,
   Result,
   bail,
};
use serde::Deserialize;

use crate::{
   manifest_extract::build_manifest_engine,
   manifest_extract_v2::ExtractedManifest,
   package::{
      WASM_TARGET_TRIPLE,
      build_crate_to_component_any,
      package_core_wasm_with_engine,
      read_lib_name,
      read_package_name,
      write_atomic,
   },
   validate::validate_artifact_name,
};

const MAX_PACKAGE_WORKERS: usize = 8;

type DepFeatureKey = Vec<(String, bool, Vec<String>)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginBuildSpec {
   pub(crate) slug:          String,
   pub(crate) manifest_path: PathBuf,
   pub(crate) package_name:  String,
   pub(crate) lib_name:      String,
}

#[derive(Deserialize)]
struct MetadataOutput {
   packages:          Vec<MetadataPackage>,
   workspace_members: HashSet<String>,
}

#[derive(Deserialize)]
struct MetadataPackage {
   id:            String,
   name:          String,
   manifest_path: PathBuf,
   #[serde(default)]
   dependencies:  Vec<MetadataDependency>,
}

#[derive(Deserialize)]
struct MetadataDependency {
   name:                  String,
   #[serde(default)]
   kind:                  Option<String>,
   #[serde(default = "default_true")]
   uses_default_features: bool,
   #[serde(default)]
   features:              Vec<String>,
}

fn default_true() -> bool {
   true
}

fn cargo_program() -> OsString {
   std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"))
}

pub(crate) fn worker_count(task_count: usize) -> usize {
   let cpus = thread::available_parallelism()
      .map(|n| n.get())
      .unwrap_or(1);
   cpus.clamp(1, MAX_PACKAGE_WORKERS).min(task_count.max(1))
}

pub(crate) fn read_plugin_spec(slug: String, manifest_path: PathBuf) -> Result<PluginBuildSpec> {
   let package_name = read_package_name(&manifest_path)?;
   let lib_name = read_lib_name(&manifest_path)?.unwrap_or_else(|| package_name.replace('-', "_"));
   validate_artifact_name(&lib_name, "library name")?;
   Ok(PluginBuildSpec {
      slug,
      manifest_path,
      package_name,
      lib_name,
   })
}

fn normalized_features(dep: &MetadataDependency) -> Vec<String> {
   let mut features = dep.features.clone();
   features.sort();
   features.dedup();
   features
}

fn package_feature_key(
   dependencies: &[MetadataDependency],
   divergent_deps: &BTreeSet<String>,
) -> DepFeatureKey {
   let mut key: DepFeatureKey = dependencies
      .iter()
      .filter(|dep| {
         dep.kind.is_none()
            && (dep.name.starts_with("phencord-") || divergent_deps.contains(&dep.name))
      })
      .map(|dep| {
         (
            dep.name.clone(),
            dep.uses_default_features,
            normalized_features(dep),
         )
      })
      .collect();
   key.sort();
   key
}

/// Resolves deterministic feature-isolated Cargo batch groups when
/// `specs.len() > 1`, `<workspace_root>/Cargo.toml` exists as a regular file,
/// all package names and ASCII case-insensitive library names are distinct, and
/// `cargo metadata` confirms every spec belongs to that workspace.
///
/// Grouping by `phencord-*` normal dependency feature sets plus any other
/// normal dependency whose requested `(uses_default_features, features)` set
/// diverges across the selected specs keeps batches minimal (2 today: `@0.1.0`
/// without `abi-v2` vs ABI v2/v3 with `abi-v2`) while preventing Cargo feature
/// unification from leaking features across plugins.
pub(crate) fn resolve_workspace_batches(
   workspace_root: &Path,
   specs: &[PluginBuildSpec],
) -> Option<Vec<Vec<usize>>> {
   if specs.len() <= 1 {
      return None;
   }
   let ws_manifest = workspace_root.join("Cargo.toml");
   match fs::symlink_metadata(&ws_manifest) {
      Ok(meta) if meta.file_type().is_file() => {},
      _ => return None,
   }

   let mut seen_packages = HashSet::with_capacity(specs.len());
   let mut seen_libs = HashSet::with_capacity(specs.len());
   for spec in specs {
      if !seen_packages.insert(spec.package_name.as_str()) {
         return None;
      }
      if !seen_libs.insert(spec.lib_name.to_ascii_lowercase()) {
         return None;
      }
   }

   let output = match Command::new(cargo_program())
      .arg("metadata")
      .arg("--no-deps")
      .arg("--format-version")
      .arg("1")
      .arg("--manifest-path")
      .arg(&ws_manifest)
      .output()
   {
      Ok(out) if out.status.success() => out,
      _ => return None,
   };

   let metadata: MetadataOutput = serde_json::from_slice(&output.stdout).ok()?;

   let mut members: HashMap<(PathBuf, String), Vec<MetadataDependency>> =
      HashMap::with_capacity(metadata.workspace_members.len());
   for pkg in metadata.packages {
      if !metadata.workspace_members.contains(&pkg.id) {
         continue;
      }
      if let Ok(canon) = fs::canonicalize(&pkg.manifest_path) {
         members.insert((canon, pkg.name), pkg.dependencies);
      }
   }

   let mut selected: Vec<(usize, &Vec<MetadataDependency>)> = Vec::with_capacity(specs.len());
   for (idx, spec) in specs.iter().enumerate() {
      let canon = fs::canonicalize(&spec.manifest_path).ok()?;
      let deps = members.get(&(canon, spec.package_name.clone()))?;
      selected.push((idx, deps));
   }

   let mut dep_requests: HashMap<&str, BTreeSet<(bool, Vec<String>)>> = HashMap::new();
   for (_, deps) in &selected {
      for dep in *deps {
         if dep.kind.is_none() {
            dep_requests
               .entry(dep.name.as_str())
               .or_default()
               .insert((dep.uses_default_features, normalized_features(dep)));
         }
      }
   }
   let divergent: BTreeSet<String> = dep_requests
      .into_iter()
      .filter(|(_, reqs)| reqs.len() > 1)
      .map(|(name, _)| name.to_owned())
      .collect();

   let mut groups: BTreeMap<DepFeatureKey, Vec<usize>> = BTreeMap::new();
   for (idx, deps) in selected {
      let key = package_feature_key(deps, &divergent);
      groups.entry(key).or_default().push(idx);
   }

   Some(groups.into_values().collect())
}

/// Keeps plugins built for size, dependencies included. The workspace has its
/// dependencies built for speed because of Wasmtime.
pub(crate) const DEPENDENCIES_FOR_SIZE: &str = r#"profile.release.package."*".opt-level="s""#;

fn build_workspace_batch(
   workspace_root: &Path,
   target_dir: &Path,
   specs: &[PluginBuildSpec],
   batch_indices: &[usize],
) -> Result<()> {
   let ws_manifest = workspace_root.join("Cargo.toml");
   let mut cmd = Command::new(cargo_program());
   cmd.arg("build")
      .arg("--release")
      .arg("--config")
      .arg(DEPENDENCIES_FOR_SIZE)
      .arg("--target")
      .arg(WASM_TARGET_TRIPLE)
      .arg("--manifest-path")
      .arg(&ws_manifest)
      .arg("--target-dir")
      .arg(target_dir);
   for &idx in batch_indices {
      cmd.arg("-p").arg(&specs[idx].package_name);
   }

   let output = cmd
      .output()
      .context("failed to spawn batched cargo build for wasm plugins")?;
   if !output.status.success() {
      let stderr = String::from_utf8_lossy(&output.stderr);
      bail!(
         "batched cargo build failed ({}):\n{}",
         output.status,
         stderr.trim()
      );
   }
   Ok(())
}

/// Runs `work` over indices `0..item_count` across up to `worker_cap` scoped
/// threads, keeping one worker-local state per thread and returning results in
/// ascending index order. If any worker or initializer fails, claiming stops
/// and the lowest-index error is returned deterministically.
pub(crate) fn run_parallel_indexed<T, S, Init, Work>(
   item_count: usize,
   worker_cap: usize,
   init_state: Init,
   work: Work,
) -> Result<Vec<T>>
where
   T: Send,
   Init: Fn() -> Result<S> + Sync,
   Work: Fn(&mut S, usize) -> Result<T> + Sync,
{
   if item_count == 0 {
      return Ok(Vec::new());
   }
   let workers = worker_cap.max(1).min(item_count);
   let next = AtomicUsize::new(0);
   let failed = AtomicBool::new(false);

   let mut collected: Vec<(usize, T)> = Vec::with_capacity(item_count);
   let mut errors: Vec<(usize, anyhow::Error)> = Vec::new();
   let mut panicked = false;

   thread::scope(|scope| {
      let mut handles = Vec::with_capacity(workers);
      for _ in 0..workers {
         handles.push(scope.spawn(|| {
            let mut state = match init_state() {
               Ok(s) => s,
               Err(err) => {
                  failed.store(true, Ordering::Relaxed);
                  return (Vec::new(), Some((usize::MAX, err)));
               },
            };
            let mut ok_items = Vec::new();
            let mut first_err: Option<(usize, anyhow::Error)> = None;
            loop {
               if failed.load(Ordering::Relaxed) {
                  break;
               }
               let idx = next.fetch_add(1, Ordering::Relaxed);
               if idx >= item_count {
                  break;
               }
               match work(&mut state, idx) {
                  Ok(val) => ok_items.push((idx, val)),
                  Err(err) => {
                     failed.store(true, Ordering::Relaxed);
                     first_err = Some((idx, err));
                     break;
                  },
               }
            }
            (ok_items, first_err)
         }));
      }

      for handle in handles {
         match handle.join() {
            Ok((mut ok_items, err)) => {
               collected.append(&mut ok_items);
               if let Some(err) = err {
                  errors.push(err);
               }
            },
            Err(_) => {
               panicked = true;
               failed.store(true, Ordering::Relaxed);
            },
         }
      }
   });

   if !errors.is_empty() {
      errors.sort_by_key(|(idx, _)| *idx);
      return Err(errors.remove(0).1);
   }
   if panicked {
      bail!("parallel wasm packaging worker thread panicked");
   }

   collected.sort_by_key(|(idx, _)| *idx);
   Ok(collected.into_iter().map(|(_, val)| val).collect())
}

fn package_spec_with_engine(
   engine: &wasmtime::Engine,
   spec: &PluginBuildSpec,
   out_dir: &Path,
   target_dir: &Path,
) -> Result<(PathBuf, ExtractedManifest)> {
   let core_path = target_dir
      .join(WASM_TARGET_TRIPLE)
      .join("release")
      .join(format!("{}.wasm", spec.lib_name));
   let core_bytes = fs::read(&core_path).with_context(|| {
      format!(
         "failed to read compiled core wasm at {}",
         core_path.display()
      )
   })?;
   let (component_bytes, manifest) = package_core_wasm_with_engine(engine, &core_bytes)
      .with_context(|| format!("failed to package component for `{}`", spec.package_name))?;
   let out_path = out_dir.join(format!("{}.wasm", spec.slug));
   write_atomic(&out_path, &component_bytes)?;
   Ok((out_path, manifest))
}

pub(crate) fn build_pilot_specs(
   workspace_root: &Path,
   out_dir: &Path,
   target_dir: &Path,
   candidates: Vec<(String, PathBuf)>,
) -> Result<Vec<(PathBuf, ExtractedManifest)>> {
   let mut specs = Vec::with_capacity(candidates.len());
   for (slug, manifest_path) in candidates {
      specs.push(read_plugin_spec(slug, manifest_path)?);
   }

   let mut results_any = if let Some(batches) = resolve_workspace_batches(workspace_root, &specs) {
      for batch_indices in &batches {
         build_workspace_batch(workspace_root, target_dir, &specs, batch_indices)?;
      }
      let workers = worker_count(specs.len());
      run_parallel_indexed(
         specs.len(),
         workers,
         build_manifest_engine,
         |engine, idx| package_spec_with_engine(engine, &specs[idx], out_dir, target_dir),
      )?
   } else {
      let mut out = Vec::with_capacity(specs.len());
      for spec in &specs {
         let (component_bytes, manifest) =
            build_crate_to_component_any(&spec.manifest_path, &spec.package_name, target_dir)?;
         let out_path = out_dir.join(format!("{}.wasm", spec.slug));
         write_atomic(&out_path, &component_bytes)?;
         out.push((out_path, manifest));
      }
      out
   };

   results_any.sort_by(|a, b| a.0.cmp(&b.0));
   Ok(results_any)
}
