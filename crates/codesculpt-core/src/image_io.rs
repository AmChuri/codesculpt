//! Minimal dependency-free image readers. For `heightmap()`, `trace()` and `displace()`: PNG
//! (8/16-bit gray, gray+alpha, RGB, RGBA, palette; non-interlaced) and Netpbm PGM/PPM (P2, P3, P5,
//! P6) as luminance in 0..1 ([`decode`]). For photo textures: PNG and baseline JPEG
//! ([`crate::jpeg`]) as grey or RGB samples ([`decode_image`]).

/// A grayscale image, row-major from the top-left, values 0..1 (and alpha 0..1 if present).
#[derive(Clone, Debug)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f64>,
    pub alpha: Option<Vec<f64>>,
}

pub fn decode(bytes: &[u8]) -> Result<Gray, String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes)
    } else if bytes.len() > 2 && bytes[0] == b'P' && matches!(bytes[1], b'2' | b'3' | b'5' | b'6') {
        decode_pnm(bytes)
    } else if let Some(kind) = other_format(bytes) {
        Err(format!("image: {kind} is not supported: save the picture as PNG (or PGM/PPM)"))
    } else {
        Err("image: unsupported format (use PNG, or PGM/PPM)".into())
    }
}

/// A colour or grey picture for photo textures (`mat(map=...)`), row-major from the top-left.
/// Alpha is dropped (`has_alpha` says it was there); palette PNGs come out as RGB.
#[derive(Clone, Debug)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    /// 1 (grey) or 3 (RGB) samples per pixel.
    pub chans: usize,
    pub px: Samples,
    pub has_alpha: bool,
    /// EXIF orientation of a JPEG (1 = as stored); the pixels are already turned upright.
    pub orientation: u8,
}

/// Image samples at their stored precision.
#[derive(Clone, Debug)]
pub enum Samples {
    U8(Vec<u8>),
    U16(Vec<u16>),
}

impl Image {
    /// Sample `k` (`pixel * chans + channel`) scaled to `0..=65535`.
    #[inline]
    pub fn get16(&self, k: usize) -> u16 {
        match &self.px {
            Samples::U8(v) => u16::from(v[k]) * 257,
            Samples::U16(v) => v[k],
        }
    }
}

/// Formats [`decode_image`] reads, for error messages.
pub const IMAGE_FORMATS: &str = "JPEG (baseline) or PNG";

/// Decode a JPEG or PNG for a photo texture. `max_px` caps `w * h`.
pub fn decode_image(bytes: &[u8], max_px: usize) -> Result<Image, String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png_image(bytes, max_px)
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        crate::jpeg::decode(bytes, max_px)
    } else if let Some(kind) = other_format(bytes) {
        Err(format!("{kind} is not supported: save the picture as {IMAGE_FORMATS}"))
    } else if bytes.is_empty() {
        Err(format!("empty file (expected {IMAGE_FORMATS})"))
    } else {
        Err(format!("unknown image format (expected {IMAGE_FORMATS})"))
    }
}

/// The size-cap error shared by the PNG and JPEG readers.
pub(crate) fn too_many_pixels(w: usize, h: usize, max_px: usize) -> String {
    let side = (max_px as f64).sqrt() as usize;
    format!(
        "image is {w}x{h} ({:.1} MP); the limit is {:.1} MP ({side}x{side}): use a smaller (2K or 4K) version",
        (w * h) as f64 / 1e6,
        max_px as f64 / 1e6
    )
}

/// PNG -> [`Image`]: every colour type and bit depth; 16-bit stays 16-bit.
fn png_image(bytes: &[u8], max_px: usize) -> Result<Image, String> {
    let r = png_unfilter(bytes, max_px)?;
    let (w, h, depth) = (r.w, r.h, r.depth);
    let has_alpha = matches!(r.ctype, 4 | 6) || !r.trns.is_empty();
    let chans = if matches!(r.ctype, 0 | 4) { 1 } else { 3 };
    let row = |y: usize| &r.img[y * r.stride..(y + 1) * r.stride];
    if depth == 16 {
        let step = match r.ctype {
            0 => 1,
            4 => 2,
            2 => 3,
            _ => 4,
        };
        let mut px = Vec::with_capacity(w * h * chans);
        for y in 0..h {
            let rw = row(y);
            for x in 0..w {
                for c in 0..chans {
                    let k = 2 * (x * step + c);
                    px.push(u16::from_be_bytes([rw[k], rw[k + 1]]));
                }
            }
        }
        return Ok(Image { w, h, chans, px: Samples::U16(px), has_alpha, orientation: 1 });
    }
    let mut px = Vec::with_capacity(w * h * chans);
    let maxv = (1u32 << depth) - 1;
    // k-th sample of a row at a depth below 8, scaled to 0..255
    let small = |rw: &[u8], k: usize| -> u8 {
        let bit = k * depth as usize;
        let shift = 8 - depth as usize - (bit % 8);
        (rw[bit / 8] >> shift) & maxv as u8
    };
    for y in 0..h {
        let rw = row(y);
        match r.ctype {
            0 if depth == 8 => px.extend_from_slice(&rw[..w]),
            0 => px.extend((0..w).map(|x| (u32::from(small(rw, x)) * 255 / maxv) as u8)),
            4 => px.extend((0..w).map(|x| rw[2 * x])),
            2 => px.extend_from_slice(&rw[..3 * w]),
            6 => {
                for x in 0..w {
                    px.extend_from_slice(&rw[4 * x..4 * x + 3]);
                }
            }
            _ => {
                for x in 0..w {
                    let idx = if depth == 8 { usize::from(rw[x]) } else { usize::from(small(rw, x)) };
                    px.extend_from_slice(&r.palette.get(idx).copied().unwrap_or([0, 0, 0]));
                }
            }
        }
    }
    Ok(Image { w, h, chans, px: Samples::U8(px), has_alpha, orientation: 1 })
}

