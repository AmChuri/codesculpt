//! The interchange formats (`.ply`, `.off`, `.amf`, `.x3d`, `.dae`, `.usda`, `.usdz`), `.gltf`
//! import and `codesculpt convert`, end to end through the native CLI. Each written file is read
//! back (with CodeSculpt's own readers, or with the small parsers below) and its triangles,
//! volume, units and colours are compared with the script.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_codesculpt")).args(args).output().expect("run codesculpt")
}

fn ok(args: &[&str]) -> String {
    let out = run(args);
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).expect("test input")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codesculpt-convert-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("test input");
    dir
}

fn s(p: &Path) -> &str {
    p.to_str().expect("test input")
}

/// Two coloured parts in one group, apart: a red 40 x 30 x 8 box (9600 mm³) and a blue 20 x 20 x 10
/// box (4000 mm³).
const SCENE: &str = "units(\"mm\")\n\
base = box(40, 30, 8) | mat(\"red\", color=(0.9, 0.1, 0.1))\n\
lid = box(20, 20, 10, at=(60, 0, 0)) | mat(\"blue\", color=(0.1, 0.2, 0.9))\n\
group(\"kit\", [\"base\", \"lid\"])\n";

type Tri = [[f64; 3]; 3];

fn volume(tris: &[Tri]) -> f64 {
    tris.iter()
        .map(|[a, b, c]| {
            let cross = [b[1] * c[2] - b[2] * c[1], b[2] * c[0] - b[0] * c[2], b[0] * c[1] - b[1] * c[0]];
            (a[0] * cross[0] + a[1] * cross[1] + a[2] * cross[2]) / 6.0
        })
        .sum()
}

fn numbers(text: &str) -> Vec<f64> {
    text.split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '[' | ']'))
        .filter(|t| !t.is_empty())
        .map(|t| t.parse::<f64>().unwrap_or_else(|_| panic!("number '{t}'")))
        .collect()
}

/// Every `<tag>..</tag>` text in `xml`.
fn texts<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    xml.split(open.as_str()).skip(1).map(|rest| rest.split(close.as_str()).next().expect("test input")).collect()
}

/// The value of attribute `name` in the element text `el`.
fn attr<'a>(el: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let i = el.find(&key)? + key.len();
    Some(&el[i..i + el[i..].find('"')?])
}

/// Per object: the triangles of an AMF file (in its unit).
fn amf_objects(xml: &str) -> Vec<Vec<Tri>> {
    xml.split("<object ")
        .skip(1)
        .map(|obj| {
            let verts: Vec<[f64; 3]> = texts(obj, "coordinates")
                .iter()
                .map(|c| {
                    let n = |t| texts(c, t)[0].parse::<f64>().expect("test input");
                    [n("x"), n("y"), n("z")]
                })
                .collect();
            texts(obj, "triangle")
                .iter()
                .map(|t| {
                    let i = |k| verts[texts(t, k)[0].parse::<usize>().expect("test input")];
                    [i("v1"), i("v2"), i("v3")]
                })
                .collect()
        })
        .collect()
}

/// Per `Transform`: the triangles of an X3D file (its `Coordinate` and the `USE`s of it).
fn x3d_objects(xml: &str) -> Vec<Vec<Tri>> {
    xml.split("<Transform ")
        .skip(1)
        .map(|part| {
            let coord = part.split("<Coordinate ").nth(1).expect("test input");
            let pts = numbers(attr(coord, "point").expect("test input"));
            let v = |i: usize| [pts[3 * i], pts[3 * i + 1], pts[3 * i + 2]];
            let mut tris = Vec::new();
            for shape in part.split("<IndexedFaceSet ").skip(1) {
                let idx: Vec<i64> = attr(shape, "coordIndex").expect("test input").split_whitespace().map(|t| t.parse().expect("test input")).collect();
                for f in idx.split(|i| *i == -1).filter(|f| !f.is_empty()) {
                    assert_eq!(f.len(), 3, "triangles only");
                    tris.push([v(f[0] as usize), v(f[1] as usize), v(f[2] as usize)]);
                }
            }
            tris
        })
        .collect()
}

