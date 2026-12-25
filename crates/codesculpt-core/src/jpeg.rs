//! Baseline JPEG decoder for photo textures (`mat(map="wood.jpg")`), written for this crate:
//! sequential Huffman scans (SOF0 / SOF1, 8-bit), grey or YCbCr / RGB, any chroma subsampling
//! (4:4:4, 4:2:2, 4:2:0, 4:1:1 ...) with linear chroma upsampling, restart markers, several
//! scans, and the EXIF orientation tag. Progressive, arithmetic-coded, 12-bit and CMYK files get a
//! clear error. Every read is bounds-checked: truncated or corrupt data is an error, never a panic.

use crate::image_io::{too_many_pixels, Image, Samples};

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42,
    49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

const RESAVE: &str = "re-save it as a baseline JPEG or as PNG";

const FAST: u32 = 9;

/// A Huffman table (JPEG spec F.2.2.3) with a 9-bit lookup for the common short codes.
#[derive(Clone)]
struct Huff {
    /// next 9 bits -> `len << 8 | value` (0 = longer code)
    fast: Vec<u16>,
    maxcode: [i32; 18],
    valptr: [i32; 17],
    mincode: [i32; 17],
    vals: Vec<u8>,
}

impl Huff {
    fn new(counts: &[u8; 16], vals: &[u8]) -> Result<Huff, String> {
        let mut maxcode = [-1i32; 18];
        let mut valptr = [0i32; 17];
        let mut mincode = [0i32; 17];
        let mut fast = vec![0u16; 1 << FAST];
        let (mut code, mut k) = (0i32, 0usize);
        for len in 1..=16usize {
            let n = usize::from(counts[len - 1]);
            valptr[len] = k as i32;
            mincode[len] = code;
            for _ in 0..n {
                if code >= 1 << len {
                    return Err("jpeg: bad Huffman table".into());
                }
                if len as u32 <= FAST {
                    let shift = FAST - len as u32;
                    let base = (code as usize) << shift;
                    for e in &mut fast[base..base + (1 << shift)] {
                        *e = (len as u16) << 8 | u16::from(vals[k]);
                    }
                }
                code += 1;
                k += 1;
            }
            maxcode[len] = if n > 0 { code - 1 } else { -1 };
            code <<= 1;
        }
        maxcode[17] = i32::MAX;
        Ok(Huff { fast, maxcode, valptr, mincode, vals: vals.to_vec() })
    }
}

/// Entropy-coded data reader: MSB-first bits, `FF 00` unstuffing, stops at a marker. Bits past
/// the end of the data read as zero, and consuming any of them is reported as truncation.
struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    acc: u64,
    n: u32,
    /// zero bits appended after the data ran out (at the low end of `acc`)
    pad: u32,
    overrun: bool,
}

impl<'a> Bits<'a> {
    fn new(d: &'a [u8], pos: usize) -> Self {
        Bits { d, pos, acc: 0, n: 0, pad: 0, overrun: false }
    }

    #[inline]
    fn fill(&mut self) {
        while self.n <= 56 {
            let byte = match self.d.get(self.pos) {
                Some(&0xff) if self.d.get(self.pos + 1) == Some(&0) => {
                    self.pos += 2;
                    0xff
                }
                // a marker (or the end): stay on it, feed zeros
                Some(&0xff) | None => {
                    self.pad += 8;
                    0
                }
                Some(&b) => {
                    self.pos += 1;
                    b
                }
            };
            self.acc |= u64::from(byte) << (56 - self.n);
            self.n += 8;
        }
    }

    #[inline]
    fn consume(&mut self, k: u32) {
        self.acc <<= k;
        self.n -= k;
        if self.n < self.pad {
            self.overrun = true;
            self.pad = self.n;
        }
    }

    #[inline]
    fn bits(&mut self, k: u32) -> u32 {
        if k == 0 {
            return 0;
        }
        if self.n < k {
            self.fill();
        }
        let v = (self.acc >> (64 - k)) as u32;
        self.consume(k);
        v
    }

