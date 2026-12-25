//! Comprehension filters, chained comparisons, short-circuit `and`/`or`, statement-level `if`
//! guidance, `deform("shear")` and tilt/lean hints. From upstream Sculta 7b091fa, on our parser.

use codesculpt_core::{MeshInvariants, Scene};
use codesculpt_lang::{eval_script, spec_topic, Dialect, SPEC_PIPE, SPEC_PIPE_GBNF};

fn run(src: &str) -> Result<Scene, String> {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, src).map(|_| s)
}

fn num(expr: &str) -> f64 {
    let s = run(&format!("v = {expr}")).unwrap_or_else(|e| panic!("{expr}: {e}"));
    s.get_scalar("v").unwrap_or_else(|| panic!("{expr}: no scalar"))
}

fn err(src: &str) -> String {
    match run(src) {
        Ok(_) => panic!("expected an error from:\n{src}"),
        Err(e) => e,
    }
}

#[test]
fn chained_comparisons_axis_names_and_short_circuit() {
    assert_eq!(num("1 if 0 <= 3 < 5 else 0"), 1.0);
    assert_eq!(num("1 if 0 <= 5 < 5 else 0"), 0.0);
    assert_eq!(num("1 if -2 < -1 < 0 < 1 else 0"), 1.0);
    assert_eq!(num("1 if z == \"z\" else 0"), 1.0);
    assert_eq!(num("1 if x != \"y\" else 0"), 1.0);
    assert_eq!(num("1 if not(2 < 1) else 0"), 1.0);
    assert_eq!(num("1 if not true or false else 0"), 0.0);
    assert_eq!(num("1 if true or false and false else 0"), 1.0);

    // the right side of a decided `and` / `or` is not evaluated (10 / 0 would fail)
    let s = run("x = 0\nv = 1 if x != 0 and 10 / x > 2 else 7\nw = 1 if x == 0 or 10 / x > 2 else 0\nu = 1 if x != 0 and 10 / x > 2 or true else 0").unwrap();
    assert_eq!(s.get_scalar("v"), Some(7.0));
    assert_eq!(s.get_scalar("w"), Some(1.0));
    assert_eq!(s.get_scalar("u"), Some(1.0));

    // an unset x compared with a number still says what is wrong
    assert!(err("v = 1 if x < 5 else 0").contains("expected number, got axis name 'x'"));
    assert!(err("v = -x + 1").contains("got axis name 'x'"));

    // macro with an axis default compared by name
    let s = run("def post(ax=z) = cyl(0.2, 2, axis=ax) if ax == \"z\" else box(2, 0.4, 0.4)\np1 = post()\np2 = post(x)").unwrap();
    assert!((s.get_part("p1").unwrap().aabb().size().z - 2.0).abs() < 1e-9);
    assert!((s.get_part("p2").unwrap().aabb().size().x - 2.0).abs() < 1e-9);
}

#[test]
fn foreign_syntax_gets_a_pointer_to_ours() {
    assert!(err("v = !true").contains("use 'not'"));
    assert!(err("v = true && false").contains("use 'and'"));
    let e = err("if x < 0:\n    a = box(1, 1, 1)");
    assert!(e.contains("a if cond else b") && e.contains("if cond]"), "{e}");
    assert!(err("if true\na = box(1, 1, 1)").contains("a if cond else b"));
    assert!(err("v = 1 if true else").contains("missing expression after 'else'"));
    assert!(err("v = 1 if false else").contains("missing expression after 'else'"));
}

