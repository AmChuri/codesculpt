//! Photo textures: picture decoding (every PNG colour type, baseline JPEG), robustness on broken
//! files, the decode cache, box projection, studio and preview rendering, and GLB embedding.

use codesculpt_core::image_io::{decode_image, Image, Samples};
use codesculpt_core::math::Vec3;
use codesculpt_core::mesh::{Material, PolyMesh};
use codesculpt_core::primitives::{make_box, make_sphere};
use codesculpt_core::texture::{self, load_map, MapRef, Projection, Role, TexArgs, TexMaps, TexShader};
use std::path::Path;

// ---------------------------------------------------------------- PNG writer (stored zlib)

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

/// A PNG of `rows` (already packed at `depth`), filter 0, stored deflate blocks.
fn png(w: u32, h: u32, depth: u8, ctype: u8, rows: &[Vec<u8>], extra: &[(&[u8], Vec<u8>)]) -> Vec<u8> {
    let mut raw = Vec::new();
    for r in rows {
        raw.push(0);
        raw.extend_from_slice(r);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    z.extend_from_slice(&[0, 0, 0, 0]); // adler (not checked)
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[depth, ctype, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    for (t, body) in extra {
        chunk(&mut out, t, body);
    }
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Pack small samples (depth 1, 2 or 4) MSB first.
fn pack(vals: &[u8], depth: u8) -> Vec<u8> {
    let mut out = vec![0u8; (vals.len() * depth as usize).div_ceil(8)];
    for (k, &v) in vals.iter().enumerate() {
        let bit = k * depth as usize;
        out[bit / 8] |= v << (8 - depth as usize - bit % 8);
    }
    out
}

fn px16(img: &Image, x: usize, y: usize) -> Vec<u16> {
    (0..img.chans).map(|c| img.get16((y * img.w + x) * img.chans + c)).collect()
}

#[test]
fn png_every_colour_type_and_depth_decodes() {
    let (w, h) = (5u32, 3u32);
    // grey at 1, 2, 4, 8, 16 bits
    for depth in [1u8, 2, 4, 8, 16] {
        let max = (1u32 << depth) - 1;
        let val = |x: u32, y: u32| (x * 7 + y * 3) % (max + 1);
        let rows: Vec<Vec<u8>> = (0..h)
            .map(|y| match depth {
                16 => (0..w).flat_map(|x| (val(x, y) as u16).to_be_bytes()).collect(),
                8 => (0..w).map(|x| val(x, y) as u8).collect(),
                d => pack(&(0..w).map(|x| val(x, y) as u8).collect::<Vec<_>>(), d),
            })
            .collect();
        let img = decode_image(&png(w, h, depth, 0, &rows, &[]), 1 << 20).unwrap();
        assert_eq!((img.w, img.h, img.chans, img.has_alpha), (5, 3, 1, false), "grey {depth}");
        for (x, y) in [(0, 0), (4, 2), (2, 1)] {
            let want = (f64::from(val(x, y)) / f64::from(max) * 65535.0).round();
            let got = f64::from(px16(&img, x as usize, y as usize)[0]);
            assert!((got - want).abs() <= 257.0, "grey {depth} ({x},{y}) {got} vs {want}");
        }
    }
    // RGB and RGBA at 8 and 16 bits, grey + alpha
    let rgb = |x: u32, y: u32| [(x * 50) as u8, (y * 90) as u8, (200 - x * 20) as u8];
    for (ctype, depth) in [(2u8, 8u8), (2, 16), (6, 8), (6, 16), (4, 8), (4, 16)] {
        let rows: Vec<Vec<u8>> = (0..h)
            .map(|y| {
                let mut r = Vec::new();
                for x in 0..w {
                    let c = rgb(x, y);
                    let samples: Vec<u8> = match ctype {
                        2 => c.to_vec(),
                        6 => vec![c[0], c[1], c[2], 128],
                        _ => vec![c[0], 77],
                    };
                    for s in samples {
                        if depth == 16 {
                            r.extend_from_slice(&(u16::from(s) * 257).to_be_bytes());
                        } else {
                            r.push(s);
                        }
                    }
                }
                r
            })
            .collect();
        let img = decode_image(&png(w, h, depth, ctype, &rows, &[]), 1 << 20).unwrap();
        assert_eq!(img.has_alpha, ctype != 2, "alpha flag of colour type {ctype}");
        assert_eq!(img.chans, if ctype == 4 { 1 } else { 3 });
        assert_eq!(matches!(img.px, Samples::U16(_)), depth == 16);
        let c = rgb(3, 2);
        let want: Vec<u16> = if ctype == 4 { vec![u16::from(c[0]) * 257] } else { c.iter().map(|&v| u16::from(v) * 257).collect() };
        assert_eq!(px16(&img, 3, 2), want, "type {ctype} depth {depth}");
    }
    // palette at 1, 2, 4 and 8 bits, with a transparency chunk
    let pal: Vec<u8> = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 10, 20, 30];
    for depth in [1u8, 2, 4, 8] {
        let ncol = 4.min(1usize << depth);
        let idx = |x: u32, y: u32| ((x + y) as usize % ncol) as u8;
        let rows: Vec<Vec<u8>> = (0..h)
            .map(|y| {
                let v: Vec<u8> = (0..w).map(|x| idx(x, y)).collect();
                if depth == 8 {
                    v
                } else {
                    pack(&v, depth)
                }
            })
            .collect();
        let img = decode_image(&png(w, h, depth, 3, &rows, &[(b"PLTE", pal.clone()), (b"tRNS", vec![255, 0])]), 1 << 20).unwrap();
        assert!(img.has_alpha && img.chans == 3);
        for (x, y) in [(0, 0), (1, 0), (4, 2)] {
            let i = usize::from(idx(x, y));
            let want: Vec<u16> = pal[3 * i..3 * i + 3].iter().map(|&v| u16::from(v) * 257).collect();
            assert_eq!(px16(&img, x as usize, y as usize), want, "palette {depth} ({x},{y})");
        }
    }
}

// ---------------------------------------------------------------- JPEG

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jpeg").join(name)).expect("test data")
}

/// The 37 x 23 pattern the JPEG fixtures were made from (cjpeg -quality 95): colour ramps, a red
/// square and a black-and-white checker.
fn pattern(x: usize, y: usize) -> [f64; 3] {
    let (w, h) = (37, 23);
    if (20..30).contains(&x) && (4..12).contains(&y) {
        return [230.0, 40.0, 40.0];
    }
    if (3..15).contains(&x) && (12..20).contains(&y) {
        let v = if (x / 2 + y / 2) % 2 == 1 { 250.0 } else { 20.0 };
        return [v; 3];
    }
    [((x * 255) / (w - 1)) as f64, ((y * 255) / (h - 1)) as f64, (64 + (x + y) * 2) as f64]
}

/// Mean and largest per-sample error of a decoded fixture against the pattern.
fn pattern_error(img: &Image) -> (f64, f64) {
    let (mut sum, mut max) = (0.0f64, 0.0f64);
    for y in 0..img.h {
        for x in 0..img.w {
            let p = pattern(x, y);
            let want: Vec<f64> = if img.chans == 1 { vec![0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]] } else { p.to_vec() };
            for (c, w) in want.iter().enumerate() {
                let got = f64::from(img.get16((y * img.w + x) * img.chans + c)) / 257.0;
                sum += (got - w).abs();
                max = max.max((got - w).abs());
            }
        }
    }
    (sum / (img.w * img.h * img.chans) as f64, max)
}

