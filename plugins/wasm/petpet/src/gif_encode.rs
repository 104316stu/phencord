//! Pure-Rust, zero-`unsafe`, zero-dependency animated GIF89a encoder.

#![forbid(unsafe_code)]

use crate::image_decode::DecodedImage;
use crate::sprite::{render_petpet_indices_into, FRAME_COUNT};

/// Minimum allowed output GIF resolution (pixels).
pub const MIN_RESOLUTION: u16 = 16;
/// Maximum allowed output GIF resolution (pixels) to stay inside WASM fuel/memory budgets.
pub const MAX_RESOLUTION: u16 = 128;
/// Default output GIF resolution (pixels).
pub const DEFAULT_RESOLUTION: u16 = 64;
/// Minimum frame delay in milliseconds (2 centiseconds in GIF89a).
pub const MIN_DELAY_MS: u32 = 20;
/// Maximum frame delay in milliseconds (100 centiseconds in GIF89a).
pub const MAX_DELAY_MS: u32 = 1000;
/// Default frame delay in milliseconds.
pub const DEFAULT_DELAY_MS: u32 = 20;
/// Maximum encoded animated GIF size (512 KiB).
pub const MAX_GIF_BYTES: usize = 512 * 1024;
/// Reserved transparent palette index.
pub const TRANSPARENT_INDEX: u8 = 255;

const CLEAR_CODE: u16 = 256;
const EOI_CODE: u16 = 257;
const FIRST_FREE_CODE: u16 = 258;
const MAX_LZW_CODE: u16 = 4095;
const TABLE_SIZE: usize = 8192;
const TABLE_MASK: usize = TABLE_SIZE - 1;
const WHITE_SUBSTITUTE_INDEX: u8 = 254;
const GLOBAL_PALETTE: [u8; 768] = {
    let mut pal = [0u8; 768];
    let mut idx = 0usize;
    while idx < 256 {
        let r3 = (idx >> 5) & 0x07;
        let g3 = (idx >> 2) & 0x07;
        let b2 = idx & 0x03;
        let off = idx * 3;
        pal[off] = ((r3 * 255 + 3) / 7) as u8;
        pal[off + 1] = ((g3 * 255 + 3) / 7) as u8;
        pal[off + 2] = (b2 * 85) as u8;
        idx += 1;
    }
    // Crisp gloved-hand outline, shading, and fill at their exact 3-3-2 slots.
    pal[36 * 3] = 43;
    pal[36 * 3 + 1] = 37;
    pal[36 * 3 + 2] = 40;
    pal[219 * 3] = 212;
    pal[219 * 3 + 1] = 218;
    pal[219 * 3 + 2] = 234;
    pal[WHITE_SUBSTITUTE_INDEX as usize * 3] = 246;
    pal[WHITE_SUBSTITUTE_INDEX as usize * 3 + 1] = 246;
    pal[WHITE_SUBSTITUTE_INDEX as usize * 3 + 2] = 252;
    pal[TRANSPARENT_INDEX as usize * 3] = 0;
    pal[TRANSPARENT_INDEX as usize * 3 + 1] = 0;
    pal[TRANSPARENT_INDEX as usize * 3 + 2] = 0;
    pal
};

/// Completed animated GIF89a artifact plus compact summary metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedGif {
    pub width: u16,
    pub height: u16,
    pub delay_cs: u16,
    pub frame_count: u8,
    pub checksum: u64,
    pub bytes: Vec<u8>,
}

/// Clamps output resolution into `16..=128`.
pub fn clamp_resolution(raw: u32) -> u16 {
    raw.clamp(u32::from(MIN_RESOLUTION), u32::from(MAX_RESOLUTION)) as u16
}

/// Clamps delay in milliseconds into `20..=1000` and converts to GIF89a centiseconds (`2..=100`).
pub fn delay_ms_to_cs(delay_ms: u32) -> u16 {
    let clamped = delay_ms.clamp(MIN_DELAY_MS, MAX_DELAY_MS);
    ((clamped + 5) / 10).clamp(2, 100) as u16
}

/// Builds the 256-color Global Color Table using a fast 3-3-2 RGB layout:
/// - index `36`: hand outline accent `[43, 37, 40]`
/// - index `219`: hand shading accent `[212, 218, 234]`
/// - index `254`: off-white glove fill / opaque white substitute `[246, 246, 252]`
/// - index `255`: transparent slot
pub fn build_global_palette() -> [u8; 768] {
    GLOBAL_PALETTE
}

/// Maps an RGBA pixel to the 256-entry 3-3-2 Global Color Table using bit-shifts only.
#[inline]
pub fn quantize_rgba(r: u8, g: u8, b: u8, a: u8) -> u8 {
    if a < 128 {
        return TRANSPARENT_INDEX;
    }
    let idx = (r & 0xE0) | ((g >> 3) & 0x1C) | (b >> 6);
    if idx == TRANSPARENT_INDEX {
        WHITE_SUBSTITUTE_INDEX
    } else {
        idx
    }
}