    #[inline]
    fn huff(&mut self, t: &Huff) -> Result<u8, String> {
        if self.n < 16 {
            self.fill();
        }
        let e = t.fast[(self.acc >> (64 - FAST)) as usize];
        if e != 0 {
            self.consume(u32::from(e >> 8));
            return Ok(e as u8);
        }
        for len in FAST as usize + 1..=16 {
            let code = (self.acc >> (64 - len)) as i32;
            if code <= t.maxcode[len] {
                let k = t.valptr[len] + code - t.mincode[len];
                self.consume(len as u32);
                return t.vals.get(k as usize).copied().ok_or_else(|| "jpeg: bad Huffman code".to_string());
            }
        }
        Err("jpeg: bad Huffman code (corrupt data)".into())
    }

    /// `s` more bits as a signed coefficient (JPEG spec F.2.2.1 EXTEND).
    #[inline]
    fn receive_extend(&mut self, s: u32) -> i32 {
        if s == 0 {
            return 0;
        }
        let v = self.bits(s) as i32;
        if v < 1 << (s - 1) {
            v - (1 << s) + 1
        } else {
            v
        }
    }

    /// Byte position after the data: drop buffered bits, step back to the first unread byte.
    fn byte_pos(&self) -> usize {
        // whole real bytes still in the buffer were read from `d` but not used
        let real = (self.n - self.pad) / 8;
        let mut p = self.pos;
        let mut back = real;
        while back > 0 && p > 0 {
            p -= 1;
            // an unstuffed FF was two bytes in the file
            if p > 0 && self.d[p] == 0 && self.d[p - 1] == 0xff {
                p -= 1;
            }
            back -= 1;
        }
        p
    }

    /// Skip to just after the next RSTn marker and reset the bit buffer.
    fn restart(&mut self) -> Result<(), String> {
        let mut p = self.byte_pos();
        loop {
            match (self.d.get(p), self.d.get(p + 1)) {
                (Some(&0xff), Some(&m)) if (0xd0..=0xd7).contains(&m) => {
                    p += 2;
                    break;
                }
                // any other marker before the restart marker: the data is cut short
                (Some(&0xff), Some(&m)) if m != 0 && m != 0xff => {
                    return Err("jpeg: missing restart marker (truncated or corrupt data)".into())
                }
                (Some(_), Some(_)) => p += 1,
                _ => return Err("jpeg: missing restart marker (truncated or corrupt data)".into()),
            }
        }
        *self = Bits::new(self.d, p);
        Ok(())
    }
}

#[derive(Clone)]
struct Comp {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    /// blocks per row / column of the plane (padded to whole MCUs)
    bw: usize,
    bh: usize,
    plane: Vec<u8>,
    dc: i32,
    seen: bool,
}

/// One 8x8 inverse DCT (AAN, separable) of dequantised coefficients (already scaled by
/// `aan[row] * aan[col] / 8`), level-shifted and clamped into `out` (row stride `stride`).
fn idct_block(c: &mut [f32; 64], out: &mut [u8], stride: usize) {
    for col in 0..8 {
        if (1..8).all(|r| c[r * 8 + col] == 0.0) {
            // only the DC term: the column is constant
            for r in 1..8 {
                c[r * 8 + col] = c[col];
            }
            continue;
        }
        let v = idct8([c[col], c[8 + col], c[16 + col], c[24 + col], c[32 + col], c[40 + col], c[48 + col], c[56 + col]]);
        for (r, x) in v.into_iter().enumerate() {
            c[r * 8 + col] = x;
        }
    }
    for r in 0..8 {
        let row: [f32; 8] = c[r * 8..r * 8 + 8].try_into().unwrap_or([0.0; 8]);
        let v = idct8(row);
        let o = &mut out[r * stride..r * stride + 8];
        for (dst, x) in o.iter_mut().zip(v) {
            *dst = (x + 128.5).clamp(0.0, 255.0) as u8;
        }
    }
}

