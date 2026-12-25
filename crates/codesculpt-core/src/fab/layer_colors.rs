//! `layer_colors([(0, "white"), (3.2, "red"), (6, "black")])`: one nozzle, the filament swapped at
//! set heights (a sign with white base and red letters, a striped vase).
//!
//! The swaps are written the way the slicers store their own layer-slider changes, so the part
//! stays one volume (no split pieces, no extra skins at the change) and the marks show on the
//! slider, where they can be moved:
//!
//! - Bambu Studio / OrcaSlicer: `Metadata/custom_gcode_per_layer.xml`, a filament change
//!   (`type="2"`, mode `MultiAsSingle`) to slot 2, 3 ... per colour. The printer swaps from the
//!   AMS, or stops and asks for the spool without one.
//! - PrusaSlicer: `Metadata/Prusa_Slicer_custom_gcode_per_print_z.xml`, a colour change
//!   (`type="0"`, `M600`, mode `SingleExtruder`).
//!
//! Heights snap to layer boundaries: layer 1 is `0..first_layer`, then every `layer` mm. `z` is
//! where the new colour starts (the bottom of its first layer); the slicers key a change by the
//! top of that layer. Layer height: `layer=`, else the parts' `| print(layer=)` when they all
//! agree, else 0.2 mm; first layer 0.2 mm (every Bambu A1/P1/X1 process).

use super::num;

/// Named colours `layer_colors` accepts (and "#RRGGBB" / "#RGB").
const NAMES: &[(&str, [u8; 3])] = &[
    ("white", [255, 255, 255]),
    ("black", [0, 0, 0]),
    ("red", [220, 30, 30]),
    ("green", [0, 150, 60]),
    ("blue", [20, 80, 200]),
    ("yellow", [250, 215, 0]),
    ("orange", [255, 130, 0]),
    ("purple", [120, 50, 160]),
    ("pink", [245, 140, 180]),
    ("magenta", [220, 0, 140]),
    ("cyan", [0, 180, 220]),
    ("teal", [0, 128, 128]),
    ("navy", [20, 30, 90]),
    ("brown", [120, 70, 30]),
    ("beige", [230, 215, 180]),
    ("gold", [212, 164, 55]),
    ("silver", [180, 180, 185]),
    ("grey", [128, 128, 128]),
    ("gray", [128, 128, 128]),
    ("lime", [140, 220, 40]),
    ("maroon", [120, 20, 30]),
];

/// A colour name or `#RRGGBB` / `#RGB` as 0..1 RGB.
pub fn parse_colour(s: &str) -> Result<[f64; 3], String> {
    let t = s.trim().to_ascii_lowercase();
    if let Some(h) = t.strip_prefix('#') {
        let d: Vec<u8> = h.chars().map(|c| c.to_digit(16).map(|v| v as u8)).collect::<Option<_>>().ok_or_else(|| format!("colour \"{s}\": not a hex colour"))?;
        let rgb = match d.len() {
            3 => [d[0] * 17, d[1] * 17, d[2] * 17],
            6 | 8 => [d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5]],
            _ => return Err(format!("colour \"{s}\": use #RRGGBB")),
        };
        return Ok(rgb.map(|v| f64::from(v) / 255.0));
    }
    NAMES
        .iter()
        .find(|(n, _)| *n == t)
        .map(|(_, c)| c.map(|v| f64::from(v) / 255.0))
        .ok_or_else(|| format!("unknown colour \"{s}\" (names: {}; or \"#RRGGBB\", or (r, g, b) in 0..1)", NAMES.iter().map(|n| n.0).filter(|n| *n != "gray").collect::<Vec<_>>().join(", ")))
}

/// The colour's name when it is one of the named colours, else its `#RRGGBB`.
fn label(hex_colour: &str) -> String {
    NAMES
        .iter()
        .find(|(n, c)| *n != "gray" && hex(c.map(|v| f64::from(v) / 255.0)).eq_ignore_ascii_case(hex_colour))
        .map_or_else(|| hex_colour.to_string(), |(n, _)| (*n).to_string())
}

