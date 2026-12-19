//! Cross-platform Sunbird-compatible `.theme.css` parser, palette alias
//! expander, `@param` schema, element rules compiler/matcher, and Discord
//! Phoenix `ManaTheme` / `SemanticColors` engine.

#[forbid(unsafe_code)] pub mod aliases;
#[forbid(unsafe_code)] pub mod color;
#[forbid(unsafe_code)] pub mod css;
#[forbid(unsafe_code)] pub mod elements;
pub mod engine;
pub mod fonts;
#[forbid(unsafe_code)] pub mod params;
#[forbid(unsafe_code)] mod read;

pub use color::Color;
pub use css::{
   ModeSheet,
   ParsedTheme,
   ThemeBackdropOverride,
   ThemeMeta,
   ThemeMode,
   ThemeSheet,
   parse_meta_header,
   parse_theme_css,
   parse_theme_header,
   parse_theme_sheet,
};
pub use elements::{
   AlignVal,
   CornerRadii,
   EdgeLengths,
   ElementProblem,
   ElementRule,
   ElementRules,
   ElementStyle,
   FlexDir,
   FlexWrapVal,
   JustifyVal,
   LengthVal,
   MatchedDivStyles,
   OverflowVal,
   PathNode,
   PositionVal,
   RuleTarget,
};
pub use engine::{
   ThemeEngine,
   ThemeStateSnapshot,
};
pub use fonts::{
   FontFaceRule,
   FontFaceSrc,
   MAX_FONT_BYTES,
   MAX_FONT_FACES,
   extract_sfnt_families,
   parse_font_face_src,
   validate_font_rel_path,
};
pub use params::{
   ParamKind,
   ParamSpec,
   parse_params_header,
};
