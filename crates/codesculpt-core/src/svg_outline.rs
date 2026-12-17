//! `outline("file.svg", z0, z1)`: read the filled shapes of an SVG and extrude them.
//!
//! Supported: `<path d>` (M L H V C S Q T A Z, absolute and relative), `<polygon>`, `<polyline>`
//! (closed, as SVG fills it), `<rect>`, `<circle>`, `<ellipse>`, and `transform=` on any element
//! or `<g>` (matrix, translate, scale, rotate, skewX, skewY). Shapes inside `<defs>`, `<clipPath>`,
//! `<mask>`, `<symbol>`, `<marker>` and `<pattern>`, and shapes with `fill="none"`, are skipped.
//! Curves are flattened to `tol` (in output units). SVG y points down, so y is flipped: the
//! extruded shape reads the same as the drawing when seen from +Z.
//!
//! Holes come from nesting (even-odd by containment): a ring inside an odd number of other rings
//! is a hole of the smallest ring around it; rings inside holes are islands again. This matches
//! both `fill-rule` values for the usual non-overlapping outlines (traced shapes, font glyphs).

use crate::boolean::{boolean_op, BoolOp};
use crate::curves::{make_extrude_2d_with_holes, make_extrude_2d_with_known_holes};
use crate::mesh::PolyMesh;
use crate::polyfill::FillRule;

type Pt = (f64, f64);

/// Affine 2D transform `[a b c d e f]` as in SVG: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug)]
struct Affine([f64; 6]);

impl Affine {
    const IDENTITY: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    fn then(self, inner: Affine) -> Affine {
        // self * inner: apply inner first, then self
        let [a, b, c, d, e, f] = self.0;
        let [a2, b2, c2, d2, e2, f2] = inner.0;
        Affine([
            a * a2 + c * b2,
            b * a2 + d * b2,
            a * c2 + c * d2,
            b * c2 + d * d2,
            a * e2 + c * f2 + e,
            b * e2 + d * f2 + f,
        ])
    }
    fn apply(&self, p: Pt) -> Pt {
        let [a, b, c, d, e, f] = self.0;
        (a * p.0 + c * p.1 + e, b * p.0 + d * p.1 + f)
    }
    /// Mean linear scale (for converting the flattening tolerance).
    fn scale(&self) -> f64 {
        let [a, b, c, d, _, _] = self.0;
        (a * d - b * c).abs().sqrt().max(1e-12)
    }
}

/// Parsed rings in SVG user units (y down), transforms applied.
pub fn parse_svg_rings(text: &str, tol_svg: f64) -> Result<Vec<Vec<Pt>>, String> {
    parse_svg_rings_min(text, tol_svg, 1)
}

