//! Every version of the built-in theme files that a release brought along.
//!
//! A file on the user's disk that is one of them has not been edited, so a new
//! Phencord may replace it.

use std::borrow::Cow;

use phencord_common::paths::sha256_bytes;

/// The files with the [`fingerprint`]s of their versions, the present one last.
pub type Versions<'a> = &'a [(&'a str, &'a [&'a str])];

/// A file that changes gets its new fingerprint added here. The older ones have
/// to stay, or the people who still have such a file keep it for good.
pub static SHIPPED: Versions<'static> = &[
   ("themes/cord-garden.theme.css", &[
      "94299b26f80930b22c539418f765e078941bd26ee8f9e2df71a8873ebc65c169",
   ]),
   ("backgrounds/cord-garden.webp", &[
      "5b49283f947da00716c53b511516c29a44bd813aea04bcc6642fd528fd581494",
   ]),
   ("themes/blue-hour.theme.css", &[
      "d54d8445ec5577c0cbccb802edbb3743ef8b7669ac3f6cd3ee8b98a184f14950",
   ]),
   ("backgrounds/blue-hour.webp", &[
      "f13933d5ae3d96fd275dca99ba28cfdc5de5e1791538fc6015938f2e946ea961",
   ]),
   ("themes/northern-lights.theme.css", &[
      "ddbe0c8e78db254eccc89bb57f9ec5c1d08a73c96e76c62fef85b3ac4032310b",
   ]),
   ("backgrounds/northern-lights.webp", &[
      "a16ffdd30d658928d30b20a6edd52e9288e4d429e9c4d69617f1ea096d062784",
   ]),
   ("themes/last-light.theme.css", &[
      "faeecfa08871afe271c96af2dc5aaa78b6f57a2e7f104c198b8382f105e58e3c",
   ]),
   ("backgrounds/last-light.webp", &[
      "155adf23711185547c3c94177846251084a4fbb5c871fe91df94c023a29cd6ac",
   ]),
   ("themes/rainy-evening.theme.css", &[
      "6ef6ab1a7b083ad1456bd66e844a6d27abe5e819a0a485199f32fac16e71ecb9",
   ]),
   ("backgrounds/rainy-evening.webp", &[
      "a405ff13ed29378c19bd7f5d1afd53260aa4f40d323668cd79af71f3e9559b2a",
   ]),
   ("themes/above-the-clouds.theme.css", &[
      "9de9de990cdf744f671e8e6d277f68c8f17435988166f46fb9aabf1b2daa0f5f",
   ]),
   ("backgrounds/above-the-clouds.webp", &[
      "6a016f1181369e031def27032323c0b0c9d12af673b3a6bcc04bc6b9a65aa278",
   ]),
   ("themes/new-year.theme.css", &[
      "746dd64d2c8197e3af032386530a23a06e5f9bd5cc2cc8c6d66543538838ec1f",
      "0c165ba322c758d210fe9ac362fac3d1e73a1633c94c0bc647bb005189ddca46",
      "1b98ca6b6d6a1b359428a67ca3bad76ececfcb4f1aa557d3bf30aac0b0c522e1",
   ]),
   ("backgrounds/new-year.webp", &[
      "a576a9f470008ad3c4baca4f43ba9b0a03a25a636a6e3c57a7e4cb752ab259a4",
   ]),
   ("backgrounds/new-year/light.webp", &[
      "702585267b6d30d1f122c3aaeb3d2a3988d5da5beeb0dc9de948056753beeee3",
   ]),
   ("backgrounds/new-year/shade.webp", &[
      "0da52503eb3cb5434f78f34c0782142b0e6cec7fb11632b8fadbb016e9b2a66f",
   ]),
   ("backgrounds/new-year/shade-light.webp", &[
      "3a1335f74da94326c49d0e35b87946ff380fa5678f680449986d13082dcdffed",
   ]),
   ("backgrounds/new-year/shade-side.webp", &[
      "9794c40360a5b146123a345f863353c3841a6aa65fbc9ae6751b5df3b736b3cb",
   ]),
   ("backgrounds/new-year/shade-side-light.webp", &[
      "44a5496a99e1fe8e9820c56835b4c48049874200fb8db5b7d8f8f45ef07d871c",
   ]),
   ("backgrounds/new-year/garland.webp", &[
      "a17c7b23593c8568e90c075c156fb2570e79c966355ac7d275e9e9eeb4519aa0",
   ]),
   ("backgrounds/new-year/garland-light.webp", &[
      "8addac6dc97d4f43b893280899b493e2ca8d361a9a14d21cda45555c5412e63a",
   ]),
   ("backgrounds/new-year/hat.webp", &[
      "2e8719eda00286384a94514c9714a9b8b7ed3c4d705c0c94e396265ae0c7ff48",
   ]),
   ("backgrounds/new-year/snowman.webp", &[
      "d6ad05edbe20044545dde3a8fafdc1dcd8f019ea811ecd71e58d63bdf7db8bd3",
   ]),
   ("backgrounds/new-year/snow-card.webp", &[
      "efb2decd7954aae6ec562f7394e50ee64bb1418e4ea72cc512fa2094b1fb3429",
   ]),
   ("backgrounds/new-year/snow-card-light.webp", &[
      "6f7c058538b2b6e6a8eaa8f2d1275489dd8f837eb38a803e9a657f288a746103",
   ]),
   ("backgrounds/new-year/snow-bar.webp", &[
      "483ab085a191605e64c0976be6cd23e391e2f8253abe8ecd0fa4169a6f48cd04",
   ]),
   ("backgrounds/new-year/snow-bar-light.webp", &[
      "67a9e5d56f2deb303842b2011a3653d08940cdc791712eec1f0b2eaceb80ae39",
   ]),
   ("backgrounds/new-year/snow-icon-a.webp", &[
      "68830e38f0bd6727e16dd200e7df815a7c738d2311e88990ef8ca4f73cc0bab2",
   ]),
   ("backgrounds/new-year/snow-icon-a-light.webp", &[
      "ed56df711856ee5676b614cf647564c1e11460ed4700309a833a9b4f6225e7c0",
   ]),
   ("backgrounds/new-year/snow-icon-b.webp", &[
      "e0cef7ca3bc82cc1267df8016fa08902de23aaeece384f2a94e7820f7eddeda0",
   ]),
   ("backgrounds/new-year/snow-icon-b-light.webp", &[
      "8ae3e20f195ef5334cb2bd54a8a16cc3b2c8d44b46ee592c2338eb45aaa02113",
   ]),
   ("backgrounds/new-year/snow-icon-c.webp", &[
      "2120030e8472f45f74cd7849e7e397708d90b20f726d1522d40f1160498643f7",
   ]),
   ("backgrounds/new-year/snow-icon-c-light.webp", &[
      "70c9056dd038229470011098f1f0680b92bc27637ffd81387a60e2102e11a8c7",
   ]),
   ("backgrounds/new-year/snow-avatar.webp", &[
      "52ffd6da563c44e67111238f72d61e5fc4bb423898006134a42e6dc6730364f0",
   ]),
   ("backgrounds/new-year/snow-avatar-light.webp", &[
      "433876b5e5e1c0b24766eff6cc4f6c1c8fa4a4baef6384b96336cb62e9045318",
   ]),
   ("themes/midnight.theme.css", &[
      "9f50b0c3ffb8c40e78cf347517cf5e076a6c25b580276e4e31f36139835180ab",
   ]),
   ("themes/catppuccin-mocha.theme.css", &[
      "af50abdae2aac0a32a57b6d49c82f09b61b1ad62487dd09d31e8b477fcbddf53",
   ]),
   ("themes/tokyo-night.theme.css", &[
      "04fef904deea189b26c335aca6716a77405a50d9302264b3461f13486abebad0",
   ]),
   ("themes/gruvbox-dark.theme.css", &[
      "ce28442919f83b09a644698af5f1f4e73a1b0c48b2a0e541693908d894549b09",
   ]),
   ("themes/catppuccin-latte.theme.css", &[
      "d37026894de62e951b439c3180f74aa2e7289cb40ac68defd26e7fdd38fea893",
   ]),
];

/// Whether `old` is a version of the file at `path` from before `new`, and not
/// something the user has made of it.
pub fn is_older_version(shipped: Versions<'_>, path: &str, old: &[u8], new: &[u8]) -> bool {
   if unix_lines(path, old) == unix_lines(path, new) {
      return false;
   }
   let old = fingerprint(path, old);
   shipped
      .iter()
      .any(|(name, versions)| *name == path && versions.contains(&old.as_str()))
}

/// SHA-256 of the file at `path`, the same on every system.
pub fn fingerprint(path: &str, bytes: &[u8]) -> String {
   sha256_bytes(&unix_lines(path, bytes))
      .iter()
      .map(|byte| format!("{byte:02x}"))
      .collect()
}

/// The CSS files in a Windows build end their lines with `\r\n`.
fn unix_lines<'a>(path: &str, bytes: &'a [u8]) -> Cow<'a, [u8]> {
   if !path.ends_with(".css") || !bytes.contains(&b'\r') {
      return Cow::Borrowed(bytes);
   }
   let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
   Cow::Owned(text.into_bytes())
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::built_in::BUILT_IN;

   #[test]
   fn every_built_in_file_is_listed_with_its_present_version_last() {
      for (path, bytes) in BUILT_IN.iter().flat_map(|theme| theme.files()) {
         let present = fingerprint(&path, bytes);
         let listed = SHIPPED.iter().find(|(name, _)| *name == path);
         assert_eq!(
            listed.and_then(|(_, versions)| versions.last().copied()),
            Some(present.as_str()),
            "{path} is new or has changed. Add its fingerprint as the last one in shipped.rs and \
             keep those before it:\n      \"{present}\","
         );
      }
   }

   #[test]
   fn only_a_version_from_before_counts_as_older() {
      const PATH: &str = "themes/a.theme.css";
      let (first, second, edited) = (
         "a {\n  --b: 1;\n}\n",
         "a {\n  --b: 2;\n}\n",
         "a {\n  --b: 3;\n}\n",
      );
      let windows = |css: &str| css.replace('\n', "\r\n");
      let prints = [first, second].map(|css| fingerprint(PATH, css.as_bytes()));
      let versions = prints.each_ref().map(String::as_str);
      let shipped: Versions<'_> = &[(PATH, &versions)];
      let is_older = |path, old: &str, new: &str| {
         is_older_version(shipped, path, old.as_bytes(), new.as_bytes())
      };

      for new in [second.to_owned(), windows(second)] {
         assert!(is_older(PATH, first, &new));
         assert!(is_older(PATH, &windows(first), &new));
         assert!(!is_older(PATH, second, &new));
         assert!(!is_older(PATH, &windows(second), &new));
         assert!(!is_older(PATH, edited, &new));
      }
      assert!(!is_older("themes/my-a.theme.css", first, second));
   }

   #[test]
   fn pictures_are_compared_byte_by_byte() {
      const PATH: &str = "backgrounds/a.webp";
      assert_ne!(fingerprint(PATH, b"RIFF\r\n"), fingerprint(PATH, b"RIFF\n"));
      let first = fingerprint(PATH, b"RIFF\n");
      let shipped: Versions<'_> = &[(PATH, &[&first])];
      assert!(is_older_version(shipped, PATH, b"RIFF\n", b"RIFF\r\n"));
      assert!(!is_older_version(shipped, PATH, b"RIFF\r\n", b"new"));
   }
}
