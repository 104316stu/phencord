//! Unit tests for batched workspace builds and parallel component packaging.

use std::{
   collections::hash_map::RandomState,
   fs,
   hash::{
      BuildHasher,
      Hasher,
   },
   path::{
      Path,
      PathBuf,
   },
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
   thread,
   time::Duration,
};

use anyhow::bail;

use crate::{
   batch::{
      PluginBuildSpec,
      read_plugin_spec,
      resolve_workspace_batches,
      run_parallel_indexed,
      worker_count,
   },
   build_all_pilots,
};

fn temp_dir(label: &str) -> PathBuf {
   let nonce = RandomState::new().build_hasher().finish();
   let dir = std::env::temp_dir().join(format!(
      "phencord-wasm-batch-{label}-{}-{nonce:016x}",
      std::process::id()
   ));
   fs::create_dir_all(&dir).expect("create temp dir");
   dir
}

fn write_stub_crate(dir: &Path, pkg_name: &str, extra_deps: &str, lib_body: &str) -> PathBuf {
   fs::create_dir_all(dir.join("src")).expect("create src dir");
   let manifest = dir.join("Cargo.toml");
   fs::write(
      &manifest,
      format!(
         "[package]\nname = \"{pkg_name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n{extra_deps}"
      ),
   )
   .expect("write Cargo.toml");
   fs::write(dir.join("src/lib.rs"), lib_body).expect("write src/lib.rs");
   manifest
}

#[test]
fn worker_count_clamps_to_safe_bounds() {
   assert_eq!(worker_count(0), 1);
   assert_eq!(worker_count(1), 1);
   assert!(worker_count(4) >= 1 && worker_count(4) <= 4);
   assert!(worker_count(140) >= 1 && worker_count(140) <= 8);
}

#[test]
fn run_parallel_indexed_preserves_order_and_reuses_worker_state() {
   let item_count = 12usize;
   let inits = AtomicUsize::new(0);
   let out = run_parallel_indexed(
      item_count,
      4,
      || {
         let id = inits.fetch_add(1, Ordering::Relaxed);
         Ok(id)
      },
      |_worker_id, idx| {
         // Earlier indices take longer so completion order is reversed relative
         // to logical index order.
         let delay_ms = (item_count - idx) as u64 * 2;
         thread::sleep(Duration::from_millis(delay_ms));
         Ok(idx * 10)
      },
   )
   .expect("parallel run succeeds");

   let expected: Vec<usize> = (0..item_count).map(|i| i * 10).collect();
   assert_eq!(out, expected);
   assert!(inits.load(Ordering::Relaxed) <= 4);
}

#[test]
fn run_parallel_indexed_propagates_lowest_index_error_and_stops_claiming() {
   let claimed = AtomicUsize::new(0);
   let err = run_parallel_indexed(
      8,
      2,
      || Ok(()),
      |(), idx| {
         claimed.fetch_add(1, Ordering::Relaxed);
         if idx == 1 {
            thread::sleep(Duration::from_millis(15));
            bail!("failure-at-1");
         }
         if idx == 2 {
            bail!("failure-at-2");
         }
         Ok(idx)
      },
   )
   .expect_err("worker errors must propagate");
   assert_eq!(err.to_string(), "failure-at-1");
   assert!(
      claimed.load(Ordering::Relaxed) < 8,
      "workers should stop claiming once failure flag is set"
   );
}

#[test]
fn run_parallel_indexed_propagates_init_error() {
   let err = run_parallel_indexed(4, 2, || bail!("init-boom"), |(), idx| Ok(idx))
      .expect_err("initializer error must propagate");
   assert_eq!(err.to_string(), "init-boom");
}

