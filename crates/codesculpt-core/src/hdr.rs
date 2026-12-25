//! Radiance `.hdr` (RGBE) reader: header, flat and run-length encoded scanlines (new-style
//! per-channel runs and old-style repeat pixels), `-Y H +X W` and `+Y H +X W` layouts.
//! Output is linear RGB `f32`, row 0 at the top. No dependencies.
//!
//! ```
//! # use codesculpt_core::hdr;
//! let mut file = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
//! file.extend_from_slice(&[128, 64, 32, 129, 0, 0, 0, 0]); // (1, 0.5, 0.25) x2, then black
//! let img = hdr::decode(&file).unwrap();
//! assert_eq!((img.width, img.height), (2, 1));
//! assert!((img.rgb[0] - 1.0).abs() < 0.01 && img.rgb[3..6] == [0.0, 0.0, 0.0]);
//! ```

/// Largest file read (an 8K x 4K HDRI is about 100 MB).
pub const MAX_HDR_BYTES: usize = 256 * 1024 * 1024;
/// Largest image in pixels (width x height); 16K x 8K maps are refused.
pub const MAX_HDR_PIXELS: usize = 8192 * 8192;
/// Largest decoded image kept in memory, in pixels: bigger maps are box-filtered down by a whole
/// factor while they are read (12 bytes a pixel, so 4096 x 2048 is 100 MB).
pub const MAX_DECODED_PIXELS: usize = 4096 * 2048;

/// A decoded high dynamic range image: linear RGB, three `f32` a pixel, row 0 at the top.
#[derive(Clone, Debug, PartialEq)]
pub struct HdrImage {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<f32>,
}

impl HdrImage {
    /// Linear RGB of pixel (x, y), row 0 at the top.
    pub fn pixel(&self, x: usize, y: usize) -> [f32; 3] {
        let i = (y * self.width + x) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
}

/// True when `bytes` start like a Radiance file (`#?RADIANCE`, `#?RGBE` or another `#?` program).
pub fn is_hdr(bytes: &[u8]) -> bool {
    bytes.starts_with(b"#?")
}

/// Decode a Radiance `.hdr` file at full size (up to [`MAX_DECODED_PIXELS`]; larger maps are
/// box-filtered down by a whole factor, see [`decode_max_width`]).
pub fn decode(bytes: &[u8]) -> Result<HdrImage, String> {
    decode_max_width(bytes, usize::MAX)
}

/// Decode a Radiance `.hdr` file, box-filtering it down by the smallest whole factor that makes
/// it at most `max_width` pixels wide and at most [`MAX_DECODED_PIXELS`] in all. Memory stays at
/// the output size plus one scanline.
pub fn decode_max_width(bytes: &[u8], max_width: usize) -> Result<HdrImage, String> {
    if bytes.len() > MAX_HDR_BYTES {
        return Err(format!("HDR file is {} MB; the limit is {} MB", bytes.len() >> 20, MAX_HDR_BYTES >> 20));
    }
    if bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01]) {
        return Err("OpenEXR (.exr) is not supported: save the map as Radiance .hdr (Blender, GIMP, or `magick x.exr x.hdr`)".into());
    }
    if !is_hdr(bytes) {
        return Err("not a Radiance .hdr file (it must start with '#?RADIANCE'); only .hdr environment maps are read".into());
    }
    // header lines up to the first empty line, then the resolution line
    let mut pos = 0usize;
    let line = |pos: &mut usize| -> Result<String, String> {
        let start = *pos;
        let end = bytes[start..].iter().position(|&b| b == b'\n').map(|i| start + i).ok_or("HDR header ends early")?;
        *pos = end + 1;
        if end - start > 4096 {
            return Err("HDR header line too long".into());
        }
        Ok(String::from_utf8_lossy(&bytes[start..end]).trim_end_matches('\r').to_string())
    };
    loop {
        let l = line(&mut pos)?;
        if l.is_empty() {
            break;
        }
        if let Some(fmt) = l.strip_prefix("FORMAT=") {
            if fmt.trim() != "32-bit_rle_rgbe" {
                return Err(format!("HDR format '{}' is not supported (only 32-bit_rle_rgbe)", fmt.trim()));
            }
        }
    }
    let res = line(&mut pos)?;
    let f: Vec<&str> = res.split_whitespace().collect();
    let (flip, h, w) = match f.as_slice() {
        ["-Y", h, "+X", w] => (false, h, w),
        ["+Y", h, "+X", w] => (true, h, w),
        _ => return Err(format!("HDR layout '{res}' is not supported (expected '-Y H +X W')")),
    };
    let parse = |s: &str| s.parse::<usize>().ok().filter(|&n| n > 0).ok_or_else(|| format!("bad HDR size in '{res}'"));
    let (w, h) = (parse(w)?, parse(h)?);
    if w.saturating_mul(h) > MAX_HDR_PIXELS {
        return Err(format!("HDR image {w}x{h} is too large (limit {} pixels)", MAX_HDR_PIXELS));
    }
    let mut k = w.div_ceil(max_width.max(1)).max(1);
    while w.div_ceil(k) * h.div_ceil(k) > MAX_DECODED_PIXELS {
        k += 1;
    }
    let (ow, oh) = (w.div_ceil(k), h.div_ceil(k));
    let mut acc = vec![0f32; ow * oh * 3];
    let mut row = vec![[0u8; 4]; w];
    for y in 0..h {
        read_scanline(bytes, &mut pos, &mut row).map_err(|e| format!("HDR scanline {y}: {e}"))?;
        let oy = if flip { h - 1 - y } else { y } / k;
        let out = &mut acc[oy * ow * 3..(oy + 1) * ow * 3];
        for (x, px) in row.iter().enumerate() {
            let c = rgbe_to_rgb(*px);
            let o = (x / k) * 3;
            out[o] += c[0];
            out[o + 1] += c[1];
            out[o + 2] += c[2];
        }
    }
    if k > 1 {
        // divide by the pixels each output cell really covered (edge cells cover fewer)
        for oy in 0..oh {
            let ny = (h - oy * k).min(k);
            for ox in 0..ow {
                let n = ((w - ox * k).min(k) * ny) as f32;
                for c in &mut acc[(oy * ow + ox) * 3..(oy * ow + ox) * 3 + 3] {
                    *c /= n;
                }
            }
        }
    }
    Ok(HdrImage { width: ow, height: oh, rgb: acc })
}

