//! `trace("img.png", z0, z1, width=)`: pictures to extruded solids, through the language and the
//! in-memory assets the WASM build uses.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, spec_topic, Dialect, SPEC_PIPE};

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// Uncompressed (stored-block) PNG: `channels` 1 = grey, 4 = RGBA, 8-bit.
fn png(w: usize, h: usize, channels: usize, px: &[u8]) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        raw.extend_from_slice(&px[y * w * channels..(y + 1) * w * channels]);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + u32::from(x)) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&(b << 16 | a).to_be_bytes());
    let chunk = |out: &mut Vec<u8>, t: &[u8], body: &[u8]| {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        let mut tb = t.to_vec();
        tb.extend_from_slice(body);
        out.extend_from_slice(&tb);
        out.extend_from_slice(&crc32(&tb).to_be_bytes());
    };
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = (w as u32).to_be_bytes().to_vec();
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, if channels == 4 { 6 } else { 0 }, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// A dark red disc (r = 40 px) with a white dot (r = 10 px) on a transparent background, 4x
/// supersampled edges, 120 x 100 px.
fn logo() -> Vec<u8> {
    let (w, h) = (120, 100);
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let (mut disc, mut dot) = (0.0, 0.0);
            for j in 0..4 {
                for i in 0..4 {
                    let (sx, sy) = (x as f64 + (i as f64 + 0.5) / 4.0 - 60.0, y as f64 + (j as f64 + 0.5) / 4.0 - 50.0);
                    let d = sx.hypot(sy);
                    disc += f64::from(u8::from(d < 40.0)) / 16.0;
                    dot += f64::from(u8::from((sx + 15.0).hypot(sy + 10.0) < 10.0)) / 16.0;
                }
            }
            let k = (y * w + x) * 4;
            let g = (255.0 * dot) as u8; // the dot is white, the rest of the disc dark red
            px[k..k + 4].copy_from_slice(&[150u8.max(g), g.max(20), g.max(30), (255.0 * disc) as u8]);
        }
    }
    png(w, h, 4, &px)
}

fn scene_with(name: &str, bytes: Vec<u8>) -> Scene {
    let mut s = Scene::new();
    s.strict_manifold = true;
    s.allow_fs_import = false; // like the WASM build: uploaded assets only
    s.insert_asset(name, bytes);
    s
}

#[test]
fn trace_reads_an_uploaded_png_with_alpha() {
    let mut s = scene_with("logo.png", logo());
    let obs = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nlogo = trace(\"logo.png\", 0, 2, width=30)").unwrap();
    assert!(obs.ok, "{}", obs.text);
    assert!(obs.text.contains("query: trace(\"logo.png\"): 120x100 px"), "{}", obs.text);
    let inv = s.get_invariants("logo").unwrap().clone();
    assert!(inv.watertight && inv.genus == 1, "{inv:?}");
    assert!((inv.size[0] - 30.0).abs() < 1e-6 && (inv.size[2] - 2.0).abs() < 1e-9, "{inv:?}");
    // disc minus dot, at 30 / 80 mm per px
    let k = 30.0 / 80.0;
    let want = std::f64::consts::PI * (1600.0 - 100.0) * k * k * 2.0;
    assert!((inv.volume - want).abs() / want < 0.01, "vol {} want {want}", inv.volume);
    // the same with threshold given, holes filled, and the light dot alone (invert)
    eval_script(&mut s, Dialect::Pipe, "a = trace(\"logo.png\", 0, 2, width=30, threshold=\"auto\")\nb = trace(\"logo.png\", 0, 2, width=30, holes=false)\nc = trace(\"logo.png\", 0, 2, scale=1, invert=true)").unwrap();
    assert!((s.get_invariants("a").unwrap().volume - inv.volume).abs() < 1e-9);
    assert_eq!(s.get_invariants("b").unwrap().genus, 0);
    let c = s.get_invariants("c").unwrap();
    assert!(c.genus == 0 && (c.size[0] - 20.0).abs() < 0.5, "{c:?}");
}

#[test]
fn trace_places_like_outline_and_strokes_line_art() {
    // a grey ring drawn 3 px wide on white (r = 30 px), 80 x 80
    let (w, h) = (80, 80);
    let px: Vec<u8> = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f64 + 0.5 - 40.0, (i / w) as f64 + 0.5 - 40.0);
            if (x.hypot(y) - 30.0).abs() < 1.5 {
                60
            } else {
                240
            }
        })
        .collect();
    let mut s = scene_with("ring.png", png(w, h, 1, &px));
    let src = "units(\"mm\")\nr = trace(\"ring.png\", 1, 3, scale=0.5, stroke=4, at=(10, 0, 0))";
    let obs = eval_script(&mut s, Dialect::Pipe, src).unwrap();
    assert!(obs.ok, "{}", obs.text);
    let inv = s.get_invariants("r").unwrap();
    // centre line r = 15 mm, drawn 4 wide: 34 mm across (to a pixel: the drawn ring is 2 px
    // wide along the axes, 3 elsewhere), z 1..3, centred on x = 10
    assert!((inv.size[0] - 34.0).abs() < 0.6 && inv.genus == 1, "{inv:?}");
    assert!((inv.bbox_min[2] - 1.0).abs() < 1e-9 && (inv.bbox_max[2] - 3.0).abs() < 1e-9, "{inv:?}");
    assert!(((inv.bbox_min[0] + inv.bbox_max[0]) / 2.0 - 10.0).abs() < 0.1, "{inv:?}");
    let want = std::f64::consts::PI * (17.0f64.powi(2) - 13.0f64.powi(2)) * 2.0;
    // 8 px strokes from a coarse picture (0.5 mm per px): width to a quarter pixel
    assert!((inv.volume - want).abs() / want < 0.05, "vol {} want {want}", inv.volume);
}

#[test]
fn trace_errors_say_what_to_change() {
    let mut s = scene_with("logo.png", logo());
    let e = eval_script(&mut s, Dialect::Pipe, "t = trace(\"logo.png\", 0, 2)").unwrap_err();
    assert!(e.contains("width=") && e.contains("usage: trace("), "{e}");
    let e = eval_script(&mut s, Dialect::Pipe, "t = trace(\"logo.png\", 0, 2, width=10, depth=2)").unwrap_err();
    assert!(e.contains("stroke") && e.contains("threshold"), "{e}");
    let e = eval_script(&mut s, Dialect::Pipe, "t = trace(\"logo.png\", 0, 2, width=10, threshold=\"dark\")").unwrap_err();
    assert!(e.contains("\"auto\""), "{e}");
    s.insert_asset("photo.jpg", b"\xff\xd8\xff\xe0\0\x10JFIF\0".to_vec());
    let e = eval_script(&mut s, Dialect::Pipe, "t = trace(\"photo.jpg\", 0, 2, width=10)").unwrap_err();
    assert!(e.contains("JPEG is not supported") && e.contains("PNG"), "{e}");
    let e = eval_script(&mut s, Dialect::Pipe, "t = trace(\"missing.png\", 0, 2, width=10)").unwrap_err();
    assert!(e.contains("missing.png"), "{e}");
}

#[test]
fn trace_is_in_the_spec() {
    assert!(SPEC_PIPE.contains("trace"));
    let maker = spec_topic("maker").unwrap();
    assert!(maker.contains("trace(\\\"img.png\\\"") || maker.contains("trace(\"img.png\""), "{maker}");
    assert!(maker.contains("stroke="));
}