#[test]
fn baseline_jpeg_decodes_444_422_420_restart_and_grey() {
    for (name, chans, mean_tol, max_tol) in
        [("s444.jpg", 3, 2.5, 20.0), ("s422.jpg", 3, 4.0, 70.0), ("s420rst.jpg", 3, 5.0, 70.0), ("grey.jpg", 1, 2.5, 25.0)]
    {
        let img = decode_image(&fixture(name), 1 << 20).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((img.w, img.h, img.chans, img.orientation), (37, 23, chans, 1), "{name}");
        let (mean, max) = pattern_error(&img);
        assert!(mean < mean_tol && max < max_tol, "{name}: mean error {mean:.2}, max {max:.1}");
        if chans == 3 {
            // inside the red square and on the ramps, colour is right to a few levels
            for (x, y) in [(25, 8), (33, 2), (2, 2), (30, 20)] {
                let got: Vec<f64> = (0..3).map(|c| f64::from(img.get16((y * 37 + x) * 3 + c)) / 257.0).collect();
                let want = pattern(x, y);
                assert!((0..3).all(|c| (got[c] - want[c]).abs() < 12.0), "{name} ({x},{y}) {got:?} vs {want:?}");
            }
        }
    }
}

/// An `Exif` APP1 segment with the orientation tag, inserted after SOI.
fn with_orientation(jpeg: &[u8], o: u16) -> Vec<u8> {
    let mut tiff = b"MM\0*\0\0\0\x08\0\x01".to_vec();
    tiff.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1]);
    tiff.extend_from_slice(&o.to_be_bytes());
    tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    let mut body = b"Exif\0\0".to_vec();
    body.extend_from_slice(&tiff);
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(&[0xff, 0xe1]);
    out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&body);
    out.extend_from_slice(&jpeg[2..]);
    out
}

