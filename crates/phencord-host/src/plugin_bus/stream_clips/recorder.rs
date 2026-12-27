//! Encodes the pictures of one stream on the graphics card.
//!
//! Discord hands over each picture as a texture that can be shared. It is
//! opened on a device of our own, brought to one size and given to the H.264
//! encoder of Windows, so nothing of it passes through the processor.

use std::{
   collections::HashMap,
   mem::ManuallyDrop,
   sync::{
      Arc,
      Mutex,
      mpsc,
   },
   thread::JoinHandle,
   time::Instant,
};

use windows::{
   Win32::{
      Foundation::{
         CloseHandle,
         CompareObjectHandles,
         DUPLICATE_SAME_ACCESS,
         DuplicateHandle,
         E_FAIL,
         HANDLE,
         HMODULE,
         RECT,
      },
      Graphics::{
         Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
         Direct3D11::*,
         Dxgi::{
            Common::{
               DXGI_FORMAT_NV12,
               DXGI_RATIONAL,
               DXGI_SAMPLE_DESC,
            },
            CreateDXGIFactory1,
            IDXGIFactory1,
         },
      },
      Media::MediaFoundation::*,
      System::{
         Com::{
            COINIT_MULTITHREADED,
            CoInitializeEx,
         },
         Threading::GetCurrentProcess,
      },
   },
   core::{
      Error,
      Interface,
      Result,
   },
};

use super::{
   encoder::{
      FPS,
      SIZE,
      WAITING,
      allocator,
      writer,
   },
   kept::Kept,
};

/// Discord uses a handful of textures in turns.
const MAX_OPEN: usize = 32;
/// A texture bound to one of these can be scaled.
const SCALABLE: u32 =
   (D3D11_BIND_DECODER.0 | D3D11_BIND_VIDEO_ENCODER.0 | D3D11_BIND_RENDER_TARGET.0) as u32;

/// A picture as Discord shows it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shown {
   pub handle: usize,
   pub slice:  u32,
   pub size:   (u32, u32),
}

/// Media Foundation and a device with multithread protection may be used from
/// any thread.
struct AnyThread<T>(T);
// SAFETY: See above. Only such objects are put in here.
unsafe impl<T> Send for AnyThread<T> {}

/// A handle of our own to the same texture. Discord may close its one, and
/// Windows then gives the number to another texture.
pub(super) struct Copy(usize);

impl Copy {
   /// `None` for a handle of the older sort, which stays as long as its
   /// texture.
   pub(super) fn of(handle: usize) -> Option<Self> {
      let mut copy = HANDLE::default();
      // SAFETY: A handle that can't be copied is refused.
      unsafe {
         let own = GetCurrentProcess();
         DuplicateHandle(
            own,
            HANDLE(handle as *mut _),
            own,
            &raw mut copy,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
         )
         .ok()?;
      }
      Some(Self(copy.0 as usize))
   }

   pub(super) fn handle(&self) -> usize {
      self.0
   }

   fn is_same(&self, handle: usize) -> bool {
      // SAFETY: Only compares, and refuses what isn't a handle.
      unsafe { CompareObjectHandles(HANDLE(self.0 as *mut _), HANDLE(handle as *mut _)) }.as_bool()
   }
}

impl Drop for Copy {
   fn drop(&mut self) {
      // SAFETY: Made above, and nothing else knows it.
      let _ = unsafe { CloseHandle(HANDLE(self.0 as *mut _)) };
   }
}

struct Opened {
   texture: ID3D11Texture2D,
   desc:    D3D11_TEXTURE2D_DESC,
   copy:    Option<Copy>,
}

type Scaler = (
   (u32, u32),
   ID3D11VideoProcessorEnumerator,
   ID3D11VideoProcessor,
);

pub(super) struct Recorder {
   device:    ID3D11Device1,
   video:     ID3D11VideoDevice,
   context:   ID3D11DeviceContext,
   scaling:   ID3D11VideoContext,
   allocator: IMFVideoSampleAllocatorEx,
   open:      HashMap<usize, Opened>,
   /// Where a picture lies that can't be scaled from its own texture.
   between:   Option<(ID3D11Texture2D, D3D11_TEXTURE2D_DESC)>,
   scaler:    Option<Scaler>,
   queue:     Option<mpsc::SyncSender<AnyThread<IMFSample>>>,
   worker:    Option<JoinHandle<()>>,
   /// The picture that was taken last.
   last:      Option<(ID3D11Texture2D, u32)>,
   started:   Instant,
   kept:      Arc<Mutex<Kept>>,
}