/// Common picture formats this reader does not decode, by their magic bytes.
fn other_format(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("JPEG")
    } else if b.starts_with(b"GIF8") {
        Some("GIF")
    } else if b.len() >= 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        Some("WebP")
    } else if b.starts_with(b"BM") {
        Some("BMP")
    } else if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") {
        Some("TIFF")
    } else if b.len() >= 12 && &b[4..8] == b"ftyp" && matches!(&b[8..12], b"heic" | b"heix" | b"mif1" | b"avif") {
        Some("HEIC/AVIF")
    } else {
        None
    }
}

// ---------------------------------------------------------------- inflate (RFC 1950/1951)

struct Bits<'a> {
    b: &'a [u8],
    pos: usize, // next byte to load into `buf`
    buf: u64,   // unread bits, LSB first
    cnt: u32,   // number of valid bits in `buf`
}

impl Bits<'_> {
    fn refill(&mut self) {
        while self.cnt <= 56 {
            let Some(&byte) = self.b.get(self.pos) else { break };
            self.buf |= u64::from(byte) << self.cnt;
            self.cnt += 8;
            self.pos += 1;
        }
    }
    fn bits(&mut self, n: u32) -> Result<u32, String> {
        if n == 0 {
            return Ok(0);
        }
        if self.cnt < n {
            self.refill();
            if self.cnt < n {
                return Err("inflate: unexpected end of data".into());
            }
        }
        let v = (self.buf & ((1u64 << n) - 1)) as u32;
        self.buf >>= n;
        self.cnt -= n;
        Ok(v)
    }
    fn bit(&mut self) -> Result<u32, String> {
        self.bits(1)
    }
    /// Drop to a byte boundary; returns the index of the next unread input byte and empties the buffer.
    fn align_take(&mut self) -> usize {
        let i = self.pos - (self.cnt / 8) as usize;
        self.buf = 0;
        self.cnt = 0;
        self.pos = i;
        i
    }
}

const FAST_BITS: u32 = 10;

struct Huff {
    counts: [u16; 16],
    symbols: Vec<u16>,
    /// next FAST_BITS input bits -> `symbol << 4 | length` (0 = longer code, use the slow path)
    fast: Vec<u16>,
}