/// Like [`parse_svg_rings`], but every curve gets at least `min_steps` segments (and every arc
/// at least `min_steps` per half turn) whatever `tol_svg` is. The sizing pass uses this with a
/// huge tolerance: the drawing's size is not known yet, but its bounding box must still follow
/// the curves, not just their end points.
fn parse_svg_rings_min(text: &str, tol_svg: f64, min_steps: usize) -> Result<Vec<Vec<Pt>>, String> {
    let fl = Flatten { tol: 0.0, min_steps: min_steps.max(1) };
    let mut rings: Vec<Vec<Pt>> = Vec::new();
    // stack of (tag, transform, hidden, fill rule)
    let mut stack: Vec<(String, Affine, bool, Option<FillRule>)> = vec![("#root".into(), Affine::IDENTITY, false, None)];
    let bytes = text.as_bytes();
    let mut i = 0;
    while let Some(off) = text[i..].find('<') {
        let start = i + off;
        if text[start..].starts_with("<!--") {
            i = text[start..].find("-->").map_or(text.len(), |e| start + e + 3);
            continue;
        }
        if text[start..].starts_with("<![CDATA[") {
            i = text[start..].find("]]>").map_or(text.len(), |e| start + e + 3);
            continue;
        }
        if text[start..].starts_with("<?") || text[start..].starts_with("<!") {
            i = text[start..].find('>').map_or(text.len(), |e| start + e + 1);
            continue;
        }
        // find the end of the tag, skipping quoted attribute values
        let mut j = start + 1;
        let mut quote: Option<u8> = None;
        while j < bytes.len() {
            let ch = bytes[j];
            match quote {
                Some(q) if ch == q => quote = None,
                Some(_) => {}
                None if ch == b'"' || ch == b'\'' => quote = Some(ch),
                None if ch == b'>' => break,
                None => {}
            }
            j += 1;
        }
        if j >= bytes.len() {
            return Err("svg: unterminated tag".into());
        }
        let tag_src = &text[start + 1..j];
        i = j + 1;
        if let Some(name) = tag_src.strip_prefix('/') {
            let name = name.trim();
            // pop to the matching open tag (tolerates unbalanced input)
            if let Some(pos) = stack.iter().rposition(|(t, _, _, _)| t == name) {
                if pos > 0 {
                    stack.truncate(pos);
                }
            }
            continue;
        }
        let self_closing = tag_src.trim_end().ends_with('/');
        let body = tag_src.trim_end().trim_end_matches('/');
        let name_end = body.find(|c: char| c.is_whitespace()).unwrap_or(body.len());
        let name = body[..name_end].to_string();
        let attrs = parse_attrs(&body[name_end..]);
        let (_, parent_tf, parent_hidden, parent_rule) =
            stack.last().cloned().unwrap_or(("#root".into(), Affine::IDENTITY, false, None));
        let rule = fill_rule(&attrs).or(parent_rule);
        let local_tf = match attr(&attrs, "transform") {
            Some(t) => parse_transform(t)?,
            None => Affine::IDENTITY,
        };
        let tf = parent_tf.then(local_tf);
        let hidden = parent_hidden
            || matches!(name.as_str(), "defs" | "clipPath" | "mask" | "symbol" | "marker" | "pattern" | "title" | "desc" | "metadata" | "style");
        if !hidden && !fill_none(&attrs) {
            let tol = tol_svg / tf.scale();
            let fl = Flatten { tol, ..fl };
            let local: Vec<Vec<Pt>> = match name.as_str() {
                "path" => match attr(&attrs, "d") {
                    Some(d) => parse_path(d, fl)?,
                    None => Vec::new(),
                },
                "polygon" | "polyline" => {
                    let nums = parse_numbers(attr(&attrs, "points").unwrap_or(""))?;
                    vec![nums.chunks_exact(2).map(|c| (c[0], c[1])).collect()]
                }
                "rect" => {
                    let x = num_attr(&attrs, "x");
                    let y = num_attr(&attrs, "y");
                    let w = num_attr(&attrs, "width");
                    let h = num_attr(&attrs, "height");
                    if w > 0.0 && h > 0.0 {
                        vec![vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]]
                    } else {
                        Vec::new()
                    }
                }
                "circle" => {
                    let r = num_attr(&attrs, "r");
                    ellipse_ring(num_attr(&attrs, "cx"), num_attr(&attrs, "cy"), r, r, fl)
                }
                "ellipse" => ellipse_ring(
                    num_attr(&attrs, "cx"),
                    num_attr(&attrs, "cy"),
                    num_attr(&attrs, "rx"),
                    num_attr(&attrs, "ry"),
                    fl,
                ),
                _ => Vec::new(),
            };
            // each shape is filled by its own fill rule; the result is simple rings, solids
            // counter-clockwise and holes clockwise, so shapes combine correctly afterwards
            let shape: Vec<Vec<Pt>> = local
                .into_iter()
                .filter_map(|r| clean_ring(r.into_iter().map(|p| tf.apply(p)).collect()))
                .collect();
            // no fill-rule given: rings that all wind the same way nest as holes (even-odd), which
            // is what traced outlines that ignore winding mean; mixed windings follow nonzero
            let eff = rule.unwrap_or_else(|| {
                let signs: Vec<bool> = shape.iter().map(|r| area(r) > 0.0).collect();
                if signs.len() > 1 && signs.iter().all(|&x| x == signs[0]) { FillRule::EvenOdd } else { FillRule::NonZero }
            });
            for c in crate::polyfill::fill_union(&shape, eff) {
                if let Some(c) = clean_ring(c) {
                    rings.push(c);
                }
            }
        }
        if !self_closing {
            stack.push((name, tf, hidden, rule));
        }
    }
    Ok(rings)
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let ks = i;
        while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = s[ks..i].to_string();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] != b'=' {
            if !key.is_empty() {
                out.push((key, String::new()));
            }
            continue;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
            let q = b[i];
            i += 1;
            let vs = i;
            while i < b.len() && b[i] != q {
                i += 1;
            }
            out.push((key, s[vs..i.min(b.len())].to_string()));
            i += 1;
        } else {
            let vs = i;
            while i < b.len() && !b[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push((key, s[vs..i].to_string()));
        }
    }
    out
}

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn num_attr(attrs: &[(String, String)], key: &str) -> f64 {
    attr(attrs, key)
        .map(|v| v.trim().trim_end_matches("px").trim_end_matches("mm"))
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// `fill-rule` from the attribute or the `style` (None: inherit).
fn fill_rule(attrs: &[(String, String)]) -> Option<FillRule> {
    let from = |v: &str| match v.trim() {
        "evenodd" => Some(FillRule::EvenOdd),
        "nonzero" => Some(FillRule::NonZero),
        _ => None,
    };
    attr(attrs, "fill-rule").and_then(from).or_else(|| {
        attr(attrs, "style").and_then(|st| {
            st.split(';').find_map(|kv| {
                let mut it = kv.splitn(2, ':');
                (it.next().map(str::trim) == Some("fill-rule")).then(|| it.next().and_then(from)).flatten()
            })
        })
    })
}

fn fill_none(attrs: &[(String, String)]) -> bool {
    if attr(attrs, "fill").map(str::trim) == Some("none") {
        return true;
    }
    attr(attrs, "style").is_some_and(|st| {
        st.split(';').any(|kv| {
            let mut it = kv.splitn(2, ':');
            matches!((it.next().map(str::trim), it.next().map(str::trim)), (Some("fill"), Some("none")))
        })
    })
}

/// Numbers in SVG syntax: "1.5.5" = 1.5 .5, "1-2" = 1 -2, exponents, commas/whitespace.
fn parse_numbers(s: &str) -> Result<Vec<f64>, String> {
    let mut sc = Scanner { b: s.as_bytes(), i: 0 };
    let mut out = Vec::new();
    loop {
        sc.skip_sep();
        if sc.i >= sc.b.len() {
            break;
        }
        out.push(sc.number()?);
    }
    Ok(out)
}

struct Scanner<'a> {
    b: &'a [u8],
    i: usize,
}

