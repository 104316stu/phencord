//! DirectComposition falling snow layers on Windows.
//!
//! Each flake is an [`IDCompositionVisual`] animated entirely inside DWM
//! (`AddCubic` + `AddRepeat` for fall/wind/spin, `AddSinusoidal` for swing), so
//! Discord's process does zero work per frame. When Discord is in the
//! background, animations are replaced with constant values at the pause
//! instant and resumed from that exact phase when Discord returns to the front.

use std::{
   ffi::c_void,
   time::Instant,
};

use windows::{
   Win32::{
      Foundation::{
         E_FAIL,
         HMODULE,
         HWND,
         POINT,
      },
      Graphics::{
         Direct3D::{
            D3D_DRIVER_TYPE_HARDWARE,
            D3D_DRIVER_TYPE_WARP,
         },
         Direct3D11::{
            D3D11_BOX,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            D3D11_SDK_VERSION,
            D3D11CreateDevice,
            ID3D11Device,
            ID3D11DeviceContext,
            ID3D11Resource,
            ID3D11Texture2D,
         },
         DirectComposition::{
            DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR,
            DCOMPOSITION_BORDER_MODE_SOFT,
            DCompositionCreateDevice,
            IDCompositionAnimation,
            IDCompositionDevice,
            IDCompositionRotateTransform,
            IDCompositionSurface,
            IDCompositionTarget,
            IDCompositionTransform,
            IDCompositionTranslateTransform,
            IDCompositionVisual,
            IDCompositionVisual3,
         },
         Dxgi::{
            Common::{
               DXGI_ALPHA_MODE_PREMULTIPLIED,
               DXGI_FORMAT_B8G8R8A8_UNORM,
            },
            DXGI_ERROR_DEVICE_REMOVED,
            IDXGIDevice,
         },
      },
   },
   core::{
      Error,
      Interface,
      Result,
   },
};

pub(super) use super::snow_math::SceneKey;
use super::snow_math::{
   FlakeSpec,
   RepeatLinear,
   Sinusoidal,
   SnowClock,
   kind_bitmap,
};
use crate::snow::{
   KINDS,
   snowfall,
};

fn build_repeat_anim(
   dcomp: &IDCompositionDevice,
   linear: &RepeatLinear,
) -> Result<IDCompositionAnimation> {
   // SAFETY: `dcomp` is live and segment offsets are strictly increasing with
   // `repeat_at >= repeat_span > 0`.
   unsafe {
      let anim = dcomp.CreateAnimation()?;
      anim.AddCubic(
         linear.first.begin_offset,
         linear.first.c0,
         linear.first.c1,
         0.0,
         0.0,
      )?;
      if let Some(cycle) = linear.cycle {
         anim.AddCubic(cycle.begin_offset, cycle.c0, cycle.c1, 0.0, 0.0)?;
      }
      anim.AddRepeat(linear.repeat_at, linear.repeat_span)?;
      Ok(anim)
   }
}

fn build_sin_anim(dcomp: &IDCompositionDevice, sin: &Sinusoidal) -> Result<IDCompositionAnimation> {
   // SAFETY: `dcomp` is live and all parameters are finite.
   unsafe {
      let anim = dcomp.CreateAnimation()?;
      anim.AddSinusoidal(0.0, sin.bias, sin.amplitude, sin.frequency, sin.phase_deg)?;
      Ok(anim)
   }
}

struct FlakeVisual {
   spec:      FlakeSpec,
   visual:    IDCompositionVisual,
   translate: IDCompositionTranslateTransform,
   rotate:    Option<IDCompositionRotateTransform>,
}

impl FlakeVisual {
   fn apply_running(&self, dcomp: &IDCompositionDevice, elapsed: f64) -> Result<()> {
      let ox = build_repeat_anim(dcomp, &self.spec.offset_x_anim(elapsed))?;
      let oy = build_repeat_anim(dcomp, &self.spec.offset_y_anim(elapsed))?;
      let sw = build_sin_anim(dcomp, &self.spec.swing_anim(elapsed))?;
      // SAFETY: `visual`, `translate`, and `rotate` belong to `dcomp`.
      unsafe {
         self.visual.SetOffsetX(&ox)?;
         self.visual.SetOffsetY(&oy)?;
         self.translate.SetOffsetX(&sw)?;
         if let (Some(rot), Some(spin)) = (&self.rotate, self.spec.spin_anim(elapsed)) {
            let anim = build_repeat_anim(dcomp, &spin)?;
            rot.SetAngle(&anim)?;
         }
      }
      Ok(())
   }