/// `#RRGGBB` of a 0..1 colour.
pub fn hex(c: [f64; 3]) -> String {
    let b = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{:02X}{:02X}{:02X}", b[0], b[1], b[2])
}

/// The swaps a script asked for (heights in mm, before snapping).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerColors {
    /// (height where the colour starts, colour), by height
    pub changes: Vec<(f64, [f64; 3])>,
    pub layer: Option<f64>,
    pub first_layer: Option<f64>,
}

/// One snapped swap.
#[derive(Clone, Debug, PartialEq)]
pub struct Swap {
    /// the height asked for
    pub asked: f64,
    /// where the colour starts, on a layer boundary
    pub z: f64,
    /// top of the first layer in the new colour (what the slicers key the change by)
    pub top: f64,
    /// that layer's number, from 1
    pub layer_no: usize,
    pub colour: String,
}

/// The swaps on the layer grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// colour from the bed up, when the list starts at 0
    pub start: Option<String>,
    pub swaps: Vec<Swap>,
    pub layer: f64,
    pub first: f64,
}

impl LayerColors {
    pub fn new(entries: &[(f64, [f64; 3])], layer: Option<f64>, first_layer: Option<f64>) -> Result<Self, String> {
        if entries.is_empty() {
            return Err("give at least one (z, colour): layer_colors([(0, \"white\"), (3.2, \"red\")])".into());
        }
        for &(z, _) in entries {
            if !(z.is_finite() && z >= 0.0) {
                return Err(format!("heights are 0 or more (got {z})"));
            }
        }
        for (k, v) in [("layer", layer), ("first_layer", first_layer)] {
            if let Some(v) = v {
                if !(0.04..=1.0).contains(&v) {
                    return Err(format!("{k}= is a layer height in mm, 0.04 to 1 (got {v})"));
                }
            }
        }
        let mut changes = entries.to_vec();
        changes.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(LayerColors { changes, layer, first_layer })
    }

    /// Snap to the layer grid; `part_layers` are the parts' own `print(layer=)` values.
    pub fn plan(&self, part_layers: &[f64]) -> Result<Plan, String> {
        let common = part_layers.first().copied().filter(|l| part_layers.iter().all(|x| (x - l).abs() < 1e-9));
        let layer = self.layer.or(common).unwrap_or(0.2);
        let first = self.first_layer.unwrap_or(0.2);
        let mut start = None;
        let mut swaps: Vec<Swap> = Vec::new();
        for &(z, c) in &self.changes {
            if z < first / 2.0 {
                if start.is_some() || !swaps.is_empty() {
                    return Err(format!("two colours from the bed ({} and {})", start.unwrap_or_default(), hex(c)));
                }
                start = Some(hex(c));
                continue;
            }
            let k = ((z - first) / layer).round().max(0.0);
            let zb = first + k * layer;
            if let Some(prev) = swaps.last() {
                if (prev.z - zb).abs() < 1e-9 {
                    return Err(format!("z={} and z={} land on the same layer ({} mm layers): space them at least one layer apart", num(prev.asked), num(z), num(layer)));
                }
            }
            swaps.push(Swap { asked: z, z: zb, top: zb + layer, layer_no: k as usize + 2, colour: hex(c) });
        }
        Ok(Plan { start, swaps, layer, first })
    }

    /// `layer_colors: white from the bed, red from z=3.2 (layer 17), ...` for the statement.
    pub fn note(&self, part_layers: &[f64]) -> String {
        match self.plan(part_layers) {
            Ok(p) => {
                let mut items: Vec<String> = Vec::new();
                if let Some(s) = &p.start {
                    items.push(format!("{} from the bed", label(s)));
                }
                for s in &p.swaps {
                    let moved = if (s.asked - s.z).abs() > 1e-6 { format!(", asked {}", num(s.asked)) } else { String::new() };
                    items.push(format!("{} from z={} (layer {}{moved})", label(&s.colour), num(s.z), s.layer_no));
                }
                format!(
                    "layer_colors: {}; {} mm layers, first {}; .bambu.3mf: Bambu/Orca filament changes (AMS, or the printer asks for the spool), PrusaSlicer M600",
                    items.join(", "),
                    num(p.layer),
                    num(p.first)
                )
            }
            Err(e) => format!("layer_colors: {e}"),
        }
    }
}