impl Huff {
    fn new(lengths: &[u8]) -> Result<Huff, String> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        let mut offs = [0u16; 16];
        for i in 1..16 {
            offs[i] = offs[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        // canonical codes (RFC 1951 3.2.2), bit-reversed into the fast table
        let mut fast = vec![0u16; 1 << FAST_BITS];
        let mut next = [0u32; 16];
        let mut code = 0u32;
        for l in 1..16 {
            code = (code + u32::from(counts[l - 1])) << 1;
            next[l] = code;
        }
        for (s, &l) in lengths.iter().enumerate() {
            let l = u32::from(l);
            if l == 0 || l > FAST_BITS {
                continue;
            }
            let c = next[l as usize];
            next[l as usize] += 1;
            if c >= 1 << l {
                continue; // over-subscribed code: leave it to the slow path's checks
            }
            let rev = c.reverse_bits() >> (32 - l);
            let mut k = rev;
            while k < 1 << FAST_BITS {
                fast[k as usize] = (s as u16) << 4 | l as u16;
                k += 1 << l;
            }
        }
        Ok(Huff { counts, symbols, fast })
    }
    fn decode(&self, br: &mut Bits) -> Result<u16, String> {
        if br.cnt < FAST_BITS {
            br.refill();
        }
        let e = self.fast[(br.buf & ((1 << FAST_BITS) - 1)) as usize];
        let len = u32::from(e & 15);
        if e != 0 && len <= br.cnt {
            br.buf >>= len;
            br.cnt -= len;
            return Ok(e >> 4);
        }
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= br.bit()? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                return self
                    .symbols
                    .get((index + (code - first)) as usize)
                    .copied()
                    .ok_or_else(|| "inflate: bad code".to_string());
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err("inflate: bad huffman code".into())
    }
}

const LBASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DEXT: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// zlib stream -> bytes. `limit` caps the output (decompression-bomb guard).
pub fn inflate_zlib(data: &[u8], limit: usize) -> Result<Vec<u8>, String> {
    if data.len() < 2 || (u16::from(data[0]) << 8 | u16::from(data[1])) % 31 != 0 || data[0] & 0x0f != 8 {
        return Err("inflate: not a zlib deflate stream".into());
    }
    inflate_raw(&data[2..], limit)
}

/// Raw DEFLATE stream (RFC 1951, no zlib header) -> bytes, as stored in zip entries (`.3mf`).
/// `limit` caps the output (decompression-bomb guard).
pub fn inflate_raw(data: &[u8], limit: usize) -> Result<Vec<u8>, String> {
    let mut br = Bits { b: data, pos: 0, buf: 0, cnt: 0 };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = br.bit()?;
        match br.bits(2)? {
            0 => {
                let i = br.align_take();
                let s = br.b.get(i..i + 4).ok_or("inflate: truncated stored block")?;
                let len = usize::from(u16::from_le_bytes([s[0], s[1]]));
                let blk = br.b.get(i + 4..i + 4 + len).ok_or("inflate: truncated stored block")?;
                out.extend_from_slice(blk);
                br.pos = i + 4 + len;
            }
            t @ (1 | 2) => {
                let (lit, dist) = if t == 1 {
                    let mut l = [0u8; 288];
                    for (i, x) in l.iter_mut().enumerate() {
                        *x = match i {
                            0..=143 => 8,
                            144..=255 => 9,
                            256..=279 => 7,
                            _ => 8,
                        };
                    }
                    (Huff::new(&l)?, Huff::new(&[5u8; 30])?)
                } else {
                    let hlit = br.bits(5)? as usize + 257;
                    let hdist = br.bits(5)? as usize + 1;
                    let hclen = br.bits(4)? as usize + 4;
                    const ORD: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                    let mut cl = [0u8; 19];
                    for &o in ORD.iter().take(hclen) {
                        cl[o] = br.bits(3)? as u8;
                    }
                    let ch = Huff::new(&cl)?;
                    let mut lens = vec![0u8; hlit + hdist];
                    let mut i = 0;
                    while i < hlit + hdist {
                        let sym = ch.decode(&mut br)?;
                        let (val, rep) = match sym {
                            0..=15 => (sym as u8, 1),
                            16 => (*lens.get(i.wrapping_sub(1)).ok_or("inflate: bad repeat")?, 3 + br.bits(2)? as usize),
                            17 => (0, 3 + br.bits(3)? as usize),
                            _ => (0, 11 + br.bits(7)? as usize),
                        };
                        for _ in 0..rep {
                            if i >= lens.len() {
                                return Err("inflate: code lengths overflow".into());
                            }
                            lens[i] = val;
                            i += 1;
                        }
                    }
                    (Huff::new(&lens[..hlit])?, Huff::new(&lens[hlit..])?)
                };
                loop {
                    let sym = lit.decode(&mut br)?;
                    if sym < 256 {
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let s = usize::from(sym - 257);
                        let len = usize::from(*LBASE.get(s).ok_or("inflate: bad length")?) + br.bits(u32::from(LEXT[s]))? as usize;
                        let ds = usize::from(dist.decode(&mut br)?);
                        let d = usize::from(*DBASE.get(ds).ok_or("inflate: bad distance")?) + br.bits(u32::from(DEXT[ds]))? as usize;
                        if d > out.len() {
                            return Err("inflate: distance too far back".into());
                        }
                        let st = out.len() - d;
                        if d >= len {
                            out.extend_from_within(st..st + len);
                        } else {
                            for k in 0..len {
                                out.push(out[st + k]);
                            }
                        }
                    }
                    if out.len() > limit {
                        return Err(format!("inflate: data too large (over {limit} bytes)"));
                    }
                }
            }
            _ => return Err("inflate: bad block type".into()),
        }
        if out.len() > limit {
            return Err(format!("inflate: data too large (over {limit} bytes)"));
        }
        if last == 1 {
            return Ok(out);
        }
    }
}

// ---------------------------------------------------------------- PNG

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// A PNG after inflate and row unfiltering: packed samples, one row of `stride` bytes per line.
struct PngRaw {
    w: usize,
    h: usize,
    depth: u8,
    ctype: u8,
    stride: usize,
    img: Vec<u8>,
    palette: Vec<[u8; 3]>,
    trns: Vec<u8>,
}

