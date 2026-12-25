//! `//` floored division, line-start `//` comments, iterating any list in a comprehension,
//! nested `for` clauses, tuple unpacking (`for (x, z) in pairs`, upstream issue #460) and the
//! statement-level `for` hint.
//! From upstream Sculta PRs #391 (Greg Lum) and #194 (lesterppo), adapted.

use codesculpt_core::{MeshInvariants, Scene};
use codesculpt_lang::{eval_script, Dialect, SPEC_PIPE, SPEC_PIPE_GBNF};

fn run(src: &str) -> Result<Scene, String> {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, src)?;
    Ok(s)
}

fn assert_num(expr: &str, want: f64) {
    let s = run(&format!("v = {expr}")).unwrap_or_else(|e| panic!("{expr}: {e}"));
    let got = s.get_scalar("v").unwrap_or_else(|| panic!("{expr}: no scalar"));
    assert_eq!(got.to_bits(), want.to_bits(), "{expr} = {got:?}, want {want:?}");
}

fn err(src: &str) -> String {
    match run(src) {
        Ok(_) => panic!("expected an error from:\n{src}"),
        Err(e) => e,
    }
}

#[test]
fn floor_division_semantics_and_precedence() {
    assert_num("7 // 2", 3.0);
    assert_num("-7 // 2", -4.0);
    assert_num("7 // -2", -4.0);
    assert_num("-7 // -2", 3.0);
    assert_num("7.5 // 2", 3.0);
    assert_num("1.0 // 0.1", 9.0);
    assert_num("-1.0 // 0.1", -10.0);
    assert_num("0.3 // 0.1", 2.0);
    assert_num("(-0.0) // 2", 0.0);
    assert_num("0 // -2", 0.0);
    assert_num("1 + 7 // 2", 4.0);
    assert_num("8 / 2 // 2", 2.0);
    assert_num("7 // 2 * 3", 9.0);
    // (a // b) * b + a % b == a
    assert_num("(-7 // 3) * 3 + (-7 % 3)", -7.0);

    assert_eq!(err("v = 1 // 0"), "line 1: arithmetic: '//' by zero");
    assert_eq!(err("v = 1 // -0.0"), "line 1: arithmetic: '//' by zero");
    assert!(err("v = // 2").contains("'//'"));
    assert!(err("v = 2 //").starts_with("line 1:"));

    // `#` comments and strings holding `//` are unaffected.
    let s = run("v = 7 // 2 # 10 // 3\nm = box(1, 1, 1) | mat(\"a//b\")").unwrap();
    assert_eq!(s.get_scalar("v"), Some(3.0));
}

#[test]
fn line_start_slash_comments() {
    let s = run("// lamp base\n  // indented note\nw = 7 // 2\np = box(w, 1, 1)\n// trailing").unwrap();
    assert!((MeshInvariants::compute(s.get_part("p").unwrap()).size[0] - 3.0).abs() < 1e-9);
    // inside a multi-line list too
    let s = run("pts = [\n  // corners\n  (0, 0), (4, 0),\n  // top\n  (4, 2), (0, 2)]\np = extrude2d(pts, 0, 1)").unwrap();
    assert!((MeshInvariants::compute(s.get_part("p").unwrap()).volume - 8.0).abs() < 1e-9);
    // before a continued pipe line
    let s = run("p = box(2, 2, 2)\n// round it\n  | move(1, 0, 0)").unwrap();
    assert!((MeshInvariants::compute(s.get_part("p").unwrap()).bbox_min[0] - 0.0).abs() < 1e-9);
}

