//! Pure-Rust, zero-dependency, bounded PNG decoder for Discord avatars and attachments.

#![forbid(unsafe_code)]

use crate::inflate::zlib_decompress;

const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
/// Maximum accepted source PNG dimension (keeps peak heap and Pulley64 fuel bounded).
pub const MAX_SOURCE_DIM: u32 = 256;
/// Maximum accepted compressed IDAT bytes across a PNG (512 KiB).
pub const MAX_IDAT_BYTES: usize = 512 * 1024;

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &b in bytes {
        let idx = ((crc ^ u32::from(b)) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
    }
    crc
}

fn verify_chunk_crc(kind: &[u8], data: &[u8], expected: u32) -> Result<(), &'static str> {
    let mut crc = 0xFFFF_FFFFu32;
    crc = crc32_update(crc, kind);
    crc = crc32_update(crc, data);
    if !crc != expected {
        return Err("PNG chunk CRC-32 mismatch");
    }
    Ok(())
}

/// Decoded RGBA8 image (`rgba.len() == width * height * 4`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct PngHeader {
    width: u32,
    height: u32,
    bit_depth: u8,
    color_type: u8,
}

fn read_u32_be(bytes: &[u8], offset: usize) -> Result<u32, &'static str> {
    let slice = bytes
        .get(offset..offset.saturating_add(4))
        .ok_or("truncated PNG integer")?;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let a_i = i32::from(a);
    let b_i = i32::from(b);
    let c_i = i32::from(c);
    let p = a_i + b_i - c_i;
    let pa = (p - a_i).abs();
    let pb = (p - b_i).abs();
    let pc = (p - c_i).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn validate_ihdr(data: &[u8]) -> Result<PngHeader, &'static str> {
    if data.len() != 13 {
        return Err("invalid PNG IHDR length");
    }
    let width = read_u32_be(data, 0)?;
    let height = read_u32_be(data, 4)?;
    if width == 0 || height == 0 {
        return Err("PNG dimensions must be non-zero");
    }
    if width > MAX_SOURCE_DIM || height > MAX_SOURCE_DIM {
        return Err("PNG dimensions exceed 256x256 limit");
    }
    let bit_depth = data[8];
    let color_type = data[9];
    let compression = data[10];
    let filter = data[11];
    let interlace = data[12];
    if compression != 0 || filter != 0 {
        return Err("unsupported PNG compression or filter method");
    }
    if interlace != 0 {
        return Err("interlaced PNG images are not supported");
    }
    let valid_depth = match color_type {
        0 => matches!(bit_depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => bit_depth == 8,
        3 => matches!(bit_depth, 1 | 2 | 4 | 8),
        _ => false,
    };
    if !valid_depth {
        return Err("unsupported PNG color type or bit depth");
    }
    Ok(PngHeader {
        width,
        height,
        bit_depth,
        color_type,
    })
}

fn unfilter_row(
    filter: u8,
    src: &[u8],
    prev: &[u8],
    dst: &mut [u8],
    bpp: usize,
) -> Result<(), &'static str> {
    if src.len() != dst.len() || prev.len() != dst.len() {
        return Err("PNG scanline length mismatch");
    }
    match filter {
        0 => dst.copy_from_slice(src),
        1 => {
            let split = bpp.min(src.len());
            dst[..split].copy_from_slice(&src[..split]);
            for i in split..src.len() {
                dst[i] = src[i].wrapping_add(dst[i - bpp]);
            }
        }
        2 => {
            for ((d, &s), &p) in dst.iter_mut().zip(src).zip(prev) {
                *d = s.wrapping_add(p);
            }
        }
        3 => {
            let split = bpp.min(src.len());
            for i in 0..split {
                dst[i] = src[i].wrapping_add(prev[i] >> 1);
            }
            for i in split..src.len() {
                let avg = (u16::from(dst[i - bpp]) + u16::from(prev[i])) >> 1;
                dst[i] = src[i].wrapping_add(avg as u8);
            }
        }
        4 => {
            let split = bpp.min(src.len());
            for i in 0..split {
                dst[i] = src[i].wrapping_add(paeth(0, prev[i], 0));
            }
            for i in split..src.len() {
                dst[i] = src[i].wrapping_add(paeth(dst[i - bpp], prev[i], prev[i - bpp]));
            }
        }
        _ => return Err("invalid PNG scanline filter"),
    }
    Ok(())
}