/// Parse, inflate and unfilter a PNG. `max_px` caps `w * h` before any pixel memory is allocated.
fn png_unfilter(bytes: &[u8], max_px: usize) -> Result<PngRaw, String> {
    let mut i = 8;
    let (mut w, mut h, mut depth, mut ctype, mut interlace) = (0usize, 0usize, 0u8, 0u8, 0u8);
    let mut idat = Vec::new();
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    while i + 8 <= bytes.len() {
        let len = be32(&bytes[i..]) as usize;
        let typ = &bytes[i + 4..i + 8];
        let end = (i + 8).checked_add(len).ok_or("png: truncated chunk")?;
        let body = bytes.get(i + 8..end).ok_or("png: truncated chunk")?;
        match typ {
            b"IHDR" => {
                if body.len() < 13 {
                    return Err("png: truncated header".into());
                }
                w = be32(body) as usize;
                h = be32(&body[4..]) as usize;
                depth = body[8];
                ctype = body[9];
                interlace = body[12];
            }
            b"PLTE" => palette = body.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        i = end.saturating_add(4);
    }
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err(format!("png: bad size {w}x{h}"));
    }
    if w * h > max_px {
        return Err(too_many_pixels(w, h, max_px));
    }
    if interlace != 0 {
        return Err("png: interlaced images are not supported (save without interlacing)".into());
    }
    let chans = match ctype {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return Err(format!("png: unsupported color type {ctype}")),
    };
    if !matches!(depth, 1 | 2 | 4 | 8 | 16) || (depth < 8 && !matches!(ctype, 0 | 3)) {
        return Err(format!("png: unsupported bit depth {depth}"));
    }
    let bpp_bits = chans * depth as usize;
    let stride = (w * bpp_bits).div_ceil(8);
    let bpp = bpp_bits.div_ceil(8).max(1);
    let raw = inflate_zlib(&idat, (stride + 1) * h + 16)?;
    if raw.len() < (stride + 1) * h {
        return Err("png: image data too short".into());
    }
    let mut img = vec![0u8; stride * h];
    let zero = vec![0u8; stride];
    for y in 0..h {
        let f = raw[y * (stride + 1)];
        let src = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        // one filter per row: the match stays out of the per-byte loop (12 MP photos)
        let (done, rest) = img.split_at_mut(y * stride);
        let prev = if y > 0 { &done[(y - 1) * stride..] } else { &zero[..] };
        let cur = &mut rest[..stride];
        match f {
            0 => cur.copy_from_slice(src),
            1 => {
                cur[..bpp].copy_from_slice(&src[..bpp]);
                for x in bpp..stride {
                    cur[x] = src[x].wrapping_add(cur[x - bpp]);
                }
            }
            2 => {
                for x in 0..stride {
                    cur[x] = src[x].wrapping_add(prev[x]);
                }
            }
            3 => {
                for x in 0..stride {
                    let a = if x >= bpp { u16::from(cur[x - bpp]) } else { 0 };
                    cur[x] = src[x].wrapping_add(((a + u16::from(prev[x])) / 2) as u8);
                }
            }
            4 => {
                for x in 0..stride {
                    let (a, c) = if x >= bpp { (cur[x - bpp], prev[x - bpp]) } else { (0, 0) };
                    let b = prev[x];
                    let p = i16::from(a) + i16::from(b) - i16::from(c);
                    let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
                    let pred = if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    };
                    cur[x] = src[x].wrapping_add(pred);
                }
            }
            _ => return Err(format!("png: bad filter {f}")),
        }
    }
    Ok(PngRaw { w, h, depth, ctype, stride, img, palette, trns })
}

fn decode_png(bytes: &[u8]) -> Result<Gray, String> {
    let PngRaw { w, h, depth, ctype, stride, img, palette, trns } = png_unfilter(bytes, usize::MAX)?;
    let maxv = f64::from((1u32 << depth) - 1);
    let sample = |row: &[u8], k: usize| -> f64 {
        // k-th sample in a row, at this bit depth
        match depth {
            16 => f64::from(u16::from_be_bytes([row[2 * k], row[2 * k + 1]])) / maxv,
            8 => f64::from(row[k]) / maxv,
            d => {
                let bit = k * d as usize;
                let byte = row[bit / 8];
                let shift = 8 - d as usize - (bit % 8);
                f64::from((byte >> shift) & ((1u8 << d) - 1)) / maxv
            }
        }
    };
    let lum = |r: f64, g: f64, b: f64| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let mut v = Vec::with_capacity(w * h);
    let mut alpha: Option<Vec<f64>> = if matches!(ctype, 4 | 6) || !trns.is_empty() { Some(Vec::with_capacity(w * h)) } else { None };
    for y in 0..h {
        let row = &img[y * stride..(y + 1) * stride];
        for x in 0..w {
            let (l, a) = match ctype {
                0 => (sample(row, x), 1.0),
                2 => (lum(sample(row, 3 * x), sample(row, 3 * x + 1), sample(row, 3 * x + 2)), 1.0),
                3 => {
                    let idx = (sample(row, x) * maxv).round() as usize;
                    let p = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                    let a = trns.get(idx).map_or(1.0, |&t| f64::from(t) / 255.0);
                    (lum(f64::from(p[0]) / 255.0, f64::from(p[1]) / 255.0, f64::from(p[2]) / 255.0), a)
                }
                4 => (sample(row, 2 * x), sample(row, 2 * x + 1)),
                _ => (lum(sample(row, 4 * x), sample(row, 4 * x + 1), sample(row, 4 * x + 2)), sample(row, 4 * x + 3)),
            };
            v.push(l);
            if let Some(al) = alpha.as_mut() {
                al.push(a);
            }
        }
    }
    Ok(Gray { w, h, v, alpha })
}

