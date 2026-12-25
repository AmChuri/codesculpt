//! CodeSculpt-Pipe: Declarative pipeline modeling dialect (`name = prim(...) | op(...)`).
//!
//! Grammar overview:
//!   stmt  := ID '=' expr | expr
//!   expr  := pipe_item ('|' pipe_item)*
//!   item  := call | ID | scalar_expr | tuple | list
//!   call  := ID '(' [arg (',' arg)*] ')'
//!   arg   := [ID '='] expr

use crate::curve_profile;
use crate::pipe_expr;
use codesculpt_core::boolean::BoolOp;
use codesculpt_core::math::{Aabb, Vec3};
use codesculpt_core::selector::{EdgeSelector, FaceSelector};
use codesculpt_core::{PolyMesh, Scene};
use std::collections::HashMap;
use std::sync::Arc;
use std::f64::consts::PI;

#[derive(Default)]
struct ArgNames {
    pos: Vec<Option<String>>,
    kw: HashMap<String, String>,
}

type ParsedCallArgs = (Vec<Val>, HashMap<String, Val>, ArgNames);

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Num(f64),
    Str(String),
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    /// `:` inside brackets (slices `xs[a:b:c]`); outside them it is an error.
    Colon,
    Eq,
    Pipe,
    Plus,
    Minus,
    /// `->` of a function value: `(p, n) -> expr`, `p -> expr`.
    Arrow,
    Star,
    Percent,
    Slash,
    SlashSlash,
    Lt,
    Gt,
    Le,
    Ge,
    EqEq,
    Ne,
    Newline,
    Eof,
}

impl Tok {
    /// A line that ends in this token is not finished, so the newline after it does not end
    /// the statement (`xs = [1, 2] +` / `   [3, 4]`).
    fn continues_line(&self) -> bool {
        match self {
            Tok::Pipe
            | Tok::Plus
            | Tok::Minus
            | Tok::Star
            | Tok::Slash
            | Tok::SlashSlash
            | Tok::Percent
            | Tok::Lt
            | Tok::Gt
            | Tok::Le
            | Tok::Ge
            | Tok::EqEq
            | Tok::Ne
            | Tok::Arrow
            | Tok::Eq => true,
            Tok::Ident(w) => matches!(w.as_str(), "and" | "or" | "not" | "if" | "else"),
            _ => false,
        }
    }

    fn describe(&self) -> String {
        match self {
            Tok::Ident(s) => format!("identifier '{s}'"),
            Tok::Num(v) => format!("number '{v}'"),
            Tok::Str(s) => format!("string \"{s}\""),
            Tok::LParen => "'('".into(),
            Tok::RParen => "')'".into(),
            Tok::LBracket => "'['".into(),
            Tok::RBracket => "']'".into(),
            Tok::Comma => "','".into(),
            Tok::Colon => "':'".into(),
            Tok::Eq => "'='".into(),
            Tok::Pipe => "'|'".into(),
            Tok::Plus => "'+'".into(),
            Tok::Minus => "'-'".into(),
            Tok::Arrow => "'->'".into(),
            Tok::Lt => "'<'".into(),
            Tok::Gt => "'>'".into(),
            Tok::Le => "'<='".into(),
            Tok::Ge => "'>='".into(),
            Tok::EqEq => "'=='".into(),
            Tok::Ne => "'!='".into(),
            Tok::Star => "'*'".into(),
            Tok::Percent => "'%'".into(),
            Tok::Slash => "'/'".into(),
            Tok::SlashSlash => "'//'".into(),
            Tok::Newline => "end of line".into(),
            Tok::Eof => "end of input".into(),
        }
    }
}

fn tokenize(src: &str) -> Result<Vec<(Tok, usize)>, String> {
    let mut out = Vec::new();
    // Windows (CRLF) line endings read as plain `\n`, so a `\` continuation, a multi-line
    // string and the line numbers in errors behave the same as in an LF file.
    let chars: Vec<char> = if src.contains("\r\n") {
        src.replace("\r\n", "\n").chars().collect()
    } else {
        src.chars().collect()
    };
    let mut i = 0;
    let mut line = 1usize;
    let mut depth = 0i32;
    // One entry per open bracket: true for an index `xs[` (where `:` makes a slice), false for a
    // list `[` or a `(`.
    let mut brackets: Vec<bool> = Vec::new();
    // True while only whitespace has been seen since the last newline: a `//` there is a
    // comment (C-style), while `a // b` inside a line is floored division.
    let mut at_line_start = true;

    while i < chars.len() {
        let c = chars[i];
        if c == ' ' || c == '\t' || c == '\r' {
            i += 1;
            continue;
        }
        if c == '\\' && i + 1 < chars.len() && chars[i + 1] == '\n' {
            i += 2;
            line += 1;
            continue;
        }
        if c == '#' || (at_line_start && c == '/' && chars.get(i + 1) == Some(&'/')) {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '\n' {
            line += 1;
            i += 1;
            at_line_start = true;
            if depth == 0 {
                // Consume the entire contiguous run of whitespace/newlines/comments in O(N) total
                // time; if the next real character is '|', suppress the newline (multi-line pipe).
                while i < chars.len() {
                    if chars[i] == '\n' {
                        line += 1;
                        i += 1;
                    } else if chars[i] == ' ' || chars[i] == '\t' || chars[i] == '\r' {
                        i += 1;
                    } else if chars[i] == '#' || (chars[i] == '/' && chars.get(i + 1) == Some(&'/')) {
                        while i < chars.len() && chars[i] != '\n' {
                            i += 1;
                        }
                    } else {
                        break;
                    }
                }
                if i < chars.len() && chars[i] == '|' {
                    continue;
                }
                // A line that ends in an operator (`xs = [1, 2] +`) is not finished: carry on.
                if out.last().is_some_and(|(t, _): &(Tok, usize)| t.continues_line()) {
                    at_line_start = false;
                    continue;
                }
                out.push((Tok::Newline, line));
            }
            continue;
        }
        if at_line_start && depth == 0 {
            if let Some(op) = pipe_expr::leading_operator(&chars, i) {
                return Err(pipe_expr::leading_operator_error(&chars, i, line, op));
            }
        }
        at_line_start = false;
        match c {
            '(' => { depth += 1; brackets.push(false); out.push((Tok::LParen, line)); i += 1; }
            ')' => { depth -= 1; brackets.pop(); out.push((Tok::RParen, line)); i += 1; }
            '[' => {
                // `xs[`, `f(x)[`, `rows[0][` and `"abc"[` index; `= [`, `in [`, `, [` start a list
                let index = matches!(out.last(), Some((Tok::RParen | Tok::RBracket | Tok::Str(_), _)))
                    || matches!(out.last(), Some((Tok::Ident(w), _)) if !matches!(w.as_str(), "in" | "if" | "else" | "and" | "or" | "not" | "for" | "assert"));
                depth += 1;
                brackets.push(index);
                out.push((Tok::LBracket, line));
                i += 1;
            }
            ']' => { depth -= 1; brackets.pop(); out.push((Tok::RBracket, line)); i += 1; }
            ',' => { out.push((Tok::Comma, line)); i += 1; }
            '=' if chars.get(i + 1) == Some(&'=') => { out.push((Tok::EqEq, line)); i += 2; }
            '=' => { out.push((Tok::Eq, line)); i += 1; }
            '!' if chars.get(i + 1) == Some(&'=') => { out.push((Tok::Ne, line)); i += 2; }
            '<' if chars.get(i + 1) == Some(&'=') => { out.push((Tok::Le, line)); i += 2; }
            '>' if chars.get(i + 1) == Some(&'=') => { out.push((Tok::Ge, line)); i += 2; }
            '<' => { out.push((Tok::Lt, line)); i += 1; }
            '>' => { out.push((Tok::Gt, line)); i += 1; }
            '|' => { out.push((Tok::Pipe, line)); i += 1; }
            '+' => { out.push((Tok::Plus, line)); i += 1; }
            '-' if chars.get(i + 1) == Some(&'>') => { out.push((Tok::Arrow, line)); i += 2; }
            '-' => { out.push((Tok::Minus, line)); i += 1; }
            '*' => { out.push((Tok::Star, line)); i += 1; }
            '/' if chars.get(i + 1) == Some(&'/') => { out.push((Tok::SlashSlash, line)); i += 2; }
            '/' => { out.push((Tok::Slash, line)); i += 1; }
            '%' => { out.push((Tok::Percent, line)); i += 1; }
            ':' if brackets.last() == Some(&true) => { out.push((Tok::Colon, line)); i += 1; }
            ':' => {
                // `for x in xs:` written as a Python loop: point at list comprehensions.
                let start = out.iter().rposition(|(t, _)| matches!(t, Tok::Newline)).map_or(0, |p| p + 1);
                if matches!(out.get(start..start + 3), Some([(Tok::Ident(f), _), (Tok::Ident(_), _), (Tok::Ident(inkw), _)]) if f == "for" && inkw == "in") {
                    return Err(pipe_expr::statement_for_error(line));
                }
                // `if cond:` written as a Python block: point at conditionals and filters.
                if matches!(out.get(start), Some((Tok::Ident(kw), _)) if kw == "if" || kw == "elif" || kw == "else")
                    && !matches!(out.get(start + 1), Some((Tok::Eq, _)))
                {
                    return Err(pipe_expr::statement_if_error(line));
                }
                let slices = if depth > 0 { " (':' only goes in a slice, xs[a:b])" } else { "" };
                return Err(format!("line {line}: unexpected character ':'{slices}"));
            }
            ';' => { out.push((Tok::Newline, line)); i += 1; }
            '"' | '\'' => {
                let q = c;
                let start_line = line;
                i += 1;
                let mut s = String::new();
                while i < chars.len() && chars[i] != q {
                    if chars[i] == '\n' {
                        line += 1;
                    }
                    // escapes: \n \t \\ \" \' (other backslashes are kept, e.g. Windows paths)
                    if chars[i] == '\\' && i + 1 < chars.len() && matches!(chars[i + 1], 'n' | 't' | '\\' | '"' | '\'') {
                        s.push(match chars[i + 1] {
                            'n' => '\n',
                            't' => '\t',
                            c => c,
                        });
                        i += 2;
                        continue;
                    }
                    s.push(chars[i]);
                    i += 1;
                }
                if i >= chars.len() {
                    return Err(format!("line {start_line}: unterminated string literal"));
                }
                i += 1;
                out.push((Tok::Str(s), start_line));
            }
            c if c.is_ascii_digit() || (c == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit()) => {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_ascii_digit()
                        || chars[i] == '.'
                        || chars[i] == 'e'
                        || chars[i] == 'E'
                        || ((chars[i] == '+' || chars[i] == '-')
                            && i > start
                            && (chars[i - 1] == 'e' || chars[i - 1] == 'E')))
                {
                    i += 1;
                }
                let s: String = chars[start..i].iter().collect();
                let v: f64 = s.parse().map_err(|_| format!("line {line}: invalid number '{s}'"))?;
                // `1e999` parses fine but overflows to inf, which would leak into geometry and exports.
                if !v.is_finite() {
                    return Err(format!("line {line}: non-finite number '{s}' (out of range)"));
                }
                out.push((Tok::Num(v), line));
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let s: String = chars[start..i].iter().collect();
                out.push((Tok::Ident(s), line));
            }
            '!' => return Err(format!("line {line}: unexpected character '!' (use 'not' for negation, '!=' for not equal)")),
            '&' => return Err(format!("line {line}: unexpected character '&' (use 'and' for logical AND)")),
            _ => return Err(format!("line {line}: unexpected character '{c}'")),
        }
    }
    out.push((Tok::Eof, line));
    Ok(out)
}

type CachedChecks = (
    Option<codesculpt_core::boolean::OverlapCheck>,
    Option<codesculpt_core::boolean::OverlapCheck>,
);
type PipeVal = (Val, Option<(bool, bool)>, CachedChecks);
type CertifiedMesh = (PolyMesh, Option<(bool, bool)>, CachedChecks);

#[derive(Debug, Clone)]
pub(crate) enum Val {
    Num(f64),
    Bool(bool),
    Str(String),
    /// A selector is string-like, but numeric errors should distinguish x from "x".
    BareAxis(String),
    List(Vec<Val>),
    /// Shared with the scene part and the variable it came from, so reading a part into a
    /// boolean costs no copy of its mesh.
    Mesh(Arc<PolyMesh>),
    /// A function for `fn=`: `(p, n) -> expr`, `p -> expr` or the name of a `def`.
    Lambda(Arc<Lambda>),
    /// A flat 2D region with holes (`rect2d`, `circle2d`, ...; see `sketch_ops`).
    Sketch(Arc<codesculpt_core::sketch::Sketch>),
}

/// A function value. Its body is a token range of the running script (as a `def` body is), so it
/// lives for one run; `name` is the `def` it came from, or "fn" for an inline one.
#[derive(Debug)]
pub(crate) struct Lambda {
    name: String,
    def: MacroDef,
}

impl Val {
    pub(crate) fn as_num(&self, ctx: &str) -> Result<f64, String> {
        match self {
            Val::Num(n) => Ok(*n),
            Val::BareAxis(s) => {
                // `-x` is a signed axis (`dir=-y`); as a number it is still the unset name.
                let s = s.trim_start_matches('-');
                Err(format!("{ctx}: expected number, got axis name '{s}' (assign a number to '{s}' before use)"))
            }
            _ => Err(format!("{ctx}: expected number")),
        }
    }
    pub(crate) fn as_bool(&self, ctx: &str) -> Result<bool, String> {
        match self {
            Val::Bool(b) => Ok(*b),
            Val::Num(n) => Ok(*n != 0.0),
            _ => Err(format!("{ctx}: expected bool")),
        }
    }
    fn as_str(&self, ctx: &str) -> Result<&str, String> {
        match self {
            Val::Str(s) | Val::BareAxis(s) => Ok(s.as_str()),
            _ => Err(format!("{ctx}: expected string")),
        }
    }
    fn into_concat_text(self, ctx: &str) -> Result<String, String> {
        match self {
            Val::Str(s) => Ok(s),
            Val::Num(n) if n.is_finite() => Ok(no_negative_zero(n).to_string()),
            _ => Err(format!("{ctx}: expected number")),
        }
    }
    fn as_vec3(&self, ctx: &str) -> Result<Vec3, String> {
        match self {
            Val::List(v) if v.len() == 3 => Ok(Vec3::new(
                v[0].as_num(ctx)?,
                v[1].as_num(ctx)?,
                v[2].as_num(ctx)?,
            )),
            _ => Err(format!("{ctx}: expected 3-tuple (x, y, z)")),
        }
    }
    fn as_rgba(&self, ctx: &str) -> Result<[f32; 4], String> {
        match self {
            Val::List(v) if v.len() == 3 => Ok([
                v[0].as_num(ctx)? as f32,
                v[1].as_num(ctx)? as f32,
                v[2].as_num(ctx)? as f32,
                1.0,
            ]),
            Val::List(v) if v.len() == 4 => Ok([
                v[0].as_num(ctx)? as f32,
                v[1].as_num(ctx)? as f32,
                v[2].as_num(ctx)? as f32,
                v[3].as_num(ctx)? as f32,
            ]),
            _ => Err(format!("{ctx}: expected RGB (r, g, b) or RGBA (r, g, b, a) tuple")),
        }
    }
    pub(crate) fn as_vec3_list(&self, ctx: &str) -> Result<Vec<Vec3>, String> {
        match self {
            // Three elements with no tuple among them can only be one point, so a wrong
            // element is reported as such, wherever it sits.
            Val::List(v)
                if v.len() == 3
                    && (matches!(v[0], Val::Num(_))
                        || !v.iter().any(|e| matches!(e, Val::List(_)))) =>
            {
                Ok(vec![self.as_vec3(ctx)?])
            }
            Val::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    out.push(it.as_vec3(ctx)?);
                }
                Ok(out)
            }
            _ => Err(format!("{ctx}: expected (x,y,z) or [(x,y,z), ...]")),
        }
    }
    pub(crate) fn as_vec2_list(&self, ctx: &str) -> Result<Vec<(f64, f64)>, String> {
        match self {
            Val::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    match it {
                        Val::List(p) if p.len() == 2 => {
                            out.push((p[0].as_num(ctx)?, p[1].as_num(ctx)?));
                        }
                        _ => return Err(format!("{ctx}: expected list of (a, b) pairs")),
                    }
                }
                Ok(out)
            }
            _ => Err(format!("{ctx}: expected list of (a, b) pairs")),
        }
    }
    fn as_mesh(&self, ctx: &str) -> Result<PolyMesh, String> {
        match self {
            Val::Mesh(m) => Ok((**m).clone()),
            Val::Sketch(_) => Err(crate::sketch_ops::not_a_mesh(ctx)),
            _ => Err(format!("{ctx}: expected mesh")),
        }
    }
    fn contains_mesh(&self) -> bool {
        matches!(self, Val::Mesh(_)) || matches!(self, Val::List(xs) if xs.iter().any(Self::contains_mesh))
    }
}

const MAX_PARSE_DEPTH: usize = 128;
pub(crate) const MAX_BATCH_POINTS: usize = 512;

/// Every item of a non-empty list as a mesh (a list piped or passed where a mesh is expected).
fn mesh_list(items: Vec<Val>, ctx: &str) -> Result<Vec<PolyMesh>, String> {
    if items.is_empty() {
        return Err(format!("{ctx}: expected mesh, got an empty list"));
    }
    if items.len() > MAX_BATCH_POINTS {
        return Err(format!("{ctx}: list of {} meshes exceeds limit ({MAX_BATCH_POINTS})", items.len()));
    }
    items
        .into_iter()
        .enumerate()
        .map(|(i, v)| match v {
            Val::Mesh(m) => Ok(Arc::unwrap_or_clone(m)),
            Val::Sketch(_) => Err(crate::sketch_ops::not_a_mesh(&format!("{ctx} (item {i})"))),
            _ => Err(format!("{ctx}: expected mesh or list of meshes (item {i} is not a mesh)")),
        })
        .collect()
}
// Keep repeated string joins bounded across loops and macro calls in one evaluation.
const MAX_JOIN_BYTES: usize = 16 * 1024 * 1024;
const MAX_COMP_ITERS: usize = 2048;
// Guards against runaway scripts (a playground or server runs untrusted code). The counts are
// generous: a 200 x 200 grid built through two `def`s is 40,200 comprehension steps and 80,000
// calls (3 M tokens of work, about half a second). What bounds the time is `MAX_EVAL_WORK`: the
// tokens the interpreter steps through, plus `MACRO_CALL_WORK` per def call for its set-up, which
// is deterministic, unlike a clock. 50 M is about 5 s (some 10 M tokens a second).
const MAX_TOTAL_COMP_STEPS: usize = 1_000_000;
const MAX_MACRO_DEPTH: usize = 16;
/// Most face corners a `fn=` function runs on in one call (one call per corner).
const MAX_FN_CORNERS: usize = 262_144;
const MAX_MACRO_CALLS: usize = 1_000_000;
const MAX_EVAL_WORK: usize = 50_000_000;
const MACRO_CALL_WORK: usize = 16;

/// Count-like arguments must be whole non-negative integers; `param` names them in the error.
fn whole_count_named(v: f64, param: &str, ctx: &str) -> Result<usize, String> {
    if v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= 1.0e9 {
        Ok(v as usize)
    } else {
        Err(format!("{ctx}: {param} must be a whole number >= 0 (got {v})"))
    }
}

/// Both dialects validate the level before casting it to an integer.
pub(crate) fn make_icosphere(r: f64, level: f64, op_id: u32, ctx: &str) -> Result<PolyMesh, String> {
    use codesculpt_core::primitives::{icosphere_face_count, MAX_ICOSPHERE_SUBDIV as MAX};
    if !r.is_finite() || r <= 1e-9 {
        return Err(format!("{ctx}: icosphere requires positive radius (r={r})"));
    }
    let subdiv = whole_count_named(level, "icosphere subdivision levels", ctx)?;
    if subdiv > MAX {
        return Err(format!(
            "{ctx}: icosphere subdiv={subdiv} ({} faces) exceeds max subdiv {MAX} ({} faces)",
            icosphere_face_count(subdiv),
            icosphere_face_count(MAX),
        ));
    }
    Ok(codesculpt_core::primitives::make_icosphere(r, subdiv, op_id))
}

/// Count-like arguments (segs, levels, n, degree) must be whole non-negative integers.
pub(crate) fn whole_count(v: f64, ctx: &str) -> Result<usize, String> {
    if v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= 1.0e9 {
        Ok(v as usize)
    } else {
        Err(format!("{ctx}: count arguments (segs, levels, n, degree) must be whole numbers >= 0 (got {v})"))
    }
}


/// Orients a z-axis primitive (cyl/cone/pipe) along `axis=` x, y or z in any case (default z).
/// Any other value is an error, never a silent z.
fn orient_along_axis(m: &mut PolyMesh, axis: Option<&Val>, ctx: &str) -> Result<(), String> {
    match axis {
        None => {}
        Some(Val::Str(s) | Val::BareAxis(s)) => match s.to_lowercase().as_str() {
            "x" => m.rotate_deg(0.0, 90.0, 0.0),
            "y" => m.rotate_deg(90.0, 0.0, 0.0),
            "z" => {}
            _ => return Err(format!("{ctx}: invalid axis '{s}' (use x, y, z)")),
        },
        // A bare x, y or z that names a variable or part arrives here as that value.
        Some(v) => {
            let got = match v {
                Val::Num(n) => n.to_string(),
                Val::Bool(b) => b.to_string(),
                Val::List(_) => "a list".into(),
                _ => "a mesh".into(),
            };
            return Err(format!("{ctx}: invalid axis: got {got}, not x, y or z (quote the axis if a variable or part has that name)"));
        }
    }
    Ok(())
}

/// `a <op> b` for the comparison operators: numbers compare by value, strings and bools by
/// `==`/`!=` only.
/// Points for `hull()`: a part's vertices, an `(x, y, z)` point, or lists of either (nested).
fn collect_hull_points(v: &Val, out: &mut Vec<Vec3>, ctx: &str) -> Result<(), String> {
    match v {
        Val::Mesh(m) => out.extend_from_slice(&m.verts),
        Val::List(items) if items.len() == 3 && items.iter().all(|i| matches!(i, Val::Num(_))) => out.push(v.as_vec3(ctx)?),
        Val::List(items) => {
            for item in items {
                collect_hull_points(item, out, ctx)?;
            }
        }
        _ => return Err(format!("{ctx}: hull takes parts, (x, y, z) points, or lists of them")),
    }
    Ok(())
}

fn compare_vals(lhs: &Val, rhs: &Val, op: &Tok, ctx: &str) -> Result<bool, String> {
    Ok(match (lhs, rhs, op) {
        // a bare x, y or z reads as its name: `ax == "z"` in a `def` with `ax=z`
        (Val::Str(a) | Val::BareAxis(a), Val::Str(b) | Val::BareAxis(b), Tok::EqEq) => a == b,
        (Val::Str(a) | Val::BareAxis(a), Val::Str(b) | Val::BareAxis(b), Tok::Ne) => a != b,
        (Val::Bool(a), Val::Bool(b), Tok::EqEq) => a == b,
        (Val::Bool(a), Val::Bool(b), Tok::Ne) => a != b,
        // lists and tuples compare item by item: (1, 2) == [1, 2]
        (Val::List(a), Val::List(b), Tok::EqEq | Tok::Ne) => {
            let mut same = a.len() == b.len();
            for (x, y) in a.iter().zip(b) {
                if !same {
                    break;
                }
                same = compare_vals(x, y, &Tok::EqEq, ctx)?;
            }
            same == (*op == Tok::EqEq)
        }
        (Val::List(_), Val::List(_), _) => return Err(format!("{ctx}: lists compare only with == or !=")),
        _ => {
            let (a, b) = (lhs.as_num(ctx)?, rhs.as_num(ctx)?);
            match op {
                Tok::Lt => a < b,
                Tok::Gt => a > b,
                Tok::Le => a <= b,
                Tok::Ge => a >= b,
                Tok::EqEq => a == b,
                _ => a != b,
            }
        }
    })
}

fn check_finite(v: f64, ctx: &str) -> Result<f64, String> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("{ctx}: non-finite numeric result ({v})"))
    }
}

/// The axis of radial and deform, given by keyword or position: z when absent, else the first
/// letter of a string, as mirror and align read it; the kernel refuses a letter other than x, y or
/// z. Any other value used to mean z.
fn axis_letter(v: Option<&Val>, ctx: &str) -> Result<char, String> {
    let got = match v {
        None => return Ok('z'),
        Some(Val::Str(s) | Val::BareAxis(s)) => {
            return s
                .chars()
                .next()
                .ok_or_else(|| format!("{ctx}: invalid axis '' (use x, y, z)"))
        }
        // A bare x, y or z that names a variable or part arrives here as that value.
        Some(Val::Num(n)) => n.to_string(),
        Some(Val::Bool(b)) => b.to_string(),
        Some(Val::List(_)) => "a list".to_string(),
        Some(Val::Mesh(_)) => "a mesh".to_string(),
        Some(Val::Lambda(_)) => "a function".to_string(),
        Some(Val::Sketch(_)) => "a sketch".to_string(),
    };
    Err(format!("{ctx}: invalid axis: got {got}, not x, y or z (quote the axis if a variable or part has that name)"))
}

/// The direction `deform("shear")` moves vertices in, and its sign: `x|y|z`, `+x` or `-x` etc.
/// Absent, it is x for a z axis and z for an x or y axis.
fn shear_dir(v: Option<&Val>, axis: char, ctx: &str) -> Result<(char, f64), String> {
    let got = match v {
        None => return Ok((if matches!(axis.to_ascii_lowercase(), 'x' | 'y') { 'z' } else { 'x' }, 1.0)),
        Some(Val::Str(s) | Val::BareAxis(s)) => {
            let t = s.trim();
            let (sign, rest) = match t.strip_prefix('-') {
                Some(r) => (-1.0, r),
                None => (1.0, t.strip_prefix('+').unwrap_or(t)),
            };
            return match rest.to_ascii_lowercase().as_str() {
                "x" => Ok(('x', sign)),
                "y" => Ok(('y', sign)),
                "z" => Ok(('z', sign)),
                _ => Err(format!("{ctx}: invalid shear dir '{s}' (use x, y, z, -x, -y or -z; quote a signed one: dir=\"-y\")")),
            };
        }
        Some(Val::Num(n)) => n.to_string(),
        Some(Val::Bool(b)) => b.to_string(),
        Some(Val::List(_)) => "a list".to_string(),
        Some(Val::Mesh(_)) => "a mesh".to_string(),
        Some(Val::Lambda(_)) => "a function".to_string(),
        Some(Val::Sketch(_)) => "a sketch".to_string(),
    };
    Err(format!("{ctx}: invalid shear dir: got {got}, not x, y or z (quote the axis if a variable or part has that name)"))
}

/// A result of `-0.0` becomes `0.0`, so it never prints or exports as `-0`.
fn no_negative_zero(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

/// Result of a new maths function: an error if not finite (as `sqrt`), and `0.0` for `-0.0`.
fn finite_result(v: f64, ctx: &str) -> Result<Val, String> {
    Ok(Val::Num(no_negative_zero(check_finite(v, ctx)?)))
}

/// `a % b` as in Python: the remainder takes the sign of `b`, so `-1 % 3` is 2. `None` when `b` is 0.
fn floored_rem(a: f64, b: f64) -> Option<f64> {
    if b == 0.0 {
        return None;
    }
    let r = a % b;
    let r = if r != 0.0 && (r < 0.0) != (b < 0.0) { r + b } else { r };
    Some(no_negative_zero(r))
}

/// SplitMix64 finaliser: every input bit affects every output bit.
fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// A `rand` argument must be a whole number within 2^32. Platform maths (`sin`, `cos`, `atan2`, `pow`)
/// can differ in the last bit between native and WASM; below 2^32 that cannot turn one whole number into
/// another, so such a value passed straight in fails on at least one target (from 2^52 up every double is
/// whole). A whole number computed from it (`round`, a subtraction) can still differ between targets.
/// The message leaves the value out: the targets print it with different digits.
pub(crate) fn rand_arg(v: f64, arg: &str, ctx: &str) -> Result<f64, String> {
    if v.fract() == 0.0 && v.abs() <= 4_294_967_296.0 {
        Ok(v)
    } else {
        Err(format!("{ctx}: {arg} must be a whole number from -2^32 to 2^32, such as a loop index or a literal seed"))
    }
}

/// `rand(i, seed)`: a number in `[0, 1)` fixed by its two arguments. There is no generator state,
/// so the same arguments give the same number on every run and platform, whatever the call order.
fn seeded_rand(i: f64, seed: f64) -> f64 {
    let h = mix64(no_negative_zero(i).to_bits() ^ mix64(no_negative_zero(seed).to_bits()));
    (h >> 11) as f64 / (1u64 << 53) as f64
}

pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
    let ab: Vec<char> = a.chars().collect();
    let bb: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=bb.len()).collect();
    let mut curr = vec![0usize; bb.len() + 1];
    for (i, &ca) in ab.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in bb.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[bb.len()]
}

pub(crate) fn check_allowed_kwargs(kw: &HashMap<String, Val>, allowed: &[&str], ctx: &str) -> Result<(), String> {
    if kw.is_empty() {
        return Ok(());
    }
    let mut unknown: Vec<&str> = kw
        .keys()
        .map(|k| k.as_str())
        .filter(|k| !allowed.contains(k))
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    unknown.sort_unstable();
    let first = unknown[0];
    let suggestion = allowed
        .iter()
        .map(|&cand| (edit_distance(first, cand), cand))
        .filter(|&(d, _)| d <= 2)
        .min_by_key(|&(d, _)| d)
        .map(|(_, cand)| format!(" — did you mean '{cand}'?"))
        .unwrap_or_default();
    if allowed.is_empty() {
        Err(format!("{ctx}: unknown keyword argument '{first}' (accepts positional arguments only)"))
    } else {
        Err(format!(
            "{ctx}: unknown keyword argument '{first}'{suggestion} (valid: {})",
            allowed.join(", ")
        ))
    }
}

pub(crate) fn warn_if_clamped(scene: &mut Scene, op: &str, param: &str, requested: usize, lo: usize, hi: usize) {
    if requested < lo || requested > hi {
        let clamped = requested.clamp(lo, hi);
        scene.push_warning(format!(
            "{op}: {param}={requested} clamped to {clamped} (supported range {lo}..={hi})"
        ));
    }
}

/// Segments round a circle of `radius`: `requested` held to `lo..=hi` (with a warning when it
/// is outside), or, under `chord_tol()`, at least as many as the budget needs, up to
/// `MAX_CHORD_SEGS` (with a warning when even that many are too few).
pub(crate) fn circle_segs(scene: &mut Scene, op: &str, radius: f64, requested: usize, lo: usize, hi: usize) -> usize {
    let Some(tol) = scene.chord_tol else {
        warn_if_clamped(scene, op, "segs", requested, lo, hi);
        return requested.clamp(lo, hi);
    };
    let max = codesculpt_core::primitives::MAX_CHORD_SEGS;
    let (segs, capped) = codesculpt_core::primitives::segs_for_chord_tol(radius, tol, requested, max);
    if capped {
        let dev = radius * (1.0 - (std::f64::consts::PI / max as f64).cos());
        scene.push_warning(format!(
            "{op}: chord_tol({tol}) on r={radius:.4} needs more than {max} segments; at {max} the facets sit up to {dev:.6} inside the circle"
        ));
    }
    segs.max(lo)
}

/// Float noise a material value may carry and still count as in range (silent), e.g. `1.0000001`.
const RANGE_NOISE: f32 = 1e-6;

/// A material number (`metallic=3`, `ior=5`) outside `lo..=hi` that the caller clamps: the warning
/// to give, or `None` when it is in range. `hi = INFINITY` is a lower bound only.
fn number_clamp_warning(op: &str, param: &str, v: f32, lo: f32, hi: f32) -> Option<String> {
    if !(v < lo - RANGE_NOISE || v > hi + RANGE_NOISE) {
        return None;
    }
    let range = if hi.is_finite() { format!("{lo}..={hi}") } else { format!("{lo}..") };
    Some(format!("{op}: {param}={v} clamped to {} (supported range {range})", v.clamp(lo, hi)))
}

