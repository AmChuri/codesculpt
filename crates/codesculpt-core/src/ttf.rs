//! Minimal TrueType reader for `text3d(..., font="file.ttf")`: glyph outlines (simple and
//! composite `glyf`), `cmap` formats 4 and 12, advance widths, `.ttc` collections (first font or
//! `index`). No shaping or kerning: scripts that need shaping (Devanagari, Arabic) go through an
//! SVG made by the OS text engine and `outline()`. CFF-flavoured `.otf` fonts are not supported.

use crate::mesh::PolyMesh;
use crate::svg_outline::extrude_nested;

type Pt = (f64, f64);
/// Advance width and raw contours (on/off-curve points) of one glyph.
type Glyph = (f64, Vec<Vec<(Pt, bool)>>);

struct Font<'a> {
    d: &'a [u8],
    tables: Vec<([u8; 4], usize, usize)>,
}

fn u16_at(d: &[u8], o: usize) -> Result<u16, String> {
    d.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]])).ok_or_else(|| "font: truncated".to_string())
}
fn i16_at(d: &[u8], o: usize) -> Result<i16, String> {
    u16_at(d, o).map(|v| v as i16)
}
fn u32_at(d: &[u8], o: usize) -> Result<u32, String> {
    d.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| "font: truncated".to_string())
}

