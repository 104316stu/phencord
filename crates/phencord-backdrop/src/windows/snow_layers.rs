//! DirectComposition falling snow layers on Windows.
//!
//! Each flake is an [`IDCompositionVisual`] animated entirely inside DWM
//! (`AddCubic` + `AddRepeat` for its fall and its turn), so Discord's process
//! does zero work per frame. The wind is one matrix for all of them. When
//! Discord is in the background, animations are replaced with constant values
//! at the pause instant and resumed from that exact phase when Discord returns
//! to the front.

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
            DCOMPOSITION_BORDER_MODE_HARD,
            DCompositionCreateDevice,
            IDCompositionAnimation,
            IDCompositionDevice,
            IDCompositionRectangleClip,
            IDCompositionRotateTransform,
            IDCompositionSurface,
            IDCompositionTarget,
            IDCompositionVisual,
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
   LEAN,
   RepeatLinear,
   SnowClock,
   kind_bitmap,
};
use crate::snow::{
   Field,
   KINDS,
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

struct FlakeVisual {
   spec:   FlakeSpec,
   visual: IDCompositionVisual,
   rotate: IDCompositionRotateTransform,
}

impl FlakeVisual {
   fn apply(&self, dcomp: &IDCompositionDevice, elapsed: f64, running: bool) -> Result<()> {
      // SAFETY: `visual` and `rotate` are live COM interfaces that belong to
      // `dcomp`, on the backdrop worker thread.
      unsafe {
         if running {
            let fall = build_repeat_anim(dcomp, &self.spec.offset_y_anim(elapsed))?;
            let turn = build_repeat_anim(dcomp, &self.spec.turn_anim(elapsed))?;
            self.visual.SetOffsetY(&fall)?;
            self.rotate.SetAngle(&turn)
         } else {
            let pose = self.spec.pose_at(elapsed);
            self.visual.SetOffsetY2(pose.offset_y)?;
            self.rotate.SetAngle2(pose.angle_deg)
         }
      }
   }
}

/// Live DirectComposition device, target, sprite surfaces, and flake visuals
/// attached to the backdrop `HWND`.
pub(super) struct SnowLayers {
   d3d_device:   ID3D11Device,
   d3d_context:  ID3D11DeviceContext,
   dcomp:        IDCompositionDevice,
   target:       IDCompositionTarget,
   /// As large as the window.
   root:         IDCompositionVisual,
   edge:         IDCompositionRectangleClip,
   /// Holds all flakes, and the wind leans it.
   wind:         IDCompositionVisual,
   hwnd:         usize,
   key:          SceneKey,
   field:        Option<Field>,
   surfaces_dpi: u32,
   surfaces:     [IDCompositionSurface; KINDS.len()],
   sides:        [u32; KINDS.len()],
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
      let (dcomp, target, root, edge, wind) = unsafe {
         let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
         let target = dcomp.CreateTargetForHwnd(HWND(hwnd), true)?;
         let root = dcomp.CreateVisual()?;
         root.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
         // The sprites have a clear border, DWM does not have to soften them.
         root.SetBorderMode(DCOMPOSITION_BORDER_MODE_HARD)?;
         let edge = dcomp.CreateRectangleClip()?;
         edge.SetLeft2(0.0)?;
         edge.SetTop2(0.0)?;
         root.SetClip(&edge)?;
         let wind = dcomp.CreateVisual()?;
         let lean = dcomp.CreateMatrixTransform()?;
         let (row, column, part) = LEAN;
         lean.SetMatrixElement2(row, column, part)?;
         wind.SetTransform(&lean)?;
         root.AddVisual(&wind, false, None::<&IDCompositionVisual>)?;
         target.SetRoot(&root)?;
         (dcomp, target, root, edge, wind)
      };
      let (surfaces, sides) = build_surfaces(&dcomp, &d3d_context, key.scale())?;
      let mut layers = Self {
         d3d_device,
         d3d_context,
         dcomp,
         target,
         root,
         edge,
         wind,
         hwnd: hwnd as usize,
         key,
         field: None,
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
      if self.key.dpi != key.dpi || self.field != key.field() {
         return self.rebuild_scene(key, running);
      }
      if self.key == key && self.clock.is_running() == running {
         return Ok(());
      }
      self.fit(key)?;
      if self.clock.is_running() != running {
         self.move_flakes(running)?;
      }
      // SAFETY: Commits everything that changed on the owning thread.
      unsafe { self.dcomp.Commit() }
   }

   /// Shows as much of the snow as fits into the window.
   fn fit(&mut self, key: SceneKey) -> Result<()> {
      // SAFETY: `edge` belongs to `self.dcomp`, on the owning thread.
      unsafe {
         self.edge.SetRight2(key.width_px as f32)?;
         self.edge.SetBottom2(key.height_px as f32)?;
      }
      self.key = key;
      Ok(())
   }

   /// Lets all flakes go on from where they are, or stops them there.
   fn move_flakes(&mut self, running: bool) -> Result<()> {
      let elapsed = self.clock.go_on(Instant::now(), running);
      self
         .flakes
         .iter()
         .try_for_each(|flake| flake.apply(&self.dcomp, elapsed, running))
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
      // SAFETY: `self.wind` belongs to `self.dcomp`.
      unsafe { self.wind.RemoveAllVisuals()? };
      self.flakes.clear();
      self.field = key.field();
      for fall in self.field.into_iter().flat_map(Field::flakes) {
         let spec = FlakeSpec::from_fall(&fall, key.scale(), self.sides[fall.kind]);
         let flake = build_flake(&self.dcomp, &self.surfaces[fall.kind], spec)?;
         // SAFETY: Appends `flake.visual` above previous flakes so closer kinds
         // sit in front of distant ones.
         unsafe {
            self
               .wind
               .AddVisual(&flake.visual, false, None::<&IDCompositionVisual>)?;
         }
         self.flakes.push(flake);
      }
      self.fit(key)?;
      self.move_flakes(running)?;
      // SAFETY: Publishes the complete visual tree atomically to DWM.
      unsafe { self.dcomp.Commit() }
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
) -> Result<([IDCompositionSurface; KINDS.len()], [u32; KINDS.len()])> {
   let mut surfaces = Vec::with_capacity(KINDS.len());
   let mut sides = [0u32; KINDS.len()];
   for (idx, kind) in KINDS.iter().enumerate() {
      let (side, pixels) = kind_bitmap(kind, scale);
      let surface = upload_surface(dcomp, context, side, &pixels)?;
      surfaces.push(surface);
      sides[idx] = side;
   }
   let surfaces: [IDCompositionSurface; KINDS.len()] =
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
) -> Result<FlakeVisual> {
   // SAFETY: The created visual and its transform belong to `dcomp` and are
   // configured on the owning thread before `Commit`.
   unsafe {
      let visual = dcomp.CreateVisual()?;
      visual.SetContent(surface)?;
      visual.SetOffsetX2(spec.offset_x)?;
      let rotate = dcomp.CreateRotateTransform()?;
      rotate.SetCenterX2(spec.center[0])?;
      rotate.SetCenterY2(spec.center[1])?;
      visual.SetTransform(&rotate)?;
      Ok(FlakeVisual {
         spec,
         visual,
         rotate,
      })
   }
}

#[cfg(test)]
#[path = "snow_layers_tests.rs"]
mod tests;
