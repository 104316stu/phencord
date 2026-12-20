//! Clean-room MIT 32x32 pixel-art cat sprite sheet (16x16 2-bpp upscaled 2x).
#![forbid(unsafe_code)]

/// Logical width and height of a rendered cat sprite in pixels.
pub const SPRITE_DIM: usize = 32;
/// Source grid dimension (each pixel upscales 2x2 into `SPRITE_DIM`).
const SRC_DIM: usize = 16;
/// Byte length of a single premultiplied RGBA/BGRA 32x32 frame.
pub const FRAME_BYTES: usize = SPRITE_DIM * SPRITE_DIM * 4;

/// Named pose frames for the `oneko` cat animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpriteId {
   Idle,
   Alert,
   Sleep1,
   Sleep2,
   Tired,
   Scratch1,
   Scratch2,
   RunN1,
   RunN2,
   RunS1,
   RunS2,
   RunE1,
   RunE2,
   RunW1,
   RunW2,
   RunNE1,
   RunNE2,
   RunNW1,
   RunNW2,
   RunSE1,
   RunSE2,
   RunSW1,
   RunSW2,
}

impl SpriteId {
   /// All distinct sprite variants in canonical order.
   pub const ALL: [SpriteId; 23] = [
      Self::Idle,
      Self::Alert,
      Self::Sleep1,
      Self::Sleep2,
      Self::Tired,
      Self::Scratch1,
      Self::Scratch2,
      Self::RunN1,
      Self::RunN2,
      Self::RunS1,
      Self::RunS2,
      Self::RunE1,
      Self::RunE2,
      Self::RunW1,
      Self::RunW2,
      Self::RunNE1,
      Self::RunNE2,
      Self::RunNW1,
      Self::RunNW2,
      Self::RunSE1,
      Self::RunSE2,
      Self::RunSW1,
      Self::RunSW2,
   ];
}

const fn encode_row(s: &str) -> u32 {
   let bytes = s.as_bytes();
   assert!(bytes.len() == SRC_DIM);
   let mut bits = 0u32;
   let mut x = 0usize;
   while x < SRC_DIM {
      let code: u32 = match bytes[x] {
         b'.' => 0,
         b'#' => 1,
         b'W' => 2,
         b'P' => 3,
         _ => panic!("invalid sprite pixel char"),
      };
      bits |= code << (x * 2);
      x += 1;
   }
   bits
}

const fn encode_sprite(rows: [&str; SRC_DIM]) -> [u32; SRC_DIM] {
   let mut out = [0u32; SRC_DIM];
   let mut y = 0usize;
   while y < SRC_DIM {
      out[y] = encode_row(rows[y]);
      y += 1;
   }
   out
}

const fn flip_h(frame: [u32; SRC_DIM]) -> [u32; SRC_DIM] {
   let mut out = [0u32; SRC_DIM];
   let mut y = 0usize;
   while y < SRC_DIM {
      let row = frame[y];
      let mut flipped = 0u32;
      let mut x = 0usize;
      while x < SRC_DIM {
         let code = (row >> (x * 2)) & 0b11;
         flipped |= code << ((SRC_DIM - 1 - x) * 2);
         x += 1;
      }
      out[y] = flipped;
      y += 1;
   }
   out
}

#[rustfmt::skip]
const FRAME_IDLE: [u32; SRC_DIM] = encode_sprite([
   "..##......##....",
   ".#P##....##P#...",
   ".#PP######PP#...",
   ".#WWWWWWWWWW#...",
   ".#WW#WWWW#WW#...",
   ".#WWWWPPWWWW#...",
   ".#WWW####WWW#...",
   "..#WWWWWWWW#..#.",
   "..#WWWWWWWW#.#W#",
   ".#WWWWWWWWWW##W#",
   ".#WWWWWWWWWW#W#.",
   ".#WWWWWWWWWW#W#.",
   ".#WWW#WW#WWW##..",
   ".#WWW#WW#WWW#...",
   "..###.##.###....",
   "................",
]);

#[rustfmt::skip]
const FRAME_ALERT: [u32; SRC_DIM] = encode_sprite([
   "..##......##..#.",
   ".#P#......#P#.#.",
   ".#PP#....#PP#.#.",
   ".#WW######WW#...",
   ".#WWWWWWWWWW#.#.",
   ".#W##WWWW##W#...",
   ".#W##WPPW##W#...",
   ".#WWWW##WWWW#...",
   "..#WWWWWWWW#....",
   ".#WWWWWWWWWW#...",
   ".#WWWWWWWWWW#...",
   ".#WWW####WWW#...",
   ".#WW#WWWW#WW#...",
   ".#WW#....#WW#...",
   "..##......##....",
   "................",
]);

