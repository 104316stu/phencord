#![forbid(unsafe_code)]
//! Validation and mode-aware collection for `@font-face` blocks.

use crate::{
   css::{
      ModeMask,
      SheetCollector,
   },
   fonts::{
      FontFaceRule,
      MAX_FONT_FACES,
      parse_font_face_family,
      parse_font_face_src,
   },
   read::{
      BlockItem,
      Statement,
   },
};

pub(super) fn collect_font_face(
   collector: &mut SheetCollector,
   prelude: &str,
   line: usize,
   block: Option<&[BlockItem]>,
   mask: ModeMask,
   file: &str,
) {
   let trimmed_prelude = prelude.trim();
   if !trimmed_prelude.is_empty() {
      collector.push_problem(
         mask,
         file,
         line,
         format!("unexpected prelude '{trimmed_prelude}' in @font-face"),
      );
      return;
   }
   let Some(items) = block else {
      collector.push_problem(mask, file, line, "@font-face requires a declaration block");
      return;
   };
   let mut family = None;
   let mut src = None;
   let mut invalid = false;

   for item in items {
      match item {
         BlockItem::Decl(d) => {
            match d.name.to_ascii_lowercase().as_str() {
               "font-family" => {
                  match parse_font_face_family(&d.value) {
                     Ok(f) => family = Some(f),
                     Err(why) => {
                        invalid = true;
                        collector.push_problem(
                           mask,
                           file,
                           d.line,
                           format!("invalid @font-face font-family: {why}"),
                        );
                     },
                  }
               },
               "src" => {
                  match parse_font_face_src(&d.value) {
                     Ok(s) => src = Some(s),
                     Err(why) => {
                        invalid = true;
                        collector.push_problem(
                           mask,
                           file,
                           d.line,
                           format!("invalid @font-face src: {why}"),
                        );
                     },
                  }
               },
               _ => {
                  collector.push_problem(
                     mask,
                     file,
                     d.line,
                     format!("unsupported @font-face descriptor '{}' (ignored)", d.name),
                  );
               },
            }
         },
         BlockItem::Stmt(Statement::Rule { line: sl, .. } | Statement::AtRule { line: sl, .. }) => {
            collector.push_problem(
               mask,
               file,
               *sl,
               "nested statements inside @font-face are not supported",
            );
         },
      }
   }

   if invalid {
      return;
   }
   let Some(family) = family else {
      collector.push_problem(mask, file, line, "@font-face is missing font-family");
      return;
   };
   let Some(src) = src else {
      collector.push_problem(mask, file, line, "@font-face is missing src");
      return;
   };

   push_font_face_for_mode(
      collector,
      mask.dark,
      ModeMask::DARK,
      true,
      file,
      line,
      &family,
      &src,
   );
   push_font_face_for_mode(
      collector,
      mask.light,
      ModeMask::LIGHT,
      false,
      file,
      line,
      &family,
      &src,
   );
}

#[allow(clippy::too_many_arguments)]
fn push_font_face_for_mode(
   collector: &mut SheetCollector,
   enabled: bool,
   mode_mask: ModeMask,
   is_dark: bool,
   file: &str,
   line: usize,
   family: &str,
   src: &crate::fonts::FontFaceSrc,
) {
   if !enabled {
      return;
   }
   let (faces, reported) = if is_dark {
      (
         &mut collector.dark_font_faces,
         &mut collector.dark_font_limit_reported,
      )
   } else {
      (
         &mut collector.light_font_faces,
         &mut collector.light_font_limit_reported,
      )
   };
   if faces.len() >= MAX_FONT_FACES {
      if !*reported {
         *reported = true;
         collector.push_problem(
            mode_mask,
            file,
            line,
            format!("exceeded {MAX_FONT_FACES} @font-face limit"),
         );
      }
   } else {
      faces.push(FontFaceRule {
         family: family.to_owned(),
         src: src.clone(),
         line,
      });
   }
}
