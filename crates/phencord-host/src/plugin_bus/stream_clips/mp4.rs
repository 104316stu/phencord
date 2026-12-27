//! Writes H.264 pictures into an MP4 file.

use std::{
   io::{
      self,
      Write,
   },
   sync::Arc,
};

/// One encoded picture, in Annex B as the encoder hands it over.
#[derive(Clone, Debug)]
pub(super) struct Picture {
   /// In 100 ns.
   pub time: i64,
   pub key:  bool,
   pub data: Arc<[u8]>,
}

const SCALE: u32 = 90_000;
const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];

const KEY: u8 = 5;
const SEQUENCE: u8 = 7;
const PICTURE: u8 = 8;
const DELIMITER: u8 = 9;

/// The units of an Annex B stream, without their start codes.
fn units(data: &[u8]) -> Vec<&[u8]> {
   let starts: Vec<usize> = memchr::memmem::find_iter(data, &[0, 0, 1]).collect();
   starts
      .iter()
      .enumerate()
      .map(|(n, &start)| {
         let start = start + 3;
         let mut end = starts.get(n + 1).copied().unwrap_or(data.len()).max(start);
         while end > start && data[end - 1] == 0 {
            end -= 1;
         }
         &data[start..end]
      })
      .filter(|unit| !unit.is_empty())
      .collect()
}

fn kind(unit: &[u8]) -> u8 {
   unit.first().map_or(0, |byte| byte & 0x1F)
}

pub(super) fn is_key(data: &[u8]) -> bool {
   units(data).into_iter().any(|unit| kind(unit) == KEY)
}

/// The units that belong into the file. The parameters are in its header.
fn stored(picture: &Picture) -> impl Iterator<Item = &[u8]> {
   units(&picture.data)
      .into_iter()
      .filter(|unit| !matches!(kind(unit), SEQUENCE | PICTURE | DELIMITER))
}

pub(super) fn make(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
   let len = 8 + parts.iter().map(|part| part.len()).sum::<usize>();
   let mut out = Vec::with_capacity(len);
   out.extend((len as u32).to_be_bytes());
   out.extend(name);
   for part in parts {
      out.extend(*part);
   }
   out
}

fn words(values: &[u32]) -> Vec<u8> {
   values
      .iter()
      .flat_map(|value| value.to_be_bytes())
      .collect()
}

fn ticks(from: i64, to: i64) -> u32 {
   ((to - from).max(0) as u64 * u64::from(SCALE) / 10_000_000) as u32
}

/// How long each picture stays, as runs of the same length.
fn durations(pictures: &[Picture]) -> (Vec<u32>, u32) {
   let first = pictures.first().map_or(0, |picture| picture.time);
   let mut lasts: Vec<u32> = pictures
      .windows(2)
      .map(|two| {
         ticks(first, two[1].time)
            .saturating_sub(ticks(first, two[0].time))
            .max(1)
      })
      .collect();
   lasts.push(lasts.last().copied().unwrap_or(SCALE / 30).min(SCALE / 10));
   let mut runs: Vec<(u32, u32)> = Vec::new();
   for &last in &lasts {
      match runs.last_mut() {
         Some((count, same)) if *same == last => *count += 1,
         _ => runs.push((1, last)),
      }
   }
   let table = runs
      .iter()
      .flat_map(|&(count, last)| [count, last])
      .collect::<Vec<_>>();
   (table, lasts.iter().sum())
}

fn sample_entry(sps: &[u8], pps: &[u8], width: u32, height: u32) -> Vec<u8> {
   let avcc = make(b"avcC", &[
      &[1, sps[1], sps[2], sps[3], 0xFF, 0xE1],
      &(sps.len() as u16).to_be_bytes(),
      sps,
      &[1],
      &(pps.len() as u16).to_be_bytes(),
      pps,
   ]);
   // BT.709 in the usual range.
   let colour = make(b"colr", &[b"nclx", &[0, 1, 0, 1, 0, 1, 0]]);
   make(b"avc1", &[
      &[0, 0, 0, 0, 0, 0, 0, 1],
      &[0; 16],
      &(width as u16).to_be_bytes(),
      &(height as u16).to_be_bytes(),
      &words(&[0x48_0000, 0x48_0000, 0]),
      &1u16.to_be_bytes(),
      &[0; 32],
      &[0, 0x18, 0xFF, 0xFF],
      &avcc,
      &colour,
   ])
}

fn table(name: &[u8; 4], count: usize, values: &[u32]) -> Vec<u8> {
   make(name, &[&words(&[0, count as u32]), &words(values)])
}

