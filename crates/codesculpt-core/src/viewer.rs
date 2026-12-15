//! Self-contained HTML viewer: one file, no network, a small hand-written WebGL2 viewer with the
//! model(s) embedded as base64 GLB. Orbit/pan/zoom, part list with show/hide and colour pickers,
//! explode, standard views, feature edges, grid, light/dark theme (the CodeSculpt brand tokens of
//! `assets/brand/tokens.css`), screenshot, check badges, and drag-and-drop of any `.glb`/`.stl`
//! into the page. Several models make a gallery.

use crate::{MeshInvariants, Unit};

const TEMPLATE: &str = include_str!("viewer/template.html");

/// A short check shown as a badge under the model name: `ok` = `Some(true)` green,
/// `Some(false)` red, `None` plain information.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewerBadge {
    pub text: String,
    pub ok: Option<bool>,
}

/// One model in the viewer: a GLB (glTF is in metres) plus the unit to show sizes in.
pub struct ViewerModel<'a> {
    pub name: &'a str,
    pub glb: &'a [u8],
    /// Unit label for the size readout, e.g. "mm".
    pub unit: &'a str,
    /// Metres per display unit (mm = 0.001).
    pub meters_per_unit: f64,
    /// Checks shown under the title (see [`solid_badges`]); empty when nothing was measured.
    pub badges: Vec<ViewerBadge>,
}

/// Badges for the solids of one model: `watertight` when every part is closed, consistently
/// wound and manifold (else `N open parts`), plus the total volume (cm³ for mm models).
pub fn solid_badges(parts: &[&MeshInvariants], unit: Unit) -> Vec<ViewerBadge> {
    if parts.is_empty() {
        return Vec::new();
    }
    let open = parts
        .iter()
        .filter(|i| !(i.watertight && i.consistent_winding && i.non_manifold_edges == 0))
        .count();
    let wt = if open == 0 {
        ViewerBadge { text: "watertight".into(), ok: Some(true) }
    } else {
        ViewerBadge { text: format!("{open} open part{}", if open == 1 { "" } else { "s" }), ok: Some(false) }
    };
    let vol: f64 = parts.iter().map(|i| i.volume.abs()).sum();
    let text = if unit == Unit::Millimeter {
        format!("{} cm³", sig3(vol / 1000.0))
    } else {
        format!("{} {}³", sig3(vol), unit.symbol())
    };
    vec![wt, ViewerBadge { text, ok: None }]
}

/// Three significant digits without exponent noise: 0.0123, 1.23, 12.3, 1234.
fn sig3(v: f64) -> String {
    if !v.is_finite() || v == 0.0 {
        return "0".into();
    }
    let digits = (2 - v.abs().log10().floor() as i32).clamp(0, 6) as usize;
    format!("{v:.digits$}")
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '<' => o.push_str("\\u003c"), // never close the <script> early
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn html_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The viewer page for `models` (first one opens; more than one shows a gallery list).
pub fn viewer_html(title: &str, models: &[ViewerModel]) -> String {
    let items: Vec<String> = models
        .iter()
        .map(|m| {
            let badges: Vec<String> = m
                .badges
                .iter()
                .map(|b| {
                    let ok = match b.ok {
                        Some(true) => "true",
                        Some(false) => "false",
                        None => "null",
                    };
                    format!("{{\"t\":{},\"ok\":{ok}}}", json_str(&b.text))
                })
                .collect();
            format!(
                "{{\"name\":{},\"unit\":{},\"mpu\":{},\"badges\":[{}],\"glb\":\"{}\"}}",
                json_str(m.name),
                json_str(m.unit),
                m.meters_per_unit,
                badges.join(","),
                base64(m.glb)
            )
        })
        .collect();
    TEMPLATE
        .replace("/*__TITLE__*/", &html_text(title))
        .replace("/*__MODELS__*/[]", &format!("[{}]", items.join(",")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn page_embeds_models_safely() {
        let badges = vec![ViewerBadge { text: "</script> ok".into(), ok: Some(true) }];
        let html = viewer_html("A <b> test", &[ViewerModel { name: "x</script>", glb: b"glTF", unit: "mm", meters_per_unit: 0.001, badges }]);
        assert!(html.contains("<title>A &lt;b&gt; test</title>"));
        assert!(html.contains("\"glb\":\"Z2xURg==\""));
        assert!(html.contains("\"badges\":[{\"t\":\"\\u003c/script> ok\",\"ok\":true}]"));
        assert!(!html.contains("x</script>"));
        assert_eq!(html.matches("</script>").count(), 1);
    }

    #[test]
    fn solid_badges_report_watertight_and_volume() {
        let cube = crate::primitives::make_box(10.0, 10.0, 10.0, 1);
        let inv = MeshInvariants::compute(&cube);
        let b = solid_badges(&[&inv, &inv], Unit::Millimeter);
        assert_eq!(b[0], ViewerBadge { text: "watertight".into(), ok: Some(true) });
        assert_eq!(b[1], ViewerBadge { text: "2.00 cm³".into(), ok: None });
        let mut open = inv.clone();
        open.watertight = false;
        assert_eq!(solid_badges(&[&open], Unit::Meter)[0], ViewerBadge { text: "1 open part".into(), ok: Some(false) });
        assert_eq!(solid_badges(&[&inv], Unit::Meter)[1].text, "1000 m³");
        assert!(solid_badges(&[], Unit::Millimeter).is_empty());
        assert_eq!((sig3(0.012345), sig3(1.2345), sig3(12.345), sig3(1234.5)), ("0.0123".into(), "1.23".into(), "12.3".into(), "1234".into()));
    }

    /// The viewer is one offline file, so it carries a copy of the brand colours: they must match
    /// `assets/brand/tokens.css` (the docs site and the README banner use that file).
    #[test]
    fn viewer_colours_match_the_brand_tokens() {
        let css = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/brand/tokens.css");
        let Ok(tokens) = std::fs::read_to_string(&css) else {
            return; // crate built outside the repository
        };
        let strip = |src: &str| -> String {
            let mut out = String::new();
            let mut rest = src;
            while let Some(i) = rest.find("/*") {
                out.push_str(&rest[..i]);
                rest = rest[i..].find("*/").map_or("", |j| &rest[i + j + 2..]);
            }
            out.push_str(rest);
            out
        };
        let block = |src: &str, selector: &str| -> Vec<(String, String)> {
            let src = strip(src);
            let start = src.find(selector).unwrap_or_else(|| panic!("{selector} block"));
            let body = &src[start..];
            let body = &body[body.find('{').unwrap() + 1..body.find('}').unwrap()];
            body.split(';')
                .filter_map(|d| d.trim().split_once(':'))
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                .filter(|(k, _)| k.starts_with("--cs-"))
                .collect()
        };
        for sel in [":root[data-theme=\"light\"] {", ":root[data-theme=\"dark\"] {"] {
            let brand = block(&tokens, sel);
            let ours = block(TEMPLATE, sel);
            assert!(ours.len() >= 15, "{sel}: viewer defines {} tokens", ours.len());
            for (k, v) in &ours {
                let want = brand.iter().find(|(bk, _)| bk == k).map(|(_, bv)| bv.as_str());
                assert_eq!(want, Some(v.as_str()), "{sel} {k}: viewer {v:?} vs tokens.css {want:?}");
            }
        }
    }
}