impl Scanner<'_> {
    fn skip_sep(&mut self) {
        while self.i < self.b.len() && (self.b[self.i].is_ascii_whitespace() || self.b[self.i] == b',') {
            self.i += 1;
        }
    }
    fn number(&mut self) -> Result<f64, String> {
        self.skip_sep();
        let st = self.i;
        if self.i < self.b.len() && matches!(self.b[self.i], b'-' | b'+') {
            self.i += 1;
        }
        let mut dot = false;
        while self.i < self.b.len() {
            match self.b[self.i] {
                b'0'..=b'9' => self.i += 1,
                b'.' if !dot => {
                    dot = true;
                    self.i += 1;
                }
                _ => break,
            }
        }
        if self.i < self.b.len() && matches!(self.b[self.i], b'e' | b'E') {
            let save = self.i;
            self.i += 1;
            if self.i < self.b.len() && matches!(self.b[self.i], b'-' | b'+') {
                self.i += 1;
            }
            let ds = self.i;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
            if ds == self.i {
                self.i = save;
            }
        }
        std::str::from_utf8(&self.b[st..self.i])
            .ok()
            .and_then(|t| t.parse::<f64>().ok())
            .ok_or_else(|| format!("svg: bad number near byte {st}"))
    }
    /// Arc flags may be written without separators ("a1 1 0 01 5 5").
    fn flag(&mut self) -> Result<bool, String> {
        self.skip_sep();
        match self.b.get(self.i) {
            Some(b'0') => {
                self.i += 1;
                Ok(false)
            }
            Some(b'1') => {
                self.i += 1;
                Ok(true)
            }
            _ => Err(format!("svg: bad arc flag near byte {}", self.i)),
        }
    }
}

fn parse_transform(s: &str) -> Result<Affine, String> {
    let mut tf = Affine::IDENTITY;
    let mut rest = s;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim().trim_start_matches(',').trim();
        let close = rest[open..].find(')').ok_or("svg: bad transform")? + open;
        let v = parse_numbers(&rest[open + 1..close])?;
        let g = |k: usize, d: f64| v.get(k).copied().unwrap_or(d);
        let m = match name {
            "matrix" if v.len() == 6 => Affine([v[0], v[1], v[2], v[3], v[4], v[5]]),
            "translate" => Affine([1.0, 0.0, 0.0, 1.0, g(0, 0.0), g(1, 0.0)]),
            "scale" => {
                let sx = g(0, 1.0);
                Affine([sx, 0.0, 0.0, g(1, sx), 0.0, 0.0])
            }
            "rotate" => {
                let (sn, cs) = g(0, 0.0).to_radians().sin_cos();
                let r = Affine([cs, sn, -sn, cs, 0.0, 0.0]);
                let (cx, cy) = (g(1, 0.0), g(2, 0.0));
                Affine([1.0, 0.0, 0.0, 1.0, cx, cy]).then(r).then(Affine([1.0, 0.0, 0.0, 1.0, -cx, -cy]))
            }
            "skewX" => Affine([1.0, 0.0, g(0, 0.0).to_radians().tan(), 1.0, 0.0, 0.0]),
            "skewY" => Affine([1.0, g(0, 0.0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0]),
            _ => return Err(format!("svg: unsupported transform '{name}'")),
        };
        tf = tf.then(m);
        rest = &rest[close + 1..];
    }
    Ok(tf)
}

/// Curve flattening: tolerance (SVG user units) and a floor on the segment count.
#[derive(Clone, Copy, Debug)]
struct Flatten {
    tol: f64,
    min_steps: usize,
}

impl Flatten {
    fn arc(&self, r: f64, sweep: f64) -> usize {
        let floor = (sweep.abs() / std::f64::consts::PI * self.min_steps as f64).ceil() as usize;
        arc_steps(r, sweep, self.tol).max(floor).clamp(1, 1024)
    }
    fn curve(&self, dd: f64) -> usize {
        flat_steps(dd, self.tol).max(self.min_steps).min(256)
    }
}

fn ellipse_ring(cx: f64, cy: f64, rx: f64, ry: f64, fl: Flatten) -> Vec<Vec<Pt>> {
    if rx <= 0.0 || ry <= 0.0 {
        return Vec::new();
    }
    let n = fl.arc(rx.max(ry), std::f64::consts::TAU).max(12);
    vec![(0..n)
        .map(|k| {
            let t = std::f64::consts::TAU * k as f64 / n as f64;
            (cx + rx * t.cos(), cy + ry * t.sin())
        })
        .collect()]
}

