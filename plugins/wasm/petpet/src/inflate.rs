//! Minimal pure-Rust RFC 1950 (zlib) + RFC 1951 (DEFLATE) inflater with strict output bounds.

#![forbid(unsafe_code)]

const MAX_BITS: usize = 15;
const FAST_BITS: usize = 9;
const FAST_SIZE: usize = 1 << FAST_BITS;

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CODE_LEN_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    bits: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            bits: 0,
        }
    }

    fn refill(&mut self) {
        while self.bits <= 56 {
            let Some(&b) = self.data.get(self.pos) else {
                break;
            };
            self.buf |= u64::from(b) << self.bits;
            self.bits += 8;
            self.pos += 1;
        }
    }

    fn peek(&mut self, n: u32) -> u64 {
        if self.bits < n {
            self.refill();
        }
        self.buf & ((1u64 << n) - 1)
    }

    fn read_bits(&mut self, n: u32) -> Result<u32, &'static str> {
        if n == 0 {
            return Ok(0);
        }
        if self.bits < n {
            self.refill();
        }
        if self.bits < n {
            return Err("truncated deflate stream");
        }
        let val = (self.buf & ((1u64 << n) - 1)) as u32;
        self.buf >>= n;
        self.bits -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let skip = self.bits & 7;
        if skip > 0 {
            self.buf >>= skip;
            self.bits -= skip;
        }
    }

    fn copy_aligned_bytes(&mut self, mut count: usize, out: &mut Vec<u8>) -> Result<(), &'static str> {
        while count > 0 && self.bits >= 8 {
            out.push((self.buf & 0xFF) as u8);
            self.buf >>= 8;
            self.bits -= 8;
            count -= 1;
        }
        if count == 0 {
            return Ok(());
        }
        let end = self
            .pos
            .checked_add(count)
            .ok_or("truncated deflate stream")?;
        let slice = self
            .data
            .get(self.pos..end)
            .ok_or("truncated deflate stream")?;
        out.extend_from_slice(slice);
        self.pos = end;
        Ok(())
    }
}

struct Huffman {
    counts: [u16; MAX_BITS + 1],
    symbols: Vec<u16>,
    fast: [u32; FAST_SIZE],
}

fn reverse_low_bits(val: u32, len: u32) -> u32 {
    let mut x = val;
    let mut r = 0u32;
    for _ in 0..len {
        r = (r << 1) | (x & 1);
        x >>= 1;
    }
    r
}

impl Huffman {
    fn from_lengths(lengths: &[u8]) -> Result<Self, &'static str> {
        let mut counts = [0u16; MAX_BITS + 1];
        for &len in lengths {
            let idx = usize::from(len);
            if idx > MAX_BITS {
                return Err("invalid huffman code length");
            }
            if idx > 0 {
                counts[idx] = counts[idx]
                    .checked_add(1)
                    .ok_or("huffman table overflow")?;
            }
        }

        let mut left = 1i32;
        for &c in &counts[1..] {
            left <<= 1;
            left -= i32::from(c);
            if left < 0 {
                return Err("oversubscribed huffman tree");
            }
        }

        let mut offsets = [0usize; MAX_BITS + 1];
        let mut total = 0usize;
        for len in 1..=MAX_BITS {
            offsets[len] = total;
            total += usize::from(counts[len]);
        }

