#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    AttachmentPayload, GatewayEvent, Grant, GrantV2, StoreSnapshotEntry, ToastKind,
    Verdict,
};

use super::gif_encode::{
    clamp_resolution, delay_ms_to_cs, encode_animated_gif, generate_petpet_gif, quantize_rgba,
    DEFAULT_DELAY_MS, DEFAULT_RESOLUTION, MAX_DELAY_MS, MAX_RESOLUTION, MIN_DELAY_MS,
    MIN_RESOLUTION, TRANSPARENT_INDEX,
};
use super::image_decode::{decode_png, DecodedImage};
use super::inflate::zlib_decompress;
use super::sprite::{
    build_hand_sprite, render_petpet_frames, FRAME_COUNT, HAND_PALETTE, HAND_PALETTE_INDEX,
};
use super::{
    build_avatar_url, download_filename, is_valid_discord_cdn_url, parse_petpet_command,
    validate_snowflake, Petpet, MAX_AVATAR_CACHE,
};

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = if raw.is_empty() {
        vec![&[][..]]
    } else {
        raw.chunks(65535).collect()
    };
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = u8::from(idx + 1 == chunks.len());
        out.push(is_last);
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&adler32(raw).to_be_bytes());
    out
}

fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

struct TestPngSpec<'a> {
    width: u32,
    height: u32,
    bit_depth: u8,
    color_type: u8,
    interlace: u8,
    palette: Option<&'a [[u8; 3]]>,
    trns: Option<&'a [u8]>,
}

fn encode_test_png(spec: TestPngSpec<'_>, scanlines: &[u8]) -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&spec.width.to_be_bytes());
    ihdr.extend_from_slice(&spec.height.to_be_bytes());
    ihdr.push(spec.bit_depth);
    ihdr.push(spec.color_type);
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(spec.interlace);
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    if let Some(pal) = spec.palette {
        let mut plte = Vec::with_capacity(pal.len() * 3);
        for rgb in pal {
            plte.extend_from_slice(rgb);
        }
        push_png_chunk(&mut out, b"PLTE", &plte);
    }
    if let Some(t) = spec.trns {
        push_png_chunk(&mut out, b"tRNS", t);
    }
    let compressed = zlib_stored(scanlines);
    push_png_chunk(&mut out, b"IDAT", &compressed);
    push_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn make_gradient_rgba_png(width: u32, height: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity((height * (1 + width * 4)) as usize);
    for y in 0..height {
        raw.push(0); // filter: None
        for x in 0..width {
            raw.push(((x * 255) / width.max(1)) as u8);
            raw.push(((y * 255) / height.max(1)) as u8);
            raw.push((((x + y) * 127) / (width + height).max(1)) as u8);
            raw.push(255);
        }
    }
    encode_test_png(
        TestPngSpec {
            width,
            height,
            bit_depth: 8,
            color_type: 6,
            interlace: 0,
            palette: None,
            trns: None,
        },
        &raw,
    )
}

fn make_gradient_image(width: u32, height: u32) -> DecodedImage {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            rgba.push(((x * 19 + y * 7) % 255) as u8);
            rgba.push(((y * 23 + x * 5) % 255) as u8);
            rgba.push(((x ^ y).wrapping_mul(31) % 255) as u8);
            rgba.push(255);
        }
    }
    DecodedImage {
        width,
        height,
        rgba,
    }
}

struct GifBitWriter {
    out: Vec<u8>,
    buf: u64,
    bits: u32,
}

impl GifBitWriter {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            buf: 0,
            bits: 0,
        }
    }

    fn write(&mut self, val: u32, n: u32) {
        self.buf |= u64::from(val) << self.bits;
        self.bits += n;
        while self.bits >= 8 {
            self.out.push((self.buf & 0xFF) as u8);
            self.buf >>= 8;
            self.bits -= 8;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push((self.buf & 0xFF) as u8);
        }
        self.out
    }
}

