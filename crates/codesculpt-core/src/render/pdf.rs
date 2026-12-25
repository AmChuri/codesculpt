//! The engineering blueprint as a one-page vector PDF (A4 landscape): the drawing that
//! `render_blueprint_svg_string_with_unit` makes, redrawn with PDF path and text operators.
//!
//! Only what the blueprint SVG uses is read: `<g>` groups (their stroke, fill, width, dash and
//! font settings are inherited), `<line>` (with the arrow markers), `<rect>` and `<text>`. Text is
//! set in the built-in Courier faces (a monospace font, as in the SVG), so anchors are exact and
//! nothing is embedded. Output is deterministic: no dates or IDs.

/// A4 landscape in points.
const PAGE_W: f64 = 842.0;
const PAGE_H: f64 = 595.0;
const MARGIN: f64 = 18.0;
/// The blueprint SVG's view box.
const SVG_W: f64 = 1200.0;
const SVG_H: f64 = 900.0;

#[derive(Clone)]
struct Style {
    stroke: Option<[f64; 3]>,
    stroke_width: f64,
    stroke_opacity: f64,
    fill: Option<[f64; 3]>,
    dash: Option<(f64, f64)>,
    font_size: f64,
    bold: bool,
    anchor: Anchor,
}

#[derive(Clone, Copy, PartialEq)]
enum Anchor {
    Start,
    Middle,
    End,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            stroke: None,
            stroke_width: 1.0,
            stroke_opacity: 1.0,
            fill: Some([0.0, 0.0, 0.0]),
            dash: None,
            font_size: 16.0,
            bold: false,
            anchor: Anchor::Start,
        }
    }
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let at = from + i;
        let before_ok = at > 0 && tag.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = &tag[at + name.len()..];
        if before_ok {
            if let Some(v) = rest.strip_prefix("=\"") {
                return v.find('"').map(|end| &v[..end]);
            }
        }
        from = at + name.len();
    }
    None
}

fn num(tag: &str, name: &str) -> Option<f64> {
    attr(tag, name)?.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn color(v: &str) -> Option<Option<[f64; 3]>> {
    let v = v.trim();
    if v == "none" {
        return Some(None);
    }
    let hex = v.strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok().map(|b| f64::from(b) / 255.0);
    match hex.len() {
        6 => Some(Some([byte(0)?, byte(2)?, byte(4)?])),
        3 => {
            let nib = |i: usize| u8::from_str_radix(hex.get(i..i + 1)?, 16).ok().map(|b| f64::from(b * 17) / 255.0);
            Some(Some([nib(0)?, nib(1)?, nib(2)?]))
        }
        _ => None,
    }
}

/// `tag`'s own presentation attributes over the inherited `base`.
fn styled(base: &Style, tag: &str) -> Style {
    let mut s = base.clone();
    if let Some(c) = attr(tag, "stroke").and_then(color) {
        s.stroke = c;
    }
    if let Some(c) = attr(tag, "fill").and_then(color) {
        s.fill = c;
    }
    if let Some(w) = num(tag, "stroke-width") {
        s.stroke_width = w;
    }
    if let Some(o) = num(tag, "stroke-opacity") {
        s.stroke_opacity = o.clamp(0.0, 1.0);
    }
    if let Some(d) = attr(tag, "stroke-dasharray") {
        let parts: Vec<f64> = d.split([',', ' ']).filter_map(|p| p.trim().parse().ok()).collect();
        s.dash = match parts.as_slice() {
            [a] => Some((*a, *a)),
            [a, b, ..] => Some((*a, *b)),
            _ => None,
        };
    }
    if let Some(fs) = num(tag, "font-size") {
        s.font_size = fs;
    }
    if let Some(w) = attr(tag, "font-weight") {
        s.bold = w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600);
    }
    match attr(tag, "text-anchor") {
        Some("middle") => s.anchor = Anchor::Middle,
        Some("end") => s.anchor = Anchor::End,
        Some("start") => s.anchor = Anchor::Start,
        _ => {}
    }
    s
}

/// The colour drawn at `opacity` over the white page (PDF opacity would need a graphics state).
fn over_white(c: [f64; 3], opacity: f64) -> [f64; 3] {
    c.map(|v| v * opacity + (1.0 - opacity))
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// A PDF string literal in WinAnsi (Latin-1) encoding: characters past it read as `?`.
fn pdf_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('(');
    for c in text.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            '\u{a0}'..='\u{ff}' => out.push_str(&format!("\\{:03o}", c as u32)),
            _ => out.push('?'),
        }
    }
    out.push(')');
    out
}

struct Page {
    ops: String,
    scale: f64,
    ox: f64,
    oy: f64,
}

