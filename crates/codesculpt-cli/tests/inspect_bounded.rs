//! `codesculpt inspect` stays fast on huge meshes: above the feature face limit the plane and
//! cylinder search is skipped with a note, and `--full` runs it anyway.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A `.3mf` of a flat `n` x `n` grid (2 n^2 triangles; `.stl` stops at 200000).
fn grid_3mf(path: &Path, n: usize) {
    let mut m = codesculpt_core::PolyMesh::new();
    for i in 0..=n {
        for j in 0..=n {
            m.add_vert(codesculpt_core::math::Vec3::new(i as f64, j as f64, 0.0));
        }
    }
    let at = |i: usize, j: usize| i * (n + 1) + j;
    for i in 0..n {
        for j in 0..n {
            m.add_face(vec![at(i, j), at(i + 1, j), at(i + 1, j + 1)], 0, None);
            m.add_face(vec![at(i, j), at(i + 1, j + 1), at(i, j + 1)], 0, None);
        }
    }
    let bytes = codesculpt_core::export::write_3mf_bytes_with_unit(&m, codesculpt_core::Unit::Millimeter).expect("3mf");
    std::fs::write(path, bytes).expect("write 3mf");
}

fn inspect(args: &[&str], file: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_codesculpt")).arg("inspect").args(args).arg(file).output().expect("run codesculpt inspect")
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("codesculpt-inspect-bounded-{}-{name}", std::process::id()))
}

#[test]
fn inspect_skips_shape_search_above_the_face_limit() {
    // 2 * 400^2 = 320000 triangles, over the 300000 limit
    let big = tmp("big.3mf");
    grid_3mf(&big, 400);
    let o = inspect(&["--unit", "mm"], &big);
    let text = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(o.status.success(), "{text}{}", String::from_utf8_lossy(&o.stderr));
    assert!(text.contains("F=320000"), "{text}");
    assert!(text.contains("NOTE: planes and cylinders not searched: 320000 faces is over the 300000 face limit (--full to search them)"), "{text}");
    assert!(!text.contains("planes("), "{text}");

    let o = inspect(&["--unit", "mm", "--json"], &big);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("json");
    assert!(v["features"]["skipped"].as_str().is_some_and(|s| s.contains("--full")), "{v}");
    assert_eq!(v["features"]["planes"].as_array().map(Vec::len), Some(0));
    std::fs::remove_file(&big).ok();

    // under the limit nothing is skipped, and --full is accepted
    let small = tmp("small.3mf");
    grid_3mf(&small, 10);
    for args in [&["--unit", "mm"][..], &["--unit", "mm", "--full"][..]] {
        let o = inspect(args, &small);
        let text = String::from_utf8_lossy(&o.stdout).to_string();
        assert!(o.status.success(), "{args:?}: {text}{}", String::from_utf8_lossy(&o.stderr));
        assert!(!text.contains("NOTE: planes") && text.contains("planes(1)"), "{args:?}: {text}");
    }
    std::fs::remove_file(&small).ok();
}
