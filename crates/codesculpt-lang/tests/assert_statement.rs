//! `assert cond [, "message"]`: spatial and numeric contracts in a script.
//! From upstream Sculta PR #133 (Faris Basha TM), adapted to CodeSculpt's comparison operators.
use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect, SPEC_PIPE, SPEC_PIPE_GBNF};

fn run(scene: &mut Scene, src: &str) -> Result<(), String> {
    eval_script(scene, Dialect::Pipe, src).map(|_| ())
}

#[test]
fn passing_asserts_change_nothing() {
    let mut s = Scene::new();
    run(
        &mut s,
        "a = box(1, 1, 1)\nb = box(1, 1, 1, at=(2, 0, 0))\n\
         assert clearance(a, b) >= 0.5\nassert section(a, 0) > 0.5\n\
         w = 0.04\nassert w * 2 <= 0.1\nassert 1 < 2\nassert 2 > 1\nassert 3 == 3\nassert 3 != 4\n\
         assert w > 0 and w < 1, \"wall\"\nok = w < 1\nassert ok\nassert not w > 1\nassert \"a\" + \"b\" == \"ab\"",
    )
    .unwrap();
    assert_eq!(s.part_names().len(), 2);
}

#[test]
fn every_operator_fails_when_false() {
    for src in ["assert 2 < 1", "assert 2 <= 1", "assert 1 > 2", "assert 1 >= 2", "assert 1 == 2", "assert 1 != 1"] {
        let err = run(&mut Scene::new(), src).unwrap_err();
        assert!(err.starts_with("line 1: assert failed: "), "{src}: {err}");
    }
    let err = run(&mut Scene::new(), "w = 2\nassert w > 0 and w < 1").unwrap_err();
    assert!(err.starts_with("line 2: assert failed: w > 0 and w < 1"), "{err}");
}

#[test]
fn failure_reports_expression_values_and_message() {
    let err = run(
        &mut Scene::new(),
        "a = box(1, 1, 1)\nb = box(1, 1, 1, at=(2, 0, 0))\nassert clearance(a, b) >= 1.5, \"gap too small\"",
    )
    .unwrap_err();
    assert!(
        err.starts_with("line 3: assert failed: gap too small: clearance(a, b) >= 1.5 (left 1, right 1.5)"),
        "{err}"
    );
    assert!(!err.contains("fix:"), "an assert failure has no one-line repair: {err}");
}

#[test]
fn failed_assert_rolls_back_the_script() {
    let mut s = Scene::new();
    run(&mut s, "base = box(1, 1, 1)").unwrap();
    let err = run(&mut s, "extra = box(1, 1, 1, at=(3, 0, 0))\nassert clearance(base, extra) > 5");
    assert!(err.is_err());
    assert_eq!(s.part_names(), vec!["base".to_string()]);
}

#[test]
fn malformed_asserts_are_rejected() {
    let cases = [
        ("assert", "needs a condition"),
        ("assert 1", "expects a condition"),
        ("assert 1 < 2, 3", "message after ',' must be a string"),
        ("assert 1 < 2 3", "unexpected"),
        ("a = box(1, 1, 1)\nassert a > 1", "expected number"),
        ("def assert(x) = x", "assert"),
    ];
    for (src, want) in cases {
        let err = run(&mut Scene::new(), src).unwrap_err();
        assert!(err.contains(want), "{src}: {err}");
    }
}

#[test]
fn spec_and_grammar_document_assert() {
    assert!(SPEC_PIPE.contains("assert cond"));
    assert!(SPEC_PIPE_GBNF.contains("assert-stmt"));
}