/// 1-D 8-point inverse DCT, Arai-Agui-Nakajima factorisation (inputs pre-scaled).
#[inline(always)]
fn idct8(v: [f32; 8]) -> [f32; 8] {
    const R2: f32 = std::f32::consts::SQRT_2;
    // even part
    let t10 = v[0] + v[4];
    let t11 = v[0] - v[4];
    let t13 = v[2] + v[6];
    let t12 = (v[2] - v[6]) * R2 - t13;
    let e0 = t10 + t13;
    let e3 = t10 - t13;
    let e1 = t11 + t12;
    let e2 = t11 - t12;
    // odd part
    let z13 = v[5] + v[3];
    let z10 = v[5] - v[3];
    let z11 = v[1] + v[7];
    let z12 = v[1] - v[7];
    let o7 = z11 + z13;
    let t11 = (z11 - z13) * R2;
    let z5 = (z10 + z12) * 1.847_759;
    let t10 = 1.082_392_2 * z12 - z5;
    let t12 = -2.613_126 * z10 + z5;
    let o6 = t12 - o7;
    let o5 = t11 - o6;
    let o4 = t10 + o5;
    [e0 + o7, e1 + o6, e2 + o5, e3 - o4, e3 + o4, e2 - o5, e1 - o6, e0 - o7]
}

/// AAN scale factors: 1 for k = 0, `cos(k pi / 16) * sqrt(2)` otherwise.
fn aan(k: usize) -> f32 {
    if k == 0 {
        1.0
    } else {
        ((k as f64 * std::f64::consts::PI / 16.0).cos() * std::f64::consts::SQRT_2) as f32
    }
}

fn be16(d: &[u8], i: usize) -> Result<usize, String> {
    match (d.get(i), d.get(i + 1)) {
        (Some(&a), Some(&b)) => Ok(usize::from(a) << 8 | usize::from(b)),
        _ => Err("jpeg: truncated file".into()),
    }
}

/// The orientation tag (0x0112) of an `Exif\0\0` APP1 body, if it is there and sane.
fn exif_orientation(b: &[u8]) -> Option<u8> {
    let t = b.strip_prefix(b"Exif\0\0")?;
    let le = match t.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_at = |i: usize| -> Option<usize> {
        let s = t.get(i..i + 2)?;
        Some(usize::from(if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) }))
    };
    let u32_at = |i: usize| -> Option<usize> {
        let s = t.get(i..i + 4)?;
        let a = [s[0], s[1], s[2], s[3]];
        Some((if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) }) as usize)
    };
    let ifd = u32_at(4)?;
    let n = u16_at(ifd)?;
    for e in 0..n.min(256) {
        let at = ifd.checked_add(2 + 12 * e)?;
        if u16_at(at)? == 0x0112 {
            let v = u16_at(at + 8)?;
            return (1..=8).contains(&v).then_some(v as u8);
        }
    }
    None
}