impl<'a> Font<'a> {
    fn parse(d: &'a [u8], index: usize) -> Result<Font<'a>, String> {
        let mut off = 0usize;
        if d.get(0..4) == Some(b"ttcf") {
            let n = u32_at(d, 8)? as usize;
            if index >= n {
                return Err(format!("font: collection has {n} fonts, index {index} is out of range"));
            }
            off = u32_at(d, 12 + 4 * index)? as usize;
        }
        let tag = d.get(off..off + 4).ok_or("font: not a font file")?;
        if tag == b"OTTO" {
            return Err("font: CFF (.otf) outlines are not supported; use a TrueType .ttf, or make an SVG and use outline()".into());
        }
        if tag != [0, 1, 0, 0] && tag != b"true" {
            return Err("font: not a TrueType font".into());
        }
        let n = u16_at(d, off + 4)? as usize;
        let mut tables = Vec::with_capacity(n);
        for i in 0..n {
            let r = off + 12 + 16 * i;
            let t = d.get(r..r + 4).ok_or("font: truncated table directory")?;
            tables.push(([t[0], t[1], t[2], t[3]], u32_at(d, r + 8)? as usize, u32_at(d, r + 12)? as usize));
        }
        Ok(Font { d, tables })
    }
    fn table(&self, tag: &[u8; 4]) -> Result<usize, String> {
        self.tables
            .iter()
            .find(|t| &t.0 == tag)
            .map(|t| t.1)
            .ok_or_else(|| format!("font: missing '{}' table", String::from_utf8_lossy(tag)))
    }
    fn units_per_em(&self) -> Result<f64, String> {
        Ok(f64::from(u16_at(self.d, self.table(b"head")? + 18)?))
    }
    fn glyph_index(&self, ch: char) -> Result<u16, String> {
        let cmap = self.table(b"cmap")?;
        let n = u16_at(self.d, cmap + 2)? as usize;
        let mut best: Option<(u16, usize)> = None; // (format, offset)
        for i in 0..n {
            let r = cmap + 4 + 8 * i;
            let (pid, eid) = (u16_at(self.d, r)?, u16_at(self.d, r + 2)?);
            let so = cmap + u32_at(self.d, r + 4)? as usize;
            let fmt = u16_at(self.d, so)?;
            let unicode = pid == 0 || (pid == 3 && (eid == 1 || eid == 10));
            if unicode && (fmt == 12 || (fmt == 4 && best.is_none_or(|b| b.0 != 12))) {
                best = Some((fmt, so));
            }
        }
        let (fmt, so) = best.ok_or("font: no Unicode cmap")?;
        let c = ch as u32;
        if fmt == 12 {
            let ng = u32_at(self.d, so + 12)? as usize;
            for g in 0..ng {
                let r = so + 16 + 12 * g;
                let (s, e, gid) = (u32_at(self.d, r)?, u32_at(self.d, r + 4)?, u32_at(self.d, r + 8)?);
                if c >= s && c <= e {
                    return Ok((gid + c - s) as u16);
                }
            }
            return Ok(0);
        }
        if c > 0xFFFF {
            return Ok(0);
        }
        let seg2 = u16_at(self.d, so + 6)? as usize;
        let ends = so + 14;
        let starts = ends + seg2 + 2;
        let deltas = starts + seg2;
        let ranges = deltas + seg2;
        for k in 0..seg2 / 2 {
            let end = u32::from(u16_at(self.d, ends + 2 * k)?);
            if c > end {
                continue;
            }
            let start = u32::from(u16_at(self.d, starts + 2 * k)?);
            if c < start {
                return Ok(0);
            }
            let delta = u16_at(self.d, deltas + 2 * k)?;
            let ro = u16_at(self.d, ranges + 2 * k)? as usize;
            if ro == 0 {
                return Ok((c as u16).wrapping_add(delta));
            }
            let gi = u16_at(self.d, ranges + 2 * k + ro + 2 * (c - start) as usize)?;
            return Ok(if gi == 0 { 0 } else { gi.wrapping_add(delta) });
        }
        Ok(0)
    }
    fn advance(&self, g: u16) -> Result<f64, String> {
        let nh = u16_at(self.d, self.table(b"hhea")? + 34)? as usize;
        let hmtx = self.table(b"hmtx")?;
        let i = (g as usize).min(nh.saturating_sub(1));
        Ok(f64::from(u16_at(self.d, hmtx + 4 * i)?))
    }
    fn glyph_range(&self, g: u16) -> Result<Option<(usize, usize)>, String> {
        let long = i16_at(self.d, self.table(b"head")? + 50)? == 1;
        let loca = self.table(b"loca")?;
        let glyf = self.table(b"glyf")?;
        let (a, b) = if long {
            (u32_at(self.d, loca + 4 * g as usize)? as usize, u32_at(self.d, loca + 4 * g as usize + 4)? as usize)
        } else {
            (2 * u16_at(self.d, loca + 2 * g as usize)? as usize, 2 * u16_at(self.d, loca + 2 * g as usize + 2)? as usize)
        };
        Ok(if b > a { Some((glyf + a, glyf + b)) } else { None })
    }
    /// Contours of glyph `g` in font units: on/off-curve points, composites resolved.
    fn raw_contours(&self, g: u16, depth: usize) -> Result<Vec<Vec<(Pt, bool)>>, String> {
        if depth > 8 {
            return Err("font: composite glyph nesting too deep".into());
        }
        let Some((o, _)) = self.glyph_range(g)? else { return Ok(Vec::new()) };
        let nc = i16_at(self.d, o)?;
        let d = self.d;
        if nc < 0 {
            // composite
            let mut out = Vec::new();
            let mut p = o + 10;
            loop {
                let flags = u16_at(d, p)?;
                let gi = u16_at(d, p + 2)?;
                p += 4;
                let (dx, dy) = if flags & 1 != 0 {
                    let v = (f64::from(i16_at(d, p)?), f64::from(i16_at(d, p + 2)?));
                    p += 4;
                    v
                } else {
                    let v = (f64::from(d[p] as i8), f64::from(d[p + 1] as i8));
                    p += 2;
                    v
                };
                let f2 = |o: usize| -> Result<f64, String> { Ok(f64::from(i16_at(d, o)?) / 16384.0) };
                let (mut a, mut b, mut c, mut dd) = (1.0, 0.0, 0.0, 1.0);
                if flags & 0x8 != 0 {
                    a = f2(p)?;
                    dd = a;
                    p += 2;
                } else if flags & 0x40 != 0 {
                    a = f2(p)?;
                    dd = f2(p + 2)?;
                    p += 4;
                } else if flags & 0x80 != 0 {
                    a = f2(p)?;
                    b = f2(p + 2)?;
                    c = f2(p + 4)?;
                    dd = f2(p + 6)?;
                    p += 8;
                }
                for ring in self.raw_contours(gi, depth + 1)? {
                    out.push(ring.into_iter().map(|((x, y), on)| ((a * x + c * y + dx, b * x + dd * y + dy), on)).collect());
                }
                if flags & 0x20 == 0 {
                    break;
                }
            }
            return Ok(out);
        }
        let nc = nc as usize;
        let mut ends = Vec::with_capacity(nc);
        for i in 0..nc {
            ends.push(u16_at(d, o + 10 + 2 * i)? as usize);
        }
        let npts = ends.last().map_or(0, |e| e + 1);
        let ilen = u16_at(d, o + 10 + 2 * nc)? as usize;
        let mut p = o + 12 + 2 * nc + ilen;
        let mut flags = Vec::with_capacity(npts);
        while flags.len() < npts {
            let f = *d.get(p).ok_or("font: truncated glyph")?;
            p += 1;
            flags.push(f);
            if f & 8 != 0 {
                let r = *d.get(p).ok_or("font: truncated glyph")?;
                p += 1;
                for _ in 0..r {
                    flags.push(f);
                }
            }
        }
        let mut read = |short: u8, same: u8| -> Result<Vec<f64>, String> {
            let mut v = Vec::with_capacity(npts);
            let mut cur = 0i32;
            for &f in flags.iter().take(npts) {
                if f & short != 0 {
                    let b = i32::from(*d.get(p).ok_or("font: truncated glyph")?);
                    p += 1;
                    cur += if f & same != 0 { b } else { -b };
                } else if f & same == 0 {
                    cur += i32::from(i16_at(d, p)?);
                    p += 2;
                }
                v.push(f64::from(cur));
            }
            Ok(v)
        };
        let xs = read(0x02, 0x10)?;
        let ys = read(0x04, 0x20)?;
        let mut out = Vec::with_capacity(nc);
        let mut s = 0usize;
        for &e in &ends {
            let pts: Vec<(Pt, bool)> = (s..=e).map(|i| ((xs[i], ys[i]), flags[i] & 1 != 0)).collect();
            s = e + 1;
            if pts.len() >= 2 {
                out.push(pts);
            }
        }
        Ok(out)
    }
}

/// Glyph source for [`text_rings_from`]: a TrueType file or the packed built-in font.
trait Glyphs {
    fn upm(&self) -> Result<f64, String>;
    /// Advance and raw contours; `None` when the font has no glyph for `ch`.
    fn glyph(&self, ch: char) -> Result<Option<Glyph>, String>;
}

impl Glyphs for Font<'_> {
    fn upm(&self) -> Result<f64, String> {
        self.units_per_em()
    }
    fn glyph(&self, ch: char) -> Result<Option<Glyph>, String> {
        let g = self.glyph_index(ch)?;
        if g == 0 && !ch.is_whitespace() {
            return Ok(None);
        }
        Ok(Some((self.advance(g)?, self.raw_contours(g, 0)?)))
    }
}

