//! Every exported file that names its generator carries the current package version
//! (`codesculpt_core::VERSION`), never a stale hand-written one, and the 3MF `Application` value
//! the overwrite guard looks for stays `CodeSculpt`.

use codesculpt_core::export::export_mesh_bytes_with_unit;
use codesculpt_core::export_opts::{write_glb_bytes_opts, GlbOptions};
use codesculpt_core::math::Vec3;
use codesculpt_core::primitives::make_box;
use codesculpt_core::{Scene, Unit, GENERATOR, VERSION};

/// The JSON chunk of a `.glb`.
fn glb_json(glb: &[u8]) -> serde_json::Value {
    assert_eq!(&glb[0..4], b"glTF", "GLB magic");
    let len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    assert_eq!(&glb[16..20], b"JSON", "first chunk is JSON");
    serde_json::from_slice(&glb[20..20 + len]).expect("GLB JSON chunk")
}

fn base64_decode(s: &str) -> Vec<u8> {
    let val = |c: u8| -> u32 {
        match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("not base64: {c}"),
        }
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in s.as_bytes().chunks(4) {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        let n = chunk.iter().take(4 - pad).fold(0u32, |acc, &c| (acc << 6) | val(c)) << (6 * pad);
        out.extend_from_slice(&n.to_be_bytes()[1..4 - pad]);
    }
    out
}

/// The `.glb` files a viewer page embeds as base64.
fn html_glbs(html: &str) -> Vec<Vec<u8>> {
    html.split("\"glb\":\"").skip(1).map(|rest| base64_decode(&rest[..rest.find('"').expect("glb end")])).collect()
}

/// Every `codesculpt-core <version>` / `CodeSculpt v<version>` in the text names this version.
fn assert_no_stale_version(what: &str, text: &str) {
    let low = text.to_ascii_lowercase();
    for needle in ["codesculpt-core ", "codesculpt v"] {
        for (at, _) in low.match_indices(needle) {
            let tail = &text[at + needle.len()..];
            if tail.starts_with(|c: char| c.is_ascii_digit()) {
                assert!(tail.starts_with(VERSION), "{what}: stale version after {needle:?}: {:?}", &tail[..tail.len().min(12)]);
            }
        }
    }
}

const GUARD_MARKER: &str = "<metadata name=\"Application\">CodeSculpt</metadata>";

#[test]
fn exports_name_the_current_package_version() {
    assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
    assert_eq!(GENERATOR, format!("codesculpt-core {VERSION}"));
    let mut part = make_box(10.0, 8.0, 6.0, 1);
    part.translate(Vec3::new(0.0, 0.0, 3.0));
    let mut scene = Scene::new();
    scene.add_box("a", 10.0, 10.0, 10.0, Vec3::ZERO).expect("box a");
    scene.add_box("b", 6.0, 6.0, 6.0, Vec3::new(20.0, 0.0, 0.0)).expect("box b");
    let one = |ext: &str| export_mesh_bytes_with_unit(&part, ext, Unit::Millimeter).unwrap_or_else(|e| panic!("{ext}: {e}"));
    let all = |ext: &str| scene.export_scene_bytes(ext).unwrap_or_else(|e| panic!("scene {ext}: {e:?}"));
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();

    // OBJ: comment header
    for (what, obj) in [("obj", one("obj")), ("scene obj", all("obj"))] {
        let obj = text(&obj);
        assert!(obj.starts_with(&format!("# Exported by {GENERATOR}")), "{what} header: {:?}", obj.lines().next());
        assert_no_stale_version(what, &obj);
    }
    // binary STL: the 80-byte header (must not start with "solid", which marks ASCII STL)
    for (what, stl) in [("stl", one("stl")), ("scene stl", all("stl"))] {
        let header = text(&stl[..80]);
        assert!(header.starts_with(&format!("{GENERATOR} binary STL")), "{what} header {header:?}");
        assert!(!header.starts_with("solid"));
        assert_no_stale_version(what, &header);
    }
    // glTF: asset.generator (and asset.extras.codesculpt_version where provenance is added)
    let opts_glb = write_glb_bytes_opts(&part, &GlbOptions::new(true, Unit::Millimeter)).expect("glb opts");
    for (what, glb) in [("glb", one("glb")), ("glb opts", opts_glb), ("scene glb", all("glb"))] {
        let json = glb_json(&glb);
        assert_eq!(json["asset"]["generator"].as_str(), Some(GENERATOR), "{what} generator");
        if let Some(v) = json["asset"]["extras"].get("codesculpt_version") {
            assert_eq!(v.as_str(), Some(VERSION), "{what} codesculpt_version");
        }
        assert_no_stale_version(what, &json.to_string());
    }
    assert_eq!(glb_json(&all("glb"))["asset"]["extras"]["codesculpt_version"].as_str(), Some(VERSION), "scene glb provenance");
    // HTML viewer: the embedded models' glTF generator
    for (what, html) in [("html", one("html")), ("scene html", all("html"))] {
        let html = text(&html);
        let glbs = html_glbs(&html);
        assert!(!glbs.is_empty(), "{what}: no embedded model");
        for glb in glbs {
            assert_eq!(glb_json(&glb)["asset"]["generator"].as_str(), Some(GENERATOR), "{what} embedded generator");
        }
        assert_no_stale_version(what, &html);
    }
    // STEP: FILE_NAME header
    for (what, step) in [("step", one("step")), ("scene step", all("step"))] {
        let step = text(&step);
        let file_name = step.lines().find(|l| l.starts_with("FILE_NAME(")).expect("FILE_NAME");
        assert!(file_name.contains(&format!("'{GENERATOR}'")), "{what}: {file_name}");
        assert_no_stale_version(what, &step);
    }
    // SVG blueprint: title block
    let svg = text(&all("svg"));
    assert!(svg.contains(&format!("CODESCULPT v{VERSION} CAD")), "svg title block");
    assert_no_stale_version("svg", &svg);
    // 3MF and .bambu.3mf: Application stays exactly what the overwrite guard matches on
    let bambu = scene.export_bambu_3mf_bytes(true, None).expect("bambu 3mf");
    for (what, tmf) in [("3mf", one("3mf")), ("scene 3mf", all("3mf")), ("bambu 3mf", bambu)] {
        let tmf = text(&tmf);
        assert!(tmf.contains(GUARD_MARKER), "{what}: overwrite-guard marker");
        assert_no_stale_version(what, &tmf);
    }
}