#[rustfmt::skip]
const FRAME_SLEEP1: [u32; SRC_DIM] = encode_sprite([
   "................",
   "...........###..",
   "............#...",
   "...........#....",
   "...........###..",
   "..##....##......",
   ".#P##..##P#.....",
   ".#WW####WW#.....",
   ".#WWWWWWWW###...",
   ".#W##WW##WWWW#..",
   ".#WWWWPPWWWWW#..",
   "#WWWWWWWWWWWWW#.",
   "#WWWWWW###WWWW#.",
   ".#WWWWWWWWWWW#..",
   "..###########...",
   "................",
]);

#[rustfmt::skip]
const FRAME_SLEEP2: [u32; SRC_DIM] = encode_sprite([
   "..........####..",
   "............#...",
   "...........#....",
   "..........####..",
   "................",
   "................",
   "..##....##......",
   ".#P##..##P#.....",
   ".#WW####WW###...",
   ".#W##WW##WWWW#..",
   ".#WWWWPPWWWWW#..",
   "#WWWWWWWWWWWWW#.",
   "#WWWWWW####WWW#.",
   ".#WWWWWWWWWWWW#.",
   "..############..",
   "................",
]);

#[rustfmt::skip]
const FRAME_TIRED: [u32; SRC_DIM] = encode_sprite([
   "................",
   ".###......###...",
   "#PWW######WWP#..",
   ".#WWWWWWWWWW#...",
   ".#WWWWWWWWWW#...",
   ".#W##WWWW##W#...",
   ".#WWWWPPWWWW#...",
   ".#WWW#PP#WWW#...",
   "..#WW####WW#..#.",
   "..#WWWWWWWW#.#W#",
   ".#WWWWWWWWWW##W#",
   ".#WWWWWWWWWW#W#.",
   ".#WWW#WW#WWW##..",
   ".#WWW#WW#WWW#...",
   "..###.##.###....",
   "................",
]);

#[rustfmt::skip]
const FRAME_SCRATCH1: [u32; SRC_DIM] = encode_sprite([
   "...##...##......",
   "..#P##.##P#.....",
   "..#WWWWWWW#..##.",
   "..#WW#W#WW#.#PW#",
   "..#WWWWPPW#.#W#.",
   "..#WWWWWW####W#.",
   "...#WWWWWWWW##..",
   "..#WWWWWWWW#....",
   ".#WWWWWWWWW#....",
   "#W#WWWWWWWW#....",
   "#W#WWWWWWWW#....",
   ".##WWWWWWWW#.#..",
   "..#WW#WW#WW##...",
   "..#WW#..#WW#....",
   "...##....##.....",
   "................",
]);

#[rustfmt::skip]
const FRAME_SCRATCH2: [u32; SRC_DIM] = encode_sprite([
   "................",
   "...##...##...#..",
   "..#P##.##P#..#..",
   "..#WWWWWWW#.....",
   "..#WW#W#WW#..#..",
   "..#WWWWPPW#.....",
   "..#WWWWWWW#.....",
   "...#WWWWWWW###..",
   "..#WWWWWWWWWPW#.",
   ".#WWWWWWWWW###..",
   "#W#WWWWWWWW#....",
   "#W#WWWWWWWW#....",
   ".##WW#WW#WW#....",
   "..#WW#..#WW#....",
   "...##....##.....",
   "................",
]);

#[rustfmt::skip]
const FRAME_RUN_N1: [u32; SRC_DIM] = encode_sprite([
   "...##....##.....",
   "..#W##..##W#....",
   "..#WWWWWWWW#....",
   "..#WWWWWWWW#....",
   "...#WWWWWW#.....",
   "..#WWWWWWWW#....",
   ".#WWWWWWWWWW#...",
   ".#WWWWWWWWWW#...",
   ".#WW#WWWW#WW#...",
   ".#W#.####.#W#...",
   "..#..#WW#..#....",
   ".....#WW#.......",
   "......#W#.......",
   "......#W#.......",
   ".......#........",
   "................",
]);

#[rustfmt::skip]
const FRAME_RUN_N2: [u32; SRC_DIM] = encode_sprite([
   "...##....##.....",
   "..#W##..##W#....",
   "..#WWWWWWWW#....",
   "..#WWWWWWWW#....",
   "...#WWWWWW#.....",
   "..#WWWWWWWW#....",
   ".#WWWWWWWWWW#...",
   ".#WWWWWWWWWW#...",
   "..#WWWWWWWW#....",
   ".#W#.####.#W#...",
   ".#W#.#WW#.#W#...",
   "..#..#WW#..#....",
   ".....#W#........",
   ".....#W#........",
   "......#.........",
   "................",
]);

