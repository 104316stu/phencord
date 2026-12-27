//! The H.264 encoder of Windows, and where its pictures go.

use std::sync::{
   Arc,
   Mutex,
   PoisonError,
};

use windows::{
   Win32::{
      Foundation::E_FAIL,
      Graphics::Direct3D11::{
         D3D11_BIND_RENDER_TARGET,
         D3D11_BIND_VIDEO_ENCODER,
         D3D11_USAGE_DEFAULT,
      },
      Media::MediaFoundation::*,
   },
   core::{
      Error,
      GUID,
      Interface,
      Ref,
      Result,
      implement,
   },
};

use super::{
   kept::Kept,
   mp4::{
      self,
      Picture,
   },
};

pub(super) const SIZE: (u32, u32) = (1920, 1080);
const BITRATE: u32 = 8_000_000;
pub(super) const FPS: u32 = 60;
/// Pictures that wait for the encoder. More of them are left out.
pub(super) const WAITING: usize = 6;

#[implement(IMFSampleGrabberSinkCallback)]
struct Grabber {
   kept: Arc<Mutex<Kept>>,
}

impl IMFClockStateSink_Impl for Grabber_Impl {
   fn OnClockStart(&self, _: i64, _: i64) -> Result<()> {
      Ok(())
   }

   fn OnClockStop(&self, _: i64) -> Result<()> {
      Ok(())
   }

   fn OnClockPause(&self, _: i64) -> Result<()> {
      Ok(())
   }

   fn OnClockRestart(&self, _: i64) -> Result<()> {
      Ok(())
   }

   fn OnClockSetRate(&self, _: i64, _: f32) -> Result<()> {
      Ok(())
   }
}

impl IMFSampleGrabberSinkCallback_Impl for Grabber_Impl {
   fn OnSetPresentationClock(&self, _: Ref<'_, IMFPresentationClock>) -> Result<()> {
      Ok(())
   }

   fn OnProcessSample(
      &self,
      _: *const GUID,
      _: u32,
      time: i64,
      _: i64,
      data: *const u8,
      len: u32,
   ) -> Result<()> {
      if data.is_null() {
         return Ok(());
      }
      // SAFETY: The encoder lends its picture for this call.
      let data: Arc<[u8]> = unsafe { std::slice::from_raw_parts(data, len as usize) }.into();
      self
         .kept
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .push(Picture {
            time,
            key: mp4::is_key(&data),
            data,
         });
      Ok(())
   }

   fn OnShutdown(&self) -> Result<()> {
      Ok(())
   }
}

fn pair(high: u32, low: u32) -> u64 {
   (u64::from(high) << 32) | u64::from(low)
}

fn attributes(of: &[(&GUID, u32)]) -> Result<IMFAttributes> {
   let mut made = None;
   // SAFETY: Plain calls into Media Foundation.
   unsafe {
      MFCreateAttributes(&raw mut made, of.len() as u32)?;
      let made = made.ok_or(Error::from(E_FAIL))?;
      for (key, value) in of {
         made.SetUINT32(*key, *value)?;
      }
      Ok(made)
   }
}

fn video_type(sub: &GUID) -> Result<IMFMediaType> {
   // SAFETY: Plain calls into Media Foundation.
   unsafe {
      let made = MFCreateMediaType()?;
      made.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
      made.SetGUID(&MF_MT_SUBTYPE, sub)?;
      made.SetUINT64(&MF_MT_FRAME_SIZE, pair(SIZE.0, SIZE.1))?;
      made.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS, 1))?;
      made.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
      made.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
      Ok(made)
   }
}

/// Where the encoder's work goes, and the encoder.
pub(super) fn writer(
   manager: &IMFDXGIDeviceManager,
   kept: &Arc<Mutex<Kept>>,
) -> Result<(IMFSinkWriter, IMFMediaSink)> {
   // SAFETY: Plain calls into Media Foundation.
   unsafe {
      let encoded = video_type(&MFVideoFormat_H264)?;
      encoded.SetUINT32(&MF_MT_AVG_BITRATE, BITRATE)?;
      encoded.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
      let grabber: IMFSampleGrabberSinkCallback = Grabber {
         kept: Arc::clone(kept),
      }
      .into();
      let activate = MFCreateSampleGrabberSinkActivate(&encoded, &grabber)?;
      activate.SetUINT32(&MF_SAMPLEGRABBERSINK_IGNORE_CLOCK, 1)?;
      let sink: IMFMediaSink = activate.ActivateObject()?;

      let how = attributes(&[
         (&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1),
         (&MF_SINK_WRITER_DISABLE_THROTTLING, 1),
      ])?;
      how.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, manager)?;
      let writer = MFCreateSinkWriterFromMediaSink(&sink, &how)?;
      // One key picture each second, so a clip begins where it should.
      let encoding = attributes(&[
         (&CODECAPI_AVEncMPVGOPSize, FPS),
         (&CODECAPI_AVEncMPVDefaultBPictureCount, 0),
         (
            &CODECAPI_AVEncCommonRateControlMode,
            eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32,
         ),
         (&CODECAPI_AVEncCommonMeanBitRate, BITRATE),
         (&CODECAPI_AVEncCommonMaxBitRate, BITRATE * 3 / 2),
      ])?;
      writer.SetInputMediaType(0, &video_type(&MFVideoFormat_NV12)?, &encoding)?;
      writer.BeginWriting()?;
      Ok((writer, sink))
   }
}

pub(super) fn allocator(manager: &IMFDXGIDeviceManager) -> Result<IMFVideoSampleAllocatorEx> {
   let mut made: Option<IMFVideoSampleAllocatorEx> = None;
   // SAFETY: Plain calls into Media Foundation, which writes the interface
   // that was asked for.
   unsafe {
      MFCreateVideoSampleAllocatorEx(
         &IMFVideoSampleAllocatorEx::IID,
         (&raw mut made).cast::<*mut core::ffi::c_void>(),
      )?;
      let made = made.ok_or(Error::from(E_FAIL))?;
      made.SetDirectXManager(manager)?;
      let how = attributes(&[
         (
            &MF_SA_D3D11_BINDFLAGS,
            (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0) as u32,
         ),
         (&MF_SA_D3D11_USAGE, D3D11_USAGE_DEFAULT.0 as u32),
      ])?;
      made.InitializeSampleAllocatorEx(
         4,
         WAITING as u32 * 2,
         &how,
         &video_type(&MFVideoFormat_NV12)?,
      )?;
      Ok(made)
   }
}