struct SubBlockBitWriter<'a> {
    out: &'a mut Vec<u8>,
    sub_block: [u8; 255],
    sub_len: usize,
    bit_buf: u32,
    bit_count: u8,
}

impl<'a> SubBlockBitWriter<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Self {
            out,
            sub_block: [0u8; 255],
            sub_len: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    fn push_byte(&mut self, byte: u8) -> Result<(), &'static str> {
        self.sub_block[self.sub_len] = byte;
        self.sub_len += 1;
        if self.sub_len == 255 {
            self.flush_sub_block()?;
        }
        Ok(())
    }

    fn flush_sub_block(&mut self) -> Result<(), &'static str> {
        if self.sub_len == 0 {
            return Ok(());
        }
        if self.out.len().saturating_add(1 + self.sub_len) > MAX_GIF_BYTES {
            return Err("generated GIF exceeds 512 KiB limit");
        }
        self.out.push(self.sub_len as u8);
        self.out.extend_from_slice(&self.sub_block[..self.sub_len]);
        self.sub_len = 0;
        Ok(())
    }

    fn write_code(&mut self, code: u16, bits: u8) -> Result<(), &'static str> {
        self.bit_buf |= u32::from(code) << self.bit_count;
        self.bit_count += bits;
        while self.bit_count >= 8 {
            let byte = (self.bit_buf & 0xFF) as u8;
            self.bit_buf >>= 8;
            self.bit_count -= 8;
            self.push_byte(byte)?;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(), &'static str> {
        if self.bit_count > 0 {
            let byte = (self.bit_buf & 0xFF) as u8;
            self.push_byte(byte)?;
        }
        self.flush_sub_block()?;
        if self.out.len() >= MAX_GIF_BYTES {
            return Err("generated GIF exceeds 512 KiB limit");
        }
        self.out.push(0x00);
        Ok(())
    }
}

struct LzwTable {
    keys: Vec<u32>,
    codes: Vec<u16>,
    gens: Vec<u16>,
    gen: u16,
}

impl LzwTable {
    fn new() -> Self {
        Self {
            keys: vec![0u32; TABLE_SIZE],
            codes: vec![0u16; TABLE_SIZE],
            gens: vec![0u16; TABLE_SIZE],
            gen: 1,
        }
    }

    fn clear(&mut self) {
        self.gen = self.gen.wrapping_add(1);
        if self.gen == 0 {
            self.gens.fill(0);
            self.gen = 1;
        }
    }

    fn find_or_insert(&mut self, key: u32, new_code: Option<u16>) -> Option<u16> {
        let mut slot = ((key.wrapping_mul(2_654_435_761)) >> 19) as usize & TABLE_MASK;
        for _ in 0..TABLE_SIZE {
            if self.gens[slot] != self.gen {
                if let Some(code) = new_code {
                    self.gens[slot] = self.gen;
                    self.keys[slot] = key;
                    self.codes[slot] = code;
                }
                return None;
            }
            if self.keys[slot] == key {
                return Some(self.codes[slot]);
            }
            slot = (slot + 1) & TABLE_MASK;
        }
        None
    }
}

fn encode_lzw_frame(
    indices: &[u8],
    table: &mut LzwTable,
    out: &mut Vec<u8>,
) -> Result<(), &'static str> {
    if indices.is_empty() {
        return Err("empty GIF frame");
    }
    if out.len() >= MAX_GIF_BYTES {
        return Err("generated GIF exceeds 512 KiB limit");
    }
    out.push(8); // LZW minimum code size for 256-color table.

    table.clear();
    let mut writer = SubBlockBitWriter::new(out);
    let mut code_size = 9u8;
    let mut next_code = FIRST_FREE_CODE;
    writer.write_code(CLEAR_CODE, code_size)?;

    let mut prefix = u16::from(indices[0]);
    for &pixel in &indices[1..] {
        let key = (u32::from(prefix) << 8) | u32::from(pixel);
        let insert_code = if next_code <= MAX_LZW_CODE {
            Some(next_code)
        } else {
            None
        };
        if let Some(found) = table.find_or_insert(key, insert_code) {
            prefix = found;
        } else {
            writer.write_code(prefix, code_size)?;
            if next_code <= MAX_LZW_CODE {
                let just_added = next_code;
                next_code += 1;
                if just_added == (1u16 << code_size) && code_size < 12 {
                    code_size += 1;
                }
            } else {
                writer.write_code(CLEAR_CODE, code_size)?;
                table.clear();
                code_size = 9;
                next_code = FIRST_FREE_CODE;
            }
            prefix = u16::from(pixel);
        }
    }

    writer.write_code(prefix, code_size)?;
    writer.write_code(EOI_CODE, code_size)?;
    writer.finish()
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3u64);
    }
    hash
}