// SAFETY: See `AnyThread`. The recorder is only used behind a lock.
unsafe impl Send for Recorder {}

fn open(device: &ID3D11Device1, handle: usize) -> Result<ID3D11Texture2D> {
   let handle = HANDLE(handle as *mut _);
   // SAFETY: A handle that isn't one of a texture is refused. There are two
   // sorts, and each call only takes one of them.
   unsafe {
      device.OpenSharedResource1(handle).or_else(|_| {
         let mut texture: Option<ID3D11Texture2D> = None;
         device.OpenSharedResource(handle, &raw mut texture)?;
         texture.ok_or(E_FAIL.into())
      })
   }
}

/// A device on the graphics card the texture is on.
fn device_of(handle: usize) -> Result<(ID3D11Device1, ID3D11DeviceContext)> {
   // SAFETY: Plain calls that create objects of our own.
   unsafe {
      let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
      for number in 0.. {
         let Ok(adapter) = factory.EnumAdapters1(number) else {
            break;
         };
         let (mut device, mut context) = (None, None);
         let made = D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            Some(&raw mut context),
         );
         let (Ok(()), Some(device), Some(context)) = (made, device, context) else {
            continue;
         };
         let device: ID3D11Device1 = device.cast()?;
         if open(&device, handle).is_ok() {
            let _ = context
               .cast::<ID3D11Multithread>()?
               .SetMultithreadProtected(true);
            return Ok((device, context));
         }
      }
   }
   Err(E_FAIL.into())
}

impl Recorder {
   /// Takes a while, so not for Discord's own thread.
   pub(super) fn new(handle: usize, seconds: u32) -> Result<Self> {
      // SAFETY: Plain calls that create objects of our own.
      unsafe {
         let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
         MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
         let (device, context) = device_of(handle)?;
         let (mut token, mut manager) = (0, None);
         MFCreateDXGIDeviceManager(&raw mut token, &raw mut manager)?;
         let manager = manager.ok_or(Error::from(E_FAIL))?;
         manager.ResetDevice(&device, token)?;

         let kept = Arc::new(Mutex::new(Kept::new(seconds)));
         let to = AnyThread(writer(&manager, &kept)?);
         let (queue, work) = mpsc::sync_channel::<AnyThread<IMFSample>>(WAITING);
         let worker = std::thread::Builder::new()
            .name("phencord-stream-clips".to_owned())
            .spawn(move || {
               let whole = to;
               let (writer, sink) = whole.0;
               let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
               for sample in work {
                  if let Err(error) = writer.WriteSample(0, &sample.0) {
                     log::warn!("streamClips: the encoder stopped: {error}");
                     break;
                  }
               }
               let _ = writer.Finalize();
               let _ = sink.Shutdown();
            })
            .map_err(|_| Error::from(E_FAIL))?;
         Ok(Self {
            video: device.cast()?,
            scaling: context.cast()?,
            allocator: allocator(&manager)?,
            device,
            context,
            open: HashMap::new(),
            between: None,
            scaler: None,
            queue: Some(queue),
            worker: Some(worker),
            last: None,
            started: Instant::now(),
            kept,
         })
      }
   }

   pub(super) fn kept(&self) -> &Mutex<Kept> {
      &self.kept
   }

