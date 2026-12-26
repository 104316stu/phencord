use super::{
   super::objc::{
      AutoreleasePool,
      MTLCreateSystemDefaultDevice,
      MTLOrigin,
      MTLRegion,
      MTLSize,
   },
   *,
};
#[cfg(target_arch = "aarch64")] use crate::snow::Painted;
use crate::snow::snowfall;

fn size(width: f64, height: f64) -> CGSize {
   CGSize { width, height }
}

unsafe fn new_wallpaper() -> Id {
   // SAFETY: a class method, the layer is autoreleased.
   unsafe { msg_send!(cls(c"CALayer"), sel(c"layer") => Id) }
}

unsafe fn number_of_layers(wallpaper: Id) -> usize {
   // SAFETY: `wallpaper` is live, and a message to null gives zero.
   unsafe {
      let layers: Id = msg_send!(wallpaper, sel(c"sublayers") => Id);
      msg_send!(layers, sel(c"count") => usize)
   }
}

#[test]
fn the_snow_follows_the_window_and_the_switch() {
   // SAFETY: layers in no window, used by this thread only, inside the pool.
   unsafe {
      let _pool = AutoreleasePool::new();
      let wallpaper = new_wallpaper();
      sync(wallpaper, size(1200.0, 800.0), false);
      assert_eq!(number_of_layers(wallpaper), 0);

      for window in [size(1200.0, 800.0), size(1200.0, 800.0), size(700.0, 900.0)] {
         sync(wallpaper, window, true);
         assert_eq!(number_of_layers(wallpaper), 1);
         // It covers the window and begins at the upper edge of it.
         let frame = msg_send_rect(find(wallpaper), sel(c"frame"));
         let CGRect { origin, size } = frame;
         assert!(size.width >= window.width && size.width < window.width + 64.0);
         assert_eq!((origin.x, origin.y + size.height), (0.0, window.height));
         assert!((-64.0..=0.0).contains(&origin.y), "{}", origin.y);
      }
      let flakes = snowfall(700.0, 900.0).count();
      assert_eq!(number_of_layers(find(wallpaper)), flakes);
      // They fall although this wallpaper is in no window yet, and every move
      // more would cost something in every frame.
      let flakes: Id = msg_send!(find(wallpaper), sel(c"sublayers") => Id);
      for place in [c"firstObject", c"lastObject"] {
         let flake: Id = msg_send!(flakes, sel(place) => Id);
         let names: Id = msg_send!(flake, sel(c"animationKeys") => Id);
         assert_eq!(msg_send!(names, sel(c"count") => usize), 2);
         for name in [c"fall", c"turn"] {
            let animation: Id =
               msg_send!(flake, sel(c"animationForKey:"); (string(name), Id) => Id);
            let frames = msg_send!(animation, sel(c"preferredFrameRateRange") => CAFrameRateRange);
            assert_eq!((frames.maximum, frames.preferred), (60.0, 60.0));
         }
      }

      sync(wallpaper, size(700.0, 900.0), false);
      assert_eq!(number_of_layers(wallpaper), 0);
   }
}

#[test]
fn flakes_stand_still_and_go_on_from_there() {
   // SAFETY: a layer in no window, used by this thread only, inside the pool.
   unsafe {
      let _pool = AutoreleasePool::new();
      let snow = new_layer();
      fill(snow, Field::over(800.0, 600.0).expect("a field"));
      let time = || {
         msg_send!(
            snow,
            sel(c"convertTime:fromLayer:");
            (CACurrentMediaTime(), f64),
            (ptr::null_mut(), Id)
            => f64
         )
      };
      let wait = || std::thread::sleep(std::time::Duration::from_millis(60));
      let_fall(snow, false);
      let stopped = time();
      wait();
      let_fall(snow, false);
      assert!((time() - stopped).abs() < 1.0e-3, "it moved in between");
      let_fall(snow, true);
      assert!((time() - stopped).abs() < 0.03, "it jumped");
      wait();
      assert!(time() - stopped > 0.05, "it does not go on");

      // Second pause/resume cycle keeps local time continuous too.
      let_fall(snow, false);
      let stopped2 = time();
      assert!(stopped2 > stopped + 0.04);
      wait();
      assert!((time() - stopped2).abs() < 1.0e-3, "moved in 2nd pause");
      let_fall(snow, true);
      assert!((time() - stopped2).abs() < 0.03, "jumped on 2nd resume");
      wait();
      assert!(time() - stopped2 > 0.05, "stalled after 2nd resume");
   }
}

