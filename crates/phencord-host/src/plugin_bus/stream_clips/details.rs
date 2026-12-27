//! What Discord's clips page wants to know about a clip. It lies in a box of
//! its own at the end of the file.

use base64::Engine as _;
use serde::Serialize;

use super::mp4;

/// Marks the box as the one of Discord's clips.
const CLIP_BOX: [u8; 16] = [
   0xA1, 0xC8, 0x52, 0x99, 0x33, 0x46, 0x4D, 0xB8, 0x88, 0xF0, 0x83, 0xF5, 0x7A, 0x75, 0xA5, 0xEF,
];
/// Later ones ask for more, and Discord brings this one up to date itself.
const VERSION: u32 = 3;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Details<'a> {
   version:          u32,
   id:               &'a str,
   name:             &'a str,
   application_name: &'a str,
   users:            Vec<String>,
   /// In milliseconds.
   length:           u64,
   thumbnail:        String,
   clip_method:      &'a str,
}

/// `thumbnail` is a JPEG picture.
pub(super) fn clip_box(name: &str, user: Option<u64>, length: u64, thumbnail: &[u8]) -> Vec<u8> {
   let details = Details {
      version: VERSION,
      id: &uuid(rand_bytes()),
      name,
      application_name: "Screen share",
      users: user.iter().map(u64::to_string).collect(),
      length,
      thumbnail: format!(
         "data:image/jpeg;base64,{}",
         base64::engine::general_purpose::STANDARD.encode(thumbnail)
      ),
      clip_method: "manual",
   };
   let json = serde_json::to_vec(&details).unwrap_or_default();
   mp4::make(b"uuid", &[&CLIP_BOX, &json])
}

fn rand_bytes() -> [u8; 16] {
   use std::hash::{
      BuildHasher,
      Hasher,
   };
   // Each state has keys of its own from the system's random numbers.
   let half = || {
      std::collections::hash_map::RandomState::new()
         .build_hasher()
         .finish()
         .to_be_bytes()
   };
   let mut out = [0; 16];
   out[..8].copy_from_slice(&half());
   out[8..].copy_from_slice(&half());
   out
}

fn uuid(mut bytes: [u8; 16]) -> String {
   bytes[6] = (bytes[6] & 0x0F) | 0x40;
   bytes[8] = (bytes[8] & 0x3F) | 0x80;
   let mut out = String::with_capacity(36);
   for (n, byte) in bytes.iter().enumerate() {
      if matches!(n, 4 | 6 | 8 | 10) {
         out.push('-');
      }
      out.push_str(&format!("{byte:02x}"));
   }
   out
}

/// `name` without what a file name cannot have.
pub(super) fn file_name(name: &str) -> String {
   let clean: String = name
      .chars()
      .map(|c| {
         if c.is_control() || "<>:\"/\\|?*".contains(c) {
            '_'
         } else {
            c
         }
      })
      .take(80)
      .collect();
   clean.trim_matches([' ', '.']).to_owned()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn the_box_has_all_that_discord_asks_for() {
      let bytes = clip_box("A stream", Some(7), 5000, &[1, 2, 3]);
      assert_eq!(bytes[4..8], *b"uuid");
      assert_eq!(bytes[8..24], CLIP_BOX);
      let json: serde_json::Value = serde_json::from_slice(&bytes[24..]).unwrap();
      assert_eq!(json["version"], 3);
      assert_eq!(json["users"], serde_json::json!(["7"]));
      assert_eq!(json["length"], 5000);
      assert_eq!(json["clipMethod"], "manual");
      assert_eq!(json["applicationName"], "Screen share");
      assert_eq!(json["thumbnail"], "data:image/jpeg;base64,AQID");
      assert_eq!(json["id"].as_str().unwrap().len(), 36);
      // Discord refuses these in this version.
      for key in ["type", "timeline", "syncTimestamp", "audioEvents", "tracks"] {
         assert!(json.get(key).is_none(), "{key}");
      }
   }

   #[test]
   fn each_clip_has_an_id_of_its_own() {
      assert_ne!(uuid(rand_bytes()), uuid(rand_bytes()));
      assert_eq!(uuid([0; 16]), "00000000-0000-4000-8000-000000000000");
   }

   #[test]
   fn names_lose_what_a_file_cannot_have() {
      assert_eq!(file_name("a/b: c?"), "a_b_ c_");
      assert_eq!(file_name(" .. "), "");
   }
}
