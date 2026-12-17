//! The same script exports the same bytes in every process. `std` HashMaps get a fresh random seed
//! per process, so a mesh op that numbers vertices or walks loops in map order passes an in-process
//! double export yet changes OBJ / STEP / 3MF bytes from run to run. Hence two separate CLI runs.
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

// `displace()` numbered its split midpoints in map order (knob / pen-cup examples); `repair()` filled
// holes in map order, starting each loop at a map-chosen vertex. A part of each, as one scene.
const SCRIPT: &str = "units(\"mm\")
knob = cyl(8, 6, segs=24, z0=0) | displace(\"knurl\", depth=0.4, repeat=(12, 2), edge=1.5) | cut(box(2, 2, 10))
n = 24
ring = [(10 * cos(2 * pi * i / n), 10 * sin(2 * pi * i / n), 0) for i in range(n)]
pts = ring + [(x, y, 8) for (x, y, z) in ring]
tube = polyhedron(pts, [[i, (i + 1) % n, n + (i + 1) % n, n + i] for i in range(n)]) | repair() | move(30, 0, 0)
";

const OUTS: [&str; 4] = ["m.step", "m.obj", "m.3mf", "m.stl"];

fn export_once(dir: &Path) {
    let mut args: Vec<String> = vec!["eval".into(), "--strict".into(), "--scene".into()];
    for name in OUTS {
        args.push("--out".into());
        args.push(dir.join(name).to_string_lossy().into_owned());
    }
    args.push("-".into());
    let mut child = Command::new(env!("CARGO_BIN_EXE_codesculpt"))
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt binary");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(SCRIPT.as_bytes())
        .expect("write the script to codesculpt");
    let out = child.wait_with_output().expect("wait for codesculpt process");
    assert!(out.status.success(), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("filled 2 holes"), "repair() must fill the tube's two open ends: {stdout}");
}

#[test]
fn exports_are_byte_identical_across_processes() {
    let root = std::env::temp_dir().join(format!("codesculpt_export_determinism_{}", std::process::id()));
    let runs: Vec<_> = (0..2).map(|r| root.join(format!("run{r}"))).collect();
    for dir in &runs {
        std::fs::create_dir_all(dir).unwrap();
        export_once(dir);
    }
    for name in OUTS {
        let a = std::fs::read(runs[0].join(name)).unwrap();
        let b = std::fs::read(runs[1].join(name)).unwrap();
        assert!(a.len() > 1000, "{name}: export looks empty ({} bytes)", a.len());
        assert!(a == b, "{name}: two processes exported different bytes ({} vs {} bytes)", a.len(), b.len());
    }
    let _ = std::fs::remove_dir_all(&root);
}