/// Packed outline font: `CSF1`, u16 units-per-em, u16 glyph count, then per glyph u32 code
/// point, u16 advance, u16 contour count, per contour u16 point count and per point i16 x,
/// i16 y, u8 on-curve (all big-endian).
struct Packed {
    upm: f64,
    glyphs: std::collections::HashMap<char, Glyph>,
}

impl Packed {
    fn parse(d: &[u8]) -> Result<Packed, String> {
        if d.get(0..4) != Some(b"CSF1") {
            return Err("font: not a packed font".into());
        }
        let upm = f64::from(u16_at(d, 4)?);
        let n = u16_at(d, 6)? as usize;
        let mut p = 8;
        let mut glyphs = std::collections::HashMap::with_capacity(n);
        for _ in 0..n {
            let cp = u32_at(d, p)?;
            let adv = f64::from(u16_at(d, p + 4)?);
            let nc = u16_at(d, p + 6)? as usize;
            p += 8;
            let mut cs = Vec::with_capacity(nc);
            for _ in 0..nc {
                let np = u16_at(d, p)? as usize;
                p += 2;
                let mut c = Vec::with_capacity(np);
                for _ in 0..np {
                    let on = *d.get(p + 4).ok_or("font: truncated")? != 0;
                    c.push(((f64::from(i16_at(d, p)?), f64::from(i16_at(d, p + 2)?)), on));
                    p += 5;
                }
                cs.push(c);
            }
            if let Some(ch) = char::from_u32(cp) {
                glyphs.insert(ch, (adv, cs));
            }
        }
        Ok(Packed { upm, glyphs })
    }
}

