//! Tests of the locators in `locate_plugins::media_address`.

#![forbid(unsafe_code)]

use super::{
   media_address::{
      MediaAddressAnchors,
      populate_media_address,
   },
   test_image::{
      Names,
      Op,
      Prog,
      refs_to,
      targets,
      with_image,
   },
   wave3::Wave3HookSigs,
};
use crate::image::{
   Arch,
   BinaryFormat,
};

const PLACEHOLDER: &str = "https://upload.libdiscord.invalid/";

/// Loads a number of eight bytes into a register.
fn number(value: u64) -> [Op; 2] {
   let half = |i: u64| ((value >> (16 * i)) as u32 & 0xFFFF) << 5;
   let arm = [
      0xD280_0008 | half(0),
      0xF2A0_0008 | half(1),
      0xF2C0_0008 | half(2),
      0xF2E0_0008 | half(3),
   ];
   let x64 = [&[0x48, 0xB8][..], &value.to_le_bytes()].concat();
   [
      Op::Arm(Box::leak(Box::new(arm))),
      Op::X64(Box::leak(x64.into_boxed_slice())),
   ]
}

fn with_numbers(numbers: &[u64], mut ops: Vec<Op>) -> Vec<Op> {
   ops.extend(numbers.iter().flat_map(|&n| number(n)));
   ops
}

fn tiles(heights: &[f64]) -> Vec<Op> {
   let heights: Vec<u64> = heights.iter().map(|h| h.to_bits()).collect();
   with_numbers(&heights, vec![Op::Pad(0x180)])
}

fn compress(words: &[&[u8; 8]]) -> Vec<Op> {
   let words: Vec<u64> = words.iter().map(|w| u64::from_le_bytes(**w)).collect();
   with_numbers(&words, vec![Op::Str("avif"), Op::Pad(0x300)])
}

/// The shape of `2.0.102043`.
fn program() -> Prog {
   vec![
      ("tiles", tiles(&[350.0, 173.0])),
      ("sizes", tiles(&[350.0, 120.0])),
      ("elsewhere", tiles(&[350.0, 173.0])),
      ("picture", vec![
         Op::Str(PLACEHOLDER),
         Op::Call("sizes"),
         Op::Call("tiles"),
         Op::Pad(0x100),
      ]),
      (
         "compress",
         compress(&[b"animated", b"dynamic_", b"force_sd"]),
      ),
      ("names", compress(&[b"animated"])),
      ("request", vec![Op::Call("compress"), Op::Call("names")]),
   ]
}

fn scan(target: (BinaryFormat, Arch), program: &Prog) -> (Wave3HookSigs, Names) {
   with_image(target, program, |img| {
      let anchors = MediaAddressAnchors::collect(img);
      let refs = refs_to(img, |out| anchors.extend_targets(out));
      let mut sigs = Wave3HookSigs::default();
      populate_media_address(img, &anchors, &refs, &mut sigs);
      sigs
   })
}

fn replace(program: &mut Prog, name: &str, ops: Vec<Op>) {
   program.iter_mut().find(|(n, _)| *n == name).unwrap().1 = ops;
}

#[test]
fn finds_the_tiles_and_the_compressed_address() {
   for target in targets() {
      let (sigs, names) = scan(target, &program());
      assert_eq!(sigs.mosaic_targets_rva, names.at("tiles"), "{target:?}");
      assert_eq!(sigs.lossy_preview_rva, names.at("compress"), "{target:?}");
   }
}

#[test]
fn finds_neither_when_two_functions_fit() {
   for target in targets() {
      let mut twins = program();
      replace(&mut twins, "sizes", tiles(&[173.0, 350.0]));
      twins.push((
         "compress_too",
         compress(&[b"force_sd", b"dynamic_", b"animated"]),
      ));
      twins.push(("request_too", vec![Op::Call("compress_too")]));
      let (sigs, _) = scan(target, &twins);
      assert_eq!(sigs.mosaic_targets_rva, None, "{target:?}");
      assert_eq!(sigs.lossy_preview_rva, None, "{target:?}");
   }
}

#[test]
fn finds_neither_when_the_shape_is_another() {
   for target in targets() {
      let mut other = program();
      replace(&mut other, "tiles", tiles(&[350.0, 180.0]));
      other.push(("request_too", vec![Op::Call("compress")]));
      let (sigs, _) = scan(target, &other);
      assert_eq!(sigs.mosaic_targets_rva, None, "{target:?}");
      assert_eq!(sigs.lossy_preview_rva, None, "two places ask {target:?}");

      let mut other = program();
      replace(
         &mut other,
         "compress",
         compress(&[b"animated", b"dynamic_"]),
      );
      let (sigs, names) = scan(target, &other);
      assert_eq!(sigs.mosaic_targets_rva, names.at("tiles"), "{target:?}");
      assert_eq!(sigs.lossy_preview_rva, None, "{target:?}");
   }
}