fn decode_gif_lzw(min_code_size: u8, data: &[u8]) -> Vec<u8> {
    let clear = 1u16 << min_code_size;
    let eoi = clear + 1;
    let mut code_size = u32::from(min_code_size) + 1;
    let mut dict: Vec<Vec<u8>> = (0..=clear + 1).map(|i| vec![i as u8]).collect();
    let mut bit_pos = 0usize;
    let mut out = Vec::new();
    let mut prev: Option<Vec<u8>> = None;

    let read_code = |bit_pos: &mut usize, size: u32| -> Option<u16> {
        let mut val = 0u32;
        for i in 0..size {
            let byte_idx = *bit_pos / 8;
            let bit_idx = *bit_pos % 8;
            let byte = *data.get(byte_idx)?;
            val |= u32::from((byte >> bit_idx) & 1) << i;
            *bit_pos += 1;
        }
        Some(val as u16)
    };

    while let Some(code) = read_code(&mut bit_pos, code_size) {
        if code == clear {
            code_size = u32::from(min_code_size) + 1;
            dict.truncate(usize::from(eoi) + 1);
            prev = None;
            continue;
        }
        if code == eoi {
            break;
        }
        let entry = if usize::from(code) < dict.len() {
            dict[usize::from(code)].clone()
        } else if code as usize == dict.len() {
            let mut next = prev.clone().expect("LZW dictionary sync error");
            next.push(next[0]);
            next
        } else {
            panic!("invalid LZW code {code}, dict len {}", dict.len());
        };
        out.extend_from_slice(&entry);
        if let Some(mut p) = prev {
            p.push(entry[0]);
            if dict.len() < 4096 {
                dict.push(p);
                if dict.len() == (1usize << code_size) && code_size < 12 {
                    code_size += 1;
                }
            }
        }
        prev = Some(entry);
    }
    out
}

#[derive(Debug)]
struct ParsedGif {
    width: u16,
    height: u16,
    gce_delays: Vec<u16>,
    gce_packed: Vec<u8>,
    frame_lzw_lens: Vec<usize>,
    frame_pixels: Vec<Vec<u8>>,
    has_netscape: bool,
}

fn parse_gif89a(bytes: &[u8]) -> ParsedGif {
    assert_eq!(&bytes[0..6], b"GIF89a");
    assert_eq!(*bytes.last().unwrap(), 0x3B, "GIF must end with trailer 0x3B");
    let width = u16::from_le_bytes([bytes[6], bytes[7]]);
    let height = u16::from_le_bytes([bytes[8], bytes[9]]);
    let packed = bytes[10];
    assert_eq!(packed & 0x80, 0x80, "expected Global Color Table");
    let gct_len = 3 * (1usize << ((packed & 0x07) + 1));
    let mut pos = 13 + gct_len;
    let mut gce_delays = Vec::new();
    let mut gce_packed = Vec::new();
    let mut frame_lzw_lens = Vec::new();
    let mut frame_pixels = Vec::new();
    let mut has_netscape = false;

    loop {
        match bytes[pos] {
            0x21 => {
                let label = bytes[pos + 1];
                pos += 2;
                if label == 0xF9 {
                    assert_eq!(bytes[pos], 4);
                    gce_packed.push(bytes[pos + 1]);
                    gce_delays.push(u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]));
                    assert_eq!(bytes[pos + 4], TRANSPARENT_INDEX);
                    assert_eq!(bytes[pos + 5], 0);
                    pos += 6;
                } else if label == 0xFF {
                    let app_len = bytes[pos] as usize;
                    let app_id = &bytes[pos + 1..pos + 1 + app_len];
                    if app_id == b"NETSCAPE2.0" {
                        has_netscape = true;
                    }
                    pos += 1 + app_len;
                    while bytes[pos] != 0 {
                        pos += 1 + bytes[pos] as usize;
                    }
                    pos += 1;
                } else {
                    panic!("unexpected extension 0x{label:02x}");
                }
            }
            0x2C => {
                pos += 10; // skip descriptor header
                let min_code_size = bytes[pos];
                assert_eq!(min_code_size, 8);
                pos += 1;
                let mut lzw_data = Vec::new();
                while bytes[pos] != 0 {
                    let sub_len = bytes[pos] as usize;
                    pos += 1;
                    lzw_data.extend_from_slice(&bytes[pos..pos + sub_len]);
                    pos += sub_len;
                }
                pos += 1; // block terminator
                frame_lzw_lens.push(lzw_data.len());
                frame_pixels.push(decode_gif_lzw(min_code_size, &lzw_data));
            }
            0x3B => {
                assert_eq!(pos + 1, bytes.len(), "unexpected trailing bytes after 0x3B");
                break;
            }
            other => panic!("unexpected GIF block introducer 0x{other:02x} at {pos}"),
        }
    }

    ParsedGif {
        width,
        height,
        gce_delays,
        gce_packed,
        frame_lzw_lens,
        frame_pixels,
        has_netscape,
    }
}

#[test]
fn manifest_matches_catalog_exactly() {
    let m2 = Petpet::manifest_v2();
    let m = &m2.base;
    assert_eq!(m.abi_version, 2);
    assert_eq!(m.id, "petpet");
    assert_eq!(m.name, "petpet");
    assert_eq!(
        m.description,
        "Adds a /petpet slash command to create headpet gifs from any image"
    );
    assert_eq!(m.authors, vec!["aerosstube"]);
    assert_eq!(m.tags, vec!["Fun", "Commands"]);
    assert!(!m.default_enabled);
    assert!(!m.requires_restart);
    assert!(m.settings.is_empty());
    assert!(m.needs.contains(&Grant::Gateway));
    assert!(m.needs.contains(&Grant::OutgoingMessage));
    assert!(m.needs.contains(&Grant::Notifications));
    assert!(m.needs.contains(&Grant::LocalStore));
    assert!(m2.needs_v2.contains(&GrantV2::DiscordStoreRead));
    assert!(m2.needs_v2.contains(&GrantV2::AttachmentFetch));
    assert!(m2.needs_v2.contains(&GrantV2::DownloadsWrite));
    assert_eq!(m2.gateway_events, vec!["READY", "GUILD_CREATE"]);
}