   fn apply_paused(&self, elapsed: f64) -> Result<()> {
      let pose = self.spec.pose_at(elapsed);
      // SAFETY: `visual`, `translate`, and `rotate` are live COM interfaces on
      // the backdrop worker thread.
      unsafe {
         self.visual.SetOffsetX2(pose.offset_x)?;
         self.visual.SetOffsetY2(pose.offset_y)?;
         self.translate.SetOffsetX2(pose.swing_x)?;
         if let (Some(rot), Some(angle)) = (&self.rotate, pose.angle_deg) {
            rot.SetAngle2(angle)?;
         }
      }
      Ok(())
   }
}

/// Live DirectComposition device, target, sprite surfaces, and flake visuals
/// attached to the backdrop `HWND`.
pub(super) struct SnowLayers {
   d3d_device:   ID3D11Device,
   d3d_context:  ID3D11DeviceContext,
   dcomp:        IDCompositionDevice,
   target:       IDCompositionTarget,
   root:         IDCompositionVisual,
   hwnd:         usize,
   key:          SceneKey,
   surfaces_dpi: u32,
   surfaces:     [IDCompositionSurface; 4],
   sides:        [u32; 4],
   flakes:       Vec<FlakeVisual>,
   clock:        SnowClock,
}

impl SnowLayers {
   /// Initializes D3D11 + DirectComposition and attaches a topmost visual tree
   /// to `hwnd`.
   ///
   /// # Safety
   /// `hwnd` must be a live window owned by the calling thread.
   pub(super) unsafe fn create(hwnd: *mut c_void, key: SceneKey, running: bool) -> Result<Self> {
      let (d3d_device, d3d_context) = create_d3d_device()?;
      let dxgi: IDXGIDevice = d3d_device.cast()?;
      // SAFETY: `dxgi` is a live `IDXGIDevice`; `hwnd` is a live window per
      // caller contract.
      let (dcomp, target, root) = unsafe {
         let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
         let target = dcomp.CreateTargetForHwnd(HWND(hwnd), true)?;
         let root = dcomp.CreateVisual()?;
         root.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
         root.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
         target.SetRoot(&root)?;
         (dcomp, target, root)
      };
      let (surfaces, sides) = build_surfaces(&dcomp, &d3d_context, key.scale())?;
      let mut layers = Self {
         d3d_device,
         d3d_context,
         dcomp,
         target,
         root,
         hwnd: hwnd as usize,
         key,
         surfaces_dpi: key.dpi,
         surfaces,
         sides,
         flakes: Vec::new(),
         clock: SnowClock::default(),
      };
      layers.rebuild_scene(key, running)?;
      Ok(layers)
   }

   /// Updates device health, window geometry/DPI, or pause/resume state. Does
   /// zero work when nothing changed.
   ///
   /// # Safety
   /// `hwnd` must be a live window owned by the calling thread.
   pub(super) unsafe fn sync(
      &mut self,
      hwnd: *mut c_void,
      key: SceneKey,
      running: bool,
   ) -> Result<()> {
      self.check_device()?;
      if self.hwnd != hwnd as usize {
         // SAFETY: `hwnd` is a live window owned by the calling thread.
         let target = unsafe { self.dcomp.CreateTargetForHwnd(HWND(hwnd), true)? };
         // SAFETY: `self.root` is owned by `self.dcomp`. A layer hangs on one
         // window only, and the old one may be gone, so its answer says
         // nothing.
         unsafe {
            let _ = self.target.SetRoot(None::<&IDCompositionVisual>);
            target.SetRoot(&self.root)?;
         }
         self.target = target;
         self.hwnd = hwnd as usize;
         return self.rebuild_scene(key, running);
      }
      if self.key != key {
         return self.rebuild_scene(key, running);
      }
      if self.clock.is_running() != running {
         if running {
            if let Some(elapsed) = self.clock.resume(Instant::now()) {
               for flake in &self.flakes {
                  flake.apply_running(&self.dcomp, elapsed)?;
               }
               // SAFETY: Commits batched animation updates on the owning
               // thread.
               unsafe { self.dcomp.Commit()? };
            }
         } else if let Some(elapsed) = self.clock.pause(Instant::now()) {
            for flake in &self.flakes {
               flake.apply_paused(elapsed)?;
            }
            // SAFETY: Commits batched static pause values on the owning thread.
            unsafe { self.dcomp.Commit()? };
         }
      }
      Ok(())
   }

