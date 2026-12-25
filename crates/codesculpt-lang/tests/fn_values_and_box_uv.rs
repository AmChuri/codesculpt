//! Function values for `uv(fn=)` / `vcolor(fn=)`, `box_uv()` grain and atlas UVs, `smooth(0)`
//! as `flat()` and the larger comprehension limit. From upstream Sculta 88c2e18 (#167, #822), on
//! our parser and ops.

use codesculpt_core::{Observation, PolyMesh, Scene};
use codesculpt_lang::{eval_script, Dialect};

fn run(src: &str) -> Result<(Scene, Observation), String> {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, src).map(|obs| (s, obs))
}

fn part(s: &Scene, name: &str) -> PolyMesh {
    s.get_part(name).expect("part exists").as_ref().clone()
}

fn close(a: f32, b: f64) -> bool {
    (f64::from(a) - b).abs() < 1e-5
}

#[test]
fn uv_fn_maps_every_corner_from_its_position() {
    let (s, _) = run("a = box(20, 10, 4) | uv(fn=(p, n) -> (p[0] / 20, p[2] / 4))\n\
                      f = (p, n) -> (p[0] / 20, p[2] / 4)\n\
                      b = box(20, 10, 4) | uv(fn=f)")
    .unwrap();
    let a = part(&s, "a");
    for face in &a.faces {
        assert_eq!(face.uvs.len(), face.verts.len());
        for (uv, &vi) in face.uvs.iter().zip(&face.verts) {
            let p = a.verts[vi];
            assert!(close(uv[0], p.x / 20.0) && close(uv[1], p.z / 4.0), "{uv:?} at {p:?}");
        }
    }
    // a function kept in a variable gives the same UVs
    let b = part(&s, "b");
    assert!(a.faces.iter().zip(&b.faces).all(|(x, y)| x.uvs == y.uvs));

    // faces= maps only those faces
    let (s, _) = run("a = box(2, 2, 2) | uv(fn=p -> (p[0], p[1]), faces=top)").unwrap();
    let a = part(&s, "a");
    assert_eq!(a.faces.iter().filter(|f| !f.uvs.is_empty()).count(), 1);
}

#[test]
fn vcolor_fn_takes_lambdas_defs_and_conditionals() {
    let (s, _) = run("def shade(p, n) = (0.5 + 0.5 * n[2], 0.25, 2)\n\
                      a = box(2, 2, 2) | vcolor(fn=shade)\n\
                      b = box(2, 2, 2) | vcolor(fn=\"shade\")\n\
                      c = box(2, 2, 2) | vcolor(fn=p -> (1, 0, 0) if p[2] > 0 else (0, 0, 1, 0.5))\n\
                      d = box(2, 2, 2) | vcolor(color=(0.5, 0.5, 0.5)) | vcolor(fn=p -> (1, 0.5, 0), faces=top, multiply=true)")
    .unwrap();
    let a = part(&s, "a");
    for (fi, face) in a.faces.iter().enumerate() {
        let nz = a.face_normal(fi).z;
        // channels are held to 0..1, alpha defaults to 1
        for c in &face.colors {
            assert!(close(c[0], 0.5 + 0.5 * nz) && close(c[1], 0.25) && close(c[2], 1.0) && close(c[3], 1.0), "{c:?}");
        }
    }
    assert!(a.faces.iter().zip(&part(&s, "b").faces).all(|(x, y)| x.colors == y.colors));
    let c = part(&s, "c");
    for face in &c.faces {
        for (col, &vi) in face.colors.iter().zip(&face.verts) {
            let want = if c.verts[vi].z > 0.0 { [1.0, 0.0, 0.0, 1.0] } else { [0.0, 0.0, 1.0, 0.5] };
            assert_eq!(*col, want);
        }
    }
    // multiply= scales the colours already there, on the picked faces only
    let d = part(&s, "d");
    let mut top = 0;
    for (fi, face) in d.faces.iter().enumerate() {
        let want = if d.face_normal(fi).z > 0.9 { top += 1; [0.5, 0.25, 0.0] } else { [0.5, 0.5, 0.5] };
        for col in &face.colors {
            assert!((0..3).all(|k| close(col[k], want[k])), "{col:?} vs {want:?}");
        }
    }
    assert_eq!(top, 1);
}