#[test]
fn command_parser_handles_args_and_clamping() {
    assert_eq!(parse_petpet_command("hello world"), Ok(None));
    assert_eq!(parse_petpet_command("/petpets foo"), Ok(None));

    let def = parse_petpet_command("/petpet").unwrap().unwrap();
    assert_eq!(def.user_id, None);
    assert_eq!(def.url, None);
    assert_eq!(def.delay_ms, DEFAULT_DELAY_MS);
    assert_eq!(def.resolution, DEFAULT_RESOLUTION);

    let mention = parse_petpet_command("/petpet <@!110000000000000002> 35 96")
        .unwrap()
        .unwrap();
    assert_eq!(mention.user_id.as_deref(), Some("110000000000000002"));
    assert_eq!(mention.delay_ms, 35);
    assert_eq!(mention.resolution, 96);

    let kv = parse_petpet_command(
        "/petpet url=https://cdn.discordapp.com/avatars/1/abc.png?size=128 delay=1 resolution=512",
    )
    .unwrap()
    .unwrap();
    assert_eq!(kv.delay_ms, MIN_DELAY_MS);
    assert_eq!(kv.resolution, MAX_RESOLUTION);

    let hi = parse_petpet_command("/petpet 110000000000000002 delay=9999 res=4")
        .unwrap()
        .unwrap();
    assert_eq!(hi.delay_ms, MAX_DELAY_MS);
    assert_eq!(hi.resolution, MIN_RESOLUTION);

    assert!(parse_petpet_command("/petpet https://evil.example/a.png").is_err());
    assert!(parse_petpet_command("/petpet http://cdn.discordapp.com/a.png").is_err());
    assert!(parse_petpet_command("/petpet delay=abc").is_err());
    assert!(parse_petpet_command("/petpet resolution=nope").is_err());

    assert!(is_valid_discord_cdn_url("https://cdn.discordapp.com/avatars/1/a.png"));
    assert!(is_valid_discord_cdn_url("https://media.discordapp.net/attachments/1/2/a.png"));
    assert!(!is_valid_discord_cdn_url("https://user@cdn.discordapp.com/a.png"));
    assert!(!is_valid_discord_cdn_url("https://cdn.discordapp.com:8443/a.png"));
    assert!(!is_valid_discord_cdn_url("https://cdn.discordapp.com.evil.test/a.png"));

    assert_eq!(
        build_avatar_url("110000000000000002", Some("a_deadbeef")),
        Some("https://cdn.discordapp.com/avatars/110000000000000002/a_deadbeef.png?size=64".to_owned())
    );
    assert_eq!(validate_snowflake("12345"), None);
    assert_eq!(validate_snowflake("1234567890123456"), None);
    assert_eq!(validate_snowflake("12345678901234567"), Some("12345678901234567"));
    assert_eq!(validate_snowflake("00000000000000000"), None);
    assert_eq!(
        build_avatar_url("110000000000000002", Some("../bad")),
        Some(format!(
            "https://cdn.discordapp.com/embed/avatars/{}.png",
            (110_000_000_000_000_002u64 >> 22) % 6
        ))
    );
}