fn arc_steps(r: f64, sweep: f64, tol: f64) -> usize {
    let t = (tol / r).min(1.0);
    let step = 2.0 * (1.0 - t).acos();
    if !step.is_finite() || step <= 1e-6 {
        return 256;
    }
    ((sweep.abs() / step).ceil() as usize).clamp(1, 1024)
}

fn flat_steps(dd: f64, tol: f64) -> usize {
    ((0.75 * dd / tol).sqrt().ceil() as usize).clamp(1, 256)
}

fn dist(a: Pt, b: Pt) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// `d` attribute -> closed rings (each subpath is one ring; fill closes open subpaths).
fn parse_path(d: &str, fl: Flatten) -> Result<Vec<Vec<Pt>>, String> {
    let mut sc = Scanner { b: d.as_bytes(), i: 0 };
    let mut rings: Vec<Vec<Pt>> = Vec::new();
    let mut cur: Vec<Pt> = Vec::new();
    let mut pen: Pt = (0.0, 0.0);
    let mut start: Pt = (0.0, 0.0);
    let mut last_ctrl: Option<(u8, Pt)> = None; // for S/T reflection
    let mut cmd: u8 = 0;
    loop {
        sc.skip_sep();
        if sc.i >= sc.b.len() {
            break;
        }
        let c = sc.b[sc.i];
        if c.is_ascii_alphabetic() {
            cmd = c;
            sc.i += 1;
        } else if cmd == 0 {
            return Err("svg: path data must start with a command".into());
        } else if cmd == b'M' {
            cmd = b'L';
        } else if cmd == b'm' {
            cmd = b'l';
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { pen } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            b'Z' => {
                if cur.len() > 1 {
                    rings.push(std::mem::take(&mut cur));
                }
                cur.clear();
                pen = start;
                last_ctrl = None;
                // a number right after Z is not valid; stop repeating
                cmd = 0;
                continue;
            }
            b'M' => {
                let p = (base.0 + sc.number()?, base.1 + sc.number()?);
                if cur.len() > 1 {
                    rings.push(std::mem::take(&mut cur));
                }
                cur.clear();
                cur.push(p);
                pen = p;
                start = p;
                last_ctrl = None;
            }
            b'L' => {
                let p = (base.0 + sc.number()?, base.1 + sc.number()?);
                cur.push(p);
                pen = p;
                last_ctrl = None;
            }
            b'H' => {
                let x = sc.number()? + if rel { pen.0 } else { 0.0 };
                pen = (x, pen.1);
                cur.push(pen);
                last_ctrl = None;
            }
            b'V' => {
                let y = sc.number()? + if rel { pen.1 } else { 0.0 };
                pen = (pen.0, y);
                cur.push(pen);
                last_ctrl = None;
            }
            b'C' | b'S' => {
                let (c1, c2, p) = if cmd.eq_ignore_ascii_case(&b'C') {
                    let c1 = (base.0 + sc.number()?, base.1 + sc.number()?);
                    let c2 = (base.0 + sc.number()?, base.1 + sc.number()?);
                    (c1, c2, (base.0 + sc.number()?, base.1 + sc.number()?))
                } else {
                    let c1 = match last_ctrl {
                        Some((b'C', q)) => (2.0 * pen.0 - q.0, 2.0 * pen.1 - q.1),
                        _ => pen,
                    };
                    let c2 = (base.0 + sc.number()?, base.1 + sc.number()?);
                    (c1, c2, (base.0 + sc.number()?, base.1 + sc.number()?))
                };
                if cur.is_empty() {
                    cur.push(pen);
                }
                let dd = dist((pen.0 - 2.0 * c1.0 + c2.0, pen.1 - 2.0 * c1.1 + c2.1), (0.0, 0.0))
                    .max(dist((c1.0 - 2.0 * c2.0 + p.0, c1.1 - 2.0 * c2.1 + p.1), (0.0, 0.0)));
                let n = fl.curve(dd);
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    cur.push((
                        a * pen.0 + b * c1.0 + c * c2.0 + d * p.0,
                        a * pen.1 + b * c1.1 + c * c2.1 + d * p.1,
                    ));
                }
                last_ctrl = Some((b'C', c2));
                pen = p;
            }
            b'Q' | b'T' => {
                let (c1, p) = if cmd.eq_ignore_ascii_case(&b'Q') {
                    let c1 = (base.0 + sc.number()?, base.1 + sc.number()?);
                    (c1, (base.0 + sc.number()?, base.1 + sc.number()?))
                } else {
                    let c1 = match last_ctrl {
                        Some((b'Q', q)) => (2.0 * pen.0 - q.0, 2.0 * pen.1 - q.1),
                        _ => pen,
                    };
                    (c1, (base.0 + sc.number()?, base.1 + sc.number()?))
                };
                if cur.is_empty() {
                    cur.push(pen);
                }
                let dd = dist((pen.0 - 2.0 * c1.0 + p.0, pen.1 - 2.0 * c1.1 + p.1), (0.0, 0.0));
                let n = fl.curve(dd);
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let u = 1.0 - t;
                    cur.push((
                        u * u * pen.0 + 2.0 * u * t * c1.0 + t * t * p.0,
                        u * u * pen.1 + 2.0 * u * t * c1.1 + t * t * p.1,
                    ));
                }
                last_ctrl = Some((b'Q', c1));
                pen = p;
            }
            b'A' => {
                let rx = sc.number()?.abs();
                let ry = sc.number()?.abs();
                let phi = sc.number()?.to_radians();
                let large = sc.flag()?;
                let sweep = sc.flag()?;
                let p = (base.0 + sc.number()?, base.1 + sc.number()?);
                if cur.is_empty() {
                    cur.push(pen);
                }
                arc_points(&mut cur, pen, p, rx, ry, phi, large, sweep, fl);
                pen = p;
                last_ctrl = None;
            }
            _ => return Err(format!("svg: unsupported path command '{}'", cmd as char)),
        }
    }
    if cur.len() > 1 {
        rings.push(cur);
    }
    Ok(rings)
}