impl Glyphs for Packed {
    fn upm(&self) -> Result<f64, String> {
        Ok(self.upm)
    }
    fn glyph(&self, ch: char) -> Result<Option<Glyph>, String> {
        Ok(self.glyphs.get(&ch).cloned())
    }
}

/// Pack the glyphs of `chars` from a TrueType font into the built-in format (see [`Packed`]).
pub fn pack_font(font_bytes: &[u8], chars: impl IntoIterator<Item = char>) -> Result<Vec<u8>, String> {
    let f = Font::parse(font_bytes, 0)?;
    let mut body = Vec::new();
    let mut n = 0u16;
    for ch in chars {
        let Some((adv, cs)) = f.glyph(ch)? else { continue };
        body.extend((ch as u32).to_be_bytes());
        body.extend((adv as u16).to_be_bytes());
        body.extend((cs.len() as u16).to_be_bytes());
        for c in &cs {
            body.extend((c.len() as u16).to_be_bytes());
            for &((x, y), on) in c {
                body.extend((x.round() as i16).to_be_bytes());
                body.extend((y.round() as i16).to_be_bytes());
                body.push(u8::from(on));
            }
        }
        n += 1;
    }
    let mut out = b"CSF1".to_vec();
    out.extend((f.units_per_em()? as u16).to_be_bytes());
    out.extend(n.to_be_bytes());
    out.extend(body);
    Ok(out)
}

/// Built-in font for `text3d` without `font=`: Nunito Bold (SIL Open Font License 1.1, see
/// `fonts/OFL.txt`), Latin letters, digits and common symbols.
static BUILTIN: &[u8] = include_bytes!("../fonts/nunito-bold.csf");

/// TrueType contour (on/off-curve points, implied midpoints) to a polyline.
fn flatten_quad(pts: &[(Pt, bool)], tol: f64) -> Vec<Pt> {
    let n = pts.len();
    // start at an on-curve point (or the midpoint of the first two off-curve points)
    let start_i = pts.iter().position(|p| p.1);
    let mid = |a: Pt, b: Pt| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let (start, first) = match start_i {
        Some(i) => (pts[i].0, i),
        None => (mid(pts[0].0, pts[1].0), 0),
    };
    let mut out = vec![start];
    let mut cur = start;
    let mut ctrl: Option<Pt> = None;
    let order: Vec<usize> = (1..=n).map(|k| (first + k) % n).collect();
    let emit = |c: Pt, to: Pt, out: &mut Vec<Pt>, from: Pt| {
        let dd = ((from.0 - 2.0 * c.0 + to.0).powi(2) + (from.1 - 2.0 * c.1 + to.1).powi(2)).sqrt();
        let steps = ((dd / (4.0 * tol)).sqrt().ceil() as usize).clamp(1, 64);
        for k in 1..=steps {
            let t = k as f64 / steps as f64;
            let u = 1.0 - t;
            out.push((u * u * from.0 + 2.0 * u * t * c.0 + t * t * to.0, u * u * from.1 + 2.0 * u * t * c.1 + t * t * to.1));
        }
    };
    for (k, &i) in order.iter().enumerate() {
        let (p, on) = pts[i];
        let is_last = k == n - 1;
        match (on, ctrl) {
            (true, None) => {
                if !is_last || start_i.is_none() {
                    out.push(p);
                }
                cur = p;
            }
            (true, Some(c)) => {
                emit(c, p, &mut out, cur);
                cur = p;
                ctrl = None;
            }
            (false, None) => ctrl = Some(p),
            (false, Some(c)) => {
                let m = mid(c, p);
                emit(c, m, &mut out, cur);
                cur = m;
                ctrl = Some(p);
            }
        }
    }
    if let Some(c) = ctrl {
        emit(c, start, &mut out, cur);
    }
    while out.len() > 1 && (out[0].0 - out[out.len() - 1].0).hypot(out[0].1 - out[out.len() - 1].1) < 1e-9 {
        out.pop();
    }
    out
}

