//! Linux X11 / Wayland Vulkan backdrop backend.
//!
//! Decodes the wallpaper via `Wallpaper`; subsurface swapchain attachment
//! runs on native Linux desktop builds.

use anyhow::Result;
use phencord_common::BackdropConfig;

use crate::wallpaper::Wallpaper;

pub fn update(_wallpaper: Wallpaper, _config: BackdropConfig) -> Result<()> {
   log::info!(
      "backdrop(linux): decoded wallpaper ready; Vulkan subsurface backend pending native Linux testing"
   );
   crate::set_drawn(false);
   Ok(())
}

pub fn disable() {
   crate::set_drawn(false);
}