        let mut symbols = vec![0u16; total];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let l = usize::from(len);
                let slot = offsets[l];
                if let Some(dst) = symbols.get_mut(slot) {
                    *dst = sym as u16;
                }
                offsets[l] += 1;
            }
        }

        let mut fast = [0u32; FAST_SIZE];
        let mut code = 0u32;
        let mut idx = 0usize;
        for (len, &raw_count) in counts.iter().enumerate().take(FAST_BITS + 1).skip(1) {
            let count = usize::from(raw_count);
            for _ in 0..count {
                let sym = u32::from(symbols[idx]);
                let rev = reverse_low_bits(code, len as u32) as usize;
                let step = 1usize << len;
                let entry = (sym << 8) | (len as u32);
                let mut pos = rev;
                while pos < FAST_SIZE {
                    fast[pos] = entry;
                    pos += step;
                }
                code += 1;
                idx += 1;
            }
            code <<= 1;
        }

        Ok(Self {
            counts,
            symbols,
            fast,
        })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, &'static str> {
        let peek = reader.peek(FAST_BITS as u32) as usize;
        let entry = self.fast[peek];
        if entry != 0 {
            let len = entry & 0xFF;
            if reader.bits >= len {
                reader.buf >>= len;
                reader.bits -= len;
                return Ok((entry >> 8) as u16);
            }
        }

        let mut code = 0u32;
        let mut first = 0u32;
        let mut index = 0usize;
        for len in 1..=MAX_BITS {
            code |= reader.read_bits(1)?;
            let count = u32::from(self.counts[len]);
            if code < first + count {
                let offset = index + (code - first) as usize;
                return self
                    .symbols
                    .get(offset)
                    .copied()
                    .ok_or("invalid huffman symbol");
            }
            index += count as usize;
            first = first
                .checked_add(count)
                .and_then(|v| v.checked_shl(1))
                .ok_or("huffman decode overflow")?;
            code <<= 1;
        }
        Err("invalid huffman code")
    }
}

fn fixed_tables() -> Result<(Huffman, Huffman), &'static str> {
    let mut lit_len = [0u8; 288];
    lit_len[0..=143].fill(8);
    lit_len[144..=255].fill(9);
    lit_len[256..=279].fill(7);
    lit_len[280..=287].fill(8);
    let dist = [5u8; 32];
    Ok((Huffman::from_lengths(&lit_len)?, Huffman::from_lengths(&dist)?))
}