#[test]
fn inflate_supports_stored_fixed_and_dynamic_huffman_and_rejects_bad_streams() {
    // BTYPE=0 (stored)
    let stored = zlib_stored(b"hello petpet");
    assert_eq!(zlib_decompress(&stored, 64).unwrap(), b"hello petpet");
    assert!(zlib_decompress(&stored, 4).is_err());

    // BTYPE=1 (fixed Huffman): emit "AAA" via literal 'A' (65 => 8-bit 0x30+65 = 0x71 reversed) + EOB (256 => 7-bit 0)
    let mut bw = GifBitWriter::new();
    bw.write(1, 1); // BFINAL
    bw.write(1, 2); // BTYPE = fixed
    let code_a = (0x30u32 + u32::from(b'A')).reverse_bits() >> 24;
    for _ in 0..3 {
        bw.write(code_a, 8);
    }
    bw.write(0, 7); // symbol 256 (EOB)
    let mut fixed = vec![0x78, 0x9C];
    fixed.extend_from_slice(&bw.finish());
    fixed.extend_from_slice(&adler32(b"AAA").to_be_bytes());
    assert_eq!(zlib_decompress(&fixed, 16).unwrap(), b"AAA");

    // BTYPE=1 (fixed Huffman) with LZ77 back-reference: emit "ABC" + match(len=6, dist=3) => "ABCABCABC".
    let mut lzbw = GifBitWriter::new();
    lzbw.write(1, 1); // BFINAL
    lzbw.write(1, 2); // BTYPE = fixed
    for &ch in b"ABC" {
        let code = (0x30u32 + u32::from(ch)).reverse_bits() >> 24;
        lzbw.write(code, 8);
    }
    // sym 260 = len 6 (7-bit code 4 reversed), dist sym 2 = dist 3 (5-bit code 2 reversed).
    lzbw.write((4u32).reverse_bits() >> 25, 7);
    lzbw.write((2u32).reverse_bits() >> 27, 5);
    lzbw.write(0, 7); // EOB
    let mut lz_zlib = vec![0x78, 0x9C];
    lz_zlib.extend_from_slice(&lzbw.finish());
    lz_zlib.extend_from_slice(&adler32(b"ABCABCABC").to_be_bytes());
    assert_eq!(zlib_decompress(&lz_zlib, 16).unwrap(), b"ABCABCABC");

    // BTYPE=2 (dynamic Huffman): minimal tree with symbol 65 ('A', len 1) and symbol 256 (EOB, len 1).
    // Encode code lengths using 1-bit code length symbols 0 and 1.
    let mut dbw = GifBitWriter::new();
    dbw.write(1, 1); // BFINAL
    dbw.write(2, 2); // BTYPE = dynamic
    dbw.write(0, 5); // HLIT = 257
    dbw.write(0, 5); // HDIST = 1
    dbw.write(15, 4); // HCLEN = 19 (all code length entries)
    // CODE_LEN_ORDER: [16,17,18,0,8,7,9,6,10,5,11,4,12,3,13,2,14,1,15]
    for &sym in &[16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15] {
        let cl_len = if sym == 0 || sym == 1 { 1 } else { 0 };
        dbw.write(cl_len, 3);
    }
    // In canonical order, sym 0 -> code 0 (1 bit), sym 1 -> code 1 (1 bit).
    // Emit 257 literal lengths: 0..64=0, 65=1, 66..255=0, 256=1.
    for s in 0..257 {
        let bit = u32::from(s == 65 || s == 256);
        dbw.write(bit, 1);
    }
    // Emit 1 dist length: 0.
    dbw.write(0, 1);
    // Data: 'A' (code 0), 'A' (code 0), EOB (code 1).
    dbw.write(0, 1);
    dbw.write(0, 1);
    dbw.write(1, 1);
    let mut dyn_zlib = vec![0x78, 0x9C];
    dyn_zlib.extend_from_slice(&dbw.finish());
    dyn_zlib.extend_from_slice(&adler32(b"AA").to_be_bytes());
    assert_eq!(zlib_decompress(&dyn_zlib, 16).unwrap(), b"AA");

    // Corrupt Adler-32 and preset dictionary flag must fail.
    let mut bad_crc = stored.clone();
    if let Some(last) = bad_crc.last_mut() {
        *last ^= 0xFF;
    }
    assert!(zlib_decompress(&bad_crc, 64).is_err());
    assert!(zlib_decompress(&[0x78, 0xBB, 0, 0, 0, 0, 0, 1], 64).is_err());
}