#[test]
fn jpeg_exif_orientation_turns_the_picture_upright() {
    let base = decode_image(&fixture("s444.jpg"), 1 << 20).unwrap();
    let at = |img: &Image, x: usize, y: usize| px16(img, x, y);
    // 6: stored picture is turned 90 degrees clockwise to display
    let r = decode_image(&with_orientation(&fixture("s444.jpg"), 6), 1 << 20).unwrap();
    assert_eq!((r.w, r.h, r.orientation), (23, 37, 6));
    for (x, y) in [(0, 0), (5, 30), (22, 36)] {
        assert_eq!(at(&r, x, y), at(&base, y, 22 - x), "orientation 6 at ({x},{y})");
    }
    let r = decode_image(&with_orientation(&fixture("s444.jpg"), 3), 1 << 20).unwrap();
    assert_eq!((r.w, r.h), (37, 23));
    assert_eq!(at(&r, 0, 0), at(&base, 36, 22));
    // a turned file is re-encoded for GLB (viewers ignore EXIF): not upright
    let m = load_map("turned.jpg", with_orientation(&fixture("s444.jpg"), 6), Role::Color).unwrap();
    assert!(!m.data.upright);
}

#[test]
fn unsupported_pictures_say_how_to_fix_them() {
    let e = decode_image(&fixture("prog.jpg"), 1 << 20).unwrap_err();
    assert!(e.contains("progressive") && e.contains("baseline JPEG or as PNG"), "{e}");
    for (bytes, kind) in [(&b"GIF89a\x01\0\x01\0"[..], "GIF"), (b"RIFF\0\0\0\0WEBPVP8 ", "WebP"), (b"II*\0\x08\0\0\0", "TIFF")] {
        let e = decode_image(bytes, 1 << 20).unwrap_err();
        assert!(e.contains(kind) && e.contains("JPEG") && e.contains("PNG"), "{e}");
    }
    let e = decode_image(b"hello", 1 << 20).unwrap_err();
    assert!(e.contains("JPEG") && e.contains("PNG"), "{e}");
    // size caps name the limit before any pixels are allocated
    let mut big = fixture("s444.jpg");
    let sof = big.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
    big[sof + 5..sof + 9].copy_from_slice(&[0x13, 0x88, 0x13, 0x88]); // 5000 x 5000
    let e = decode_image(&big, texture::MAX_TEX_PIXELS).unwrap_err();
    assert!(e.contains("5000x5000") && e.contains("limit"), "{e}");
    let e = decode_image(&png(5000, 5000, 8, 2, &[], &[]), texture::MAX_TEX_PIXELS).unwrap_err();
    assert!(e.contains("5000x5000") && e.contains("limit"), "{e}");
}