fn unpack_sub_byte(row: &[u8], x: usize, bit_depth: u8) -> u8 {
    let shift_bits = usize::from(bit_depth);
    let bit_pos = x * shift_bits;
    let byte_idx = bit_pos / 8;
    let inner = 8 - shift_bits - (bit_pos % 8);
    let mask = (1u8 << bit_depth) - 1;
    let raw = row.get(byte_idx).copied().unwrap_or(0);
    (raw >> inner) & mask
}

fn expand_gray(val: u8, bit_depth: u8) -> u8 {
    match bit_depth {
        1 => if val != 0 { 255 } else { 0 },
        2 => val * 85,
        4 => val * 17,
        _ => val,
    }
}

fn row_to_rgba(
    header: &PngHeader,
    row: &[u8],
    palette: &[[u8; 3]],
    trns: &[u8],
    out_rgba: &mut [u8],
) -> Result<(), &'static str> {
    let width = header.width as usize;
    match header.color_type {
        0 => {
            let key_gray = if trns.len() >= 2 {
                Some(trns[1])
            } else {
                None
            };
            for x in 0..width {
                let raw = if header.bit_depth == 8 {
                    row[x]
                } else {
                    unpack_sub_byte(row, x, header.bit_depth)
                };
                let g = expand_gray(raw, header.bit_depth);
                let a = if key_gray == Some(raw) { 0 } else { 255 };
                let base = x * 4;
                out_rgba[base] = g;
                out_rgba[base + 1] = g;
                out_rgba[base + 2] = g;
                out_rgba[base + 3] = a;
            }
        }
        2 => {
            let key_rgb = if trns.len() >= 6 {
                Some([trns[1], trns[3], trns[5]])
            } else {
                None
            };
            for x in 0..width {
                let s = x * 3;
                let rgb = [row[s], row[s + 1], row[s + 2]];
                let a = if key_rgb == Some(rgb) { 0 } else { 255 };
                let d = x * 4;
                out_rgba[d] = rgb[0];
                out_rgba[d + 1] = rgb[1];
                out_rgba[d + 2] = rgb[2];
                out_rgba[d + 3] = a;
            }
        }
        3 => {
            if palette.is_empty() {
                return Err("indexed PNG missing PLTE chunk");
            }
            for x in 0..width {
                let idx = if header.bit_depth == 8 {
                    row[x] as usize
                } else {
                    unpack_sub_byte(row, x, header.bit_depth) as usize
                };
                let Some(&[r, g, b]) = palette.get(idx) else {
                    return Err("indexed PNG palette index out of range");
                };
                let a = trns.get(idx).copied().unwrap_or(255);
                let d = x * 4;
                out_rgba[d] = r;
                out_rgba[d + 1] = g;
                out_rgba[d + 2] = b;
                out_rgba[d + 3] = a;
            }
        }
        4 => {
            for x in 0..width {
                let s = x * 2;
                let g = row[s];
                let a = row[s + 1];
                let d = x * 4;
                out_rgba[d] = g;
                out_rgba[d + 1] = g;
                out_rgba[d + 2] = g;
                out_rgba[d + 3] = a;
            }
        }
        6 => {
            out_rgba.copy_from_slice(&row[..width * 4]);
        }
        _ => return Err("unsupported PNG color type"),
    }
    Ok(())
}