/// Shared exponent to linear float, as Radiance's `colr_color`: (m + 0.5) * 2^(e - 136).
fn rgbe_to_rgb(p: [u8; 4]) -> [f32; 3] {
    if p[3] == 0 {
        return [0.0; 3];
    }
    let f = (f32::from(p[3]) - 136.0).exp2();
    [(f32::from(p[0]) + 0.5) * f, (f32::from(p[1]) + 0.5) * f, (f32::from(p[2]) + 0.5) * f]
}

fn read_scanline(b: &[u8], pos: &mut usize, row: &mut [[u8; 4]]) -> Result<(), String> {
    let w = row.len();
    let byte = |pos: &mut usize| -> Result<u8, String> {
        let v = *b.get(*pos).ok_or("file ends early")?;
        *pos += 1;
        Ok(v)
    };
    let head = b.get(*pos..*pos + 4).ok_or("file ends early")?;
    let new_rle = (8..0x8000).contains(&w) && head[0] == 2 && head[1] == 2 && head[2] & 0x80 == 0;
    if new_rle {
        let n = (usize::from(head[2]) << 8) | usize::from(head[3]);
        if n != w {
            return Err(format!("run-length scanline is {n} wide, image is {w}"));
        }
        *pos += 4;
        // each channel in turn: runs (count > 128: count - 128 copies of one byte) or literals
        for ch in 0..4 {
            let mut x = 0;
            while x < w {
                let c = usize::from(byte(pos)?);
                if c > 128 {
                    let (n, v) = (c - 128, byte(pos)?);
                    if x + n > w {
                        return Err("run passes the end of the scanline".into());
                    }
                    for px in &mut row[x..x + n] {
                        px[ch] = v;
                    }
                    x += n;
                } else {
                    if c == 0 || x + c > w {
                        return Err("bad literal run".into());
                    }
                    for px in &mut row[x..x + c] {
                        px[ch] = byte(pos)?;
                    }
                    x += c;
                }
            }
        }
        return Ok(());
    }
    // flat pixels, with old-style runs: (1, 1, 1, n) repeats the previous pixel n << shift times
    let mut x = 0;
    let mut shift = 0;
    while x < w {
        let p = [byte(pos)?, byte(pos)?, byte(pos)?, byte(pos)?];
        if p[0] == 1 && p[1] == 1 && p[2] == 1 {
            if x == 0 {
                return Err("repeat run before the first pixel".into());
            }
            let n = usize::from(p[3]) << shift;
            if x + n > w {
                return Err("repeat run passes the end of the scanline".into());
            }
            let prev = row[x - 1];
            row[x..x + n].fill(prev);
            x += n;
            shift = (shift + 8).min(24);
        } else {
            row[x] = p;
            x += 1;
            shift = 0;
        }
    }
    Ok(())
}