#[test]
fn truncated_and_corrupt_pictures_error_and_never_panic() {
    let jpegs: Vec<Vec<u8>> = ["s444.jpg", "s422.jpg", "s420rst.jpg", "grey.jpg"].iter().map(|n| fixture(n)).collect();
    for j in &jpegs {
        // every strict prefix is an error
        for cut in 0..j.len() {
            assert!(decode_image(&j[..cut], 1 << 20).is_err(), "prefix {cut} of {} decoded", j.len());
        }
    }
    let rows: Vec<Vec<u8>> = (0..9).map(|y| (0..27).map(|x| (x * 9 + y * 5) as u8).collect()).collect();
    let p = png(9, 9, 8, 2, &rows, &[]);
    for cut in 0..p.len() {
        let _ = decode_image(&p[..cut], 1 << 20); // never panics
        // (the chunk CRCs are not checked: only a cut into the pixel data must fail)
        if cut < p.len() - 16 {
            assert!(decode_image(&p[..cut], 1 << 20).is_err(), "png prefix {cut}");
        }
    }
    // random byte damage: an error or a picture, never a panic or a hang
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for src in jpegs.iter().chain([&p]) {
        for _ in 0..400 {
            let mut b = src.clone();
            for _ in 0..1 + rnd() % 4 {
                let i = (rnd() % b.len() as u64) as usize;
                b[i] = rnd() as u8;
            }
            if let Ok(img) = decode_image(&b, 1 << 20) {
                assert!(img.w * img.h <= 1 << 20);
            }
        }
    }
}

// ---------------------------------------------------------------- maps, cache, projection

/// A 64 x 64 RGB PNG: red rises left to right, green bottom to top (v up), blue constant.
fn gradient_png() -> Vec<u8> {
    let rows: Vec<Vec<u8>> = (0..64u32)
        .map(|y| (0..64u32).flat_map(|x| [(x * 4) as u8, ((63 - y) * 4) as u8, 90u8]).collect())
        .collect();
    png(64, 64, 8, 2, &rows, &[])
}

/// A smooth periodic picture (no edges at the wrap), for seam tests.
fn smooth_png() -> Vec<u8> {
    let f = |x: u32, y: u32| {
        let (a, b) = (f64::from(x) / 64.0 * std::f64::consts::TAU, f64::from(y) / 64.0 * std::f64::consts::TAU);
        [(128.0 + 100.0 * a.sin()) as u8, (128.0 + 100.0 * b.cos()) as u8, (128.0 + 60.0 * (a + b).sin()) as u8]
    };
    let rows: Vec<Vec<u8>> = (0..64u32).map(|y| (0..64u32).flat_map(|x| f(x, y)).collect()).collect();
    png(64, 64, 8, 2, &rows, &[])
}

fn maps(color: MapRef, tile: f64) -> TexMaps {
    TexMaps {
        color: Some(color),
        rough: None,
        bump: None,
        normal: None,
        bump_strength: 0.0,
        tile,
        project: Projection::Box,
        tint: [1.0; 3],
        rough_factor: 1.0,
        frame: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
    }
}

#[test]
fn decoded_maps_are_cached_by_content() {
    let bytes = gradient_png();
    let a = load_map("a/grad.png", bytes.clone(), Role::Color).unwrap();
    let hits = texture::cache_hits();
    // same bytes under another name: no second decode, the same shared texture
    let b = load_map("b/other_name.png", bytes.clone(), Role::Color).unwrap();
    assert!(std::sync::Arc::ptr_eq(&a.data, &b.data));
    assert!(texture::cache_hits() > hits);
    // another role of the same file is its own entry
    let r = load_map("a/grad.png", bytes, Role::Rough).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&a.data, &r.data));
    assert_eq!(a, b, "maps compare by content");
}

