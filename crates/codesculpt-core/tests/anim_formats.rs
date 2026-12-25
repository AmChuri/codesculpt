//! Animation writers: GIFs decode back to the frames (a small GIF decoder lives here so the check
//! does not trust the encoder), Y4M sizes, PNG sequence names and determinism.

use codesculpt_core::anim::{self, Format, Plan, Renderer, Request, RgbFrame};
use std::path::Path;

/// A decoded GIF: size, whether it loops, and every frame composited onto the canvas, with its
/// delay in 1/100 s.
struct Gif {
    w: usize,
    h: usize,
    looping: bool,
    frames: Vec<(Vec<u8>, u16)>,
}

fn u16_at(b: &[u8], i: usize) -> usize {
    usize::from(u16::from_le_bytes([b[i], b[i + 1]]))
}

/// Concatenated data sub-blocks starting at `pos`; returns the data and the position after the
/// terminator.
fn sub_blocks(b: &[u8], mut pos: usize) -> (Vec<Vec<u8>>, usize) {
    let mut blocks = Vec::new();
    loop {
        let n = usize::from(b[pos]);
        pos += 1;
        if n == 0 {
            return (blocks, pos);
        }
        blocks.push(b[pos..pos + n].to_vec());
        pos += n;
    }
}

fn lzw_decode(data: &[u8], min: u8) -> Vec<u8> {
    let clear = 1usize << min;
    let eoi = clear + 1;
    let fresh = || -> Vec<Vec<u8>> {
        let mut d: Vec<Vec<u8>> = (0..clear).map(|i| vec![i as u8]).collect();
        d.push(Vec::new());
        d.push(Vec::new());
        d
    };
    let mut dict = fresh();
    let mut width = u32::from(min) + 1;
    let mut prev: Option<Vec<u8>> = None;
    let (mut acc, mut nbits, mut pos) = (0u32, 0u32, 0usize);
    let mut out = Vec::new();
    loop {
        while nbits < width {
            assert!(pos < data.len(), "LZW data ended without an end code");
            acc |= u32::from(data[pos]) << nbits;
            pos += 1;
            nbits += 8;
        }
        let code = (acc & ((1 << width) - 1)) as usize;
        acc >>= width;
        nbits -= width;
        if code == clear {
            dict = fresh();
            width = u32::from(min) + 1;
            prev = None;
            continue;
        }
        if code == eoi {
            return out;
        }
        let entry = if code < dict.len() {
            dict[code].clone()
        } else {
            assert_eq!(code, dict.len(), "LZW code {code} is past the table ({})", dict.len());
            let p = prev.clone().expect("a new code right after a clear");
            let mut e = p.clone();
            e.push(p[0]);
            e
        };
        out.extend_from_slice(&entry);
        if let Some(p) = prev {
            if dict.len() < 4096 {
                let mut e = p;
                e.push(entry[0]);
                dict.push(e);
            }
        }
        prev = Some(entry);
        if dict.len() == 1 << width && width < 12 {
            width += 1;
        }
    }
}

fn decode(b: &[u8]) -> Gif {
    assert_eq!(&b[..6], b"GIF89a");
    let (w, h) = (u16_at(b, 6), u16_at(b, 8));
    let packed = b[10];
    assert!(packed & 0x80 != 0, "global colour table");
    let colours = 2usize << (packed & 7);
    let palette: Vec<[u8; 3]> = b[13..13 + 3 * colours].chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
    let mut pos = 13 + 3 * colours;
    let mut canvas = vec![0u8; w * h * 3];
    let (mut looping, mut delay, mut transparent) = (false, 0u16, None);
    let mut frames = Vec::new();
    loop {
        match b[pos] {
            0x21 => {
                let label = b[pos + 1];
                let (blocks, next) = sub_blocks(b, pos + 2);
                if label == 0xF9 {
                    let g = &blocks[0];
                    assert_eq!((g[0] >> 2) & 7, 1, "disposal: keep the frame");
                    delay = u16::from_le_bytes([g[1], g[2]]);
                    transparent = (g[0] & 1 == 1).then_some(g[3]);
                }
                if label == 0xFF && blocks[0] == b"NETSCAPE2.0" {
                    assert_eq!(blocks[1], [1, 0, 0], "loop forever");
                    looping = true;
                }
                pos = next;
            }
            0x2C => {
                let (x, y, fw, fh) = (u16_at(b, pos + 1), u16_at(b, pos + 3), u16_at(b, pos + 5), u16_at(b, pos + 7));
                assert_eq!(b[pos + 9], 0, "no local table, not interlaced");
                assert!(x + fw <= w && y + fh <= h, "frame inside the canvas");
                let min = b[pos + 10];
                let (blocks, next) = sub_blocks(b, pos + 11);
                let idx = lzw_decode(&blocks.concat(), min);
                assert_eq!(idx.len(), fw * fh, "pixels in a {fw}x{fh} frame");
                for (k, &i) in idx.iter().enumerate() {
                    if Some(i) == transparent {
                        continue;
                    }
                    let at = ((y + k / fw) * w + x + k % fw) * 3;
                    canvas[at..at + 3].copy_from_slice(&palette[usize::from(i)]);
                }
                frames.push((canvas.clone(), delay));
                pos = next;
            }
            0x3B => return Gif { w, h, looping, frames },
            other => panic!("unexpected GIF block 0x{other:02X} at {pos}"),
        }
    }
}