#[rustfmt::skip]
const FRAME_RUN_S1: [u32; SRC_DIM] = encode_sprite([
   ".......#........",
   "......#W#.......",
   "..##..#W#.##....",
   ".#P##.##.##P#...",
   ".#PP######PP#...",
   ".#WWWWWWWWWW#...",
   ".#WW#WWWW#WW#...",
   ".#WWWWPPWWWW#...",
   ".#WWW####WWW#...",
   "..#WWWWWWWW#....",
   ".#WWWWWWWWWW#...",
   ".#W#WWWWWW#W#...",
   ".#W##WWWW##W#...",
   "..#..####..#....",
   ".....#WW#.......",
   "......##........",
]);

#[rustfmt::skip]
const FRAME_RUN_S2: [u32; SRC_DIM] = encode_sprite([
   "........#.......",
   ".......#W#......",
   "..##...#W#.##...",
   ".#P##..##.#P#...",
   ".#PP######PP#...",
   ".#WWWWWWWWWW#...",
   ".#WW#WWWW#WW#...",
   ".#WWWWPPWWWW#...",
   ".#WWW####WWW#...",
   "..#WWWWWWWW#....",
   ".#WWWWWWWWWW#...",
   ".#WWWWWWWWWW#...",
   "..#WW#WW#WW#....",
   "..#W#.##.#W#....",
   "...#......#.....",
   "................",
]);

#[rustfmt::skip]
const FRAME_RUN_E1: [u32; SRC_DIM] = encode_sprite([
   "..........##.##.",
   ".........#P##PW#",
   ".........#WWWW#.",
   ".........#WW#W#.",
   "#........#WWWPP#",
   "#W#..#####WWWW#.",
   ".#W##WWWWWWWW#..",
   "..#WWWWWWWWW#...",
   "..#WWWWWWWW#....",
   ".#WW#WWWW#WW#...",
   "#WW#.#WW#.#WW#..",
   "#W#..#W#...#W#..",
   ".#...##.....#...",
   "................",
   "................",
   "................",
]);

#[rustfmt::skip]
const FRAME_RUN_E2: [u32; SRC_DIM] = encode_sprite([
   "................",
   "..........##.##.",
   ".........#P##PW#",
   ".##......#WWWW#.",
   "#WW#.....#WW#W#.",
   ".##..#####WWWPP#",
   "...##WWWWWWWWW#.",
   "..#WWWWWWWWWW#..",
   "..#WWWWWWWWW#...",
   "...#WWWWWWW#....",
   "...#WW###WW#....",
   "..#WW#...#WW#...",
   "..#W#.....#W#...",
   "...#.......#....",
   "................",
   "................",
]);

#[rustfmt::skip]
const FRAME_RUN_NE1: [u32; SRC_DIM] = encode_sprite([
   "..........##.##.",
   ".........#P##PW#",
   ".........#WWWW#.",
   ".........#WW#W#.",
   "........#WWWWP#.",
   "......##WWWWWW#.",
   "....##WWWWWWW#..",
   "...#WWWWWWWW#...",
   "..#WWWWWWWW#....",
   ".#W##WWWWW#.#...",
   "#W#.#WW#WW##W#..",
   ".#..#W#.#W#.##..",
   "....##...#......",
   "................",
   "................",
   "................",
]);

#[rustfmt::skip]
const FRAME_RUN_NE2: [u32; SRC_DIM] = encode_sprite([
   "..........##.##.",
   ".........#P##PW#",
   ".........#WWWW#.",
   ".........#WW#W#.",
   "........#WWWWP#.",
   "......##WWWWWW#.",
   "....##WWWWWWW#..",
   "...#WWWWWWWW#...",
   "..#WWWWWWWWW#...",
   "..#WW#WW#WW##...",
   ".#W#.#W#.#W##W#.",
   "#W#..##...#..##.",
   ".#..............",
   "................",
   "................",
   "................",
]);

#[rustfmt::skip]
const FRAME_RUN_SE1: [u32; SRC_DIM] = encode_sprite([
   ".#..............",
   "#W#.............",
   ".#W#..##...##...",
   "..#W##WW###WW#..",
   "...#WWWWWWWWWW#.",
   "...#WWWWWWWWW#..",
   "....#WWWWW##W##.",
   "....#WWWW#PP#P#.",
   "....#WWWWWW#WW#.",
   "...#WW#WWWW#PP#.",
   "..#WW#.#WWW###..",
   "..#W#...#WW#....",
   "...#.....##.....",
   "................",
   "................",
   "................",
]);