/// Text outline rings in model units: capital-H height = `height`, lines split on '\n',
/// centred on the origin (y up).
pub fn text_rings(font_bytes: &[u8], index: usize, text: &str, height: f64, tol: f64) -> Result<Vec<Vec<Pt>>, String> {
    text_rings_from(&Font::parse(font_bytes, index)?, text, height, tol)
}

fn text_rings_from(f: &dyn Glyphs, text: &str, height: f64, tol: f64) -> Result<Vec<Vec<Pt>>, String> {
    let upm = f.upm()?;
    // scale so the capital H is `height` tall (fallback 0.7 em)
    let cap = f
        .glyph('H')
        .ok()
        .flatten()
        .and_then(|(_, rs)| {
            let ys: Vec<f64> = rs.iter().flatten().map(|p| p.0 .1).collect();
            let (lo, hi) = ys.iter().fold((f64::MAX, f64::MIN), |a, &y| (a.0.min(y), a.1.max(y)));
            (hi > lo).then_some(hi - lo)
        })
        .unwrap_or(0.7 * upm);
    let k = height / cap;
    let tol_f = tol / k;
    let mut rings: Vec<Vec<Pt>> = Vec::new();
    let line_h = 1.25 * upm;
    for (li, line) in text.split('\n').enumerate() {
        let mut x = 0.0;
        let y0 = -(li as f64) * line_h;
        let mut line_rings = Vec::new();
        for ch in line.chars() {
            let Some((adv, raw)) = f.glyph(ch)? else {
                return Err(format!("font has no glyph for '{ch}' (U+{:04X})", ch as u32));
            };
            // overlapping strokes (fonts exported from variable sources) -> simple rings
            let flat: Vec<Vec<Pt>> = raw.iter().map(|c| flatten_quad(c, tol_f)).collect();
            for r in crate::polyfill::nonzero_union(&flat) {
                line_rings.push(r.into_iter().map(|(px, py)| (px + x, py + y0)).collect::<Vec<Pt>>());
            }
            x += adv;
        }
        // centre each line horizontally
        for r in line_rings {
            rings.push(r.into_iter().map(|(px, py)| ((px - x / 2.0) * k, py * k)).collect());
        }
    }
    if rings.is_empty() {
        return Err("text3d: nothing to draw".into());
    }
    // centre vertically on the block
    let (lo, hi) = rings.iter().flatten().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
    let cy = (lo + hi) / 2.0;
    Ok(rings.into_iter().map(|r| r.into_iter().map(|(x, y)| (x, y - cy)).collect()).collect())
}

/// Text outline rings in the built-in font (see [`text_rings`]).
pub fn builtin_text_rings(text: &str, height: f64, tol: f64) -> Result<Vec<Vec<Pt>>, String> {
    text_rings_from(&Packed::parse(BUILTIN)?, text, height, tol).map_err(|e| {
        if e.starts_with("font has no glyph") {
            format!("{e}: the built-in font covers Latin text; pass font=\"file.ttf\", or for Devanagari etc. make an SVG and use outline()")
        } else {
            e
        }
    })
}