fn dynamic_tables(reader: &mut BitReader<'_>) -> Result<(Huffman, Huffman), &'static str> {
    let hlit = reader.read_bits(5)? as usize + 257;
    let hdist = reader.read_bits(5)? as usize + 1;
    let hclen = reader.read_bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err("invalid dynamic huffman header");
    }

    let mut cl_lens = [0u8; 19];
    for i in 0..hclen {
        cl_lens[CODE_LEN_ORDER[i]] = reader.read_bits(3)? as u8;
    }
    let cl_tree = Huffman::from_lengths(&cl_lens)?;

    let total = hlit + hdist;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = cl_tree.decode(reader)?;
        match sym {
            0..=15 => lengths.push(sym as u8),
            16 => {
                let Some(&prev) = lengths.last() else {
                    return Err("invalid huffman repeat code");
                };
                let repeat = reader.read_bits(2)? as usize + 3;
                if lengths.len() + repeat > total {
                    return Err("huffman length overflow");
                }
                lengths.resize(lengths.len() + repeat, prev);
            }
            17 => {
                let repeat = reader.read_bits(3)? as usize + 3;
                if lengths.len() + repeat > total {
                    return Err("huffman length overflow");
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            18 => {
                let repeat = reader.read_bits(7)? as usize + 11;
                if lengths.len() + repeat > total {
                    return Err("huffman length overflow");
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            _ => return Err("invalid code length symbol"),
        }
    }

    let lit_tree = Huffman::from_lengths(&lengths[..hlit])?;
    let dist_tree = Huffman::from_lengths(&lengths[hlit..])?;
    Ok((lit_tree, dist_tree))
}

fn decode_huffman_block(
    reader: &mut BitReader<'_>,
    lit_tree: &Huffman,
    dist_tree: &Huffman,
    out: &mut Vec<u8>,
    max_out: usize,
) -> Result<(), &'static str> {
    loop {
        let sym = lit_tree.decode(reader)?;
        match sym {
            0..=255 => {
                if out.len() >= max_out {
                    return Err("decompressed data exceeds limit");
                }
                out.push(sym as u8);
            }
            256 => return Ok(()),
            257..=285 => {
                let len_idx = (sym - 257) as usize;
                let extra = LEN_EXTRA[len_idx];
                let length = usize::from(LEN_BASE[len_idx]) + reader.read_bits(u32::from(extra))? as usize;

                let dist_sym = dist_tree.decode(reader)? as usize;
                if dist_sym >= DIST_BASE.len() {
                    return Err("invalid distance symbol");
                }
                let d_extra = DIST_EXTRA[dist_sym];
                let distance =
                    usize::from(DIST_BASE[dist_sym]) + reader.read_bits(u32::from(d_extra))? as usize;
                if distance == 0 || distance > out.len() {
                    return Err("invalid back-reference distance");
                }
                if out.len().saturating_add(length) > max_out {
                    return Err("decompressed data exceeds limit");
                }
                let start = out.len() - distance;
                if distance >= length {
                    out.extend_from_within(start..start + length);
                } else if distance == 1 {
                    let b = out[start];
                    out.resize(out.len() + length, b);
                } else {
                    out.reserve(length);
                    for i in 0..length {
                        let b = out[start + i];
                        out.push(b);
                    }
                }
            }
            _ => return Err("invalid literal/length symbol"),
        }
    }
}

fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521;
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for chunk in data.chunks(5552) {
        let (quads, rem) = chunk.as_chunks::<4>();
        for &[b0, b1, b2, b3] in quads {
            s1 += u32::from(b0);
            s2 += s1;
            s1 += u32::from(b1);
            s2 += s1;
            s1 += u32::from(b2);
            s2 += s1;
            s1 += u32::from(b3);
            s2 += s1;
        }
        for &b in rem {
            s1 += u32::from(b);
            s2 += s1;
        }
        s1 %= MOD_ADLER;
        s2 %= MOD_ADLER;
    }
    (s2 << 16) | s1
}

/// Decompresses an RFC 1950 zlib stream, rejecting corrupt checksums, presets, or excess output.
pub fn zlib_decompress(input: &[u8], max_out: usize) -> Result<Vec<u8>, &'static str> {
    if input.len() < 6 {
        return Err("truncated zlib stream");
    }
    let cmf = input[0];
    let flg = input[1];
    if (cmf & 0x0F) != 8 || (cmf >> 4) > 7 {
        return Err("unsupported zlib compression header");
    }
    if ((u16::from(cmf) << 8) | u16::from(flg)) % 31 != 0 {
        return Err("invalid zlib header checksum");
    }
    if (flg & 0x20) != 0 {
        return Err("preset zlib dictionaries are not supported");
    }

    let expected_adler = u32::from_be_bytes([
        input[input.len() - 4],
        input[input.len() - 3],
        input[input.len() - 2],
        input[input.len() - 1],
    ]);
    let deflate_bytes = &input[2..input.len() - 4];

    let mut reader = BitReader::new(deflate_bytes);
    let mut out = Vec::with_capacity(max_out.min(64 * 1024));
    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                reader.align_byte();
                let len = reader.read_bits(16)? as u16;
                let nlen = reader.read_bits(16)? as u16;
                if len != !nlen {
                    return Err("invalid stored deflate block length");
                }
                let count = usize::from(len);
                if out.len().saturating_add(count) > max_out {
                    return Err("decompressed data exceeds limit");
                }
                reader.copy_aligned_bytes(count, &mut out)?;
            }
            1 => {
                let (lit, dist) = fixed_tables()?;
                decode_huffman_block(&mut reader, &lit, &dist, &mut out, max_out)?;
            }
            2 => {
                let (lit, dist) = dynamic_tables(&mut reader)?;
                decode_huffman_block(&mut reader, &lit, &dist, &mut out, max_out)?;
            }
            _ => return Err("invalid deflate block type"),
        }
        if bfinal != 0 {
            break;
        }
    }

    if adler32(&out) != expected_adler {
        return Err("zlib Adler-32 checksum mismatch");
    }
    Ok(out)
}