/// SVG endpoint arc -> points (spec F.6.5), appended without the start point.
#[expect(clippy::too_many_arguments, reason = "mirrors the SVG arc parameters")]
fn arc_points(out: &mut Vec<Pt>, p0: Pt, p1: Pt, mut rx: f64, mut ry: f64, phi: f64, large: bool, sweep: bool, fl: Flatten) {
    if rx < 1e-12 || ry < 1e-12 || dist(p0, p1) < 1e-12 {
        out.push(p1);
        return;
    }
    let (sp, cp) = phi.sin_cos();
    let dx = (p0.0 - p1.0) / 2.0;
    let dy = (p0.1 - p1.1) / 2.0;
    let x1 = cp * dx + sp * dy;
    let y1 = -sp * dx + cp * dy;
    let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut co = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
    if large == sweep {
        co = -co;
    }
    let cxp = co * rx * y1 / ry;
    let cyp = -co * ry * x1 / rx;
    let cx = cp * cxp - sp * cyp + (p0.0 + p1.0) / 2.0;
    let cy = sp * cxp + cp * cyp + (p0.1 + p1.1) / 2.0;
    let ang = |ux: f64, uy: f64, vx: f64, vy: f64| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let t1 = ang(1.0, 0.0, (x1 - cxp) / rx, (y1 - cyp) / ry);
    let mut dt = ang((x1 - cxp) / rx, (y1 - cyp) / ry, (-x1 - cxp) / rx, (-y1 - cyp) / ry);
    if !sweep && dt > 0.0 {
        dt -= std::f64::consts::TAU;
    } else if sweep && dt < 0.0 {
        dt += std::f64::consts::TAU;
    }
    let n = fl.arc(rx.max(ry), dt);
    for k in 1..=n {
        let t = t1 + dt * k as f64 / n as f64;
        let (st, ct) = t.sin_cos();
        out.push((cx + cp * rx * ct - sp * ry * st, cy + sp * rx * ct + cp * ry * st));
    }
}

fn area(r: &[Pt]) -> f64 {
    let n = r.len();
    (0..n).map(|i| r[i].0 * r[(i + 1) % n].1 - r[(i + 1) % n].0 * r[i].1).sum::<f64>() / 2.0
}

fn clean_ring(pts: Vec<Pt>) -> Option<Vec<Pt>> {
    let mut out: Vec<Pt> = Vec::with_capacity(pts.len());
    for p in pts {
        if !(p.0.is_finite() && p.1.is_finite()) {
            return None;
        }
        if out.last().is_none_or(|q| dist(*q, p) > 1e-9) {
            out.push(p);
        }
    }
    while out.len() > 1 && dist(out[0], out[out.len() - 1]) <= 1e-9 {
        out.pop();
    }
    (out.len() >= 3 && area(&out).abs() > 1e-12).then_some(out)
}

fn point_in(r: &[Pt], p: Pt) -> bool {
    let mut inside = false;
    let n = r.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = r[i];
        let (xj, yj) = r[j];
        if (yi > p.1) != (yj > p.1) && p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn bbox(r: &[Pt]) -> [f64; 4] {
    r.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
        [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]
    })
}

/// Options for [`outline_mesh`].
#[derive(Clone, Copy, Debug)]
pub struct OutlineOpts {
    pub z0: f64,
    pub z1: f64,
    /// Model units per SVG user unit (applied before `width`/`height` fitting).
    pub scale: f64,
    /// Fit the drawing to this width / height (model units); `scale` is ignored if set.
    pub width: Option<f64>,
    pub height: Option<f64>,
    /// Center the drawing's bounding box on the origin (else keep SVG coordinates, y flipped).
    pub center: bool,
    /// Curve flattening tolerance in model units.
    pub tol: f64,
}