/// Source check: no file under `crates/*/src` spells a CodeSculpt version by hand
/// (`"codesculpt-core 0.4"`, `"CodeSculpt v1.2"`); they use `VERSION` / `GENERATOR` /
/// `env!("CARGO_PKG_VERSION")`. The GLB importer's legacy `0.2` / `0.4` check is the one exception.
#[test]
fn no_hardcoded_version_strings_in_sources() {
    fn hardcoded(line: &str) -> bool {
        let low = line.to_ascii_lowercase();
        low.match_indices("codesculpt").any(|(at, n)| {
            let rest = low[at + n.len()..].trim_start_matches(|c: char| c.is_ascii_lowercase() || c == '-' || c == '_');
            let rest = rest.trim_start_matches(' ');
            let rest = rest.strip_prefix('v').unwrap_or(rest);
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            digits > 0 && rest[digits..].starts_with('.') && rest[digits + 1..].starts_with(|c: char| c.is_ascii_digit())
        })
    }
    assert!(hardcoded(r##"writeln!(out, "# Exported by codesculpt-core 0.4")"##));
    assert!(hardcoded(r#"<text>CODESCULPT v1.2 CAD</text>"#));
    assert!(!hardcoded(r##"writeln!(out, "# Exported by {}", crate::GENERATOR)"##));
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut stack = vec![crates];
    let mut found = Vec::new();
    let mut scanned = 0;
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read_dir").flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                // sources only: skip build output, tests and fixtures
                if !matches!(name.as_str(), "target" | "tests" | "pkg" | "node_modules" | "fixtures") {
                    stack.push(p);
                }
                continue;
            }
            let in_src = p.components().any(|c| c.as_os_str() == "src");
            if !in_src || !matches!(p.extension().and_then(|e| e.to_str()), Some("rs" | "html" | "py" | "js")) {
                continue;
            }
            scanned += 1;
            let Ok(src) = std::fs::read_to_string(&p) else { continue };
            for (i, line) in src.lines().enumerate() {
                let t = line.trim_start();
                let comment = t.starts_with("//") || t.starts_with('#') || t.starts_with('*');
                let legacy_glb_check = name == "import.rs" && t.contains("starts_with(\"codesculpt-core 0.");
                if hardcoded(line) && !comment && !legacy_glb_check {
                    found.push(format!("{}:{}: {}", p.display(), i + 1, t));
                }
            }
        }
    }
    assert!(scanned > 50, "scanned only {scanned} source files");
    assert!(found.is_empty(), "hard-coded version strings:\n{}", found.join("\n"));
}
