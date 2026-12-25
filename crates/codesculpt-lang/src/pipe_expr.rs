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
        Val::Lambda(_) => "a function".to_string(),
        Val::Sketch(_) => "a sketch".to_string(),
    };
    Err(format!("{ctx}: expected 'range(...)' or list after 'in', got {got}"))
}

/// Actionable error for a statement-level `for x in ...:` loop.
pub(crate) fn statement_for_error(stmt_line: usize) -> String {
    format!(
        "line {stmt_line}: CodeSculpt-Pipe has no 'for' statement; use a list comprehension instead: [expr for x in range(n)] or [expr for x in list] (e.g. union([box(1, 1, 1, at=(x, 0, 0)) for x in [-2, 0, 2]]))"
    )
}

/// A statement-level `if cond:` (Python block): CodeSculpt has conditional expressions and filters.
pub(crate) fn statement_if_error(stmt_line: usize) -> String {
    format!(
        "line {stmt_line}: no 'if' blocks; use a conditional value `name = a if cond else b` or a filter `[e for x in xs if cond]`"
    )
}

/// Binary operators and keywords that cannot begin an expression of their own. A line that
/// starts with one was meant to carry on the line above (`xs = [1, 2]` / `   + [3, 4]`), but only
/// `|` does that, so the rest would become a statement of its own and be thrown away.
pub(crate) fn leading_operator(chars: &[char], i: usize) -> Option<&'static str> {
    let next = chars.get(i + 1).copied();
    let word = |w: &str| {
        let end = i + w.len();
        chars.get(i..end).is_some_and(|s| s.iter().copied().eq(w.chars()))
            && !chars.get(end).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
    };
    Some(match chars.get(i)? {
        '+' => "+",
        '-' => "-",
        '*' => "*",
        '/' => "/",
        '%' => "%",
        '<' if next == Some('=') => "<=",
        '>' if next == Some('=') => ">=",
        '<' => "<",
        '>' => ">",
        '=' if next == Some('=') => "==",
        '=' => "=",
        '!' if next == Some('=') => "!=",
        'a' if word("and") => "and",
        'o' if word("or") => "or",
        'e' if word("else") => "else",
        _ => return None,
    })
}

/// Error for a line that starts with operator `op` at `chars[i]` (line `line`), naming the
/// code line above it and the two ways to continue an expression onto the next line.
pub(crate) fn leading_operator_error(chars: &[char], i: usize, line: usize, op: &str) -> String {
    let line_start = chars[..i].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let line_end = chars[i..].iter().position(|&c| c == '\n').map_or(chars.len(), |p| i + p);
    let here: String = chars[i..line_end].iter().collect();
    let here = here.trim_end();
    // The nearest line above with code on it (blank and comment lines skipped).
    let mut prev = None;
    let mut end = line_start;
    let mut n = line;
    while end > 0 && prev.is_none() {
        let start = chars[..end - 1].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        n -= 1;
        let text: String = chars[start..end - 1].iter().collect();
        let code = strip_line_comment(&text);
        let code = code.trim();
        if !code.is_empty() && !code.starts_with("//") {
            prev = Some((n, code.to_string()));
        }
        end = start;
    }
    // `-1` alone on a line (minus glued to a number) is a value, not the rest of the line above:
    // joining it (`x = 3 -`) would change that line's value, so say to delete or assign it.
    let own = strip_line_comment(here).trim_end();
    if op == "-" && own[1..].starts_with(|c: char| c.is_ascii_digit() || c == '.') && own[1..].parse::<f64>().is_ok() {
        let what = if prev.is_some() { "a line" } else { "a statement" };
        return format!(
            "line {line}: {what} cannot start with '-': '{own}' on a line of its own is a value that would be thrown away; fix: delete line {line}, or assign it (e.g. 'name = {own}')"
        );
    }
    let shown = if here.chars().count() > 40 {
        format!("{}...", here.chars().take(37).collect::<String>())
    } else {
        here.to_string()
    };
    match prev {
        Some((p, code)) => {
            // `name = rhs` opens the parenthesis after the `=`, anything else before the code.
            let eq = code.find('=').filter(|&k| {
                let lhs = code[..k].trim();
                !lhs.is_empty()
                    && lhs.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ',' || c == ' ')
                    && !code[k + 1..].starts_with('=')
            });
            let open = match eq {
                Some(k) => format!("{} = ({}", code[..k].trim_end(), code[k + 1..].trim_start()),
                None => format!("({code}"),
            };
            format!(
                "line {line}: a line cannot start with '{op}': only '|' carries an expression on from the line above, so '{shown}' would be a statement of its own and its value thrown away; fix: end line {p} with '{op}' ({code} {op}) or wrap the expression in parentheses ({open} ... {shown})"
            )
        }
        None => format!(
            "line {line}: a statement cannot start with '{op}' ('{shown}' would be thrown away); remove the '{op}' or assign the value (e.g. 'name = ...')"
        ),
    }
}

/// `text` without a trailing `#` comment (a `#` inside a string is kept).
fn strip_line_comment(text: &str) -> &str {
    let mut quote = None;
    for (k, c) in text.char_indices() {
        match (quote, c) {
            (None, '#') => return &text[..k],
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            _ => {}
        }
    }
    text
}

/// `xs[start:stop:step]` on a list or string, as in Python: negative bounds count from the end,
/// bounds past either end are clamped, a negative step walks backwards (`xs[::-1]` reverses).
pub(crate) fn slice(v: Val, start: Option<i64>, stop: Option<i64>, step: i64, ctx: &str) -> Result<Val, String> {
    if step == 0 {
        return Err(format!("{ctx}: slice step cannot be 0"));
    }
    let pick = |n: usize| -> Vec<usize> {
        let n = n as i64;
        let at = |b: i64, lo: i64, hi: i64| (if b < 0 { b + n } else { b }).clamp(lo, hi);
        let mut out = Vec::new();
        if step > 0 {
            let (mut i, end) = (start.map_or(0, |b| at(b, 0, n)), stop.map_or(n, |b| at(b, 0, n)));
            while i < end {
                out.push(i as usize);
                i += step;
            }
        } else {
            let (mut i, end) = (start.map_or(n - 1, |b| at(b, -1, n - 1)), stop.map_or(-1, |b| at(b, -1, n - 1)));
            while i > end {
                out.push(i as usize);
                i += step;
            }
        }
        out
    };
    match v {
        Val::List(items) => {
            let idx = pick(items.len());
            Ok(Val::List(idx.into_iter().map(|i| items[i].clone()).collect()))
        }
        Val::Str(text) => {
            let chars: Vec<char> = text.chars().collect();
            Ok(Val::Str(pick(chars.len()).into_iter().map(|i| chars[i]).collect()))
        }
        _ => Err(format!("{ctx}: only lists and strings can be sliced (xs[a:b])")),
    }
}