impl Plan {
    /// Filament colours by slot: slot 1 is the start colour (or `base`, the parts' own), then
    /// each new swap colour; returns the slots and each swap's slot.
    pub fn slots(&self, base: &str) -> (Vec<String>, Vec<usize>) {
        let mut pal = vec![self.start.clone().unwrap_or_else(|| base.to_string())];
        let mut of = Vec::with_capacity(self.swaps.len());
        for s in &self.swaps {
            let k = match pal.iter().position(|c| c.eq_ignore_ascii_case(&s.colour)) {
                Some(k) => k,
                None => {
                    pal.push(s.colour.clone());
                    pal.len() - 1
                }
            };
            of.push(k + 1);
        }
        (pal, of)
    }

    /// `Metadata/custom_gcode_per_layer.xml` (Bambu Studio / OrcaSlicer), the same swaps on every
    /// plate.
    pub fn bambu_xml(&self, slot_of: &[usize], plates: usize) -> String {
        let mut s = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<custom_gcodes_per_layer>\n");
        for p in 1..=plates.max(1) {
            s.push_str(&format!("<plate>\n<plate_info id=\"{p}\"/>\n"));
            for (w, slot) in self.swaps.iter().zip(slot_of) {
                s.push_str(&format!("<layer top_z=\"{}\" type=\"2\" extruder=\"{slot}\" color=\"{}\" extra=\"\" gcode=\"tool_change\"/>\n", fmt_z(w.top), w.colour));
            }
            s.push_str("<mode value=\"MultiAsSingle\"/>\n</plate>\n");
        }
        s.push_str("</custom_gcodes_per_layer>\n");
        s
    }

    /// `Metadata/Prusa_Slicer_custom_gcode_per_print_z.xml` (PrusaSlicer): M600 colour changes.
    pub fn prusa_xml(&self) -> String {
        let mut s = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<custom_gcodes_per_print_z>\n");
        for w in &self.swaps {
            s.push_str(&format!("<code print_z=\"{}\" type=\"0\" extruder=\"1\" color=\"{}\" extra=\"\" gcode=\"M600\"/>\n", fmt_z(w.top), w.colour));
        }
        s.push_str("<mode value=\"SingleExtruder\"/>\n</custom_gcodes_per_print_z>\n");
        s
    }
}

/// A height for the slicers: 4 decimals, no trailing zeros.
fn fmt_z(z: f64) -> String {
    let s = format!("{z:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_to_layers_and_numbers_them() {
        let w = parse_colour("white").unwrap();
        let r = parse_colour("#FF0000").unwrap();
        let lc = LayerColors::new(&[(3.25, r), (0.0, w)], None, None).unwrap();
        let p = lc.plan(&[]).unwrap();
        assert_eq!(p.start.as_deref(), Some("#FFFFFF"));
        assert_eq!(p.swaps.len(), 1);
        assert!((p.swaps[0].z - 3.2).abs() < 1e-9 && (p.swaps[0].top - 3.4).abs() < 1e-9 && p.swaps[0].layer_no == 17, "{p:?}");
        // a part printed at 0.12 mm moves the grid
        let p = lc.plan(&[0.12, 0.12]).unwrap();
        assert!((p.swaps[0].z - 3.2).abs() < 1e-9 && (p.swaps[0].top - 3.32).abs() < 1e-9, "{p:?}");
        assert!(parse_colour("plaid").unwrap_err().contains("white"));
    }
}