/// Decodes a non-interlaced PNG byte slice into bounded RGBA8 pixels.
pub fn decode_png(bytes: &[u8]) -> Result<DecodedImage, &'static str> {
    if bytes.len() < 8 || bytes[..8] != PNG_SIG {
        return Err("unsupported or malformed image (expected PNG)");
    }

    let mut pos = 8usize;
    let mut header: Option<PngHeader> = None;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    let mut saw_iend = false;

    while pos < bytes.len() {
        let len = read_u32_be(bytes, pos)? as usize;
        let kind_start = pos.checked_add(4).ok_or("PNG chunk overflow")?;
        let data_start = kind_start.checked_add(4).ok_or("PNG chunk overflow")?;
        let data_end = data_start.checked_add(len).ok_or("PNG chunk overflow")?;
        let next_pos = data_end.checked_add(4).ok_or("PNG chunk overflow")?;
        if next_pos > bytes.len() {
            return Err("truncated PNG chunk");
        }
        let kind = &bytes[kind_start..data_start];
        let data = &bytes[data_start..data_end];
        let expected_crc = read_u32_be(bytes, data_end)?;
        verify_chunk_crc(kind, data, expected_crc)?;

        match kind {
            b"IHDR" => {
                if header.is_some() {
                    return Err("duplicate PNG IHDR chunk");
                }
                header = Some(validate_ihdr(data)?);
            }
            b"PLTE" => {
                if header.is_none()
                    || data.is_empty()
                    || !data.len().is_multiple_of(3)
                    || data.len() > 768
                {
                    return Err("invalid PNG PLTE chunk");
                }
                palette.clear();
                for &tri in data.as_chunks::<3>().0 {
                    palette.push(tri);
                }
            }
            b"tRNS" => {
                if header.is_none() || data.len() > 256 {
                    return Err("invalid PNG tRNS chunk");
                }
                trns = data.to_vec();
            }
            b"IDAT" => {
                if header.is_none() {
                    return Err("PNG IDAT before IHDR");
                }
                if idat.len().saturating_add(data.len()) > MAX_IDAT_BYTES {
                    return Err("PNG IDAT exceeds 512 KiB limit");
                }
                idat.extend_from_slice(data);
            }
            b"IEND" => {
                saw_iend = true;
                break;
            }
            _ => {}
        }
        pos = next_pos;
    }

    if !saw_iend {
        return Err("missing PNG IEND chunk");
    }
    let header = header.ok_or("missing PNG IHDR chunk")?;
    if idat.is_empty() {
        return Err("missing PNG image data");
    }

    let channels = match header.color_type {
        0 | 3 => 1usize,
        2 => 3usize,
        4 => 2usize,
        6 => 4usize,
        _ => return Err("unsupported PNG color type"),
    };
    let bits_per_pixel = channels
        .checked_mul(usize::from(header.bit_depth))
        .ok_or("PNG bit depth overflow")?;
    let row_bytes = (header.width as usize)
        .checked_mul(bits_per_pixel)
        .and_then(|bits| bits.checked_add(7))
        .map(|bits| bits / 8)
        .ok_or("PNG row byte overflow")?;
    let bpp = bits_per_pixel.div_ceil(8);
    let stride = row_bytes.checked_add(1).ok_or("PNG stride overflow")?;
    let expected_raw = stride
        .checked_mul(header.height as usize)
        .ok_or("PNG image size overflow")?;

    let raw = zlib_decompress(&idat, expected_raw)?;
    if raw.len() != expected_raw {
        return Err("PNG decompressed byte count mismatch");
    }

    let rgba_len = (header.width as usize)
        .checked_mul(header.height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or("PNG RGBA buffer overflow")?;
    let mut rgba = vec![0u8; rgba_len];
    let mut prev = vec![0u8; row_bytes];
    let mut curr = vec![0u8; row_bytes];
    let out_row_len = (header.width as usize) * 4;

    for y in 0..(header.height as usize) {
        let base = y * stride;
        let filter = raw[base];
        let src = &raw[base + 1..base + stride];
        unfilter_row(filter, src, &prev, &mut curr, bpp)?;
        let dst = &mut rgba[y * out_row_len..(y + 1) * out_row_len];
        row_to_rgba(&header, &curr, &palette, &trns, dst)?;
        std::mem::swap(&mut prev, &mut curr);
    }

    Ok(DecodedImage {
        width: header.width,
        height: header.height,
        rgba,
    })
}
