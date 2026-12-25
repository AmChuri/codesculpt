//! YUV4MPEG2 writer: uncompressed 4:2:0 video that ffmpeg and most players read
//! (`ffmpeg -i clip.y4m clip.mp4`). BT.601 limited range, chroma averaged over 2x2 pixels.

use super::RgbFrame;

/// `24` -> `24:1`, `23.976` -> `2997:125`.
fn rate(fps: f64) -> (u64, u64) {
    let (mut n, mut d) = ((fps * 1000.0).round() as u64, 1000u64);
    let gcd = |mut a: u64, mut b: u64| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a.max(1)
    };
    let g = gcd(n, d);
    n /= g;
    d /= g;
    (n.max(1), d)
}

/// Encode `frames` (all the same size) as a Y4M stream at `fps`.
pub fn encode(frames: &[RgbFrame], fps: f64) -> Result<Vec<u8>, String> {
    let first = frames.first().ok_or("y4m: no frames")?;
    let (w, h) = (first.w, first.h);
    if frames.iter().any(|f| f.w != w || f.h != h || f.rgb.len() != w * h * 3) {
        return Err("y4m: frames differ in size".into());
    }
    if !(fps.is_finite() && fps > 0.0) {
        return Err(format!("y4m: bad fps {fps}"));
    }
    let (n, d) = rate(fps);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let header = format!("YUV4MPEG2 W{w} H{h} F{n}:{d} Ip A1:1 C420jpeg\n");
    let mut out = Vec::with_capacity(header.len() + frames.len() * (6 + w * h + 2 * cw * ch));
    out.extend_from_slice(header.as_bytes());
    let luma = |r: i32, g: i32, b: i32| ((16 * 256 + 128 + 66 * r + 129 * g + 25 * b) >> 8).clamp(0, 255) as u8;
    for f in frames {
        out.extend_from_slice(b"FRAME\n");
        let px = |x: usize, y: usize| {
            let i = (y * w + x) * 3;
            (i32::from(f.rgb[i]), i32::from(f.rgb[i + 1]), i32::from(f.rgb[i + 2]))
        };
        for y in 0..h {
            for x in 0..w {
                let (r, g, b) = px(x, y);
                out.push(luma(r, g, b));
            }
        }
        let mut cb = Vec::with_capacity(cw * ch);
        let mut cr = Vec::with_capacity(cw * ch);
        for cy in 0..ch {
            for cx in 0..cw {
                let (mut r, mut g, mut b, mut k) = (0, 0, 0, 0);
                for (x, y) in [(2 * cx, 2 * cy), (2 * cx + 1, 2 * cy), (2 * cx, 2 * cy + 1), (2 * cx + 1, 2 * cy + 1)] {
                    if x < w && y < h {
                        let p = px(x, y);
                        (r, g, b, k) = (r + p.0, g + p.1, b + p.2, k + 1);
                    }
                }
                let (r, g, b) = (r / k, g / k, b / k);
                cb.push(((128 * 256 + 128 - 38 * r - 74 * g + 112 * b) >> 8).clamp(0, 255) as u8);
                cr.push(((128 * 256 + 128 + 112 * r - 94 * g - 18 * b) >> 8).clamp(0, 255) as u8);
            }
        }
        out.extend_from_slice(&cb);
        out.extend_from_slice(&cr);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_rate_and_frame_size() {
        assert_eq!(rate(24.0), (24, 1));
        assert_eq!(rate(23.976), (2997, 125));
        let f = RgbFrame { w: 5, h: 3, rgb: vec![255; 45] };
        let y = encode(&[f.clone(), f], 24.0).unwrap();
        let header = b"YUV4MPEG2 W5 H3 F24:1 Ip A1:1 C420jpeg\n";
        assert!(y.starts_with(header));
        assert_eq!(y.len(), header.len() + 2 * (6 + 15 + 2 * 3 * 2));
        // white is Y=235, neutral chroma
        assert_eq!(y[header.len() + 6], 235);
        assert_eq!(y[header.len() + 6 + 15], 128);
    }
}
