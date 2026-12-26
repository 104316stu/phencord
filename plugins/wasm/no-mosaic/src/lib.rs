//! `noMosaic` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

#[cfg(test)] mod tests;

use phencord_sdk::{
   ClientUiPolicyPatch,
   Cx,
   CxV2,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
};

/// Dynamic CSS matching native
/// `ui_rendering_b::mosaic_onboarding_forum::NoMosaicPlugin`.
pub const NO_MOSAIC_CSS: &str = "\
:root { --phencord-no-mosaic: 1; }\n\
[class*=\"mediaAttachmentsContainer\"] [class*=\"oneByOneGrid\"],\n\
[class*=\"mediaAttachmentsContainer\"] [class*=\"twoByTwoGrid\"],\n\
[class*=\"mediaAttachmentsContainer\"] [class*=\"threeByThreeGrid\"],\n\
[class*=\"mediaAttachmentsContainer\"] [class*=\"imageGrid\"] {\n\
  display: flex !important;\n\
  flex-direction: column !important;\n\
  gap: 8px !important;\n\
  grid-template-columns: none !important;\n\
  max-width: 550px !important;\n\
}\n\
[class*=\"mediaAttachmentsContainer\"] [class*=\"imageWrapper\"],\n\
[class*=\"mediaAttachmentsContainer\"] [class*=\"mosaicItem\"] {\n\
  width: auto !important;\n\
  height: auto !important;\n\
  max-width: 550px !important;\n\
  aspect-ratio: auto !important;\n\
  overflow: visible !important;\n\
}\n\
[class*=\"mediaAttachmentsContainer\"] img {\n\
  object-fit: contain !important;\n\
  width: auto !important;\n\
  height: auto !important;\n\
  max-height: 350px !important;\n\
}\n";

/// Shows pictures one below the other via both `ClientUiPolicyPatch::NoMosaic`
/// and dynamic CSS.
#[phencord_sdk::plugin_v2(
    id = "noMosaic",
    name = "NoMosaic",
    description = "Shows the pictures in a message one below the other, uncropped, instead of tiling them",
    authors = ["aerosstube"],
    tags = ["Media", "Appearance", "Chat"],
    needs = [DynamicTheme],
    needs_v2 = [ClientUiPolicy],
)]
#[derive(Default)]
pub struct NoMosaicPlugin;

impl Plugin for NoMosaicPlugin {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      NoMosaicPlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for NoMosaicPlugin {
   fn manifest_v2() -> PluginManifestV2 {
      NoMosaicPlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui().set_css(NO_MOSAIC_CSS)?;
      cx.system()
         .set_client_ui_policy(&ClientUiPolicyPatch::NoMosaic(true))?;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      let _ = cx.ui().clear_css();
      let _ = cx
         .system()
         .set_client_ui_policy(&ClientUiPolicyPatch::NoMosaic(false));
   }
}