#[test]
fn resize_and_disable_release_old_layers_and_images_and_handle_bad_sizes() {
   #[link(name = "CoreFoundation", kind = "framework")]
   unsafe extern "C" {
      fn CFRetain(cf: *mut c_void) -> *mut c_void;
      fn CFGetRetainCount(cf: *mut c_void) -> isize;
   }

   // `prefers_less_motion` executes cleanly from a test thread.
   let _ = prefers_less_motion();

   // SAFETY: Offscreen CALayers used only by this thread inside autorelease
   // pools.
   unsafe {
      let _outer = AutoreleasePool::new();
      let wallpaper = new_wallpaper();

      // 1. While somebody pulls at the corner of the window the flakes stay.
      sync(wallpaper, size(1000.0, 700.0), true);
      let first_before: Id;
      let first_after: Id;
      let img1: *mut c_void;
      {
         let _inspect = AutoreleasePool::new();
         let snow = find(wallpaper);
         assert!(!snow.is_null());
         let subs: Id = msg_send!(snow, sel(c"sublayers") => Id);
         first_before = msg_send!(subs, sel(c"firstObject") => Id);
         // Before the resize, a flake that is made anew would be gone after it.
         img1 = msg_send!(first_before, sel(c"contents") => *mut c_void);
         assert!(!img1.is_null());
         CFRetain(img1);
         sync(wallpaper, size(1010.0, 690.0), true);
         let subs_after: Id = msg_send!(find(wallpaper), sel(c"sublayers") => Id);
         first_after = msg_send!(subs_after, sel(c"firstObject") => Id);
      }
      assert_eq!(
         first_before, first_after,
         "a little change of the size must not rebuild flakes"
      );

      // 2. Resizing releases ALL old flakes and their CGImages immediately
      //    without waiting for the caller's outer autorelease pool to drain.
      assert!(CFGetRetainCount(img1) > 1);
      for step in 0..10 {
         let w = 600.0 + f64::from(step) * 55.0;
         let h = 450.0 + f64::from(step) * 35.0;
         sync(wallpaper, size(w, h), true);
         assert_eq!(number_of_layers(wallpaper), 1);
         assert_eq!(
            number_of_layers(find(wallpaper)),
            snowfall(w as f32, h as f32).count()
         );
      }
      assert_eq!(
         CFGetRetainCount(img1),
         1,
         "old flake layers leaked CGImage after resize"
      );
      CFRelease(img1);

      // 3. Turning off snow mid-snowfall immediately clears sublayers and
      //    releases their CGImage references.
      let retained_snow: Id;
      let img2: *mut c_void;
      {
         let _inspect = AutoreleasePool::new();
         let s = find(wallpaper);
         retained_snow = msg_send!(s, sel(c"retain") => Id);
         let subs: Id = msg_send!(s, sel(c"sublayers") => Id);
         let flake: Id = msg_send!(subs, sel(c"firstObject") => Id);
         img2 = msg_send!(flake, sel(c"contents") => *mut c_void);
         CFRetain(img2);
         assert!(CFGetRetainCount(img2) > 1);
      }
      sync(wallpaper, size(1000.0, 700.0), false);
      assert_eq!(number_of_layers(wallpaper), 0);
      assert_eq!(number_of_layers(retained_snow), 0);
      assert_eq!(
         CFGetRetainCount(img2),
         1,
         "turning snow off leaked flake CGImage"
      );
      CFRelease(img2);
      msg_send!(retained_snow, sel(c"release") => ());

      // 4. Zero, negative, and non-finite sizes remove snow cleanly.
      sync(wallpaper, size(800.0, 600.0), true);
      assert_eq!(number_of_layers(wallpaper), 1);
      for bad in [
         size(0.0, 600.0),
         size(800.0, 0.0),
         size(-100.0, -100.0),
         size(f64::NAN, 600.0),
         size(f64::INFINITY, 600.0),
      ] {
         sync(wallpaper, bad, true);
         assert_eq!(
            number_of_layers(wallpaper),
            0,
            "bad size ({}, {})",
            bad.width,
            bad.height
         );
      }
   }
}