#[test]
fn png_decoder_handles_color_types_filters_and_rejects_malformed() {
    // 4x4 RGBA gradient.
    let rgba_png = make_gradient_rgba_png(4, 4);
    let img = decode_png(&rgba_png).unwrap();
    assert_eq!((img.width, img.height), (4, 4));
    assert_eq!(img.rgba.len(), 64);

    // 2x2 Indexed 4-bit PNG with tRNS.
    let pal = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
    let trns = [128, 255, 0];
    let indexed_rows = [0, 0x01, 0, 0x20];
    let idx_png = encode_test_png(
        TestPngSpec {
            width: 2,
            height: 2,
            bit_depth: 4,
            color_type: 3,
            interlace: 0,
            palette: Some(&pal),
            trns: Some(&trns),
        },
        &indexed_rows,
    );
    let idx_img = decode_png(&idx_png).unwrap();
    assert_eq!(&idx_img.rgba[0..4], &[255, 0, 0, 128]);
    assert_eq!(&idx_img.rgba[4..8], &[0, 255, 0, 255]);
    assert_eq!(&idx_img.rgba[8..12], &[0, 0, 255, 0]);

    // 3x2 RGB PNG exercising Sub (1), Up (2), Avg (3), Paeth (4).
    let rgb_filtered = [
        1, 10, 20, 30, 5, 5, 5, 1, 2, 3, // Sub row
        4, 1, 2, 3, 0, 0, 0, 255, 1, 0, // Paeth row
    ];
    let rgb_png = encode_test_png(
        TestPngSpec {
            width: 3,
            height: 2,
            bit_depth: 8,
            color_type: 2,
            interlace: 0,
            palette: None,
            trns: None,
        },
        &rgb_filtered,
    );
    let rgb_img = decode_png(&rgb_png).unwrap();
    assert_eq!(&rgb_img.rgba[0..4], &[10, 20, 30, 255]);
    assert_eq!(&rgb_img.rgba[4..8], &[15, 25, 35, 255]);

    // 2x2 grayscale 8-bit PNG.
    let gray_rows = [0, 50, 150, 2, 10, 20];
    let gray_png = encode_test_png(
        TestPngSpec {
            width: 2,
            height: 2,
            bit_depth: 8,
            color_type: 0,
            interlace: 0,
            palette: None,
            trns: None,
        },
        &gray_rows,
    );
    let gray_img = decode_png(&gray_png).unwrap();
    assert_eq!(&gray_img.rgba[8..12], &[60, 60, 60, 255]);

    // 2x1 gray+alpha PNG.
    let ga_rows = [0, 80, 200, 120, 255];
    let ga_png = encode_test_png(
        TestPngSpec {
            width: 2,
            height: 1,
            bit_depth: 8,
            color_type: 4,
            interlace: 0,
            palette: None,
            trns: None,
        },
        &ga_rows,
    );
    let ga_img = decode_png(&ga_png).unwrap();
    assert_eq!(&ga_img.rgba[0..4], &[80, 80, 80, 200]);

    // Malformed / unsupported inputs must fail cleanly.
    assert!(decode_png(&[]).is_err());
    assert!(decode_png(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 16]).is_err()); // JPEG header
    assert!(decode_png(&rgba_png[..rgba_png.len() - 10]).is_err()); // truncated
    assert!(decode_png(&encode_test_png(
        TestPngSpec {
            width: 0,
            height: 4,
            bit_depth: 8,
            color_type: 6,
            interlace: 0,
            palette: None,
            trns: None,
        },
        &[],
    ))
    .is_err());
    assert!(decode_png(&encode_test_png(
        TestPngSpec {
            width: 257,
            height: 4,
            bit_depth: 8,
            color_type: 6,
            interlace: 0,
            palette: None,
            trns: None,
        },
        &[],
    ))
    .is_err());
    assert!(decode_png(&encode_test_png(
        TestPngSpec {
            width: 2,
            height: 2,
            bit_depth: 8,
            color_type: 6,
            interlace: 1,
            palette: None,
            trns: None,
        },
        &[],
    ))
    .is_err()); // interlaced

    // Chunk CRC-32 mismatches must be rejected for IHDR, PLTE, IDAT, and CRC bytes.
    let mut bad_ihdr_crc = rgba_png.clone();
    bad_ihdr_crc[8 + 4 + 4 + 13] ^= 0x01; // flip last byte of IHDR CRC
    assert!(decode_png(&bad_ihdr_crc).is_err());

    let mut bad_ihdr_data = rgba_png.clone();
    bad_ihdr_data[8 + 4 + 4 + 1] ^= 0x01; // corrupt IHDR byte without updating CRC
    assert!(decode_png(&bad_ihdr_data).is_err());

    let mut bad_plte_crc = idx_png.clone();
    let plte_offset = 8 + (12 + 13) + 8; // IHDR + PLTE length/type
    bad_plte_crc[plte_offset] ^= 0xFF; // corrupt PLTE byte without updating CRC
    assert!(decode_png(&bad_plte_crc).is_err());

    let mut bad_idat_crc = rgba_png.clone();
    let idat_offset = 8 + (12 + 13) + 8; // IHDR + IDAT length/type
    bad_idat_crc[idat_offset] ^= 0xFF; // corrupt IDAT byte without updating CRC
    assert!(decode_png(&bad_idat_crc).is_err());
}