#[test]
fn box_projection_blends_curved_surfaces_without_seams() {
    let m = maps(load_map("smooth.png", smooth_png(), Role::Color).unwrap(), 30.0);
    let sh = TexShader::new(&m);
    // walk round a sphere of radius 10 through every axis switch: neighbouring points stay close
    let mut worst = 0.0f64;
    for ring in [0.0f64, 0.4, -0.7] {
        let mut prev: Option<Vec3> = None;
        for k in 0..=720 {
            let a = f64::from(k) / 720.0 * std::f64::consts::TAU;
            let n = Vec3::new(a.cos() * ring.cos(), a.sin() * ring.cos(), ring.sin()).normalized();
            let c = sh.shade(n * 10.0, n, None).albedo.unwrap();
            if let Some(p) = prev {
                worst = worst.max((c - p).len());
            }
            prev = Some(c);
        }
    }
    assert!(worst < 0.06, "largest step between neighbouring points {worst:.3}");
    // a flat face uses one projection: the colour is exactly the picture
    let flat = sh.shade(Vec3::new(7.5, 3.0, 10.0), Vec3::Z, None).albedo.unwrap();
    let again = sh.shade(Vec3::new(7.5 + 30.0, 3.0 - 60.0, 10.0), Vec3::Z, None).albedo.unwrap();
    assert!((flat - again).len() < 1e-6, "the picture repeats every tile");
}

#[test]
fn textures_stay_on_the_part_when_it_moves() {
    let mut part = make_box(20.0, 10.0, 6.0, 1);
    part.materials.push(Material { tex: Some(Box::new(maps(load_map("grad.png", gradient_png(), Role::Color).unwrap(), 20.0))), ..Default::default() });
    let probe = |m: &PolyMesh, p: Vec3, n: Vec3| TexShader::new(m.materials[0].tex.as_ref().unwrap()).shade(p, n, None).albedo.unwrap();
    let (p, n) = (Vec3::new(3.0, 1.0, 3.0), Vec3::Z);
    let before = probe(&part, p, n);
    part.translate(Vec3::new(40.0, -7.0, 2.0));
    part.rotate_deg(0.0, 0.0, 90.0);
    part.scale(Vec3::new(2.0, 2.0, 2.0));
    let moved = (p + Vec3::new(40.0, -7.0, 2.0)).mul_mat3(&Vec3::euler_xyz_deg_matrix(0.0, 0.0, 90.0)) * 2.0;
    let after = probe(&part, moved, n);
    assert!((before - after).len() < 1e-4, "{before:?} vs {after:?}");
}

/// A box with a textured material, as `mat(map=...)` builds it.
fn textured_box(bytes: Vec<u8>, extra: &TexArgs) -> PolyMesh {
    let mut b = make_box(20.0, 12.0, 8.0, 1);
    b.translate(Vec3::new(0.0, 0.0, 4.0));
    let args = TexArgs { map: Some("photo.png".into()), ..extra.clone() };
    let read = |_: &str| Ok(bytes.clone());
    let list = |_: &str| Ok(Vec::new());
    let (maps, note) = texture::build(&args, b.aabb(), false, &read, &list).expect("test data");
    assert!(note.contains("tile=20 (auto: part size)"), "{note}");
    let color = maps.mean_srgb().expect("test data");
    b.materials.push(Material { name: "photo".into(), color: [color[0], color[1], color[2], 1.0], tex: Some(Box::new(maps)), ..Default::default() });
    b
}

#[test]
fn studio_render_samples_the_photo_map() {
    use codesculpt_core::studio::{render_rgb, StudioOpts};
    let tex = textured_box(gradient_png(), &TexArgs { bump: Some(1.0), ..Default::default() });
    let mut plain = tex.clone();
    plain.materials[0].tex = None; // same mean colour, no picture
    let o = StudioOpts { width: 64, height: 48, spp: 4, view: "top".into(), ..Default::default() };
    let a = render_rgb(&[&tex], &o).unwrap();
    assert_eq!(a, render_rgb(&[&tex], &o).unwrap(), "deterministic");
    let b = render_rgb(&[&plain], &o).unwrap();
    assert_ne!(a, b);
    // seen from the top, red grows to the right across the textured face (the plain one is flat)
    let red = |img: &[u8], x: usize| i32::from(img[(24 * 64 + x) * 3]);
    assert!(red(&a, 46) > red(&a, 18) + 40, "red left {} right {}", red(&a, 18), red(&a, 46));
    assert!((red(&b, 46) - red(&b, 18)).abs() < 25);
}