/// Rings in model units (y up, scaled, optionally centered).
pub fn outline_rings(svg: &str, o: &OutlineOpts) -> Result<Vec<Vec<Pt>>, String> {
    let no_shapes = || "svg: no filled shapes found (path/polygon/rect/circle/ellipse)".to_string();
    let fit = |b: [f64; 4]| -> f64 {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        match (o.width, o.height) {
            (Some(tw), _) if w > 0.0 => tw / w,
            (None, Some(th)) if h > 0.0 => th / h,
            _ => o.scale,
        }
    };
    let bad_scale = |k: f64| !(k.is_finite() && k > 0.0);
    // The model-unit tolerance needs the scale, and a width/height fit needs the size. The size
    // pass ignores the tolerance but gives every curve a fixed number of segments, so its box
    // follows the curves (end points alone miss bulges and can even collapse a shape).
    let k0 = if o.width.is_some() || o.height.is_some() {
        let sizing = parse_svg_rings_min(svg, f64::INFINITY, 16)?;
        if sizing.is_empty() {
            return Err(no_shapes());
        }
        fit(bbox(&sizing.concat()))
    } else {
        o.scale
    };
    if bad_scale(k0) {
        return Err("svg: scale must be > 0".into());
    }
    let rings = parse_svg_rings(svg, o.tol / k0)?;
    if rings.is_empty() {
        return Err(no_shapes());
    }
    let b = bbox(&rings.concat());
    // fit the outline that is actually extruded
    let k = fit(b);
    if bad_scale(k) {
        return Err("svg: scale must be > 0".into());
    }
    let (cx, cy) = if o.center { ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0) } else { (0.0, 0.0) };
    Ok(rings
        .into_iter()
        .filter_map(|r| clean_ring(r.into_iter().map(|p| ((p.0 - cx) * k, -(p.1 - cy) * k)).collect()))
        .collect())
}

/// Which rings are solids and which holes belong to each solid.
///
/// Font glyphs and most editors wind holes opposite to their outline (SVG `nonzero` fill): when
/// both windings occur, the winding of the largest ring marks solids and the other marks holes,
/// which stays right where separate shapes overlap (Devanagari matras over the next letter).
/// The rings come from [`crate::polyfill::fill_union`] per shape (solids and holes wound
/// opposite ways), so when every ring winds the same way they are all solids.
fn classify(rings: &[Vec<Pt>]) -> Vec<(usize, Vec<usize>)> {
    let n = rings.len();
    let signed: Vec<f64> = rings.iter().map(|r| area(r)).collect();
    let areas: Vec<f64> = signed.iter().map(|a| a.abs()).collect();
    let boxes: Vec<[f64; 4]> = rings.iter().map(|r| bbox(r)).collect();
    let inside = |a: usize, b: usize| -> bool {
        if a == b || areas[a] >= areas[b] {
            return false;
        }
        let (ba, bb) = (boxes[a], boxes[b]);
        if ba[0] < bb[0] || ba[1] < bb[1] || ba[2] > bb[2] || ba[3] > bb[3] {
            return false;
        }
        let m = rings[a].len();
        [0, m / 3, (2 * m) / 3].iter().filter(|&&i| point_in(&rings[b], rings[a][i])).count() >= 2
    };
    let has_pos = signed.iter().any(|&a| a > 0.0);
    let has_neg = signed.iter().any(|&a| a < 0.0);
    let solid_of = |is_solid: &dyn Fn(usize) -> bool, is_hole: &dyn Fn(usize) -> bool| -> Vec<(usize, Vec<usize>)> {
        let mut out: Vec<(usize, Vec<usize>)> = (0..n).filter(|&i| is_solid(i)).map(|i| (i, Vec::new())).collect();
        let mut orphans = Vec::new();
        for h in (0..n).filter(|&i| is_hole(i)) {
            match (0..out.len())
                .filter(|&k| inside(h, out[k].0))
                .min_by(|&x, &y| areas[out[x].0].total_cmp(&areas[out[y].0]))
            {
                Some(k) => out[k].1.push(h),
                // not inside any solid: SVG fills a lone ring whichever way it winds
                None => orphans.push((h, Vec::new())),
            }
        }
        out.extend(orphans);
        out
    };
    if has_pos && has_neg {
        let big = (0..n).max_by(|&x, &y| areas[x].total_cmp(&areas[y])).unwrap_or(0);
        let s = signed[big].signum();
        solid_of(&|i| signed[i].signum() == s, &|i| signed[i].signum() != s)
    } else {
        // every ring winds the same way: after fill-rule normalisation (polyfill) these are all
        // solids, e.g. a star drawn on top of a disc as a separate shape (they are unioned)
        solid_of(&|_| true, &|_| false)
    }
}

/// Extrude rings (see [`classify`]); overlapping solids are boolean-unioned, separate ones appended.
pub fn extrude_nested(rings: &[Vec<Pt>], z0: f64, z1: f64, op_id: u32) -> Result<PolyMesh, String> {
    let mut out = PolyMesh::new();
    let mut placed: Vec<[f64; 4]> = Vec::new();
    for (a, hole_ids) in classify(rings) {
        let holes: Vec<Vec<Pt>> = hole_ids.iter().map(|&h| rings[h].clone()).collect();
        let solid = if holes.len() <= 32 {
            make_extrude_2d_with_known_holes(&rings[a], &holes, z0, z1, op_id)?
        } else {
            // many holes: extrude the outline, then cut the holes in batches
            let mut m = make_extrude_2d_with_holes(&rings[a], &[], z0, z1, op_id)?;
            let (lo, hi) = (z0.min(z1) - 1.0, z0.max(z1) + 1.0);
            for chunk in holes.chunks(32) {
                let mut cutter = PolyMesh::new();
                for h in chunk {
                    cutter.append_mesh(&make_extrude_2d_with_holes(h, &[], lo, hi, op_id)?);
                }
                m = boolean_op(&m, &cutter, BoolOp::Difference, None, op_id)?;
            }
            m
        };
        let ba = bbox(&rings[a]);
        let overlaps = placed.iter().any(|bb| ba[0] < bb[2] && bb[0] < ba[2] && ba[1] < bb[3] && bb[1] < ba[3]);
        if out.faces.is_empty() {
            out = solid;
        } else if overlaps {
            out = boolean_op(&out, &solid, BoolOp::Union, None, op_id)?;
        } else {
            out.append_mesh(&solid);
        }
        placed.push(ba);
    }
    if out.faces.is_empty() {
        return Err("svg: no solid outline to extrude".into());
    }
    Ok(out)
}

