//! A line that starts with an operator used to become a statement of its own and vanish:
//! `_xs = [1, 2]` then `   + [3, 4]` left `len(_xs) == 2` with no error. Only `|` (and an open
//! bracket) carries an expression onto the next line; a leading `+ - * / % < > = and or else` is
//! an error with a fix, and a line that ends in an operator carries on.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

fn eval(src: &str) -> Result<Scene, String> {
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, src)?;
    Ok(s)
}

fn box_len(src: &str) -> f64 {
    let s = eval(src).unwrap_or_else(|e| panic!("{src:?}: {e}"));
    let bb = s.get_part("b").expect("part b").aabb();
    bb.max.x - bb.min.x
}

#[test]
fn leading_plus_on_a_list_is_an_error_not_a_dropped_line() {
    let err = eval("units(\"mm\")\n_xs = [1, 2]\n   + [3, 4]\nn = len(_xs)\nb = box(n, 1, 1)")
        .expect_err("a leading '+' must not be dropped");
    assert!(err.starts_with("line 3: a line cannot start with '+'"), "{err}");
    assert!(err.contains("fix: end line 2 with '+' (_xs = [1, 2] +)"), "{err}");
    assert!(err.contains("_xs = ([1, 2] ... + [3, 4])"), "{err}");
}

#[test]
fn every_leading_binary_operator_errors_with_the_line_above() {
    for (op, line) in [
        ("+", "+ 2"),
        ("-", "- 2"),
        ("*", "* 2"),
        ("/", "/ 2"),
        ("%", "% 2"),
        ("<", "< 2"),
        (">", "> 2"),
        ("<=", "<= 2"),
        (">=", ">= 2"),
        ("==", "== 2"),
        ("!=", "!= 2"),
        ("=", "= 2"),
        ("and", "and 2 > 1"),
        ("or", "or 2 > 1"),
        ("else", "else 2"),
    ] {
        // A comment line and a blank line between the two lines do not change the answer.
        let src = format!("x = 1 if 2 > 1 # first\n\n# note\n    {line}\nb = box(1, 1, 1)");
        let err = eval(&src).expect_err(&src);
        assert!(
            err.starts_with(&format!("line 4: a line cannot start with '{op}'")),
            "{src:?}: {err}"
        );
        assert!(err.contains(&format!("end line 1 with '{op}' (x = 1 if 2 > 1 {op})")), "{src:?}: {err}");
    }
}

#[test]
fn a_statement_cannot_start_with_an_operator_on_the_first_line() {
    let err = eval("-5\nb = box(1, 1, 1)").expect_err("useless leading minus");
    assert!(err.starts_with("line 1: a statement cannot start with '-'"), "{err}");
}

#[test]
fn a_bare_negative_number_is_deleted_or_assigned_not_joined() {
    // `x = 3` then `-1`: joining the lines (`x = 3 -`) would change x, so the fix is to delete
    // the line or give the value a name.
    for (src, line, own) in [
        ("x = 3\n-1\nb = box(x, 1, 1)", 2, "-1"),
        ("x = 3 # three\n\n  -2.5 # stray\nb = box(x, 1, 1)", 3, "-2.5"),
        ("b = box(1, 1, 1)\n-.5e1", 2, "-.5e1"),
    ] {
        let err = eval(src).expect_err(src);
        assert!(err.starts_with(&format!("line {line}: a line cannot start with '-': '{own}' on a line of its own")), "{err}");
        assert!(err.contains(&format!("fix: delete line {line}, or assign it (e.g. 'name = {own}')")), "{err}");
        assert!(!err.contains("end line"), "{err}");
    }
    let err = eval("-5\nb = box(1, 1, 1)").expect_err("first line");
    assert!(err.contains("fix: delete line 1, or assign it (e.g. 'name = -5')"), "{err}");
    // A spaced minus, or a minus before a name or a call, still reads as the rest of the line above.
    for (src, joined) in [
        ("x = 3\n- 1\nb = box(x, 1, 1)", "(x = 3 -)"),
        ("x = 3\n-x\nb = box(x, 1, 1)", "(x = 3 -)"),
        ("y = 2\n-len([1])\nb = box(y, 1, 1)", "(y = 2 -)"),
        ("x = 3\n-1 + x\nb = box(x, 1, 1)", "(x = 3 -)"),
    ] {
        let err = eval(src).expect_err(src);
        assert!(err.contains(&format!("fix: end line 1 with '-' {joined}")), "{src:?}: {err}");
    }
}