   fn check_device(&self) -> Result<()> {
      // SAFETY: Queries device health on the owning worker thread.
      unsafe {
         if !self.dcomp.CheckDeviceState()?.as_bool() {
            return Err(Error::from(DXGI_ERROR_DEVICE_REMOVED));
         }
         self.d3d_device.GetDeviceRemovedReason()?;
      }
      Ok(())
   }

   fn rebuild_scene(&mut self, key: SceneKey, running: bool) -> Result<()> {
      if self.surfaces_dpi != key.dpi {
         let (surfaces, sides) = build_surfaces(&self.dcomp, &self.d3d_context, key.scale())?;
         self.surfaces = surfaces;
         self.sides = sides;
         self.surfaces_dpi = key.dpi;
      }
      // SAFETY: `self.root` and `clip` belong to `self.dcomp`.
      unsafe {
         self.root.RemoveAllVisuals()?;
         let clip = self.dcomp.CreateRectangleClip()?;
         clip.SetLeft2(0.0)?;
         clip.SetTop2(0.0)?;
         clip.SetRight2(key.width_px as f32)?;
         clip.SetBottom2(key.height_px as f32)?;
         self.root.SetClip(&clip)?;
      }
      self.flakes.clear();
      let scale = key.scale();
      let (w_pts, h_pts) = key.size_pts();
      for fall in snowfall(w_pts, h_pts) {
         let spec = FlakeSpec::from_fall(&fall, scale, self.sides[fall.kind]);
         let flake = build_flake(&self.dcomp, &self.surfaces[fall.kind], spec, running)?;
         // SAFETY: Appends `flake.visual` above previous flakes so closer kinds
         // sit in front of distant ones.
         unsafe {
            self
               .root
               .AddVisual(&flake.visual, false, None::<&IDCompositionVisual>)?;
         }
         self.flakes.push(flake);
      }
      // SAFETY: Publishes the complete visual tree atomically to DWM.
      unsafe { self.dcomp.Commit()? };
      self.key = key;
      self.clock.reset(Instant::now(), running);
      Ok(())
   }
}

impl Drop for SnowLayers {
   fn drop(&mut self) {
      // SAFETY: Detaches the visual tree from the HWND and flushes one commit
      // so DWM stops compositing snow immediately when turned off or hidden.
      unsafe {
         let _ = self.root.RemoveAllVisuals();
         let _ = self.target.SetRoot(None::<&IDCompositionVisual>);
         let _ = self.dcomp.Commit();
      }
   }
}

fn create_d3d_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
   let mut last_err = None;
   for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
      let mut device = None;
      let mut context = None;
      // SAFETY: Standard D3D11 device creation with null adapter, explicit
      // driver type, BGRA support flag, and valid out-pointers.
      let res = unsafe {
         D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
         )
      };
      match (res, device, context) {
         (Ok(()), Some(dev), Some(ctx)) => return Ok((dev, ctx)),
         (Err(err), ..) => last_err = Some(err),
         _ => {},
      }
   }
   Err(last_err.unwrap_or_else(|| Error::from(E_FAIL)))
}

fn build_surfaces(
   dcomp: &IDCompositionDevice,
   context: &ID3D11DeviceContext,
   scale: f32,
) -> Result<([IDCompositionSurface; 4], [u32; 4])> {
   let mut surfaces = Vec::with_capacity(KINDS.len());
   let mut sides = [0u32; 4];
   for (idx, kind) in KINDS.iter().enumerate() {
      let (side, pixels) = kind_bitmap(kind, scale);
      let surface = upload_surface(dcomp, context, side, &pixels)?;
      surfaces.push(surface);
      sides[idx] = side;
   }
   let surfaces: [IDCompositionSurface; 4] =
      surfaces.try_into().map_err(|_| Error::from(E_FAIL))?;
   Ok((surfaces, sides))
}