/// `outline()`: SVG text -> extruded watertight mesh.
pub fn outline_mesh(svg: &str, o: &OutlineOpts, op_id: u32) -> Result<PolyMesh, String> {
    let rings = outline_rings(svg, o)?;
    extrude_nested(&rings, o.z0, o.z1, op_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> OutlineOpts {
        OutlineOpts { z0: 0.0, z1: 1.0, scale: 1.0, width: None, height: None, center: false, tol: 0.01 }
    }

    #[test]
    fn evenodd_ring_with_a_separate_star() {
        // same-winding ring under fill-rule="evenodd", and a star drawn as its own shape in the hole
        let svg = r#"<svg><path fill-rule="evenodd" d="M0 0 H10 V10 H0 Z M2 2 H8 V8 H2 Z"/><polygon points="4,4 6,4 6,6 4,6"/></svg>"#;
        let m = outline_mesh(svg, &opts(), 0).unwrap();
        let v = m.signed_volume().abs();
        assert!((v - (100.0 - 36.0 + 4.0)).abs() < 1e-6, "vol {v}");
        // explicit nonzero: the inner square is not a hole
        let nz = r#"<svg><path fill-rule="nonzero" d="M0 0 H10 V10 H0 Z M2 2 H8 V8 H2 Z"/></svg>"#;
        assert!((outline_mesh(nz, &opts(), 0).unwrap().signed_volume().abs() - 100.0).abs() < 1e-6);
    }

    #[test]
    fn square_with_hole_and_island() {
        let svg = r#"<svg><path d="M0 0 H10 V10 H0 Z M2 2 h6 v6 h-6 z M4 4 h2 v2 h-2 z"/></svg>"#;
        let rings = outline_rings(svg, &opts()).unwrap();
        assert_eq!(rings.len(), 3);
        let m = outline_mesh(svg, &opts(), 0).unwrap();
        // 100 - 36 + 4 = 68 area, 1 thick
        let v = m.signed_volume().abs();
        assert!((v - 68.0).abs() < 1e-6, "vol {v}");
    }

    #[test]
    fn circle_arc_and_transform() {
        let svg = r#"<svg><g transform="translate(10,0) scale(2)"><circle cx="0" cy="0" r="5"/></g>
            <path d="M30 0 a5 5 0 1 0 10 0 a5 5 0 1 0 -10 0z"/></svg>"#;
        let m = outline_mesh(svg, &OutlineOpts { tol: 0.001, ..opts() }, 0).unwrap();
        let want = std::f64::consts::PI * (100.0 + 25.0);
        assert!((m.signed_volume().abs() - want).abs() / want < 1e-3, "vol {} want {want}", m.signed_volume().abs());
    }

    #[test]
    fn width_fit_and_flip() {
        let svg = r#"<svg><polygon points="0,0 20,0 0,10"/></svg>"#;
        let rings = outline_rings(svg, &OutlineOpts { width: Some(4.0), center: true, ..opts() }).unwrap();
        let b = bbox(&rings[0]);
        assert!(((b[2] - b[0]) - 4.0).abs() < 1e-9 && ((b[3] - b[1]) - 2.0).abs() < 1e-9);
        // SVG y down: the right-angle corner (0,0) is at the top after the flip
        assert!(rings[0].iter().any(|p| (p.0 + 2.0).abs() < 1e-9 && (p.1 - 1.0).abs() < 1e-9));
    }

    #[test]
    fn overlapping_shapes_and_winding_holes() {
        // two overlapping squares (same winding) + a hole wound the other way inside the first
        let svg = r#"<svg><path d="M0 0 H10 V10 H0 Z M5 5 H15 V15 H5 Z M2 2 V4 H4 V2 Z"/></svg>"#;
        let m = outline_mesh(svg, &opts(), 0).unwrap();
        // 100 + 100 - 25 overlap - 4 hole = 171
        let v = m.signed_volume().abs();
        assert!((v - 171.0).abs() < 1e-6, "vol {v}");
    }

    #[test]
    fn numbers_and_skips() {
        assert_eq!(parse_numbers("1.5.5-2e1,3").unwrap(), vec![1.5, 0.5, -20.0, 3.0]);
        let svg = r#"<svg><defs><rect width="5" height="5"/></defs><rect width="2" height="3" fill="none"/>
            <rect x="1" y="1" width="2" height="2" style="fill:#000"/></svg>"#;
        assert_eq!(outline_rings(svg, &opts()).unwrap().len(), 1);
    }
    fn size(rings: &[Vec<Pt>]) -> (f64, f64) {
        let b = bbox(&rings.concat());
        (b[2] - b[0], b[3] - b[1])
    }

    #[test]
    fn curve_only_path_is_filled() {
        // one cubic + the closing line: the end points alone are a degenerate 2-point ring
        let svg = r#"<svg><path d="M10 80 C 10 0, 90 0, 90 80 Z"/></svg>"#;
        let rings = outline_rings(svg, &opts()).unwrap();
        let (w, h) = size(&rings);
        assert!((w - 80.0).abs() < 1e-9 && (h - 60.0).abs() < 0.02, "{w} x {h}");
        // filled area is between the 80x60 box and its inscribed triangle
        let v = outline_mesh(svg, &opts(), 0).unwrap().signed_volume().abs();
        assert!(v > 3000.0 && v < 4800.0, "vol {v}");
        // the same with width/height fitting
        let r = outline_rings(svg, &OutlineOpts { width: Some(40.0), ..opts() }).unwrap();
        let (w, h) = size(&r);
        assert!((w - 40.0).abs() < 1e-9 && (h - 30.0).abs() < 0.02, "{w} x {h}");
    }

    #[test]
    fn two_arc_circle_with_and_without_scale() {
        let svg = r#"<svg><path d="M5 50 A45 45 0 0 1 95 50 A45 45 0 0 1 5 50 Z"/></svg>"#;
        for scale in [1.0, 0.5, 10.0] {
            let o = OutlineOpts { scale, ..opts() };
            let (w, h) = size(&outline_rings(svg, &o).unwrap());
            assert!((w - 90.0 * scale).abs() < 1e-6 * scale, "scale {scale}: {w}");
            assert!((h - 90.0 * scale).abs() < 0.02, "scale {scale}: {h}");
            let v = outline_mesh(svg, &o, 0).unwrap().signed_volume().abs();
            let want = std::f64::consts::PI * (45.0 * scale).powi(2);
            assert!((v - want).abs() / want < 2e-3, "scale {scale}: vol {v} want {want}");
        }
        let (w, h) = size(&outline_rings(svg, &OutlineOpts { width: Some(30.0), ..opts() }).unwrap());
        assert!((w - 30.0).abs() < 1e-9 && (h - 30.0).abs() < 0.02, "{w} x {h}");
    }

    #[test]
    fn ring_of_large_arcs_fits_width() {
        // each circle is one large arc ending 0.1 units from its start
        let svg = r#"<svg><path d="M50 5 A45 45 0 1 1 49.9 5 Z M50 25 A25 25 0 1 0 50.1 25 Z"/></svg>"#;
        let o = OutlineOpts { width: Some(40.0), center: true, ..opts() };
        let rings = outline_rings(svg, &o).unwrap();
        assert_eq!(rings.len(), 2);
        let (w, h) = size(&rings);
        assert!((w - 40.0).abs() < 1e-9 && (h - 40.0).abs() < 0.03, "{w} x {h}");
        let v = outline_mesh(svg, &o, 0).unwrap().signed_volume().abs();
        let k: f64 = 40.0 / 90.0;
        let want = std::f64::consts::PI * (45.0f64.powi(2) - 25.0f64.powi(2)) * k * k;
        assert!((v - want).abs() / want < 5e-3, "vol {v} want {want}");
    }

    #[test]
    fn height_fit_counts_the_curve_bulge() {
        // end points span y 60..80, the cubic bulges up to y 15: 65 units tall
        let svg = r#"<svg><path d="M10 80 L 10 60 C 10 0, 90 0, 90 60 L 90 80 Z"/></svg>"#;
        let (w, h) = size(&outline_rings(svg, &opts()).unwrap());
        assert!((w - 80.0).abs() < 1e-9 && (h - 65.0).abs() < 0.02, "{w} x {h}");
        let rings = outline_rings(svg, &OutlineOpts { height: Some(40.0), ..opts() }).unwrap();
        let (w, h) = size(&rings);
        assert!((h - 40.0).abs() < 1e-9, "height {h}");
        assert!((w - 80.0 * 40.0 / 65.0).abs() < 0.02, "width {w}");
    }

    #[test]
    fn fit_tolerance_is_in_model_units() {
        // a tiny drawing (r = 0.05 units) fitted up to 100 wide: the flattening must follow the
        // model-unit tol (0.01 of 50 radius -> many sides), not the SVG-unit size
        let svg = r#"<svg><circle cx="0" cy="0" r="0.05"/></svg>"#;
        let rings = outline_rings(svg, &OutlineOpts { width: Some(100.0), ..opts() }).unwrap();
        assert!(rings[0].len() > 64, "sides {}", rings[0].len());
        let (w, h) = size(&rings);
        assert!((w - 100.0).abs() < 1e-9 && (h - 100.0).abs() < 0.02, "{w} x {h}");
    }
}