#[test]
fn a_leading_minus_on_a_mesh_line_names_the_continuation() {
    let err = eval("a = box(1, 1, 1)\n  - box(1, 1, 1, at=(2, 0, 0))").expect_err("leading '-'");
    assert!(err.starts_with("line 2: a line cannot start with '-'"), "{err}");
}

#[test]
fn a_line_ending_in_an_operator_carries_on() {
    assert_eq!(box_len("_xs = [1, 2] +\n   [3, 4]\nb = box(len(_xs), 1, 1)"), 4.0);
    assert_eq!(box_len("x = 5 *\n  -2\nb = box(-x, 1, 1)"), 10.0);
    assert_eq!(box_len("x = 7 - # comment\n\n  4\nb = box(x, 1, 1)"), 3.0);
    assert_eq!(box_len("x = 9 //\n  2\nb = box(x, 1, 1)"), 4.0);
    assert_eq!(box_len("x = 3 if 2 >\n  1 else 5\nb = box(x, 1, 1)"), 3.0);
    assert_eq!(box_len("x = 3 if 2 > 1 and\n  1 > 0 else 5\nb = box(x, 1, 1)"), 3.0);
    assert_eq!(box_len("x = 3 if 0 > 1 else\n  5\nb = box(x, 1, 1)"), 5.0);
    assert_eq!(box_len("b = box(2, 1, 1) |\n  move(1, 0, 0)"), 2.0);
    assert_eq!(box_len("x =\n  6\nb = box(x, 1, 1)"), 6.0);
}

#[test]
fn parentheses_and_leading_pipes_still_continue() {
    assert_eq!(box_len("_xs = ([1, 2]\n   + [3, 4])\nb = box(len(_xs), 1, 1)"), 4.0);
    assert_eq!(box_len("x = (5\n  - 2)\nb = box(x, 1, 1)"), 3.0);
    assert_eq!(box_len("b = box(2, 1, 1)\n  | move(1, 0, 0)"), 2.0);
    assert_eq!(box_len("x = 1 + \\\n  2\nb = box(x, 1, 1)"), 3.0);
}

/// Upstream issue #798: a Windows (CRLF) script read `\` + `\r\n` as a stray `\`.
#[test]
fn crlf_line_endings_read_like_lf() {
    let s = eval("units(\"mm\")\r\nb = box(10, 10, 4) \\\r\n  | bevel(\"vertical\", 1)\r\n")
        .unwrap_or_else(|e| panic!("CRLF continuation: {e}"));
    let lf = eval("units(\"mm\")\nb = box(10, 10, 4) \\\n  | bevel(\"vertical\", 1)\n").expect("LF continuation");
    let (crlf_b, lf_b) = (s.get_part("b").expect("part b"), lf.get_part("b").expect("part b"));
    assert_eq!(crlf_b.faces.len(), lf_b.faces.len(), "the bevel ran on the CRLF line too");
    assert!(crlf_b.faces.len() > 6, "vertical edges were bevelled");

    assert_eq!(box_len("x = 1 + \\\r\n  2\r\nb = box(x, 1, 1)\r\n"), 3.0);
    assert_eq!(box_len("x = 7 - # comment\r\n\r\n  4\r\nb = box(x, 1, 1)\r\n"), 3.0);
    assert_eq!(box_len("b = box(2, 1, 1)\r\n  | move(1, 0, 0)\r\n"), 2.0);
    // A string written across a CRLF line break holds a plain "\n", as in an LF file.
    assert_eq!(box_len("assert \"a\r\nb\" == \"a\\nb\"\r\nb = box(1, 1, 1)\r\n"), 1.0);
    // Line numbers in errors count CRLF lines the same way.
    let err = eval("x = 1\r\n# note\r\n\r\n  + 2\r\nb = box(1, 1, 1)\r\n").expect_err("leading '+'");
    assert!(err.starts_with("line 4: a line cannot start with '+'"), "{err}");
    assert!(err.contains("end line 1 with '+' (x = 1 +)"), "{err}");
    let err = eval("a = box(1, 1, 1)\r\n\r\nb = box(1, 1, nope)\r\n").expect_err("unknown name");
    assert!(err.starts_with("line 3:"), "{err}");
}