#[test]
fn list_join_type_errors_and_cap() {
    assert_eq!(err("v = [1] + 2"), "line 1: arithmetic: '+' needs two numbers, two lists, or a string and a string or number");
    assert_eq!(err("v = 2 + [1]"), "line 1: arithmetic: '+' needs two numbers, two lists, or a string and a string or number");
    // a string joins a number since upstream #532 ("tile_" + i)
    run("v = \"a\" + 1").unwrap();
    assert_eq!(err("v = [1] - [2]"), "line 1: arithmetic: expected number");
    // long point lists still join (a 640-point outline from five curves)
    run("a = [(i, 0) for i in range(512)]\nb = a + [(i, 1) for i in range(128)]\nn = len(b)").unwrap();
    // doubling a list without bound is stopped
    let mut src = String::from("a = [0 for i in range(512)]\n");
    for _ in 0..8 {
        src.push_str("a = a + a\n");
    }
    assert!(err(&src).contains("exceeds limit (65536)"));
}

#[test]
fn comprehension_iterates_any_list() {
    let s = run("u = union([box(1, 1, 1, at=(x, 0, 0)) for x in [-2, 0, 2]])").unwrap();
    let m = s.get_part("u").unwrap();
    let inv = MeshInvariants::compute(m);
    assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0);
    assert_eq!(inv.components, 3);
    assert!((m.signed_volume() - 3.0).abs() < 1e-6);

    // a variable holding points
    let s = run("pts = [(0, 0, 0), (2, 0, 0)]\nu = union([box(1, 1, 1, at=p) for p in pts])").unwrap();
    assert_eq!(MeshInvariants::compute(s.get_part("u").unwrap()).components, 2);

    // `[..] + [..] | union()` and `union([..] + [..])`
    for src in ["u = [box(1, 1, 1)] + [cyl(0.5, 1, at=(2, 0, 0))] | union()", "u = union([box(1, 1, 1)] + [cyl(0.5, 1, at=(2, 0, 0))])"] {
        let inv = MeshInvariants::compute(run(src).unwrap().get_part("u").unwrap());
        assert!(inv.watertight && inv.components == 2, "{src}");
    }
    assert!(err("u = box(1, 1, 1) | union()").contains("union"));

    // a list of meshes
    let s = run("u = [m | move(0, 0, 2) for m in [box(1, 1, 1), cyl(0.5, 1, at=(3, 0, 0))]] | flat()").unwrap();
    let m = s.get_part("u").unwrap();
    assert!((m.aabb().min.z - 1.5).abs() < 1e-6);
    assert_eq!(MeshInvariants::compute(m).components, 2);

    // destructuring-free tuple access, and a filter-like ternary
    let s = run("xs = [(1, 2), (3, 4)]\nys = [p[0] * 10 + p[1] for p in xs]\nv = ys[1]").unwrap();
    assert_eq!(s.get_scalar("v"), Some(34.0));

    // empty list gives an empty list
    let s = run("xs = [x * 2 for x in []]\nys = xs + [1, 3]\nu = union([box(1, 1, 1, at=(y, 0, 0)) for y in ys])").unwrap();
    assert_eq!(MeshInvariants::compute(s.get_part("u").unwrap()).components, 2);

    // the loop variable does not leak
    let s = run("x = 5\nys = [x for x in [1, 2]]\nv = x").unwrap();
    assert_eq!(s.get_scalar("v"), Some(5.0));

    let e = err("xs = [x for x in 123]");
    assert!(e.contains("expected 'range(...)' or list after 'in'") && e.contains("123"), "{e}");
    let big = format!("[{}]", vec!["0"; 2049].join(", "));
    assert!(err(&format!("xs = [x for x in {big}]")).contains("exceeds limit (2048)"));
    assert!(err("xs = [x for x in]").contains("expected 'range(...)' or list after 'in'"));
}