/// Per `<geometry>`: the triangles of a Collada file (positions are its first float array; each
/// `<triangles>` `p` interleaves VERTEX and NORMAL indices).
fn dae_objects(xml: &str) -> Vec<Vec<Tri>> {
    xml.split("<geometry ")
        .skip(1)
        .map(|geo| {
            let arr = geo.split("<float_array ").nth(1).expect("test input");
            let pts = numbers(&arr[arr.find('>').expect("test input") + 1..arr.find("</float_array>").expect("test input")]);
            let v = |i: usize| [pts[3 * i], pts[3 * i + 1], pts[3 * i + 2]];
            let mut tris = Vec::new();
            for block in geo.split("<triangles ").skip(1) {
                let stride = block.split("</triangles>").next().expect("test input").matches("<input ").count();
                let p: Vec<usize> = texts(block, "p")[0].split_whitespace().map(|t| t.parse().expect("test input")).collect();
                let count: usize = attr(block, "count").expect("test input").parse().expect("test input");
                assert_eq!(p.len(), count * 3 * stride);
                for t in p.chunks(3 * stride) {
                    tris.push([v(t[0]), v(t[stride]), v(t[2 * stride])]);
                }
            }
            tris
        })
        .collect()
}

/// The `[...]` value after `key` in USDA text.
fn usd_array<'a>(text: &'a str, key: &str) -> &'a str {
    let i = text.find(key).unwrap_or_else(|| panic!("{key}"));
    let rest = &text[i + text[i..].find('=').expect("test input")..];
    &rest[rest.find('[').expect("test input")..=rest.find(']').expect("test input")]
}

/// Per `def Mesh`: the triangles of a USDA stage.
fn usda_objects(text: &str) -> Vec<Vec<Tri>> {
    text.split("def Mesh ")
        .skip(1)
        .map(|mesh| {
            let counts = numbers(usd_array(mesh, "int[] faceVertexCounts"));
            assert!(counts.iter().all(|c| *c == 3.0));
            let idx = numbers(usd_array(mesh, "int[] faceVertexIndices"));
            let pts = numbers(usd_array(mesh, "point3f[] points"));
            let v = |i: f64| {
                let i = i as usize;
                [pts[3 * i], pts[3 * i + 1], pts[3 * i + 2]]
            };
            idx.chunks(3).map(|t| [v(t[0]), v(t[1]), v(t[2])]).collect()
        })
        .collect()
}

fn assert_parts(what: &str, parts: &[Vec<Tri>], scale: f64) {
    assert_eq!(parts.len(), 2, "{what}: parts");
    assert_eq!((parts[0].len(), parts[1].len()), (12, 12), "{what}: triangles");
    let vols: Vec<f64> = parts.iter().map(|t| volume(t) / scale.powi(3)).collect();
    assert!((vols[0] - 9600.0).abs() < 1e-3 && (vols[1] - 4000.0).abs() < 1e-3, "{what}: volumes {vols:?}");
}

/// The files of a stored (uncompressed) zip: name, data offset, data.
fn zip_entries(zip: &[u8]) -> Vec<(String, usize, Vec<u8>)> {
    let u16_at = |i: usize| u16::from_le_bytes([zip[i], zip[i + 1]]) as usize;
    let u32_at = |i: usize| u32::from_le_bytes(zip[i..i + 4].try_into().expect("test input")) as usize;
    let mut out = Vec::new();
    let mut i = 0;
    while u32_at(i) == 0x0403_4b50 {
        assert_eq!(u16_at(i + 8), 0, "stored, not compressed");
        let size = u32_at(i + 18);
        let (name_len, extra_len) = (u16_at(i + 26), u16_at(i + 28));
        let name = String::from_utf8(zip[i + 30..i + 30 + name_len].to_vec()).expect("test input");
        let data = i + 30 + name_len + extra_len;
        out.push((name, data, zip[data..data + size].to_vec()));
        i = data + size;
    }
    out
}

