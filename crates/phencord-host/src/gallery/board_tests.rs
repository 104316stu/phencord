use super::*;

/// A folder of Phencord that is gone after the test.
struct Folder(PhencordPaths);

impl Folder {
   fn new(name: &str) -> Self {
      let root = std::env::temp_dir().join(format!("phencord-board-{name}-{}", std::process::id()));
      let _ = fs::remove_dir_all(&root);
      let paths = PhencordPaths::from_root(root);
      paths.ensure_dirs().expect("folders");
      Self(paths)
   }
}

impl Drop for Folder {
   fn drop(&mut self) {
      if let Some(root) = self.0.cache_dir.parent() {
         let _ = fs::remove_dir_all(root);
      }
   }
}

#[test]
fn the_bird_wears_its_hat_only_in_the_holidays() {
   let folder = Folder::new("hat");
   let plain = unpack(&folder.0, false).expect("pictures");
   let dressed = unpack(&folder.0, true).expect("pictures");
   assert_eq!(plain.board, dressed.board);
   assert_ne!(plain.bird, dressed.bird);
   let place = folder.0.contained_cache_path(FOLDER).expect("folder");
   for (path, bytes) in [
      (&plain.board, BOARD),
      (&plain.bird, BIRD),
      (&dressed.bird, BIRD_IN_HAT),
   ] {
      assert!(path.starts_with(&place), "{}", path.display());
      assert!(fs::read(path).expect("file") == bytes, "{}", path.display());
   }
}

#[test]
fn a_damaged_picture_is_written_again() {
   let folder = Folder::new("damaged");
   let bird = unpack(&folder.0, false).expect("pictures").bird;
   fs::write(&bird, "half of it").expect("file");
   unpack(&folder.0, false).expect("pictures");
   assert!(fs::read(&bird).expect("file") == BIRD);
}

#[test]
fn the_pictures_are_light_and_twice_as_large_as_their_places() {
   for (bytes, size) in [
      (BOARD, (1532, 400)),
      (BIRD, (534, 384)),
      (BIRD_IN_HAT, (534, 384)),
   ] {
      assert!(bytes.len() <= 60 * 1024, "{} bytes", bytes.len());
      let picture = phencord_backdrop::picture::decode_picture_bytes(bytes).expect("picture");
      assert_eq!((picture.width, picture.height), size);
   }
}