fn write_gif_preamble(out: &mut Vec<u8>, res: u16) {
    out.extend_from_slice(b"GIF89a");
    out.extend_from_slice(&res.to_le_bytes());
    out.extend_from_slice(&res.to_le_bytes());
    out.push(0xF7); // GCT present, 8-bit color resolution, unsorted, 256 colors.
    out.push(TRANSPARENT_INDEX);
    out.push(0x00); // default pixel aspect ratio.
    out.extend_from_slice(&GLOBAL_PALETTE);
    // NETSCAPE2.0 looping application extension (loop count = 0 -> infinite).
    out.extend_from_slice(&[
        0x21, 0xFF, 0x0B, b'N', b'E', b'T', b'S', b'C', b'A', b'P', b'E', b'2', b'.', b'0', 0x03,
        0x01, 0x00, 0x00, 0x00,
    ]);
}

fn write_frame_header(out: &mut Vec<u8>, res: u16, delay_cs: u16) {
    // Graphic Control Extension: disposal=2 (restore bg), transparency flag=1.
    out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x09]);
    out.extend_from_slice(&delay_cs.to_le_bytes());
    out.push(TRANSPARENT_INDEX);
    out.push(0x00);

    // Image Descriptor (full canvas, local color table absent, non-interlaced).
    out.push(0x2C);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&res.to_le_bytes());
    out.extend_from_slice(&res.to_le_bytes());
    out.push(0x00);
}

fn finish_gif(mut out: Vec<u8>, res: u16, delay_cs: u16) -> Result<GeneratedGif, &'static str> {
    if out.len() >= MAX_GIF_BYTES {
        return Err("generated GIF exceeds 512 KiB limit");
    }
    out.push(0x3B); // GIF trailer.
    let checksum = fnv1a_64(&out);
    Ok(GeneratedGif {
        width: res,
        height: res,
        delay_cs,
        frame_count: FRAME_COUNT as u8,
        checksum,
        bytes: out,
    })
}

/// Encodes 5 RGBA8 frames of size `resolution x resolution` into a looping animated GIF89a.
pub fn encode_animated_gif(
    frames: &[Vec<u8>],
    resolution: u16,
    delay_cs: u16,
) -> Result<GeneratedGif, &'static str> {
    let res = clamp_resolution(u32::from(resolution));
    let px_count = usize::from(res) * usize::from(res);
    let expected_rgba = px_count * 4;
    if frames.len() != FRAME_COUNT {
        return Err("expected exactly 5 animation frames");
    }
    for frame in frames {
        if frame.len() != expected_rgba {
            return Err("animation frame buffer size mismatch");
        }
    }

    let mut out = Vec::with_capacity(8192);
    write_gif_preamble(&mut out, res);

    let mut indices = vec![TRANSPARENT_INDEX; px_count];
    let mut table = LzwTable::new();

    for frame in frames {
        write_frame_header(&mut out, res, delay_cs);
        for (dst, rgba) in indices.iter_mut().zip(frame.as_chunks::<4>().0) {
            *dst = quantize_rgba(rgba[0], rgba[1], rgba[2], rgba[3]);
        }
        encode_lzw_frame(&indices, &mut table, &mut out)?;
    }

    finish_gif(out, res, delay_cs)
}

/// Renders and encodes a complete animated petpet GIF89a from a decoded RGBA image.
pub fn generate_petpet_gif(
    src: &DecodedImage,
    resolution: u32,
    delay_ms: u32,
) -> Result<GeneratedGif, &'static str> {
    if src.width == 0 || src.height == 0 {
        return Err("source image dimensions must be non-zero");
    }
    let expected = (src.width as usize)
        .checked_mul(src.height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or("source image buffer overflow")?;
    if src.rgba.len() != expected {
        return Err("source image RGBA buffer size mismatch");
    }
    let res = clamp_resolution(resolution);
    let res_usize = usize::from(res);
    let delay_cs = delay_ms_to_cs(delay_ms);

    let mut out = Vec::with_capacity(8192);
    write_gif_preamble(&mut out, res);

    let mut indices = vec![TRANSPARENT_INDEX; res_usize * res_usize];
    let mut table = LzwTable::new();
    for frame_idx in 0..FRAME_COUNT {
        write_frame_header(&mut out, res, delay_cs);
        render_petpet_indices_into(src, res_usize, frame_idx, &mut indices);
        encode_lzw_frame(&indices, &mut table, &mut out)?;
    }

    finish_gif(out, res, delay_cs)
}
