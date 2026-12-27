use windows::Win32::Graphics::{
   Direct3D::D3D_DRIVER_TYPE_HARDWARE,
   Dxgi::{
      DXGI_SHARED_RESOURCE_READ,
      DXGI_SHARED_RESOURCE_WRITE,
      IDXGIAdapter,
      IDXGIResource1,
   },
};

use super::{
   super::mp4,
   *,
};

#[test]
fn pictures_keep_their_shape() {
   let sides = |size| {
      let place = fit(size);
      (place.left, place.top, place.right, place.bottom)
   };
   assert_eq!(sides((1280, 720)), (0, 0, 1920, 1080));
   assert_eq!(sides((1080, 1080)), (420, 0, 1500, 1080));
   assert_eq!(sides((2560, 1080)), (0, 134, 1920, 944));
   assert_eq!(sides((0, 0)), (420, 0, 1500, 1080));
}

/// Records pictures of its own. Machines without a graphics card or without
/// an encoder have nothing to test here.
#[test]
fn records_a_shared_texture() {
   records(D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_DECODER.0);
}

/// Discord's own can't be scaled as they are.
#[test]
fn records_a_texture_that_is_only_for_drawing() {
   records(D3D11_BIND_SHADER_RESOURCE.0);
}

fn records(bound: i32) {
   let (mut device, mut context) = (None, None);
   // SAFETY: Plain calls that create objects of the test.
   unsafe {
      let made = D3D11CreateDevice(
         None::<&IDXGIAdapter>,
         D3D_DRIVER_TYPE_HARDWARE,
         HMODULE::default(),
         D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
         None,
         D3D11_SDK_VERSION,
         Some(&raw mut device),
         None,
         Some(&raw mut context),
      );
      let (Ok(()), Some(device), Some(context)) = (made, device, context) else {
         return;
      };
      let desc = D3D11_TEXTURE2D_DESC {
         Width:          640,
         Height:         368,
         MipLevels:      1,
         ArraySize:      1,
         Format:         DXGI_FORMAT_NV12,
         SampleDesc:     DXGI_SAMPLE_DESC {
            Count:   1,
            Quality: 0,
         },
         Usage:          D3D11_USAGE_DEFAULT,
         BindFlags:      bound as u32,
         CPUAccessFlags: 0,
         MiscFlags:      (D3D11_RESOURCE_MISC_SHARED.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0)
            as u32,
      };
      let mut texture = None;
      if device
         .CreateTexture2D(&raw const desc, None, Some(&raw mut texture))
         .is_err()
      {
         return;
      }
      let texture: ID3D11Texture2D = texture.unwrap();
      let handle = texture
         .cast::<IDXGIResource1>()
         .unwrap()
         .CreateSharedHandle(
            None,
            (DXGI_SHARED_RESOURCE_READ | DXGI_SHARED_RESOURCE_WRITE).0,
            None,
         )
         .unwrap();
      let Ok(mut recorder) = Recorder::new(handle.0 as usize, 60) else {
         return;
      };
      let mut pixels = vec![200u8; 640 * 368 * 3 / 2];
      pixels[640 * 368..].fill(128);
      // Below the picture lies what the encoder of the stream filled up.
      pixels[640 * 360..640 * 368].fill(16);
      context.UpdateSubresource(&texture, 0, None, pixels.as_ptr().cast(), 640, 0);
      context.Flush();
      for _ in 0..30 {
         recorder
            .take(Shown {
               handle: handle.0 as usize,
               slice:  0,
               size:   (640, 360),
            })
            .unwrap();
         std::thread::sleep(std::time::Duration::from_millis(16));
      }
      let picture = recorder.last_picture().unwrap();
      let (width, height) = (SIZE.0 as usize, SIZE.1 as usize);
      assert_eq!(picture.len(), width * height * 3 / 2);
      assert!(picture[width * height / 2].abs_diff(200) < 6);
      assert!(picture[width * (height - 3) + 9].abs_diff(200) < 6);

      let kept = Arc::clone(&recorder.kept);
      drop(recorder);
      let pictures = kept.lock().unwrap().all();
      assert!(pictures.len() > 5, "{}", pictures.len());
      mp4::write(&mut Vec::new(), &pictures, SIZE, &[]).unwrap();
   }
}