impl Page {
    fn x(&self, x: f64) -> f64 {
        self.ox + x * self.scale
    }
    fn y(&self, y: f64) -> f64 {
        PAGE_H - (self.oy + y * self.scale)
    }
    fn push(&mut self, s: &str) {
        self.ops.push_str(s);
        self.ops.push('\n');
    }
    fn stroke_setup(&mut self, s: &Style, c: [f64; 3]) {
        let [r, g, b] = over_white(c, s.stroke_opacity);
        let dash = match s.dash {
            Some((on, off)) => format!("[{:.2} {:.2}] 0 d", on * self.scale, off * self.scale),
            None => "[] 0 d".into(),
        };
        let w = (s.stroke_width * self.scale).max(0.1);
        self.push(&format!("{dash} {r:.3} {g:.3} {b:.3} RG {w:.2} w"));
    }
    fn arrow(&mut self, tip: (f64, f64), from: (f64, f64), s: &Style) {
        // the SVG marker: 6 stroke widths long, centred on the line end, 0.8 of that wide
        let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
        let len = dx.hypot(dy);
        if len < 1e-9 {
            return;
        }
        let (ux, uy) = (dx / len, dy / len);
        let size = 6.0 * s.stroke_width;
        let (hx, hy) = (tip.0 + ux * size * 0.5, tip.1 + uy * size * 0.5);
        let (bx, by) = (tip.0 - ux * size * 0.5, tip.1 - uy * size * 0.5);
        let half = 0.4 * size;
        let (px, py) = (-uy * half, ux * half);
        let [r, g, b] = s.fill.or(s.stroke).unwrap_or([0.0; 3]);
        self.push(&format!(
            "{r:.3} {g:.3} {b:.3} rg {:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l h f",
            self.x(hx),
            self.y(hy),
            self.x(bx + px),
            self.y(by + py),
            self.x(bx - px),
            self.y(by - py)
        ));
    }
}

/// Convert a blueprint SVG (as made by the blueprint renderer) into PDF page content.
fn page_ops(svg: &str) -> String {
    let scale = ((PAGE_W - 2.0 * MARGIN) / SVG_W).min((PAGE_H - 2.0 * MARGIN) / SVG_H);
    let mut page = Page { ops: String::with_capacity(svg.len()), scale, ox: 0.5 * (PAGE_W - SVG_W * scale), oy: 0.5 * (PAGE_H - SVG_H * scale) };
    page.push("1 J 1 j");
    let mut stack = vec![Style::default()];
    let mut pos = 0usize;
    while let Some(lt) = svg[pos..].find('<') {
        let start = pos + lt;
        let Some(gt) = svg[start..].find('>') else { break };
        let tag = &svg[start..=start + gt];
        pos = start + gt + 1;
        let cur = stack.last().cloned().unwrap_or_default();
        if tag.starts_with("<defs") {
            // marker definitions: the arrows are drawn directly
            match svg[pos..].find("</defs>") {
                Some(end) => pos += end + "</defs>".len(),
                None => break,
            }
        } else if tag.starts_with("</g") {
            if stack.len() > 1 {
                stack.pop();
            }
        } else if tag.starts_with("<g") {
            let s = styled(&cur, tag);
            if !tag.ends_with("/>") {
                stack.push(s);
            }
        } else if tag.starts_with("<line") {
            let s = styled(&cur, tag);
            let (Some(x1), Some(y1), Some(x2), Some(y2)) = (num(tag, "x1"), num(tag, "y1"), num(tag, "x2"), num(tag, "y2")) else { continue };
            if let Some(c) = s.stroke {
                page.stroke_setup(&s, c);
                let line = format!("{:.2} {:.2} m {:.2} {:.2} l S", page.x(x1), page.y(y1), page.x(x2), page.y(y2));
                page.push(&line);
            }
            if attr(tag, "marker-end").is_some() {
                page.arrow((x2, y2), (x1, y1), &s);
            }
            if attr(tag, "marker-start").is_some() {
                page.arrow((x1, y1), (x2, y2), &s);
            }
        } else if tag.starts_with("<rect") {
            let s = styled(&cur, tag);
            let (x, y) = (num(tag, "x").unwrap_or(0.0), num(tag, "y").unwrap_or(0.0));
            let (Some(w), Some(h)) = (num(tag, "width"), num(tag, "height")) else { continue };
            let (rx, ry, rw, rh) = (page.x(x), page.y(y + h), w * scale, h * scale);
            if let Some([r, g, b]) = s.fill {
                page.push(&format!("{r:.3} {g:.3} {b:.3} rg {rx:.2} {ry:.2} {rw:.2} {rh:.2} re f"));
            }
            if let Some(c) = s.stroke {
                page.stroke_setup(&s, c);
                page.push(&format!("{rx:.2} {ry:.2} {rw:.2} {rh:.2} re S"));
            }
        } else if tag.starts_with("<text") {
            let s = styled(&cur, tag);
            let Some(end) = svg[pos..].find("</text>") else { break };
            let body = unescape(svg[pos..pos + end].trim());
            pos += end + "</text>".len();
            let (Some(x), Some(y)) = (num(tag, "x"), num(tag, "y")) else { continue };
            if body.is_empty() {
                continue;
            }
            let size = s.font_size * scale;
            // Courier advances 0.6 em per character
            let width = 0.6 * size * body.chars().count() as f64;
            let shift = match s.anchor {
                Anchor::Start => 0.0,
                Anchor::Middle => -0.5 * width,
                Anchor::End => -width,
            };
            let [r, g, b] = s.fill.unwrap_or([0.0; 3]);
            let font = if s.bold { "/F2" } else { "/F1" };
            page.push(&format!(
                "BT {r:.3} {g:.3} {b:.3} rg {font} {size:.2} Tf {:.2} {:.2} Td {} Tj ET",
                page.x(x) + shift,
                page.y(y),
                pdf_string(&body)
            ));
        }
    }
    page.ops
}