fn upload_surface(
   dcomp: &IDCompositionDevice,
   context: &ID3D11DeviceContext,
   side: u32,
   pixels: &[u8],
) -> Result<IDCompositionSurface> {
   // SAFETY: Creates a premultiplied BGRA surface and uploads `pixels`
   // (`side * side * 4` bytes) into the `BeginDraw` sub-rectangle at `offset`.
   unsafe {
      let surface = dcomp.CreateSurface(
         side,
         side,
         DXGI_FORMAT_B8G8R8A8_UNORM,
         DXGI_ALPHA_MODE_PREMULTIPLIED,
      )?;
      let mut offset = POINT::default();
      let tex: ID3D11Texture2D = surface.BeginDraw(None, &mut offset)?;
      let cast_res: Result<ID3D11Resource> = tex.cast();
      match cast_res {
         Ok(resource) => {
            let dst = D3D11_BOX {
               left:   offset.x as u32,
               top:    offset.y as u32,
               front:  0,
               right:  offset.x as u32 + side,
               bottom: offset.y as u32 + side,
               back:   1,
            };
            context.UpdateSubresource(
               &resource,
               0,
               Some(&dst),
               pixels.as_ptr().cast(),
               side * 4,
               side * side * 4,
            );
            drop(resource);
            drop(tex);
            surface.EndDraw()?;
            Ok(surface)
         },
         Err(err) => {
            drop(tex);
            let _ = surface.EndDraw();
            Err(err)
         },
      }
   }
}

fn build_flake(
   dcomp: &IDCompositionDevice,
   surface: &IDCompositionSurface,
   spec: FlakeSpec,
   running: bool,
) -> Result<FlakeVisual> {
   // SAFETY: All created visuals, transforms, and effects belong to `dcomp` and
   // are configured on the owning thread before `Commit`.
   let flake = unsafe {
      let visual = dcomp.CreateVisual()?;
      visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
      visual.SetContent(surface)?;
      if let Ok(v3) = visual.cast::<IDCompositionVisual3>() {
         v3.SetOpacity2(spec.alpha)?;
      } else {
         let effect = dcomp.CreateEffectGroup()?;
         effect.SetOpacity2(spec.alpha)?;
         visual.SetEffect(&effect)?;
      }

      let scale_tf = dcomp.CreateScaleTransform()?;
      scale_tf.SetCenterX2(spec.half)?;
      scale_tf.SetCenterY2(spec.half)?;
      scale_tf.SetScaleX2(spec.scale_ratio)?;
      scale_tf.SetScaleY2(spec.scale_ratio)?;

      let translate = dcomp.CreateTranslateTransform()?;
      translate.SetOffsetY2(-spec.half)?;

      let (rotate, group) = if spec.spin != 0.0 {
         let rot = dcomp.CreateRotateTransform()?;
         rot.SetCenterX2(spec.half)?;
         rot.SetCenterY2(spec.half)?;
         let list: [Option<IDCompositionTransform>; 3] = [
            Some(rot.cast()?),
            Some(scale_tf.cast()?),
            Some(translate.cast()?),
         ];
         let grp = dcomp.CreateTransformGroup(&list)?;
         (Some(rot), grp)
      } else {
         let list: [Option<IDCompositionTransform>; 2] =
            [Some(scale_tf.cast()?), Some(translate.cast()?)];
         let grp = dcomp.CreateTransformGroup(&list)?;
         (None, grp)
      };
      visual.SetTransform(&group)?;

      FlakeVisual {
         spec,
         visual,
         translate,
         rotate,
      }
   };
   if running {
      flake.apply_running(dcomp, 0.0)?;
   } else {
      flake.apply_paused(0.0)?;
   }
   Ok(flake)
}

#[cfg(test)]
#[path = "snow_layers_tests.rs"]
mod tests;