/// Decode a baseline JPEG to grey or RGB samples, turned upright by its EXIF orientation.
/// `max_px` caps `w * h` before any pixel memory is allocated.
pub fn decode(d: &[u8], max_px: usize) -> Result<Image, String> {
    if !d.starts_with(&[0xff, 0xd8]) {
        return Err("jpeg: not a JPEG file".into());
    }
    let mut qt = [[0f32; 64]; 4];
    let mut qt_set = [false; 4];
    let mut dc_t: [Option<Huff>; 4] = [None, None, None, None];
    let mut ac_t: [Option<Huff>; 4] = [None, None, None, None];
    let mut comps: Vec<Comp> = Vec::new();
    let (mut w, mut h) = (0usize, 0usize);
    let (mut hmax, mut vmax) = (1usize, 1usize);
    let mut restart = 0usize;
    let mut orientation = 1u8;
    let mut adobe_transform: Option<u8> = None;
    let mut jfif = false;
    let mut frame = false;
    let mut scans = 0usize;
    let mut i = 2usize;
    loop {
        // next marker (fill bytes FF FF ... allowed)
        if d.get(i) != Some(&0xff) {
            return Err(if i >= d.len() { "jpeg: truncated file (no end marker)".into() } else { "jpeg: corrupt data (expected a marker)".into() });
        }
        while d.get(i + 1) == Some(&0xff) {
            i += 1;
        }
        let m = *d.get(i + 1).ok_or("jpeg: truncated file")?;
        i += 2;
        match m {
            0xd9 => break, // EOI
            0xd0..=0xd7 | 0x01 => continue,
            _ => {}
        }
        let len = be16(d, i)?;
        if len < 2 {
            return Err("jpeg: corrupt segment length".into());
        }
        let seg = d.get(i + 2..i + len).ok_or("jpeg: truncated file")?;
        let next = i + len;
        match m {
            0xc0 | 0xc1 => {
                if frame {
                    return Err("jpeg: more than one frame".into());
                }
                frame = true;
                if seg.len() < 6 {
                    return Err("jpeg: truncated frame header".into());
                }
                if seg[0] != 8 {
                    return Err(format!("jpeg: {}-bit JPEG is not supported: {RESAVE}", seg[0]));
                }
                h = be16(seg, 1)?;
                w = be16(seg, 3)?;
                let nf = usize::from(seg[5]);
                if h == 0 {
                    return Err(format!("jpeg: height defined later in the file (DNL) is not supported: {RESAVE}"));
                }
                if w == 0 {
                    return Err("jpeg: zero width".into());
                }
                if w * h > max_px {
                    return Err(too_many_pixels(w, h, max_px));
                }
                match nf {
                    1 | 3 => {}
                    4 => return Err(format!("jpeg: CMYK JPEG is not supported: {RESAVE} in RGB")),
                    _ => return Err(format!("jpeg: {nf} colour components are not supported")),
                }
                for k in 0..nf {
                    let c = seg.get(6 + 3 * k..9 + 3 * k).ok_or("jpeg: truncated frame header")?;
                    let (hs, vs) = (usize::from(c[1] >> 4), usize::from(c[1] & 15));
                    if !(1..=4).contains(&hs) || !(1..=4).contains(&vs) || c[2] > 3 {
                        return Err("jpeg: corrupt frame header".into());
                    }
                    comps.push(Comp { id: c[0], h: hs, v: vs, tq: usize::from(c[2]), bw: 0, bh: 0, plane: Vec::new(), dc: 0, seen: false });
                }
                hmax = comps.iter().map(|c| c.h).max().unwrap_or(1);
                vmax = comps.iter().map(|c| c.v).max().unwrap_or(1);
                let (mx, my) = (w.div_ceil(8 * hmax), h.div_ceil(8 * vmax));
                for c in &mut comps {
                    c.bw = mx * c.h;
                    c.bh = my * c.v;
                    c.plane = vec![0u8; c.bw * c.bh * 64];
                }
            }
            0xc2 | 0xc6 | 0xca | 0xce => return Err(format!("jpeg: progressive JPEG is not supported: {RESAVE}")),
            0xc3 | 0xc5 | 0xc7 | 0xc9 | 0xcb | 0xcd | 0xcf => {
                return Err(format!("jpeg: this JPEG coding (lossless, hierarchical or arithmetic) is not supported: {RESAVE}"))
            }
            0xc4 => {
                let mut p = 0;
                while p < seg.len() {
                    let tc_th = seg[p];
                    let counts: [u8; 16] = seg.get(p + 1..p + 17).ok_or("jpeg: truncated Huffman table")?.try_into().map_err(|_| "jpeg: truncated Huffman table")?;
                    let n: usize = counts.iter().map(|&c| usize::from(c)).sum();
                    if n > 256 {
                        return Err("jpeg: bad Huffman table".into());
                    }
                    let vals = seg.get(p + 17..p + 17 + n).ok_or("jpeg: truncated Huffman table")?;
                    let t = Huff::new(&counts, vals)?;
                    let (class, id) = (tc_th >> 4, usize::from(tc_th & 15));
                    if id > 3 || class > 1 {
                        return Err("jpeg: bad Huffman table id".into());
                    }
                    if class == 0 {
                        dc_t[id] = Some(t);
                    } else {
                        ac_t[id] = Some(t);
                    }
                    p += 17 + n;
                }
            }
            0xdb => {
                let mut p = 0;
                while p < seg.len() {
                    let (pq, tq) = (seg[p] >> 4, usize::from(seg[p] & 15));
                    if tq > 3 || pq > 1 {
                        return Err("jpeg: bad quantisation table".into());
                    }
                    let n = if pq == 0 { 64 } else { 128 };
                    let body = seg.get(p + 1..p + 1 + n).ok_or("jpeg: truncated quantisation table")?;
                    for k in 0..64 {
                        let q = if pq == 0 { f32::from(body[k]) } else { f32::from(u16::from_be_bytes([body[2 * k], body[2 * k + 1]])) };
                        // zigzag position k -> natural (row, col), with the AAN scaling and the final 1/8
                        let nat = ZIGZAG[k];
                        qt[tq][k] = q * aan(nat / 8) * aan(nat % 8) / 8.0;
                    }
                    qt_set[tq] = true;
                    p += 1 + n;
                }
            }
            0xdd => restart = be16(seg, 0)?,
            0xe0 => jfif |= seg.starts_with(b"JFIF\0"),
            0xe1 => {
                if let Some(o) = exif_orientation(seg) {
                    orientation = o;
                }
            }
            0xee => {
                if seg.starts_with(b"Adobe") && seg.len() >= 12 {
                    adobe_transform = Some(seg[11]);
                }
            }
            0xda => {
                if !frame {
                    return Err("jpeg: scan before frame header".into());
                }
                let ns = usize::from(*seg.first().ok_or("jpeg: truncated scan header")?);
                if ns == 0 || ns > comps.len() || seg.len() < 1 + 2 * ns + 3 {
                    return Err("jpeg: corrupt scan header".into());
                }
                let mut sc: Vec<(usize, usize, usize)> = Vec::with_capacity(ns);
                for k in 0..ns {
                    let (cid, tables) = (seg[1 + 2 * k], seg[2 + 2 * k]);
                    let ci = comps.iter().position(|c| c.id == cid).ok_or("jpeg: scan names an unknown component")?;
                    let (td, ta) = (usize::from(tables >> 4), usize::from(tables & 15));
                    if td > 3 || ta > 3 || dc_t[td].is_none() || ac_t[ta].is_none() {
                        return Err("jpeg: scan uses a missing Huffman table".into());
                    }
                    if !qt_set[comps[ci].tq] {
                        return Err("jpeg: scan uses a missing quantisation table".into());
                    }
                    sc.push((ci, td, ta));
                }
                let (ss, se, a) = (seg[1 + 2 * ns], seg[2 + 2 * ns], seg[3 + 2 * ns]);
                if ss != 0 || se != 63 || a != 0 {
                    return Err(format!("jpeg: progressive JPEG is not supported: {RESAVE}"));
                }
                let end = decode_scan(d, next, &mut comps, &sc, &dc_t, &ac_t, &qt, restart, (w, h, hmax, vmax))?;
                scans += 1;
                i = end;
                continue;
            }
            _ => {}
        }
        i = next;
    }
    if !frame || scans == 0 || comps.iter().any(|c| !c.seen) {
        return Err("jpeg: truncated file (image data missing)".into());
    }
    // colour: JFIF / 3 components = YCbCr, unless Adobe says RGB or the ids spell R, G, B
    let rgb_ids = comps.len() == 3 && comps[0].id == b'R' && comps[1].id == b'G' && comps[2].id == b'B';
    let ycc = comps.len() == 3 && !rgb_ids && (adobe_transform != Some(0) || jfif);
    let px = assemble(&comps, w, h, hmax, vmax, ycc);
    let chans = comps.len();
    let (w, h, px) = orient(px, w, h, chans, orientation);
    Ok(Image { w, h, chans, px: Samples::U8(px), has_alpha: false, orientation })
}

