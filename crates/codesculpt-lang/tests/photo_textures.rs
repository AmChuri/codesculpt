//! `mat(map=..., maps=..., bump=, tile=, project=)`: photo maps from scripts, their notes, the
//! one-argument texture set, and argument errors that say how to fix them.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

/// A 32 x 32 RGB (or grey) PNG with stored deflate blocks.
fn png(colour: bool, f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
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
    let n = 32u32;
    let mut raw = Vec::new();
    for y in 0..n {
        raw.push(0);
        for x in 0..n {
            let c = f(x, y);
            raw.extend_from_slice(if colour { &c[..] } else { &c[..1] });
        }
    }
    let mut z = vec![0x78, 0x01, 1];
    z.extend_from_slice(&(raw.len() as u16).to_le_bytes());
    z.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
    z.extend_from_slice(&raw);
    z.extend_from_slice(&[0; 4]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = n.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&n.to_be_bytes());
    ihdr.extend_from_slice(&[8, if colour { 2 } else { 0 }, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn scene_with_wood() -> Scene {
    let mut s = Scene::new();
    s.allow_fs_import = false;
    s.insert_asset("tex/wood_color.png", png(true, |x, y| [(100 + x * 4) as u8, (60 + y * 3) as u8, 40]));
    s.insert_asset("tex/wood_rough.png", png(false, |x, _| [(x * 8) as u8; 3]));
    s.insert_asset("tex/wood_ao.png", png(false, |_, _| [200; 3]));
    s
}

/// The observation text and its lines (notes print as `query:` lines).
fn run(s: &mut Scene, src: &str) -> Result<(String, Vec<String>), String> {
    eval_script(s, Dialect::Pipe, src).map(|o| {
        let lines = o.text.lines().map(str::to_string).collect();
        (o.text, lines)
    })
}

#[test]
fn map_alone_is_enough_and_says_what_it_chose() {
    let mut s = scene_with_wood();
    let (_, notes) = run(&mut s, "units(\"mm\")\nb = box(40, 20, 10) | mat(\"oak\", map=\"tex/wood_color.png\")").unwrap();
    let note = notes.iter().find(|n| n.contains("mat(\"oak\")")).expect("a note for the textured material");
    assert!(note.contains("map wood_color.png 32x32") && note.contains("tile=40 (auto: part size)"), "{note}");
    let part = s.get_part("b").unwrap();
    let m = &part.materials[0];
    let t = m.tex.as_ref().expect("photo maps");
    assert!(t.color.is_some() && t.rough.is_none() && t.bump.is_none() && t.bump_strength == 0.0);
    // the material's plain colour is the picture's mean (for 3MF, slicer slots, the viewer)
    assert!(m.color[0] > m.color[2] && (m.color[0] - 0.78).abs() > 0.05, "{:?}", m.color);
    // the texture rides along when the part moves on
    let (_, _) = run(&mut s, "b2 = box(40, 20, 10) | mat(\"oak\", map=\"tex/wood_color.png\") | move(100, 0, 0)").unwrap();
    let f1 = s.get_part("b").unwrap().materials[0].tex.as_ref().unwrap().frame;
    let f2 = s.get_part("b2").unwrap().materials[0].tex.as_ref().unwrap().frame;
    assert!((f2[0][3] - (f1[0][3] - 100.0)).abs() < 1e-9);
}

#[test]
fn maps_finds_a_set_from_one_argument() {
    let mut s = scene_with_wood();
    let (_, notes) = run(&mut s, "b = box(1, 1, 1) | mat(\"oak\", maps=\"tex/wood\", bump=0.5, tile=0.25)").unwrap();
    let note = notes.iter().find(|n| n.contains("mat(\"oak\")")).unwrap();
    assert!(note.contains("rough wood_rough.png") && note.contains("skipped wood_ao.png") && note.contains("tile=0.25"), "{note}");
    assert!(note.contains("bump=0.5 from map brightness"), "{note}");
    let t = s.get_part("b").unwrap().materials[0].tex.clone().unwrap();
    assert!(t.rough.is_some() && t.bump.is_some() && (t.tile - 0.25).abs() < 1e-12);
    // re-running the script (an animation frame) decodes nothing again
    let hits = codesculpt_core::texture::cache_hits();
    run(&mut s, "b = box(1, 1, 1) | mat(\"oak\", maps=\"tex/wood\", bump=0.5, tile=0.25)").unwrap();
    assert!(codesculpt_core::texture::cache_hits() >= hits + 2);
}

#[test]
fn uv_projection_uses_unwrapped_uvs() {
    let mut s = scene_with_wood();
    let e = run(&mut s, "b = sphere(1) | mat(\"oak\", map=\"tex/wood_color.png\", project=\"uv\")").unwrap_err();
    assert!(e.contains("unwrap()"), "{e}");
    run(&mut s, "b = sphere(1) | unwrap() | mat(\"oak\", map=\"tex/wood_color.png\", project=\"uv\")").unwrap();
    let t = s.get_part("b").unwrap().materials[0].tex.clone().unwrap();
    assert_eq!(t.project, codesculpt_core::texture::Projection::Uv);
    assert!((t.tile - 1.0).abs() < 1e-12);
}

#[test]
fn mat_argument_errors_say_how_to_fix_them() {
    let mut s = scene_with_wood();
    for (src, want) in [
        ("b = box(1,1,1) | mat(\"x\", tile=2)", "tile= needs a picture: add map="),
        ("b = box(1,1,1) | mat(\"x\", bump=1)", "bump= needs a picture"),
        ("b = box(1,1,1) | mat(\"x\", mapp=\"tex/wood_color.png\")", "did you mean 'map'"),
        ("b = box(1,1,1) | mat(\"x\", map=\"tex/nope.png\")", "map=\"tex/nope.png\""),
        ("b = box(1,1,1) | mat(\"x\", map=\"tex/wood_color.png\", project=\"sphere\")", "use \"box\""),
        ("b = box(1,1,1) | mat(\"x\", maps=\"tex/pine\")", "found: wood_ao.png"),
        ("b = box(1,1,1) | mat(\"x\", maps=\"tex/wood\", map=\"tex/wood_color.png\", tile=-1)", "tile=-1 must be > 0"),
    ] {
        let e = run(&mut s, src).unwrap_err();
        assert!(e.contains(want), "{src}: {e}");
    }
    // a set with no colour map lists what it found and what is missing
    s.insert_asset("tex/pine_roughness.png", png(false, |_, _| [90; 3]));
    let e = run(&mut s, "b = box(1,1,1) | mat(\"x\", maps=\"tex/pine\")").unwrap_err();
    assert!(e.contains("found rough pine_roughness.png") && e.contains("missing the colour map"), "{e}");
    // ...which color= can stand in for
    run(&mut s, "b = box(1,1,1) | mat(\"x\", maps=\"tex/pine\", color=(0.4, 0.3, 0.2))").unwrap();
}

#[test]
fn html_viewer_shows_the_maps_mean_colour() {
    let mut s = scene_with_wood();
    run(&mut s, "b = box(40, 20, 10) | mat(\"oak\", map=\"tex/wood_color.png\")").unwrap();
    let json = |glb: &[u8]| {
        let n = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
        String::from_utf8(glb[20..20 + n].to_vec()).unwrap()
    };
    let full = json(&s.export_scene_glb_bytes(true).unwrap());
    assert!(full.contains("\"baseColorTexture\"") && full.contains("\"images\""), "{full}");
    // the viewer GLB has no pictures: the material carries the picture's mean colour instead
    let viewer = json(&s.export_viewer_glb_bytes().unwrap());
    assert!(!viewer.contains("\"images\"") && !viewer.contains("TEXCOORD_0"), "{viewer}");
    let factor = |j: &str| j.split("\"baseColorFactor\":").nth(1).and_then(|r| r.split(']').next()).map(str::to_string);
    assert!(factor(&viewer).is_some() && factor(&viewer) != factor(&full), "{viewer}");
    // the stored part keeps its maps
    assert!(s.get_part("b").unwrap().materials[0].tex.is_some());
}