#[test]
fn scene_exports_keep_parts_volumes_units_and_colours() {
    let dir = temp_dir("scene");
    let script = dir.join("kit.sculpt");
    std::fs::write(&script, SCENE).unwrap();
    let names = ["kit.amf", "kit.x3d", "kit.dae", "kit.usda", "kit.usdz", "kit.ply", "kit.off"];
    let mut args = vec!["eval", "--scene"];
    let outs: Vec<String> = names.iter().map(|n| s(&dir.join(n)).to_string()).collect();
    for o in &outs {
        args.extend(["--out", o.as_str()]);
    }
    args.push(s(&script));
    ok(&args);
    let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap();

    // AMF: millimetres, one material per colour
    let amf = read("kit.amf");
    assert!(amf.contains("<amf unit=\"millimeter\""), "{amf}");
    assert!(amf.contains("<metadata type=\"name\">red</metadata>\n<color><r>0.9</r><g>0.1</g><b>0.1</b><a>1</a></color>"), "{amf}");
    assert!(amf.contains("<volume materialid=\"2\">"), "{amf}");
    assert_parts("amf", &amf_objects(&amf), 1.0);

    // X3D: metres, Y-up (the turn keeps volumes), the group as a Group node
    let x3d = read("kit.x3d");
    assert!(x3d.contains("<Group DEF=\"kit\">") && x3d.contains("diffuseColor=\"0.9 0.1 0.1\""), "{x3d}");
    assert_parts("x3d", &x3d_objects(&x3d), 1e-3);

    // Collada: model units declared, Z-up
    let dae = read("kit.dae");
    assert!(dae.contains("<unit name=\"millimeter\" meter=\"0.001\"/>") && dae.contains("<up_axis>Z_UP</up_axis>"), "{dae}");
    assert!(dae.contains("<COLLADA xmlns=\"http://www.collada.org/2005/11/COLLADASchema\" version=\"1.4.1\">"), "{dae}");
    assert_parts("dae", &dae_objects(&dae), 1.0);

    // USD: model units as metersPerUnit, Y-up, the group as an Xform
    let usda = read("kit.usda");
    assert!(usda.starts_with("#usda 1.0\n"), "{usda}");
    assert!(usda.contains("metersPerUnit = 0.001") && usda.contains("upAxis = \"Y\""), "{usda}");
    assert!(usda.contains("def Xform \"kit\"") && usda.contains("def Material \"blue\""), "{usda}");
    assert_parts("usda", &usda_objects(&usda), 1.0);

    // USDZ: the same stage, first and stored, every file 64-byte aligned
    let usdz = std::fs::read(dir.join("kit.usdz")).unwrap();
    let entries = zip_entries(&usdz);
    assert_eq!(entries[0].0, "scene.usda");
    assert!(entries.iter().all(|(_, off, _)| off % 64 == 0), "alignment");
    assert_eq!(String::from_utf8(entries[0].2.clone()).unwrap(), usda);

    // PLY and OFF merge the parts; read back with CodeSculpt's own readers
    for f in ["kit.ply", "kit.off"] {
        let rep: serde_json::Value = serde_json::from_str(&ok(&["inspect", "--json", "--unit", "mm", s(&dir.join(f))])).unwrap();
        let inv = &rep["invariants"];
        assert_eq!((inv["faces"].as_u64(), inv["watertight"].as_bool()), (Some(24), Some(true)), "{f}: {inv}");
        assert!((inv["volume"].as_f64().unwrap() - 13600.0).abs() < 1e-6, "{f}: {inv}");
    }
    let ply = std::fs::read(dir.join("kit.ply")).unwrap();
    let head = String::from_utf8_lossy(&ply[..ply.windows(10).position(|w| w == b"end_header").unwrap()]).to_string();
    assert!(head.starts_with("ply\nformat binary_little_endian 1.0\n") && head.contains("property uchar red"), "{head}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn convert_scales_units_keeps_parts_and_writes_every_format() {
    let dir = temp_dir("units");
    let script = dir.join("kit.sculpt");
    std::fs::write(&script, SCENE).unwrap();
    let (stl, glb) = (dir.join("kit.stl"), dir.join("kit.glb"));
    ok(&["eval", "--scene", "--out", s(&stl), "--out", s(&glb), s(&script)]);

    // an inch STL to millimetres: x25.4
    let off = dir.join("kit_mm.off");
    let text = ok(&["convert", s(&stl), s(&off), "--from", "in", "--to", "mm"]);
    assert!(text.starts_with(&format!("OK convert '{}' -> '{}' (in -> mm, 1 part)", s(&stl), s(&off))), "{text}");
    let rep: serde_json::Value = serde_json::from_str(&ok(&["inspect", "--json", "--unit", "mm", s(&off)])).unwrap();
    let vol = rep["invariants"]["volume"].as_f64().unwrap();
    assert!((vol / 13600.0 - 25.4f64.powi(3)).abs() < 1e-6, "{vol}");

    // a GLB keeps its own size: metres out, the scene's group and parts kept
    let usda = dir.join("kit_m.usda");
    let text = ok(&["convert", s(&glb), s(&usda), "--to", "m", "--scene"]);
    assert!(text.contains("(m, 2 parts)"), "{text}");
    let stage = std::fs::read_to_string(&usda).unwrap();
    assert!(stage.contains("metersPerUnit = 1\n") && stage.contains("def Xform \"kit\""), "{stage}");
    let mut parts = usda_objects(&stage);
    parts.sort_by_key(|t| (volume(t) * 1e9) as i64);
    parts.reverse();
    assert_parts("converted usda", &parts, 1e-3);

    // --from on a file that carries its unit is said, not applied
    let ply = dir.join("kit.ply");
    let text = ok(&["convert", s(&glb), s(&ply), "--from", "in", "--to", "mm"]);
    assert!(text.contains("NOTE: --from in is for files without a unit"), "{text}");
    let rep: serde_json::Value = serde_json::from_str(&ok(&["inspect", "--json", "--unit", "mm", s(&ply)])).unwrap();
    assert!((rep["invariants"]["volume"].as_f64().unwrap() - 13600.0).abs() < 1e-3, "{rep}");

    // every output format converts
    for ext in ["glb", "obj", "stl", "3mf", "bambu.3mf", "step", "amf", "x3d", "dae", "usdz", "html"] {
        let out = dir.join(format!("all.{ext}"));
        ok(&["convert", s(&stl), s(&out), "--scene"]);
        assert!(std::fs::metadata(&out).unwrap().len() > 100, "{ext}");
    }
    // and the .3mf reads back at its size
    let back = dir.join("back.off");
    ok(&["convert", s(&dir.join("all.3mf")), s(&back), "--scene"]);
    let rep: serde_json::Value = serde_json::from_str(&ok(&["inspect", "--json", "--unit", "mm", s(&back)])).unwrap();
    assert!((rep["invariants"]["volume"].as_f64().unwrap() - 13600.0).abs() < 1e-3, "{rep}");

    // usage errors exit 2
    for args in [vec!["convert", s(&stl)], vec!["convert", s(&stl), "x.png"], vec!["convert", s(&stl), "x"], vec!["convert", s(&stl), "y.ply", "--from", "yd"], vec!["convert", s(&stl), "y.ply", "--bogus"]] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("Usage: codesculpt convert IN."), "{args:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn convert_never_overwrites_without_force_or_a_foreign_3mf() {
    let dir = temp_dir("overwrite");
    let stl = dir.join("cube.stl");
    std::fs::write(dir.join("cube.sculpt"), "units(\"mm\")\nc = box(10, 10, 10)\n").unwrap();
    ok(&["eval", "--out", s(&stl), s(&dir.join("cube.sculpt"))]);

    // any existing file: kept unless --force
    let ply = dir.join("cube.ply");
    std::fs::write(&ply, b"keep me").unwrap();
    let out = run(&["convert", s(&stl), s(&ply)]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("exists; pass --force to replace it"));
    assert_eq!(std::fs::read(&ply).unwrap(), b"keep me");
    ok(&["convert", s(&stl), s(&ply), "--force"]);
    assert!(std::fs::read(&ply).unwrap().starts_with(b"ply\n"));

    // a .3mf CodeSculpt wrote: replaced with --force only
    let own = dir.join("own.3mf");
    ok(&["convert", s(&stl), s(&own)]);
    assert_eq!(run(&["convert", s(&stl), s(&own)]).status.code(), Some(1));
    ok(&["convert", s(&stl), s(&own), "-f"]);

    // a .3mf that is not ours, or that a slicer saved: never, even with --force
    let ours = std::fs::read(&own).unwrap();
    let foreign = dir.join("foreign.3mf");
    let marker = b"<metadata name=\"Application\">CodeSculpt</metadata>";
    let i = ours.windows(marker.len()).position(|w| w == marker).expect("our marker");
    let mut theirs = ours.clone();
    theirs[i..i + marker.len()].copy_from_slice(b"<metadata name=\"Application\">OtherSlicr</metadata>");
    std::fs::write(&foreign, &theirs).unwrap();
    let sliced = dir.join("sliced.3mf");
    let mut with_settings = ours;
    with_settings.extend_from_slice(b"Metadata/project_settings.config");
    std::fs::write(&sliced, &with_settings).unwrap();
    for (path, bytes, why) in [(&foreign, &theirs, "was not written by CodeSculpt"), (&sliced, &with_settings, "was saved by a slicer")] {
        let out = Command::new(env!("CARGO_BIN_EXE_codesculpt"))
            .args(["convert", s(&stl), s(path), "--force"])
            .env_remove("CODESCULPT_OVERWRITE_SLICER_3MF")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{}", s(path));
        assert!(String::from_utf8_lossy(&out.stderr).contains(why), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(&std::fs::read(path).unwrap(), bytes, "{} untouched", s(path));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// A 10 mm cube (0.01 m) as glTF JSON whose buffer `uri` is given, and its buffer bytes.
fn cube_gltf(uri: &str) -> (String, Vec<u8>) {
    let mut bin = Vec::new();
    for i in 0..8u32 {
        for axis in 0..3 {
            let on = (i >> axis) & 1 == 1;
            bin.extend_from_slice(&(if on { 0.01f32 } else { 0.0 }).to_le_bytes());
        }
    }
    // outward triangles of the cube (vertex bit 0 = x, 1 = y, 2 = z), in glTF Y-up
    let quads: [[u16; 4]; 6] = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    for q in quads {
        for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            for i in t {
                bin.extend_from_slice(&i.to_le_bytes());
            }
        }
    }
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"cube"}}],
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
"buffers":[{{"byteLength":{},"uri":"{uri}"}}],
"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":96}},{{"buffer":0,"byteOffset":96,"byteLength":72}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[0,0,0],"max":[0.01,0.01,0.01]}},
{{"bufferView":1,"componentType":5123,"count":36,"type":"SCALAR"}}]}}"#,
        bin.len()
    );
    (json, bin)
}

