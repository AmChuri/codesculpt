//! Minimal dependency-free image readers for `heightmap()`: PNG (8/16-bit gray, gray+alpha, RGB,
//! RGBA, palette; non-interlaced) and Netpbm PGM/PPM (P2, P3, P5, P6). Returns luminance in 0..1.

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
    } else {
        Err("image: unsupported format (use PNG, or PGM/PPM)".into())
    }
}

// ---------------------------------------------------------------- inflate (RFC 1950/1951)

struct Bits<'a> {
    b: &'a [u8],
    pos: usize, // bit position
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<u32, String> {
        let byte = *self.b.get(self.pos >> 3).ok_or("inflate: unexpected end of data")?;
        let v = (byte >> (self.pos & 7)) & 1;
        self.pos += 1;
        Ok(u32::from(v))
    }
    fn bits(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0;
        for i in 0..n {
            v |= self.bit()? << i;
        }
        Ok(v)
    }
}

struct Huff {
    counts: [u16; 16],
    symbols: Vec<u16>,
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
        Ok(Huff { counts, symbols })
    }
    fn decode(&self, br: &mut Bits) -> Result<u16, String> {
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
    let mut br = Bits { b: &data[2..], pos: 0 };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = br.bit()?;
        match br.bits(2)? {
            0 => {
                br.pos = (br.pos + 7) & !7;
                let i = br.pos >> 3;
                let s = br.b.get(i..i + 4).ok_or("inflate: truncated stored block")?;
                let len = usize::from(u16::from_le_bytes([s[0], s[1]]));
                let blk = br.b.get(i + 4..i + 4 + len).ok_or("inflate: truncated stored block")?;
                out.extend_from_slice(blk);
                br.pos = (i + 4 + len) * 8;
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
                        for k in 0..len {
                            out.push(out[st + k]);
                        }
                    }
                    if out.len() > limit {
                        return Err("inflate: image data too large".into());
                    }
                }
            }
            _ => return Err("inflate: bad block type".into()),
        }
        if out.len() > limit {
            return Err("inflate: image data too large".into());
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

fn decode_png(bytes: &[u8]) -> Result<Gray, String> {
    let mut i = 8;
    let (mut w, mut h, mut depth, mut ctype, mut interlace) = (0usize, 0usize, 0u8, 0u8, 0u8);
    let mut idat = Vec::new();
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    while i + 8 <= bytes.len() {
        let len = be32(&bytes[i..]) as usize;
        let typ = &bytes[i + 4..i + 8];
        let body = bytes.get(i + 8..i + 8 + len).ok_or("png: truncated chunk")?;
        match typ {
            b"IHDR" => {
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
        i += 12 + len;
    }
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err(format!("png: bad size {w}x{h}"));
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
    for y in 0..h {
        let f = raw[y * (stride + 1)];
        let src = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        for x in 0..stride {
            let a = if x >= bpp { img[y * stride + x - bpp] } else { 0 };
            let b = if y > 0 { img[(y - 1) * stride + x] } else { 0 };
            let c = if y > 0 && x >= bpp { img[(y - 1) * stride + x - bpp] } else { 0 };
            let pred = match f {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => {
                    let p = i16::from(a) + i16::from(b) - i16::from(c);
                    let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => return Err(format!("png: bad filter {f}")),
            };
            img[y * stride + x] = src[x].wrapping_add(pred);
        }
    }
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
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&(w as u32).to_be_bytes());
        ihdr.extend_from_slice(&(h as u32).to_be_bytes());
        ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &z);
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
}