/// Encode `rgb` (linear, row 0 at the top) as a Radiance file, flat or with new-style run-length
/// scanlines. Small and exact enough for tests and tools; values round to 8-bit mantissas.
pub fn encode(width: usize, height: usize, rgb: &[f32], rle: bool) -> Vec<u8> {
    let mut out = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {height} +X {width}\n").into_bytes();
    let to_rgbe = |c: &[f32]| -> [u8; 4] {
        let m = c[0].max(c[1]).max(c[2]);
        if m <= 1e-32 || !m.is_finite() {
            return [0; 4];
        }
        let e = m.log2().floor() as i32 + 1;
        let s = (-e as f32).exp2() * 256.0;
        let q = |v: f32| (v.max(0.0) * s).min(255.0) as u8;
        [q(c[0]), q(c[1]), q(c[2]), (e + 128).clamp(0, 255) as u8]
    };
    for y in 0..height {
        let px: Vec<[u8; 4]> = (0..width).map(|x| to_rgbe(&rgb[(y * width + x) * 3..(y * width + x) * 3 + 3])).collect();
        if !rle || !(8..0x8000).contains(&width) {
            px.iter().for_each(|p| out.extend_from_slice(p));
            continue;
        }
        out.extend_from_slice(&[2, 2, (width >> 8) as u8, (width & 0xff) as u8]);
        for ch in 0..4 {
            let vals: Vec<u8> = px.iter().map(|p| p[ch]).collect();
            let mut i = 0;
            while i < width {
                let mut run = 1;
                while i + run < width && run < 127 && vals[i + run] == vals[i] {
                    run += 1;
                }
                if run >= 3 {
                    out.extend_from_slice(&[128 + run as u8, vals[i]]);
                    i += run;
                } else {
                    let start = i;
                    let mut n = 0;
                    while i < width && n < 128 && !(i + 2 < width && vals[i] == vals[i + 1] && vals[i] == vals[i + 2]) {
                        i += 1;
                        n += 1;
                    }
                    out.push(n as u8);
                    out.extend_from_slice(&vals[start..start + n]);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Vec<f32> {
        (0..w * h).flat_map(|i| [(i % w) as f32 * 0.25, (i / w) as f32 * 2.0, if i % 7 == 0 { 40.0 } else { 0.5 }]).collect()
    }

    #[test]
    fn rle_and_flat_scanlines_decode_the_same() {
        let (w, h) = (37, 5);
        let rgb = gradient(w, h);
        let flat = decode(&encode(w, h, &rgb, false)).unwrap();
        let rle = decode(&encode(w, h, &rgb, true)).unwrap();
        assert_eq!(flat, rle);
        assert_eq!((rle.width, rle.height), (w, h));
        // RGBE shares one exponent per pixel: each channel is exact to 1/128 of the brightest
        for (a, b) in rle.rgb.chunks(3).zip(rgb.chunks(3)) {
            let m = b[0].max(b[1]).max(b[2]);
            assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() <= m / 128.0 + 1e-6), "{a:?} vs {b:?}");
        }
        assert!(encode(w, h, &rgb, true).len() < encode(w, h, &rgb, false).len());
    }

    #[test]
    fn old_style_repeat_runs_and_bottom_up_layout() {
        let mut f = b"#?RGBE\n\n+Y 2 +X 3\n".to_vec();
        // bottom row (stored first in +Y): red, then repeated twice
        f.extend_from_slice(&[128, 0, 0, 129, 1, 1, 1, 2]);
        // top row: three flat pixels
        f.extend_from_slice(&[0, 128, 0, 129, 0, 128, 0, 129, 0, 0, 128, 129]);
        let img = decode(&f).unwrap();
        assert!((img.pixel(2, 1)[0] - 1.0).abs() < 0.01, "{:?}", img.pixel(2, 1));
        assert!((img.pixel(0, 0)[1] - 1.0).abs() < 0.01 && (img.pixel(2, 0)[2] - 1.0).abs() < 0.01);
    }

    #[test]
    fn downsampling_averages_whole_blocks() {
        let (w, h) = (16, 8);
        let rgb: Vec<f32> = (0..w * h).flat_map(|i| [if (i % w) < 8 { 1.0 } else { 3.0 }; 3]).collect();
        let img = decode_max_width(&encode(w, h, &rgb, true), 4).unwrap();
        assert_eq!((img.width, img.height), (4, 2));
        assert!((img.pixel(0, 0)[0] - 1.0).abs() < 0.02 && (img.pixel(3, 1)[0] - 3.0).abs() < 0.05, "{:?}", img.rgb);
    }

    #[test]
    fn clear_errors() {
        assert!(decode(b"\x76\x2f\x31\x01rest").unwrap_err().contains(".exr) is not supported"));
        assert!(decode(b"\x89PNG....").unwrap_err().contains("not a Radiance .hdr"));
        assert!(decode(b"#?RADIANCE\nFORMAT=32-bit_rle_xyze\n\n-Y 1 +X 1\n\0\0\0\0").unwrap_err().contains("xyze"));
        assert!(decode(b"#?RADIANCE\n\n-Y 99999 +X 99999\n").unwrap_err().contains("too large"));
        assert!(decode(b"#?RADIANCE\n\n-Y 2 +X 2\n\x80\x80\x80\x80").unwrap_err().contains("scanline 0"));
        assert!(decode(b"#?RADIANCE\n\n+X 2 -Y 2\n").unwrap_err().contains("layout"));
    }
}