/// zlib stream (RFC 1950) of `data`, for a `/FlateDecode` PDF stream.
fn zlib(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    out.extend_from_slice(&crate::deflate::deflate_raw(data));
    out.extend_from_slice(&super::checksum::adler32(1, data).to_be_bytes());
    out
}

/// A one-page A4 landscape PDF 1.4 of a blueprint SVG.
pub(crate) fn blueprint_svg_to_pdf(svg: &str, title: &str) -> Vec<u8> {
    let content = zlib(page_ops(svg).as_bytes());
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /Font << /F1 4 0 R /F2 5 0 R >> >> /Contents 6 0 R >>"
        )
        .into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier-Bold /Encoding /WinAnsiEncoding >>".to_vec(),
        {
            let mut o = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", content.len()).into_bytes();
            o.extend_from_slice(&content);
            o.extend_from_slice(b"\nendstream");
            o
        },
        format!("<< /Title {} /Producer (CodeSculpt) >>", pdf_string(title)).into_bytes(),
    ];
    let mut pdf = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for off in offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {} /Root 1 0 R /Info {} 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1, objects.len()).as_bytes(),
    );
    pdf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_inherit_and_arrows_are_drawn() {
        let svg = r##"<svg><rect width="1200" height="900" fill="#ffffff"/>
<defs><marker id="arr"><path d="M 0 1 L 10 5 L 0 9 z" fill="#2563eb"/></marker></defs>
<g stroke="#2563eb" stroke-width="1.1" fill="#2563eb" font-size="12">
<line x1="10" y1="10" x2="110" y2="10" marker-start="url(#arr)" marker-end="url(#arr)"/>
<text x="60" y="30" text-anchor="middle" stroke="none">40.000 mm &amp; (x)</text>
</g>
<text x="5" y="5" font-weight="700" fill="#0f172a">PART: caf&#233;</text>
</svg>"##;
        let ops = page_ops(svg);
        assert_eq!(ops.matches(" l S").count(), 1, "{ops}");
        assert_eq!(ops.matches(" h f").count(), 2, "two arrow heads: {ops}");
        assert!(ops.contains("0.145 0.388 0.922 RG"), "the group's stroke colour: {ops}");
        assert!(ops.contains("(40.000 mm & \\(x\\)) Tj"), "{ops}");
        assert!(ops.contains("/F2 "), "bold title: {ops}");
        let pdf = blueprint_svg_to_pdf(svg, "t");
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
        // the same drawing gives the same bytes
        assert_eq!(pdf, blueprint_svg_to_pdf(svg, "t"));
    }

    #[test]
    fn xref_offsets_point_at_their_objects() {
        let pdf = blueprint_svg_to_pdf("<svg></svg>", "x");
        let find = |needle: &[u8]| pdf.windows(needle.len()).rposition(|w| w == needle).unwrap();
        let tail = String::from_utf8(pdf[find(b"startxref\n")..].to_vec()).unwrap();
        let xref_at: usize = tail.lines().nth(1).unwrap().parse().unwrap();
        assert!(pdf[xref_at..].starts_with(b"xref\n0 8\n"));
        let table = String::from_utf8(pdf[xref_at..].to_vec()).unwrap();
        for (i, line) in table.lines().skip(3).take(7).enumerate() {
            let off: usize = line[..10].parse().unwrap();
            assert!(pdf[off..].starts_with(format!("{} 0 obj", i + 1).as_bytes()), "object {}", i + 1);
        }
    }
}
