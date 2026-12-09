use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

fn run(src: &str) -> Result<Scene, String> {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, src).map(|_| s).map_err(|e| e.to_string())
}

#[test]
fn list_and_string_concatenation() {
    let s = run("pts = [(0,0), (4,0)] + [(4,2), (0,2)]\np = extrude2d(pts, 0, len(pts))").unwrap();
    let inv = s.get_invariants("p").unwrap();
    assert!((inv.volume - 32.0).abs() < 1e-9, "{inv:?}");
    assert!(run("n = \"a\" + \"b\"\np = box(1,1,1) if n == \"ab\" else sphere(1)").unwrap().get_invariants("p").unwrap().volume > 0.99);
}

#[test]
fn conditional_is_lazy_and_chains() {
    // the else branch would fail (unknown part); it must not be built
    let s = run("x = 2\np = box(1,1,1) if x > 1 else nosuchpart | bevel(all, 0.1)").unwrap();
    assert!((s.get_invariants("p").unwrap().volume - 1.0).abs() < 1e-9);
    // chained: picks the middle branch
    let s = run("x = 0\np = box(1,1,1) if x > 0 else box(2,2,2) if x == 0 else box(3,3,3)").unwrap();
    assert!((s.get_invariants("p").unwrap().volume - 8.0).abs() < 1e-9);
    // inside a comprehension
    let s = run("p = [box(1,1,1, at=(2*i,0,0)) if i % 2 == 0 else box(1,1,2, at=(2*i,0,0)) for i in range(4)] | flat()").unwrap();
    assert!((s.get_invariants("p").unwrap().volume - 6.0).abs() < 1e-9);
}

#[test]
fn boolean_logic_and_comparisons() {
    let s = run("a = 3\nb = 5\nok = a < b and not a == b or a >= 10\np = box(1,1,1) if ok else box(9,9,9)").unwrap();
    assert!((s.get_invariants("p").unwrap().volume - 1.0).abs() < 1e-9);
    let e = run("p = box(1,1,1) if 1 > 0").unwrap_err();
    assert!(e.contains("expected 'else'"), "{e}");
}

#[test]
fn indexing_and_destructuring() {
    let s = run("xs = [(1,2), (3,4), 5]\ny = xs[1][0] + xs[-1]\na, b = [box(y,1,1), box(1,1,1) | move(20,0,0)]").unwrap();
    assert!((s.get_invariants("a").unwrap().volume - 8.0).abs() < 1e-9);
    assert!(s.get_invariants("b").is_ok());
    assert!(run("xs = [1]\ny = xs[3]").unwrap_err().contains("out of range"));
    assert!(run("a, b = [box(1,1,1)]").unwrap_err().contains("2 names"));
}
