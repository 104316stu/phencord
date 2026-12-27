//! The small picture Discord's clips page shows of a clip.

use image::{
   ImageEncoder as _,
   codecs::jpeg::JpegEncoder,
};

/// Takes every so many pixels in each direction.
const STEP: usize = 4;

/// Turns NV12 rows without gaps into a small JPEG.
pub(super) fn jpeg(nv12: &[u8], (width, height): (u32, u32)) -> Option<Vec<u8>> {
   let (width, height) = (width as usize, height as usize);
   if nv12.len() < width * height * 3 / 2 {
      return None;
   }
   let (wide, high) = (width / STEP, height / STEP);
   let mut pixels = Vec::with_capacity(wide * high * 3);
   for y in (0..high).map(|y| y * STEP) {
      for x in (0..wide).map(|x| x * STEP) {
         let luma = f32::from(nv12[y * width + x]) - 16.0;
         let at = width * height + y / 2 * width + (x & !1);
         let blue = f32::from(nv12[at]) - 128.0;
         let red = f32::from(nv12[at + 1]) - 128.0;
         // BT.709 in the usual range.
         let luma = 1.164 * luma;
         pixels.push((luma + 1.793 * red) as u8);
         pixels.push((luma - 0.213 * blue - 0.533 * red) as u8);
         pixels.push((luma + 2.112 * blue) as u8);
      }
   }
   let mut out = Vec::new();
   JpegEncoder::new_with_quality(&mut out, 75)
      .write_image(
         &pixels,
         wide as u32,
         high as u32,
         image::ExtendedColorType::Rgb8,
      )
      .ok()?;
   Some(out)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn grey_stays_grey() {
      let mut nv12 = vec![126u8; 64 * 32];
      nv12.extend(vec![128u8; 64 * 16]);
      let picture = image::load_from_memory(&jpeg(&nv12, (64, 32)).unwrap())
         .unwrap()
         .to_rgb8();
      assert_eq!(picture.dimensions(), (16, 8));
      let pixel = picture.get_pixel(8, 4).0;
      assert!(
         pixel.iter().all(|value| value.abs_diff(128) < 4),
         "{pixel:?}"
      );
   }

   #[test]
   fn too_few_bytes_make_no_picture() {
      assert!(jpeg(&[0; 10], (64, 32)).is_none());
   }
}
