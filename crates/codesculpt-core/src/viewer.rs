//! Self-contained HTML viewer: one file, no network, a small hand-written WebGL2 viewer with the
//! model(s) embedded as base64 GLB. Orbit/pan/zoom, part list with show/hide and colour pickers,
//! explode, standard views, feature edges, grid, dark mode, screenshot, and drag-and-drop of any
//! `.glb`/`.stl` into the page. Several models make a gallery.

const TEMPLATE: &str = include_str!("viewer/template.html");

/// One model in the viewer: a GLB (glTF is in metres) plus the unit to show sizes in.
pub struct ViewerModel<'a> {
    pub name: &'a str,
    pub glb: &'a [u8],
    /// Unit label for the size readout, e.g. "mm".
    pub unit: &'a str,
    /// Metres per display unit (mm = 0.001).
    pub meters_per_unit: f64,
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
            format!(
                "{{\"name\":{},\"unit\":{},\"mpu\":{},\"glb\":\"{}\"}}",
                json_str(m.name),
                json_str(m.unit),
                m.meters_per_unit,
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
        let html = viewer_html("A <b> test", &[ViewerModel { name: "x</script>", glb: b"glTF", unit: "mm", meters_per_unit: 0.001 }]);
        assert!(html.contains("<title>A &lt;b&gt; test</title>"));
        assert!(html.contains("\"glb\":\"Z2xURg==\""));
        assert!(!html.contains("x</script>"));
        assert_eq!(html.matches("</script>").count(), 1);
    }
}
