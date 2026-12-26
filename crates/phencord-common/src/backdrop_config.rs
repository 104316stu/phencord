use serde::{
   Deserialize,
   Serialize,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackdropFit {
   #[default]
   Cover,
   Contain,
   Stretch,
}

fn default_true() -> bool {
   true
}

fn is_true(v: &bool) -> bool {
   *v
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackdropConfig {
   pub enabled:         bool,
   /// Path relative to Phencord home (e.g. "backgrounds/wallpaper.jpg") or
   /// absolute path.
   pub image:           Option<String>,
   /// Dim overlay alpha in 0.0..=1.0 (higher = darker tint over image for
   /// readability).
   pub dim:             f32,
   /// UI surface opacity override in 0.0..=1.0 when backdrop is active.
   pub surface_opacity: f32,
   /// Blur radius in pixels (0 = sharp).
   pub blur:            f32,
   pub fit:             BackdropFit,
   /// Snow falls in front of the picture.
   #[serde(skip_serializing_if = "std::ops::Not::not")]
   pub snow:            bool,
   /// Snow lies on panel edges for themes using `-phencord-effect: snow`.
   #[serde(default = "default_true", skip_serializing_if = "is_true")]
   pub lying_snow:      bool,
}

impl Default for BackdropConfig {
   fn default() -> Self {
      Self {
         enabled:         false,
         image:           None,
         dim:             0.35,
         surface_opacity: 0.72,
         blur:            0.0,
         fit:             BackdropFit::Cover,
         snow:            false,
         lying_snow:      true,
      }
   }
}

impl BackdropConfig {
   /// Whether there is a picture to show at all.
   pub fn has_picture(&self) -> bool {
      self
         .image
         .as_deref()
         .is_some_and(|image| !image.trim().is_empty())
   }

   pub(crate) fn sanitize(&mut self) {
      let usual = Self::default();
      let within = |value: f32, usual: f32, low, high| {
         if value.is_finite() {
            value.clamp(low, high)
         } else {
            usual
         }
      };
      self.dim = within(self.dim, usual.dim, 0.0, 1.0);
      self.surface_opacity = within(self.surface_opacity, usual.surface_opacity, 0.1, 1.0);
      self.blur = within(self.blur, usual.blur, 0.0, 64.0);
   }
}

/// What the user changed about the wallpaper of one theme. It wins over what
/// the theme says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackdropTweak {
   /// With the picture or colors only.
   pub shown:           Option<bool>,
   pub dim:             Option<f32>,
   pub surface_opacity: Option<f32>,
   pub blur:            Option<f32>,
   pub fit:             Option<BackdropFit>,
   pub snow:            Option<bool>,
   #[serde(default, skip_serializing_if = "Option::is_none")]
   pub lying_snow:      Option<bool>,
}

impl BackdropTweak {
   pub fn apply(&self, backdrop: &mut BackdropConfig) {
      if let Some(shown) = self.shown {
         backdrop.enabled = shown && backdrop.has_picture();
      }
      backdrop.dim = self.dim.unwrap_or(backdrop.dim);
      backdrop.surface_opacity = self.surface_opacity.unwrap_or(backdrop.surface_opacity);
      backdrop.blur = self.blur.unwrap_or(backdrop.blur);
      backdrop.fit = self.fit.unwrap_or(backdrop.fit);
      backdrop.snow = self.snow.unwrap_or(backdrop.snow);
      backdrop.lying_snow = self.lying_snow.unwrap_or(backdrop.lying_snow);
   }

   pub(super) fn sanitize(&mut self) {
      let within = |value: Option<f32>, low, high| {
         value
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(low, high))
      };
      self.dim = within(self.dim, 0.0, 1.0);
      self.surface_opacity = within(self.surface_opacity, 0.1, 1.0);
      self.blur = within(self.blur, 0.0, 64.0);
   }
}

/// One setting of the wallpaper.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BackdropChange {
   Shown(bool),
   Dim(f32),
   SurfaceOpacity(f32),
   Blur(f32),
   Fit(BackdropFit),
   Snow(bool),
   LyingSnow(bool),
}