/// Draws layers that are in no window.
struct Camera {
   texture:  Id,
   renderer: Id,
   /// In pixels.
   width:    usize,
   height:   usize,
}

impl Camera {
   /// `None` on a computer without a graphics card.
   unsafe fn new(width: usize, height: usize) -> Option<Self> {
      // SAFETY: Core Animation draws into a texture of this test.
      unsafe {
         let device = MTLCreateSystemDefaultDevice();
         if device.is_null() {
            return None;
         }
         let desc: Id = msg_send!(
            cls(c"MTLTextureDescriptor"),
            sel(c"texture2DDescriptorWithPixelFormat:width:height:mipmapped:");
            (80usize, usize),
            (width, usize),
            (height, usize),
            (0i8, i8)
            => Id
         );
         msg_send!(desc, sel(c"setUsage:"); (5usize, usize) => ());
         msg_send!(desc, sel(c"setStorageMode:"); (0usize, usize) => ());
         let texture: Id = msg_send!(device, sel(c"newTextureWithDescriptor:"); (desc, Id) => Id);
         let renderer: Id = msg_send!(
            cls(c"CARenderer"),
            sel(c"rendererWithMTLTexture:options:");
            (texture, Id),
            (ptr::null_mut(), Id)
            => Id
         );
         assert!(!renderer.is_null());
         Some(Self {
            texture,
            renderer,
            width,
            height,
         })
      }
   }

   fn all(&self) -> CGRect {
      CGRect {
         origin: CGPoint::default(),
         size:   size(self.width as f64, self.height as f64),
      }
   }

   /// Shows `layer` with two pixels for a point.
   unsafe fn look_at(&self, layer: Id) {
      // SAFETY: layers in no window, used by this thread only.
      unsafe {
         let root = new_wallpaper();
         let mut twice = CATransform3D([0.0; 16]);
         for (at, value) in [(0, 2.0), (5, 2.0), (10, 1.0), (15, 1.0)] {
            twice.0[at] = value;
         }
         msg_send!(root, sel(c"setBounds:"); (self.all(), CGRect) => ());
         msg_send!(root, sel(c"setAnchorPoint:"); (CGPoint::default(), CGPoint) => ());
         msg_send!(root, sel(c"setSublayerTransform:"); (twice, CATransform3D) => ());
         msg_send!(root, sel(c"addSublayer:"); (layer, Id) => ());
         msg_send!(self.renderer, sel(c"setLayer:"); (root, Id) => ());
         msg_send!(self.renderer, sel(c"setBounds:"); (self.all(), CGRect) => ());
         msg_send!(cls(c"CATransaction"), sel(c"flush") => ());
      }
   }

   /// BGRA, from the top.
   unsafe fn picture(&self, time: f64) -> Vec<u8> {
      // SAFETY: the picture has room for the whole texture.
      unsafe {
         msg_send!(
            self.renderer,
            sel(c"beginFrameAtTime:timeStamp:");
            (time, f64),
            (ptr::null_mut(), *mut c_void)
            => ()
         );
         msg_send!(self.renderer, sel(c"addUpdateRect:"); (self.all(), CGRect) => ());
         msg_send!(self.renderer, sel(c"render") => ());
         msg_send!(self.renderer, sel(c"endFrame") => ());
         std::thread::sleep(std::time::Duration::from_millis(300));
         let row = self.width * 4;
         let mut pixels = vec![0u8; row * self.height];
         let region = MTLRegion {
            origin: MTLOrigin { x: 0, y: 0, z: 0 },
            size:   MTLSize {
               width:  self.width,
               height: self.height,
               depth:  1,
            },
         };
         msg_send!(
            self.texture,
            sel(c"getBytes:bytesPerRow:fromRegion:mipmapLevel:");
            (pixels.as_mut_ptr().cast(), *mut c_void),
            (row, usize),
            (region, MTLRegion),
            (0usize, usize)
            => ()
         );
         pixels.chunks(row).rev().flatten().copied().collect()
      }
   }
}