#[rustfmt::skip]
const FRAME_RUN_SE2: [u32; SRC_DIM] = encode_sprite([
   "................",
   "##..............",
   "#W#..##...##....",
   ".#W##WW###WW#...",
   "..#WWWWWWWWWW#..",
   "...#WWWWWWWWW#..",
   "...#WWWWWW##W##.",
   "...#WWWWW#PP#P#.",
   "...#WWWWWWW#WW#.",
   "...#WWW#WWW#PP#.",
   "...#WW#.#WWW##..",
   "....#W#..#W#....",
   "....##...##.....",
   "................",
   "................",
   "................",
]);

const FRAME_RUN_W1: [u32; SRC_DIM] = flip_h(FRAME_RUN_E1);
const FRAME_RUN_W2: [u32; SRC_DIM] = flip_h(FRAME_RUN_E2);
const FRAME_RUN_NW1: [u32; SRC_DIM] = flip_h(FRAME_RUN_NE1);
const FRAME_RUN_NW2: [u32; SRC_DIM] = flip_h(FRAME_RUN_NE2);
const FRAME_RUN_SW1: [u32; SRC_DIM] = flip_h(FRAME_RUN_SE1);
const FRAME_RUN_SW2: [u32; SRC_DIM] = flip_h(FRAME_RUN_SE2);

const fn sprite_rows(id: SpriteId) -> &'static [u32; SRC_DIM] {
   match id {
      SpriteId::Idle => &FRAME_IDLE,
      SpriteId::Alert => &FRAME_ALERT,
      SpriteId::Sleep1 => &FRAME_SLEEP1,
      SpriteId::Sleep2 => &FRAME_SLEEP2,
      SpriteId::Tired => &FRAME_TIRED,
      SpriteId::Scratch1 => &FRAME_SCRATCH1,
      SpriteId::Scratch2 => &FRAME_SCRATCH2,
      SpriteId::RunN1 => &FRAME_RUN_N1,
      SpriteId::RunN2 => &FRAME_RUN_N2,
      SpriteId::RunS1 => &FRAME_RUN_S1,
      SpriteId::RunS2 => &FRAME_RUN_S2,
      SpriteId::RunE1 => &FRAME_RUN_E1,
      SpriteId::RunE2 => &FRAME_RUN_E2,
      SpriteId::RunW1 => &FRAME_RUN_W1,
      SpriteId::RunW2 => &FRAME_RUN_W2,
      SpriteId::RunNE1 => &FRAME_RUN_NE1,
      SpriteId::RunNE2 => &FRAME_RUN_NE2,
      SpriteId::RunNW1 => &FRAME_RUN_NW1,
      SpriteId::RunNW2 => &FRAME_RUN_NW2,
      SpriteId::RunSE1 => &FRAME_RUN_SE1,
      SpriteId::RunSE2 => &FRAME_RUN_SE2,
      SpriteId::RunSW1 => &FRAME_RUN_SW1,
      SpriteId::RunSW2 => &FRAME_RUN_SW2,
   }
}

#[inline]
const fn palette_pixel(code: u32, bgra: bool) -> [u8; 4] {
   // All non-transparent colors have alpha = 0xFF, so premultiplied values are
   // exact.
   match (code, bgra) {
      (1, false) => [0x18, 0x18, 0x1C, 0xFF],
      (1, true) => [0x1C, 0x18, 0x18, 0xFF],
      (2, _) => [0xFF, 0xFF, 0xFF, 0xFF],
      (3, false) => [0xFF, 0x9E, 0xB5, 0xFF],
      (3, true) => [0xB5, 0x9E, 0xFF, 0xFF],
      _ => [0x00, 0x00, 0x00, 0x00],
   }
}

/// Renders `sprite_id` into a premultiplied 32x32 RGBA (`bgra = false`) or BGRA
/// (`bgra = true`) pixel buffer using crisp nearest-neighbor 2x upscaling.
pub fn render_frame(sprite_id: SpriteId, dst: &mut [u8; FRAME_BYTES], bgra: bool) {
   let rows = sprite_rows(sprite_id);
   for (sy, &row_bits) in rows.iter().enumerate() {
      for sx in 0..SRC_DIM {
         let code = (row_bits >> (sx * 2)) & 0b11;
         let px = palette_pixel(code, bgra);
         let base_x = sx * 2;
         let base_y = sy * 2;
         for dy in 0..2 {
            let row_off = (base_y + dy) * SPRITE_DIM * 4;
            for dx in 0..2 {
               let off = row_off + (base_x + dx) * 4;
               dst[off..off + 4].copy_from_slice(&px);
            }
         }
      }
   }
}