/// `text3d(text, height=, depth=)` with the built-in outline font: one watertight solid, z 0..depth.
pub fn builtin_text_mesh(text: &str, height: f64, depth: f64, tol: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(height > 0.0 && depth > 0.0) {
        return Err("text3d: height and depth must be > 0".into());
    }
    let rings = builtin_text_rings(text, height, tol)?;
    let mut m = extrude_nested(&rings, 0.0, depth, op_id)?;
    m.tag_all_faces("text");
    Ok(m)
}

/// `text3d(text, height=, depth=, font=)` with a TrueType font: one watertight solid, z 0..depth.
pub fn text_mesh(font_bytes: &[u8], index: usize, text: &str, height: f64, depth: f64, tol: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(height > 0.0 && depth > 0.0) {
        return Err("text3d: height and depth must be > 0".into());
    }
    let rings = text_rings(font_bytes, index, text, height, tol)?;
    let mut m = extrude_nested(&rings, 0.0, depth, op_id)?;
    // separate letters are expected shells, not floating parts
    m.tag_all_faces("text");
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rebuild `fonts/nunito-bold.csf`:
    /// `CODESCULPT_PACK_FONT=/path/Nunito-Bold.ttf cargo test -p codesculpt-core pack_builtin -- --ignored`
    #[test]
    #[ignore]
    fn pack_builtin() {
        let src = std::env::var("CODESCULPT_PACK_FONT").expect("CODESCULPT_PACK_FONT=font.ttf");
        let chars = (' '..='~').chain('\u{a0}'..='\u{ff}').chain("–—‘’“”•…€₹™←→↑↓✓★♥".chars());
        let b = pack_font(&std::fs::read(src).unwrap(), chars).unwrap();
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/nunito-bold.csf"), b).unwrap();
    }

    #[test]
    fn builtin_font_text() {
        let m = builtin_text_mesh("Hello 8B, é ₹?", 10.0, 2.0, 0.02, 1).unwrap();
        let inv = crate::MeshInvariants::compute(&m);
        assert!(inv.watertight && inv.non_manifold_edges == 0 && !crate::boolean::has_self_intersections(&m), "{inv:?}");
        assert!(inv.genus >= 3, "holes in B, 8, O: g={}", inv.genus);
        let h = builtin_text_mesh("H", 10.0, 1.0, 0.02, 1).unwrap();
        assert!((crate::MeshInvariants::compute(&h).size[1] - 10.0).abs() < 0.05);
        assert!(builtin_text_mesh("नमस्ते", 10.0, 1.0, 0.02, 1).unwrap_err().contains("outline()"));
    }

    #[test]
    fn flatten_handles_implied_points() {
        // a square with all-off-curve corners becomes a closed rounded loop
        let pts = vec![((0.0, 0.0), false), ((10.0, 0.0), false), ((10.0, 10.0), false), ((0.0, 10.0), false)];
        let r = flatten_quad(&pts, 0.1);
        assert!(r.len() > 8);
        let on = vec![((0.0, 0.0), true), ((10.0, 0.0), true), ((10.0, 10.0), true), ((0.0, 10.0), true)];
        assert_eq!(flatten_quad(&on, 0.1).len(), 4);
    }

    #[test]
    fn system_font_text_if_available() {
        for p in ["/System/Library/Fonts/Supplemental/Arial.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"] {
            if let Ok(b) = std::fs::read(p) {
                // capitals and digits only: lowercase ascenders (l, h) rise above H in some fonts (DejaVu)
                let m = text_mesh(&b, 0, "HEB 8O", 10.0, 2.0, 0.02, 1).unwrap();
                let inv = crate::MeshInvariants::compute(&m);
                assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
                assert!((inv.size[1] - 10.0).abs() < 0.6, "height {}", inv.size[1]); // H = 10, no descenders here
                assert!(inv.genus >= 3, "holes in B, 8, O: g={}", inv.genus);
                return;
            }
        }
    }
}