/// A colour (`color=`, `emissive=`, vcolor `low=`) with a channel outside 0..1 that the caller
/// clamps: the warning to give, or `None` when every channel is in range. `given` holds the
/// channels as written (3 or 4); `over_hint` names the usual cause of a channel above 1.
fn colour_clamp_warning(op: &str, param: &str, given: &[f32], kind: &str, over_hint: &str) -> Option<String> {
    let over = given.iter().any(|&c| c > 1.0 + RANGE_NOISE);
    if !over && !given.iter().any(|&c| c < -RANGE_NOISE) {
        return None;
    }
    let list = |clamp: bool| {
        given
            .iter()
            .map(|&c| if clamp { c.clamp(0.0, 1.0) } else { c }.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let hint = if over { format!("; {over_hint}") } else { String::new() };
    Some(format!(
        "{op}: {param}=({}) clamped to ({}) ({kind} channels are 0..1{hint})",
        list(false),
        list(true)
    ))
}

/// The warning for a colour argument outside 0..1: 0-255 values are the usual cause.
fn rgba_clamp_warning(op: &str, param: &str, given: &[f32]) -> Option<String> {
    colour_clamp_warning(op, param, given, "colour", "divide 0-255 values by 255")
}

/// How many channels a colour argument was written with (3 or 4).
fn channels_given(v: &Val) -> usize {
    match v {
        Val::List(items) => items.len().min(4),
        _ => 4,
    }
}

/// Maximum number of positional arguments each function accepts.
fn max_call_positional(name: &str) -> Option<usize> {
    Some(match name {
        "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "abs" | "deg" | "rad" => 1,
        "atan2" => 2,
        "floor" | "ceil" | "round" => 1,
        "pow" | "rand" => 2,
        "clamp" | "lerp" | "linspace" => 3,
        "exp" | "log" | "sign" => 1,
        "hypot" => 2,
        "ease" | "pingpong" | "wave" => 1,
        "animate" => 2,
        "len" | "sum" => 1,
        "fit" => 1,
        "param" => 2,
        "rrect" => 4,
        "ellipse" | "lens" => 3,
        "superellipse" => 4,
        "pot" => 2,
        "tray" | "lidbox" => 3,
        "plaque" => 3,
        "star" => 2,
        "teardrop" => 2,
        "polyhedron" => 2,
        "peg" => 2,
        "dovetail" => 3,
        "snap_hook" => 4,
        "magnet" => 2,
        "color_change" => 2,
        "lithophane" | "layer_colors" | "split_for_bed" => 1,
        "arrange" | "print" => 1,
        "copies" => 2,
        "bezier" => 2,
        "nurbs" | "bspline" | "spline" => 3,
        "clearance" | "section" => 2,
        "expect" => 1,
        "features" | "facts" => 1,
        "checkpoint" | "rollback" | "del" | "remove" | "units" | "unit" | "chord_tol" => 1,
        "undo" => 0,
        "box" => 3,
        "cyl" | "cylinder" | "prism" => 4,
        "cone" | "frustum" => 4,
        "sphere" => 2,
        "ellipsoid" => 5,
        "capsule" => 4,
        "conform" => 5,
        "heightfield" => 4,
        "load_csv" => 3,
        "load_json" => 2,
        "noise" | "scatter" => 4,
        "icosphere" => 2,
        "torus" => 3,
        "revolve" => 2,
        "arc_tube" => 7,
        "tube" => 3,
        "extrude2d" => 3,
        "pipe" | "hollow_cyl" => 5,
        "loft" => 3,
        "sheet" => 3,
        "nurbs_surface" => 6,
        "thread" | "helix" => 5,
        "sweep" => 2,
        "text3d" | "text" => 3,
        "gear" => 7,
        "load_scene" | "load_solid" => 2,
        "load" | "import" => 2,
        "outline" | "trace" => 3,
        "heightmap" => 1,
        "pivot" => 2,
        "smooth" => 3,
        "flat" => 1,
        "obj_up" => 1,
        "camera" => 2,
        "light" => 3,
        "lights" | "world" => 1,
        _ => return None,
    })
}

/// Most positional arguments each pipeline op reads (not counting the piped mesh).
fn max_pipe_positional(op_name: &str) -> Option<usize> {
    Some(match op_name {
        "add" | "union" | "cut" | "sub" | "diff" | "intersect" => 1,
        "smooth_add" | "smooth_cut" | "smooth_intersect" => 2,
        "bevel" => 3,
        "fillet" | "chamfer" => 3,
        "displace" => 2,
        "emboss" | "deboss" => 1,
        "repair" => 0,
        "shell" | "extrude" | "subsurf" | "subdiv" => 2,
        "inset" => 3,
        "move" | "translate" | "rot" | "rotate" | "scale" => 3,
        "color" => 4,
        "align_z0" => 1,
        "align" => 3,
        "on" | "place_on" => 2,
        "mat" | "material" => 5,
        "mirror" => 2,
        "pattern_linear" | "array" | "pattern_radial" | "radial" => 3,
        "decimate" | "lod" | "remesh" | "group" => 1,
        "flat" | "lay_flat" | "hull" => 0,
        "print" => 0,
        "pivot" => 1,
        "smooth" | "unwrap" | "uv" | "box_uv" => 2,
        "offset" => 1,
        "intent" => 4,
        "vcolor" | "bake_color" => 1,
        "solidify" | "bisect" => 3,
        "deform" => 5,
        _ => return None,
    })
}

pub(crate) fn check_positional_count(n: usize, max: Option<usize>, allowed_kw: Option<&[&str]>, ctx: &str) -> Result<(), String> {
    let Some(max) = max else { return Ok(()) };
    if n <= max {
        return Ok(());
    }
    let kws = match allowed_kw {
        Some(k) if !k.is_empty() => format!("; keywords: {}", k.join(", ")),
        _ => String::new(),
    };
    Err(format!("{ctx}: takes at most {max} positional argument(s), got {n}{kws}"))
}

/// `slots` names the parameter each positional argument fills, in order. Fails when there are more
/// positional arguments than slots, or when a filled slot's parameter is also given by keyword. Such
/// an argument used to be ignored: deform("curve", path=p, "x") warped along z.
fn check_positional_slots(n: usize, slots: &[&str], kw: &HashMap<String, Val>, ctx: &str) -> Result<(), String> {
    if n > slots.len() {
        return Err(format!("{ctx}: takes at most {} positional argument(s) ({}), got {n}", slots.len(), slots.join(", ")));
    }
    match slots[..n].iter().find(|s| kw.contains_key(**s)) {
        Some(s) => Err(format!("{ctx}: parameter '{s}' passed both positionally and by keyword (positional order: {})", slots.join(", "))),
        None => Ok(()),
    }
}

const CALL_NAMES: &[&str] = &[
    "expect",
    "box", "cyl", "cylinder", "prism", "cone", "frustum", "sphere", "icosphere", "torus", "revolve", "arc_tube", "tube", "extrude2d",
    "pipe", "hollow_cyl", "loft", "sheet", "thread", "helix", "sweep", "text3d", "text", "gear", "load", "import", "outline", "heightmap", "trace", "fit", "rrect", "ellipse", "superellipse", "lens", "pot", "tray", "lidbox", "plaque", "star", "teardrop", "polyhedron", "peg", "dovetail", "snap_hook", "magnet", "color_change", "lithophane", "layer_colors", "split_for_bed", "load_scene", "load_solid", "bezier", "nurbs", "nurbs_surface", "hull",
    "bspline", "spline", "clearance", "section", "features", "facts", "checkpoint", "rollback", "undo", "units", "unit", "chord_tol", "del", "remove", "group", "inst", "instance", "sqrt", "sin",
    "cos", "tan", "asin", "acos", "atan", "atan2", "abs", "deg", "rad", "floor", "ceil", "round", "min", "max", "clamp", "pow", "rand", "len", "sum", "exp", "log", "sign", "hypot", "linspace",
    "arrange", "copies", "print", "obj_up", "camera", "light", "lights", "world", "animate", "lerp", "ease", "pingpong", "wave", "param",
    "rect2d", "circle2d", "poly2d", "slot2d", "text2d", "union2d", "add2d", "cut2d", "intersect2d", "offset2d", "fillet2d", "chamfer2d",
    "mirror2d", "move2d", "rot2d", "scale2d", "array2d", "radial2d",
];

/// Helpers a script may still define for itself (`def lerp(a, b, x) = ...` predates them): a
/// `def` of one of these names shadows the built-in instead of being refused.
const SHADOWABLE_CALLS: &[&str] = &[
    "animate", "lerp", "ease", "pingpong", "wave", "exp", "log", "sign", "hypot", "linspace", "ellipse", "superellipse",
    "lens", "hull", "nurbs_surface", "chord_tol", "rect2d", "circle2d", "poly2d", "slot2d", "text2d", "union2d", "add2d", "cut2d",
    "intersect2d", "offset2d", "fillet2d", "chamfer2d", "mirror2d", "move2d", "rot2d", "scale2d", "array2d", "radial2d", "smooth_add",
    "smooth_cut", "smooth_intersect",
];

/// Time variables every run defines (a still: `t = 0`, `frame = 0`, `frames = 1`, `fps = 24`).
/// A script's own assignment, a saved scalar or a part of the same name wins.
pub const TIME_VARS: [&str; 4] = ["t", "frame", "frames", "fps"];

/// Variables a run starts with: the clock's time variables, then the scene's saved scalars.
fn seed_vars(scene: &Scene) -> HashMap<String, Val> {
    let mut vars = HashMap::new();
    let c = scene.anim.clock;
    let values = [c.t(), f64::from(c.frame), f64::from(c.frames), c.fps];
    for (name, v) in TIME_VARS.iter().zip(values) {
        // a part called `frame` (a picture frame) keeps its name
        if scene.get_part(name).is_err() {
            vars.insert((*name).to_string(), Val::Num(v));
        }
    }
    for (k, &v) in scene.scalars() {
        vars.insert(k.clone(), Val::Num(v));
    }
    vars
}

const PIPE_OP_NAMES: &[&str] = &[
    "add", "union", "cut", "sub", "diff", "intersect", "bevel", "shell", "extrude", "inset", "subsurf",
    "subdiv", "move", "translate", "rot", "rotate", "scale", "align_z0", "align", "on", "place_on", "mat", "material",
    "color", "mirror", "pattern_linear", "array", "pattern_radial", "radial", "decimate", "lod", "smooth", "flat",
    "solidify", "deform", "unwrap", "uv", "vcolor", "bake_color", "remesh", "bisect", "pivot", "group", "repair", "fillet", "chamfer", "displace", "lay_flat",
    "print", "emboss", "deboss", "hull", "box_uv", "smooth_add", "smooth_cut", "smooth_intersect", "union2d", "add2d", "cut2d",
    "intersect2d", "offset2d", "fillet2d", "chamfer2d", "mirror2d", "move2d", "rot2d", "scale2d", "array2d", "radial2d",
];

/// Names an agent reaches for to set up a shot; a near-miss suggestion for them (`sun` -> `sin`) would mislead.
const RENDER_SCENE_NAMES: &[&str] = &[
    "lamp", "sun", "spot", "point_light", "spot_light", "sun_light", "area_light", "env", "sky", "environment", "hdri", "cam",
];
const RENDER_SCENE_HINT: &str = " (lights: `light(\"area\"|\"point\"|\"spot\"|\"sun\", at=, power=)` or a rig `lights(\"studio\")`; \
     camera: `camera(\"hero\")` or `camera(at, look)`; background: `world(\"sky\")` or `world(hdri=\"x.hdr\")`)";

/// " — did you mean 'x'?" for the closest known name, plus the full list of accepted names.
fn unknown_name_hint(name: &str, known: &[&str]) -> String {
    // Meaning beats spelling: `cube` is one edit from `tube`, but it means `box`.
    match crate::repair::synonym(name) {
        Some(crate::repair::Synonym::Rename(k)) => return format!(" (did you mean '{k}'?); accepted: {}", known.join(", ")),
        Some(crate::repair::Synonym::Hint(h)) => return format!(" ({h})"),
        None => {}
    }
    let lower = name.to_lowercase();
    let best = known.iter().map(|k| (edit_distance(&lower, k), *k)).min();
    let suggestion = match best {
        _ if RENDER_SCENE_NAMES.contains(&lower.as_str()) => RENDER_SCENE_HINT.to_string(),
        // `p | light()`: the stage calls are statements, not pipe ops
        _ if matches!(lower.as_str(), "camera" | "light" | "lights" | "world") => {
            format!(" ({lower}() sets the scene on its own line, it does not change a part: write `{lower}(...)` as a statement)")
        }
        Some((d, k)) if d <= 2.max(name.len() / 3) => format!(" (did you mean '{k}'?)"),
        _ => String::new(),
    };
    format!("{suggestion}; accepted: {}", known.join(", "))
}

/// Append a compact 1-line usage signature when a progressive-topic op fails so agents can self-correct without an extra `inspect(topic=...)` turn.
fn attach_topic_usage_hint(name: &str, err: String) -> String {
    if let Some(usage) = crate::op_usage_hint(name) {
        if !err.contains("usage:") {
            return format!("{err} (usage: {usage})");
        }
    }
    err
}

fn is_reserved_constant(name: &str) -> bool {
    matches!(name, "true" | "True" | "false" | "False" | "pi" | "PI")
}

fn is_bare_selector_kw(id: &str) -> bool {
    matches!(
        id,
        "vertical"
            | "horizontal"
            | "top_rim"
            | "bottom_rim"
            | "outer_rim"
            | "rim"
            | "sharp"
            | "boundary"
            | "all"
            | "top"
            | "bottom"
            | "front"
            | "back"
            | "left"
            | "right"
            | "sides"
            | "side"
            | "x"
            | "y"
            | "z"
            | "min"
            | "center"
            | "mid"
            | "max"
    )
}

/// True for a builtin function, pipe op, keyword or reserved constant (`x`, `pi`, `all`...): such a
/// word cannot name a part.
pub fn is_builtin_name(name: &str) -> bool {
    CALL_NAMES.contains(&name)
        || PIPE_OP_NAMES.contains(&name)
        || crate::geom_ops::CALLS.contains(&name)
        || crate::geom_ops::PIPE_OPS.contains(&name)
        || matches!(name, "def" | "for" | "in" | "range" | "if" | "else" | "and" | "or" | "not" | "assert")
        || is_reserved_constant(name)
}

fn allowed_call_kwargs(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "abs" | "deg" | "rad" => &["x"],
        "atan2" => &["y", "x"],
        "floor" | "ceil" | "round" => &["x"],
        "min" | "max" => &[],
        "clamp" => &["x", "lo", "hi"],
        "lerp" => &["a", "b", "x"],
        "exp" | "log" | "sign" => &["x"],
        "hypot" => &["x", "y"],
        "linspace" => &["start", "stop", "n"],
        "ease" | "pingpong" => &["x"],
        "wave" => &["period"],
        "animate" => &["frames", "fps", "seconds", "turntable"],
        "pow" => &["base", "exp"],
        "rand" => &["i", "seed"],
        "len" | "sum" => &["xs", "list"],
        "fit" => &["kind"],
        "param" => crate::param_ops::PARAM_KW,
        "rrect" => &["w", "d", "r", "segs"],
        "ellipse" => &["rx", "ry", "segs", "at"],
        "superellipse" => &["a", "b", "n", "segs", "at"],
        "lens" => &["a", "b", "segs", "at"],
        "pot" => &["h", "d", "base", "neck", "lip", "belly", "wall", "segs", "rim", "rot", "rotate", "at", "z0"],
        "tray" => &["w", "d", "h", "wall", "r", "floor", "rim", "rot", "rotate", "at", "z0"],
        "lidbox" => &["w", "d", "h", "wall", "r", "lid", "fit", "print", "rim"],
        "plaque" => &["w", "d", "t", "r", "border", "border_h", "rot", "rotate", "at", "z0"],
        "star" => &["r", "h", "points", "inner", "rot", "rotate", "at", "z0"],
        "teardrop" => &["d", "len", "rot", "rotate", "at", "z0"],
        "polyhedron" => &["points", "faces", "rot", "rotate", "at", "z0"],
        "peg" => &["d", "h", "fit"],
        "dovetail" => &["w", "h", "len", "angle", "fit"],
        "snap_hook" => &["w", "t", "len", "bead", "rot", "rotate", "at", "z0"],
        "magnet" => &["d", "h", "fit", "rot", "rotate", "at"],
        "color_change" => &["z", "slot"],
        "lithophane" => crate::fab_ops::LITHOPHANE_KW,
        "layer_colors" => crate::fab_ops::LAYER_COLORS_KW,
        "split_for_bed" => crate::fab_ops::SPLIT_KW,
        "arrange" => crate::arrange_ops::ARRANGE_KW,
        "copies" => crate::arrange_ops::COPIES_KW,
        "print" => crate::arrange_ops::PRINT_KW,
        "bezier" => &["points", "pts", "segs", "segments"],
        "nurbs" | "bspline" | "spline" => &["points", "pts", "degree", "deg", "segs", "segments", "weights", "interp"],
        "clearance" => &["a", "b"],
        "expect" => crate::expect::EXPECT_KEYS,
        "section" => &["part", "p", "z"],
        "features" | "facts" => &["part", "p"],
        "checkpoint" | "rollback" | "del" | "remove" => &["name", "tag"],
        "group" => &["path", "name", "parts", "children"],
        "inst" | "instance" => &["part", "mesh", "proto", "at", "pos", "rot", "rotate", "scale", "group", "parent", "name"],
        "units" | "unit" => &["name", "unit"],
        "chord_tol" => &["tol"],
        "undo" => &[],
        "box" => &["sx", "x", "w", "width", "sy", "y", "d", "depth", "sz", "z", "h", "height", "rot", "rotate", "at", "center", "z0"],
        "cyl" | "cylinder" | "prism" => &["r", "radius", "h", "height", "len", "length", "segs", "segments", "sides", "axis", "rot", "rotate", "at", "center", "z0"],
        "cone" | "frustum" => &["r0", "r_bot", "r_bottom", "r1", "r_top", "h", "height", "segs", "segments", "axis", "rot", "rotate", "at", "center", "z0"],
        "sphere" => &["r", "radius", "segs", "segments", "rings", "rot", "rotate", "at", "center", "z0"],
        "ellipsoid" => crate::geom_ops::ELLIPSOID_KW,
        "capsule" => crate::geom_ops::CAPSULE_KW,
        "merge" => crate::geom_ops::MERGE_KW,
        "conform" => crate::geom_ops::CONFORM_KW,
        "heightfield" => crate::geom_ops::HEIGHTFIELD_KW,
        "load_csv" => crate::geom_ops::LOAD_CSV_KW,
        "load_json" => crate::geom_ops::LOAD_JSON_KW,
        "noise" => crate::geom_ops::NOISE_KW,
        "scatter" => crate::geom_ops::SCATTER_KW,
        "icosphere" => &["r", "radius", "subdiv", "subdivisions", "level", "levels", "rot", "rotate", "at", "center", "z0"],
        "torus" => &["R", "major", "r", "minor", "segs", "segments", "rings", "rot", "rotate", "at", "center", "z0"],
        "revolve" => &["profile", "points", "pts", "segs", "segments", "rot", "rotate", "at", "center", "z0"],
        "arc_tube" => &["center", "at", "rx", "r_x", "rz", "r_z", "start", "start_deg", "a0", "end", "end_deg", "a1", "r", "tube_r", "radius", "segs", "segments", "arc_segs", "rot", "rotate", "z0"],
        "tube" => &["points", "pts", "r", "radius", "segs", "segments", "closed", "rot", "rotate", "at", "center", "z0"],
        "extrude2d" => &["points", "pts", "z0", "z1", "holes", "rot", "rotate", "at", "center"],
        "pipe" | "hollow_cyl" => &["r_out", "ro", "outer", "r", "r_in", "ri", "inner", "h", "height", "len", "length", "segs", "segments", "axis", "rot", "rotate", "at", "center", "z0"],
        "loft" => &["sections", "profiles", "segs", "segments", "thickness", "t", "wall", "align", "rot", "rotate", "at", "center", "z0"],
        "sheet" => &["rows", "grid", "points", "pts", "thickness", "t", "wall", "wrap_u", "closed", "rot", "rotate", "at", "center", "z0"],
        "nurbs_surface" => &[
            "grid", "points", "pts", "weights", "degree_u", "degree_v", "tol", "thickness", "t", "wrap_u", "closed", "rot", "rotate", "at", "center", "z0",
        ],
        "hull" => &["parts", "points", "rot", "rotate", "at", "center", "z0"],
        "thread" | "helix" => &["r_minor", "r_min", "r_in", "r0", "r", "r_major", "r_maj", "r_out", "r1", "pitch", "p", "turns", "n", "segs", "segments", "rot", "rotate", "at", "center", "z0"],
        "sweep" => &["profile", "path", "closed", "scale_end", "taper", "twist", "twist_deg", "rot", "rotate", "at", "center", "z0"],
        "text3d" | "text" => &["text", "size", "h", "height", "depth", "d", "t", "font", "index", "tol", "rot", "rotate", "at", "center", "z0"],
        "gear" => &[
            "teeth", "z", "n", "module", "m", "h", "height", "pressure_angle", "pa", "bore", "bore_r", "helix", "helix_steps", "rot", "rotate", "at", "center", "z0",
        ],
        "load_scene" | "load_solid" => &["path", "yup", "plate"],
        "load" | "import" => &["path", "file", "yup", "plate", "rot", "rotate", "at", "center", "z0"],
        "outline" => &["path", "file", "z0", "z1", "scale", "width", "height", "center", "tol", "rot", "rotate", "at"],
        "heightmap" => &["path", "file", "width", "height", "depth", "base", "invert", "res", "smooth", "center", "rot", "rotate", "at", "z0"],
        "trace" => &[
            "path", "file", "z0", "z1", "width", "height", "scale", "threshold", "invert", "smooth", "simplify", "min_area", "stroke", "holes", "center", "rot", "rotate", "at",
        ],
        "pivot" => &["mode", "at"],
        "smooth" => &["angle", "weighted"],
        "flat" => &[],
        "obj_up" => &["axis"],
        "camera" => crate::stage_ops::CAMERA_KW,
        "light" => crate::stage_ops::LIGHT_KW,
        "lights" => crate::stage_ops::LIGHTS_KW,
        "world" => crate::stage_ops::WORLD_KW,
        _ => return None,
    })
}

fn allowed_pipe_kwargs(op_name: &str) -> Option<&'static [&'static str]> {
    Some(match op_name {
        "add" | "union" | "cut" | "sub" | "diff" | "intersect" => &["other", "at", "fillet", "blend", "segs", "segments"],
        "smooth_add" | "smooth_cut" | "smooth_intersect" => &["other", "r", "radius", "at", "segs", "segments"],
        "bevel" | "fillet" => &["edges", "w", "width", "r", "radius", "segs", "segments", "shape"],
        "chamfer" => &["edges", "w", "width", "r", "radius", "segs", "segments"],
        "displace" => &["image", "pattern", "depth", "map", "where", "repeat", "edge", "invert"],
        "emboss" | "deboss" => crate::fab_ops::EMBOSS_KW,
        "shell" => &["t", "thickness", "wall", "open_top"],
        "extrude" => &["faces", "dist", "d"],
        "inset" => &["faces", "amt", "amount", "depth"],
        "subsurf" | "subdiv" => &["levels", "level", "n", "crease"],
        "move" | "translate" | "rot" | "rotate" | "scale" | "align_z0" | "flat" | "lay_flat" | "hull" => &[],
        "color" => &["alpha", "opacity", "a", "faces", "tag"],
        "align" => &["axis", "mode", "val", "to"],
        "on" | "place_on" => &["base", "gap"],
        "mat" | "material" => &[
            "name",
            "color",
            "metallic",
            "m",
            "roughness",
            "r",
            "alpha",
            "opacity",
            "a",
            "emissive",
            "emissive_strength",
            "transmission",
            "ior",
            "double_sided",
            "faces",
            "tag",
            "map",
            "rough_map",
            "bump_map",
            "normal_map",
            "maps",
            "bump",
            "tile",
            "project",
        ],
        "mirror" => &["axis", "union"],
        "pattern_linear" | "array" => &["count", "n", "step", "union"],
        "pattern_radial" | "radial" => &["count", "n", "r", "radius", "axis", "union"],
        "decimate" | "lod" => &["ratio", "faces", "target_faces"],
        "repair" => &["tol", "holes", "max_hole", "min_part"],
        "smooth" => &["angle", "weighted"],
        "pivot" => &["mode", "at"],
        "solidify" => &["t", "thickness", "offset", "open_top"],
        "deform" => &["mode", "axis", "dir", "path", "corners", "angle", "factor", "subdivs", "amount", "amp", "scale", "octaves", "seed"],
        "unwrap" | "uv" => &["angle", "margin", "fn", "faces"],
        "box_uv" => &["scale", "axis", "rect"],
        "vcolor" | "bake_color" => &["color", "low", "high", "ramp", "axis", "sun", "shadow", "ambient", "steps", "ao", "faces", "multiply", "fn"],
        "offset" => crate::geom_ops::OFFSET_KW,
        "intent" => &["kind"],
        "merge" => &["parts"],
        "remesh" => &["voxel_size", "size"],
        "bisect" => &["normal", "offset", "clear_inner"],
        "group" => &["path", "name"],
        "print" => &crate::arrange_ops::PRINT_KW[1..],
        _ => return None,
    })
}

#[derive(Clone, Debug)]
struct MacroParam {
    name: String,
    default_range: Option<(usize, usize)>,
}

/// One `for names in iterable [if cond]...` clause of a list comprehension, as token ranges.
struct CompClause {
    names: Vec<String>,
    iter_start: usize,
    iter_end: usize,
    /// Token ranges of the clause's `if` conditions.
    filters: Vec<(usize, usize)>,
}

#[derive(Clone, Debug)]
struct MacroDef {
    params: Vec<MacroParam>,
    body_start: usize,
    body_end: usize,
}

struct NameOnlyMaterial {
    line: usize,
    material: codesculpt_core::Material,
    used: bool,
    other_owner: Option<String>,
}

struct Parser<'a> {
    toks: &'a [(Tok, usize)],
    pos: usize,
    depth: usize,
    stmts: usize,
    comp_steps: usize,
    join_bytes_left: usize,
    macro_depth: usize,
    macro_calls: usize,
    /// Tokens stepped through so far (see `MAX_EVAL_WORK`).
    work: usize,
    scene: &'a mut Scene,
    vars: HashMap<String, Val>,
    macros: HashMap<String, MacroDef>,
    last_stmt_bare_selector: Option<(usize, String, String)>,
    /// Part being assigned by the current `name = ...` statement (for warning locations).
    current_target: Option<String>,
    pending_group: Option<String>,
    /// `| print(...)` settings for the part this statement assigns
    pending_print: Option<codesculpt_core::bambu::ObjectSettings>,
    bool_read_depth: usize,
    consumed_reads: Vec<String>,
    refined_reads: Vec<String>,
    invariant_err: Option<crate::LangError>,
    /// First name-only assignment for each material in this evaluation.
    name_only_mats: HashMap<String, NameOnlyMaterial>,
    /// `expect()` results so far, in script order.
    expects: Vec<crate::expect::ExpectCheck>,
    /// Runs `expect(..., printable=)` (codesculpt-print, passed in by the CLI and MCP server).
    print_check: Option<crate::expect::PrintCheck>,
    /// `param()` declarations of this evaluation, in order.
    declared_params: Vec<codesculpt_core::params::Param>,
    /// Lights named automatically in this run (`light1`, `light2` ...).
    light_seq: usize,
}

#[inline]
fn is_boolean_op(name: &str) -> bool {
    matches!(name, "add" | "union" | "cut" | "sub" | "diff" | "intersect" | "smooth_add" | "smooth_cut" | "smooth_intersect")
}

#[inline]
fn is_inplace_refinement_op(name: &str) -> bool {
    matches!(
        name,
        "bevel"
            | "shell"
            | "extrude"
            | "inset"
            | "subsurf"
            | "subdiv"
            | "mat"
            | "material"
            | "color"
            | "decimate"
            | "lod"
            | "smooth"
            | "flat"
            | "solidify"
            | "deform"
            | "unwrap"
            | "uv"
            | "remesh"
            | "bisect"
    )
}