/// Decode one scan's entropy-coded data starting at `start`; returns the position of the marker
/// that ends it.
#[expect(clippy::too_many_arguments, reason = "one scan needs the frame's tables, components and geometry")]
fn decode_scan(
    d: &[u8],
    start: usize,
    comps: &mut [Comp],
    sc: &[(usize, usize, usize)],
    dc_t: &[Option<Huff>; 4],
    ac_t: &[Option<Huff>; 4],
    qt: &[[f32; 64]; 4],
    restart: usize,
    (w, h, hmax, vmax): (usize, usize, usize, usize),
) -> Result<usize, String> {
    let mut r = Bits::new(d, start);
    for &(ci, _, _) in sc {
        comps[ci].dc = 0;
        comps[ci].seen = true;
    }
    let single = sc.len() == 1;
    // MCUs: one block each in a single-component scan, else hmax x vmax pixels of 8x8
    let (mx, my) = if single {
        let c = &comps[sc[0].0];
        ((w * c.h).div_ceil(hmax).div_ceil(8), (h * c.v).div_ceil(vmax).div_ceil(8))
    } else {
        (w.div_ceil(8 * hmax), h.div_ceil(8 * vmax))
    };
    let total = mx * my;
    let mut coef = [0f32; 64];
    let mut block = |r: &mut Bits, c: &mut Comp, td: usize, ta: usize, bx: usize, by: usize| -> Result<(), String> {
        let (dct, act) = (dc_t[td].as_ref().ok_or("jpeg: missing table")?, ac_t[ta].as_ref().ok_or("jpeg: missing table")?);
        let q = &qt[c.tq];
        coef.fill(0.0);
        let t = u32::from(r.huff(dct)?);
        if t > 11 {
            return Err("jpeg: corrupt data (bad DC value)".into());
        }
        c.dc = c.dc.wrapping_add(r.receive_extend(t));
        coef[0] = c.dc as f32 * q[0];
        let mut k = 1usize;
        while k < 64 {
            let rs = r.huff(act)?;
            let (run, s) = (usize::from(rs >> 4), u32::from(rs & 15));
            if s == 0 {
                if run == 15 {
                    k += 16;
                    continue;
                }
                break;
            }
            k += run;
            if k > 63 || s > 11 {
                return Err("jpeg: corrupt data (bad AC value)".into());
            }
            coef[ZIGZAG[k]] = r.receive_extend(s) as f32 * q[k];
            k += 1;
        }
        if r.overrun {
            return Err("jpeg: truncated file (image data ends early)".into());
        }
        if bx < c.bw && by < c.bh {
            let stride = c.bw * 8;
            let off = by * 8 * stride + bx * 8;
            idct_block(&mut coef, &mut c.plane[off..], stride);
        }
        Ok(())
    };
    for mcu in 0..total {
        if restart > 0 && mcu > 0 && mcu % restart == 0 {
            r.restart()?;
            for &(ci, _, _) in sc {
                comps[ci].dc = 0;
            }
        }
        let (mxi, myi) = (mcu % mx, mcu / mx);
        if single {
            let (ci, td, ta) = sc[0];
            block(&mut r, &mut comps[ci], td, ta, mxi, myi)?;
        } else {
            for &(ci, td, ta) in sc {
                let (ch, cv) = (comps[ci].h, comps[ci].v);
                for yy in 0..cv {
                    for xx in 0..ch {
                        block(&mut r, &mut comps[ci], td, ta, mxi * ch + xx, myi * cv + yy)?;
                    }
                }
            }
        }
    }
    // the marker after the data (skip anything up to it)
    let mut p = r.byte_pos();
    while p + 1 < d.len() && !(d[p] == 0xff && d[p + 1] != 0 && !(0xd0..=0xd7).contains(&d[p + 1])) {
        p += 1;
    }
    if p + 1 >= d.len() {
        return Err("jpeg: truncated file (no end marker)".into());
    }
    Ok(p)
}