#[test]
fn comprehension_filters() {
    // the filter runs before the body, so 1 / x never sees 0
    let s = run("xs = [1 / x for x in [0, 1, 2, 4] if x != 0]\ntotal = sum(xs)").unwrap();
    assert!((s.get_scalar("total").unwrap() - 1.75).abs() < 1e-9);

    // stacked filters, and a filter on an inner clause that reads the outer variable
    let s = run("posts = union([box(0.5, 0.5, 2 if i % 2 == 0 else 1, at=(i * 2, 0, 0)) for i in range(6) if i > 0 if i < 5])").unwrap();
    let m = s.get_part("posts").unwrap();
    let inv = MeshInvariants::compute(m);
    assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0);
    assert_eq!(inv.components, 4);
    assert!((m.signed_volume() - 1.5).abs() < 1e-6);
    let s = run("n = len([(i, j) for i in range(4) if i > 0 for j in range(i) if j != 1])").unwrap();
    assert_eq!(s.get_scalar("n"), Some(4.0));

    // unpacking with a filter
    let s = run("pts = [(0, 0), (2, 0), (4, 1), (6, 0)]\ndots = box(0.5, 0.5, 0.5, at=[(x, 0, z) for (x, z) in pts if z == 0 and x < 5])").unwrap();
    assert_eq!(MeshInvariants::compute(s.get_part("dots").unwrap()).components, 2);

    // a conditional iterable needs brackets; a filter takes no else
    let s = run("f = 1\nn = len([i for i in ([0, 1, 2] if f else [1]) if i > 0])").unwrap();
    assert_eq!(s.get_scalar("n"), Some(2.0));
    assert!(err("xs = [i for i in range(5) if]").contains("missing condition after 'if'"));
    assert!(err("xs = [i for i in range(5) if i > 2 else 0]").contains("a filter has no 'else'"));
    assert!(err("xs = [i for if in range(5)]").contains("expected loop variable name"));
}

#[test]
fn deform_shear_keeps_the_base_and_volume() {
    let s = run("p = box(1, 1, 2, z0=0) | deform(\"shear\", axis=z, factor=0.5)").unwrap();
    let m = s.get_part("p").unwrap();
    let inv = MeshInvariants::compute(m);
    assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0);
    assert!((m.signed_volume() - 2.0).abs() < 1e-6);
    let bb = m.aabb();
    assert!(bb.min.z.abs() < 1e-9 && (bb.max.z - 2.0).abs() < 1e-9);
    assert!((bb.min.x + 0.5).abs() < 1e-9 && (bb.max.x - 1.5).abs() < 1e-9);

    // angle form, signed direction (bare and quoted)
    for dir in ["-y", "\"-y\""] {
        let s = run(&format!("p = box(1, 1, 2, z0=0) | deform(\"shear\", axis=z, angle=45, dir={dir})")).unwrap();
        let bb = s.get_part("p").unwrap().aabb();
        assert!((bb.min.y + 2.5).abs() < 1e-6 && (bb.max.y - 0.5).abs() < 1e-6, "{dir}: {bb:?}");
    }

    // positional mode, axis, factor, dir
    let s = run("p = box(2, 1, 1) | deform(\"shear\", \"x\", 0.5, \"y\", subdivs=4)").unwrap();
    let m = s.get_part("p").unwrap();
    assert!(MeshInvariants::compute(m).watertight);
    assert!((m.signed_volume() - 2.0).abs() < 1e-6);
    assert!((m.aabb().max.y - 1.5).abs() < 1e-6);

    assert!(err("p = box(1,1,2) | deform(\"shear\", axis=z, factor=0.5, angle=15)").contains("not both"));
    assert!(err("p = box(1,1,2) | deform(\"shear\", axis=z, angle=90)").contains("strictly between -89 and 89"));
    assert!(err("p = box(1,1,2) | deform(\"shear\", axis=z, factor=0.5, dir=z)").contains("must differ from axis"));
    assert!(err("p = box(1,1,2) | deform(\"shear\", axis=z, factor=0.5, dir=\"q\")").contains("invalid shear dir 'q'"));
}

#[test]
fn tilt_words_and_deform_modes_point_at_the_right_call() {
    for verb in ["lean", "tilt", "slant", "skew", "shear"] {
        for src in [format!("p = {verb}(box(1, 1, 2), 15)"), format!("p = box(1, 1, 2) | {verb}(15)")] {
            let e = err(&src);
            assert!(e.contains("rot(rx, ry, rz)") && e.contains("deform(\"shear\""), "{src}: {e}");
            assert!(!e.contains("did you mean"), "{src}: {e}");
        }
    }
    for mode in ["bend", "twist", "taper"] {
        let e = err(&format!("p = box(1, 1, 2) | {mode}(30)"));
        assert!(e.contains(&format!("deform(\"{mode}\"")) && !e.contains("did you mean"), "{e}");
    }
    assert!(SPEC_PIPE.contains("if c]"));
    assert!(spec_topic("deform").unwrap().contains("shear"));
    assert!(SPEC_PIPE_GBNF.contains("comp-if"));
}