#[test]
fn fn_errors_name_the_call_shape() {
    for (src, want) in [
        ("a = box(1,1,1) | uv(fn=3)", "fn= takes a function, `(p, n) -> ...` or the name of a def"),
        ("a = box(1,1,1) | vcolor(fn=\"nope\")", "fn=\"nope\" is not a def"),
        ("a = box(1,1,1) | uv(fn=(p, n) -> p)", "fn= must give a (u, v) pair"),
        ("a = box(1,1,1) | vcolor(fn=p -> 3)", "fn= must give an (r, g, b) or (r, g, b, a) colour"),
        ("a = box(1,1,1) | uv(fn=(p, n) -> (p[0], 1/0))", "non-finite"),
        ("a = box(1,1,1) | uv(fn=p -> (0, 0), angle=30)", "angle= and margin= belong to the automatic unwrap()"),
        ("a = box(1,1,1) | uv(faces=top)", "faces= goes with fn="),
        ("a = box(1,1,1) | vcolor(fn=p -> (1, 0, 0), color=(1, 1, 1))", "it takes only faces= and multiply="),
        ("a = box(1,1,1) | uv(fn=(p, n, k) -> (0, 0))", "missing required argument 'k'"),
        ("f = p -> 2\na = box(f, 1, 1)", "box()"),
        ("a = box(1,1,1) | uv(fn=(p, 1) -> (0, 0))", "line 1"),
    ] {
        let e = run(src).unwrap_err();
        assert!(e.contains(want), "{src}: {e}");
    }
    // the usage hint of a fn= error names the topic
    assert!(run("a = box(1,1,1) | uv(fn=3)").unwrap_err().contains("topic uv"));
    // `-` before `>` with a space is still minus and greater-than
    assert!(run("v = 3 - -1\nok = v - 1 > 2").is_ok());
}

#[test]
fn box_uv_world_scale_grain_and_atlas_tile() {
    // plain: the top face (normal +z) maps (x, y) * scale
    let (s, _) = run("b = box(4, 2, 1) | box_uv(scale=0.5)").unwrap();
    let b = part(&s, "b");
    let top = (0..b.faces.len()).find(|&fi| b.face_normal(fi).z > 0.9).unwrap();
    for (uv, &vi) in b.faces[top].uvs.iter().zip(&b.faces[top].verts) {
        let p = b.verts[vi];
        assert!(close(uv[0], p.x * 0.5) && close(uv[1], p.y * 0.5));
    }

    // a 200 x 20 x 5 board with its grain along x in the left quarter of an atlas
    let (s, _) = run("b = box(200, 20, 5) | box_uv(scale=0.01, axis=x, rect=(0, 0, 0.25, 1))").unwrap();
    let b = part(&s, "b");
    for (fi, face) in b.faces.iter().enumerate() {
        let n = b.face_normal(fi);
        assert_eq!(face.uvs.len(), face.verts.len());
        for (uv, &vi) in face.uvs.iter().zip(&face.verts) {
            let p = b.verts[vi];
            assert!((-1e-6..=0.25 + 1e-6).contains(&uv[0]), "U stays in the tile: {uv:?}");
            if n.x.abs() < 0.9 {
                // along the grain: V is the world x, so the 2 m board repeats the tile
                assert!(close(uv[1], p.x * 0.01), "{uv:?} at {p:?}");
            } else {
                // an end face is fitted into the tile
                assert!((-1e-6..=1.0 + 1e-6).contains(&uv[1]), "{uv:?}");
            }
        }
    }

    for (src, want) in [
        ("b = box(1,1,1) | box_uv(scale=0)", "scale must be a number above 0"),
        ("b = box(1,1,1) | box_uv(axis=\"w\")", "axis must be x, y or z"),
        ("b = box(1,1,1) | box_uv(rect=(0, 0, 1))", "rect= is (u0, v0, u1, v1)"),
        ("b = box(1,1,1) | box_uv(rect=(1, 0, 0, 1))", "needs u1 > u0 and v1 > v0"),
    ] {
        let e = run(src).unwrap_err();
        assert!(e.contains(want), "{src}: {e}");
    }
}

#[test]
fn smooth_zero_is_flat() {
    let (s, _) = run("a = box(1,1,1) | smooth(0)\nb = box(1,1,1) | flat()\nc = box(1,1,1) | smooth(0, true)").unwrap();
    for name in ["a", "b", "c"] {
        let m = part(&s, name);
        assert_eq!((m.smooth_angle_deg, m.weighted_normals), (None, false), "{name}");
    }
    let (s, _) = run("a = sphere(1) | smooth(20, false)").unwrap();
    let m = part(&s, "a");
    assert_eq!((m.smooth_angle_deg, m.weighted_normals), (Some(20.0), false));
}

#[test]
fn comprehensions_walk_up_to_2048_items() {
    let (s, _) = run("xs = [i for i in range(2048)]\nn = len(xs)\nys = linspace(0, 1, 2048)\nm = len(ys)").unwrap();
    assert_eq!(s.get_scalar("n"), Some(2048.0));
    assert_eq!(s.get_scalar("m"), Some(2048.0));
    assert!(run("xs = [i for i in range(2049)]").unwrap_err().contains("exceeds limit"));
    assert!(run("xs = linspace(0, 1, 2049)").unwrap_err().contains("n must be 1 to 2048"));
}