/// Upsample every component to full size and convert to grey or RGB bytes.
fn assemble(comps: &[Comp], w: usize, h: usize, hmax: usize, vmax: usize, ycc: bool) -> Vec<u8> {
    // per component: a full-resolution row sampler with linear (centred) upsampling
    struct Up {
        xs: Vec<(u32, u32, u16)>,
    }
    let ups: Vec<Up> = comps
        .iter()
        .map(|c| {
            let cw = (w * c.h).div_ceil(hmax).max(1);
            let xs = (0..w)
                .map(|x| {
                    if c.h == hmax {
                        (x as u32, x as u32, 0)
                    } else {
                        let f = ((x as f64 + 0.5) * c.h as f64 / hmax as f64 - 0.5).max(0.0);
                        let x0 = (f.floor() as usize).min(cw - 1);
                        let x1 = (x0 + 1).min(cw - 1);
                        (x0 as u32, x1 as u32, ((f - x0 as f64).min(1.0) * 256.0) as u16)
                    }
                })
                .collect();
            Up { xs }
        })
        .collect();
    let n = comps.len();
    let mut out = vec![0u8; w * h * n];
    let mut rows: Vec<Vec<u8>> = vec![vec![0u8; w]; n];
    for y in 0..h {
        for (k, c) in comps.iter().enumerate() {
            let stride = c.bw * 8;
            let ch = (h * c.v).div_ceil(vmax).max(1);
            let (y0, y1, fy) = if c.v == vmax {
                (y, y, 0u32)
            } else {
                let f = ((y as f64 + 0.5) * c.v as f64 / vmax as f64 - 0.5).max(0.0);
                let y0 = (f.floor() as usize).min(ch - 1);
                (y0, (y0 + 1).min(ch - 1), ((f - y0 as f64).min(1.0) * 256.0) as u32)
            };
            let (r0, r1) = (&c.plane[y0 * stride..(y0 + 1) * stride], &c.plane[y1 * stride..(y1 + 1) * stride]);
            let row = &mut rows[k];
            for (x, &(x0, x1, fx)) in ups[k].xs.iter().enumerate() {
                let (x0, x1, fx) = (x0 as usize, x1 as usize, u32::from(fx));
                if fx == 0 && fy == 0 {
                    row[x] = r0[x0];
                } else {
                    let top = u32::from(r0[x0]) * (256 - fx) + u32::from(r0[x1]) * fx;
                    let bot = u32::from(r1[x0]) * (256 - fx) + u32::from(r1[x1]) * fx;
                    row[x] = ((top * (256 - fy) + bot * fy + 32768) >> 16) as u8;
                }
            }
        }
        let o = &mut out[y * w * n..(y + 1) * w * n];
        if n == 1 {
            o.copy_from_slice(&rows[0]);
        } else if ycc {
            for x in 0..w {
                let (yy, cb, cr) = (i32::from(rows[0][x]) << 16, i32::from(rows[1][x]) - 128, i32::from(rows[2][x]) - 128);
                let px = &mut o[3 * x..3 * x + 3];
                // JFIF: R = Y + 1.402 Cr, G = Y - 0.344136 Cb - 0.714136 Cr, B = Y + 1.772 Cb (16.16 fixed point)
                px[0] = ((yy + 91_881 * cr + 32768) >> 16).clamp(0, 255) as u8;
                px[1] = ((yy - 22_554 * cb - 46_802 * cr + 32768) >> 16).clamp(0, 255) as u8;
                px[2] = ((yy + 116_130 * cb + 32768) >> 16).clamp(0, 255) as u8;
            }
        } else {
            for x in 0..w {
                o[3 * x] = rows[0][x];
                o[3 * x + 1] = rows[1][x];
                o[3 * x + 2] = rows[2][x];
            }
        }
    }
    out
}

