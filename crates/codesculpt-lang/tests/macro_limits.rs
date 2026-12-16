//! A terrain grid built with `def` used to stop at 2048 calls per run (a 61 x 61 grid makes 7442),
//! and every list comprehension of a run shared 8192 steps. The guards are now 1,000,000 def calls
//! and 1,000,000 steps under a deterministic work budget; the recursion depth stays 16, and each
//! error names its limit and how to restructure.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

/// The gallery terrain's height field, with a point and a height `def` per grid point.
fn def_grid(n: usize) -> String {
    format!(
        "units(\"mm\")\nN = {n}\nS = 4\n\
         def h(x, y) = 14 * sin(x / 9) * cos(y / 11) + 7 * sin((x + y) / 5) + 4 * cos(x / 3.3 - y / 4.1)\n\
         def pt(x, y) = (x * S - N * S / 2, y * S - N * S / 2, h(x, y))\n\
         _g = [[pt(x, y) for x in range(N + 1)] for y in range(N + 1)]\n\
         land = sheet(_g, t=4)\nrows = len(_g)\ncols = len(_g[N])"
    )
}

fn eval(src: &str) -> Result<Scene, String> {
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, src)?;
    Ok(s)
}

#[test]
fn a_61_by_61_terrain_grid_builds_through_def() {
    let s = eval(&def_grid(60)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(s.get_scalar("rows"), Some(61.0));
    assert_eq!(s.get_scalar("cols"), Some(61.0));
    let size = s.get_part("land").expect("land").aabb().size();
    assert!((size.x - 240.0).abs() < 3.0 && (size.y - 240.0).abs() < 3.0, "{size:?}");
}

#[test]
fn a_200_by_200_terrain_grid_builds_through_def() {
    // 40,000 points: 80,000 def calls and 40,200 comprehension steps.
    let s = eval(&def_grid(199)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(s.get_scalar("rows"), Some(200.0));
    assert_eq!(s.get_scalar("cols"), Some(200.0));
    assert!(s.get_part("land").expect("land").faces.len() > 2 * 199 * 199);
}

#[test]
fn recursion_depth_stays_limited_and_says_what_to_do() {
    let err = eval("def inf(n) = inf(n + 1)\nx = inf(0)").expect_err("runaway recursion");
    assert!(err.contains("macro call depth exceeds limit (16 def calls inside one another)"), "{err}");
    assert!(err.contains("list comprehension"), "{err}");
    // 15 levels deep is fine.
    let s = eval("def down(n) = 0 if n == 0 else 1 + down(n - 1)\nx = down(14)").expect("depth 15");
    assert_eq!(s.get_scalar("x"), Some(14.0));
}

#[test]
fn the_call_count_limit_names_itself_and_the_restructure() {
    // Three calls a step: past 1,000,000 calls at step 333,334 of 524,288, well inside the work budget.
    let err = eval("def f(i) = i\nv = [f(f(f(i))) for i in range(512) for j in range(512) for k in range(2)]")
        .expect_err("over a million def calls");
    assert!(err.contains("total macro calls exceed limit (1000000 def calls per run)"), "{err}");
    assert!(err.contains("once per row"), "{err}");
}

#[test]
fn the_comprehension_step_limit_names_itself() {
    let err = eval("v = [0 for x in range(512) for y in range(512) for z in range(4)]").expect_err("too many steps");
    assert!(err.contains("total list comprehension iterations exceed limit (1000000 per run"), "{err}");
}

#[test]
fn the_work_budget_stops_long_bodies() {
    // 2,000 tokens a step: the 50 M token budget runs out after some 25,000 of 262,144 steps.
    let body = vec!["0"; 1000].join("+");
    let err = eval(&format!("v = [{body} for x in range(512) for y in range(512)]")).expect_err("over the work budget");
    assert!(err.contains("evaluation work exceeds limit (50000000 steps per run"), "{err}");
    assert!(err.contains("coarser points"), "{err}");
}
