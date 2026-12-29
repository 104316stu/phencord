//! Markdown and JSON formatters for the 142-plugin availability table.

#![forbid(unsafe_code)]

use std::fmt::Write as _;

use super::{
   AvailabilityTable,
   PluginStatus,
};

fn escape_md_cell(raw: &str) -> String {
   raw.replace('|', "\\|").replace('\n', " ")
}

fn short_cell(status: &PluginStatus) -> String {
   match status {
      PluginStatus::Works => "works".to_owned(),
      PluginStatus::Partly { reason } => format!("partly: {}", escape_md_cell(reason)),
      PluginStatus::Broken { missing } => format!("broken: {}", escape_md_cell(missing)),
   }
}

/// Renders the availability table as pretty-printed JSON.
pub(crate) fn render_json(table: &AvailabilityTable) -> Result<String, String> {
   let mut text = serde_json::to_string_pretty(table)
      .map_err(|e| format!("failed to serialize plugin table JSON: {e}"))?;
   text.push('\n');
   Ok(text)
}

/// Renders a concise summary plus the full 142-plugin matrix in Markdown for
/// GitHub step summaries and artifacts.
pub(crate) fn render_markdown(table: &AvailabilityTable) -> String {
   let mut out = String::new();
   let _ = writeln!(
      out,
      "### Plugin Availability ({} plugins)\n",
      table.plugin_count
   );
   let _ = writeln!(
      out,
      "| System | Works | Partly | Broken | Working / Promised | Core sections |"
   );
   let _ = writeln!(out, "|---|---:|---:|---:|---:|---|");
   for t in &table.targets {
      let working = t.works + t.partly;
      let prom = match t.promised {
         Some(p) => format!("{working} / {p}"),
         None => format!("{working} / -"),
      };
      let mut issues = Vec::new();
      if !t.gpui_ok {
         let msg = t.gpui_err.as_deref().unwrap_or("failed");
         issues.push(format!("gpui: {}", escape_md_cell(msg)));
      }
      if !t.settings_ok {
         let msg = t.settings_err.as_deref().unwrap_or("failed");
         issues.push(format!("settings: {}", escape_md_cell(msg)));
      }
      let core = if issues.is_empty() {
         "ok".to_owned()
      } else {
         issues.join("; ")
      };
      let _ = writeln!(
         out,
         "| {} (`{}`) | {} | {} | {} | {} | {} |",
         t.label, t.id, t.works, t.partly, t.broken, prom, core
      );
   }

   if !table.promised_failures.is_empty() {
      let _ = writeln!(
         out,
         "\n#### Promised plugins broken ({})\n",
         table.promised_failures.len()
      );
      let _ = writeln!(out, "| System | Plugin | Promised | Missing |");
      let _ = writeln!(out, "|---|---|---|---|");
      for fail in &table.promised_failures {
         let _ = writeln!(
            out,
            "| `{}` | {} (`{}`) | {} | {} |",
            fail.target,
            escape_md_cell(&fail.plugin_name),
            fail.plugin_id,
            fail.promised.as_str(),
            escape_md_cell(&fail.missing)
         );
      }
   } else {
      let _ = writeln!(
         out,
         "\nAll promised plugins work or partly work on every checked system."
      );
   }

   let _ = writeln!(
      out,
      "\n<details>\n<summary>All {} plugins by system</summary>\n",
      table.plugin_count
   );
   let _ = write!(out, "| Plugin |");
   for t in &table.targets {
      let _ = write!(out, " {} |", t.label);
   }
   let _ = writeln!(out);
   let _ = write!(out, "|---|");
   for _ in &table.targets {
      let _ = write!(out, "---|");
   }
   let _ = writeln!(out);
   for row in &table.plugins {
      let _ = write!(out, "| {} |", escape_md_cell(&row.name));
      for t in &table.targets {
         let cell = row
            .targets
            .get(&t.id)
            .map(short_cell)
            .unwrap_or_else(|| "-".to_owned());
         let _ = write!(out, " {cell} |");
      }
      let _ = writeln!(out);
   }
   let _ = writeln!(out, "\n</details>");
   out
}