   fn scaler(&mut self, from: (u32, u32)) -> Result<Scaler> {
      if let Some(scaler) = self.scaler.as_ref().filter(|scaler| scaler.0 == from) {
         return Ok(scaler.clone());
      }
      let rate = DXGI_RATIONAL {
         Numerator:   FPS,
         Denominator: 1,
      };
      let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
         InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
         InputFrameRate:   rate,
         InputWidth:       from.0,
         InputHeight:      from.1,
         OutputFrameRate:  rate,
         OutputWidth:      SIZE.0,
         OutputHeight:     SIZE.1,
         Usage:            D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
      };
      // SAFETY: Plain calls that create objects of our own.
      let made = unsafe {
         let kinds = self
            .video
            .CreateVideoProcessorEnumerator(&raw const content)?;
         let processor = self.video.CreateVideoProcessor(&kinds, 0)?;
         self
            .scaling
            .VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
         (from, kinds, processor)
      };
      self.scaler = Some(made.clone());
      Ok(made)
   }

   /// The texture behind the handle, opened once.
   fn opened(&mut self, handle: usize) -> Result<(ID3D11Texture2D, D3D11_TEXTURE2D_DESC)> {
      if let Some(opened) = self.open.get(&handle) {
         if opened.copy.as_ref().is_none_or(|copy| copy.is_same(handle)) {
            return Ok((opened.texture.clone(), opened.desc));
         }
      }
      if self.open.len() >= MAX_OPEN {
         self.open.clear();
      }
      let texture = open(&self.device, handle)?;
      let mut desc = D3D11_TEXTURE2D_DESC::default();
      // SAFETY: Writes the description there.
      unsafe { texture.GetDesc(&raw mut desc) };
      if self.open.is_empty() {
         log::info!(
            "streamClips: textures of {}x{}, format {}, {} slices, bound {:#x}, shared {:#x}",
            desc.Width,
            desc.Height,
            desc.Format.0,
            desc.ArraySize,
            desc.BindFlags,
            desc.MiscFlags
         );
      }
      self.open.insert(handle, Opened {
         texture: texture.clone(),
         desc,
         copy: Copy::of(handle),
      });
      Ok((texture, desc))
   }

   /// A texture the picture can be scaled from, and its slice there. Most of
   /// Discord's can only be drawn, so the picture is copied on the card.
   fn scalable(
      &mut self,
      texture: ID3D11Texture2D,
      desc: &D3D11_TEXTURE2D_DESC,
      slice: u32,
   ) -> Result<(ID3D11Texture2D, u32)> {
      let slice = slice.min(desc.ArraySize.saturating_sub(1));
      if desc.BindFlags & SCALABLE != 0 {
         return Ok((texture, slice));
      }
      let wanted = D3D11_TEXTURE2D_DESC {
         MipLevels: 1,
         ArraySize: 1,
         Usage: D3D11_USAGE_DEFAULT,
         BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
         CPUAccessFlags: 0,
         MiscFlags: 0,
         ..*desc
      };
      let to = match &self.between {
         Some((to, had)) if *had == wanted => to.clone(),
         _ => {
            let mut made = None;
            // SAFETY: A plain call that creates a texture of our own.
            unsafe {
               self
                  .device
                  .CreateTexture2D(&raw const wanted, None, Some(&raw mut made))?;
            }
            let made: ID3D11Texture2D = made.ok_or(Error::from(E_FAIL))?;
            self.between = Some((made.clone(), wanted));
            made
         },
      };
      // SAFETY: Both have the same size and format.
      unsafe {
         self.context.CopySubresourceRegion(
            &to,
            0,
            0,
            0,
            0,
            &texture,
            slice * desc.MipLevels,
            None,
         );
      }
      Ok((to, 0))
   }

   /// Takes the picture that is in the texture now. Left out if the encoder
   /// is behind.
   pub(super) fn take(&mut self, shown: Shown) -> Result<()> {
      let (texture, desc) = self.opened(shown.handle)?;
      let (_, kinds, processor) = self.scaler((desc.Width, desc.Height))?;
      let (texture, slice) = self.scalable(texture, &desc, shown.slice)?;
      let size = (shown.size.0.min(desc.Width), shown.size.1.min(desc.Height));
      // SAFETY: Every object belongs to the device of this recorder, and what
      // the calls point to lives until they return.
      unsafe {
         let Ok(sample) = self.allocator.AllocateSample() else {
            return Ok(());
         };
         let whole = sample.GetBufferByIndex(0)?;
         whole.SetCurrentLength(whole.cast::<IMF2DBuffer>()?.GetContiguousLength()?)?;
         let buffer: IMFDXGIBuffer = whole.cast()?;
         let mut target: Option<ID3D11Texture2D> = None;
         buffer.GetResource(
            &ID3D11Texture2D::IID,
            (&raw mut target).cast::<*mut core::ffi::c_void>(),
         )?;
         let target = target.ok_or(Error::from(E_FAIL))?;
         let index = buffer.GetSubresourceIndex()?;
         self.scale(
            (&texture, slice, size),
            (&target, index),
            (&kinds, &processor),
         )?;
         self.context.Flush();
         self.last = Some((target, index));

         sample.SetSampleTime((self.started.elapsed().as_nanos() / 100) as i64)?;
         sample.SetSampleDuration(10_000_000 / i64::from(FPS))?;
         if let Some(queue) = &self.queue {
            let _ = queue.try_send(AnyThread(sample));
         }
      }
      Ok(())
   }

   unsafe fn scale(
      &self,
      (from, slice, size): (&ID3D11Texture2D, u32, (u32, u32)),
      (target, index): (&ID3D11Texture2D, u32),
      (kinds, processor): (&ID3D11VideoProcessorEnumerator, &ID3D11VideoProcessor),
   ) -> Result<()> {
      let to_view = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
         ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
         Anonymous:     D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
            Texture2DArray: D3D11_TEX2D_ARRAY_VPOV {
               MipSlice:        0,
               FirstArraySlice: index,
               ArraySize:       1,
            },
         },
      };
      let from_view = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
         FourCC:        0,
         ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
         Anonymous:     D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_VPIV {
               MipSlice:   0,
               ArraySlice: slice,
            },
         },
      };
      let (source, place) = (rect(0, 0, size), fit(size));
      let (mut output, mut input) = (None, None);
      // SAFETY: See `take`.
      unsafe {
         self.video.CreateVideoProcessorOutputView(
            target,
            kinds,
            &raw const to_view,
            Some(&raw mut output),
         )?;
         self.video.CreateVideoProcessorInputView(
            from,
            kinds,
            &raw const from_view,
            Some(&raw mut input),
         )?;
         let output: ID3D11VideoProcessorOutputView = output.ok_or(Error::from(E_FAIL))?;
         self.scaling.VideoProcessorSetStreamSourceRect(
            processor,
            0,
            true,
            Some(&raw const source),
         );
         self
            .scaling
            .VideoProcessorSetStreamDestRect(processor, 0, true, Some(&raw const place));
         let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(input),
            ..Default::default()
         };
         let done =
            self
               .scaling
               .VideoProcessorBlt(processor, &output, 0, std::slice::from_ref(&stream));
         ManuallyDrop::drop(&mut stream.pInputSurface);
         done
      }
   }

   /// The last picture as NV12 rows without gaps.
   pub(super) fn last_picture(&self) -> Result<Vec<u8>> {
      let (texture, index) = self.last.as_ref().ok_or(Error::from(E_FAIL))?;
      let desc = D3D11_TEXTURE2D_DESC {
         Width: SIZE.0,
         Height: SIZE.1,
         MipLevels: 1,
         ArraySize: 1,
         Format: DXGI_FORMAT_NV12,
         SampleDesc: DXGI_SAMPLE_DESC {
            Count:   1,
            Quality: 0,
         },
         Usage: D3D11_USAGE_STAGING,
         CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
         ..Default::default()
      };
      let mut copy = None;
      let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
      let (width, rows) = (SIZE.0 as usize, SIZE.1 as usize * 3 / 2);
      let mut out = Vec::with_capacity(width * rows);
      // SAFETY: The copy has as many rows of `RowPitch` bytes as are read, and
      // stays mapped until then.
      unsafe {
         self
            .device
            .CreateTexture2D(&raw const desc, None, Some(&raw mut copy))?;
         let copy: ID3D11Texture2D = copy.ok_or(Error::from(E_FAIL))?;
         self
            .context
            .CopySubresourceRegion(&copy, 0, 0, 0, 0, texture, *index, None);
         self
            .context
            .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))?;
         for row in 0..rows {
            let start = mapped
               .pData
               .cast::<u8>()
               .add(row * mapped.RowPitch as usize);
            out.extend_from_slice(std::slice::from_raw_parts(start, width));
         }
         self.context.Unmap(&copy, 0);
      }
      Ok(out)
   }
}

impl Drop for Recorder {
   fn drop(&mut self) {
      self.queue = None;
      if let Some(worker) = self.worker.take() {
         let _ = worker.join();
      }
   }
}

fn rect(left: u32, top: u32, (width, height): (u32, u32)) -> RECT {
   RECT {
      left:   left as i32,
      top:    top as i32,
      right:  (left + width) as i32,
      bottom: (top + height) as i32,
   }
}

/// The largest place for a picture of this size, in the middle.
fn fit((width, height): (u32, u32)) -> RECT {
   let (width, height) = (width.max(1), height.max(1));
   let place = if width * SIZE.1 >= height * SIZE.0 {
      (SIZE.0, (SIZE.0 * height / width) & !1)
   } else {
      ((SIZE.1 * width / height) & !1, SIZE.1)
   };
   let place = (place.0.max(2), place.1.max(2));
   rect(
      ((SIZE.0 - place.0) / 2) & !1,
      ((SIZE.1 - place.1) / 2) & !1,
      place,
   )
}

#[cfg(test)]
#[path = "recorder_tests.rs"]
mod tests;
