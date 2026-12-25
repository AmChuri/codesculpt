//! Animated GIF writer (GIF89a, no dependencies): one global palette from a median cut over every
//! frame, optional 4x4 ordered dither, each frame cropped to what changed with unchanged pixels
//! left transparent, frames that change nothing folded into the previous delay, LZW compression,
//! looping forever. Deterministic: the same frames give the same bytes.

use super::RgbFrame;

/// Palette slot that marks "unchanged since the previous frame" in animated GIFs.
const TRANSPARENT: u8 = 255;

/// Most runs of frames the histogram is split into (each run holds an 8 MB histogram).
const HISTOGRAM_RUNS: usize = 8;

/// Most runs of frames mapped to palette indices at once (each run has its own colour cache).
const MAP_RUNS: usize = 32;

/// Encode `frames` (all the same size) as a GIF playing at `fps` (GIF delays are 1/100 s, at
/// least 2, so more than 50 fps plays at 50). A single frame gives a still GIF.
pub fn encode(frames: &[RgbFrame], fps: f64, dither: bool) -> Result<Vec<u8>, String> {
    let first = frames.first().ok_or("gif: no frames")?;
    let (w, h) = (first.w, first.h);
    if w == 0 || h == 0 || w > 65535 || h > 65535 {
        return Err(format!("gif: bad frame size {w}x{h}"));
    }
    if frames.iter().any(|f| f.w != w || f.h != h || f.rgb.len() != w * h * 3) {
        return Err("gif: frames differ in size".into());
    }
    if !(fps.is_finite() && fps > 0.0) {
        return Err(format!("gif: bad fps {fps}"));
    }
    let animated = frames.len() > 1;
    let palette = median_cut(frames, if animated { 255 } else { 256 });
    let delays = delays(frames.len(), fps);

    // Map to palette indices in contiguous runs of frames, one mapper (cache) per run.
    let runs = super::par_runs(frames.len(), MAP_RUNS);
    let indexed: Vec<Vec<u8>> = super::par_range(runs.len(), |r| {
        let mut mapper = Mapper::new(&palette);
        frames[runs[r].clone()].iter().map(|f| mapper.index(f, dither)).collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect();

    // (x, y, w, h, indices, delay) per written frame
    let mut parts: Vec<(usize, usize, usize, usize, Vec<u8>, u32)> = Vec::new();
    for (k, idx) in indexed.iter().enumerate() {
        if k == 0 {
            parts.push((0, 0, w, h, idx.clone(), delays[k]));
            continue;
        }
        let p = &indexed[k - 1];
        match changed_rect(p, idx, w, h) {
            None => {
                if let Some(last) = parts.last_mut() {
                    last.5 += delays[k];
                }
            }
            Some((x0, y0, x1, y1)) => {
                let mut sub = Vec::with_capacity((x1 - x0) * (y1 - y0));
                for y in y0..y1 {
                    for x in x0..x1 {
                        let i = y * w + x;
                        sub.push(if idx[i] == p[i] { TRANSPARENT } else { idx[i] });
                    }
                }
                parts.push((x0, y0, x1 - x0, y1 - y0, sub, delays[k]));
            }
        }
    }
    let packed = super::par_range(parts.len(), |i| lzw(&parts[i].4));

    let mut out = Vec::with_capacity(w * h / 2);
    out.extend_from_slice(b"GIF89a");
    out.extend_from_slice(&(w as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    out.extend_from_slice(&[0xF7, 0, 0]); // global table of 256 colours, 8-bit, background 0
    for i in 0..256 {
        out.extend_from_slice(palette.get(i).unwrap_or(&[0, 0, 0]));
    }
    let looping = parts.len() > 1;
    if looping {
        // NETSCAPE2.0: loop forever
        out.extend_from_slice(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\x00\x00\x00");
    }
    for (i, ((x, y, fw, fh, _, delay), data)) in parts.iter().zip(&packed).enumerate() {
        if looping {
            // graphic control: disposal 1 (keep), transparency from the second frame on
            let packed = 1 << 2 | u8::from(i > 0);
            let d = (*delay).min(u32::from(u16::MAX)) as u16;
            out.extend_from_slice(&[0x21, 0xF9, 4, packed]);
            out.extend_from_slice(&d.to_le_bytes());
            out.extend_from_slice(&[TRANSPARENT, 0]);
        }
        out.push(0x2C);
        for v in [*x, *y, *fw, *fh] {
            out.extend_from_slice(&(v as u16).to_le_bytes());
        }
        out.push(0); // no local table, not interlaced
        out.push(8); // LZW minimum code size
        for block in data.chunks(255) {
            out.push(block.len() as u8);
            out.extend_from_slice(block);
        }
        out.push(0);
    }
    out.push(0x3B);
    Ok(out)
}

/// Frame delays in 1/100 s that add up to the clip length (24 fps: 4, 4, 5, 4, 4, 4...).
fn delays(n: usize, fps: f64) -> Vec<u32> {
    let at = |k: usize| (k as f64 * 100.0 / fps).round() as u32;
    (0..n).map(|k| (at(k + 1) - at(k)).max(2)).collect()
}

/// Bounding box (x0, y0, x1, y1), end exclusive, of the pixels that differ.
fn changed_rect(a: &[u8], b: &[u8], w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        let (ra, rb) = (&a[y * w..(y + 1) * w], &b[y * w..(y + 1) * w]);
        if ra == rb {
            continue;
        }
        let first = ra.iter().zip(rb).position(|(p, q)| p != q).unwrap_or(0);
        let last = w - ra.iter().rev().zip(rb.iter().rev()).position(|(p, q)| p != q).unwrap_or(0);
        x0 = x0.min(first);
        x1 = x1.max(last);
        y0 = y0.min(y);
        y1 = y + 1;
    }
    (x1 > x0).then_some((x0, y0, x1, y1))
}

/// 6 bits per channel histogram bin of a pixel (the same cells the mapper caches).
fn bin(p: &[u8]) -> usize {
    (usize::from(p[0] >> 2) << 12) | (usize::from(p[1] >> 2) << 6) | usize::from(p[2] >> 2)
}

fn bin_channel(b: usize, c: usize) -> usize {
    (b >> (12 - 6 * c)) & 63
}

/// Median cut over a 64x64x64 histogram of every pixel of every frame; each palette colour is
/// the mean of the pixels in its box.
fn median_cut(frames: &[RgbFrame], max: usize) -> Vec<[u8; 3]> {
    let runs = super::par_runs(frames.len(), HISTOGRAM_RUNS);
    let parts = super::par_range(runs.len(), |r| {
        let mut count = vec![0u64; 1 << 18];
        let mut sum = vec![[0u64; 3]; 1 << 18];
        for f in &frames[runs[r].clone()] {
            for p in f.rgb.chunks_exact(3) {
                let b = bin(p);
                count[b] += 1;
                for c in 0..3 {
                    sum[b][c] += u64::from(p[c]);
                }
            }
        }
        (count, sum)
    });
    let mut parts = parts.into_iter();
    let (mut count, mut sum) = parts.next().unwrap_or_else(|| (vec![0; 1 << 18], vec![[0; 3]; 1 << 18]));
    for (c2, s2) in parts {
        for b in 0..1 << 18 {
            count[b] += c2[b];
            for c in 0..3 {
                sum[b][c] += s2[b][c];
            }
        }
    }
    let used: Vec<usize> = (0..1 << 18).filter(|&b| count[b] > 0).collect();
    let mean = |bins: &[usize]| -> [u8; 3] {
        let n: u64 = bins.iter().map(|&b| count[b]).sum::<u64>().max(1);
        let mut c = [0u8; 3];
        for (k, ch) in c.iter_mut().enumerate() {
            let s: u64 = bins.iter().map(|&b| sum[b][k]).sum();
            *ch = ((s + n / 2) / n).min(255) as u8;
        }
        c
    };
    if used.len() <= max {
        return used.iter().map(|&b| mean(&[b])).collect();
    }
    let range = |bins: &[usize]| -> (usize, usize) {
        // (longest channel, its span)
        (0..3)
            .map(|c| {
                let (lo, hi) = bins.iter().fold((63, 0), |(lo, hi), &b| {
                    let v = bin_channel(b, c);
                    (lo.min(v), hi.max(v))
                });
                (c, hi - lo)
            })
            .max_by_key(|&(c, span)| (span, std::cmp::Reverse(c)))
            .unwrap_or((0, 0))
    };
    let mut boxes: Vec<Vec<usize>> = vec![used];
    while boxes.len() < max {
        let pick = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| b.len() > 1)
            .max_by_key(|(i, b)| {
                let pixels: u64 = b.iter().map(|&k| count[k]).sum();
                (pixels * (range(b).1 as u64 + 1), std::cmp::Reverse(*i))
            })
            .map(|(i, _)| i);
        let Some(i) = pick else { break };
        let mut bins = std::mem::take(&mut boxes[i]);
        let (axis, _) = range(&bins);
        bins.sort_unstable_by_key(|&b| (bin_channel(b, axis), b));
        let total: u64 = bins.iter().map(|&b| count[b]).sum();
        let mut acc = 0u64;
        let mut cut = 1;
        for (k, &b) in bins.iter().enumerate() {
            acc += count[b];
            if acc * 2 >= total {
                cut = (k + 1).clamp(1, bins.len() - 1);
                break;
            }
        }
        let upper = bins.split_off(cut);
        boxes[i] = bins;
        boxes.push(upper);
    }
    boxes.iter().map(|b| mean(b)).collect()
}

/// Pixel -> nearest palette index, cached per 6-bit-per-channel colour.
struct Mapper<'a> {
    palette: &'a [[u8; 3]],
    lut: Vec<u8>,
    known: Vec<bool>,
}

/// 4x4 Bayer matrix, scaled to roughly +-6 levels around zero.
const BAYER: [[i16; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

impl<'a> Mapper<'a> {
    fn new(palette: &'a [[u8; 3]]) -> Self {
        Self { palette, lut: vec![0; 1 << 18], known: vec![false; 1 << 18] }
    }

    fn nearest(&self, c: [i32; 3]) -> u8 {
        let mut best = (i32::MAX, 0usize);
        for (i, p) in self.palette.iter().enumerate() {
            let d = [c[0] - i32::from(p[0]), c[1] - i32::from(p[1]), c[2] - i32::from(p[2])];
            let dist = 2 * d[0] * d[0] + 4 * d[1] * d[1] + 3 * d[2] * d[2];
            if dist < best.0 {
                best = (dist, i);
            }
        }
        best.1 as u8
    }

    fn index(&mut self, f: &RgbFrame, dither: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(f.w * f.h);
        for (y, row) in f.rgb.chunks_exact(f.w * 3).enumerate() {
            for (x, p) in row.chunks_exact(3).enumerate() {
                let off = if dither { (BAYER[y & 3][x & 3] - 8) * 3 / 4 } else { 0 };
                let q = |v: u8| ((i16::from(v) + off).clamp(0, 255) >> 2) as usize;
                let key = q(p[0]) << 12 | q(p[1]) << 6 | q(p[2]);
                if !self.known[key] {
                    let centre = |k: usize| ((k << 2) | 2) as i32;
                    self.lut[key] = self.nearest([centre(key >> 12), centre((key >> 6) & 63), centre(key & 63)]);
                    self.known[key] = true;
                }
                out.push(self.lut[key]);
            }
        }
        out
    }
}

/// GIF LZW (minimum code size 8, codes up to 12 bits, a clear code when the table is full),
/// packed least significant bit first.
fn lzw(indices: &[u8]) -> Vec<u8> {
    const CLEAR: u32 = 256;
    const EOI: u32 = 257;
    const SLOTS: usize = 1 << 13;
    let mut out = Vec::with_capacity(indices.len() / 2 + 16);
    let (mut acc, mut nbits) = (0u32, 0u32);
    let mut put = |code: u32, width: u32, out: &mut Vec<u8>| {
        acc |= code << nbits;
        nbits += width;
        while nbits >= 8 {
            out.push(acc as u8);
            acc >>= 8;
            nbits -= 8;
        }
    };
    // open-addressing table: key = prefix << 8 | byte
    let mut keys = vec![u32::MAX; SLOTS];
    let mut vals = vec![0u16; SLOTS];
    let slot = |key: u32| (key.wrapping_mul(0x9E37_79B1) >> 19) as usize;
    let (mut width, mut next) = (9u32, 258u32);
    put(CLEAR, width, &mut out);
    let Some((&first, rest)) = indices.split_first() else {
        put(EOI, width, &mut out);
        if nbits > 0 {
            out.push(acc as u8);
        }
        return out;
    };
    let mut prefix = u32::from(first);
    for &k in rest {
        let key = prefix << 8 | u32::from(k);
        let mut s = slot(key);
        let found = loop {
            match keys[s] {
                u32::MAX => break None,
                kk if kk == key => break Some(u32::from(vals[s])),
                _ => s = (s + 1) & (SLOTS - 1),
            }
        };
        if let Some(code) = found {
            prefix = code;
            continue;
        }
        put(prefix, width, &mut out);
        if next > (1 << width) - 1 && width < 12 {
            width += 1;
        }
        if next < 4096 {
            keys[s] = key;
            vals[s] = next as u16;
            next += 1;
        } else {
            put(CLEAR, width, &mut out);
            keys.fill(u32::MAX);
            width = 9;
            next = 258;
        }
        prefix = u32::from(k);
    }
    put(prefix, width, &mut out);
    if next > (1 << width) - 1 && width < 12 {
        width += 1;
    }
    put(EOI, width, &mut out);
    if nbits > 0 {
        out.push(acc as u8);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_add_up_to_the_clip() {
        let d = delays(48, 24.0);
        assert_eq!(d.iter().sum::<u32>(), 200);
        assert!(d.iter().all(|&x| x == 4 || x == 5));
        assert!(delays(10, 100.0).iter().all(|&x| x == 2));
    }

    #[test]
    fn few_colours_are_kept_exactly() {
        let f = RgbFrame { w: 2, h: 1, rgb: vec![10, 20, 30, 200, 100, 50] };
        let p = median_cut(&[f], 255);
        assert_eq!(p, vec![[10, 20, 30], [200, 100, 50]]);
    }
}