/// The other systems paint the snow, and there it is tested in detail.
#[test]
#[cfg(target_arch = "aarch64")]
fn core_animation_shows_the_snow_that_the_others_paint() {
   const WIDTH: usize = 1600;
   const HEIGHT: usize = 1000;
   // SAFETY: layers in no window, used by this thread only, inside the pool.
   unsafe {
      let _pool = AutoreleasePool::new();
      let Some(camera) = Camera::new(WIDTH, HEIGHT) else {
         return;
      };
      let wallpaper = new_wallpaper();
      msg_send!(wallpaper, sel(c"setAnchorPoint:"); (CGPoint::default(), CGPoint) => ());
      let window = size(WIDTH as f64 / 2.0, HEIGHT as f64 / 2.0);
      sync(wallpaper, window, true);
      let_fall(find(wallpaper), true);
      camera.look_at(wallpaper);

      let time = CACurrentMediaTime() + 21.5;
      let shown = camera.picture(time);
      let mut painted = vec![0u8; WIDTH * HEIGHT * 4];
      Painted::default().fall(&mut painted, WIDTH, time - BEGINNING, 2.0);
      let light = |picture: &[u8]| picture.iter().map(|value| u64::from(*value)).sum::<u64>();
      // Without the opacity, which nobody paints.
      let color = |picture: &[u8]| {
         let pixels = picture.as_chunks::<4>().0.iter();
         pixels
            .flat_map(|&[b, g, r, _]| [b, g, r])
            .collect::<Vec<_>>()
      };
      let (shown, painted) = (color(&shown), color(&painted));
      let apart: Vec<_> = std::iter::zip(&shown, &painted)
         .map(|(a, b)| a.abs_diff(*b))
         .collect();
      let [all, wrong] = [light(&painted), light(&apart)];
      assert!(all > 1_000_000, "there is no snow: {all}");
      assert!(wrong * 5 < all, "{wrong} of {all} is somewhere else");
   }
}

/// `SNOW_DIR=/tmp SNOW_ON=wallpaper.webp cargo test -p phencord-backdrop
/// draw_layers -- --ignored`
#[test]
#[ignore = "writes pictures to look at"]
fn draw_layers() {
   const WIDTH: usize = 2560;
   const HEIGHT: usize = 1600;
   let folder = std::env::var("SNOW_DIR").expect("SNOW_DIR");
   let picture = std::env::var("SNOW_ON").expect("SNOW_ON");
   let mut picture =
      crate::picture::load_picture(std::path::Path::new(&picture)).expect("a picture");
   // SAFETY: layers in no window, used by this thread only, inside the pool.
   unsafe {
      let _pool = AutoreleasePool::new();
      let camera = Camera::new(WIDTH, HEIGHT).expect("a graphics card");
      let window = CGRect {
         origin: CGPoint::default(),
         size:   size(WIDTH as f64 / 2.0, HEIGHT as f64 / 2.0),
      };
      let wallpaper = new_wallpaper();
      msg_send!(wallpaper, sel(c"setAnchorPoint:"); (CGPoint::default(), CGPoint) => ());
      msg_send!(wallpaper, sel(c"setBounds:"); (window, CGRect) => ());
      let image = image_of(&mut picture.rgba, picture.width as usize);
      msg_send!(wallpaper, sel(c"setContents:"); (image, Id) => ());
      msg_send!(wallpaper, sel(c"setContentsGravity:"); (string(c"resizeAspectFill"), Id) => ());
      sync(wallpaper, window.size, true);
      let_fall(find(wallpaper), true);
      camera.look_at(wallpaper);

      let start = CACurrentMediaTime();
      let number = |name: &str, usual: f64| {
         std::env::var(name).map_or(usual, |value| value.parse().expect("a number"))
      };
      let (frames, step) = (number("SNOW_FRAMES", 4.0) as u32, number("SNOW_STEP", 0.5));
      for frame in 0..frames {
         let mut pixels = camera.picture(start + f64::from(frame) * step);
         for pixel in pixels.chunks_mut(4) {
            pixel.swap(0, 2);
            pixel[3] = 255;
         }
         image::RgbaImage::from_raw(WIDTH as u32, HEIGHT as u32, pixels)
            .expect("size")
            .save(std::path::Path::new(&folder).join(format!("snow-{frame:03}.png")))
            .expect("saved");
      }
      CGImageRelease(image);
   }
}