#[test]
fn preview_samples_the_colour_map_per_pixel() {
    let tex = textured_box(gradient_png(), &TexArgs::default());
    let mut plain = tex.clone();
    plain.materials[0].tex = None;
    let shot = |m: &PolyMesh| decode_image(&codesculpt_core::render::render_view_png_bytes(m, 128, "top").unwrap(), 1 << 20).unwrap();
    let (a, b) = (shot(&tex), shot(&plain));
    let red = |img: &Image, x: usize| px16(img, x, 64)[0] / 257;
    assert!(red(&a, 100) > red(&a, 28) + 60, "left {} right {}", red(&a, 28), red(&a, 100));
    assert!(red(&b, 100).abs_diff(red(&b, 28)) < 10);
}

// ---------------------------------------------------------------- GLB

fn glb_json(glb: &[u8]) -> (serde_json::Value, Vec<u8>) {
    assert_eq!(&glb[0..4], b"glTF");
    let jl = u32::from_le_bytes(glb[12..16].try_into().expect("test data")) as usize;
    assert_eq!(&glb[16..20], b"JSON");
    let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + jl]).expect("test data");
    let bl = u32::from_le_bytes(glb[20 + jl..24 + jl].try_into().expect("test data")) as usize;
    assert_eq!(&glb[24 + jl..28 + jl], b"BIN\0");
    (json, glb[28 + jl..28 + jl + bl].to_vec())
}

/// glTF structure: every image is a bufferView inside the buffer holding the bytes its mimeType
/// says, every texture names a sampler and an image, every texture a material uses exists, and
/// every textured primitive has float VEC2 `TEXCOORD_0` for each position (texCoord 0).
fn check_textured_gltf(j: &serde_json::Value, bin: &[u8]) -> usize {
    let views = j["bufferViews"].as_array().expect("test data");
    let blen = j["buffers"][0]["byteLength"].as_u64().expect("test data") as usize;
    assert_eq!(blen, bin.len());
    for v in views {
        let (o, l) = (v["byteOffset"].as_u64().unwrap_or(0) as usize, v["byteLength"].as_u64().expect("test data") as usize);
        assert!(o + l <= blen && o % 4 == 0);
    }
    let images = j["images"].as_array().expect("test data");
    for im in images {
        let v = &views[im["bufferView"].as_u64().expect("test data") as usize];
        assert!(v.get("target").is_none(), "image views have no vertex target");
        let o = v["byteOffset"].as_u64().expect("test data") as usize;
        match im["mimeType"].as_str().expect("test data") {
            "image/png" => assert_eq!(&bin[o..o + 4], b"\x89PNG"),
            "image/jpeg" => assert_eq!(&bin[o..o + 2], [0xff, 0xd8]),
            m => panic!("mimeType {m}"),
        }
        // the embedded picture decodes
        let l = v["byteLength"].as_u64().expect("test data") as usize;
        decode_image(&bin[o..o + l], 1 << 24).expect("test data");
    }
    let samplers = j["samplers"].as_array().expect("test data");
    assert_eq!(samplers[0]["wrapS"], 10497);
    let textures = j["textures"].as_array().expect("test data");
    for t in textures {
        assert!((t["sampler"].as_u64().expect("test data") as usize) < samplers.len());
        assert!((t["source"].as_u64().expect("test data") as usize) < images.len());
    }
    let mats = j["materials"].as_array().expect("test data");
    let mut textured = 0;
    for m in j["meshes"].as_array().expect("test data") {
        for p in m["primitives"].as_array().expect("test data") {
            let mat = &mats[p["material"].as_u64().expect("test data") as usize];
            let pbr = &mat["pbrMetallicRoughness"];
            let refs = [&pbr["baseColorTexture"], &pbr["metallicRoughnessTexture"], &mat["normalTexture"]];
            let used: Vec<&serde_json::Value> = refs.into_iter().filter(|r| r.is_object()).collect();
            if used.is_empty() {
                continue;
            }
            textured += 1;
            for r in used {
                assert!((r["index"].as_u64().expect("test data") as usize) < textures.len());
                assert!(r.get("texCoord").is_none_or(|t| t == 0));
            }
            let a = &j["accessors"];
            let uv = &a[p["attributes"]["TEXCOORD_0"].as_u64().expect("TEXCOORD_0") as usize];
            assert_eq!((uv["type"].as_str(), uv["componentType"].as_u64()), (Some("VEC2"), Some(5126)));
            assert_eq!(uv["count"], a[p["attributes"]["POSITION"].as_u64().expect("test data") as usize]["count"]);
        }
    }
    textured
}