#[test]
fn gif89a_encoder_produces_valid_5_frame_lzw_roundtrip_gif() {
    assert_eq!(delay_ms_to_cs(1), 2);
    assert_eq!(delay_ms_to_cs(20), 2);
    assert_eq!(delay_ms_to_cs(50), 5);
    assert_eq!(delay_ms_to_cs(9999), 100);
    assert_eq!(clamp_resolution(4), MIN_RESOLUTION);
    assert_eq!(clamp_resolution(96), 96);
    assert_eq!(clamp_resolution(512), MAX_RESOLUTION);

    let hand = build_hand_sprite(0);
    assert_eq!(hand.len(), 32 * 32 * 4);
    assert!(hand.as_chunks::<4>().0.contains(&[43, 37, 40, 255]), "expected outline");
    assert!(hand.as_chunks::<4>().0.contains(&[246, 246, 252, 255]), "expected fill");
    for (i, &[r, g, b, a]) in HAND_PALETTE.iter().enumerate() {
        assert_eq!(quantize_rgba(r, g, b, a), HAND_PALETTE_INDEX[i]);
    }
    assert_eq!(quantize_rgba(255, 255, 255, 255), HAND_PALETTE_INDEX[3]);

    let src = make_gradient_image(64, 64);
    let frames = render_petpet_frames(&src, 64);
    assert_eq!(frames.len(), FRAME_COUNT);

    let gif = generate_petpet_gif(&src, 64, 40).unwrap();
    assert_eq!(&gif.bytes[0..6], b"GIF89a");
    assert_eq!(*gif.bytes.last().unwrap(), 0x3B);
    assert_eq!(gif.frame_count, 5);
    assert_eq!(gif.delay_cs, 4);
    assert_eq!(gif.width, 64);
    assert_eq!(gif.height, 64);

    let parsed = parse_gif89a(&gif.bytes);
    assert_eq!((parsed.width, parsed.height), (64, 64));
    assert!(parsed.has_netscape);
    assert_eq!(parsed.gce_delays, vec![4, 4, 4, 4, 4]);
    assert_eq!(parsed.gce_packed, vec![0x09, 0x09, 0x09, 0x09, 0x09]);
    assert_eq!(parsed.frame_lzw_lens.len(), 5);
    assert!(parsed.frame_lzw_lens.iter().all(|&n| n > 0));

    // Verify every single frame LZW-decodes pixel-for-pixel to our quantized input frame.
    let mut distinct_frames = std::collections::HashSet::new();
    for (idx, frame) in frames.iter().enumerate() {
        let expected: Vec<u8> = frame
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| quantize_rgba(p[0], p[1], p[2], p[3]))
            .collect();
        assert_eq!(parsed.frame_pixels[idx], expected, "LZW mismatch on frame {idx}");
        assert!(expected.contains(&TRANSPARENT_INDEX), "frame should preserve transparency");
        distinct_frames.insert(parsed.frame_pixels[idx].clone());
    }
    assert_eq!(distinct_frames.len(), 5, "all 5 animation frames should differ");

    // Verify clamping at both 16 and 128 resolutions.
    let small = generate_petpet_gif(&src, 2, 1).unwrap();
    let parsed_small = parse_gif89a(&small.bytes);
    assert_eq!((parsed_small.width, parsed_small.height), (16, 16));
    assert_eq!(parsed_small.gce_delays, vec![2; 5]);

    let large = generate_petpet_gif(&src, 999, 9999).unwrap();
    let parsed_large = parse_gif89a(&large.bytes);
    assert_eq!((parsed_large.width, parsed_large.height), (128, 128));
    assert_eq!(parsed_large.gce_delays, vec![100; 5]);
    assert!(large.bytes.len() <= 512 * 1024);

    // Direct render_petpet_frames calls clamp resolution safely (no OOM/overflow).
    let clamped_hi = render_petpet_frames(&src, u16::MAX);
    assert_eq!(clamped_hi.len(), FRAME_COUNT);
    assert!(clamped_hi.iter().all(|f| f.len() == 128 * 128 * 4));
    let clamped_lo = render_petpet_frames(&src, 0);
    assert_eq!(clamped_lo.len(), FRAME_COUNT);
    assert!(clamped_lo.iter().all(|f| f.len() == 16 * 16 * 4));

    // Invalid frame counts/sizes rejected cleanly.
    assert!(encode_animated_gif(&[], 32, 2).is_err());
    assert!(generate_petpet_gif(&DecodedImage { width: 0, height: 1, rgba: vec![] }, 32, 20).is_err());
}

#[test]
fn end_to_end_64x64_png_to_looping_gif89a() {
    let png = make_gradient_rgba_png(64, 64);
    let decoded = decode_png(&png).unwrap();
    assert_eq!((decoded.width, decoded.height), (64, 64));
    let gif = generate_petpet_gif(&decoded, u32::from(DEFAULT_RESOLUTION), DEFAULT_DELAY_MS).unwrap();
    assert_eq!(&gif.bytes[0..6], b"GIF89a");
    assert!(!gif.bytes.is_empty());
    let parsed = parse_gif89a(&gif.bytes);
    assert_eq!((parsed.width, parsed.height), (64, 64));
    assert!(parsed.has_netscape);
    assert_eq!(parsed.frame_lzw_lens.len(), FRAME_COUNT);
    assert!(parsed.frame_pixels.iter().all(|f| f.len() == 64 * 64));
}