#[test]
fn nested_comprehensions() {
    // a 4 x 4 hole grid in one cut
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(
        &mut s,
        Dialect::Pipe,
        "part = box(22,22,1,z0=0) | cut(cyl(0.6,2), at=[(x*2-9,y*2-9,0.5) for x in range(4) for y in range(4)])",
    )
    .unwrap();
    assert!(obs.ok, "{}", obs.text);
    assert_eq!(obs.parts["part"].genus, 16, "{}", obs.text);

    // the inner range uses the outer variable: 0+1+2+3 = 6 cells
    let s = run("pts = [(x, y) for x in range(4) for y in range(x)]\nn = len(pts)\nl = pts[-1][1]").unwrap();
    assert_eq!(s.get_scalar("n"), Some(6.0));
    assert_eq!(s.get_scalar("l"), Some(2.0));

    // range and list clauses mix; order is outer then inner
    let s = run("xs = [10, 20]\nv = [x + y for x in xs for y in range(3)]\na = v[0]\nb = v[3]\nn = len(v)").unwrap();
    assert_eq!(s.get_scalar("a"), Some(10.0));
    assert_eq!(s.get_scalar("b"), Some(20.0));
    assert_eq!(s.get_scalar("n"), Some(6.0));

    // a comprehension inside the iterable, and inside the body
    let s = run("v = [y for y in [x * 2 for x in range(3)] for z in range(2)]\nn = len(v)\nw = [[i for i in range(j)] for j in range(4)]\nm = len(w[3])").unwrap();
    assert_eq!(s.get_scalar("n"), Some(6.0));
    assert_eq!(s.get_scalar("m"), Some(3.0));

    // the total iteration budget still applies
    assert!(err("v = [0 for x in range(512) for y in range(512) for z in range(4)]").contains("exceed limit"));
}

#[test]
fn comprehension_unpacks_tuples() {
    // upstream issue #460: a table of placements read as (x, z) pairs
    let s = run("pairs = [(0, 0), (1, 0), (0, 1.1), (1, 1.1)]\n\
                 panes = box(0.9, 0.03, 1.0, at=[(x, 0, z) for (x, z) in pairs])\n\
                 xs = [x + z for x, z in pairs]\nv = xs[3]")
        .unwrap();
    assert_eq!(MeshInvariants::compute(s.get_part("panes").unwrap()).components, 4);
    assert_eq!(s.get_scalar("v"), Some(2.1));
    // nested with a range, and the names do not leak
    let s = run("x = 7\nv = [x * 10 + y + k for (x, y) in [(1, 2), (3, 4)] for k in range(2)]\nn = len(v)\nl = v[-1]\nw = x").unwrap();
    assert_eq!(s.get_scalar("n"), Some(4.0));
    assert_eq!(s.get_scalar("l"), Some(35.0));
    assert_eq!(s.get_scalar("w"), Some(7.0));
    let e = err("pairs = [(0, 0), (1, 0, 2)]\nv = [x for (x, z) in pairs]");
    assert!(e.contains("item 1 has 3 values, expected 2"), "{e}");
    assert!(err("v = [x for (x, z) in [1, 2]]").contains("item 0 is not a tuple"));
    assert!(err("v = [x for (x, x) in [(1, 2)]]").contains("appears twice"));
}

#[test]
fn statement_level_for_gives_comprehension_hint() {
    let e = err("for x in [1, 2]:\n    a = box(1, 1, 1, at=(x, 0, 0))");
    assert!(e.starts_with("line 1:") && e.contains("[expr for x in"), "{e}");
    let e = err("b = box(1, 1, 1)\nfor i in range(3):\n    c = box(1, 1, 1)");
    assert!(e.starts_with("line 2:") && e.contains("range(n)"), "{e}");
    let e = err("for i in range(3) c = box(1, 1, 1)");
    assert!(e.contains("[expr for x in"), "{e}");

    // a variable named `for` still works
    let s = run("for = box(1, 1, 1)\nres = for | move(1, 0, 0)").unwrap();
    assert!((s.get_part("res").unwrap().aabb().min.x - 0.5).abs() < 1e-6);
    assert!(err("def f() = 1:2").contains("unexpected character ':'"));
    assert!(err("xs = [1:2 for x in []]").contains("unexpected character ':'"));
}

#[test]
fn spec_and_grammar_document_them() {
    assert!(SPEC_PIPE.contains("//"));
    assert!(SPEC_PIPE.contains("for x in xs"));
    assert!(SPEC_PIPE_GBNF.contains("\"//\""));
    assert!(SPEC_PIPE_GBNF.contains("comp-for"));
}