#[test]
fn glb_embeds_maps_with_box_uvs() {
    use codesculpt_core::export::write_glb_bytes;
    let rough_rows: Vec<Vec<u8>> = (0..16).map(|y| (0..16).map(|x| (x * 8 + y * 4) as u8).collect()).collect();
    let mut b = textured_box(gradient_png(), &TexArgs { bump: Some(1.5), ..Default::default() });
    let rough = load_map("rough.png", png(16, 16, 8, 0, &rough_rows, &[]), Role::Rough).unwrap();
    b.materials[0].tex.as_mut().unwrap().rough = Some(rough);
    let (j, bin) = glb_json(&write_glb_bytes(&b, true).unwrap());
    assert_eq!(check_textured_gltf(&j, &bin), 1);
    let mat = &j["materials"][0];
    // colour map as it is (PNG), grey roughness as it is, normal map baked from the bump map
    assert_eq!(j["images"].as_array().unwrap().len(), 3);
    assert_eq!(mat["pbrMetallicRoughness"]["baseColorFactor"], serde_json::json!([1.0, 1.0, 1.0, 1.0]));
    assert!(mat["normalTexture"].is_object() && mat["pbrMetallicRoughness"]["metallicRoughnessTexture"].is_object());
    // box UVs: a cube's corners split per face (6 x 4), the top face maps x, y from the corner, one repeat = 20
    let prim = &j["meshes"][0]["primitives"][0];
    let acc = |k: &str| {
        let a = &j["accessors"][prim["attributes"][k].as_u64().unwrap() as usize];
        let v = &j["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
        let o = v["byteOffset"].as_u64().unwrap() as usize;
        let n = a["count"].as_u64().unwrap() as usize * if k == "TEXCOORD_0" { 2 } else { 3 };
        (0..n).map(|i| f32::from_le_bytes(bin[o + 4 * i..o + 4 * i + 4].try_into().unwrap())).collect::<Vec<f32>>()
    };
    let (pos, nrm, uv) = (acc("POSITION"), acc("NORMAL"), acc("TEXCOORD_0"));
    assert_eq!(pos.len() / 3, 24, "vertices split at the box seams");
    let mut top = 0;
    for i in 0..pos.len() / 3 {
        // Y-up glTF: (x, z, -y); the top face's corners point up
        let (x, y) = (pos[3 * i], -pos[3 * i + 2]);
        if nrm[3 * i + 1] > 0.99 {
            let want = [(x + 10.0) / 20.0, 1.0 - (y + 6.0) / 20.0]; // glTF v points down
            assert!((uv[2 * i] - want[0]).abs() < 1e-5 && (uv[2 * i + 1] - want[1]).abs() < 1e-5, "{:?} vs {want:?}", &uv[2 * i..2 * i + 2]);
            top += 1;
        }
    }
    assert_eq!(top, 4);
    // the scene writer embeds the same structure, one image per file for parts that share it
    let mut c = b.clone();
    c.translate(Vec3::new(40.0, 0.0, 0.0));
    let (a1, c1) = (std::sync::Arc::new(b), std::sync::Arc::new(c));
    let glb = codesculpt_core::export::write_scene_glb_bytes(&[("a", &a1, [0.0; 3]), ("c", &c1, [0.0; 3])], true).unwrap();
    let (j, bin) = glb_json(&glb);
    assert_eq!(check_textured_gltf(&j, &bin), 2);
    assert_eq!(j["images"].as_array().unwrap().len(), 3, "shared pictures are stored once");
}

#[test]
fn untextured_glb_has_no_texture_arrays() {
    use codesculpt_core::export::write_glb_bytes;
    let mut b = make_sphere(5.0, 16, 8, 1);
    b.materials.push(Material { name: "plain".into(), ..Default::default() });
    let (j, _) = glb_json(&write_glb_bytes(&b, true).unwrap());
    for k in ["images", "textures", "samplers"] {
        assert!(j.get(k).is_none(), "{k}");
    }
    assert!(j["meshes"][0]["primitives"][0]["attributes"].get("TEXCOORD_0").is_none());
}

#[test]
fn texture_sets_and_argument_errors_say_what_to_do() {
    let files = ["oak_diff_1k.jpg", "oak_rough_1k.png", "oak_nor_gl_1k.png", "oak_ao_1k.jpg"];
    let read = |p: &str| -> Result<Vec<u8>, String> {
        if p.ends_with("nor_gl_1k.png") {
            Ok(smooth_png())
        } else if p.ends_with("rough_1k.png") {
            let rows: Vec<Vec<u8>> = (0..8).map(|y| (0..8).map(|x| (x * 20 + y * 9) as u8).collect()).collect();
            Ok(png(8, 8, 8, 0, &rows, &[]))
        } else if files.iter().any(|f| p.ends_with(f)) {
            Ok(gradient_png())
        } else {
            Err(format!("cannot read '{p}'"))
        }
    };
    let list = |d: &str| -> Result<Vec<String>, String> {
        assert_eq!(d, "tex/");
        Ok(files.iter().map(|s| (*s).to_string()).collect())
    };
    let part = make_box(10.0, 10.0, 10.0, 1).aabb();
    let (m, note) = texture::build(&TexArgs { maps: Some("tex/oak".into()), ..Default::default() }, part, false, &read, &list).unwrap();
    assert!(m.color.is_some() && m.rough.is_some() && m.normal.is_some() && m.bump.is_none());
    assert!(note.contains("oak_diff_1k.jpg") && note.contains("skipped oak_ao_1k.jpg"), "{note}");
    // a set without a colour map: what was found, what is missing, how to fix it
    let list2 = |_: &str| -> Result<Vec<String>, String> { Ok(vec!["oak_rough_1k.png".into(), "oak_nor_gl_1k.png".into()]) };
    let e = texture::build(&TexArgs { maps: Some("tex/oak".into()), ..Default::default() }, part, false, &read, &list2).unwrap_err();
    assert!(e.contains("found rough oak_rough_1k.png, normal oak_nor_gl_1k.png") && e.contains("missing the colour map") && e.contains("map="), "{e}");
    for (args, want) in [
        (TexArgs { map: Some("x.jpg".into()), project: Some("cyl".into()), ..Default::default() }, "\"box\""),
        (TexArgs { map: Some("x.jpg".into()), project: Some("uv".into()), ..Default::default() }, "unwrap()"),
        (TexArgs { map: Some("tex/oak_diff_1k.jpg".into()), tile: Some(0.0), ..Default::default() }, "tile=0 must be > 0"),
        (TexArgs { map: Some("tex/oak_diff_1k.jpg".into()), bump: Some(-1.0), ..Default::default() }, "bump=-1"),
        (TexArgs { rough_map: Some("tex/oak_rough_1k.png".into()), bump: Some(1.0), ..Default::default() }, "bump_map="),
        (TexArgs { map: Some("missing.jpg".into()), ..Default::default() }, "map=\"missing.jpg\": cannot read"),
        (TexArgs { normal_map: Some("tex/oak_rough_1k.png".into()), ..Default::default() }, "bump_map="),
    ] {
        let e = texture::build(&args, part, false, &read, &list).unwrap_err();
        assert!(e.contains(want), "{args:?}: {e}");
    }
}