#[test]
fn gateway_deserializers_tolerate_null_and_oversized_arrays() {
    let mut h: TestHarnessV2<Petpet> = TestHarnessV2::new();
    h.enable().unwrap();

    // Null users array must not drop READY or ready.user.
    h.dispatch_gateway(&GatewayEvent {
        name: "READY".to_owned(),
        payload_json: serde_json::json!({
            "user": { "id": "100000000000000001", "avatar": "self_hash" },
            "users": null
        })
        .to_string(),
        current_user_id: Some("100000000000000001".to_owned()),
    });
    assert_eq!(h.plugin().avatar_cache_len(), 1);

    // Null members array must be ignored cleanly.
    h.dispatch_gateway(&GatewayEvent {
        name: "GUILD_CREATE".to_owned(),
        payload_json: serde_json::json!({ "members": null }).to_string(),
        current_user_id: Some("100000000000000001".to_owned()),
    });
    assert_eq!(h.plugin().avatar_cache_len(), 1);

    // Oversized READY.users (> 2000) drains excess via IgnoredAny and caps cache at 512.
    let users: Vec<_> = (1..=2500u64)
        .map(|i| {
            serde_json::json!({
                "id": (300_000_000_000_000_000u64 + i).to_string(),
                "avatar": format!("u{i}")
            })
        })
        .collect();
    h.dispatch_gateway(&GatewayEvent {
        name: "READY".to_owned(),
        payload_json: serde_json::json!({
            "user": { "id": "100000000000000001", "avatar": "self_hash" },
            "users": users
        })
        .to_string(),
        current_user_id: Some("100000000000000001".to_owned()),
    });
    assert_eq!(h.plugin().avatar_cache_len(), MAX_AVATAR_CACHE);

    // Oversized GUILD_CREATE.members (> 2000) with null entries drains cleanly and stays capped.
    let members: Vec<_> = (1..=2500u64)
        .map(|i| {
            if i == 1 {
                serde_json::Value::Null
            } else {
                serde_json::json!({
                    "user": {
                        "id": (400_000_000_000_000_000u64 + i).to_string(),
                        "avatar": format!("m{i}")
                    }
                })
            }
        })
        .collect();
    h.dispatch_gateway(&GatewayEvent {
        name: "GUILD_CREATE".to_owned(),
        payload_json: serde_json::json!({ "members": members }).to_string(),
        current_user_id: Some("100000000000000001".to_owned()),
    });
    assert_eq!(h.plugin().avatar_cache_len(), MAX_AVATAR_CACHE);
}