// ---------------------------------------------------------------- PGM / PPM

fn decode_pnm(bytes: &[u8]) -> Result<Gray, String> {
    let kind = bytes[1];
    let mut i = 2;
    let mut header = [0usize; 3];
    for slot in &mut header {
        loop {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'#' {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            } else {
                break;
            }
        }
        let st = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        *slot = std::str::from_utf8(&bytes[st..i]).ok().and_then(|t| t.parse().ok()).ok_or("pnm: bad header")?;
    }
    let [w, h, maxv] = header;
    if w == 0 || h == 0 || w > 16384 || h > 16384 || maxv == 0 || maxv > 65535 {
        return Err("pnm: bad header".into());
    }
    let chans = if matches!(kind, b'3' | b'6') { 3 } else { 1 };
    let n = w * h * chans;
    let samples: Vec<f64> = if matches!(kind, b'5' | b'6') {
        i += 1; // single whitespace after maxval
        let bps = if maxv > 255 { 2 } else { 1 };
        let data = bytes.get(i..i + n * bps).ok_or("pnm: truncated data")?;
        (0..n)
            .map(|k| if bps == 2 { f64::from(u16::from_be_bytes([data[2 * k], data[2 * k + 1]])) } else { f64::from(data[k]) })
            .map(|x| x / maxv as f64)
            .collect()
    } else {
        let txt = std::str::from_utf8(&bytes[i..]).map_err(|_| "pnm: bad text data")?;
        let vals: Vec<f64> = txt.split_ascii_whitespace().filter_map(|t| t.parse::<f64>().ok()).map(|x| x / maxv as f64).collect();
        if vals.len() < n {
            return Err("pnm: truncated data".into());
        }
        vals
    };
    let v = if chans == 1 {
        samples[..w * h].to_vec()
    } else {
        samples.chunks_exact(3).take(w * h).map(|c| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).collect()
    };
    Ok(Gray { w, h, v, alpha: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stored-block zlib PNG writer for tests (no compression).
    pub(crate) fn png_gray8(w: usize, h: usize, px: &[u8]) -> Vec<u8> {
        let mut raw = Vec::new();
        for y in 0..h {
            raw.push(0);
            raw.extend_from_slice(&px[y * w..(y + 1) * w]);
        }
        let mut z = vec![0x78, 0x01, 1];
        z.extend_from_slice(&(raw.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
        z.extend_from_slice(&raw);
        z.extend_from_slice(&[0, 0, 0, 0]);
        png_gray8_idat(w, h, &z)
    }

    /// 8-bit gray PNG around a ready zlib stream `z`.
    fn png_gray8_idat(w: usize, h: usize, z: &[u8]) -> Vec<u8> {
        fn crc(data: &[u8]) -> u32 {
            let mut c = 0xffff_ffffu32;
            for &b in data {
                c ^= u32::from(b);
                for _ in 0..8 {
                    c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
                }
            }
            !c
        }
        fn chunk(out: &mut Vec<u8>, t: &[u8], body: &[u8]) {
            out.extend_from_slice(&(body.len() as u32).to_be_bytes());
            let mut tb = t.to_vec();
            tb.extend_from_slice(body);
            out.extend_from_slice(&tb);
            out.extend_from_slice(&crc(&tb).to_be_bytes());
        }
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&(w as u32).to_be_bytes());
        ihdr.extend_from_slice(&(h as u32).to_be_bytes());
        ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", z);
        chunk(&mut out, b"IEND", &[]);
        out
    }

    #[test]
    fn png_stored_gray() {
        let px: Vec<u8> = (0..12).map(|i| (i * 20) as u8).collect();
        let g = decode(&png_gray8(4, 3, &px)).unwrap();
        assert_eq!((g.w, g.h), (4, 3));
        assert!((g.v[5] - 100.0 / 255.0).abs() < 1e-12);
    }

    #[test]
    fn pgm_ascii_and_binary() {
        let g = decode(b"P2\n# c\n2 2\n255\n0 255\n128 64\n").unwrap();
        assert_eq!(g.v.len(), 4);
        assert!((g.v[1] - 1.0).abs() < 1e-12);
        let mut b = b"P5 3 1 255\n".to_vec();
        b.extend_from_slice(&[0, 128, 255]);
        let g = decode(&b).unwrap();
        assert!((g.v[2] - 1.0).abs() < 1e-12);
    }

    // zlib (Python `zlib.compress`) streams for the fast-table inflate: a dynamic-Huffman block
    // with codes longer than the 10-bit table and overlapping matches, and a fixed-Huffman block.
    const ZLIB_DYNAMIC: &str = concat!(
        "78daed974d884e611cc5b3984c43931aa130bdbdca8266dce7fb79304acaf7020b8489c19b34d3e473cc4cc8d7cac246",
        "525233d8281b0b2cb024f92a35424a214a362c1459a17bfeeaf69e5b3676afcd683acd99fb3b67defb3f3d3dfff66ffc",
        "ec93b3c6cd3c34f973f3d66f4fde2f787af9e6840b7d871f6d9e134e4c7af9aef3c691530fd74e9ddefd66f4d2dbedd5",
        "ca961767cf3c58f2e3ebdc91f5ab8e7eb972ee7efc30d6b4a7bdc55e5c966db8bb7365ffb3831b875e0d6f1a7cbe7f4d",
        "efbd6df3d75d5d3cade3d8948fdf57bfbe767be2f9dade3bcbdb66ecf874fdd6cfe34b579c6e7dfcb8f5f48aa5c77fde",
        "bafe69c78cb6e577f6d6ce4fbc7dedf5eaef1fa71ceb98b6f8eabaf9dbeef5aed9ff7c70d3f0aba18d079ff5afdc7977",
        "43b6eca26d69dfd334f621de3f77e5cbd155eb47e67efdb1e4c199b32fb654aadbdf5e1a7dd33d7deada87a78edce87c",
        "f772d2893067f3a3c37d1726dcbcfc74c1fb27dfb6367f9e7c68e6b8592767371efd3f3efac281dabe03b5c1ca605755",
        "756a57ad0c75553b4ce7efff0c7755b3eabc452d0d4543d15034140dc53f290eecdbddd3bfabaf5619507fbe5519d0f9",
        "1743052a17845ca04cbd42e70a657389f6f512934bb4ca2526d54b2c243197385d2f71b9c4b85ce25dbdc4e712ab7349",
        "88f5920049c2af5baf88b9c2793c33f149b9c41bfc10e2a3803680ad5544237481d759a201df08be3e100d0027008e2c",
        "481086843901302250cc0880153230cc08843542b0a4330a8c355270a4340a900d72f0a4351a902d8288244e0dc80e41",
        "102b0dc64e6aceacc0d82307c3acc0380864521d0dca419a4ebaa38139027320ddd1c09c80399244b5608684280059fe",
        "1a88910163851c0c313260ac918325dd31806c2407d21d03c8064104d21d03c8164144f68103c80e4128e605c80e4168",
        "e605c85efacebc003948df49790c300770f6a43c169c233807521e0bce49fa4e22b5c2198fceac8059210acdace4f302",
        "51186605cc1a5138521f0bcc065178521f0bcc065104521f0bcc1651302b50764842112b07ca4e1a4fac1c287b246149",
        "7b1c28076076a43d0e98a3349eb4c7017394c693f638604ef2d14324f2e6c3933327405608423327405608c2b2d73028",
        "6b04e1d87b18940d92f0a43c1e940d928824510fca1649302b4076d2776605c81e41186605c81e4158521e0fca41fa4e",
        "cae38139027320e5f1c01c81399244bd7c32cb3b809c32d265044a9c02202b04618853900b0e4158529e20279c0441ca",
        "1340d9208940ca1340d9228948120dd26524c1ac00d9c9d1c9ac00d9cbd5c9ace49093be93f24439e4e4ee24e589c01c",
        "e5f024e58972c849df49a2510e39b93d999794198fceac40592109c3ac4059230947da13e59443129eb42702b3411481",
        "b42702b355a53b23c92517cb9746924bce954f8d04ca5e976f8d24a75c2a1f1b494e395fbe36921ccca67c6e24604e59",
        "e9de48a130c2e8de888519c6f6464ac51d46f746961597181d1c992a6e31ba38325d5c63747264a6b8c7a89b2d0e323a",
        "3b3257dc64747764beb8cae8f0c8427196d1e591c5e22e63d34365a938ccd8f650b202659931375981aa7c7ca8bf2bb0",
        "7c7c28598132ced8fa503203659db1f9a16409ca3c0b74bbfae23e630344c918fc3bd0982616079aa66ea938d1f215f2",
        "0b8ca7ba1f",
    );
    const ZLIB_FIXED: &str = concat!(
        "78014b4c240eb0ab352b33ca968bbce288ff72e691f5d9455bb967e5d49c8ad6326f12b8fe506f4b6dcbc94071e9d8bb",
        "0b163e48525288b936b9efb8f38f0fdaf3c3bcebde2f9e7ad4e2c965d602392e9339ee06e17b52bcf22e944654dea88a",
        "aab8521c907d24c12a6885a3846e83d8d3ef3eb756efe2999e5ab8db435826f9c5866dbf1add3cbbf84e9fe6ebf2746b",
        "fcb56dc38b6419618fdd85a9d37976adbee5f3fda95883ae84e38a20ab8423d901c5572aa2aa6e5446945ec8f34ad913",
        "6ee03ec7844bae80f5f2138ba35317bfaff30e9baffde187f3f1bec9d7621494921e2c5c7037565a3cf0644bed16bd87",
        "d7059accb5a24fd5e4cce2debae8acf5a3335fe2395e8994cb322a37ab8d7a9d865eb7294b2d2a49ad50a8b05532d433",
        "325552a8b455d235d60332aa6c950c94f4edb846558caa185531aa625405512a4a8a3213f3d2735215ca0c41420a6546",
        "10ca18ab0243880273880243634c15461015862610254666984a8c214a8c0c214a8c2d3195984095584094981a612a31",
        "8528313685283133c55462065162620451626e81a9c41caac412ea5c4c15161015a666503f63b1c712a2c4cc186a0816",
        "7b0ca1416b0e0d5b13432c6a60a10b0d5e53132c6aa0e16b010d5f33732c6aa0016c090d600b6c11090d61a8126c3641",
        "03181a0586d82c8206b021340e8cb159040d612368249860493386d0303682c68229964463080d6463683c9861493546",
        "d040368146840596e8348206b2293422b05865040d63535832c76615348ccda0f1608ccd2a68189bc302194bd2318286",
        "b2392ca563493b46d060b68006b33996b463040d664b68305b60895123583043956051010d64586ec0629131348c0da1",
        "f1608cc5226368181b41e3c1044bda318606b2312c1eb0a41d6368201b4323c21c4bda318606b20934222cb01538d040",
        "368546842136bba0816c0a8d08236c764103d90c96deb1d9050d6473587ac792788ca1c16c0e0d67332c89c7041ace16",
        "d07036c792784ca0e16c094bef58a2d40416ce50af63b30a1acc86d0a830c26615acbc8046853136aba0c16c048d0a53",
        "2cc9c7041accc6d0a830c3927c4ca0c16c0c8d0a732cc9c7041acc26d0a8c0661534944da1316188c52a5368289bc252",
        "3c16ab4ca1a16c068d09132ca9c7141acae6d06036c5927a4ca1c16c014bf158528f2934982d60291e4bea318506b325",
        "ace8c1a20456f3417d8ecd2668201b4223c2089b4dd0403684468409b66a181aca46d08830c5560f4343d9181a136658",
        "128f1934948da13161812546cda0a16c028d096c564103d91496deb159050d643368441863b30a1ac866d08830c19278",
        "cca0a16c0e4bef58128f1934982da0c16c8e25f1984183d9021acc165862d40c5632c3ea002c4d19585a864628169bcc",
        "a1816c088d08632c3699c35a70d08830c19278cc614d38584460493ce6d0503686c6843996c4630e0d6513684c586089",
        "5173585a86c60436aba0816c0a6b7462b30a1ac866b0562736ab600d39587ac792782c600d3958bb134be2b18006b305",
        "ace18925f158c01a72b0f48e25462d600d3958db139b5db0c40cf53a36aba0a16c088d09636c564143d9081a13a65852",
        "8f05ac29078d09332ca9c7021accc6d0a830c7927a2ca0c16c6288b39f61096bc959e0ee6958c25a72a6b8bb1a96d050",
        "3633c2ddd7b08435e52c7177362c614d3933dcbd0d4b5883d9187777c3121acc960638fb1b96e6289d30acfd0d0b946e",
        "18b6fe86a5256a3f0c6b7fc3c000b52786b5c3616088da17c3dae3303042ed8d61ed721818a3f6c7b0da6682da21c3da",
        "ed303045ed9361ed771898a1f6cab0763c0ccc51bb65587b1e0616a8fd326c5d0f43034bd48e19b6be8721ac1708eb99",
        "61b30dd60b34c4ddf93084f70271773e0c61bd4058e70c5befc310d60d84f5ceb0753f0c613d4158f7cc1c6bdfd50cb5",
        "7f86ad036208eb0cc23b68d8d458a076d08cb0da6689da4583f442008ca7ba1f",
    );
    const PNG_IDAT_32X24: &str = concat!(
        "78da6360e0109050d030b070f0088848c828a868e8983063c18a0d3b0e9cb870e3c18b0f3f18e8a0809557545655d7d4",
        "d6d537343635b7b4b6b577eadca56bb7ee3d7af6eadda76fbffea587022e2129252d232b27afa0a8a4aca2aaa6ae49b3",
        "16addab4ebd0a94bb71ebdfaf48b891e0af8c5e5d5f5cdedddfdc3e3d3f3cbebdbfba7cf5fbe7efbfee3e7afdf7ffefe",
        "fb7f767a28109151d131b171f1098949c929a969e9993267c99a2d7b8e9cb972e7c99b2f7f5878e8a1405251d3d0d2d1",
        "33303231b3b0b2b173e2cc852b37ee3c78f2e2cd872f3ffe64e414a483020004417d90",
    );

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// The text both zlib vectors compress (same recipe as the generator).
    fn inflate_sample() -> Vec<u8> {
        let mut d = vec![b'a'; 40];
        d.extend((0..600u64).map(|i| ((i * i * 31 + 7) % 251) as u8));
        for _ in 0..40 {
            d.extend_from_slice(b"<vertex x=\"1.25\" y=\"-3.5\" z=\"0\"/>\n");
        }
        for i in 0..120 {
            d.extend_from_slice(format!("<triangle v1=\"{i}\" v2=\"{}\" v3=\"{}\"/>\n", i * 7 % 97, i * 13 % 89).as_bytes());
        }
        d
    }

    #[test]
    fn inflate_dynamic_and_fixed_huffman() {
        let want = inflate_sample();
        for z in [ZLIB_DYNAMIC, ZLIB_FIXED] {
            let z = unhex(z);
            assert_eq!(inflate_zlib(&z, 1 << 20).unwrap(), want);
            // raw deflate (zip entries) = the zlib stream without its 2-byte header
            assert_eq!(inflate_raw(&z[2..], 1 << 20).unwrap(), want);
            // bomb guard and truncation are clean errors
            assert!(inflate_zlib(&z, 100).unwrap_err().contains("too large"));
            assert!(inflate_zlib(&z[..z.len() / 2], 1 << 20).is_err());
        }
    }

    /// 13 x 10 RGB PNG whose row y is stored with filter y % 5 (none, sub, up, average, Paeth),
    /// written by a small Python encoder. Pixel (x, y) = ((37x + 11y) % 256, (x^2 + 3y) % 256,
    /// (7xy + 13) % 256).
    const PNG_ALL_FILTERS: &str = concat!(
        "89504e470d0a1a0a0000000d494844520000000d0000000a0802000000e08c4393000001274944415478da8d8f3d4a",
        "030110467733bb996c26935fd64c2060200e095388ab048308090a418420624a410b3b0b4141b0142cacc44270adec04",
        "1bc152087800c123e815042f600206141be1155ff1f1e0398ec3eaf2bac707015fe5f9a9c26f330c1137bbdcdfe4c33d",
        "be3ee1e125bb04a31f2aa0faa8881aa0122aa3e6500ba825d410b58c0902870009b204214195a04e600411419ba043d0",
        "23e8130c602a8992c80a14c50bc5af48b22a588b5375091a9236a159c944c22d6fec737ffac6e8644c18388b39dececf",
        "9d96b6eee4f865fae6a3390c17de97ba899d0d3ddb5dbb3fda7f3dbff8bc7d74578aa30e5330f54dd13430255336cd99",
        "164c4ba6a169d9fedd319f1d75d404eae235c4b738f9201849aa25415bd2cb42cf92598db9f7b7a3f3dbf7cd17d67034",
        "17907878f60000000049454e44ae426082",
    );

    #[test]
    fn png_every_row_filter() {
        let g = decode(&unhex(PNG_ALL_FILTERS)).unwrap();
        assert_eq!((g.w, g.h), (13, 10));
        for y in 0..10usize {
            for x in 0..13usize {
                let c = [(37 * x + 11 * y) % 256, (x * x + 3 * y) % 256, (7 * x * y + 13) % 256].map(|v| v as f64 / 255.0);
                let want = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                assert!((g.v[y * 13 + x] - want).abs() < 1e-12, "({x},{y}) filter {}", y % 5);
            }
        }
    }

    #[test]
    fn other_formats_name_themselves() {
        for (bytes, kind) in [(&b"\xff\xd8\xff\xe0\0\x10JFIF"[..], "JPEG"), (b"GIF89a", "GIF"), (b"RIFF\0\0\0\0WEBPVP8 ", "WebP")] {
            let e = decode(bytes).unwrap_err();
            assert!(e.contains(kind) && e.contains("PNG"), "{e}");
        }
    }

    #[test]
    fn png_compressed_idat() {
        let g = decode(&png_gray8_idat(32, 24, &unhex(PNG_IDAT_32X24))).unwrap();
        assert_eq!((g.w, g.h), (32, 24));
        for (y, x) in [(0, 0), (5, 7), (23, 31)] {
            let want = f64::from(((x * 8 + (y / 4) * 5) % 256) as u8) / 255.0;
            assert!((g.v[y * 32 + x] - want).abs() < 1e-12, "({x},{y})");
        }
    }
}
