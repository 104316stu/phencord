//! Backup & Restore settings tab renderer.

use super::{
   actions::Action,
   builder::Builder,
   raw_div::RawDiv,
   style::{
      BtnSize,
      BtnVariant,
   },
};

pub(super) fn render_backup_page(b: &Builder, root: RawDiv) -> RawDiv {
   let export = b.push_button(
      b.h_row(10.0, false, true),
      b.button(
         "pc-bk-export",
         "Export Settings",
         BtnVariant::Primary,
         BtnSize::Md,
         Action::ExportSettings,
      ),
   );
   let root = b.push_div(
      root,
      b.page_section(
         "Export",
         "Saves your QuickCSS, theme links, wallpaper and plugin settings to one JSON file, for another device or a new installation.",
         export,
      ),
   );
   let mut import = b.v_stack(16.0);
   import = b.push_div(
      import,
      b.body_text("What you import takes the place of the settings you have now."),
   );
   import = b.push_div(
      import,
      b.buttons([(
         "pc-bk-import",
         "Import Settings",
         None,
         Action::ImportSettings,
      )]),
   );
   b.push_div(
      root,
      b.page_section(
         "Import",
         "Brings the settings back from such a file.",
         import,
      ),
   )
}