/// A frame of solid rectangles (each colour well apart from the others).
fn shapes(w: usize, h: usize, k: usize) -> RgbFrame {
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let c = if (x + 2 * k) % w < 10 && y < 12 {
                [200, 40, 40]
            } else if y > 30 && x > 5 * k && x < 5 * k + 8 {
                [30, 160, 220]
            } else {
                [240, 240, 244]
            };
            rgb[(y * w + x) * 3..][..3].copy_from_slice(&c);
        }
    }
    RgbFrame { w, h, rgb }
}

/// A frame with thousands of colours (a smooth gradient plus a pattern).
fn busy(w: usize, h: usize, k: usize) -> RgbFrame {
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            rgb.push((x * 255 / w) as u8);
            rgb.push((y * 255 / h) as u8);
            rgb.push(((x * 7 + y * 13 + k * 31) % 256) as u8);
        }
    }
    RgbFrame { w, h, rgb }
}

#[test]
fn gif_with_few_colours_decodes_to_the_exact_frames() {
    let frames: Vec<RgbFrame> = (0..6).map(|k| shapes(64, 48, k)).collect();
    let bytes = anim::encode(Format::Gif, &frames, 24.0, false).unwrap();
    let gif = decode(&bytes);
    assert_eq!((gif.w, gif.h), (64, 48));
    assert!(gif.looping);
    assert_eq!(gif.frames.len(), 6);
    for (k, (rgb, _)) in gif.frames.iter().enumerate() {
        assert!(rgb == &frames[k].rgb, "frame {k} differs after decoding");
    }
    // 6 frames at 24 fps is 0.25 s
    assert_eq!(gif.frames.iter().map(|f| u32::from(f.1)).sum::<u32>(), 25);
}

#[test]
fn gif_folds_repeated_frames_into_the_delay() {
    let a = shapes(40, 40, 0);
    let b = shapes(40, 40, 3);
    let frames = vec![a.clone(), a.clone(), a, b.clone(), b];
    let gif = decode(&anim::encode(Format::Gif, &frames, 10.0, false).unwrap());
    let delays: Vec<u16> = gif.frames.iter().map(|f| f.1).collect();
    assert_eq!(delays, vec![30, 20], "3 + 2 frames at 10 fps");
    assert!(gif.frames[1].0 == frames[3].rgb);
}

#[test]
fn gif_with_many_colours_stays_close_and_fills_the_code_table() {
    // 160x120 with thousands of colours: the LZW table fills and is cleared many times
    let frames: Vec<RgbFrame> = (0..3).map(|k| busy(160, 120, k)).collect();
    for dither in [false, true] {
        let bytes = anim::encode(Format::Gif, &frames, 24.0, dither).unwrap();
        let gif = decode(&bytes);
        assert_eq!(gif.frames.len(), 3);
        for (k, (rgb, _)) in gif.frames.iter().enumerate() {
            let err: u64 = rgb.iter().zip(&frames[k].rgb).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
            let mean = err as f64 / rgb.len() as f64;
            assert!(mean < 12.0, "dither={dither} frame {k}: mean channel error {mean:.1}");
        }
    }
}