impl<'a> Parser<'a> {
    fn enter(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_PARSE_DEPTH {
            // A bracket or call enters two parser levels (pipe, then unary), and the
            // statement itself takes the first two.
            return Err(format!(
                "line {}: expression nesting exceeds limit ({MAX_PARSE_DEPTH} parser levels; \
                 a bracket or call takes two, so about {} deep)",
                self.line(),
                MAX_PARSE_DEPTH / 2 - 1
            ));
        }
        Ok(())
    }
    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].0
    }
    fn line(&self) -> usize {
        self.toks[self.pos].1
    }
    fn bump(&mut self) -> Tok {
        self.work += 1;
        let t = self.toks[self.pos].0.clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }
    fn expect(&mut self, expected: &Tok) -> Result<(), String> {
        if self.peek() == expected {
            self.bump();
            Ok(())
        } else {
            Err(format!("line {}: expected {}, got {}", self.line(), expected.describe(), self.peek().describe()))
        }
    }

    fn run(&mut self) -> Result<(), String> {
        while !matches!(self.peek(), Tok::Eof) {
            while matches!(self.peek(), Tok::Newline) {
                self.bump();
            }
            if matches!(self.peek(), Tok::Eof) {
                break;
            }
            self.stmts += 1;
            let max_stmts = self.scene.max_statements;
            if max_stmts > 0 && self.stmts > max_stmts {
                return Err(format!("script exceeds maximum statement limit ({max_stmts})"));
            }
            self.parse_stmt()?;
            if !matches!(self.peek(), Tok::Newline | Tok::Eof) {
                return Err(format!(
                    "line {}: unexpected {} after end of statement (one statement per line, or separate with ';')",
                    self.line(),
                    self.peek().describe()
                ));
            }
            while matches!(self.peek(), Tok::Newline) {
                self.bump();
            }
        }
        if let Some((line, name, sel)) = self.last_stmt_bare_selector.take() {
            let fallback = self.scene.last_part_name().unwrap_or("none").to_string();
            if self.scene.strict_manifold {
                return Err(format!(
                    "line {line}: '{name} = {sel}' evaluates to selector keyword '{sel}', not a part (no part '{name}' was created; export would fall back to '{fallback}')"
                ));
            }
            self.scene.push_warning(format!(
                "line {line}: '{name} = {sel}' evaluates to selector keyword '{sel}', not a part; exporting '{fallback}'"
            ));
        }
        if self.scene.last_part_name().is_none() {
            // a script that only drew sketches exports nothing: say how to make a part
            let mut sketches: Vec<&String> =
                self.vars.iter().filter(|(k, v)| !k.starts_with('_') && matches!(v, Val::Sketch(_))).map(|(k, _)| k).collect();
            sketches.sort();
            if let Some(name) = sketches.first() {
                self.scene.push_warning(format!(
                    "'{name}' is a 2D sketch, not a part, so nothing is exported: make it a solid, e.g. part = extrude2d({name}, 0, 5) (or revolve, loft, sweep; topic sketch)"
                ));
            }
        }
        self.warn_name_only_mats();
        crate::param_ops::finish(self.scene, std::mem::take(&mut self.declared_params));
        Ok(())
    }

    /// Only warn when both definitions are used by faces in the final scene.
    /// A part can be replaced or deleted later in the script, and its palette
    /// can retain unused entries after reassignment.
    fn warn_name_only_mats(&mut self) {
        let mut checks = std::mem::take(&mut self.name_only_mats);
        if checks.is_empty() {
            return;
        }
        let mut previous = None;
        for node in self.scene.placed_nodes() {
            // Consecutive instances share their prototype.
            if previous.is_some_and(|mesh| Arc::ptr_eq(mesh, node.mesh)) {
                continue;
            }
            previous = Some(node.mesh);
            let materials = &node.mesh.materials;
            if !materials.iter().any(|m| checks.contains_key(&m.name)) {
                continue;
            }
            let mut used = vec![false; materials.len()];
            for face in &node.mesh.faces {
                if let Some(slot) = used.get_mut(face.mat_id as usize) {
                    *slot = true;
                }
            }
            for (mat, active) in materials.iter().zip(used) {
                if !active {
                    continue;
                }
                let Some(check) = checks.get_mut(&mat.name) else {
                    continue;
                };
                if *mat == check.material {
                    check.used = true;
                } else if check.other_owner.is_none() {
                    check.other_owner = Some(node.name.to_owned());
                }
            }
        }
        let mut conflicts: Vec<_> = checks
            .into_iter()
            .filter_map(|(name, check)| {
                check
                    .other_owner
                    .filter(|_| check.used)
                    .map(|owner| (check.line, name, owner))
            })
            .collect();
        conflicts.sort_unstable();
        for (line, name, owner) in conflicts {
            self.scene.push_warning(format!(
                "line {line}: mat(\"{name}\") with only a name creates a default material. To reuse the material on {owner}, repeat its arguments."
            ));
        }
    }

    /// `load()` / `load_scene()` of a `.3mf`: its parts (every plate, or `plate=N`), with a
    /// note when a multi-plate project was laid out plate by plate. `None` for other files.
    fn load_3mf_plates(&mut self, path: &str, plate: Option<&Val>, ctx: &str) -> Result<Option<Vec<(String, PolyMesh)>>, String> {
        let plate = plate.map(|v| whole_count(v.as_num(ctx)?, ctx)).transpose()?;
        if !std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("3mf")) {
            return match plate {
                Some(_) => Err(format!("{ctx}: plate= is for slicer projects (.3mf), not '{path}'")),
                None => Ok(None),
            };
        }
        let read = self.scene.load_3mf(path, plate).map_err(|e| format!("{ctx}: {e}"))?;
        if plate.is_none() && read.plates > 1 {
            let note = codesculpt_core::import_3mf::plates_note(path, read.plates, read.plate_step, self.scene.unit);
            self.scene.push_note(note);
        }
        Ok(Some(read.parts))
    }

    /// `yup=` turns `.glb` and `.obj` imports; say so when it is given for a format that ignores it.
    fn warn_yup_ignored(&mut self, call: &str, path: &str, yup: Option<bool>) {
        if let (Some(yup), Some(format)) = (yup, codesculpt_core::import::yup_ignored_format(path)) {
            self.scene.push_warning(format!(
                "{call}(\"{path}\", yup={yup}): yup= has no effect on {format} files, which are read as written (Z-up); it applies to .glb and .obj"
            ));
        }
    }

    fn map_scene_err(&mut self, ctx: &str, err: codesculpt_core::SceneError) -> String {
        let typed = crate::LangError::from_scene(ctx, err);
        let msg = typed.to_string();
        if typed.is_invariant_violation() {
            self.invariant_err = Some(typed);
        }
        msg
    }

    /// Store `val` under `name`: meshes become scene parts (unless `_name`), numbers scene scalars.
    /// Store `name = val`; `val_certs` are the (self-intersection, manifold) certificates the
    /// right-hand pipe proved for a mesh value, if any, and `val_checks` the cached
    /// (overlap, self-intersection) verdicts it carried.
    fn assign(
        &mut self,
        name: String,
        val: Val,
        val_certs: Option<(bool, bool)>,
        val_checks: CachedChecks,
        stmt_line: usize,
    ) -> Result<(), String> {
        let stored_val = match val {
            Val::Mesh(mut m) => {
                if !name.starts_with('_') {
                    let ctx = format!("line {stmt_line}");
                    self.scene
                        .set_part_with_checks(name.clone(), Arc::unwrap_or_clone(m), val_certs, val_checks)
                        .map_err(|e| self.map_scene_err(&ctx, e))?;
                    if let Some(st) = self.pending_print.take() {
                        self.scene.slicer.settings.entry(name.clone()).or_default().merge(&st);
                    }
                    if let Some(grp) = self.pending_group.take() {
                        self.scene
                            .set_part_group(&name, grp)
                            .map_err(|e| self.map_scene_err(&ctx, e))?;
                    }
                    crate::bare_expr::mark_provenance(
                        self.scene,
                        &name,
                        std::mem::take(&mut self.consumed_reads),
                        std::mem::take(&mut self.refined_reads),
                    );
                    // Keep Parser::vars synced with the winding-corrected mesh stored in Scene.
                    Val::Mesh(Arc::clone(
                        self.scene
                            .get_part(&name)
                            .map_err(|e| format!("line {stmt_line}: {e}"))?,
                    ))
                } else {
                    if let Some((si, mf)) = val_certs {
                        if let Some(inner) = Arc::get_mut(&mut m) {
                            inner.add_certificates(si, mf);
                        }
                    }
                    Val::Mesh(m)
                }
            }
            Val::Num(n) => {
                if !name.starts_with('_') && n.is_finite() {
                    self.scene.set_scalar(name.clone(), n);
                }
                Val::Num(n)
            }
            // A list of meshes stays a variable (it can be used later, e.g. `add(posts)`), but it
            // is not a part, so say so instead of dropping it from the scene without a word.
            other @ Val::List(_) if !name.starts_with('_') && other.contains_mesh() => {
                let kept = self.scene.get_part(&name).is_ok();
                self.scene
                    .push_warning(crate::bare_expr::named_mesh_list_warning(stmt_line, &name, kept));
                other
            }
            other => other,
        };
        self.vars.insert(name, stored_val);
        Ok(())
    }

    fn parse_stmt(&mut self) -> Result<(), String> {
        let stmt_line = self.line();
        self.last_stmt_bare_selector = None;
        self.current_target = None;
        self.pending_group = None;
        self.pending_print = None;
        self.consumed_reads.clear();
        self.refined_reads.clear();
        // Check `def name(p1, p2=default) = expr`
        if matches!(self.peek(), Tok::Ident(s) if s == "def")
            && !matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::Eq))
        {
            return self.parse_def_stmt();
        }
        if matches!(
            self.toks.get(self.pos..self.pos + 3),
            Some([(Tok::Ident(f), _), (Tok::Ident(_), _), (Tok::Ident(inkw), _)]) if f == "for" && inkw == "in"
        ) {
            return Err(pipe_expr::statement_for_error(stmt_line));
        }
        if matches!(self.peek(), Tok::Ident(s) if s == "if")
            && !matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::Eq))
        {
            return Err(pipe_expr::statement_if_error(stmt_line));
        }
        if matches!(self.peek(), Tok::Ident(s) if s == "assert") && !matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::Eq)) {
            return self.parse_assert_stmt();
        }
        // Check `a, b, c = expr` (a list on the right, one value per name)
        if matches!(self.peek(), Tok::Ident(_)) && matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::Comma)) {
            let mut names = Vec::new();
            let mut k = self.pos;
            loop {
                match (self.toks.get(k).map(|t| &t.0), self.toks.get(k + 1).map(|t| &t.0)) {
                    (Some(Tok::Ident(n)), Some(Tok::Comma)) => {
                        names.push(n.clone());
                        k += 2;
                    }
                    (Some(Tok::Ident(n)), Some(Tok::Eq)) => {
                        names.push(n.clone());
                        k += 2;
                        break;
                    }
                    _ => {
                        names.clear();
                        break;
                    }
                }
            }
            if names.len() > 1 {
                if let Some(bad) = names.iter().find(|n| is_reserved_constant(n)) {
                    return Err(format!("line {stmt_line}: cannot assign to built-in constant '{bad}'"));
                }
                self.pos = k;
                let val = self.parse_expr()?;
                let items = match val {
                    Val::List(items) if items.len() == names.len() => items,
                    Val::List(items) => {
                        return Err(format!("line {stmt_line}: {} names but the right side has {} values", names.len(), items.len()))
                    }
                    _ => return Err(format!("line {stmt_line}: `{} = ...` needs a list on the right", names.join(", "))),
                };
                for (n, v) in names.into_iter().zip(items) {
                    self.assign(n, v, None, (None, None), stmt_line)?;
                }
                return Ok(());
            }
        }
        // Check `ID = expr`
        if let Tok::Ident(name) = self.peek().clone() {
            if self.pos + 1 < self.toks.len() && matches!(self.toks[self.pos + 1].0, Tok::Eq) {
                if is_reserved_constant(&name) {
                    return Err(format!(
                        "line {stmt_line}: cannot assign to built-in constant '{name}'"
                    ));
                }
                self.bump(); // ident
                self.bump(); // '='
                let prev_target = self.current_target.replace(name.clone());
                let rhs_start = self.pos;
                let parsed = self.parse_expr_certified();
                self.current_target = prev_target;
                let (val, val_certs, val_checks) = parsed?;
                let rhs_end = self.pos;
                if rhs_end == rhs_start + 1 {
                    if let Tok::Ident(ref rhs_id) = self.toks[rhs_start].0 {
                        if is_bare_selector_kw(rhs_id) && matches!(&val, Val::Str(s) | Val::BareAxis(s) if s == rhs_id)
                        {
                            self.last_stmt_bare_selector =
                                Some((stmt_line, name.clone(), rhs_id.clone()));
                        }
                    }
                }
                return self.assign(name, val, val_certs, val_checks, stmt_line);
            }
        }
        let expr_start = self.pos;
        let (val, val_certs, val_checks) = self.parse_expr_certified()?;
        let expr_end = self.pos;
        let is_bare_scene_part_ref = expr_end == expr_start + 1
            && matches!(
                self.toks.get(expr_start),
                Some((Tok::Ident(id), _)) if self.scene.get_part(id).is_ok()
            );
        let pending_consumed = std::mem::take(&mut self.consumed_reads);
        let pending_refined = std::mem::take(&mut self.refined_reads);
        match val {
            // A standalone mesh expression in an empty scene is kept as "result".
            Val::Mesh(m) if self.scene.part_names().is_empty() => {
                let ctx = format!("line {stmt_line}");
                self.scene
                    .set_part_with_checks("result", Arc::unwrap_or_clone(m), val_certs, val_checks)
                    .map_err(|e| self.map_scene_err(&ctx, e))?;
                crate::bare_expr::mark_provenance(self.scene, "result", pending_consumed, pending_refined);
            }
            // Naming an existing part on its own line changes nothing; allowed.
            Val::Mesh(_) if is_bare_scene_part_ref => {}
            // Anything else would build a mesh and silently drop it (`plate | cut(...)`).
            Val::Mesh(_) => {
                let head = match (self.toks.get(expr_start), self.toks.get(expr_start + 1)) {
                    (Some((Tok::Ident(id), _)), Some((Tok::Pipe, _))) => Some((
                        id.as_str(),
                        match self.toks.get(expr_start + 2) {
                            Some((Tok::Ident(op), _)) => Some(op.as_str()),
                            _ => None,
                        },
                        self.toks[(expr_start + 2).min(expr_end)..expr_end]
                            .iter()
                            .any(|(t, _)| matches!(t, Tok::Pipe)),
                    )),
                    _ => None,
                };
                return Err(crate::bare_expr::discarded_expr_error(stmt_line, head, false));
            }
            Val::List(_) if val.contains_mesh() => {
                return Err(crate::bare_expr::discarded_expr_error(stmt_line, None, true));
            }
            _ => {}
        }
        Ok(())
    }

    fn parse_def_stmt(&mut self) -> Result<(), String> {
        let def_line = self.line();
        self.bump(); // 'def'
        let macro_name = match self.bump() {
            Tok::Ident(s) => s,
            other => {
                return Err(format!(
                    "line {def_line}: expected macro name after 'def', got {}",
                    other.describe()
                ))
            }
        };
        // names added after scripts were written (animation helpers, the ported geometry calls)
        // may still be defined by a script for itself
        let shadowable = SHADOWABLE_CALLS.contains(&macro_name.as_str())
            || crate::geom_ops::CALLS.contains(&macro_name.as_str())
            || crate::geom_ops::PIPE_OPS.contains(&macro_name.as_str());
        if is_builtin_name(&macro_name) && !shadowable {
            return Err(format!("line {def_line}: cannot redefine built-in '{macro_name}'"));
        }
        self.expect(&Tok::LParen)?;
        let mut params: Vec<MacroParam> = Vec::new();
        let mut seen_default = false;
        while !matches!(self.peek(), Tok::RParen | Tok::Eof) {
            let p_line = self.line();
            let pname = match self.bump() {
                Tok::Ident(s) => s,
                other => {
                    return Err(format!(
                        "line {p_line}: expected parameter name in macro '{macro_name}', got {}",
                        other.describe()
                    ))
                }
            };
            if params.iter().any(|p| p.name == pname) {
                return Err(format!(
                    "line {p_line}: duplicate parameter '{pname}' in macro '{macro_name}'"
                ));
            }
            let default_range = if matches!(self.peek(), Tok::Eq) {
                self.bump(); // '='
                let d_start = self.pos;
                let mut p_depth = 0usize;
                let mut b_depth = 0usize;
                while !matches!(self.peek(), Tok::Eof) {
                    if p_depth == 0 && b_depth == 0 && matches!(self.peek(), Tok::Comma | Tok::RParen) {
                        break;
                    }
                    match self.peek() {
                        Tok::LParen => p_depth += 1,
                        Tok::RParen => p_depth = p_depth.saturating_sub(1),
                        Tok::LBracket => b_depth += 1,
                        Tok::RBracket => b_depth = b_depth.saturating_sub(1),
                        _ => {}
                    }
                    self.bump();
                }
                let d_end = self.pos;
                if d_start == d_end {
                    return Err(format!(
                        "line {p_line}: missing default expression for parameter '{pname}' in macro '{macro_name}'"
                    ));
                }
                seen_default = true;
                Some((d_start, d_end))
            } else {
                if seen_default {
                    return Err(format!(
                        "line {p_line}: non-default parameter '{pname}' follows default parameter in macro '{macro_name}'"
                    ));
                }
                None
            };
            params.push(MacroParam {
                name: pname,
                default_range,
            });
            if matches!(self.peek(), Tok::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&Tok::RParen)?;
        self.expect(&Tok::Eq)?;
        let body_start = self.pos;
        let mut p_depth = 0usize;
        let mut b_depth = 0usize;
        while !matches!(self.peek(), Tok::Newline | Tok::Eof) {
            match self.peek() {
                Tok::LParen => p_depth += 1,
                Tok::RParen => {
                    if p_depth == 0 {
                        return Err(format!("line {}: unmatched ')' in macro '{macro_name}'", self.line()));
                    }
                    p_depth -= 1;
                }
                Tok::LBracket => b_depth += 1,
                Tok::RBracket => {
                    if b_depth == 0 {
                        return Err(format!("line {}: unmatched ']' in macro '{macro_name}'", self.line()));
                    }
                    b_depth -= 1;
                }
                _ => {}
            }
            self.bump();
        }
        if p_depth != 0 || b_depth != 0 {
            return Err(format!("line {def_line}: unclosed delimiter in macro '{macro_name}'"));
        }
        let body_end = self.pos;
        if body_start == body_end {
            return Err(format!("line {def_line}: macro '{macro_name}' requires a body expression after '='"));
        }
        self.macros.insert(
            macro_name,
            MacroDef {
                params,
                body_start,
                body_end,
            },
        );
        Ok(())
    }

    /// End of the expression starting at `from`: the first depth-0 newline, comma, closing
    /// bracket, `for` (comprehension) or `else` (of an outer conditional).
    fn expr_end(&self, from: usize) -> usize {
        let mut depth = 0i32;
        let mut k = from;
        while k < self.toks.len() {
            match &self.toks[k].0 {
                Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBracket => {
                    if depth == 0 {
                        return k;
                    }
                    depth -= 1;
                }
                Tok::Newline | Tok::Eof => return k,
                Tok::Comma | Tok::Colon if depth == 0 => return k,
                Tok::Ident(w) if depth == 0 && (w == "for" || w == "else") => return k,
                _ => {}
            }
            k += 1;
        }
        k
    }

    /// `then if cond else other` (Python order), lazy: only the chosen branch is built.
    fn parse_expr(&mut self) -> Result<Val, String> {
        let start = self.pos;
        let end = self.expr_end(start);
        let mut depth = 0i32;
        let mut if_at = None;
        for (k, (tok, _)) in self.toks.iter().enumerate().take(end).skip(start) {
            match tok {
                Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBracket => depth -= 1,
                Tok::Ident(w) if depth == 0 && w == "if" => {
                    if_at = Some(k);
                    break;
                }
                // `p -> a if c else b`: the conditional is the function's body
                Tok::Arrow if depth == 0 => break,
                _ => {}
            }
        }
        let Some(if_at) = if_at else {
            return self.parse_or();
        };
        let line = self.toks[if_at].1;
        self.pos = if_at + 1;
        let cond = self.parse_or()?.as_bool(&format!("line {line}: condition of 'if'"))?;
        match self.peek() {
            Tok::Ident(w) if w == "else" => {
                self.bump();
            }
            other => return Err(format!("line {line}: expected 'else' after 'if' condition, got {} (write: a if cond else b)", other.describe())),
        }
        let else_at = self.pos;
        if self.expr_end(else_at) == else_at {
            return Err(format!("line {line}: missing expression after 'else' (write: a if cond else b)"));
        }
        if cond {
            self.pos = start;
            let v = self.parse_or()?;
            if self.pos != if_at {
                return Err(format!("line {line}: unexpected {} before 'if'", self.toks[self.pos].0.describe()));
            }
            // skip the else branch (and any chained conditionals in it) without building it
            let mut k = else_at;
            loop {
                k = self.expr_end(k);
                match self.toks.get(k).map(|t| &t.0) {
                    Some(Tok::Ident(w)) if w == "else" => k += 1,
                    _ => break,
                }
            }
            self.pos = k;
            Ok(v)
        } else {
            self.pos = else_at;
            self.parse_expr()
        }
    }

    /// A full expression plus the certificates its pipe proved. Conditionals, logic and comparisons
    /// at the top level go through [`Self::parse_expr`] (no certificates); a plain value or pipe,
    /// which `parse_expr` would reach through the same chain, keeps them.
    fn parse_expr_certified(&mut self) -> Result<PipeVal, String> {
        let start = self.pos;
        let end = self.expr_end(start);
        let mut depth = 0i32;
        let mut plain = true;
        for (tok, _) in self.toks.iter().take(end).skip(start) {
            match tok {
                Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBracket => depth -= 1,
                Tok::Ident(w) if depth == 0 && matches!(w.as_str(), "if" | "else" | "and" | "or" | "not") => {
                    plain = false;
                }
                Tok::Lt | Tok::Gt | Tok::Le | Tok::Ge | Tok::EqEq | Tok::Ne if depth == 0 => plain = false,
                _ => {}
            }
            if !plain {
                break;
            }
        }
        if plain {
            self.parse_pipe_certified()
        } else {
            Ok((self.parse_expr()?, None, (None, None)))
        }
    }

    /// `a or b`, short-circuit: `b` is not evaluated when `a` is true (`x == 0 or 10 / x > 2`).
    fn parse_or(&mut self) -> Result<Val, String> {
        let mut v = self.parse_and()?;
        while matches!(self.peek(), Tok::Ident(w) if w == "or") {
            let line = self.line();
            self.bump();
            let ctx = format!("line {line}: 'or'");
            if v.as_bool(&ctx)? {
                self.skip_operand(false);
                v = Val::Bool(true);
            } else {
                v = Val::Bool(self.parse_and()?.as_bool(&ctx)?);
            }
        }
        Ok(v)
    }

    /// `a and b`, short-circuit: `b` is not evaluated when `a` is false (`x != 0 and 10 / x > 2`).
    fn parse_and(&mut self) -> Result<Val, String> {
        let mut v = self.parse_not()?;
        while matches!(self.peek(), Tok::Ident(w) if w == "and") {
            let line = self.line();
            self.bump();
            let ctx = format!("line {line}: 'and'");
            if v.as_bool(&ctx)? {
                v = Val::Bool(self.parse_not()?.as_bool(&ctx)?);
            } else {
                self.skip_operand(true);
                v = Val::Bool(false);
            }
        }
        Ok(v)
    }

    /// Step over the right operand of a short-circuited `and` / `or` without evaluating it: up to
    /// the end of the expression (`,` `)` `]`, line end, `if` `else` `for`), and for `and` also up to
    /// the next `and` / `or`, which the caller's loop then reads.
    fn skip_operand(&mut self, stop_at_bool_op: bool) {
        let mut depth = 0usize;
        while let Some((tok, _)) = self.toks.get(self.pos) {
            match tok {
                Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBracket if depth == 0 => break,
                Tok::RParen | Tok::RBracket => depth -= 1,
                Tok::Comma | Tok::Colon | Tok::Newline | Tok::Eof if depth == 0 => break,
                Tok::Ident(w) if depth == 0 && matches!(w.as_str(), "if" | "else" | "for") => break,
                Tok::Ident(w) if depth == 0 && stop_at_bool_op && matches!(w.as_str(), "and" | "or") => break,
                _ => {}
            }
            self.pos += 1;
        }
    }

    fn parse_not(&mut self) -> Result<Val, String> {
        if matches!(self.peek(), Tok::Ident(w) if w == "not") {
            let line = self.line();
            self.bump();
            let v = self.parse_not()?;
            return Ok(Val::Bool(!v.as_bool(&format!("line {line}: 'not'"))?));
        }
        self.parse_cmp()
    }

    /// `a < b`, chained as in Python: `0 <= i < n` is `0 <= i and i < n` (each operand built once).
    fn parse_cmp(&mut self) -> Result<Val, String> {
        let mut lhs = self.parse_pipe()?;
        if !matches!(self.peek(), Tok::Lt | Tok::Gt | Tok::Le | Tok::Ge | Tok::EqEq | Tok::Ne) {
            return Ok(lhs);
        }
        let mut all = true;
        while matches!(self.peek(), Tok::Lt | Tok::Gt | Tok::Le | Tok::Ge | Tok::EqEq | Tok::Ne) {
            let line = self.line();
            let op = self.bump();
            let rhs = self.parse_pipe()?;
            let ctx = format!("line {line}: comparison");
            all = compare_vals(&lhs, &rhs, &op, &ctx)? && all;
            lhs = rhs;
        }
        Ok(Val::Bool(all))
    }

    /// True when the rest of this statement (up to a top-level `,` or the end of the line) is
    /// one comparison and nothing else at the top level, e.g. `clearance(a, b) >= 0.25`.
    fn single_comparison_ahead(&self) -> bool {
        let (mut depth, mut cmps) = (0usize, 0usize);
        for (tok, _) in &self.toks[self.pos..] {
            match tok {
                Tok::Newline | Tok::Eof => break,
                Tok::Comma if depth == 0 => break,
                Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBracket => depth = depth.saturating_sub(1),
                Tok::Lt | Tok::Gt | Tok::Le | Tok::Ge | Tok::EqEq | Tok::Ne if depth == 0 => cmps += 1,
                Tok::Ident(s) if depth == 0 && matches!(s.as_str(), "and" | "or" | "not" | "if" | "else") => return false,
                _ => {}
            }
        }
        cmps == 1
    }

    /// `assert cond [, "message"]`: a spatial or numeric contract, for example
    /// `assert clearance(lid, base) >= 0.25, "lid fit"`. A false condition fails the script,
    /// which rolls it back like any other error. From upstream Sculta PR #133 (Faris Basha TM),
    /// on our comparison operators.
    fn parse_assert_stmt(&mut self) -> Result<(), String> {
        let line = self.line();
        self.bump(); // 'assert'
        let ctx = format!("line {line}: assert");
        if matches!(self.peek(), Tok::Newline | Tok::Eof | Tok::Comma) {
            return Err(format!("{ctx}: needs a condition, e.g. assert clearance(lid, base) >= 0.25, \"lid fit\""));
        }
        let start = self.pos;
        let (ok, values) = if self.single_comparison_ahead() {
            let lhs = self.parse_pipe()?;
            let op = self.bump();
            let rhs = self.parse_pipe()?;
            let ok = compare_vals(&lhs, &rhs, &op, &ctx)?;
            let values = match (&lhs, &rhs) {
                (Val::Num(a), Val::Num(b)) => format!(" (left {a}, right {b})"),
                _ => String::new(),
            };
            (ok, values)
        } else {
            match self.parse_expr()? {
                Val::Bool(b) => (b, String::new()),
                other => {
                    return Err(format!(
                        "{ctx}: expects a condition (a comparison < <= > >= == != or and/or/not), got {}",
                        match other {
                            Val::Num(n) => format!("number {n}"),
                            Val::Str(_) => "a string".into(),
                            Val::BareAxis(s) => format!("axis name '{s}'"),
                            Val::List(_) => "a list".into(),
                            Val::Mesh(_) => "a mesh".into(),
                            Val::Lambda(_) => "a function".into(),
                            Val::Sketch(_) => "a sketch".into(),
                            Val::Bool(_) => unreachable!(),
                        }
                    ))
                }
            }
        };
        let text = self.source_text(start, self.pos);
        let message = if matches!(self.peek(), Tok::Comma) {
            self.bump();
            match self.parse_expr()? {
                Val::Str(m) => Some(m),
                _ => return Err(format!("{ctx}: the message after ',' must be a string")),
            }
        } else {
            None
        };
        if !matches!(self.peek(), Tok::Newline | Tok::Eof) {
            return Err(format!("{ctx}: unexpected {} after the condition", self.peek().describe()));
        }
        if ok {
            return Ok(());
        }
        let msg = message.map(|m| format!(": {m}")).unwrap_or_default();
        Err(format!("line {line}: assert failed{msg}: {text}{values}"))
    }

    /// Compact source text of tokens `[start, end)` for diagnostics.
    fn source_text(&self, start: usize, end: usize) -> String {
        let mut out = String::new();
        for (tok, _) in &self.toks[start..end.min(self.toks.len())] {
            let piece = match tok {
                Tok::Ident(s) => {
                    if out.ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        out.push(' ');
                    }
                    s.clone()
                }
                Tok::Num(n) => n.to_string(),
                Tok::Str(s) => format!("\"{s}\""),
                Tok::Comma => ", ".into(),
                Tok::Newline | Tok::Eof => continue,
                Tok::LParen | Tok::RParen | Tok::LBracket | Tok::RBracket => tok.describe().trim_matches('\'').to_string(),
                other => format!(" {} ", other.describe().trim_matches('\'')),
            };
            out.push_str(&piece);
        }
        out
    }

    fn parse_pipe(&mut self) -> Result<Val, String> {
        let (mut val, certs, _) = self.parse_pipe_certified()?;
        if let (Val::Mesh(ref mut m), Some((si, mf))) = (&mut val, certs) {
            if let Some(inner) = Arc::get_mut(m) {
                inner.add_certificates(si, mf);
            }
        }
        Ok(val)
    }

    fn parse_pipe_certified(&mut self) -> Result<PipeVal, String> {
        self.enter()?;
        let res = (|| {
            let head_start = self.pos;
            let mut cur = self.parse_add()?;
            let head_ident = if self.pos == head_start + 1 {
                if let Tok::Ident(ref id) = self.toks[head_start].0 {
                    Some(id.clone())
                } else {
                    None
                }
            } else {
                None
            };
            let mut used_bool_op = false;
            let mut used_refine_op = false;
            let mut pipe_certs: Option<(bool, bool)> = None;
            let mut pipe_checks: CachedChecks =
                if let (Some(id), Val::Mesh(m)) = (head_ident.as_deref(), &cur) {
                    self.scene.part_checks_for_arc(id, m).unwrap_or((None, None))
                } else {
                    (None, None)
                };
            let mut first_pipe = true;
            while matches!(self.peek(), Tok::Pipe) {
                self.bump();
                let line = self.line();
                let op_name = match self.bump() {
                    Tok::Ident(s) => s,
                    other => return Err(format!("line {line}: expected op name after '|', got {}", other.describe())),
                };
                let is_bool = is_boolean_op(&op_name);
                if is_inplace_refinement_op(&op_name) {
                    used_refine_op = true;
                }
                if is_bool {
                    self.bool_read_depth += 1;
                }
                let args_res = self.parse_call_args();
                if is_bool {
                    self.bool_read_depth = self.bool_read_depth.saturating_sub(1);
                    used_bool_op = true;
                }
                let (pos_args, kw_args) = args_res?;
                // 2D sketch ops (topic sketch); a sketch piped into a 3D op says how to make it a solid
                if crate::sketch_ops::is_op(&op_name) {
                    cur = crate::sketch_ops::eval_pipe(self.scene, &cur, &op_name, pos_args, kw_args, line)
                        .map_err(|e| attach_topic_usage_hint(&op_name, e))?;
                    first_pipe = false;
                    pipe_certs = None;
                    pipe_checks = (None, None);
                    continue;
                }
                if matches!(cur, Val::Sketch(_)) {
                    let twin = format!("{op_name}2d");
                    let ctx = crate::sketch_ops::not_a_mesh(&format!("line {line}: | {op_name}()"));
                    return Err(if crate::sketch_ops::is_op(&twin) { format!("{ctx}; or use the 2D op | {twin}(...)") } else { ctx });
                }
                // `[a, b] | merge()` / `a | merge(b)`: the parts in one mesh, no boolean.
                if op_name == "merge" {
                    let ctx = format!("line {line}: | merge()");
                    if let Some(allowed) = allowed_pipe_kwargs("merge") {
                        check_allowed_kwargs(&kw_args, allowed, &ctx)?;
                    }
                    let merged = crate::geom_ops::merge_parts(Some(&cur), &pos_args, &kw_args, &ctx)
                        .map_err(|err| attach_topic_usage_hint("merge", err))?;
                    first_pipe = false;
                    pipe_certs = None;
                    pipe_checks = (None, None);
                    cur = Val::Mesh(Arc::new(merged));
                    continue;
                }
                // `[a, b] | hull()`: the hull of every part and point in the list, with no union first.
                if op_name == "hull" && matches!(cur, Val::List(_)) && pos_args.is_empty() && kw_args.is_empty() {
                    let ctx = format!("line {line}: | hull()");
                    let mut pts = Vec::new();
                    collect_hull_points(&cur, &mut pts, &ctx)?;
                    let op_id = self.scene.next_op();
                    let h = codesculpt_core::ops::convex_hull_points(&pts, op_id).map_err(|e| format!("{ctx}: {e}"))?;
                    first_pipe = false;
                    pipe_certs = None;
                    cur = Val::Mesh(Arc::new(h));
                    continue;
                }
                // `[a, b] | union()` with no operand: the list's own union is the result.
                let list_union = matches!(cur, Val::List(_))
                    && pos_args.is_empty()
                    && kw_args.is_empty()
                    && matches!(op_name.as_str(), "add" | "union");
                let base = self.mesh_or_union(cur, &format!("line {line}: pipe into '{op_name}'"))?;
                if list_union {
                    first_pipe = false;
                    pipe_certs = None;
                    pipe_checks = (None, None);
                    cur = Val::Mesh(base);
                    continue;
                }
                let in_certs = if first_pipe {
                    head_ident
                        .as_deref()
                        .and_then(|id| self.scene.part_certificates_for_arc(id, &base))
                } else {
                    pipe_certs
                };
                let in_checks = if first_pipe {
                    head_ident
                        .as_deref()
                        .and_then(|id| self.scene.part_checks_for_arc(id, &base))
                        .unwrap_or((None, None))
                } else {
                    pipe_checks
                };
                first_pipe = false;
                let (next_mesh, next_certs, next_checks) = self.apply_pipe_op_certified(
                    base,
                    in_certs,
                    in_checks,
                    &op_name,
                    pos_args,
                    kw_args,
                    line,
                )?;
                pipe_certs = next_certs;
                pipe_checks = next_checks;
                cur = Val::Mesh(Arc::new(next_mesh));
            }
            if let Some(id) = head_ident {
                if self.scene.get_part(&id).is_ok() {
                    if used_bool_op {
                        self.consumed_reads.push(id);
                    } else if used_refine_op {
                        self.refined_reads.push(id);
                    }
                }
            }
            Ok((cur, pipe_certs, pipe_checks))
        })();
        self.leave();
        res
    }

    fn parse_add(&mut self) -> Result<Val, String> {
        let mut lhs = self.parse_mul()?;
        while matches!(self.peek(), Tok::Plus | Tok::Minus) {
            let line = self.line();
            let op = self.bump();
            let rhs = self.parse_mul()?;
            let ctx = format!("line {line}: arithmetic");
            // `"book_" + n` joins strings (and numbers) so a palette macro can
            // mint a distinct material name per colour (#445). `-` never joins.
            if op == Tok::Plus && (matches!(lhs, Val::Str(_)) || matches!(rhs, Val::Str(_))) {
                let mut text = lhs.into_concat_text(&ctx)?;
                let suffix = rhs.into_concat_text(&ctx)?;
                self.join_bytes_left = self.join_bytes_left
                    .checked_sub(text.len().saturating_add(suffix.len()))
                    .ok_or_else(|| format!("{ctx}: string joins exceed {MAX_JOIN_BYTES} bytes per evaluation"))?;
                text.push_str(&suffix);
                lhs = Val::Str(text);
                continue;
            }
            // `+` joins lists ([a, b] + [c]); strings were joined above
            if op == Tok::Plus {
                match (lhs, rhs) {
                    (Val::List(mut a), Val::List(b)) => {
                        if a.len() + b.len() > pipe_expr::MAX_JOIN_LEN {
                            return Err(format!(
                                "{ctx}: joined list length ({}) exceeds limit ({})",
                                a.len() + b.len(),
                                pipe_expr::MAX_JOIN_LEN
                            ));
                        }
                        a.extend(b);
                        lhs = Val::List(a);
                        continue;
                    }
                    (a, b) => {
                        if !(matches!(a, Val::Num(_)) && matches!(b, Val::Num(_))) {
                            // an unset x, y or z: say so, as for any other number
                            if let Some(axis) = [&a, &b].into_iter().find(|v| matches!(v, Val::BareAxis(_))) {
                                axis.as_num(&ctx)?;
                            }
                            return Err(format!("{ctx}: '+' needs two numbers, two lists, or a string and a string or number"));
                        }
                        let r = a.as_num(&ctx)? + b.as_num(&ctx)?;
                        lhs = Val::Num(check_finite(r, &ctx)?);
                        continue;
                    }
                }
            }
            let a = lhs.as_num(&ctx)?;
            let b = rhs.as_num(&ctx)?;
            let r = a - b;
            lhs = Val::Num(check_finite(r, &ctx)?);
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<Val, String> {
        let mut lhs = self.parse_unary()?;
        while matches!(self.peek(), Tok::Star | Tok::Slash | Tok::SlashSlash | Tok::Percent) {
            let line = self.line();
            let op = self.bump();
            let rhs = self.parse_unary()?;
            let ctx = format!("line {line}: arithmetic");
            let a = lhs.as_num(&ctx)?;
            let b = rhs.as_num(&ctx)?;
            let r = match op {
                Tok::Star => a * b,
                Tok::Slash => a / b,
                Tok::SlashSlash => pipe_expr::floored_div(a, b).ok_or_else(|| format!("{ctx}: '//' by zero"))?,
                _ => floored_rem(a, b).ok_or_else(|| format!("{ctx}: '%' by zero"))?,
            };
            lhs = Val::Num(check_finite(r, &ctx)?);
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Val, String> {
        self.enter()?;
        let res = if matches!(self.peek(), Tok::Minus) {
            let line = self.line();
            self.bump();
            match self.parse_unary()? {
                // A signed axis (`deform("shear", dir=-y)`); still an error wherever a number is read.
                Val::BareAxis(s) if matches!(s.as_str(), "x" | "y" | "z") => Ok(Val::BareAxis(format!("-{s}"))),
                v => Ok(Val::Num(-v.as_num(&format!("line {line}: unary '-'"))?)),
            }
        } else if matches!(self.peek(), Tok::Plus) {
            self.bump();
            self.parse_unary()
        } else {
            self.parse_postfix()
        };
        self.leave();
        res
    }

    /// `xs[i]` (negative counts from the end), repeatable: `rows[1][0]`.
    fn parse_postfix(&mut self) -> Result<Val, String> {
        let mut v = self.parse_atom()?;
        while matches!(self.peek(), Tok::LBracket) {
            let line = self.line();
            self.bump();
            let ctx = format!("line {line}: index");
            let first = if matches!(self.peek(), Tok::Colon) { None } else { Some(self.parse_expr()?) };
            if matches!(self.peek(), Tok::Colon) {
                // `xs[a:b:c]` (Python slice; any part may be left out)
                let whole = |x: Val| -> Result<i64, String> {
                    let x = x.as_num(&ctx)?;
                    if (x - x.round()).abs() > 1e-9 || x.abs() > 1e12 {
                        return Err(format!("{ctx}: a slice bound must be a whole number (got {x})"));
                    }
                    Ok(x.round() as i64)
                };
                let bound = |this: &mut Self| -> Result<Option<i64>, String> {
                    this.bump(); // ':'
                    if matches!(this.peek(), Tok::Colon | Tok::RBracket) {
                        return Ok(None);
                    }
                    let x = this.parse_expr()?;
                    whole(x).map(Some)
                };
                let start = first.map(whole).transpose()?;
                let stop = bound(self)?;
                let step = if matches!(self.peek(), Tok::Colon) { bound(self)? } else { None };
                match self.bump() {
                    Tok::RBracket => {}
                    other => return Err(format!("line {line}: expected ']' after slice, got {}", other.describe())),
                }
                v = pipe_expr::slice(v, start, stop, step.unwrap_or(1), &ctx)?;
                continue;
            }
            let i = first.ok_or_else(|| format!("{ctx}: missing index"))?.as_num(&ctx)?;
            match self.bump() {
                Tok::RBracket => {}
                other => return Err(format!("line {line}: expected ']' after index, got {}", other.describe())),
            }
            let items = match v {
                Val::List(items) => items,
                // one character of a string, counting Unicode scalar values as len() does
                Val::Str(text) => text.chars().map(|c| Val::Str(c.to_string())).collect(),
                _ => return Err(format!("line {line}: only lists and strings can be indexed")),
            };
            let n = items.len() as i64;
            let k = i.round() as i64;
            let k2 = if k < 0 { n + k } else { k };
            if (i - i.round()).abs() > 1e-9 || k2 < 0 || k2 >= n {
                return Err(format!("line {line}: index {i} out of range for a list of {n} (a string counts its characters)"));
            }
            v = items.into_iter().nth(k2 as usize).unwrap_or(Val::Num(0.0));
        }
        Ok(v)
    }

    fn parse_atom(&mut self) -> Result<Val, String> {
        let line = self.line();
        match self.bump() {
            Tok::Num(n) => Ok(Val::Num(n)),
            Tok::Str(s) => Ok(Val::Str(s)),
            Tok::LParen => {
                // `(p, n) -> expr`: a function value for fn=
                if let Some((params, body_start)) = self.paren_lambda_params() {
                    return Ok(self.inline_lambda(params, body_start));
                }
                if matches!(self.peek(), Tok::RParen) {
                    self.bump();
                    return Ok(Val::List(Vec::new()));
                }
                let first = self.parse_expr()?;
                if matches!(self.peek(), Tok::Comma) {
                    let mut items = vec![first];
                    while matches!(self.peek(), Tok::Comma) {
                        self.bump();
                        if matches!(self.peek(), Tok::RParen) {
                            break;
                        }
                        items.push(self.parse_expr()?);
                    }
                    self.expect(&Tok::RParen)?;
                    Ok(Val::List(items))
                } else {
                    self.expect(&Tok::RParen)?;
                    Ok(first)
                }
            }
            Tok::LBracket => {
                if let Some(for_pos) = self.find_list_comp_for() {
                    return self.parse_list_comp(self.pos, for_pos, line);
                }
                let mut items = Vec::new();
                while !matches!(self.peek(), Tok::RBracket | Tok::Eof) {
                    items.push(self.parse_expr()?);
                    if matches!(self.peek(), Tok::Comma) {
                        self.bump();
                    } else {
                        break;
                    }
                }
                self.expect(&Tok::RBracket)?;
                Ok(Val::List(items))
            }
            Tok::Ident(id) => {
                // `p -> expr`
                if matches!(self.peek(), Tok::Arrow) {
                    self.bump();
                    let body_start = self.pos;
                    return Ok(self.inline_lambda(vec![id], body_start));
                }
                if matches!(self.peek(), Tok::LParen) {
                    let is_bool = is_boolean_op(&id);
                    if is_bool {
                        self.bool_read_depth += 1;
                    }
                    let args_res = self.parse_call_args_named();
                    if is_bool {
                        self.bool_read_depth = self.bool_read_depth.saturating_sub(1);
                    }
                    let (pos_args, kw_args, arg_names) = args_res?;
                    if is_inplace_refinement_op(&id) {
                        if let Some(Some(src_name)) = arg_names.pos.first() {
                            if self.scene.get_part(src_name).is_ok() {
                                self.refined_reads.push(src_name.clone());
                            }
                        }
                    }
                    return self.eval_call(&id, pos_args, kw_args, &arg_names, line);
                }
                match id.as_str() {
                    "true" | "True" => Ok(Val::Bool(true)),
                    "false" | "False" => Ok(Val::Bool(false)),
                    "pi" | "PI" => Ok(Val::Num(PI)),
                    _ => {
                        if let Some(v) = self.vars.get(&id) {
                            if self.bool_read_depth > 0 && self.scene.get_part(&id).is_ok() {
                                self.consumed_reads.push(id.clone());
                            }
                            Ok(v.clone())
                        } else if let Ok(m) = self.scene.get_part(&id) {
                            if self.bool_read_depth > 0 {
                                self.consumed_reads.push(id.clone());
                            }
                            Ok(Val::Mesh(Arc::clone(m)))
                        } else if let Some(def) = self.macros.get(&id) {
                            // a def named without a call is a function value: uv(fn=shade)
                            Ok(Val::Lambda(Arc::new(Lambda { name: id.clone(), def: def.clone() })))
                        } else if matches!(id.as_str(), "x" | "y" | "z") {
                            Ok(Val::BareAxis(id))
                        } else if is_bare_selector_kw(id.as_str()) {
                            Ok(Val::Str(id))
                        } else {
                            // a stray `f` should not be pointed at the time variable `t`
                            let mut candidates: Vec<String> =
                                self.vars.keys().filter(|k| !TIME_VARS.contains(&k.as_str())).cloned().collect();
                            for p in self.scene.part_names() {
                                if !self.vars.contains_key(&p) {
                                    candidates.push(p);
                                }
                            }
                            let lower = id.to_lowercase();
                            let best = candidates
                                .iter()
                                .map(|k| (edit_distance(&lower, &k.to_lowercase()), k.as_str()))
                                .min();
                            let hint = match best {
                                Some((d, k)) if d <= 2.max(id.len() / 3) => format!(" (did you mean '{k}'?)"),
                                _ if id.starts_with('_') => {
                                    " (`_`-prefixed names are local to a single eval and are not saved to the scene)"
                                        .into()
                                }
                                _ => String::new(),
                            };
                            Err(format!("line {line}: unknown identifier '{id}'{hint}"))
                        }
                    }
                }
            }
            other => Err(format!("line {line}: unexpected {}", other.describe())),
        }
    }

    /// Just after `(`: the parameter names and body start of `(a, b) -> body`, if that is what
    /// follows.
    fn paren_lambda_params(&self) -> Option<(Vec<String>, usize)> {
        let mut k = self.pos;
        let mut params = Vec::new();
        loop {
            match self.toks.get(k).map(|t| &t.0) {
                Some(Tok::RParen) => {
                    return matches!(self.toks.get(k + 1), Some((Tok::Arrow, _))).then_some((params, k + 2));
                }
                Some(Tok::Ident(name)) => {
                    params.push(name.clone());
                    k += 1;
                    match self.toks.get(k).map(|t| &t.0) {
                        Some(Tok::Comma) => k += 1,
                        Some(Tok::RParen) => {}
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
    }

    /// A function value whose body starts at `body_start` and runs to the `,`, `)`, `]`, `|` or
    /// line end that closes it. The body is checked when the function is called.
    fn inline_lambda(&mut self, params: Vec<String>, body_start: usize) -> Val {
        let mut k = body_start;
        let mut depth = 0usize;
        while let Some((tok, _)) = self.toks.get(k) {
            match tok {
                Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBracket if depth == 0 => break,
                Tok::RParen | Tok::RBracket => depth -= 1,
                Tok::Comma | Tok::Pipe if depth == 0 => break,
                Tok::Newline | Tok::Eof => break,
                _ => {}
            }
            k += 1;
        }
        self.pos = k;
        let params = params.into_iter().map(|name| MacroParam { name, default_range: None }).collect();
        Val::Lambda(Arc::new(Lambda { name: "fn".into(), def: MacroDef { params, body_start, body_end: k } }))
    }

    /// The function a `fn=` argument names: an inline `(p, n) -> ...`, a def, or a def's name
    /// as a string.
    fn fn_arg(&self, v: &Val, ctx: &str) -> Result<Arc<Lambda>, String> {
        match v {
            Val::Lambda(l) => Ok(Arc::clone(l)),
            Val::Str(name) => match self.macros.get(name) {
                Some(def) => Ok(Arc::new(Lambda { name: name.clone(), def: def.clone() })),
                None => Err(format!(
                    "{ctx}: fn=\"{name}\" is not a def; pass fn=(p, n) -> ... or define `def {name}(p, n) = ...` first"
                )),
            },
            _ => Err(format!("{ctx}: fn= takes a function, `(p, n) -> ...` or the name of a def (topic uv)")),
        }
    }

    /// Call `f` once per face corner of `mesh` (or of the faces `sel` picks) with the corner's
    /// position `p` and flat normal `n` as `(x, y, z)` lists, in face order.
    fn per_corner<T>(
        &mut self,
        mesh: &PolyMesh,
        f: &Lambda,
        sel: Option<&FaceSelector>,
        line: usize,
        ctx: &str,
        mut convert: impl FnMut(&Val) -> Result<T, String>,
    ) -> Result<Vec<(usize, Vec<T>)>, String> {
        let corners: usize = mesh.faces.iter().map(|face| face.verts.len()).sum();
        if corners > MAX_FN_CORNERS {
            return Err(format!(
                "{ctx}: fn= runs once per face corner and this part has {corners} (limit {MAX_FN_CORNERS}); decimate() it or pick faces="
            ));
        }
        let picked: Option<Vec<usize>> = sel.map(|s| s.select(mesh));
        let faces: Vec<usize> = picked.unwrap_or_else(|| (0..mesh.faces.len()).collect());
        let (normals, offsets) = mesh.compute_corner_normals_flat();
        let mut out = Vec::with_capacity(faces.len());
        for fi in faces {
            let face_n = mesh.face_normal(fi);
            let mut vals = Vec::with_capacity(mesh.faces[fi].verts.len());
            for (ci, &vi) in mesh.faces[fi].verts.iter().enumerate() {
                let p = mesh.verts[vi];
                let n = normals.get(offsets[fi] + ci).copied().unwrap_or(face_n);
                let xyz = |v: Vec3| Val::List(vec![Val::Num(v.x), Val::Num(v.y), Val::Num(v.z)]);
                let args = vec![xyz(p), xyz(n)].into_iter().take(f.def.params.len()).collect();
                let r = self.eval_macro_call(&f.name, f.def.clone(), args, HashMap::new(), line)?;
                vals.push(convert(&r)?);
            }
            out.push((fi, vals));
        }
        Ok(out)
    }

    /// Look ahead from just after `[` for a top-level `for` keyword before any depth-0 `,` or `]`.
    fn find_list_comp_for(&self) -> Option<usize> {
        let mut k = self.pos;
        let mut p_depth = 0usize;
        let mut b_depth = 0usize;
        while k < self.toks.len() {
            match &self.toks[k].0 {
                Tok::Eof => return None,
                Tok::LParen => p_depth += 1,
                Tok::RParen => p_depth = p_depth.saturating_sub(1),
                Tok::LBracket => b_depth += 1,
                Tok::RBracket => {
                    if b_depth == 0 && p_depth == 0 {
                        return None;
                    }
                    b_depth = b_depth.saturating_sub(1);
                }
                Tok::Comma if p_depth == 0 && b_depth == 0 => return None,
                Tok::Ident(s) if p_depth == 0 && b_depth == 0 && s == "for" => return Some(k),
                _ => {}
            }
            k += 1;
        }
        None
    }

    /// List comprehension with one or more `for var in <iterable>` clauses, where an iterable is
    /// `range(...)` or any expression giving a list: `[(x, y, 0) for x in range(3) for y in xs]`.
    /// Iterables are evaluated per outer iteration, so an inner one may use outer variables
    /// (`for y in range(x)`). Each clause may end in `if cond` filters (Python order): an item is
    /// kept only when all are true, and the body is not evaluated for the others.
    fn parse_list_comp(&mut self, body_start: usize, for_pos: usize, line: usize) -> Result<Val, String> {
        let ctx = format!("line {line}: list comprehension");
        if body_start == for_pos {
            return Err(format!("{ctx}: missing expression before 'for'"));
        }
        // Iterables and filters are only scanned here (to the next depth-0 `for` / `if` or the
        // closing `]`) and evaluated per iteration. Several names (`for (x, z) in pairs` or
        // `for x, z in pairs`) unpack each item.
        let mut clauses: Vec<CompClause> = Vec::new();
        self.pos = for_pos;
        loop {
            self.bump(); // 'for'
            let paren = matches!(self.peek(), Tok::LParen);
            if paren {
                self.bump();
            }
            let mut names: Vec<String> = Vec::new();
            loop {
                match self.bump() {
                    Tok::Ident(s) if !matches!(s.as_str(), "for" | "in" | "def" | "if" | "else" | "and" | "or" | "not") => {
                        if names.contains(&s) {
                            return Err(format!("{ctx}: loop variable '{s}' appears twice after 'for'"));
                        }
                        names.push(s)
                    }
                    other => {
                        return Err(format!(
                            "{ctx}: expected loop variable name after 'for', got {}",
                            other.describe()
                        ))
                    }
                }
                if matches!(self.peek(), Tok::Comma) {
                    self.bump();
                    // `for (i, j,) in pairs`: a trailing comma before ')' (upstream #499)
                    if paren && matches!(self.peek(), Tok::RParen) {
                        break;
                    }
                } else {
                    break;
                }
            }
            if paren {
                self.expect(&Tok::RParen)?;
            }
            let var_name = if paren || names.len() > 1 { format!("({})", names.join(", ")) } else { names[0].clone() };
            match self.bump() {
                Tok::Ident(ref s) if s == "in" => {}
                other => return Err(format!("{ctx}: expected 'in' after '{var_name}', got {}", other.describe())),
            }
            let iter_start = self.pos;
            let mut depth = 0usize;
            loop {
                match self.peek() {
                    Tok::Eof | Tok::Newline => return Err(format!("{ctx}: missing ']' at the end")),
                    Tok::LParen | Tok::LBracket => depth += 1,
                    Tok::RParen | Tok::RBracket if depth > 0 => depth -= 1,
                    Tok::RParen | Tok::RBracket => break,
                    Tok::Ident(s) if depth == 0 && (s == "for" || s == "if") => break,
                    _ => {}
                }
                self.pos += 1;
            }
            if self.pos == iter_start {
                return Err(format!("{ctx}: expected 'range(...)' or list after 'in', got {}", self.peek().describe()));
            }
            let iter_end = self.pos;
            let mut filters = Vec::new();
            while matches!(self.peek(), Tok::Ident(s) if s == "if") {
                self.bump();
                let start = self.pos;
                let mut depth = 0usize;
                loop {
                    match self.peek() {
                        Tok::Eof | Tok::Newline => return Err(format!("{ctx}: missing ']' at the end")),
                        Tok::LParen | Tok::LBracket => depth += 1,
                        Tok::RParen | Tok::RBracket if depth > 0 => depth -= 1,
                        Tok::RParen | Tok::RBracket => break,
                        Tok::Ident(s) if depth == 0 && (s == "for" || s == "if") => break,
                        _ => {}
                    }
                    self.pos += 1;
                }
                if self.pos == start {
                    return Err(format!("{ctx}: missing condition after 'if' (write: [e for x in xs if cond])"));
                }
                filters.push((start, self.pos));
            }
            clauses.push(CompClause { names, iter_start, iter_end, filters });
            if !matches!(self.peek(), Tok::Ident(s) if s == "for") {
                break;
            }
        }
        self.expect(&Tok::RBracket)?;
        let after_bracket = self.pos;

        let saved: Vec<(String, Option<Val>)> = clauses
            .iter()
            .flat_map(|c| c.names.iter())
            .map(|name| (name.clone(), self.vars.get(name).cloned()))
            .collect();
        let mut out = Vec::new();
        let eval_res = self.eval_comp_clauses(&clauses, 0, body_start, for_pos, &ctx, &mut out);
        for (name, prev) in saved.into_iter().rev() {
            match prev {
                Some(v) => {
                    self.vars.insert(name, v);
                }
                None => {
                    self.vars.remove(&name);
                }
            }
        }
        self.pos = after_bracket;
        eval_res?;
        Ok(Val::List(out))
    }

    fn eval_comp_clauses(
        &mut self,
        clauses: &[CompClause],
        idx: usize,
        body_start: usize,
        for_pos: usize,
        ctx: &str,
        out: &mut Vec<Val>,
    ) -> Result<(), String> {
        if idx == clauses.len() {
            self.pos = body_start;
            let item = self.parse_expr()?;
            if self.pos != for_pos {
                return Err(format!(
                    "line {}: unexpected {} before 'for' in list comprehension",
                    self.line(),
                    self.peek().describe()
                ));
            }
            out.push(item);
            return Ok(());
        }
        let CompClause { names, iter_start, iter_end, filters } = &clauses[idx];
        let var_name = if names.len() == 1 { names[0].clone() } else { format!("({})", names.join(", ")) };
        self.pos = *iter_start;
        let items = if matches!(self.peek(), Tok::Ident(s) if s == "range")
            && matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::LParen))
        {
            self.bump(); // 'range'
            let (r_pos, r_kw) = self.parse_call_args()?;
            pipe_expr::expand_range(r_pos, r_kw, MAX_COMP_ITERS, ctx)?
        } else {
            // An or-expression, as in Python: a following `if` is a filter, not a conditional.
            let v = self.parse_or()?;
            pipe_expr::expect_comp_list(v, MAX_COMP_ITERS, ctx)?
        };
        if self.pos != *iter_end {
            return Err(format!(
                "line {}: unexpected {} after the list in 'for {var_name} in ...'",
                self.line(),
                self.peek().describe()
            ));
        }
        for (i, item) in items.into_iter().enumerate() {
            self.comp_steps += 1;
            if self.comp_steps > MAX_TOTAL_COMP_STEPS {
                return Err(format!(
                    "{ctx}: total list comprehension iterations exceed limit ({MAX_TOTAL_COMP_STEPS} per run, all comprehensions together); use a coarser grid, or array()/radial()/inst() for repeated parts"
                ));
            }
            self.check_work(ctx)?;
            if names.len() == 1 {
                self.vars.insert(names[0].clone(), item);
            } else {
                match item {
                    Val::List(values) if values.len() == names.len() => {
                        for (name, v) in names.iter().zip(values) {
                            self.vars.insert(name.clone(), v);
                        }
                    }
                    Val::List(values) => {
                        return Err(format!(
                            "{ctx}: for {var_name} in ...: item {i} has {} values, expected {}",
                            values.len(),
                            names.len()
                        ))
                    }
                    _ => return Err(format!("{ctx}: for {var_name} in ...: item {i} is not a tuple")),
                }
            }
            if !self.comp_filters_pass(filters, ctx)? {
                continue;
            }
            self.eval_comp_clauses(clauses, idx + 1, body_start, for_pos, ctx, out)?;
        }
        Ok(())
    }

    /// The `if cond` filters of one comprehension clause, in order; false at the first false one.
    fn comp_filters_pass(&mut self, filters: &[(usize, usize)], ctx: &str) -> Result<bool, String> {
        for &(start, end) in filters {
            self.pos = start;
            let line = self.line();
            let cond = self.parse_or()?;
            if self.pos != end {
                let hint = if matches!(self.peek(), Tok::Ident(w) if w == "else") {
                    " (a filter has no 'else'; for either/or items write [a if c else b for x in xs])"
                } else {
                    ""
                };
                return Err(format!("line {}: unexpected {} in list comprehension filter{hint}", self.line(), self.peek().describe()));
            }
            if !cond.as_bool(&format!("{ctx}: filter 'if' on line {line}"))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn eval_macro_call(
        &mut self,
        name: &str,
        mdef: MacroDef,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<Val, String> {
        let ctx = format!("line {line}: {name}()");
        if self.macro_depth >= MAX_MACRO_DEPTH {
            return Err(format!(
                "{ctx}: macro call depth exceeds limit ({MAX_MACRO_DEPTH} def calls inside one another); a def that calls itself must stop within {MAX_MACRO_DEPTH} levels, so build repeated values with a list comprehension ([f(i) for i in range(n)]) instead of recursion"
            ));
        }
        self.macro_calls += 1;
        self.work += MACRO_CALL_WORK;
        if self.macro_calls > MAX_MACRO_CALLS {
            return Err(format!(
                "{ctx}: total macro calls exceed limit ({MAX_MACRO_CALLS} def calls per run); call a def once per row instead of once per point (def row(y) = [(x, y, ...) for x in range(n)]) or write the expression inline in the comprehension"
            ));
        }
        self.check_work(&ctx)?;
        if pos.len() > mdef.params.len() {
            return Err(format!(
                "{ctx}: takes at most {} positional argument(s), got {}",
                mdef.params.len(),
                pos.len()
            ));
        }
        let param_names: Vec<&str> = mdef.params.iter().map(|p| p.name.as_str()).collect();
        check_allowed_kwargs(&kw, &param_names, &ctx)?;
        for (i, p) in mdef.params.iter().enumerate() {
            if i < pos.len() && kw.contains_key(&p.name) {
                return Err(format!(
                    "{ctx}: parameter '{}' passed both positionally and by keyword",
                    p.name
                ));
            }
        }

        let saved_pos = self.pos;
        self.macro_depth += 1;
        let mut shadowed: Vec<(String, Option<Val>)> = Vec::with_capacity(mdef.params.len());

        let result: Result<Val, String> = (|| {
            for (i, param) in mdef.params.iter().enumerate() {
                let val = if i < pos.len() {
                    pos[i].clone()
                } else if let Some(v) = kw.get(&param.name) {
                    v.clone()
                } else if let Some((d_start, d_end)) = param.default_range {
                    self.pos = d_start;
                    let v = self.parse_expr()?;
                    if self.pos != d_end {
                        return Err(format!(
                            "line {}: unexpected {} in default value for parameter '{}'",
                            self.line(),
                            self.peek().describe(),
                            param.name
                        ));
                    }
                    v
                } else {
                    return Err(format!("{ctx}: missing required argument '{}'", param.name));
                };
                let old = self.vars.insert(param.name.clone(), val);
                shadowed.push((param.name.clone(), old));
            }
            self.pos = mdef.body_start;
            let val = self.parse_expr()?;
            if self.pos != mdef.body_end {
                return Err(format!(
                    "line {}: unexpected {} in body of macro '{name}'",
                    self.line(),
                    self.peek().describe()
                ));
            }
            Ok(val)
        })();

        for (pname, old) in shadowed.into_iter().rev() {
            match old {
                Some(v) => {
                    self.vars.insert(pname, v);
                }
                None => {
                    self.vars.remove(&pname);
                }
            }
        }
        self.pos = saved_pos;
        self.macro_depth = self.macro_depth.saturating_sub(1);
        result
    }

    /// The run's evaluation work so far is within `MAX_EVAL_WORK` (checked where work repeats:
    /// each comprehension step and def call).
    fn check_work(&self, ctx: &str) -> Result<(), String> {
        if self.work > MAX_EVAL_WORK {
            return Err(format!(
                "{ctx}: evaluation work exceeds limit ({MAX_EVAL_WORK} steps per run, spent in list comprehensions and def calls); use fewer or coarser points, shorter def bodies, or array()/radial()/inst() for repeated parts"
            ));
        }
        Ok(())
    }

    fn parse_call_args(&mut self) -> Result<(Vec<Val>, HashMap<String, Val>), String> {
        let (pos, kw, _) = self.parse_call_args_named()?;
        Ok((pos, kw))
    }

    fn parse_call_args_named(&mut self) -> Result<ParsedCallArgs, String> {
        self.expect(&Tok::LParen)?;
        let mut pos_args = Vec::new();
        let mut kw_args = HashMap::new();
        let mut names = ArgNames::default();
        while !matches!(self.peek(), Tok::RParen | Tok::Eof) {
            if let Tok::Ident(k) = self.peek().clone() {
                if self.pos + 1 < self.toks.len() && matches!(self.toks[self.pos + 1].0, Tok::Eq) {
                    if kw_args.contains_key(&k) {
                        return Err(format!(
                            "line {}: duplicate keyword argument '{k}'",
                            self.line()
                        ));
                    }
                    self.bump();
                    self.bump();
                    let arg_start = self.pos;
                    // option words may be written bare: displace(..., map=cyl, where=top)
                    if matches!(k.as_str(), "map" | "where") {
                        if let Tok::Ident(id) = self.peek().clone() {
                            let ends = self.pos + 1 < self.toks.len() && matches!(self.toks[self.pos + 1].0, Tok::Comma | Tok::RParen);
                            if ends && !self.vars.contains_key(&id) {
                                self.bump();
                                kw_args.insert(k, Val::Str(id));
                                if matches!(self.peek(), Tok::Comma) {
                                    self.bump();
                                }
                                continue;
                            }
                        }
                    }
                    let v = self.parse_expr()?;
                    if self.pos == arg_start + 1 {
                        if let Tok::Ident(ref id) = self.toks[arg_start].0 {
                            names.kw.insert(k.clone(), id.clone());
                        }
                    }
                    if kw_args.contains_key(&k) {
                        return Err(format!(
                            "line {}: duplicate keyword argument '{k}'",
                            self.toks[arg_start].1
                        ));
                    }
                    kw_args.insert(k, v);
                } else {
                    let arg_start = self.pos;
                    let v = self.parse_expr()?;
                    let arg_name = if self.pos == arg_start + 1 {
                        if let Tok::Ident(ref id) = self.toks[arg_start].0 {
                            Some(id.clone())
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    pos_args.push(v);
                    names.pos.push(arg_name);
                }
            } else {
                let arg_start = self.pos;
                let v = self.parse_expr()?;
                let arg_name = if self.pos == arg_start + 1 {
                    if let Tok::Ident(ref id) = self.toks[arg_start].0 {
                        Some(id.clone())
                    } else {
                        None
                    }
                } else {
                    None
                };
                pos_args.push(v);
                names.pos.push(arg_name);
            }
            if matches!(self.peek(), Tok::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&Tok::RParen)?;
        Ok((pos_args, kw_args, names))
    }

    fn eval_call(
        &mut self,
        name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        arg_names: &ArgNames,
        line: usize,
    ) -> Result<Val, String> {
        self.eval_call_inner(name, pos, kw, arg_names, line)
            .map_err(|err| attach_topic_usage_hint(name, err))
    }

    fn eval_call_inner(
        &mut self,
        name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        arg_names: &ArgNames,
        line: usize,
    ) -> Result<Val, String> {
        if let Some(mdef) = self.macros.get(name).cloned() {
            return self.eval_macro_call(name, mdef, pos, kw, line);
        }
        if crate::sketch_ops::is_call(name) {
            return crate::sketch_ops::eval_call(self.scene, name, pos, kw, line);
        }
        let ctx = format!("line {line}: {name}()");
        if let Some(allowed) = allowed_call_kwargs(name) {
            check_allowed_kwargs(&kw, allowed, &ctx)?;
        }
        check_positional_count(pos.len(), max_call_positional(name), allowed_call_kwargs(name), &ctx)?;
        let get_num_any = |idx: usize, keys: &[&str], def: Option<f64>| -> Result<f64, String> {
            for &k in keys {
                if let Some(v) = kw.get(k) {
                    return v.as_num(&ctx);
                }
            }
            if idx < pos.len() {
                pos[idx].as_num(&ctx)
            } else if let Some(d) = def {
                Ok(d)
            } else {
                Err(format!("{ctx}: missing argument '{}' (pos {idx})", keys[0]))
            }
        };
        let get_num = |idx: usize, key: &str, def: Option<f64>| -> Result<f64, String> {
            get_num_any(idx, &[key], def)
        };

        // Math helpers & spatial inspection queries
        match name {
            "sqrt" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.sqrt(), "sqrt")?)),
            "sin" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.sin(), "sin")?)),
            "cos" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.cos(), "cos")?)),
            "tan" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.tan(), "tan")?)),
            "asin" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.asin(), "asin")?)),
            "acos" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.acos(), "acos")?)),
            "atan" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.atan(), "atan")?)),
            "atan2" => {
                let y = get_num(0, "y", None)?;
                let x = get_num(1, "x", None)?;
                return Ok(Val::Num(check_finite(y.atan2(x), "atan2")?));
            }
            "abs" => return Ok(Val::Num(get_num(0, "x", None)?.abs())),
            "deg" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.to_degrees(), "deg")?)),
            "rad" => return Ok(Val::Num(get_num(0, "x", None)?.to_radians())),
            "floor" | "ceil" | "round" => {
                let x = get_num(0, "x", None)?;
                let r = match name {
                    "floor" => x.floor(),
                    "ceil" => x.ceil(),
                    _ => x.round(),
                };
                return finite_result(r, &ctx);
            }
            "min" | "max" => {
                if pos.len() < 2 {
                    return Err(format!("{ctx}: takes at least 2 positional arguments, got {}", pos.len()));
                }
                let mut acc = if name == "min" { f64::INFINITY } else { f64::NEG_INFINITY };
                for v in &pos {
                    let x = v.as_num(&ctx)?;
                    acc = if name == "min" { acc.min(x) } else { acc.max(x) };
                }
                return finite_result(acc, &ctx);
            }
            "clamp" => {
                let x = get_num(0, "x", None)?;
                let lo = get_num(1, "lo", None)?;
                let hi = get_num(2, "hi", None)?;
                if lo > hi {
                    return Err(format!("{ctx}: lo ({lo}) must not be greater than hi ({hi})"));
                }
                // max/min rather than f64::clamp, which panics on a NaN bound.
                return finite_result(x.max(lo).min(hi), &ctx);
            }
            "lerp" => {
                let a = get_num(0, "a", None)?;
                let b = get_num(1, "b", None)?;
                let x = get_num(2, "x", None)?;
                return finite_result(a + (b - a) * x, &ctx);
            }
            "exp" => return finite_result(get_num(0, "x", None)?.exp(), &ctx),
            "log" => {
                let x = get_num(0, "x", None)?;
                if x <= 0.0 {
                    return Err(format!("{ctx}: log needs x > 0 (got {x})"));
                }
                return finite_result(x.ln(), &ctx);
            }
            "sign" => {
                let x = get_num(0, "x", None)?;
                return Ok(Val::Num(if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }));
            }
            "hypot" => return finite_result(get_num(0, "x", None)?.hypot(get_num(1, "y", None)?), &ctx),
            "linspace" => {
                // n evenly spaced numbers from start to stop, both ends included
                let start = get_num(0, "start", None)?;
                let stop = get_num(1, "stop", None)?;
                let n = whole_count_named(get_num(2, "n", None)?, "n", &ctx)?;
                if n == 0 || n > MAX_COMP_ITERS {
                    return Err(format!("{ctx}: n must be 1 to {MAX_COMP_ITERS} (got {n})"));
                }
                let items = (0..n)
                    .map(|i| {
                        let t = if n == 1 { 0.0 } else { i as f64 / (n - 1) as f64 };
                        finite_result(start + (stop - start) * t, &ctx)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(Val::List(items));
            }
            "ease" => {
                // smoothstep: 0 before 0, 1 after 1, gentle at both ends
                let x = get_num(0, "x", None)?.clamp(0.0, 1.0);
                return finite_result(x * x * (3.0 - 2.0 * x), &ctx);
            }
            "pingpong" => {
                // 0 -> 1 -> 0 every 2 units of x
                let x = get_num(0, "x", None)?;
                let m = floored_rem(x, 2.0).ok_or_else(|| format!("{ctx}: x must be finite"))?;
                return finite_result(if m <= 1.0 { m } else { 2.0 - m }, &ctx);
            }
            "wave" => {
                // sine of the clip time: one period (default: the whole clip) from -1 to 1 and back
                let clock = self.scene.anim.clock;
                let period = get_num(0, "period", Some(clock.length()))?;
                if !(period.is_finite() && period > 0.0) {
                    return Err(format!("{ctx}: period must be a positive number of seconds, got {period}"));
                }
                return finite_result((2.0 * PI * clock.t() / period).sin(), &ctx);
            }
            "animate" => {
                let mut req = self.scene.anim.request.unwrap_or_default();
                let whole = |v: f64, what: &str| -> Result<u32, String> {
                    if v.fract() != 0.0 || v < 1.0 || v > f64::from(codesculpt_core::anim::MAX_FRAMES) {
                        return Err(format!("{ctx}: {what}={v} must be a whole number of frames (1..{})", codesculpt_core::anim::MAX_FRAMES));
                    }
                    Ok(v as u32)
                };
                if let Some(v) = kw.get("frames").or_else(|| pos.first()) {
                    req.frames = Some(whole(v.as_num(&ctx)?, "frames")?);
                    req.seconds = None;
                }
                if let Some(v) = kw.get("fps").or_else(|| pos.get(1)) {
                    req.fps = Some(v.as_num(&ctx)?);
                }
                if let Some(v) = kw.get("seconds") {
                    req.seconds = Some(v.as_num(&ctx)?);
                    if kw.contains_key("frames") || !pos.is_empty() {
                        return Err(format!("{ctx}: give frames= or seconds=, not both"));
                    }
                    req.frames = None;
                }
                if let Some(v) = kw.get("turntable") {
                    req.turntable = v.as_bool(&ctx)?;
                }
                req.validate().map_err(|e| format!("{ctx}: {e}"))?;
                self.scene.anim.request = Some(req);
                return Ok(Val::Bool(true));
            }
            "pow" => {
                let base = get_num(0, "base", None)?;
                let exp = get_num(1, "exp", None)?;
                return finite_result(base.powf(exp), &ctx);
            }
            "rand" => {
                let i = rand_arg(get_num(0, "i", None)?, "i", &ctx)?;
                let seed = rand_arg(get_num(1, "seed", Some(0.0))?, "seed", &ctx)?;
                return Ok(Val::Num(seeded_rand(i, seed)));
            }
            "param" => {
                return crate::param_ops::eval_param(self.scene, &mut self.declared_params, &pos, &kw, &ctx);
            }
            "fit" => {
                let k = kw.get("kind").or_else(|| pos.first()).ok_or(format!("{ctx}: missing kind"))?.as_str(&ctx)?;
                return codesculpt_core::maker::fit(k).map(Val::Num).map_err(|e| format!("{ctx}: {e}"));
            }
            "rrect" => {
                let w = get_num(0, "w", None)?;
                let d = get_num(1, "d", Some(w))?;
                let r = get_num(2, "r", Some(0.0))?;
                let segs = whole_count(get_num(3, "segs", Some(8.0))?, &ctx)?;
                let pts = codesculpt_core::maker::rrect(w, d, r, segs).map_err(|e| format!("{ctx}: {e}"))?;
                return Ok(Val::List(pts.into_iter().map(|(x, y)| Val::List(vec![Val::Num(x), Val::Num(y)])).collect()));
            }
            "ellipse" | "superellipse" | "lens" => {
                // 2D outlines for extrude2d / loft / sweep, centred on at=(x, y)
                let pts = match name {
                    "ellipse" => {
                        let rx = get_num(0, "rx", None)?;
                        let ry = get_num(1, "ry", Some(rx))?;
                        let segs = whole_count(get_num(2, "segs", Some(32.0))?, &ctx)?;
                        warn_if_clamped(self.scene, "ellipse", "segs", segs, 6, 256);
                        codesculpt_core::curves::make_ellipse_2d(rx, ry, segs)
                    }
                    "superellipse" => {
                        let a = get_num(0, "a", None)?;
                        let b = get_num(1, "b", Some(a))?;
                        let n = get_num(2, "n", Some(4.0))?;
                        let segs = whole_count(get_num(3, "segs", Some(64.0))?, &ctx)?;
                        warn_if_clamped(self.scene, "superellipse", "segs", segs, 8, 256);
                        codesculpt_core::curves::make_superellipse_2d(a, b, n, segs)
                    }
                    _ => {
                        let a = get_num(0, "a", None)?;
                        let b = get_num(1, "b", None)?;
                        let segs = whole_count(get_num(2, "segs", Some(32.0))?, &ctx)?;
                        warn_if_clamped(self.scene, "lens", "segs", segs, 8, 256);
                        codesculpt_core::curves::make_lens_2d(a, b, segs)
                    }
                }
                .map_err(|e| format!("{ctx}: {e}"))?;
                let (ox, oy) = match kw.get("at") {
                    Some(Val::List(xy)) if xy.len() == 2 => (xy[0].as_num(&ctx)?, xy[1].as_num(&ctx)?),
                    Some(_) => return Err(format!("{ctx}: at= is a 2D point (x, y)")),
                    None => (0.0, 0.0),
                };
                return Ok(Val::List(
                    pts.into_iter().map(|(x, y)| Val::List(vec![Val::Num(x + ox), Val::Num(y + oy)])).collect(),
                ));
            }
            "color_change" => {
                // Bambu layer colour swap: from height z (mm) print with filament `slot`
                let z = get_num(0, "z", None)? * self.scene.unit.meters_per_unit() * 1000.0;
                let slot = whole_count(get_num(1, "slot", None)?, &ctx)?;
                if slot == 0 {
                    return Err(format!("{ctx}: slot is 1-based"));
                }
                self.scene.bambu_changes.push(codesculpt_core::bambu::LayerChange { z, slot });
                return Ok(Val::Bool(true));
            }
            "layer_colors" => return crate::fab_ops::eval_layer_colors(self.scene, &pos, &kw, &ctx),
            "split_for_bed" => {
                let first = arg_names.pos.first().and_then(|o| o.as_deref());
                let (out, gone, added) = crate::fab_ops::eval_split_for_bed(self.scene, &pos, &kw, first, &ctx)?;
                if !added.contains(&gone) {
                    self.vars.remove(&gone);
                }
                // the pieces are named parts; every name reads its (arranged) mesh
                for n in added {
                    if let Ok(m) = self.scene.get_part(&n) {
                        self.vars.insert(n, Val::Mesh(Arc::clone(m)));
                    }
                }
                for (k, v) in self.vars.iter_mut() {
                    if let (Val::Mesh(_), Ok(m)) = (&v, self.scene.get_part(k)) {
                        *v = Val::Mesh(Arc::clone(m));
                    }
                }
                return Ok(out);
            }
            "arrange" | "copies" | "print" => {
                let first = arg_names.pos.first().and_then(|o| o.as_deref());
                let out = match name {
                    "arrange" => crate::arrange_ops::eval_arrange(self.scene, &pos, &kw, first, &ctx)?,
                    "copies" => crate::arrange_ops::eval_copies(self.scene, &pos, &kw, first, &ctx)?,
                    _ => crate::arrange_ops::eval_print_call(self.scene, &pos, &kw, first, &ctx)?,
                };
                // arrange() moved parts in the scene: names now read the moved meshes
                for (k, v) in self.vars.iter_mut() {
                    if let (Val::Mesh(_), Ok(m)) = (&v, self.scene.get_part(k)) {
                        *v = Val::Mesh(Arc::clone(m));
                    }
                }
                return Ok(out);
            }
            "peg" | "dovetail" => {
                let fitc = match kw.get("fit") {
                    Some(Val::Str(k)) => codesculpt_core::maker::fit(k).map_err(|e| format!("{ctx}: {e}"))?,
                    Some(v) => v.as_num(&ctx)?,
                    None => codesculpt_core::maker::fit(if name == "peg" { "hole" } else { "slip" }).unwrap_or(0.2),
                };
                let op_id = self.scene.next_op();
                let (a, b) = if name == "peg" {
                    codesculpt_core::maker::peg(get_num(0, "d", None)?, get_num(1, "h", None)?, fitc, op_id)
                } else {
                    let w = get_num(0, "w", None)?;
                    codesculpt_core::maker::dovetail(w, get_num(1, "h", Some(w / 2.0))?, get_num(2, "len", None)?, get_num(99, "angle", Some(15.0))?, fitc, op_id)
                }
                .map_err(|e| format!("{ctx}: {e}"))?;
                return Ok(Val::List(vec![Val::Mesh(Arc::new(a)), Val::Mesh(Arc::new(b))]));
            }
            "lidbox" => {
                let w = get_num(0, "w", None)?;
                let d = get_num(1, "d", Some(w))?;
                let h = get_num(2, "h", None)?;
                let wall = get_num(99, "wall", Some(2.0))?;
                let r = get_num(99, "r", Some(4.0))?;
                let lid = get_num(99, "lid", Some(6.0))?;
                let fitc = match kw.get("fit") {
                    Some(Val::Str(k)) => codesculpt_core::maker::fit(k).map_err(|e| format!("{ctx}: {e}"))?,
                    Some(v) => v.as_num(&ctx)?,
                    None => codesculpt_core::maker::fit("slip").unwrap_or(0.25),
                };
                let print = kw.get("print").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true);
                let rim = get_num(99, "rim", Some(0.0))?;
                let op_id = self.scene.next_op();
                let (b, l) = codesculpt_core::maker::lidbox(w, d, h, wall, r, lid, fitc, print, rim, op_id).map_err(|e| format!("{ctx}: {e}"))?;
                return Ok(Val::List(vec![Val::Mesh(Arc::new(b)), Val::Mesh(Arc::new(l))]));
            }
            "len" | "sum" => {
                // Both keyword aliases name the same input as position zero.
                if pos.len() + kw.len() > 1 {
                    return Err(format!("{ctx}: multiple values for argument 'xs'"));
                }
                let v = pos
                    .first()
                    .or_else(|| kw.values().next())
                    .ok_or_else(|| format!("{ctx}: missing argument 'xs' (pos 0)"))?;
                let items = match v {
                    Val::List(items) if name == "len" => return Ok(Val::Num(items.len() as f64)),
                    Val::List(items) => items,
                    Val::Str(s) | Val::BareAxis(s) if name == "len" => {
                        return Ok(Val::Num(s.chars().count() as f64));
                    }
                    _ if name == "len" => return Err(format!("{ctx}: expected list or string")),
                    _ => return Err(format!("{ctx}: expected list of numbers")),
                };
                let mut total = 0.0;
                for item in items {
                    total += item.as_num(&ctx)?;
                }
                return finite_result(total, &ctx);
            }
            "bezier" | "nurbs" | "bspline" | "spline" => {
                return curve_profile::eval_curve(self.scene, name, &pos, &kw, get_num_any, &ctx);
            }
            "clearance" => {
                let (ma, a_name) = if let Some(v) = pos.first() {
                    (v.as_mesh(&ctx)?, arg_names.pos.first().and_then(|o| o.as_deref()).unwrap_or("a"))
                } else if let Some(v) = kw.get("a") {
                    (v.as_mesh(&ctx)?, arg_names.kw.get("a").map(String::as_str).unwrap_or("a"))
                } else {
                    return Err(format!("{ctx}: missing part a"));
                };
                let (mb, b_name) = if let Some(v) = pos.get(1) {
                    (v.as_mesh(&ctx)?, arg_names.pos.get(1).and_then(|o| o.as_deref()).unwrap_or("b"))
                } else if let Some(v) = kw.get("b") {
                    (v.as_mesh(&ctx)?, arg_names.kw.get("b").map(String::as_str).unwrap_or("b"))
                } else {
                    return Err(format!("{ctx}: missing part b"));
                };
                let rep = codesculpt_core::spatial::clearance(&ma, &mb);
                self.scene.push_note(rep.summary(a_name, b_name));
                return Ok(Val::Num(rep.min_distance));
            }
            "expect" => {
                let part = match pos.first() {
                    None => None,
                    Some(Val::Mesh(m)) => Some((m, arg_names.pos.first().and_then(|o| o.as_deref()))),
                    Some(Val::List(_)) => {
                        return Err(format!("{ctx}: takes one part, not a list (write one expect() per part)"))
                    }
                    Some(_) => return Err(format!("{ctx}: the first argument must be a part, e.g. expect(lid, fits=box)")),
                };
                let call = crate::expect::ExpectCall {
                    part,
                    kw: &kw,
                    kw_names: &arg_names.kw,
                    line,
                    print_check: self.print_check,
                };
                let checks = crate::expect::eval_expect(self.scene, &call)?;
                let ok = checks.iter().all(|c| c.ok || c.skipped);
                self.expects.extend(checks);
                return Ok(Val::Bool(ok));
            }
            "section" => {
                let (m, part_name) = if let Some(v) = pos.first() {
                    (v.as_mesh(&ctx)?, arg_names.pos.first().and_then(|o| o.as_deref()).unwrap_or("part"))
                } else if let Some(v) = kw.get("part") {
                    (v.as_mesh(&ctx)?, arg_names.kw.get("part").map(String::as_str).unwrap_or("part"))
                } else if let Some(v) = kw.get("p") {
                    (v.as_mesh(&ctx)?, arg_names.kw.get("p").map(String::as_str).unwrap_or("part"))
                } else {
                    return Err(format!("{ctx}: missing part"));
                };
                let z = get_num(1, "z", Some(0.0))?;
                let rep = codesculpt_core::spatial::section_z(&m, z);
                self.scene.push_note(rep.summary(part_name));
                return Ok(Val::Num(rep.area));
            }
            "features" | "facts" => {
                let (val, part_name) = if let Some(v) = pos.first() {
                    (v, arg_names.pos.first().and_then(|o| o.as_deref()))
                } else if let Some(v) = kw.get("part") {
                    (v, arg_names.kw.get("part").map(String::as_str))
                } else if let Some(v) = kw.get("p") {
                    (v, arg_names.kw.get("p").map(String::as_str))
                } else {
                    return Err(format!("{ctx}: missing part"));
                };
                if let Some(name) = part_name {
                    if let Ok((_, rep)) = self.scene.features(Some(name)) {
                        let count = (rep.planes.len() + rep.cylinders.len()) as f64;
                        let summary = rep.summary(name, self.scene.unit);
                        self.scene.push_note(summary);
                        return Ok(Val::Num(count));
                    }
                }
                let m = val.as_mesh(&ctx)?;
                let rep = codesculpt_core::features::extract_features(&m);
                let count = (rep.planes.len() + rep.cylinders.len()) as f64;
                self.scene.push_note(rep.summary(part_name.unwrap_or("part"), self.scene.unit));
                return Ok(Val::Num(count));
            }
            "checkpoint" => {
                let tag = pos.first().or_else(|| kw.get("name")).or_else(|| kw.get("tag")).ok_or(format!("{ctx}: missing tag"))?.as_str(&ctx)?;
                self.scene.checkpoint(tag);
                return Ok(Val::Bool(true));
            }
            "rollback" => {
                let tag = pos.first().or_else(|| kw.get("name")).or_else(|| kw.get("tag")).ok_or(format!("{ctx}: missing tag"))?.as_str(&ctx)?;
                self.scene.rollback(tag).map_err(|e| format!("{ctx}: {e}"))?;
                self.vars = seed_vars(self.scene);
                return Ok(Val::Bool(true));
            }
            "units" | "unit" => {
                let name = pos.first().or_else(|| kw.get("unit")).or_else(|| kw.get("name")).ok_or(format!("{ctx}: missing unit name (m, cm, mm, um, in, ft)"))?.as_str(&ctx)?;
                self.scene.unit = codesculpt_core::Unit::parse(name).map_err(|e| format!("{ctx}: {e}"))?;
                self.scene.unit_set = true;
                return Ok(Val::Bool(true));
            }
            "chord_tol" => {
                // the most a round part's facets may sit inside its circle, in model units; 0 = off
                let tol = pos
                    .first()
                    .or_else(|| kw.get("tol"))
                    .ok_or(format!("{ctx}: missing tolerance"))?
                    .as_num(&ctx)?;
                if !tol.is_finite() || tol < 0.0 {
                    return Err(format!("{ctx}: the tolerance must be >= 0 in model units (got {tol}; 0 turns it off)"));
                }
                self.scene.chord_tol = (tol > 0.0).then_some(tol);
                return Ok(Val::Bool(true));
            }
            "undo" => {
                self.scene.undo().map_err(|e| match e {
                    // undo() steps back a whole earlier eval; say so, since a script often expects a line.
                    codesculpt_core::SceneError::NothingToUndo => format!(
                        "{ctx}: {e} (undo() reverts a whole earlier eval, not a line of this one; inside one script use checkpoint(\"x\") ... rollback(\"x\"))"
                    ),
                    e => format!("{ctx}: {e}"),
                })?;
                self.vars = seed_vars(self.scene);
                return Ok(Val::Bool(true));
            }
            "del" | "remove" => {
                let target = pos
                    .first()
                    .or_else(|| kw.get("name"))
                    .or_else(|| kw.get("tag"))
                    .ok_or(format!("{ctx}: missing part name"))?
                    .as_str(&ctx)?;
                if let Some(res) = crate::stage_ops::del_stage(self.scene, target) {
                    res.map_err(|e| format!("{ctx}: {e}"))?;
                    return Ok(Val::Bool(true));
                }
                self.scene.remove_part(target).map_err(|e| format!("{ctx}: {e}"))?;
                self.vars.remove(target);
                return Ok(Val::Bool(true));
            }
            // Scene-wide glTF export defaults: `pivot("base")`, `smooth(50)`, `flat()` (no mesh argument).
            "pivot" | "smooth" | "flat" if !matches!(pos.first(), Some(Val::Mesh(_))) => {
                match name {
                    "pivot" => {
                        let v = pos
                            .first()
                            .or_else(|| kw.get("mode"))
                            .ok_or(format!("{ctx}: missing pivot mode (\"origin\", \"center\", \"base\")"))?;
                        if kw.contains_key("at") || matches!(v, Val::List(_)) {
                            return Err(format!("{ctx}: a point pivot applies to one part: `part | pivot((x, y, z))`"));
                        }
                        self.scene.export_settings.pivot =
                            codesculpt_core::Pivot::parse(v.as_str(&ctx)?).map_err(|e| format!("{ctx}: {e}"))?;
                    }
                    "smooth" => {
                        if kw.contains_key("weighted") || pos.len() > 1 {
                            return Err(format!("{ctx}: the scene default takes only an angle; use `part | smooth(angle, weighted)` per part"));
                        }
                        let angle = kw
                            .get("angle")
                            .or_else(|| pos.first())
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(codesculpt_core::mesh::DEFAULT_SMOOTH_ANGLE_DEG);
                        self.scene.export_settings.smooth_deg = Some(angle.clamp(0.0, 180.0));
                    }
                    // Bare `flat()`: parts are flat-shaded unless they call `smooth()` themselves.
                    _ => self.scene.export_settings.smooth_deg = Some(0.0),
                }
                return Ok(Val::Bool(true));
            }
            // Up axis of `.obj` exports: `obj_up("y")` for Blender / three.js, `obj_up("z")` (default) as modelled.
            "obj_up" => {
                let axis = pos
                    .first()
                    .or_else(|| kw.get("axis"))
                    .ok_or(format!("{ctx}: missing axis (\"y\" or \"z\")"))?
                    .as_str(&ctx)?;
                self.scene.export_settings.obj_yup = match axis.to_ascii_lowercase().as_str() {
                    "y" => true,
                    "z" => false,
                    other => return Err(format!("{ctx}: unknown OBJ up axis '{other}' (expected \"y\" or \"z\")")),
                };
                return Ok(Val::Bool(true));
            }
            "camera" => return crate::stage_ops::eval_camera(self.scene, &pos, &kw, &ctx),
            "light" => return crate::stage_ops::eval_light(self.scene, &pos, &kw, &ctx, &mut self.light_seq),
            "lights" => return crate::stage_ops::eval_lights(self.scene, &pos, &kw, &ctx),
            "world" => return crate::stage_ops::eval_world(self.scene, &pos, &kw, &ctx),
            "group" => {
                let path = pos
                    .first()
                    .or_else(|| kw.get("path"))
                    .or_else(|| kw.get("name"))
                    .ok_or(format!("{ctx}: missing group path (e.g. group(\"pavilion/drum\", [\"a\", \"b\"]))"))?
                    .as_str(&ctx)?
                    .to_string();
                let parts_val = kw
                    .get("parts")
                    .or_else(|| kw.get("children"))
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing parts list (e.g. [\"a\", \"b\"])"))?;
                let mut count = 0usize;
                match parts_val {
                    Val::Str(s) | Val::BareAxis(s) => {
                        self.scene
                            .set_part_group(s, &path)
                            .map_err(|e| format!("{ctx}: {e}"))?;
                        count += 1;
                    }
                    Val::List(items) => {
                        for it in items {
                            let pname = it.as_str(&ctx)?;
                            self.scene.set_part_group(pname, &path).map_err(|e| format!("{ctx}: {e}"))?;
                            count += 1;
                        }
                    }
                    _ => return Err(format!("{ctx}: parts must be a part name string or list of part name strings")),
                }
                return Ok(Val::Num(count as f64));
            }
            "inst" | "instance" => {
                let proto = kw
                    .get("part")
                    .or_else(|| kw.get("mesh"))
                    .or_else(|| kw.get("proto"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing prototype mesh"))?
                    .as_mesh(&ctx)?;
                let at_val = kw
                    .get("at")
                    .or_else(|| kw.get("pos"))
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing at=(x,y,z) or at=[(x,y,z), ...]"))?;
                let positions: Vec<Vec3> = if let Ok(v) = at_val.as_vec3(&ctx) {
                    vec![v]
                } else {
                    at_val.as_vec3_list(&ctx)?
                };
                let n = positions.len();
                if n == 0 {
                    return Err(format!("{ctx}: at list must not be empty"));
                }
                let rots: Vec<Vec3> = if let Some(rv) = kw.get("rot").or_else(|| kw.get("rotate")).or_else(|| pos.get(2)) {
                    if let Ok(v) = rv.as_vec3(&ctx) {
                        vec![v; n]
                    } else {
                        let list = rv.as_vec3_list(&ctx)?;
                        if list.len() == 1 {
                            vec![list[0]; n]
                        } else if list.len() == n {
                            list
                        } else {
                            return Err(format!("{ctx}: rot list length ({}) must match at length ({n})", list.len()));
                        }
                    }
                } else {
                    vec![Vec3::ZERO; n]
                };
                let parse_scale_item = |v: &Val| -> Result<Vec3, String> {
                    if let Ok(s) = v.as_num(&ctx) {
                        if !s.is_finite() || s <= 1e-9 {
                            return Err(format!("{ctx}: scale must be positive (got {s})"));
                        }
                        Ok(Vec3::splat(s))
                    } else {
                        let sv = v.as_vec3(&ctx)?;
                        if sv.x <= 1e-9 || sv.y <= 1e-9 || sv.z <= 1e-9 {
                            return Err(format!("{ctx}: scale components must be positive"));
                        }
                        Ok(sv)
                    }
                };
                let scales: Vec<Vec3> = if let Some(sv) = kw.get("scale").or_else(|| pos.get(3)) {
                    if let Ok(one) = parse_scale_item(sv) {
                        // A flat triple is also one number per instance at n = 3.
                        // Scalars and equal triples give the same result either way.
                        if n == 3 && (one.x != one.y || one.y != one.z) {
                            return Err(format!(
                                "{ctx}: three scale numbers for 3 instances are ambiguous. Use [(s, s, s), ...] for one scale per instance or [(sx, sy, sz)] for one shared scale"
                            ));
                        }
                        vec![one; n]
                    } else if let Val::List(items) = sv {
                        let mut out = Vec::with_capacity(items.len());
                        for it in items {
                            out.push(parse_scale_item(it)?);
                        }
                        if out.len() == 1 {
                            vec![out[0]; n]
                        } else if out.len() == n {
                            out
                        } else {
                            return Err(format!("{ctx}: scale list length ({}) must match at length ({n})", out.len()));
                        }
                    } else {
                        return Err(format!("{ctx}: invalid scale value"));
                    }
                } else {
                    vec![Vec3::new(1.0, 1.0, 1.0); n]
                };
                let grp = kw
                    .get("group")
                    .or_else(|| kw.get("parent"))
                    .map(|v| v.as_str(&ctx).map(str::to_string))
                    .transpose()?;
                let default_name = arg_names
                    .pos
                    .first()
                    .and_then(|o| o.as_deref())
                    .or_else(|| arg_names.kw.get("part").map(String::as_str))
                    .or_else(|| arg_names.kw.get("proto").map(String::as_str))
                    .map(|s| s.trim_start_matches('_'))
                    .filter(|s| !s.is_empty())
                    .unwrap_or("inst");
                let inst_name = kw
                    .get("name")
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .unwrap_or(default_name)
                    .to_string();
                let transforms: Vec<codesculpt_core::instancing::Trs> = (0..n)
                    .map(|i| {
                        codesculpt_core::instancing::Trs::from_translation_rot_deg_scale(
                            positions[i],
                            rots[i],
                            scales[i],
                        )
                    })
                    .collect();
                let added = self
                    .scene
                    .add_instances(inst_name, proto, transforms, grp)
                    .map_err(|e| self.map_scene_err(&ctx, e))?;
                return Ok(Val::Num(added as f64));
            }
            // Functional call equivalents of pipeline ops: e.g. cut(base, cyl(...)), bevel(nut, top_rim, 0.1)
            "add" | "union" | "cut" | "sub" | "diff" | "intersect" | "smooth_add" | "smooth_cut" | "smooth_intersect"
            | "bevel" | "shell" | "extrude" | "inset" | "subsurf" | "subdiv" | "move" | "translate" | "rot"
            | "rotate" | "scale" | "align_z0" | "align" | "on" | "place_on" | "mirror"
            | "pattern_linear" | "pattern_radial" | "array" | "radial"
            | "mat" | "material" | "color"
            | "decimate" | "lod" | "smooth" | "flat" | "solidify" | "deform"
            | "unwrap" | "uv" | "vcolor" | "bake_color" | "remesh" | "bisect" | "pivot" | "lay_flat" | "emboss" | "deboss" => {
                if pos.is_empty() {
                    return Err(format!("{ctx}: requires target mesh as first argument (or use `mesh | {name}(...)`)"));
                }
                let mut rest = pos;
                let first = rest.remove(0);
                let was_list = matches!(first, Val::List(_));
                let base = self.mesh_or_union(first, &ctx)?;
                // `union([a, b, c])` / `add([a, b, c])`: the list is the whole operation.
                if was_list && rest.is_empty() && kw.is_empty() && matches!(name, "add" | "union") {
                    return Ok(Val::Mesh(base));
                }
                let out = self.apply_pipe_op(base, name, rest, kw, line)?;
                return Ok(Val::Mesh(Arc::new(out)));
            }
            "load_csv" => return crate::geom_ops::eval_load_csv(self.scene, &pos, &kw, &ctx),
            "load_json" => return crate::geom_ops::eval_load_json(self.scene, &pos, &kw, &ctx),
            "noise" => return crate::geom_ops::eval_noise(&pos, &kw, &ctx),
            "scatter" => return crate::geom_ops::eval_scatter(&pos, &kw, &ctx),
            // functional form of the ported pipe ops: box_uv(part, 0.5), offset(part, 1)
            "box_uv" | "offset" | "intent" => {
                let mut rest = pos;
                if rest.is_empty() {
                    return Err(format!("{ctx}: requires target mesh as first argument (or use `mesh | {name}(...)`)"));
                }
                let base = self.mesh_or_union(rest.remove(0), &ctx)?;
                let out = self.apply_pipe_op(base, name, rest, kw, line)?;
                return Ok(Val::Mesh(Arc::new(out)));
            }
            _ => {}
        }

        let op_id = self.scene.next_op();
        let mut mesh = match name {
            "pot" => {
                let h = get_num(0, "h", None)?;
                let d = get_num(1, "d", None)?;
                let wall = get_num(99, "wall", Some(2.0))?;
                let o = codesculpt_core::maker::PotOpts {
                    h,
                    d,
                    base: get_num(99, "base", Some(d * 0.6))?,
                    neck: get_num(99, "neck", Some(d * 0.65))?,
                    lip: get_num(99, "lip", Some(wall.max(1.5)))?,
                    belly: get_num(99, "belly", Some(0.45))?,
                    wall,
                    segs: whole_count(get_num(99, "segs", Some(96.0))?, &ctx)?,
                    rim: get_num(99, "rim", Some(0.0))?,
                };
                codesculpt_core::maker::pot(&o, op_id).map_err(|e| format!("{ctx}: {e}"))?
            }
            "tray" => {
                let w = get_num(0, "w", None)?;
                let d = get_num(1, "d", Some(w))?;
                let h = get_num(2, "h", None)?;
                let wall = get_num(99, "wall", Some(2.0))?;
                let (r, floor, rim) = (get_num(99, "r", Some(4.0))?, get_num(99, "floor", Some(wall))?, get_num(99, "rim", Some(0.0))?);
                codesculpt_core::maker::tray(w, d, h, wall, r, floor, rim, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "plaque" => {
                let w = get_num(0, "w", None)?;
                let d = get_num(1, "d", None)?;
                let t = get_num(2, "t", Some(2.4))?;
                codesculpt_core::maker::plaque(w, d, t, get_num(99, "r", Some(3.0))?, get_num(99, "border", Some(0.0))?, get_num(99, "border_h", Some(1.0))?, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "star" => {
                let r = get_num(0, "r", None)?;
                let h = get_num(1, "h", None)?;
                let points = whole_count(get_num(99, "points", Some(5.0))?, &ctx)?;
                codesculpt_core::maker::star(points, r, get_num(99, "inner", Some(0.382))?, h, op_id).map_err(|e| format!("{ctx}: {e}"))?
            }
            "polyhedron" => {
                // OpenSCAD-style: points [(x,y,z)...], faces [(i,j,k[,l...])...] (any winding; made consistent + outward)
                let pts = kw.get("points").or_else(|| pos.first()).ok_or(format!("{ctx}: missing points"))?.as_vec3_list(&ctx)?;
                let faces_v = kw.get("faces").or_else(|| pos.get(1)).ok_or(format!("{ctx}: missing faces"))?;
                let Val::List(items) = faces_v else { return Err(format!("{ctx}: faces must be a list of index lists")) };
                let mut m = PolyMesh::new();
                for p in &pts {
                    m.add_vert(*p);
                }
                for (fi, f) in items.iter().enumerate() {
                    let Val::List(ix) = f else { return Err(format!("{ctx}: face {fi} must be a list of indices")) };
                    let mut vs: Vec<usize> = Vec::with_capacity(ix.len());
                    for v in ix {
                        let k = v.as_num(&ctx)?;
                        if k < 0.0 || k.fract() != 0.0 || k as usize >= pts.len() {
                            return Err(format!("{ctx}: face {fi} has index {k} (points: {})", pts.len()));
                        }
                        vs.push(k as usize);
                    }
                    if vs.len() < 3 {
                        return Err(format!("{ctx}: face {fi} needs at least 3 indices"));
                    }
                    m.add_face(vs, op_id, Some("poly"));
                }
                // fix winding the way repair() does, but keep it otherwise untouched
                let o = codesculpt_core::repair::RepairOpts { tol: 0.0, fill_holes: false, max_hole: 0, min_part: 0.0 };
                codesculpt_core::repair::repair(&m, &o, op_id).map_err(|e| format!("{ctx}: {e}"))?.0
            }
            "snap_hook" => {
                let w = get_num(0, "w", Some(6.0))?;
                codesculpt_core::maker::snap_hook(w, get_num(1, "t", Some(1.2))?, get_num(2, "len", Some(8.0))?, get_num(3, "bead", Some(0.5))?, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "magnet" => {
                // pocket cutter for a disc magnet, from z = 0.01 down to -(h + 0.05)
                let d = get_num(0, "d", Some(15.0))?;
                let h = get_num(1, "h", Some(1.0))?;
                let fitc = match kw.get("fit") {
                    Some(Val::Str(k)) => codesculpt_core::maker::fit(k).map_err(|e| format!("{ctx}: {e}"))?,
                    Some(v) => v.as_num(&ctx)?,
                    None => codesculpt_core::maker::fit("magnet").unwrap_or(0.05),
                };
                let mut m = codesculpt_core::primitives::make_cylinder(d / 2.0 + fitc, h + 0.06, 96, op_id);
                let bb = m.aabb();
                m.translate(codesculpt_core::math::Vec3::new(0.0, 0.0, 0.01 - bb.max.z));
                m
            }
            "teardrop" => {
                let d = get_num(0, "d", None)?;
                let len = get_num(1, "len", None)?;
                codesculpt_core::maker::teardrop(d, len, op_id).map_err(|e| format!("{ctx}: {e}"))?
            }
            "box" => {
                let sx = get_num_any(0, &["sx", "x", "w", "width"], None)?;
                let sy = get_num_any(1, &["sy", "y", "d", "depth"], Some(sx))?;
                let sz = get_num_any(2, &["sz", "z", "h", "height"], Some(sy))?;
                if !sx.is_finite() || !sy.is_finite() || !sz.is_finite() || sx <= 1e-9 || sy <= 1e-9 || sz <= 1e-9 {
                    return Err(format!("{ctx}: box requires finite dimensions > 1e-9 (sx={sx}, sy={sy}, sz={sz})"));
                }
                codesculpt_core::primitives::make_box(sx, sy, sz, op_id)
            }
            "cyl" | "cylinder" | "prism" => {
                let r = get_num_any(0, &["r", "radius"], None)?;
                let h = get_num_any(1, &["h", "height", "len", "length"], None)?;
                if !r.is_finite() || !h.is_finite() || r <= 1e-9 || h <= 1e-9 {
                    return Err(format!("{ctx}: cyl requires positive radius and height (r={r}, h={h})"));
                }
                let segs = whole_count(get_num_any(2, &["segs", "segments", "sides"], Some(32.0))?, &ctx)?;
                let segs = circle_segs(self.scene, "cyl", r, segs, 3, 128);
                let mut m = codesculpt_core::primitives::make_cylinder(r, h, segs, op_id);
                orient_along_axis(&mut m, kw.get("axis").or_else(|| pos.get(3)), &ctx)?;
                m
            }
            "cone" | "frustum" => {
                let r0 = get_num_any(0, &["r0", "r_bot", "r_bottom"], None)?;
                let r1 = get_num_any(1, &["r1", "r_top"], None)?;
                let h = get_num_any(2, &["h", "height"], None)?;
                if !h.is_finite() || h <= 1e-9 || !r0.is_finite() || !r1.is_finite() || r0 < 0.0 || r1 < 0.0 || r0.max(r1) <= 1e-9 {
                    return Err(format!("{ctx}: cone requires positive height and at least one positive radius (r0={r0}, r1={r1}, h={h})"));
                }
                let segs = whole_count(get_num_any(3, &["segs", "segments"], Some(32.0))?, &ctx)?;
                let segs = circle_segs(self.scene, "cone", r0.max(r1), segs, 3, 128);
                let mut m = codesculpt_core::primitives::make_cone(r0, r1, h, segs, op_id);
                orient_along_axis(&mut m, kw.get("axis"), &ctx)?;
                m
            }
            "sphere" => {
                let r = get_num_any(0, &["r", "radius"], None)?;
                if !r.is_finite() || r <= 1e-9 {
                    return Err(format!("{ctx}: sphere requires positive radius (r={r})"));
                }
                let segs = whole_count(get_num_any(1, &["segs", "segments"], Some(32.0))?, &ctx)?;
                let segs = circle_segs(self.scene, "sphere", r, segs, 4, 96);
                // rings= sets the latitude bands explicitly, so a low-poly ball
                // (e.g. segs=6, rings=4) is possible; the default keeps at least 12.
                let rings = match kw.get("rings") {
                    Some(v) => {
                        let n = whole_count(v.as_num(&ctx)?, &ctx)?;
                        warn_if_clamped(self.scene, "sphere", "rings", n, 3, 48);
                        n.clamp(3, 48)
                    }
                    None => (segs / 2).max(12),
                };
                codesculpt_core::primitives::make_sphere(r, segs, rings, op_id)
            }
            "ellipsoid" => crate::geom_ops::eval_ellipsoid(self.scene, &pos, &kw, op_id, &ctx)?,
            "capsule" => crate::geom_ops::eval_capsule(self.scene, &pos, &kw, op_id, &ctx)?,
            "merge" => crate::geom_ops::merge_parts(None, &pos, &kw, &ctx)?,
            "conform" => crate::geom_ops::eval_conform(&pos, &kw, op_id, &ctx)?,
            "heightfield" => crate::geom_ops::eval_heightfield(self.scene, &pos, &kw, op_id, &ctx)?,
            "icosphere" => {
                let r = get_num_any(0, &["r", "radius"], None)?;
                let level = get_num_any(1, &["subdiv", "subdivisions", "level", "levels"], Some(1.0))?;
                make_icosphere(r, level, op_id, &ctx)?
            }
            "torus" => {
                let maj = get_num_any(0, &["R", "major"], None)?;
                let min = get_num_any(1, &["r", "minor"], None)?;
                if !maj.is_finite() || !min.is_finite() || maj <= 1e-9 || min <= 1e-9 {
                    return Err(format!("{ctx}: torus requires positive major and minor radii (R={maj}, r={min})"));
                }
                if min >= maj {
                    return Err(format!("{ctx}: torus minor radius (r={min}) must be less than the major radius (R={maj})"));
                }
                let asked = whole_count(get_num_any(2, &["segs", "segments"], Some(32.0))?, &ctx)?;
                let segs = circle_segs(self.scene, "torus", maj + min, asked, 3, 96);
                // rings= sets the tube's cross-section segments explicitly, so a
                // low-poly ring (e.g. segs=8, rings=4) is possible; the default keeps at least 12.
                let rings = match kw.get("rings") {
                    Some(v) => {
                        let n = whole_count(v.as_num(&ctx)?, &ctx)?;
                        warn_if_clamped(self.scene, "torus", "rings", n, 3, 48);
                        n.clamp(3, 48)
                    }
                    // under chord_tol() the tube's own circle (radius r) sets its count
                    None => match self.scene.chord_tol {
                        Some(_) => circle_segs(self.scene, "torus", min, (asked / 2).max(12), 3, 48)
                            .min(codesculpt_core::primitives::MAX_CHORD_SEGS / 2),
                        None => (segs / 2).max(12),
                    },
                };
                codesculpt_core::primitives::make_torus(maj, min, segs, rings, op_id)
            }
            "extrude2d" | "revolve" | "loft" | "sweep" if crate::sketch_ops::takes_sketch(name, &pos, &kw) => {
                crate::sketch_ops::solid(self.scene, name, &pos, &kw, op_id, &ctx)?
            }
            "revolve" => curve_profile::revolve(self.scene, &pos, &kw, get_num_any, op_id, &ctx)?,
            "arc_tube" => {
                let center = if let Some(v) = kw.get("center").or_else(|| kw.get("at")).or_else(|| pos.first()) {
                    v.as_vec3(&ctx)?
                } else {
                    Vec3::ZERO
                };
                let rx = get_num_any(1, &["rx", "r_x"], None)?;
                let rz = get_num_any(2, &["rz", "r_z"], Some(rx))?;
                let start = get_num_any(3, &["start", "start_deg", "a0"], Some(-90.0))?;
                let end = get_num_any(4, &["end", "end_deg", "a1"], Some(90.0))?;
                let r = get_num_any(5, &["r", "tube_r", "radius"], Some(0.08))?;
                let segs = whole_count(get_num_any(6, &["segs", "segments", "arc_segs"], Some(16.0))?, &ctx)?;
                warn_if_clamped(self.scene, "arc_tube", "segs", segs, 4, 128);
                codesculpt_core::primitives::make_arc_tube(center, rx, rz, start, end, r, segs, 12, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "tube" => {
                let pts = kw
                    .get("points")
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing points"))?
                    .as_vec3_list(&ctx)?;
                let r = get_num_any(1, &["r", "radius"], Some(0.08))?;
                let segs = whole_count(get_num_any(2, &["segs", "segments"], Some(12.0))?, &ctx)?;
                warn_if_clamped(self.scene, "tube", "segs", segs, 6, 64);
                let closed = kw.get("closed").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
                codesculpt_core::primitives::make_tube(&pts, r, segs, closed, op_id).map_err(|e| format!("{ctx}: {e}"))?
            }
            "extrude2d" => {
                let pts = kw
                    .get("points")
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing points"))?
                    .as_vec2_list(&ctx)?;
                let z0 = get_num(1, "z0", Some(0.0))?;
                let z1 = get_num(2, "z1", Some(1.0))?;
                if let Some(holes_v) = kw.get("holes") {
                    let mut holes: Vec<Vec<(f64, f64)>> = Vec::new();
                    if let Val::List(items) = holes_v {
                        for h in items {
                            holes.push(h.as_vec2_list(&ctx)?);
                        }
                    } else {
                        return Err(format!("{ctx}: holes must be list of 2D polygons"));
                    }
                    codesculpt_core::curves::make_extrude_2d_with_holes(&pts, &holes, z0, z1, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    codesculpt_core::primitives::make_extrude_2d(&pts, z0, z1, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?
                }
            }
            "pipe" | "hollow_cyl" => {
                let r_out = get_num_any(0, &["r_out", "ro", "outer", "r"], None)?;
                let r_in = get_num_any(1, &["r_in", "ri", "inner"], None)?;
                let h = get_num_any(2, &["h", "height", "len", "length"], None)?;
                let segs = whole_count(get_num_any(3, &["segs", "segments"], Some(32.0))?, &ctx)?;
                let segs = circle_segs(self.scene, "pipe", r_out, segs, 3, 128);
                let mut m = codesculpt_core::primitives::make_pipe(r_out, r_in, h, segs, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                orient_along_axis(&mut m, kw.get("axis").or_else(|| pos.get(4)), &ctx)?;
                m
            }
            "loft" => {
                let secs_val = kw
                    .get("sections")
                    .or_else(|| kw.get("profiles"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing sections [(z, [(x,y),...]), ...]"))?;
                let mut sections: Vec<(f64, Vec<(f64, f64)>)> = Vec::new();
                if let Val::List(items) = secs_val {
                    for it in items {
                        if let Val::List(pair) = it {
                            if pair.len() == 2 {
                                let z = pair[0].as_num(&ctx)?;
                                let poly = pair[1].as_vec2_list(&ctx)?;
                                sections.push((z, poly));
                                continue;
                            }
                        }
                        return Err(format!("{ctx}: each loft section must be (z, [(x,y), ...])"));
                    }
                } else {
                    return Err(format!("{ctx}: sections must be a list"));
                }
                let segs = whole_count(get_num_any(1, &["segs", "segments"], Some(24.0))?, &ctx)?;
                let thickness = get_num_any(2, &["thickness", "t", "wall"], Some(0.0))?;
                let align = kw
                    .get("align")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(true);
                // Equal-size profiles connect corner to corner, so `segs` is unused and not clamped.
                let same_count = sections.first().is_some_and(|(_, p0)| {
                    p0.len() >= 3 && sections.iter().all(|(_, p)| p.len() == p0.len())
                });
                if !same_count {
                    warn_if_clamped(self.scene, "loft", "segs", segs, 8, 128);
                }
                codesculpt_core::primitives::make_loft_ext(&sections, segs, thickness, align, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "sheet" => {
                let rows_val = kw
                    .get("rows")
                    .or_else(|| kw.get("grid"))
                    .or_else(|| kw.get("points"))
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing 3D point grid [[(x,y,z),...], ...]"))?;
                let mut grid: Vec<Vec<Vec3>> = Vec::new();
                if let Val::List(row_vals) = rows_val {
                    for rv in row_vals {
                        grid.push(rv.as_vec3_list(&ctx)?);
                    }
                } else {
                    return Err(format!("{ctx}: rows must be a list of 3D point lists"));
                }
                let thickness = get_num_any(1, &["thickness", "t", "wall"], Some(0.02))?;
                let wrap_u = kw
                    .get("wrap_u")
                    .or_else(|| kw.get("closed"))
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                codesculpt_core::primitives::make_sheet(&grid, thickness, wrap_u, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "thread" | "helix" => {
                let r_min = get_num_any(0, &["r_minor", "r_min", "r_in", "r0", "r"], None)?;
                let r_maj = get_num_any(1, &["r_major", "r_maj", "r_out", "r1"], Some(r_min * 1.15))?;
                let pitch = get_num_any(2, &["pitch", "p"], Some(r_min * 0.3))?;
                let turns = get_num_any(3, &["turns", "n"], Some(4.0))?;
                let segs = whole_count(get_num_any(4, &["segs", "segments"], Some(28.0))?, &ctx)?;
                warn_if_clamped(self.scene, "thread", "segs", segs, 12, 96);
                if turns.is_finite() && turns * codesculpt_core::primitives::THREAD_RINGS_PER_PITCH as f64 > codesculpt_core::primitives::THREAD_MAX_RINGS as f64 {
                    let per = codesculpt_core::primitives::THREAD_MAX_RINGS as f64 / turns;
                    self.scene.push_warning(format!(
                        "thread: turns={turns} exceeds full resolution ({} turns); only {per:.1} rings per pitch, the profile is under-sampled: stack shorter thread() segments",
                        codesculpt_core::primitives::THREAD_MAX_RINGS / codesculpt_core::primitives::THREAD_RINGS_PER_PITCH
                    ));
                }
                codesculpt_core::primitives::make_thread(r_min, r_maj, pitch, turns, segs, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "sweep" => {
                let prof = kw
                    .get("profile")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing 2D profile"))?
                    .as_vec2_list(&ctx)?;
                let path = kw
                    .get("path")
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing 3D path"))?
                    .as_vec3_list(&ctx)?;
                let closed = kw.get("closed").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
                let scale_end = kw.get("scale_end").or_else(|| kw.get("taper")).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(1.0);
                let twist_deg = kw.get("twist").or_else(|| kw.get("twist_deg")).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                if (scale_end - 1.0).abs() > 1e-6 || twist_deg.abs() > 1e-6 {
                    codesculpt_core::curves::make_sweep_advanced(&prof, &path, scale_end, twist_deg, closed, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    codesculpt_core::primitives::make_sweep(&prof, &path, closed, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?
                }
            }
            "text3d" | "text" => {
                let txt = kw
                    .get("text")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing text string"))?
                    .as_str(&ctx)?;
                // defaults: 0.5 x 0.1 units in metres (upstream); 10 mm letters 1.2 mm deep in small units
                let mpu = self.scene.unit.meters_per_unit();
                let (dh, dd) = if mpu < 0.05 { (0.010 / mpu, 0.0012 / mpu) } else { (0.5, 0.1) };
                let h = get_num_any(1, &["size", "h", "height"], Some(dh))?;
                let d = get_num_any(2, &["depth", "d", "t"], Some(dd))?;
                let font = kw.get("font").map(|f| f.as_str(&ctx)).transpose()?;
                let tol = kw.get("tol").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(2e-5 / self.scene.unit.meters_per_unit());
                if font == Some("pixel") {
                    // the old 5x7 block font: capitals only, so say when the text changes (#765)
                    if txt.chars().any(|c| c.is_ascii_lowercase()) {
                        self.scene.push_warning(format!(
                            "text3d: font=\"pixel\" has capitals only: {txt:?} is drawn as {:?} (the default font has lowercase)",
                            txt.to_ascii_uppercase()
                        ));
                    }
                    codesculpt_core::primitives::make_text_3d(txt, h, d, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?
                } else if let Some(path) = font {
                    // TrueType font: capital H = height; multi-line with '\n'; shaping scripts -> SVG + outline()
                    let bytes = self.scene.load_asset_bytes(path).map_err(|e| format!("{ctx}: {e}"))?;
                    let index = whole_count(kw.get("index").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0), &ctx)?;
                    codesculpt_core::ttf::text_mesh(&bytes, index, txt, h, d, tol, op_id).map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    // built-in outline font (Nunito Bold), capital H = height
                    codesculpt_core::ttf::builtin_text_mesh(txt, h, d, tol, op_id).map_err(|e| format!("{ctx}: {e}"))?
                }
            }
            "gear" => {
                let teeth = whole_count_named(get_num_any(0, &["teeth", "z", "n"], None)?, "teeth (z)", &ctx)?;
                let module = get_num_any(1, &["module", "m"], Some(1.0))?;
                let h = get_num_any(2, &["h", "height"], Some(1.0))?;
                let pa = get_num_any(3, &["pressure_angle", "pa"], Some(20.0))?;
                let bore = get_num_any(4, &["bore", "bore_r"], Some(0.0))?;
                let helix = get_num_any(5, &["helix"], Some(0.0))?;
                let steps = match kw.get("helix_steps").or_else(|| pos.get(6)) {
                    Some(v) => Some(whole_count_named(v.as_num(&ctx)?, "helix_steps", &ctx)?),
                    None => None,
                };
                codesculpt_core::primitives::make_gear_helical(teeth, module, h, pa, bore, helix, steps, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "hull" => {
                // hull(a, b, ...) of parts and/or (x, y, z) points, or hull(parts=[...]) / hull(points=[...])
                let mut pts = Vec::new();
                for v in kw.get("parts").into_iter().chain(kw.get("points")).chain(pos.iter()) {
                    collect_hull_points(v, &mut pts, &ctx)?;
                }
                codesculpt_core::ops::convex_hull_points(&pts, op_id).map_err(|e| format!("{ctx}: {e}"))?
            }
            "nurbs_surface" => {
                let grid_val = kw.get("grid").or_else(|| kw.get("points")).or_else(|| kw.get("pts")).or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing control grid [[(x,y,z),...], ...] (rows of points)"))?;
                let Val::List(rows) = grid_val else {
                    return Err(format!("{ctx}: the control grid is a list of rows of (x, y, z) points"));
                };
                let ctrl = rows.iter().map(|r| r.as_vec3_list(&ctx)).collect::<Result<Vec<_>, _>>()?;
                let weights = match kw.get("weights") {
                    Some(Val::List(rows)) => Some(
                        rows.iter()
                            .map(|r| match r {
                                Val::List(ws) => ws.iter().map(|w| w.as_num(&ctx)).collect::<Result<Vec<_>, _>>(),
                                _ => Err(format!("{ctx}: weights= is a list of rows of numbers, one per control point")),
                            })
                            .collect::<Result<Vec<_>, _>>()?,
                    ),
                    Some(_) => return Err(format!("{ctx}: weights= is a list of rows of numbers, one per control point")),
                    None => None,
                };
                let deg_u = whole_count_named(get_num_any(1, &["degree_u"], Some(3.0))?, "degree_u", &ctx)?;
                let deg_v = whole_count_named(get_num_any(2, &["degree_v"], Some(3.0))?, "degree_v", &ctx)?;
                // default chord tolerance: 1/500 of the control grid's size
                let mut bb = Aabb::empty();
                ctrl.iter().flatten().for_each(|p| bb.include(*p));
                let tol = get_num_any(3, &["tol"], Some((bb.size().len() / 500.0).max(1e-9)))?;
                let t = get_num_any(4, &["thickness", "t"], Some(0.02))?;
                let wrap_u = kw.get("wrap_u").or_else(|| kw.get("closed")).or_else(|| pos.get(5))
                    .map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
                codesculpt_core::primitives::make_nurbs_surface(&ctrl, weights.as_deref(), deg_u, deg_v, tol, t, wrap_u, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "load_scene" | "load_solid" => {
                let path = kw.get("path").or_else(|| pos.first())
                    .ok_or_else(|| format!("{ctx}: missing GLB path or asset"))?.as_str(&ctx)?;
                let yup = kw.get("yup").or_else(|| pos.get(1))
                    .map(|value| value.as_bool(&ctx)).transpose()?;
                let parts = match self.load_3mf_plates(path, kw.get("plate"), &ctx)? {
                    Some(parts) => parts.into_iter().map(|(n, m)| (n, String::new(), m)).collect(),
                    None => self.scene.load_glb_parts_with_groups(path, yup).map_err(|e| format!("{ctx}: {e}"))?,
                };
                self.warn_yup_ignored(name, path, yup);
                if name == "load_solid" {
                    let parts = parts.into_iter().map(|(part, _, mesh)| (part, mesh)).collect();
                    codesculpt_core::import::union_glb_parts(parts).map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    let tx = self.scene.begin_transaction();
                    for (part, group, mesh) in parts {
                        // Keep the file's parent nodes as the part's group path, so export rebuilds them.
                        let placed = self.scene.set_part(part.clone(), mesh).and_then(|_| {
                            if group.is_empty() { Ok(()) } else { self.scene.set_part_group(&part, &group) }
                        });
                        if let Err(err) = placed {
                            self.scene.abort_transaction(tx);
                            return Err(self.map_scene_err(&ctx, err));
                        }
                        self.vars.remove(&part);
                    }
                    return Ok(Val::Bool(true));
                }
            }
            "lithophane" => crate::fab_ops::eval_lithophane(self.scene, &pos, &kw, op_id, &ctx)?,
            "heightmap" => {
                // heightmap("img.png", width=|height=, depth=1, base=1, invert=false, res=200, smooth=0, center=true)
                let path_or_key = kw
                    .get("path")
                    .or_else(|| kw.get("file"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing image path"))?
                    .as_str(&ctx)?;
                let opt = |k: &str| -> Result<Option<f64>, String> { kw.get(k).map(|v| v.as_num(&ctx)).transpose() };
                let flag = |k: &str, d: bool| -> Result<bool, String> { Ok(kw.get(k).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(d)) };
                let opts = codesculpt_core::heightmap::HeightmapOpts {
                    width: opt("width")?,
                    height: opt("height")?,
                    depth: opt("depth")?.unwrap_or(1.0),
                    base: opt("base")?.unwrap_or(1.0),
                    invert: flag("invert", false)?,
                    res: whole_count(opt("res")?.unwrap_or(200.0), &ctx)?,
                    smooth: whole_count(opt("smooth")?.unwrap_or(0.0), &ctx)?,
                    center: flag("center", true)?,
                };
                let bytes = self.scene.load_asset_bytes(path_or_key).map_err(|e| format!("{ctx}: {e}"))?;
                let img = codesculpt_core::image_io::decode(&bytes).map_err(|e| format!("{ctx}: {e}"))?;
                codesculpt_core::heightmap::heightmap_mesh(&img, &opts, op_id).map_err(|e| format!("{ctx}: {e}"))?
            }
            "outline" => {
                // outline("file.svg", z0, z1, scale=1, width=, height=, center=true, tol=0.02 mm-equivalent)
                let path_or_key = kw
                    .get("path")
                    .or_else(|| kw.get("file"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing path/asset string"))?
                    .as_str(&ctx)?;
                let z0 = get_num(1, "z0", Some(0.0))?;
                let z1 = get_num(2, "z1", Some(1.0))?;
                let opt = |k: &str| -> Result<Option<f64>, String> { kw.get(k).map(|v| v.as_num(&ctx)).transpose() };
                // default flattening tolerance: 0.02 mm in the scene unit (r=4 mm circle -> ~32 sides)
                let tol_default = 2e-5 / self.scene.unit.meters_per_unit();
                let opts = codesculpt_core::svg_outline::OutlineOpts {
                    z0,
                    z1,
                    scale: opt("scale")?.unwrap_or(1.0),
                    width: opt("width")?,
                    height: opt("height")?,
                    center: kw.get("center").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true),
                    tol: opt("tol")?.unwrap_or(tol_default),
                };
                let bytes = self.scene.load_asset_bytes(path_or_key).map_err(|e| format!("{ctx}: {e}"))?;
                let text = String::from_utf8(bytes).map_err(|_| format!("{ctx}: '{path_or_key}' is not UTF-8 SVG text"))?;
                codesculpt_core::svg_outline::outline_mesh(&text, &opts, op_id).map_err(|e| format!("{ctx}: {e}"))?
            }
            "trace" => {
                // trace("img.png", z0, z1, width=|height=|scale=, threshold="auto", invert=false, smooth=0,
                //       simplify=, min_area=, stroke=, holes=true, center=true)
                let path_or_key = kw
                    .get("path")
                    .or_else(|| kw.get("file"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing image path"))?
                    .as_str(&ctx)?;
                let opt = |k: &str| -> Result<Option<f64>, String> { kw.get(k).map(|v| v.as_num(&ctx)).transpose() };
                let flag = |k: &str, d: bool| -> Result<bool, String> { Ok(kw.get(k).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(d)) };
                let threshold = match kw.get("threshold") {
                    None => None,
                    Some(Val::Str(s)) if s.eq_ignore_ascii_case("auto") => None,
                    Some(v) => Some(v.as_num(&ctx).map_err(|_| format!("{ctx}: threshold= is \"auto\" or a brightness cut 0..1"))?),
                };
                let opts = codesculpt_core::trace::TraceOpts {
                    z0: get_num(1, "z0", Some(0.0))?,
                    z1: get_num(2, "z1", Some(1.0))?,
                    width: opt("width")?,
                    height: opt("height")?,
                    scale: opt("scale")?,
                    threshold,
                    invert: flag("invert", false)?,
                    smooth: whole_count(opt("smooth")?.unwrap_or(0.0), &ctx)?,
                    simplify: opt("simplify")?,
                    // never simplify finer than 0.02 mm in the scene unit by default
                    default_tol: 2e-5 / self.scene.unit.meters_per_unit(),
                    min_area: opt("min_area")?,
                    stroke: opt("stroke")?,
                    holes: flag("holes", true)?,
                    center: flag("center", true)?,
                };
                let bytes = self.scene.load_asset_bytes(path_or_key).map_err(|e| format!("{ctx}: {e}"))?;
                let img = codesculpt_core::image_io::decode(&bytes).map_err(|e| format!("{ctx}: {e}"))?;
                let (mesh, traced) = codesculpt_core::trace::trace_mesh(&img, &opts, op_id).map_err(|e| format!("{ctx}: {e}"))?;
                let base = std::path::Path::new(path_or_key).file_name().and_then(|f| f.to_str()).unwrap_or(path_or_key);
                self.scene.push_note(format!("{} {}", traced.summary(base), self.scene.unit.symbol()));
                if let Some(hint) = traced.hint {
                    self.scene.push_warning(hint);
                }
                mesh
            }
            "load" | "import" => {
                let path_or_key = kw
                    .get("path")
                    .or_else(|| kw.get("file"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing path/asset string"))?
                    .as_str(&ctx)?;
                let yup = kw
                    .get("yup")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?;
                let mesh = match self.load_3mf_plates(path_or_key, kw.get("plate"), &ctx)? {
                    // every object of the build (or of one plate) in one mesh
                    Some(parts) => {
                        let mut it = parts.into_iter().map(|(_, m)| m);
                        let mut mesh = it.next().unwrap_or_default();
                        for m in it {
                            mesh.append_mesh(&m);
                        }
                        mesh
                    }
                    None => self.scene.load_asset_mesh_with_opts(path_or_key, yup).map_err(|e| format!("{ctx}: {e}"))?,
                };
                self.warn_yup_ignored(name, path_or_key, yup);
                mesh
            }
            _ => {
                // Some names are both a call and a pipe op (group, anchor): list each once.
                let mut known: Vec<&str> = CALL_NAMES.to_vec();
                known.extend(PIPE_OP_NAMES.iter().filter(|op| !CALL_NAMES.contains(op)));
                for op in crate::geom_ops::CALLS.iter().chain(crate::geom_ops::PIPE_OPS) {
                    if !known.contains(op) {
                        known.push(op);
                    }
                }
                return Err(format!(
                    "{ctx}: unknown function '{name}'{}",
                    unknown_name_hint(name, &known)
                ));
            }
        };

        // Optional placement kwargs common to all primitives: rot=, at= (single OR multi-point!), z0=
        if let Some(rot) = kw.get("rot").or_else(|| kw.get("rotate")) {
            let rv = rot.as_vec3(&ctx)?;
            mesh.rotate_deg(rv.x, rv.y, rv.z);
        }
        if name != "arc_tube" {
            if let Some(at) = kw.get("at").or_else(|| if matches!(name, "outline" | "heightmap" | "trace") { None } else { kw.get("center") }) {
                let pts = at.as_vec3_list(&ctx)?;
                if pts.len() > MAX_BATCH_POINTS {
                    return Err(format!(
                        "{ctx}: at=[...] count {} exceeds limit ({MAX_BATCH_POINTS}); \
                         for many copies of one shape use inst(shape, at=[...])",
                        pts.len()
                    ));
                }
                if pts.len() == 1 {
                    mesh.translate(pts[0]);
                } else if pts.len() > 1 {
                    let base = mesh;
                    let base_bb = base.aabb();
                    let mut combined = PolyMesh::new();
                    let mut inst_bbs: Vec<Aabb> = Vec::with_capacity(pts.len());
                    for p in pts {
                        let mut inst = base.clone();
                        inst.translate(p);
                        let ibb = if base_bb.is_valid() {
                            Aabb {
                                min: base_bb.min + p,
                                max: base_bb.max + p,
                            }
                        } else {
                            inst.aabb()
                        };
                        if combined.faces.is_empty() {
                            combined = inst;
                        } else if inst_bbs.iter().any(|b| b.overlaps(&ibb, 1e-5)) {
                            combined = codesculpt_core::boolean::boolean_op(&combined, &inst, BoolOp::Union, None, op_id)
                                .map_err(|e| format!("{ctx}: {e}"))?;
                        } else {
                            combined.append_mesh(&inst);
                        }
                        if self.scene.max_faces_per_part > 0 && combined.faces.len() > self.scene.max_faces_per_part {
                            return Err(format!(
                                "{ctx}: at=[...] exceeded face limit ({} > {})",
                                combined.faces.len(),
                                self.scene.max_faces_per_part
                            ));
                        }
                        inst_bbs.push(ibb);
                    }
                    combined.placement_count = inst_bbs.len();
                    mesh = combined;
                }
            }
        }
        if !matches!(name, "extrude2d" | "outline" | "trace") {
            if let Some(z0v) = kw.get("z0") {
                let z0 = z0v.as_num(&ctx)?;
                let bb = mesh.aabb();
                if bb.is_valid() {
                    mesh.translate(Vec3::new(0.0, 0.0, z0 - bb.min.z));
                }
            }
        }
        Ok(Val::Mesh(Arc::new(mesh)))
    }

    /// A mesh, or a list of meshes taken as their boolean union, so
    /// `[cyl(...) for i in range(n)] | flat()` and `add([a, b])` work.
    fn mesh_or_union(&mut self, v: Val, ctx: &str) -> Result<Arc<PolyMesh>, String> {
        match v {
            Val::List(items) => {
                let mut meshes = mesh_list(items, ctx)?;
                let first = meshes.remove(0);
                if meshes.is_empty() {
                    return Ok(Arc::new(first));
                }
                let op_id = self.scene.next_op();
                codesculpt_core::boolean::boolean_batch(&first, &meshes, BoolOp::Union, None, op_id)
                    .map(Arc::new)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            Val::Mesh(m) => Ok(m),
            other => other.as_mesh(ctx).map(Arc::new),
        }
    }

    /// Prefix a pipe-op warning with its line and, inside `name = ...`, the part name.
    fn locate_warning(&self, line: usize, msg: String) -> String {
        match self.current_target.as_deref() {
            Some(part) => format!("line {line} ('{part}'): {msg}"),
            None => format!("line {line}: {msg}"),
        }
    }

    /// Push a located clamp warning once: a loop or macro repeating the same call warns one time.
    fn warn_clamped_once(&mut self, line: usize, msg: Option<String>) {
        if let Some(msg) = msg {
            let msg = self.locate_warning(line, msg);
            if !self.scene.eval_warnings.contains(&msg) {
                self.scene.push_warning(msg);
            }
        }
    }

    /// A colour argument whose channels are clamped to 0..1 later on: read it, warning if one is out.
    fn checked_colour_arg(&mut self, v: &Val, ctx: &str, line: usize, op: &str, param: &str) -> Result<[f32; 4], String> {
        let rgba = v.as_rgba(ctx)?;
        self.warn_clamped_once(line, rgba_clamp_warning(op, param, &rgba[..channels_given(v)]));
        Ok(rgba)
    }

    fn apply_pipe_op(
        &mut self,
        mesh: Arc<PolyMesh>,
        op_name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<PolyMesh, String> {
        let (mut out, certs, _) =
            self.apply_pipe_op_certified(mesh, None, (None, None), op_name, pos, kw, line)?;
        if let Some((si, mf)) = certs {
            out.add_certificates(si, mf);
        }
        Ok(out)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "carries input mesh, certificates, cached verdicts, op name, args and line"
    )]
    fn apply_pipe_op_certified(
        &mut self,
        mesh: Arc<PolyMesh>,
        known_certs: Option<(bool, bool)>,
        known_checks: CachedChecks,
        op_name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<CertifiedMesh, String> {
        // Carry cached overlap/self-intersection verdicts (and manifold cert) across similarity
        // transforms (`move`, `rot`, positive uniform `scale`) unless a huge translation could
        // lose enough f64 mantissa bits to collapse a tiny gap (#830).
        let can_preserve = (known_checks.0.is_some()
            || known_checks.1.is_some()
            || known_certs.is_some())
            && matches!(op_name, "move" | "translate" | "rot" | "rotate" | "scale");
        let preserved = if can_preserve {
            let preserve_checks = similarity_keeps_checks(op_name, &pos, &mesh);
            if preserve_checks {
                let mf = known_certs.is_some_and(|(_, m)| m);
                let si = known_certs.is_some_and(|(s, _)| s)
                    || known_checks.1 == Some(codesculpt_core::boolean::OverlapCheck::Clear);
                let checks = (
                    known_checks.0,
                    known_checks.1.or_else(|| {
                        si.then_some(codesculpt_core::boolean::OverlapCheck::Clear)
                    }),
                );
                let certs = (si || mf).then_some((si, mf));
                (certs, checks)
            } else {
                (None, (None, None))
            }
        } else {
            (None, (None, None))
        };

        let res = if is_boolean_op(op_name) {
            self.apply_boolean_op_certified(mesh, known_certs, op_name, pos, kw, line)
                .map(|(m, certs)| (m, Some(certs), (None, None)))
        } else {
            self.apply_pipe_op_inner(Arc::unwrap_or_clone(mesh), op_name, pos, kw, line)
                .map(|m| (m, preserved.0, preserved.1))
        };
        res.map_err(|err| attach_topic_usage_hint(op_name, err))
    }

    fn apply_boolean_op_certified(
        &mut self,
        mesh: Arc<PolyMesh>,
        known_certs: Option<(bool, bool)>,
        op_name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<(PolyMesh, (bool, bool)), String> {
        let ctx = format!("line {line}: | {op_name}()");
        if let Some(allowed) = allowed_pipe_kwargs(op_name) {
            check_allowed_kwargs(&kw, allowed, &ctx)?;
        }
        check_positional_count(pos.len(), max_pipe_positional(op_name), allowed_pipe_kwargs(op_name), &ctx)?;
        let op_id = self.scene.next_op();
        let kind = match op_name {
            "add" | "union" | "smooth_add" => BoolOp::Union,
            "intersect" | "smooth_intersect" => BoolOp::Intersect,
            _ => BoolOp::Difference,
        };
        let operand = pos.first().or_else(|| kw.get("other")).ok_or(format!("{ctx}: missing operand"))?;
        // A list operand stands for its union: add/cut take every mesh as a tool;
        // intersect keeps what lies inside any of them.
        let mut others: Vec<PolyMesh> = match operand {
            Val::List(items) => mesh_list(items.clone(), &ctx)?,
            v => vec![v.as_mesh(&ctx)?],
        };
        if kind == BoolOp::Intersect && others.len() > 1 {
            let first = others.remove(0);
            let (u, _) = codesculpt_core::boolean::boolean_batch_owned_certified(
                first,
                None,
                &others,
                BoolOp::Union,
                None,
                op_id,
            )
            .map_err(|e| format!("{ctx}: {e}"))?;
            others = vec![u];
        }
        let placements = if let Some(at) = kw.get("at") {
            let pts = at.as_vec3_list(&ctx)?;
            if pts.len() > MAX_BATCH_POINTS {
                return Err(format!("{ctx}: at=[...] count {} exceeds limit ({MAX_BATCH_POINTS})", pts.len()));
            }
            pts
        } else {
            vec![Vec3::ZERO]
        };
        // `fillet=r` rounds the seam where the two solids meet (`segs` strips, 1 = chamfer);
        // `smooth_add(b, r)` and its kin are the same with the radius required
        let fillet = if op_name.starts_with("smooth_") {
            let r = kw
                .get("r")
                .or_else(|| kw.get("radius"))
                .or_else(|| pos.get(1))
                .ok_or(format!("{ctx}: missing radius: {op_name}(b, r)"))?
                .as_num(&ctx)?;
            if !(r.is_finite() && r > 0.0) {
                return Err(format!("{ctx}: radius must be > 0 (got {r})"));
            }
            Some(r)
        } else {
            kw.get("fillet").or_else(|| kw.get("blend")).map(|v| v.as_num(&ctx)).transpose()?.filter(|r| *r > 0.0)
        };
        let fillet_segs = whole_count(
            kw.get("segs").or_else(|| kw.get("segments")).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(6.0),
            &ctx,
        )?;
        let before = fillet.map(|_| {
            let mut tool = PolyMesh::new();
            for p in &placements {
                for o in &others {
                    let mut inst = o.clone();
                    inst.translate(*p);
                    tool.append_mesh(&inst);
                }
            }
            (Arc::clone(&mesh), tool)
        });
        if placements.len() * others.len() > MAX_BATCH_POINTS {
            return Err(format!(
                "{ctx}: {} tools x {} placements exceeds limit ({MAX_BATCH_POINTS})",
                others.len(),
                placements.len()
            ));
        }
        let (mut out, mut certs) = if placements.len() * others.len() > 1 {
            let tools: Vec<PolyMesh> = placements
                .iter()
                .flat_map(|&p| {
                    others.iter().map(move |o| {
                        let mut inst = o.clone();
                        if p.len_sq() > 1e-12 {
                            inst.translate(p);
                        }
                        inst
                    })
                })
                .collect();
            match Arc::try_unwrap(mesh) {
                Ok(owned) => codesculpt_core::boolean::boolean_batch_owned_certified(
                    owned,
                    known_certs,
                    &tools,
                    kind,
                    None,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}"))?,
                Err(shared) => codesculpt_core::boolean::boolean_batch_certified(
                    &shared,
                    known_certs,
                    &tools,
                    kind,
                    None,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}"))?,
            }
        } else if let (Some(&p), Some(o)) = (placements.first(), others.pop()) {
            let mut inst = o;
            if p.len_sq() > 1e-12 {
                inst.translate(p);
            }
            match Arc::try_unwrap(mesh) {
                Ok(owned) => codesculpt_core::boolean::boolean_op_owned_certified(
                    owned,
                    known_certs,
                    &inst,
                    kind,
                    None,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}"))?,
                Err(shared) => codesculpt_core::boolean::boolean_op_certified(
                    &shared,
                    known_certs,
                    &inst,
                    kind,
                    None,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}"))?,
            }
        } else {
            (Arc::unwrap_or_clone(mesh), known_certs.unwrap_or((false, false)))
        };
        if let (Some(r), Some((base, tool))) = (fillet, before) {
            out = codesculpt_core::fillet::fillet_seam(&out, &base, &tool, r, fillet_segs, op_id)
                .map_err(|e| format!("{ctx}: {e}"))?;
            // The seam fillet adds new faces: nothing about the boolean's certificates carries over.
            certs = (false, false);
        }
        Ok((out, certs))
    }

    fn apply_pipe_op_inner(
        &mut self,
        mut mesh: PolyMesh,
        op_name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<PolyMesh, String> {
        let ctx = format!("line {line}: | {op_name}()");
        if let Some(allowed) = allowed_pipe_kwargs(op_name) {
            check_allowed_kwargs(&kw, allowed, &ctx)?;
        }
        check_positional_count(pos.len(), max_pipe_positional(op_name), allowed_pipe_kwargs(op_name), &ctx)?;
        let op_id = self.scene.next_op();
        match op_name {
            "emboss" | "deboss" => crate::fab_ops::eval_emboss(self.scene, &mesh, op_name, &pos, &kw, op_id, &ctx),
            "displace" => {
                let src = kw.get("image").or_else(|| kw.get("pattern")).or_else(|| pos.first()).ok_or(format!("{ctx}: missing image path or pattern name"))?.as_str(&ctx)?.to_string();
                let depth = kw.get("depth").or_else(|| pos.get(1)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.5);
                let img = if src.contains('.') {
                    let bytes = self.scene.load_asset_bytes(&src).map_err(|e| format!("{ctx}: {e}"))?;
                    codesculpt_core::image_io::decode(&bytes).map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    codesculpt_core::displace::pattern(&src).map_err(|e| format!("{ctx}: {e}"))?
                };
                use codesculpt_core::displace::{MapMode, Region};
                let map = match kw.get("map").map(|v| v.as_str(&ctx)).transpose()?.unwrap_or("cyl") {
                    "cyl" | "cylinder" => MapMode::Cyl,
                    "xy" | "top" | "planar" => MapMode::Xy,
                    "box" | "tri" | "triplanar" => MapMode::Box,
                    other => return Err(format!("{ctx}: map must be cyl, xy or box (got '{other}')")),
                };
                // a flat (xy / top / planar) map textures the top unless told otherwise; cyl and box maps
                // texture the sides
                let region = match kw.get("where").map(|v| v.as_str(&ctx)).transpose()?.unwrap_or(if map == MapMode::Xy { "top" } else { "sides" }) {
                    "sides" | "side" => Region::Sides,
                    "top" => Region::Top,
                    "bottom" => Region::Bottom,
                    "all" => Region::All,
                    other => return Err(format!("{ctx}: where must be sides, top, bottom or all (got '{other}')")),
                };
                let repeat = match kw.get("repeat") {
                    Some(Val::List(r)) if r.len() == 2 => (r[0].as_num(&ctx)?, r[1].as_num(&ctx)?),
                    Some(v) => {
                        let k = v.as_num(&ctx)?;
                        (k, k)
                    }
                    None => (12.0, 6.0),
                };
                let o = codesculpt_core::displace::DisplaceOpts {
                    depth,
                    map,
                    region,
                    repeat,
                    edge: kw.get("edge").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0),
                    invert: kw.get("invert").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false),
                    max_faces: if self.scene.max_faces_per_part > 0 { self.scene.max_faces_per_part } else { 2_000_000 },
                };
                codesculpt_core::displace::displace(&mesh, &img, &o, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            // LLM-friendly names: fillet = rounded bevel with automatic smoothness, chamfer = 1 flat segment
            "fillet" | "chamfer" => {
                let mut kw2 = kw.clone();
                // CadQuery habit: fillet(r) / chamfer(w) with no edge selector rounds every edge
                let mut pos = pos;
                if matches!(pos.first(), Some(Val::Num(_))) && !kw.contains_key("edges") {
                    pos.insert(0, Val::Str("all".into()));
                }
                let r = kw
                    .get("r")
                    .or_else(|| kw.get("radius"))
                    .or_else(|| kw.get("w"))
                    .or_else(|| kw.get("width"))
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing radius"))?
                    .as_num(&ctx)?;
                let unit_mm = self.scene.unit.meters_per_unit() * 1000.0;
                // bevel rounds with at most 8 segments
                let auto = if op_name == "chamfer" { 1.0 } else { ((r * unit_mm / 0.35).ceil()).clamp(3.0, 8.0) };
                if !kw2.contains_key("segs") && !kw2.contains_key("segments") && pos.get(2).is_none() {
                    kw2.insert("segs".into(), Val::Num(auto));
                }
                let defaulted = matches!(pos.first(), Some(Val::Str(a)) if a == "all") && !kw.contains_key("edges");
                if op_name == "fillet" && defaulted {
                    // rounded bevels need a box or prism rims: when "all" can only chamfer (cylinders,
                    // extruded outlines) round the vertical edges and both rims instead
                    let segs = whole_count(kw2.get("segs").or_else(|| kw2.get("segments")).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(auto), &ctx)?;
                    let shape = kw.get("shape").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.5);
                    if !(shape > 0.0 && shape < 1.0) {
                        return Err(format!("{ctx}: shape must be strictly between 0 and 1 (got {shape}); 0.5 is round, lower is flatter, higher is squarer"));
                    }
                    let bev = |m: &PolyMesh, sel: &str| {
                        let sel = EdgeSelector::parse_simple(sel).ok()?;
                        codesculpt_core::ops::bevel_edges_with_shape(m, &sel, r, segs, shape, op_id).ok()
                    };
                    let fell_back = |w: &Option<String>| w.as_deref().is_some_and(|w| w.contains("fell back"));
                    // the width bevel actually used when it had to shrink it ("clamped to 0.0002")
                    let used_width = |w: &Option<String>| -> Option<f64> {
                        let w = w.as_deref()?;
                        let i = w.find("width=")?;
                        let rest = &w[i..];
                        let j = rest.find("clamped to ")? + "clamped to ".len();
                        rest[j..].split(|c: char| !(c.is_ascii_digit() || c == '.')).next()?.parse().ok()
                    };
                    // a rounding squeezed to a sliver of the asked radius is no rounding at all
                    let tiny = |w: &Option<String>| used_width(w).is_some_and(|u| u < r * 0.5);
                    // the width "all" gets to, once tried
                    let all_width = |w: &Option<String>| used_width(w).unwrap_or(r);
                    let mut best_all: Option<Option<f64>> = None;
                    // with more than one segment "all" rounds only a box and chamfers anything else
                    // (pots, trays, cylinders: a costly whole-mesh chamfer that is never kept), so
                    // there it is tried only when the rims below round nothing
                    if codesculpt_core::ops::bevel_all_can_round(&mesh, segs) {
                        best_all = Some(None);
                        if let Some((out, warn)) = bev(&mesh, "all") {
                            if !fell_back(&warn) && !tiny(&warn) {
                                if let Some(msg) = warn {
                                    let msg = self.locate_warning(line, msg);
                                    self.scene.push_warning(msg);
                                }
                                return Ok(out);
                            }
                            best_all = Some(Some(all_width(&warn)));
                        }
                    }
                    // fall back to the outer vertical edges and the rims, each only where it rounds
                    let mut m = mesh.clone();
                    let mut done: Vec<&str> = Vec::new();
                    let mut warns: Vec<String> = Vec::new();
                    // a rim clamped to half a thin wall (a bullnose) still counts as rounded: only a
                    // rounding under a quarter of r and under 0.3 mm is a sliver
                    let sliver = |w: &Option<String>| used_width(w).is_some_and(|u| u < r * 0.25 && u * unit_mm < 0.3);
                    for sel in ["vertical", "top_rim", "bottom_rim"] {
                        if let Some((out, warn)) = bev(&m, sel) {
                            if !fell_back(&warn) && !sliver(&warn) {
                                m = out;
                                done.push(sel);
                                warns.extend(warn);
                            }
                        }
                    }
                    if !done.is_empty() {
                        for msg in warns {
                            let msg = self.locate_warning(line, msg);
                            self.scene.push_warning(msg);
                        }
                        return Ok(m);
                    }
                    // nothing rounds and "all" only chamfers a sliver: leave the part as it is and say
                    // why, instead of a useless 0.0002 chamfer
                    let best_all = best_all.unwrap_or_else(|| bev(&mesh, "all").map(|(_, w)| all_width(&w)));
                    if best_all.is_none_or(|u| u < r * 0.5) {
                        let squeezed = best_all.map(|u| format!(" (the edges leave room for only {u:.4})")).unwrap_or_default();
                        let msg = self.locate_warning(line, format!(
                            "fillet({r}): no edges of this part can be rounded by {r}{squeezed}, so it was left unchanged; \
                             a rim takes at most half its wall. Use fillet(top_rim, r) with r up to half the wall, the recipe's \
                             own rim (tray(..., rim=), pot(..., rim=), lidbox(..., rim=)), round the solid before hollowing or \
                             cutting it, or the shape's own corner radius (tray(..., r=), rrect)"
                        ));
                        self.scene.push_warning(msg);
                        return Ok(mesh);
                    }
                }
                // a named selector that finds no sharp edge (e.g. vertical on a tray whose corners are
                // already round): nothing to round, so say so and keep the part
                if let Some(Val::Str(sel_s)) = kw.get("edges").or_else(|| pos.first()) {
                    if let Ok(sel) = EdgeSelector::parse_simple(sel_s) {
                        if sel.select(&mesh).is_empty() {
                            let msg = self.locate_warning(line, format!(
                                "{op_name}({sel_s}, {r}): this part has no sharp {sel_s} edges (they are already rounded or \
                                 smooth), so it was left unchanged; for a rounder corner use the shape's own radius \
                                 (tray(..., r=), rrect)"
                            ));
                            self.scene.push_warning(msg);
                            return Ok(mesh);
                        }
                    }
                }
                let pos2: Vec<Val> = pos.into_iter().take(2).collect();
                self.apply_pipe_op_inner(mesh, "bevel", pos2, kw2, line)
            }
            "bevel" => {
                let sel_s = kw.get("edges").or_else(|| pos.first()).ok_or(format!("{ctx}: missing edges selector"))?.as_str(&ctx)?;
                let sel = EdgeSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let w = kw
                    .get("w")
                    .or_else(|| kw.get("width"))
                    .or_else(|| kw.get("r"))
                    .or_else(|| kw.get("radius"))
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing width"))?
                    .as_num(&ctx)?;
                let segs = whole_count(
                    kw.get("segs")
                        .or_else(|| kw.get("segments"))
                        .or_else(|| pos.get(2))
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(1.0),
                    &ctx,
                )?;
                let shape = kw.get("shape").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.5);
                let (out, warn) = codesculpt_core::ops::bevel_edges_with_shape(&mesh, &sel, w, segs, shape, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                if let Some(msg) = warn {
                    let msg = self.locate_warning(line, msg);
                    self.scene.push_warning(msg);
                }
                Ok(out)
            }
            "shell" => {
                let t = kw
                    .get("t")
                    .or_else(|| kw.get("thickness"))
                    .or_else(|| kw.get("wall"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing thickness"))?
                    .as_num(&ctx)?;
                let open_top = kw.get("open_top").or_else(|| pos.get(1)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true);
                codesculpt_core::ops::shell_solid(&mesh, t, open_top, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "extrude" => {
                let sel_s = kw.get("faces").or_else(|| pos.first()).ok_or(format!("{ctx}: missing faces selector"))?.as_str(&ctx)?;
                let sel = FaceSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let dist = kw.get("dist").or_else(|| kw.get("d")).or_else(|| pos.get(1)).ok_or(format!("{ctx}: missing dist"))?.as_num(&ctx)?;
                codesculpt_core::ops::extrude_faces(&mesh, &sel, dist, None, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "inset" => {
                let sel_s = kw.get("faces").or_else(|| pos.first()).ok_or(format!("{ctx}: missing faces selector"))?.as_str(&ctx)?;
                let sel = FaceSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let amt = kw.get("amt").or_else(|| kw.get("amount")).or_else(|| pos.get(1)).ok_or(format!("{ctx}: missing amount"))?.as_num(&ctx)?;
                let depth = kw.get("depth").or_else(|| pos.get(2)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                codesculpt_core::ops::inset_faces(&mesh, &sel, amt, depth, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "subsurf" | "subdiv" => {
                let lv = kw
                    .get("levels")
                    .or_else(|| kw.get("level"))
                    .or_else(|| kw.get("n"))
                    .or_else(|| pos.first())
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(1.0);
                let lv = whole_count(lv, &ctx)?;
                warn_if_clamped(self.scene, "subsurf", "levels", lv, 0, 4);
                let crease_deg = if let Some(cv) = kw.get("crease").or_else(|| pos.get(1)) {
                    match cv {
                        Val::Bool(true) => Some(55.0),
                        Val::Bool(false) => None,
                        Val::Num(deg) if deg.is_finite() && *deg > 0.0 => Some(*deg),
                        Val::Num(deg) if deg.is_finite() && *deg <= 0.0 => None,
                        _ => {
                            return Err(format!(
                                "{ctx}: invalid crease value (expected bool or finite angle in degrees)"
                            ))
                        }
                    }
                } else {
                    None
                };
                let eff_lv = lv.min(4);
                if self.scene.max_faces_per_part > 0 && eff_lv > 0 {
                    let corners: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
                    let est_faces = corners.saturating_mul(4usize.saturating_pow((eff_lv - 1) as u32));
                    if est_faces > self.scene.max_faces_per_part {
                        return Err(format!(
                            "{ctx}: subsurf({lv}) would produce ~{est_faces} faces, exceeding max_faces_per_part ({})",
                            self.scene.max_faces_per_part
                        ));
                    }
                }
                Ok(codesculpt_core::ops::subsurf_catmull_clark_creased(&mesh, lv, crease_deg, op_id))
            }
            "move" | "translate" => {
                let v = if pos.len() == 1 {
                    pos[0].as_vec3(&ctx)?
                } else {
                    Vec3::new(
                        pos.first().map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0),
                        pos.get(1).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0),
                        pos.get(2).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0),
                    )
                };
                mesh.translate(v);
                Ok(mesh)
            }
            "rot" | "rotate" => {
                let rx = pos.first().map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                let ry = pos.get(1).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                let rz = pos.get(2).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                mesh.rotate_deg(rx, ry, rz);
                Ok(mesh)
            }
            "scale" => {
                let sx = pos.first().ok_or(format!("{ctx}: missing scale"))?.as_num(&ctx)?;
                let sy = pos.get(1).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(sx);
                let sz = pos.get(2).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(sy);
                if !sx.is_finite() || !sy.is_finite() || !sz.is_finite()
                    || sx.abs() <= 1e-9 || sy.abs() <= 1e-9 || sz.abs() <= 1e-9
                {
                    return Err(format!("{ctx}: scale requires non-zero finite axes (sx={sx}, sy={sy}, sz={sz})"));
                }
                mesh.scale(Vec3::new(sx, sy, sz));
                Ok(mesh)
            }
            "lay_flat" => {
                let (m, info) = codesculpt_core::orient::lay_flat(&mesh);
                if info.curved {
                    let mm2 = (self.scene.unit.meters_per_unit() * 1000.0).powi(2);
                    let touch = info.contact_area * mm2 + 0.0;
                    let touch = if touch < 0.05 { "only at points or along an edge".to_string() } else { format!("with {touch:.1} mm²") };
                    self.scene.push_note(format!(
                        "lay_flat: no flat face to rest on; turned to the least overhang ({:.0} mm² facing down), touching the bed {touch} (add a flat base, or use a brim)",
                        info.overhang_area * mm2
                    ));
                }
                Ok(m)
            }
            "align_z0" => {
                let z = pos.first().map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                let bb = mesh.aabb();
                if bb.is_valid() {
                    mesh.translate(Vec3::new(0.0, 0.0, z - bb.min.z));
                }
                Ok(mesh)
            }
            "align" => {
                let ax = kw.get("axis").or_else(|| pos.first()).ok_or(format!("{ctx}: missing axis"))?.as_str(&ctx)?
                    .chars().next().ok_or_else(|| format!("{ctx}: invalid axis '' (use x, y, z)"))?;
                let mode = kw.get("mode").or_else(|| pos.get(1)).map(|v| v.as_str(&ctx)).transpose()?.unwrap_or("min");
                let val = kw.get("val").or_else(|| kw.get("to")).or_else(|| pos.get(2)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                codesculpt_core::spatial::align_mesh(&mut mesh, ax, mode, val).map_err(|e| format!("{ctx}: {e}"))?;
                Ok(mesh)
            }
            "on" | "place_on" => {
                let base = pos.first().or_else(|| kw.get("base")).ok_or(format!("{ctx}: missing base part"))?.as_mesh(&ctx)?;
                let gap = kw.get("gap").or_else(|| pos.get(1)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                codesculpt_core::spatial::place_on_mesh(&mut mesh, &base, gap);
                Ok(mesh)
            }
            "mat" | "material" => {
                let mname = kw.get("name").or_else(|| pos.first()).map(|v| v.as_str(&ctx)).transpose()?.unwrap_or("mat").to_string();
                let colour_arg = kw.get("color").or_else(|| pos.get(1));
                let mut rgba = if let Some(cv) = colour_arg {
                    cv.as_rgba(&ctx)?
                } else {
                    [0.78, 0.80, 0.84, 1.0]
                };
                let metallic = kw.get("metallic").or_else(|| kw.get("m")).or_else(|| pos.get(2)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0) as f32;
                let roughness = kw.get("roughness").or_else(|| kw.get("r")).or_else(|| pos.get(3)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.5) as f32;
                let alpha_arg = kw.get("alpha").or_else(|| kw.get("opacity")).or_else(|| kw.get("a")).or_else(|| pos.get(4));
                // the colour as written; alpha= replaces its 4th channel, so that one is not checked
                let colour_warn = colour_arg.and_then(|cv| {
                    let n = channels_given(cv).min(if alpha_arg.is_some() { 3 } else { 4 });
                    rgba_clamp_warning(op_name, "color", &rgba[..n])
                });
                let mut alpha_warn = None;
                if let Some(av) = alpha_arg {
                    rgba[3] = av.as_num(&ctx)? as f32;
                    alpha_warn = number_clamp_warning(op_name, "alpha", rgba[3], 0.0, 1.0);
                }
                rgba = [
                    rgba[0].clamp(0.0, 1.0),
                    rgba[1].clamp(0.0, 1.0),
                    rgba[2].clamp(0.0, 1.0),
                    rgba[3].clamp(0.0, 1.0),
                ];
                let mut emissive_warn = None;
                let emissive = if let Some(ev) = kw.get("emissive") {
                    let v = ev.as_vec3(&ctx)?;
                    let given = [v.x as f32, v.y as f32, v.z as f32];
                    emissive_warn = colour_clamp_warning(
                        op_name,
                        "emissive",
                        &given,
                        "emissive",
                        "divide 0-255 values by 255, or set brightness with emissive_strength=",
                    );
                    given.map(|c| c.clamp(0.0, 1.0))
                } else {
                    [0.0, 0.0, 0.0]
                };
                let emissive_strength = kw
                    .get("emissive_strength")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(1.0) as f32;
                let transmission = kw
                    .get("transmission")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0) as f32;
                let ior = kw
                    .get("ior")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(1.5) as f32;
                let double_sided = kw
                    .get("double_sided")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let tag_filter = kw.get("faces").or_else(|| kw.get("tag")).map(|v| v.as_str(&ctx)).transpose()?;
                for msg in [
                    colour_warn,
                    number_clamp_warning(op_name, "metallic", metallic, 0.0, 1.0),
                    number_clamp_warning(op_name, "roughness", roughness, 0.0, 1.0),
                    alpha_warn,
                    emissive_warn,
                    number_clamp_warning(op_name, "emissive_strength", emissive_strength, 0.0, f32::INFINITY),
                    number_clamp_warning(op_name, "transmission", transmission, 0.0, 1.0),
                    number_clamp_warning(op_name, "ior", ior, 1.0, 3.0),
                ] {
                    self.warn_clamped_once(line, msg);
                }
                // photo maps: map=, rough_map=, bump_map=, normal_map=, maps= (a whole set), bump=, tile=, project=
                let kstr = |k: &str| -> Result<Option<String>, String> { kw.get(k).map(|v| v.as_str(&ctx).map(str::to_string)).transpose() };
                let knum = |k: &str| -> Result<Option<f64>, String> { kw.get(k).map(|v| v.as_num(&ctx)).transpose() };
                let tex_args = codesculpt_core::texture::TexArgs {
                    map: kstr("map")?,
                    rough_map: kstr("rough_map")?,
                    bump_map: kstr("bump_map")?,
                    normal_map: kstr("normal_map")?,
                    maps: kstr("maps")?,
                    bump: knum("bump")?,
                    tile: knum("tile")?,
                    project: kstr("project")?,
                    tint: colour_arg.is_some().then_some([rgba[0], rgba[1], rgba[2]]),
                    roughness: kw.get("roughness").or_else(|| kw.get("r")).or_else(|| pos.get(3)).is_some().then_some(roughness.clamp(0.0, 1.0)),
                };
                let tex = if tex_args.any() {
                    let scene = &self.scene;
                    let has_uvs = mesh.faces.iter().any(|f| f.uvs.len() == f.verts.len() && !f.uvs.is_empty());
                    let (maps, note) = codesculpt_core::texture::build(
                        &tex_args,
                        mesh.aabb(),
                        has_uvs,
                        &|p| scene.load_asset_bytes(p),
                        &|d| scene.list_asset_dir(d),
                    )
                    .map_err(|e| format!("{ctx}: {e}"))?;
                    self.scene.push_note(format!("line {line}: mat(\"{mname}\") {note}"));
                    Some(Box::new(maps))
                } else if let Some(k) = ["bump", "tile", "project"].into_iter().find(|k| kw.contains_key(*k)) {
                    return Err(format!("{ctx}: {k}= needs a picture: add map=\"photo.jpg\" (or maps=\"set_name\" for a downloaded set)"));
                } else {
                    None
                };
                // the maps' mean colour and roughness stand in where textures are not drawn (3MF, slicer slots)
                let (mut base_rgb, mut base_rough) = ([rgba[0], rgba[1], rgba[2]], roughness.clamp(0.0, 1.0));
                if let Some(t) = &tex {
                    if let Some(c) = t.mean_srgb() {
                        base_rgb = c;
                    }
                    if let Some(r) = t.mean_rough() {
                        base_rough = r;
                    }
                }
                let mat = codesculpt_core::Material {
                    name: mname,
                    color: [base_rgb[0], base_rgb[1], base_rgb[2], rgba[3]],
                    metallic: metallic.clamp(0.0, 1.0),
                    roughness: base_rough,
                    emissive,
                    emissive_strength: emissive_strength.max(0.0),
                    transmission: transmission.clamp(0.0, 1.0),
                    ior: ior.clamp(1.0, 3.0),
                    double_sided,
                    tex,
                };
                if (pos.len() == 1 || (pos.is_empty() && kw.contains_key("name")))
                    && kw
                        .keys()
                        .all(|k| matches!(k.as_str(), "name" | "faces" | "tag"))
                {
                    self.name_only_mats
                        .entry(mat.name.clone())
                        .or_insert_with(|| NameOnlyMaterial {
                            line,
                            material: mat.clone(),
                            used: false,
                            other_owner: None,
                        });
                }
                mesh.assign_material(mat, tag_filter);
                Ok(mesh)
            }
            "color" => {
                let (mut rgba, given) = if pos.len() == 1 {
                    (pos[0].as_rgba(&ctx)?, channels_given(&pos[0]))
                } else {
                    let r = pos.first().ok_or(format!("{ctx}: missing r"))?.as_num(&ctx)? as f32;
                    let g = pos.get(1).ok_or(format!("{ctx}: missing g"))?.as_num(&ctx)? as f32;
                    let b = pos.get(2).ok_or(format!("{ctx}: missing b"))?.as_num(&ctx)? as f32;
                    let a = pos.get(3).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(1.0) as f32;
                    ([r, g, b, a], pos.len().min(4))
                };
                let alpha_arg = kw.get("alpha").or_else(|| kw.get("opacity")).or_else(|| kw.get("a"));
                // the colour as written; alpha= replaces its 4th channel, so that one is not checked
                let n = given.min(if alpha_arg.is_some() { 3 } else { 4 });
                let colour_warn = rgba_clamp_warning("color", if n == 4 { "rgba" } else { "rgb" }, &rgba[..n]);
                self.warn_clamped_once(line, colour_warn);
                if let Some(av) = alpha_arg {
                    rgba[3] = av.as_num(&ctx)? as f32;
                    let alpha_warn = number_clamp_warning("color", "alpha", rgba[3], 0.0, 1.0);
                    self.warn_clamped_once(line, alpha_warn);
                }
                rgba = [
                    rgba[0].clamp(0.0, 1.0),
                    rgba[1].clamp(0.0, 1.0),
                    rgba[2].clamp(0.0, 1.0),
                    rgba[3].clamp(0.0, 1.0),
                ];
                let tag_filter = kw.get("faces").or_else(|| kw.get("tag")).map(|v| v.as_str(&ctx)).transpose()?;
                let name = if rgba[3] < 1.0 - 1e-4 {
                    format!("rgba_{:.2}_{:.2}_{:.2}_{:.2}", rgba[0], rgba[1], rgba[2], rgba[3])
                } else {
                    format!("rgb_{:.2}_{:.2}_{:.2}", rgba[0], rgba[1], rgba[2])
                };
                let mat = codesculpt_core::Material {
                    name,
                    color: rgba,
                    metallic: 0.0,
                    roughness: 0.5,
                    ..Default::default()
                };
                mesh.assign_material(mat, tag_filter);
                Ok(mesh)
            }
            "mirror" => {
                let ax = pos.first().or_else(|| kw.get("axis")).ok_or(format!("{ctx}: missing axis"))?.as_str(&ctx)?
                    .chars().next().ok_or_else(|| format!("{ctx}: invalid axis '' (use x, y, z)"))?;
                let u = kw.get("union").or_else(|| pos.get(1)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true);
                codesculpt_core::ops::mirror_mesh(&mesh, ax, u, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "pattern_linear" | "array" => {
                let cnt = whole_count(kw.get("count").or_else(|| kw.get("n")).or_else(|| pos.first()).ok_or(format!("{ctx}: missing count"))?.as_num(&ctx)?, &ctx)?;
                let step = kw.get("step").or_else(|| pos.get(1)).ok_or(format!("{ctx}: missing step (dx,dy,dz)"))?.as_vec3(&ctx)?;
                let u = kw.get("union").or_else(|| pos.get(2)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true);
                codesculpt_core::ops::array_linear_bounded(&mesh, cnt, step, u, self.scene.max_faces_per_part, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "pattern_radial" | "radial" => {
                let cnt = whole_count(kw.get("count").or_else(|| kw.get("n")).or_else(|| pos.first()).ok_or(format!("{ctx}: missing count"))?.as_num(&ctx)?, &ctx)?;
                let (pos_r, pos_u) = match pos.get(1) {
                    Some(Val::Bool(_)) => (None, pos.get(1)),
                    Some(_) => (pos.get(1), pos.get(2)),
                    None => (None, None),
                };
                let radius = kw.get("r").or_else(|| kw.get("radius")).or(pos_r).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                let axis = axis_letter(kw.get("axis"), &ctx)?;
                let u = kw.get("union").or(pos_u).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true);
                codesculpt_core::ops::array_radial_ex_bounded(&mesh, cnt, radius, axis, u, self.scene.max_faces_per_part, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "repair" => {
                let o = codesculpt_core::repair::RepairOpts {
                    tol: kw.get("tol").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0),
                    fill_holes: kw.get("holes").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true),
                    max_hole: whole_count(kw.get("max_hole").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(500.0), &ctx)?,
                    min_part: kw.get("min_part").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0),
                };
                let (out, rep) = codesculpt_core::repair::repair(&mesh, &o, op_id).map_err(|e| format!("{ctx}: {e}"))?;
                self.scene.push_warning(rep.summary());
                Ok(out)
            }
            "decimate" | "lod" => {
                let ratio = kw.get("ratio").or_else(|| pos.first()).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.5);
                let target_faces = kw.get("faces").or_else(|| kw.get("target_faces")).map(|v| v.as_num(&ctx)).transpose()?.map(|x| x.max(4.0) as usize);
                codesculpt_core::ops::decimate_mesh(&mesh, ratio, target_faces, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "smooth" => {
                let angle = kw.get("angle").or_else(|| pos.first()).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(35.0);
                let weighted = kw.get("weighted").or_else(|| pos.get(1)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true);
                // smooth(0) smooths nothing: it is flat(), so a part that asks for it is never
                // given the scene's default smoothing at export
                let angle = angle.clamp(0.0, 180.0);
                mesh.smooth_angle_deg = (angle > 0.0).then_some(angle);
                mesh.weighted_normals = angle > 0.0 && weighted;
                Ok(mesh)
            }
            "flat" => {
                mesh.smooth_angle_deg = None;
                mesh.weighted_normals = false;
                Ok(mesh)
            }
            "hull" => codesculpt_core::ops::convex_hull_points(&mesh.verts, op_id).map_err(|e| format!("{ctx}: {e}")),
            "pivot" => {
                let v = kw
                    .get("at")
                    .or_else(|| kw.get("mode"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing pivot (\"origin\", \"center\", \"base\" or (x, y, z))"))?;
                mesh.pivot = Some(match v {
                    Val::List(_) => {
                        let p = v.as_vec3(&ctx)?;
                        codesculpt_core::Pivot::Point([p.x, p.y, p.z])
                    }
                    _ => codesculpt_core::Pivot::parse(v.as_str(&ctx)?).map_err(|e| format!("{ctx}: {e}"))?,
                });
                Ok(mesh)
            }
            "solidify" => {
                let t = kw.get("t").or_else(|| kw.get("thickness")).or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing thickness"))?.as_num(&ctx)?;
                let offset = kw.get("offset").or_else(|| pos.get(1)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(-1.0);
                let open_top = kw.get("open_top").or_else(|| pos.get(2)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
                codesculpt_core::deform::solidify_mesh(&mesh, t, offset, open_top, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "deform" => {
                let mode = kw.get("mode").or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing deform mode (bend|twist|taper|shear|curve|lattice|noise)"))?.as_str(&ctx)?;
                // The parameter each positional argument fills, as the arms below read them: the 3rd is
                // the angle for bend and twist and the factor for taper and shear. Any other mode is left
                // unchecked so that deform_simple reports it as unknown.
                let slots: Option<&[&str]> = match mode.to_lowercase().as_str() {
                    "curve" => Some(&["mode", "path", "axis"]),
                    "lattice" => Some(&["mode", "corners"]),
                    "bend" | "twist" => Some(&["mode", "axis", "angle"]),
                    "taper" => Some(&["mode", "axis", "factor"]),
                    "shear" => Some(&["mode", "axis", "factor", "dir"]),
                    "noise" => Some(crate::geom_ops::DEFORM_NOISE_SLOTS),
                    _ => None,
                };
                if let Some(slots) = slots {
                    check_positional_slots(pos.len(), slots, &kw, &ctx)?;
                }
                crate::geom_ops::check_deform_noise_kwargs(mode, &kw, &ctx)?;
                match mode.to_lowercase().as_str() {
                    "noise" => crate::geom_ops::deform_noise(&mesh, &pos, &kw, &ctx),
                    "curve" => {
                        let path = kw.get("path").or_else(|| pos.get(1))
                            .ok_or(format!("{ctx}: deform('curve') missing path=[(x,y,z),...]"))?.as_vec3_list(&ctx)?;
                        let axis = axis_letter(kw.get("axis").or_else(|| pos.get(2)), &ctx)?;
                        codesculpt_core::deform::deform_curve(&mesh, &path, axis, op_id).map_err(|e| format!("{ctx}: {e}"))
                    }
                    "lattice" => {
                        let pts = kw.get("corners").or_else(|| pos.get(1))
                            .ok_or(format!("{ctx}: deform('lattice') missing 8 corner points"))?.as_vec3_list(&ctx)?;
                        let corners: [Vec3; 8] = pts.try_into().map_err(|pts: Vec<Vec3>| {
                            format!("{ctx}: deform('lattice') requires exactly 8 corner points, got {}", pts.len())
                        })?;
                        codesculpt_core::deform::deform_lattice(&mesh, &corners, op_id).map_err(|e| format!("{ctx}: {e}"))
                    }
                    "shear" => {
                        let axis = axis_letter(kw.get("axis").or_else(|| pos.get(1)), &ctx)?;
                        let (dir, sign) = shear_dir(kw.get("dir").or_else(|| pos.get(3)), axis, &ctx)?;
                        let factor = kw.get("factor").or_else(|| pos.get(2));
                        let slope = match (kw.get("angle"), factor) {
                            (Some(_), Some(_)) => {
                                return Err(format!("{ctx}: deform(\"shear\") takes factor= or angle=, not both"))
                            }
                            (Some(a), None) => {
                                let deg = a.as_num(&ctx)?;
                                if !deg.is_finite() || deg.abs() >= 89.0 {
                                    return Err(format!(
                                        "{ctx}: deform(\"shear\") angle must be strictly between -89 and 89 degrees (got {deg})"
                                    ));
                                }
                                deg.to_radians().tan()
                            }
                            (None, Some(f)) => f.as_num(&ctx)?,
                            (None, None) => 0.5,
                        };
                        let subdivs = whole_count(kw.get("subdivs").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0), &ctx)?;
                        codesculpt_core::deform::deform_shear(&mesh, axis, dir, slope * sign, subdivs, op_id)
                            .map_err(|e| format!("{ctx}: {e}"))
                    }
                    _ => {
                        let axis = axis_letter(kw.get("axis").or_else(|| pos.get(1)), &ctx)?;
                        let angle = kw.get("angle").or_else(|| pos.get(2)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(45.0);
                        let factor = kw.get("factor").or_else(|| pos.get(2)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.5);
                        let subdivs = whole_count(kw.get("subdivs").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0), &ctx)?;
                        codesculpt_core::deform::deform_simple(&mesh, mode, axis, angle, factor, subdivs, op_id)
                            .map_err(|e| format!("{ctx}: {e}"))
                    }
                }
            }
            "box_uv" => {
                // box_uv(scale=1, axis=, rect=(u0, v0, u1, v1)): each face projected onto its main
                // plane; axis= keeps a grain running along that axis at world scale
                let scale = kw.get("scale").or_else(|| pos.first()).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(1.0);
                let axis = match kw.get("axis") {
                    Some(v) => Some(match v.as_str(&ctx)?.to_ascii_lowercase().as_str() {
                        "x" => 0,
                        "y" => 1,
                        "z" => 2,
                        other => return Err(format!("{ctx}: axis must be x, y or z (got '{other}')")),
                    }),
                    None => None,
                };
                let rect = match kw.get("rect").or_else(|| pos.get(1)) {
                    Some(Val::List(r)) if r.len() == 4 => {
                        Some([r[0].as_num(&ctx)?, r[1].as_num(&ctx)?, r[2].as_num(&ctx)?, r[3].as_num(&ctx)?])
                    }
                    Some(_) => return Err(format!("{ctx}: rect= is (u0, v0, u1, v1), a corner pair of the atlas tile")),
                    None => None,
                };
                codesculpt_core::uv::box_uv(&mut mesh, scale, axis, rect).map_err(|e| format!("{ctx}: {e}"))?;
                Ok(mesh)
            }
            "offset" => crate::geom_ops::pipe_offset(&mesh, &pos, &kw, op_id, &ctx),
            "intent" => crate::geom_ops::pipe_intent(mesh, &pos, &kw, &ctx),
            "unwrap" | "uv" => {
                let faces = kw.get("faces").map(|v| v.as_str(&ctx)).transpose()?;
                if let Some(fv) = kw.get("fn") {
                    // uv(fn=(p, n) -> (u, v)): the script's own mapping, once per face corner
                    if kw.contains_key("angle") || kw.contains_key("margin") || !pos.is_empty() {
                        return Err(format!("{ctx}: fn= sets every UV itself; angle= and margin= belong to the automatic unwrap() (topic uv)"));
                    }
                    let f = self.fn_arg(fv, &ctx)?;
                    let sel = faces.map(|s| FaceSelector::parse_simple(s).map_err(|e| format!("{ctx}: {e}"))).transpose()?;
                    let uvs = self.per_corner(&mesh, &f, sel.as_ref(), line, &ctx, |r| match r {
                        Val::List(uv) if uv.len() == 2 => {
                            let (u, v) = (uv[0].as_num(&ctx)?, uv[1].as_num(&ctx)?);
                            if u.is_finite() && v.is_finite() {
                                Ok([u as f32, v as f32])
                            } else {
                                Err(format!("{ctx}: fn= gave a UV that is not finite ({u}, {v})"))
                            }
                        }
                        _ => Err(format!("{ctx}: fn= must give a (u, v) pair for each corner")),
                    })?;
                    for (fi, uv) in uvs {
                        mesh.faces[fi].uvs = uv;
                    }
                    return Ok(mesh);
                }
                if faces.is_some() {
                    return Err(format!("{ctx}: faces= goes with fn=; the automatic unwrap() covers the whole part (topic uv)"));
                }
                let angle = kw.get("angle").or_else(|| pos.first()).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(45.0);
                let margin = kw.get("margin").or_else(|| pos.get(1)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.01) as f32;
                let stats = codesculpt_core::uv::unwrap_lscm(&mut mesh, angle, margin).map_err(|e| format!("{ctx}: {e}"))?;
                self.scene.push_note(format!(
                    "uv: charts={} util={:.1}% stretch={:.3} inv={}",
                    stats.charts, stats.utilization * 100.0, stats.mean_stretch, stats.inverted_tris
                ));
                Ok(mesh)
            }
            "vcolor" | "bake_color" => {
                if let Some(fv) = kw.get("fn") {
                    // vcolor(fn=(p, n) -> (r, g, b)): the script's own colour, once per face corner
                    let others = ["color", "low", "high", "ramp", "axis", "sun", "shadow", "ambient", "steps", "ao"];
                    if !pos.is_empty() || others.iter().any(|k| kw.contains_key(*k)) {
                        return Err(format!("{ctx}: fn= gives every colour itself; it takes only faces= and multiply= (topic uv)"));
                    }
                    let f = self.fn_arg(fv, &ctx)?;
                    let sel = kw
                        .get("faces")
                        .map(|v| v.as_str(&ctx))
                        .transpose()?
                        .map(|s| FaceSelector::parse_simple(s).map_err(|e| format!("{ctx}: {e}")))
                        .transpose()?;
                    let multiply = kw.get("multiply").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
                    let cols = self.per_corner(&mesh, &f, sel.as_ref(), line, &ctx, |r| {
                        let c = r.as_rgba(&ctx).map_err(|_| format!("{ctx}: fn= must give an (r, g, b) or (r, g, b, a) colour for each corner"))?;
                        if c.iter().any(|ch| !ch.is_finite()) {
                            return Err(format!("{ctx}: fn= gave a colour that is not finite"));
                        }
                        Ok(c.map(|ch| ch.clamp(0.0, 1.0)))
                    })?;
                    for (fi, mut c) in cols {
                        let old = &mesh.faces[fi].colors;
                        if multiply && old.len() == c.len() {
                            for (new, was) in c.iter_mut().zip(old) {
                                for k in 0..4 {
                                    new[k] *= was[k];
                                }
                            }
                        }
                        mesh.faces[fi].colors = c;
                    }
                    return Ok(mesh);
                }
                let mut params = codesculpt_core::ops::VColorParams::default();
                if let Some(cv) = kw.get("color").or_else(|| pos.first()) {
                    params.color = Some(self.checked_colour_arg(cv, &ctx, line, op_name, "color")?);
                }
                if let Some(lv) = kw.get("low") {
                    params.low = Some(self.checked_colour_arg(lv, &ctx, line, op_name, "low")?);
                }
                if let Some(hv) = kw.get("high") {
                    params.high = Some(self.checked_colour_arg(hv, &ctx, line, op_name, "high")?);
                }
                if params.low.is_some() != params.high.is_some() {
                    return Err(format!("{ctx}: gradient requires both low= and high= colors"));
                }
                if let Some(rv) = kw.get("ramp") {
                    // vcolor(ramp=[(z, colour), ...]): colour stops in model units along axis=
                    let bad = || format!("{ctx}: ramp= is a list of (position, colour) stops, such as [(0, (0.3, 0.5, 0.2)), (8, (0.95, 0.95, 0.95))]");
                    let Val::List(items) = rv else { return Err(bad()) };
                    let mut stops = Vec::with_capacity(items.len());
                    for item in items {
                        match item {
                            Val::List(pair) if pair.len() == 2 => {
                                let col = self.checked_colour_arg(&pair[1], &ctx, line, op_name, "ramp")?;
                                stops.push((pair[0].as_num(&ctx)?, col));
                            }
                            _ => return Err(bad()),
                        }
                    }
                    params.ramp = Some(stops);
                }
                if let Some(axv) = kw.get("axis") {
                    let s = axv.as_str(&ctx)?;
                    params.axis = match s.to_ascii_lowercase().as_str() {
                        "x" => 0,
                        "y" => 1,
                        "z" => 2,
                        _ => return Err(format!("{ctx}: axis must be x, y, or z (got '{s}')")),
                    };
                }
                if let Some(sv) = kw.get("sun") {
                    params.sun = Some(sv.as_vec3(&ctx)?);
                }
                if let Some(shv) = kw.get("shadow") {
                    params.shadow = Some(self.checked_colour_arg(shv, &ctx, line, op_name, "shadow")?);
                }
                if let Some(av) = kw.get("ambient") {
                    params.ambient = av.as_num(&ctx)? as f32;
                }
                if let Some(stv) = kw.get("steps") {
                    params.steps = whole_count(stv.as_num(&ctx)?, &ctx)? as u32;
                }
                if let Some(aov) = kw.get("ao") {
                    params.ao = aov.as_num(&ctx)? as f32;
                }
                if let Some(fv) = kw.get("faces") {
                    let sel_s = fv.as_str(&ctx)?;
                    params.selector = Some(FaceSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?);
                }
                if let Some(mv) = kw.get("multiply") {
                    params.multiply = mv.as_bool(&ctx)?;
                }
                codesculpt_core::ops::op_vcolor(&mesh, &params).map_err(|e| format!("{ctx}: {e}"))
            }
            "remesh" => {
                let vs = kw.get("voxel_size").or_else(|| kw.get("size")).or_else(|| pos.first())
                    .map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                codesculpt_core::remesh::remesh_voxel(&mesh, vs, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "bisect" => {
                let n = kw.get("normal").or_else(|| pos.first())
                    .map(|v| v.as_vec3(&ctx)).transpose()?.unwrap_or(Vec3::Z);
                let offset = kw.get("offset").or_else(|| pos.get(1)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                let clear_inner = kw.get("clear_inner").or_else(|| pos.get(2)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
                codesculpt_core::remesh::bisect_mesh(&mesh, n, offset, clear_inner, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "group" => {
                let path = kw.get("path").or_else(|| kw.get("name")).or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing group path (e.g. | group(\"pavilion/drum\"))"))?.as_str(&ctx)?;
                self.pending_group = Some(path.to_string());
                Ok(mesh)
            }
            "print" => {
                let st = crate::arrange_ops::print_settings(&kw, &ctx)?;
                self.pending_print.get_or_insert_with(Default::default).merge(&st);
                Ok(mesh)
            }
            _ => {
                let known: Vec<&str> = PIPE_OP_NAMES.iter().chain(crate::geom_ops::PIPE_OPS).copied().collect();
                Err(format!("{ctx}: unknown pipeline op '{op_name}'{}", unknown_name_hint(op_name, &known)))
            }
        }
    }
}

pub fn eval_pipe(scene: &mut Scene, src: &str) -> Result<(), String> {
    eval_pipe_typed(scene, src).map_err(|e| e.to_string())
}

pub fn eval_pipe_typed(scene: &mut Scene, src: &str) -> Result<(), crate::LangError> {
    let prepared = Prepared::new(src).map_err(crate::LangError::Message)?;
    eval_prepared(scene, &prepared)
}

/// Evaluate a Pipe script and return its `expect()` results (empty when it has none).
pub(crate) fn eval_pipe_report(
    scene: &mut Scene,
    src: &str,
    print_check: Option<crate::expect::PrintCheck>,
) -> Result<crate::expect::ExpectReport, crate::LangError> {
    let prepared = Prepared::new(src).map_err(crate::LangError::Message)?;
    eval_prepared_report(scene, &prepared, print_check)
}

/// A tokenized script, so an animation reads its text once and evaluates it once per frame.
pub struct Prepared {
    toks: Vec<(Tok, usize)>,
}

impl Prepared {
    pub fn new(src: &str) -> Result<Self, String> {
        tokenize(src).map(|toks| Self { toks })
    }

    /// The script reads the clock (`t`, `frame`, `frames`, `fps`, `wave()`); one that does not
    /// draws the same geometry every frame, so a clip evaluates it once.
    pub fn reads_time(&self) -> bool {
        self.toks.windows(2).any(|w| {
            matches!(&w[0].0, Tok::Ident(n) if TIME_VARS.contains(&n.as_str()) || n == "wave") && !matches!(w[1].0, Tok::Eq)
        })
    }

    /// The script reads `frames` or `fps`, whose values at frame 0 depend on `animate(...)`
    /// (`t`, `frame` and `wave()` are 0 at frame 0 whatever the clip).
    pub fn reads_clip_length(&self) -> bool {
        self.toks.windows(2).any(|w| {
            matches!(&w[0].0, Tok::Ident(n) if n == "frames" || n == "fps") && !matches!(w[1].0, Tok::Eq)
        })
    }
}

/// Evaluate a [`Prepared`] script against `scene` (no transaction; see `eval_script_*`).
pub fn eval_prepared(scene: &mut Scene, prepared: &Prepared) -> Result<(), crate::LangError> {
    eval_prepared_report(scene, prepared, None).map(|_| ())
}

fn eval_prepared_report(
    scene: &mut Scene,
    prepared: &Prepared,
    print_check: Option<crate::expect::PrintCheck>,
) -> Result<crate::expect::ExpectReport, crate::LangError> {
    let vars = seed_vars(scene);
    let mut p = Parser {
        toks: &prepared.toks,
        pos: 0,
        depth: 0,
        stmts: 0,
        comp_steps: 0,
        join_bytes_left: MAX_JOIN_BYTES,
        macro_depth: 0,
        macro_calls: 0,
        work: 0,
        scene,
        vars,
        macros: HashMap::new(),
        last_stmt_bare_selector: None,
        current_target: None,
        pending_group: None,
        pending_print: None,
        bool_read_depth: 0,
        consumed_reads: Vec::new(),
        refined_reads: Vec::new(),
        invariant_err: None,
        name_only_mats: HashMap::new(),
        expects: Vec::new(),
        print_check,
        declared_params: Vec::new(),
        light_seq: 0,
    };
    p.run().map_err(|msg| p.invariant_err.take().unwrap_or(crate::LangError::Message(msg)))?;
    Ok(crate::expect::ExpectReport { checks: std::mem::take(&mut p.expects) })
}

/// True when `op_name(pos)` is a similarity transform (`move`, `rot`, positive uniform `scale`)
/// that keeps the overlap and self-intersection verdicts of `mesh`: a move or rotation that
/// reaches more than 1024 times the part's extent from the origin could round a small gap
/// away, so it does not keep them (#830).
fn similarity_keeps_checks(op_name: &str, pos: &[Val], mesh: &PolyMesh) -> bool {
    match op_name {
        "scale" => {
            let sx = pos.first().and_then(|v| v.as_num("").ok());
            let sy = pos.get(1).and_then(|v| v.as_num("").ok()).or(sx);
            let sz = pos.get(2).and_then(|v| v.as_num("").ok()).or(sy);
            matches!(
                (sx, sy, sz),
                (Some(x), Some(y), Some(z))
                    if x.is_finite() && x > 0.0 && x == y && y == z
            )
        }
        "move" | "translate" => {
            let bb = mesh.aabb();
            let sz = bb.size();
            let ext = sz.x.max(sz.y).max(sz.z);
            let shift = if pos.len() == 1 {
                pos[0].as_vec3("").ok()
            } else {
                Some(Vec3::new(
                    pos.first().and_then(|v| v.as_num("").ok()).unwrap_or(0.0),
                    pos.get(1).and_then(|v| v.as_num("").ok()).unwrap_or(0.0),
                    pos.get(2).and_then(|v| v.as_num("").ok()).unwrap_or(0.0),
                ))
            };
            if let Some(d) = shift {
                let max_abs = bb.min.x.abs().max(bb.max.x.abs())
                    .max(bb.min.y.abs()).max(bb.max.y.abs())
                    .max(bb.min.z.abs()).max(bb.max.z.abs());
                let d_max = d.x.abs().max(d.y.abs()).max(d.z.abs());
                ext > 0.0
                    && ext.is_finite()
                    && d_max.is_finite()
                    && (max_abs + d_max) <= 1024.0 * ext
            } else {
                false
            }
        }
        "rot" | "rotate" => {
            let bb = mesh.aabb();
            let sz = bb.size();
            let ext = sz.x.max(sz.y).max(sz.z);
            let max_abs = bb.min.x.abs().max(bb.max.x.abs())
                .max(bb.min.y.abs()).max(bb.max.y.abs())
                .max(bb.min.z.abs()).max(bb.max.z.abs());
            ext > 0.0 && ext.is_finite() && max_abs <= 1024.0 * ext
        }
        _ => false,
    }
}

#[cfg(test)]
mod similarity_tests {
    use super::{similarity_keeps_checks, Val};
    use codesculpt_core::math::Vec3;
    use codesculpt_core::primitives::make_box;

    fn nums(v: &[f64]) -> Vec<Val> {
        v.iter().map(|&n| Val::Num(n)).collect()
    }

    #[test]
    fn similarity_transforms_keep_checks_only_within_the_precision_guard() {
        let mesh = make_box(4.0, 1.0, 1.0, 0);
        assert!(similarity_keeps_checks("move", &nums(&[1000.0, 0.0, 0.0]), &mesh));
        assert!(similarity_keeps_checks("translate", &nums(&[0.0, -2000.0]), &mesh));
        assert!(!similarity_keeps_checks("move", &nums(&[1_048_576.0, 0.0, 0.0]), &mesh));
        assert!(!similarity_keeps_checks("move", &nums(&[f64::INFINITY]), &mesh));
        assert!(similarity_keeps_checks("rot", &nums(&[0.0, 0.0, 45.0]), &mesh));
        assert!(similarity_keeps_checks("scale", &nums(&[2.0]), &mesh));
        assert!(similarity_keeps_checks("scale", &nums(&[2.0, 2.0, 2.0]), &mesh));
        assert!(!similarity_keeps_checks("scale", &nums(&[2.0, 1.0, 2.0]), &mesh));
        assert!(!similarity_keeps_checks("scale", &nums(&[-1.0]), &mesh));
        assert!(!similarity_keeps_checks("bevel", &nums(&[0.1]), &mesh));

        let mut far = mesh;
        far.translate(Vec3::new(1_000_000.0, 0.0, 0.0));
        assert!(!similarity_keeps_checks("rot", &nums(&[0.0, 0.0, 45.0]), &far));
        assert!(!similarity_keeps_checks("move", &nums(&[1.0, 0.0, 0.0]), &far));
    }
}