#[test]
fn gltf_reads_buffers_next_to_it_or_inline_and_nothing_outside() {
    let dir = temp_dir("gltf");
    std::fs::create_dir_all(dir.join("model/bin")).unwrap();
    let (json, bin) = cube_gltf("bin/cube%20data.bin");
    std::fs::write(dir.join("model/cube.gltf"), json).unwrap();
    std::fs::write(dir.join("model/bin/cube data.bin"), &bin).unwrap();
    let check = |path: &Path| {
        let rep: serde_json::Value = serde_json::from_str(&ok(&["inspect", "--json", "--unit", "mm", s(path)])).unwrap();
        let inv = &rep["invariants"];
        assert_eq!((inv["faces"].as_u64(), inv["watertight"].as_bool()), (Some(12), Some(true)), "{inv}");
        assert!((inv["volume"].as_f64().unwrap() - 1000.0).abs() < 1e-3, "{inv}");
    };
    check(&dir.join("model/cube.gltf"));

    // a data: URI
    let b64 = {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in bin.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for k in 0..4 {
                out.push(if k <= c.len() { A[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
            }
        }
        out
    };
    let (inline, _) = cube_gltf(&format!("data:application/octet-stream;base64,{b64}"));
    std::fs::write(dir.join("inline.gltf"), inline).unwrap();
    check(&dir.join("inline.gltf"));

    // convert reads it too, and load() in a script
    let out = dir.join("cube.amf");
    ok(&["convert", s(&dir.join("model/cube.gltf")), s(&out)]);
    std::fs::write(dir.join("load.sculpt"), "units(\"mm\")\nc = load(\"model/cube.gltf\")\n").unwrap();
    assert!(ok(&["eval", s(&dir.join("load.sculpt"))]).contains("vol=1000.000"));

    // buffers outside the .gltf's folder, absolute or remote: refused before any read
    std::fs::write(dir.join("secret.bin"), &bin).unwrap();
    for (uri, why) in [("../secret.bin", "leaves the .gltf's folder"), ("/etc/hosts", "absolute"), ("https://example.com/x.bin", "scheme")] {
        let (json, _) = cube_gltf(uri);
        let path = dir.join("model/bad.gltf");
        std::fs::write(&path, json).unwrap();
        let out = run(&["inspect", s(&path)]);
        assert_eq!(out.status.code(), Some(1), "{uri}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(why), "{uri}: {err}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn usdz_carries_photo_textures_with_ar_quick_look_values() {
    let dir = temp_dir("usdz-tex");
    let materials = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/materials");
    for f in ["wood_color.png", "wood_rough.png", "wood_bump.png"] {
        std::fs::copy(materials.join(f), dir.join(f)).unwrap();
    }
    let script = dir.join("tex.sculpt");
    std::fs::write(&script, "units(\"mm\")\nwood = box(40, 30, 8) | mat(\"oak\", maps=\"wood\")\n").unwrap();
    let usdz = dir.join("tex.usdz");
    ok(&["eval", "--out", s(&usdz), s(&script)]);
    let entries = zip_entries(&std::fs::read(&usdz).unwrap());
    let names: Vec<&str> = entries.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(names[0], "scene.usda");
    assert!(names.len() >= 3 && names[1..].iter().all(|n| n.starts_with("textures/") && n.ends_with(".png")), "{names:?}");
    assert!(entries.iter().all(|(_, off, _)| off % 64 == 0), "alignment");
    let stage = String::from_utf8(entries[0].2.clone()).unwrap();
    assert!(stage.contains("primvars:st") && stage.contains("def Shader \"ColorMap\""), "{stage}");
    // a normal map unpacks 0..1 to -1..1 (usdchecker --arkit requires exactly these)
    let normal = stage.split("def Shader \"NormalMap\"").nth(1).expect("normal map");
    assert!(normal.contains("float4 inputs:scale = (2, 2, 2, 1)") && normal.contains("float4 inputs:bias = (-1, -1, -1, 0)"), "{normal}");
    // the plain .usda has no texture files to point at
    let usda = dir.join("tex.usda");
    ok(&["eval", "--out", s(&usda), s(&script)]);
    assert!(!std::fs::read_to_string(&usda).unwrap().contains("textures/"));
    std::fs::remove_dir_all(dir).unwrap();
}