#[test]
fn single_frame_gif_is_a_still() {
    let gif_bytes = anim::encode(Format::Gif, &[shapes(32, 32, 1)], 24.0, false).unwrap();
    assert!(!gif_bytes.windows(11).any(|w| w == b"NETSCAPE2.0"));
    let gif = decode(&gif_bytes);
    assert!(!gif.looping);
    assert_eq!(gif.frames.len(), 1);
}

#[test]
fn encoders_are_deterministic() {
    let frames: Vec<RgbFrame> = (0..12).map(|k| busy(96, 64, k)).collect();
    for (format, dither) in [(Format::Gif, false), (Format::Gif, true), (Format::Y4m, false)] {
        let a = anim::encode(format, &frames, 24.0, dither).unwrap();
        let b = anim::encode(format, &frames, 24.0, dither).unwrap();
        assert!(a == b, "{format:?} dither={dither} gave different bytes");
    }
}

#[test]
fn y4m_has_a_header_and_one_420_frame_each() {
    let frames: Vec<RgbFrame> = (0..4).map(|k| shapes(64, 48, k)).collect();
    let y = anim::encode(Format::Y4m, &frames, 30.0, false).unwrap();
    let header = b"YUV4MPEG2 W64 H48 F30:1 Ip A1:1 C420jpeg\n";
    assert!(y.starts_with(header));
    let frame = 6 + 64 * 48 + 2 * 32 * 24;
    assert_eq!(y.len(), header.len() + 4 * frame);
    for k in 0..4 {
        assert_eq!(&y[header.len() + k * frame..][..6], b"FRAME\n");
    }
}

#[test]
fn output_kinds_and_sequence_names() {
    let kind = |p: &str, animated| anim::output_kind(Path::new(p), animated);
    assert_eq!(kind("spin.gif", false), Some((Format::Gif, Renderer::Raster)));
    assert_eq!(kind("spin.studio.gif", false), Some((Format::Gif, Renderer::Studio)));
    assert_eq!(kind("clip.Y4M", false), Some((Format::Y4m, Renderer::Raster)));
    assert_eq!(kind("clip.studio.y4m", false), Some((Format::Y4m, Renderer::Studio)));
    // a .png is a still unless the script animates
    assert_eq!(kind("shot.png", false), None);
    assert_eq!(kind("shot.png", true), Some((Format::PngSequence, Renderer::Raster)));
    assert_eq!(kind("shot.studio.png", true), Some((Format::PngSequence, Renderer::Studio)));
    assert_eq!(kind("part.glb", true), None);

    let seq = |p: &str, i, n| anim::sequence_path(Path::new(p), i, n).to_string_lossy().into_owned();
    assert_eq!(seq("out/shot.png", 7, 48), "out/shot_0007.png");
    assert_eq!(seq("shot.studio.png", 0, 3), "shot_0000.studio.png");
    assert_eq!(seq("shot.png", 12345, 20000), "shot_12345.png");
    assert_eq!(anim::sequence_label(Path::new("shot.png"), 48), "shot_0000..0047.png");
}

#[test]
fn plan_defaults_and_flags_win() {
    let none = Request::default();
    let still = Plan::resolve(&none, None).unwrap();
    assert_eq!((still.frames, still.fps, still.animated()), (1, 24.0, false));
    // a bare animate() is an empty request
    let animate = Plan::resolve(&none, Some(&none)).unwrap();
    assert_eq!((animate.frames, animate.fps, animate.animated()), (48, 24.0, true));
    let script = Request { frames: Some(10), fps: Some(12.0), ..none };
    let cli = Request { frames: Some(4), ..none };
    let p = Plan::resolve(&cli, Some(&script)).unwrap();
    assert_eq!((p.frames, p.fps), (4, 12.0));
    let secs = Plan::resolve(&none, Some(&Request { seconds: Some(1.5), fps: Some(30.0), ..none })).unwrap();
    assert_eq!(secs.frames, 45);
    let turn = Plan::resolve(&Request { turntable: true, ..none }, None).unwrap();
    assert_eq!((turn.frames, turn.turntable), (48, true));
    assert_eq!(turn.summary(""), "48 frames @ 24 fps (2.0 s, turntable)");
    assert!((turn.spin_deg(12) - 90.0).abs() < 1e-9);
    assert!((turn.clock(12).t() - 0.5).abs() < 1e-12);
}
