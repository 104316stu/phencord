//! Offline 141-plugin availability table generator across Discord Phoenix
//! `phencord check --json` scan reports.

mod catalog;
mod eval;
mod eval_grants;
mod eval_rules;
mod render;
mod tests;

use std::{
   collections::BTreeMap,
   fs,
   path::Path,
};

pub(crate) use catalog::{
   BuiltInPlugin,
   PromisedMark,
   PromisedRow,
   load_catalog_from,
   repo_root,
};
pub(crate) use eval::{
   ExtraScan,
   PluginStatus,
   evaluate_plugin,
};
use phencord_sigscan::ScanReport;
pub(crate) use render::{
   render_json,
   render_markdown,
};
use serde::{
   Deserialize,
   Serialize,
};

use crate::plugins::availability::{
   ScanAvailability,
   TargetPlatform,
};

/// One supported target system evaluated in the plugin table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TargetSpec {
   pub(crate) id:       &'static str,
   pub(crate) label:    &'static str,
   pub(crate) platform: TargetPlatform,
}

/// The five Stable systems evaluated in canonical report order.
pub(crate) const TARGETS: &[TargetSpec] = &[
   TargetSpec {
      id:       "win-x64",
      label:    "Windows x64",
      platform: TargetPlatform::WINDOWS_X64,
   },
   TargetSpec {
      id:       "osx-arm64",
      label:    "macOS arm64",
      platform: TargetPlatform::MACOS_ARM64,
   },
   TargetSpec {
      id:       "osx-x64",
      label:    "macOS x64",
      platform: TargetPlatform::MACOS_X64,
   },
   TargetSpec {
      id:       "linux-x64",
      label:    "Linux x64",
      platform: TargetPlatform::LINUX_X64,
   },
   TargetSpec {
      id:       "win-arm64",
      label:    "Windows arm64",
      platform: TargetPlatform::WINDOWS_ARM64,
   },
];

/// Summary counts and core-section health for one evaluated system.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TargetSummary {
   pub(crate) id:           String,
   pub(crate) label:        String,
   pub(crate) works:        usize,
   pub(crate) partly:       usize,
   pub(crate) broken:       usize,
   pub(crate) promised:     Option<usize>,
   pub(crate) gpui_ok:      bool,
   pub(crate) gpui_err:     Option<String>,
   pub(crate) settings_ok:  bool,
   pub(crate) settings_err: Option<String>,
}

/// One row of the 141-plugin availability table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PluginRow {
   pub(crate) id:       String,
   pub(crate) name:     String,
   pub(crate) promised: PromisedRow,
   pub(crate) targets:  BTreeMap<String, PluginStatus>,
}

/// A plugin promised by `docs/PLUGINS.md` that evaluated to `Broken` on a
/// system.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PromisedFailure {
   pub(crate) target:      String,
   pub(crate) plugin_id:   String,
   pub(crate) plugin_name: String,
   pub(crate) promised:    PromisedMark,
   pub(crate) missing:     String,
}

/// Complete availability evaluation over a set of scan reports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AvailabilityTable {
   pub(crate) schema_version:    u32,
   pub(crate) plugin_count:      usize,
   pub(crate) targets:           Vec<TargetSummary>,
   pub(crate) promised_failures: Vec<PromisedFailure>,
   pub(crate) plugins:           Vec<PluginRow>,
}

/// Loads all available target scan reports from `dir`, accepting either
/// `report-<target>.json` or `<target>.json` filenames.
pub(crate) fn load_reports_from_dir(dir: &Path) -> Result<Vec<(TargetSpec, ScanReport)>, String> {
   let mut out = Vec::new();
   for &spec in TARGETS {
      let candidates = [
         dir.join(format!("report-{}.json", spec.id)),
         dir.join(format!("{}.json", spec.id)),
      ];
      let Some(path) = candidates.into_iter().find(|p| p.is_file()) else {
         continue;
      };
      let raw = fs::read_to_string(&path)
         .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
      let report: ScanReport = serde_json::from_str(&raw)
         .map_err(|e| format!("failed to parse {}: {e}", path.display()))?;
      out.push((spec, report));
   }
   if out.is_empty() {
      return Err(format!(
         "no scan report JSON files found in {} (expected report-<target>.json or <target>.json)",
         dir.display()
      ));
   }
   Ok(out)
}

/// Evaluates all plugins in `catalog` across all provided `(TargetSpec,
/// ScanReport)` pairs and records any promised plugin that is broken.
pub(crate) fn build_table(
   catalog: &[BuiltInPlugin],
   reports: &[(TargetSpec, ScanReport)],
) -> AvailabilityTable {
   let projected: Vec<(TargetSpec, ScanAvailability, ExtraScan, &ScanReport)> = reports
      .iter()
      .map(|(spec, rep)| {
         (
            *spec,
            ScanAvailability::from_report(rep),
            ExtraScan::from_report(rep),
            rep,
         )
      })
      .collect();

   let mut summaries: Vec<TargetSummary> = projected
      .iter()
      .map(|(spec, _, _, rep)| {
         let promised = if catalog
            .first()
            .and_then(|p| p.promised.for_target(spec.id))
            .is_some()
         {
            Some(
               catalog
                  .iter()
                  .filter(|p| {
                     p.promised
                        .for_target(spec.id)
                        .is_some_and(PromisedMark::is_promised)
                  })
                  .count(),
            )
         } else {
            None
         };
         TargetSummary {
            id: spec.id.to_owned(),
            label: spec.label.to_owned(),
            works: 0,
            partly: 0,
            broken: 0,
            promised,
            gpui_ok: rep.gpui.is_ok(),
            gpui_err: rep.gpui.as_ref().err().cloned(),
            settings_ok: rep.settings.is_ok(),
            settings_err: rep.settings.as_ref().err().cloned(),
         }
      })
      .collect();

   let mut rows = Vec::with_capacity(catalog.len());
   let mut promised_failures = Vec::new();

   for plugin in catalog {
      let mut by_target = BTreeMap::new();
      for (idx, (spec, scan, extra, _)) in projected.iter().enumerate() {
         let status = evaluate_plugin(plugin, spec.platform, scan, extra);
         match &status {
            PluginStatus::Works => summaries[idx].works += 1,
            PluginStatus::Partly { .. } => summaries[idx].partly += 1,
            PluginStatus::Broken { missing } => {
               summaries[idx].broken += 1;
               if let Some(mark) = plugin.promised.for_target(spec.id) {
                  if mark.is_promised() {
                     promised_failures.push(PromisedFailure {
                        target:      spec.id.to_owned(),
                        plugin_id:   plugin.id.clone(),
                        plugin_name: plugin.name.clone(),
                        promised:    mark,
                        missing:     missing.clone(),
                     });
                  }
               }
            },
         }
         by_target.insert(spec.id.to_owned(), status);
      }
      rows.push(PluginRow {
         id:       plugin.id.clone(),
         name:     plugin.name.clone(),
         promised: plugin.promised,
         targets:  by_target,
      });
   }

   AvailabilityTable {
      schema_version: 1,
      plugin_count: catalog.len(),
      targets: summaries,
      promised_failures,
      plugins: rows,
   }
}