#[test]
fn resolve_workspace_batches_isolates_features_and_handles_fallbacks() {
   let root = temp_dir("ws-check");
   fs::create_dir_all(root.join("dep-lib/src")).expect("create dep-lib dir");
   fs::write(
      root.join("dep-lib/Cargo.toml"),
      "[package]\nname = \"phencord-stub-dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nabi-v2 = []\n",
   )
   .expect("write dep-lib Cargo.toml");
   fs::write(root.join("dep-lib/src/lib.rs"), "").expect("write dep-lib lib.rs");

   let v1_a_manifest = write_stub_crate(
      &root.join("plugins/wasm/alpha"),
      "stub-alpha",
      "\n[dependencies]\nphencord-stub-dep = { path = \"../../../dep-lib\" }\n",
      "",
   );
   let v1_b_manifest = write_stub_crate(
      &root.join("plugins/wasm/beta"),
      "stub-beta",
      "\n[dependencies]\nphencord-stub-dep = { path = \"../../../dep-lib\" }\n",
      "",
   );
   let v2_manifest = write_stub_crate(
      &root.join("plugins/wasm/gamma"),
      "stub-gamma",
      "\n[dependencies]\nphencord-stub-dep = { path = \"../../../dep-lib\", features = [\"abi-v2\"] }\n",
      "",
   );
   let excluded_manifest =
      write_stub_crate(&root.join("plugins/wasm/excluded"), "stub-excluded", "", "");

   let alpha = read_plugin_spec("alpha".to_owned(), v1_a_manifest).expect("alpha spec");
   let beta = read_plugin_spec("beta".to_owned(), v1_b_manifest).expect("beta spec");
   let gamma = read_plugin_spec("gamma".to_owned(), v2_manifest).expect("gamma spec");
   let excluded =
      read_plugin_spec("excluded".to_owned(), excluded_manifest).expect("excluded spec");

   // No root Cargo.toml yet.
   assert!(resolve_workspace_batches(&root, &[alpha.clone(), beta.clone()]).is_none());

   fs::write(
      root.join("Cargo.toml"),
      "[workspace]\nresolver = \"2\"\nmembers = [\"dep-lib\", \"plugins/wasm/*\"]\nexclude = [\"plugins/wasm/excluded\"]\n",
   )
   .expect("write workspace Cargo.toml");

   // Single spec stays on single-crate path.
   assert!(resolve_workspace_batches(&root, std::slice::from_ref(&alpha)).is_none());
   // Excluded crate forces fallback.
   assert!(resolve_workspace_batches(&root, &[alpha.clone(), excluded]).is_none());
   // Duplicate package name forces fallback.
   let dup = PluginBuildSpec {
      slug:          "alpha-copy".to_owned(),
      manifest_path: alpha.manifest_path.clone(),
      package_name:  alpha.package_name.clone(),
      lib_name:      alpha.lib_name.clone(),
   };
   assert!(resolve_workspace_batches(&root, &[alpha.clone(), dup]).is_none());
   // Same-feature members batch together while differing features stay
   // isolated.
   let batches = resolve_workspace_batches(&root, &[alpha, beta, gamma])
      .expect("workspace members resolve into batches");
   assert_eq!(batches, vec![vec![0, 1], vec![2]]);

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn resolve_workspace_batches_splits_divergent_non_phencord_deps() {
   let root = temp_dir("divergent-non-phencord");
   fs::create_dir_all(root.join("phencord-dep/src")).expect("create phencord-dep dir");
   fs::write(
      root.join("phencord-dep/Cargo.toml"),
      "[package]\nname = \"phencord-stub-dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
   )
   .expect("write phencord-dep Cargo.toml");
   fs::write(root.join("phencord-dep/src/lib.rs"), "").expect("write phencord-dep lib.rs");

   fs::create_dir_all(root.join("third-party/src")).expect("create third-party dir");
   fs::write(
      root.join("third-party/Cargo.toml"),
      "[package]\nname = \"third-party-stub\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nfeat-a = []\nfeat-b = []\n",
   )
   .expect("write third-party Cargo.toml");
   fs::write(root.join("third-party/src/lib.rs"), "").expect("write third-party lib.rs");

   let alpha_manifest = write_stub_crate(
      &root.join("plugins/wasm/alpha"),
      "stub-alpha",
      "\n[dependencies]\nphencord-stub-dep = { path = \"../../../phencord-dep\" }\nthird-party-stub = { path = \"../../../third-party\", features = [\"feat-a\"] }\n",
      "",
   );
   let beta_manifest = write_stub_crate(
      &root.join("plugins/wasm/beta"),
      "stub-beta",
      "\n[dependencies]\nphencord-stub-dep = { path = \"../../../phencord-dep\" }\nthird-party-stub = { path = \"../../../third-party\", features = [\"feat-b\"] }\n",
      "",
   );
   fs::write(
      root.join("Cargo.toml"),
      "[workspace]\nresolver = \"2\"\nmembers = [\"phencord-dep\", \"third-party\", \"plugins/wasm/*\"]\n",
   )
   .expect("write workspace Cargo.toml");

   let alpha = read_plugin_spec("alpha".to_owned(), alpha_manifest).expect("alpha spec");
   let beta = read_plugin_spec("beta".to_owned(), beta_manifest).expect("beta spec");

   let batches = resolve_workspace_batches(&root, &[alpha, beta])
      .expect("workspace members resolve into batches");
   let _ = fs::remove_dir_all(&root);

   assert_eq!(batches, vec![vec![0], vec![1]]);
}

#[test]
fn resolve_workspace_batches_rejects_duplicate_lib_names() {
   let root = temp_dir("dup-lib-name");
   let a_manifest = write_stub_crate(&root.join("plugins/wasm/alpha"), "stub-alpha", "", "");
   let b_manifest = write_stub_crate(&root.join("plugins/wasm/beta"), "stub-beta", "", "");
   fs::write(
      root.join("Cargo.toml"),
      "[workspace]\nresolver = \"2\"\nmembers = [\"plugins/wasm/*\"]\n",
   )
   .expect("write workspace Cargo.toml");

   let alpha = PluginBuildSpec {
      slug:          "alpha".to_owned(),
      manifest_path: a_manifest,
      package_name:  "stub-alpha".to_owned(),
      lib_name:      "shared_lib".to_owned(),
   };
   let exact_dup = PluginBuildSpec {
      slug:          "beta".to_owned(),
      manifest_path: b_manifest.clone(),
      package_name:  "stub-beta".to_owned(),
      lib_name:      "shared_lib".to_owned(),
   };
   let case_dup = PluginBuildSpec {
      slug:          "beta".to_owned(),
      manifest_path: b_manifest.clone(),
      package_name:  "stub-beta".to_owned(),
      lib_name:      "Shared_Lib".to_owned(),
   };
   let distinct = PluginBuildSpec {
      slug:          "beta".to_owned(),
      manifest_path: b_manifest,
      package_name:  "stub-beta".to_owned(),
      lib_name:      "distinct_lib".to_owned(),
   };

   assert!(resolve_workspace_batches(&root, &[alpha.clone(), exact_dup]).is_none());
   assert!(resolve_workspace_batches(&root, &[alpha.clone(), case_dup]).is_none());
   let batches = resolve_workspace_batches(&root, &[alpha, distinct])
      .expect("distinct lib names should batch");
   let _ = fs::remove_dir_all(&root);

   assert_eq!(batches, vec![vec![0, 1]]);
}

#[test]
fn build_all_pilots_falls_back_cleanly_outside_workspace() {
   let root = temp_dir("non-ws-fallback");
   write_stub_crate(
      &root.join("plugins/wasm/alpha"),
      "fallback-alpha",
      "",
      "compile_error!(\"alpha-fallback-marker\");",
   );
   write_stub_crate(
      &root.join("plugins/wasm/beta"),
      "fallback-beta",
      "",
      "compile_error!(\"beta-fallback-marker\");",
   );

   let out = root.join("out");
   let target = root.join("target");
   let err = build_all_pilots(&root, &out, &target, None)
      .expect_err("stub crates with compile_error must fail");
   let msg = err.to_string();
   let _ = fs::remove_dir_all(&root);

   assert!(
      msg.contains("cargo build failed for `fallback-alpha`"),
      "expected sequential per-crate fallback error, got: {msg}"
   );
   assert!(
      msg.contains("alpha-fallback-marker"),
      "expected compiler diagnostic, got: {msg}"
   );
}