#[test]
fn plugin_lifecycle_gateway_store_fetch_and_local_store() {
    let mut h: TestHarnessV2<Petpet> = TestHarnessV2::new();
    h.enable().unwrap();

    // Typed READY/GUILD_CREATE parsing caps avatar cache at 512.
    h.dispatch_gateway(&GatewayEvent {
        name: "READY".to_owned(),
        payload_json: serde_json::json!({
            "user": { "id": "100000000000000001", "avatar": "a_selfhash" },
            "users": [{ "id": "100000000000000002", "avatar": "hash_two" }],
            "ignored_giant_field": { "nested": [1, 2, 3] }
        })
        .to_string(),
        current_user_id: Some("100000000000000001".to_owned()),
    });
    assert_eq!(h.plugin().avatar_cache_len(), 2);

    let members: Vec<_> = (1..=600u64)
        .map(|i| {
            serde_json::json!({
                "user": { "id": (200_000_000_000_000_000u64 + i).to_string(), "avatar": format!("h{i}") }
            })
        })
        .collect();
    h.dispatch_gateway(&GatewayEvent {
        name: "GUILD_CREATE".to_owned(),
        payload_json: serde_json::json!({ "members": members }).to_string(),
        current_user_id: Some("100000000000000001".to_owned()),
    });
    assert_eq!(h.plugin().avatar_cache_len(), MAX_AVATAR_CACHE);

    // Non-CDN URL rejected before calling fetch_attachment.
    let bad_url = h.dispatch_outgoing(
        r#"{"channel_id":"555","content":"/petpet https://example.com/evil.png"}"#,
    );
    assert_eq!(bad_url, Verdict::Block);
    assert!(h.host().attachment_fetches.is_empty());
    assert_eq!(h.host().typed_toasts.last().map(|t| t.1), Some(ToastKind::Failure));

    // Normal chat passes untouched.
    assert_eq!(
        h.dispatch_outgoing(r#"{"channel_id":"555","content":"just chatting"}"#),
        Verdict::Pass
    );

    // /petpet user triggers store_read -> fetch_attachment -> GIF89a generation -> LocalStore.
    let verdict = h.dispatch_outgoing(
        r#"{"channel_id":"555","content":"/petpet 110000000000000002 delay=30 resolution=48"}"#,
    );
    assert_eq!(verdict, Verdict::Block);
    assert_eq!(h.host().store_reads.len(), 1);
    let store_req = h.host().store_reads[0].0;

    h.dispatch_store_response(
        store_req,
        Ok(&[StoreSnapshotEntry {
            query_index: 0,
            found: true,
            snapshot_json: Some(r#"{"id":"110000000000000002","avatar":"deadbeef"}"#.to_owned()),
        }]),
    );
    assert_eq!(h.host().attachment_fetches.len(), 1);
    let (fetch_req, ref fetched_url) = h.host().attachment_fetches[0];
    assert_eq!(
        fetched_url,
        "https://cdn.discordapp.com/avatars/110000000000000002/deadbeef.png?size=64"
    );

    let png = make_gradient_rgba_png(32, 32);
    h.dispatch_attachment_response(
        fetch_req,
        Ok(&AttachmentPayload {
            content_type: Some("image/png".to_owned()),
            bytes: png,
        }),
    );

    let gif = h.plugin().last_generated_gif().expect("GIF should be cached");
    assert_eq!((gif.width, gif.height, gif.delay_cs, gif.frame_count), (48, 48, 3, 5));
    let parsed = parse_gif89a(&gif.bytes);
    assert_eq!(parsed.gce_delays, vec![3; 5]);
    assert!(h.host().v1.store.contains_key("last_gif"));
    assert_eq!(h.host().saved_bytes.len(), 1);
    assert_eq!(h.host().saved_bytes[0].0, "petpet-110000000000000002.gif");
    assert_eq!(h.host().saved_bytes[0].1, gif.bytes);
    assert_eq!(h.host().typed_toasts.last().map(|t| t.1), Some(ToastKind::Success));
    assert!(h
        .host()
        .typed_toasts
        .last()
        .is_some_and(|(m, _)| m.contains("petpet-110000000000000002.gif")));

    // Malformed attachment fails gracefully without overwriting last_gif.
    let prev_meta = h.host().v1.store.get("last_gif").cloned();
    assert_eq!(
        h.dispatch_outgoing(
            r#"{"channel_id":"555","content":"/petpet https://cdn.discordapp.com/attachments/1/2/bad.png"}"#
        ),
        Verdict::Block
    );
    let bad_fetch_req = h.host().attachment_fetches.last().unwrap().0;
    h.dispatch_attachment_response(
        bad_fetch_req,
        Ok(&AttachmentPayload {
            content_type: Some("image/jpeg".to_owned()),
            bytes: vec![0xFF, 0xD8, 0xFF, 0xE0],
        }),
    );
    assert_eq!(h.host().typed_toasts.last().map(|t| t.1), Some(ToastKind::Failure));
    assert_eq!(h.host().v1.store.get("last_gif"), prev_meta.as_ref());

    // Missing channel_id falls back to active_channel_id() for local notices.
    h.host_mut().v1.active_channel_id = Some("999000000000000001".to_owned());
    let notices_before = h.host().v1.local_notices.len();
    assert_eq!(
        h.dispatch_outgoing(r#"{"content":"/petpet delay=nope"}"#),
        Verdict::Block
    );
    assert_eq!(h.host().v1.local_notices.len(), notices_before + 1);
    assert_eq!(
        h.host().v1.local_notices.last().map(|n| n.0.as_str()),
        Some("999000000000000001")
    );

    // Disable cleans up caches and last_gif.
    h.disable();
    assert_eq!(h.plugin().avatar_cache_len(), 0);
    assert!(h.plugin().last_generated_gif().is_none());
}

#[test]
fn download_filename_sanitizes_fallback_user_id_and_url_mode_uses_default() {
    assert_eq!(
        download_filename(Some("110000000000000002")),
        "petpet-110000000000000002.gif"
    );
    assert_eq!(
        download_filename(Some(" 110000000000000002 ")),
        "petpet-110000000000000002.gif"
    );
    for invalid in [
        None,
        Some(""),
        Some("   "),
        Some("../evil"),
        Some("..\\evil"),
        Some("110000000000000002/../../evil"),
        Some("12345"),
        Some("00000000000000000"),
    ] {
        assert_eq!(
            download_filename(invalid),
            "petpet.gif",
            "expected safe fallback for {invalid:?}"
        );
    }

    let mut h: TestHarnessV2<Petpet> = TestHarnessV2::new();
    h.enable().unwrap();
    assert_eq!(
        h.dispatch_outgoing(
            r#"{"channel_id":"555","content":"/petpet https://cdn.discordapp.com/attachments/1/2/ok.png"}"#
        ),
        Verdict::Block
    );
    let fetch_req = h.host().attachment_fetches[0].0;
    h.dispatch_attachment_response(
        fetch_req,
        Ok(&AttachmentPayload {
            content_type: Some("image/png".to_owned()),
            bytes: make_gradient_rgba_png(32, 32),
        }),
    );
    assert_eq!(h.host().saved_bytes.len(), 1);
    assert_eq!(h.host().saved_bytes[0].0, "petpet.gif");
}