/// Writes the whole file, with `extra` as a box of its own at the end.
pub(super) fn write(
   out: &mut impl Write,
   pictures: &[Picture],
   (width, height): (u32, u32),
   extra: &[u8],
) -> io::Result<()> {
   let missing = || io::Error::new(io::ErrorKind::InvalidData, "no whole picture to begin with");
   let first = pictures
      .first()
      .filter(|picture| picture.key)
      .ok_or_else(missing)?;
   let parameters = units(&first.data);
   let of = |wanted: u8| parameters.iter().copied().find(|unit| kind(unit) == wanted);
   let sps = of(SEQUENCE)
      .filter(|sps| sps.len() > 4)
      .ok_or_else(missing)?;
   let pps = of(PICTURE).ok_or_else(missing)?;

   let sizes: Vec<u32> = pictures
      .iter()
      .map(|picture| stored(picture).map(|unit| unit.len() as u32 + 4).sum())
      .collect();
   let keys: Vec<u32> = (1u32..)
      .zip(pictures)
      .filter(|(_, picture)| picture.key)
      .map(|(number, _)| number)
      .collect();
   let (runs, length) = durations(pictures);
   let whole: u32 = sizes
      .iter()
      .try_fold(8u32, |sum, &size| sum.checked_add(size))
      .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "too long for one file"))?;

   let ftyp = make(b"ftyp", &[b"isom", &words(&[0x200]), b"isomiso2avc1mp41"]);
   let entry = sample_entry(sps, pps, width, height);
   let count = sizes.len() as u32;
   let stbl = make(b"stbl", &[
      &make(b"stsd", &[&words(&[0, 1]), &entry]),
      &table(b"stts", runs.len() / 2, &runs),
      &table(b"stss", keys.len(), &keys),
      &table(b"stsc", 1, &[1, count, 1]),
      &make(b"stsz", &[&words(&[0, 0, count]), &words(&sizes)]),
      &table(b"stco", 1, &[ftyp.len() as u32 + 8]),
   ]);
   let url = make(b"url ", &[&words(&[1])]);
   let minf = make(b"minf", &[
      &make(b"vmhd", &[&words(&[1, 0, 0])]),
      &make(b"dinf", &[&make(b"dref", &[&words(&[0, 1]), &url])]),
      &stbl,
   ]);
   let mdia = make(b"mdia", &[
      &make(b"mdhd", &[&words(&[0, 0, 0, SCALE, length, 0x55C4_0000])]),
      &make(b"hdlr", &[
         &words(&[0, 0]),
         b"vide",
         &words(&[0, 0, 0]),
         b"Video\0",
      ]),
      &minf,
   ]);
   let tkhd = make(b"tkhd", &[
      &words(&[3, 0, 0, 1, 0, length, 0, 0, 0, 0]),
      &words(&MATRIX),
      &words(&[width << 16, height << 16]),
   ]);
   let mvhd = make(b"mvhd", &[
      &words(&[0, 0, 0, SCALE, length, 0x1_0000, 0x100_0000, 0, 0]),
      &words(&MATRIX),
      &words(&[0, 0, 0, 0, 0, 0, 2]),
   ]);

   out.write_all(&ftyp)?;
   out.write_all(&whole.to_be_bytes())?;
   out.write_all(b"mdat")?;
   for picture in pictures {
      for unit in stored(picture) {
         out.write_all(&(unit.len() as u32).to_be_bytes())?;
         out.write_all(unit)?;
      }
   }
   out.write_all(&make(b"moov", &[&mvhd, &make(b"trak", &[&tkhd, &mdia])]))?;
   out.write_all(extra)
}

#[cfg(test)]
mod tests {
   use super::*;

   fn picture(time: i64, key: bool) -> Picture {
      let mut data = vec![0, 0, 0, 1, 9, 0xF0];
      if key {
         data.extend([0, 0, 0, 1, 0x67, 100, 0, 40, 1, 2]);
         data.extend([0, 0, 0, 1, 0x68, 3]);
         data.extend([0, 0, 1, 0x65, 7, 7, 7]);
      } else {
         data.extend([0, 0, 1, 0x41, 7, 7]);
      }
      Picture {
         time,
         key,
         data: data.into(),
      }
   }

   fn boxes(mut data: &[u8]) -> Vec<(String, &[u8])> {
      let mut found = Vec::new();
      while data.len() >= 8 {
         let len = u32::from_be_bytes(data[..4].try_into().unwrap()) as usize;
         let name = String::from_utf8_lossy(&data[4..8]).into_owned();
         found.push((name, &data[8..len]));
         data = &data[len..];
      }
      found
   }

   #[test]
   fn a_picture_that_stands_alone_is_a_key() {
      assert!(is_key(&picture(0, true).data));
      assert!(!is_key(&picture(0, false).data));
   }

   #[test]
   fn the_file_has_its_parts_in_order_and_the_pictures_without_parameters() {
      let pictures = [
         picture(0, true),
         picture(333_333, false),
         picture(666_666, false),
      ];
      let mut file = Vec::new();
      write(&mut file, &pictures, (1920, 1080), &make(b"uuid", &[&[1]])).unwrap();
      let parts = boxes(&file);
      let names: Vec<_> = parts.iter().map(|(name, _)| name.as_str()).collect();
      assert_eq!(names, ["ftyp", "mdat", "moov", "uuid"]);
      assert_eq!(parts[1].1, [
         0, 0, 0, 4, 0x65, 7, 7, 7, 0, 0, 0, 3, 0x41, 7, 7, 0, 0, 0, 3, 0x41, 7, 7
      ]);
   }

   #[test]
   fn equal_times_share_a_run() {
      let pictures: Vec<_> = (0..4).map(|n| picture(n * 1_000_000, n == 0)).collect();
      assert_eq!(durations(&pictures), (vec![4, 9_000], 36_000));
   }

   #[test]
   fn a_file_cannot_begin_in_the_middle() {
      assert!(write(&mut Vec::new(), &[picture(0, false)], (16, 16), &[]).is_err());
      assert!(write(&mut Vec::new(), &[], (16, 16), &[]).is_err());
   }
}