/// Apply an EXIF orientation (1-8) so the pixels are upright.
fn orient(px: Vec<u8>, w: usize, h: usize, n: usize, o: u8) -> (usize, usize, Vec<u8>) {
    if o <= 1 || o > 8 {
        return (w, h, px);
    }
    let swap = o >= 5;
    let (ow, oh) = if swap { (h, w) } else { (w, h) };
    let mut out = vec![0u8; px.len()];
    for y in 0..oh {
        for x in 0..ow {
            let (sx, sy) = match o {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            let (s, t) = ((sy * w + sx) * n, (y * ow + x) * n);
            out[t..t + n].copy_from_slice(&px[s..s + n]);
        }
    }
    (ow, oh, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The AAN factorisation with pre-scaled inputs matches the textbook 2-D inverse DCT.
    #[test]
    fn aan_idct_matches_reference() {
        let mut seed = 12345u64;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 2001) as f64 - 1000.0
        };
        for _ in 0..20 {
            let f: Vec<f64> = (0..64).map(|k| if k < 20 || k % 7 == 0 { rnd() / (1.0 + k as f64) } else { 0.0 }).collect();
            let mut c = [0f32; 64];
            for (k, v) in f.iter().enumerate() {
                c[k] = (*v * f64::from(aan(k / 8)) * f64::from(aan(k % 8)) / 8.0) as f32;
            }
            let mut out = [0u8; 64];
            idct_block(&mut c, &mut out, 8);
            for y in 0..8 {
                for x in 0..8 {
                    let mut s = 0.0;
                    for v in 0..8 {
                        for u in 0..8 {
                            let cu = if u == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
                            let cv = if v == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
                            s += cu * cv * f[v * 8 + u]
                                * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0).cos()
                                * ((2 * y + 1) as f64 * v as f64 * std::f64::consts::PI / 16.0).cos();
                        }
                    }
                    let want = (s / 4.0 + 128.0).round().clamp(0.0, 255.0);
                    let got = f64::from(out[y * 8 + x]);
                    assert!((got - want).abs() <= 1.0, "({x},{y}) got {got} want {want}");
                }
            }
        }
    }

    #[test]
    fn exif_orientation_both_byte_orders() {
        let mut le = b"Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
        le.extend_from_slice(&[0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        assert_eq!(exif_orientation(&le), Some(6));
        let mut be = b"Exif\0\0MM\0*\0\0\0\x08\0\x01".to_vec();
        be.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 8, 0, 0]);
        assert_eq!(exif_orientation(&be), Some(8));
        assert_eq!(exif_orientation(b"Exif\0\0II*\0\xff\0\0\0"), None);
    }

    #[test]
    fn orientation_maps_corners() {
        // 3x2 grey image: 0 1 2 / 3 4 5
        let px: Vec<u8> = (0..6).collect();
        assert_eq!(orient(px.clone(), 3, 2, 1, 6), (2, 3, vec![3, 0, 4, 1, 5, 2]));
        assert_eq!(orient(px.clone(), 3, 2, 1, 8), (2, 3, vec![2, 5, 1, 4, 0, 3]));
        assert_eq!(orient(px.clone(), 3, 2, 1, 3), (3, 2, vec![5, 4, 3, 2, 1, 0]));
        assert_eq!(orient(px, 3, 2, 1, 2), (3, 2, vec![2, 1, 0, 5, 4, 3]));
    }
}
