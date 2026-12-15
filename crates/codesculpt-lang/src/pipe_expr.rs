//! Expression and list-comprehension helpers for CodeSculpt-Pipe: `//` floored division,
//! `range(...)` expansion, iterating any list in a comprehension, and the statement-level `for`
//! hint. Ported from upstream Sculta PR #391 (Greg Lum); nested `for` clauses from PR #194
//! (lesterppo).

use crate::pipeline::Val;
use std::collections::HashMap;

/// Longest list or string `+` may build. Generous (long outlines join fine), but stops a few
/// lines of `a = a + a` from doubling a list into millions of items.
pub(crate) const MAX_JOIN_LEN: usize = 65_536;

/// Python-compatible floored division `a // b` (`(a // b) * b + (a % b) == a`, so `-7 // 2` is
/// -4 and `1.0 // 0.1` is 9); `None` when `b == 0.0`.
pub(crate) fn floored_div(a: f64, b: f64) -> Option<f64> {
    if b == 0.0 {
        return None;
    }
    let rem = a % b;
    let mut div = (a - rem) / b;
    if rem != 0.0 && (b < 0.0) != (rem < 0.0) {
        div -= 1.0;
    }
    let div = div.round();
    Some(if div == 0.0 { 0.0 } else { div })
}

/// Whole signed integer helper for `range(start, stop, step)` bounds.
fn whole_int(v: f64, ctx: &str) -> Result<i64, String> {
    if v.is_finite() && v.fract() == 0.0 && v.abs() <= 1.0e9 {
        Ok(v as i64)
    } else {
        Err(format!("{ctx}: range bounds/step must be finite whole integers (got {v})"))
    }
}

/// Expands `range(stop)` / `range(start, stop[, step])` for a list comprehension.
pub(crate) fn expand_range(pos: Vec<Val>, kw: HashMap<String, Val>, max_iters: usize, ctx: &str) -> Result<Vec<Val>, String> {
    if !kw.is_empty() {
        return Err(format!("{ctx}: range() accepts positional arguments only"));
    }
    let (start, stop, step) = match pos.len() {
        1 => (0i64, whole_int(pos[0].as_num(ctx)?, ctx)?, 1i64),
        2 => (whole_int(pos[0].as_num(ctx)?, ctx)?, whole_int(pos[1].as_num(ctx)?, ctx)?, 1i64),
        3 => (
            whole_int(pos[0].as_num(ctx)?, ctx)?,
            whole_int(pos[1].as_num(ctx)?, ctx)?,
            whole_int(pos[2].as_num(ctx)?, ctx)?,
        ),
        n => return Err(format!("{ctx}: range() takes 1 to 3 arguments, got {n}")),
    };
    if step == 0 {
        return Err(format!("{ctx}: range() step must not be 0"));
    }
    let count: i64 = if step > 0 {
        if stop <= start { 0 } else { (stop - start + step - 1) / step }
    } else if stop >= start {
        0
    } else {
        (start - stop + (-step) - 1) / (-step)
    };
    if count < 0 || count as usize > max_iters {
        return Err(format!("{ctx}: range count ({count}) exceeds limit ({max_iters})"));
    }
    Ok((0..count).map(|i| Val::Num((start + i * step) as f64)).collect())
}

/// The list a `[expr for x in <list>]` clause iterates over, enforcing `max_iters`.
pub(crate) fn expect_comp_list(val: Val, max_iters: usize, ctx: &str) -> Result<Vec<Val>, String> {
    let got = match val {
        Val::List(items) => {
            if items.len() > max_iters {
                return Err(format!("{ctx}: list length ({}) exceeds limit ({max_iters})", items.len()));
            }
            return Ok(items);
        }
        Val::Num(n) => format!("number '{n}'"),
        Val::Bool(b) => format!("bool '{b}'"),
        Val::Str(s) => format!("string \"{s}\""),
        Val::BareAxis(s) => format!("axis name '{s}'"),
        Val::Mesh(_) => "a mesh".to_string(),
    };
    Err(format!("{ctx}: expected 'range(...)' or list after 'in', got {got}"))
}

/// Actionable error for a statement-level `for x in ...:` loop.
pub(crate) fn statement_for_error(stmt_line: usize) -> String {
    format!(
        "line {stmt_line}: CodeSculpt-Pipe has no 'for' statement; use a list comprehension instead: [expr for x in range(n)] or [expr for x in list] (e.g. union([box(1, 1, 1, at=(x, 0, 0)) for x in [-2, 0, 2]]))"
    )
}
