//! One-line print check for agents: `PRINT a1/pla: ok` or `PRINT a1/pla: 2 issues: ...; ...`.
//!
//! Audits the whole plate of an evaluated scene. Parts that touch or overlap (text sitting in a
//! plaque, a handle fused onto a mug) print as one body, so they are unioned before the audit;
//! separate bodies are audited one by one, plus plate-wide bed fit, part gaps and bodies that
//! float above the bed. Only problems worth acting on are listed: minor warnings (moderate
//! overhangs, purge waste, modest bed contact) are left to `codesculpt-print check`.
//!
//! A scene laid out by `arrange()` is checked plate by plate: each plate must fit the bed and the
//! filament slots, not the whole row of plates.

use crate::dfm::{audit_mesh, DfmIssue, DfmOptions, DfmReport, FaceSeverity};
use crate::profiles::{default_material_for_printer, get_material, get_printer, MaterialProfile, PrinterProfile, Tech};
use codesculpt_core::boolean::{boolean_batch, BoolOp};
use codesculpt_core::math::{Aabb, Vec3};
use codesculpt_core::spatial::clearance;
use codesculpt_core::{PolyMesh, Scene, Unit};
use serde::Serialize;

/// Printer used when none is named.
pub const BRIEF_DEFAULT_PRINTER: &str = "bambu_a1";
/// Parts closer than this (mm) count as one printed body.
const TOUCH_MM: f64 = 0.05;
/// Most items listed on the line before `+N more`.
const MAX_ITEMS: usize = 6;
/// Bed contact below this (mm^2) is worth a note (the audit warns below 100, which is noise for small parts).
const LOW_CONTACT_MM2: f64 = 25.0;

/// Compact print-check result.
#[derive(Debug, Clone, Serialize)]
pub struct PrintBrief {
    /// No blocking issues (notes allowed).
    pub ok: bool,
    /// The full `PRINT ...` line.
    pub line: String,
    /// Blocking issues, one short phrase each.
    pub issues: Vec<String>,
    /// Non-blocking notes.
    pub notes: Vec<String>,
    /// What to fix first, when the script never set its unit (`units()` or `--unit`): the line
    /// then starts with `fix: no units() set, so 1.0 = 1 m; ...`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

/// Parse `"a1"`, `"a1/petg"`, `"bambu_p1s/PLA"` or `""` (default printer, its default material).
pub fn parse_print_target(spec: &str) -> Result<(&'static PrinterProfile, &'static MaterialProfile, String), String> {
    let spec = spec.trim();
    let (p_raw, m_raw) = match spec.split_once('/') {
        Some((p, m)) => (p.trim(), Some(m.trim())),
        None => (spec, None),
    };
    let p_raw = if p_raw.is_empty() || p_raw.eq_ignore_ascii_case("true") { BRIEF_DEFAULT_PRINTER } else { p_raw };
    let printer = get_printer(p_raw).ok_or_else(|| {
        format!("unknown printer '{p_raw}' (e.g. a1, a1_mini, p1s, x1c, h2d, mk4s, core_one, k1c; `codesculpt-print profiles` lists all)")
    })?;
    let material = match m_raw.filter(|m| !m.is_empty()) {
        Some(m) => get_material(m).ok_or_else(|| format!("unknown material '{m}' (pla, petg, abs, asa, tpu, pa_cf, resin, pa12)"))?,
        None => default_material_for_printer(printer),
    };
    // label with the names the user typed (a1/pla, form_4/tough_resin); the default printer short
    let short = if p_raw == BRIEF_DEFAULT_PRINTER { "a1".to_string() } else { p_raw.to_ascii_lowercase() };
    let mat = m_raw.filter(|m| !m.is_empty()).map_or_else(|| material.id.to_ascii_lowercase(), str::to_ascii_lowercase);
    let label = format!("{short}/{mat}");
    Ok((printer, material, label))
}

struct Body {
    name: String,
    mesh: PolyMesh,
    bb: Aabb,
}

/// Run the print check on every part of `scene` (consumed boolean helpers excluded).
pub fn print_brief(scene: &Scene, spec: &str) -> Result<PrintBrief, String> {
    let (printer, material, label) = parse_print_target(spec)?;
    let to_mm = scene.unit.meters_per_unit() * 1000.0;
    let helpers = scene.consumed_helper_names();
    let mut parts: Vec<(String, PolyMesh)> = Vec::new();
    let mut groups: Vec<Option<String>> = Vec::new();
    // filament slots the plate needs: one per distinct part colour (as the .bambu.3mf assigns them)
    // or up to the highest color_change() slot
    // ... per plate when arrange() laid the scene out on several
    let plate_of = |m: &PolyMesh| scene.slicer.layout.as_ref().map_or(1, |l| l.plate_of(m.aabb().center().x));
    let mut colours: Vec<(usize, String)> = Vec::new();
    for node in scene.placed_nodes() {
        if helpers.contains(&node.name) {
            continue;
        }
        let mut m = node.world_mesh().into_owned();
        if m.faces.is_empty() || m.verts.is_empty() {
            continue;
        }
        if (to_mm - 1.0).abs() > 1e-12 {
            m.scale(Vec3::splat(to_mm));
        }
        let c = (plate_of(&m), codesculpt_core::bambu::part_slot_colour(&m));
        if !colours.contains(&c) {
            colours.push(c);
        }
        parts.push((node.name.to_string(), m));
        groups.push(node.group.map(str::to_string));
    }
    if parts.is_empty() {
        return Ok(PrintBrief {
            ok: false,
            line: format!("PRINT {label}: nothing to print"),
            issues: vec!["nothing to print".into()],
            notes: Vec::new(),
            fix: None,
        });
    }
    let per_plate = colours.iter().map(|(p, _)| colours.iter().filter(|(q, _)| q == p).count()).max().unwrap_or(0);
    let slots_needed = scene.bambu_changes.iter().map(|c| c.slot).fold(per_plate, usize::max);
    let (bodies, overlap_notes) = merge_touching(parts, &groups);
    let plates: Vec<usize> = bodies.iter().map(|b| plate_of(&b.mesh)).collect();
    let mut brief = brief_bodies(&bodies, &plates, printer, material, &label, overlap_notes, slots_needed, scene.unit);
    brief.line = brief.line.trim_end().to_string();
    // Without units() a script is in metres: a 70 mm tag drawn as 70 is 70 m wide, and the bed
    // fit, bridge and wall checks all report that. Say the cause first.
    if !scene.unit_set {
        let fix = format!("no units() set, so 1.0 = 1 {}; add units(\"mm\") (or --unit mm) for print parts", scene.unit.symbol());
        let head = format!("PRINT {label}: ");
        let rest = brief.line.strip_prefix(&head).unwrap_or(&brief.line);
        brief.line = format!("{head}fix: {fix}; {rest}");
        brief.fix = Some(fix);
    }
    Ok(brief)
}

/// Union parts that touch or overlap into printed bodies. Also returns a note for each pair of
/// ungrouped parts that overlap (they print fused, which may not be intended).
fn merge_touching(parts: Vec<(String, PolyMesh)>, groups: &[Option<String>]) -> (Vec<Body>, Vec<String>) {
    let mut notes = Vec::new();
    let n = parts.len();
    let bbs: Vec<Aabb> = parts.iter().map(|(_, m)| m.aabb()).collect();
    let groups_in = groups;
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for i in 0..n {
        for j in (i + 1)..n {
            if aabb_gap(&bbs[i], &bbs[j]) > TOUCH_MM || find(&mut parent, i) == find(&mut parent, j) {
                continue;
            }
            let c = clearance(&parts[i].1, &parts[j].1);
            let same_group = groups_in[i].is_some() && groups_in[i] == groups_in[j];
            if c.intersecting && !same_group {
                notes.push(format!("'{}' and '{}' overlap (print fused)", parts[i].0, parts[j].0));
            }
            if c.intersecting || c.min_distance <= TOUCH_MM {
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                parent[b] = a;
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut root_slot: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        let r = find(&mut parent, i);
        match root_slot[r] {
            Some(g) => groups[g].push(i),
            None => {
                root_slot[r] = Some(groups.len());
                groups.push(vec![i]);
            }
        }
    }
    let mut parts: Vec<Option<(String, PolyMesh)>> = parts.into_iter().map(Some).collect();
    let bodies = groups
        .into_iter()
        .map(|g| {
            let mut members: Vec<(String, PolyMesh)> = g.iter().filter_map(|&i| parts[i].take()).collect();
            let (first_name, first) = members.remove(0);
            let name = match members.len() {
                0 => first_name,
                1 => format!("{first_name}+{}", members[0].0),
                k => format!("{first_name}+{k} parts"),
            };
            let tools: Vec<PolyMesh> = members.into_iter().map(|(_, m)| m).collect();
            let mesh = if tools.is_empty() {
                first
            } else {
                boolean_batch(&first, &tools, BoolOp::Union, None, 0).unwrap_or_else(|_| {
                    let mut m = first.clone();
                    for t in &tools {
                        m.append_mesh(t);
                    }
                    m
                })
            };
            let bb = mesh.aabb();
            Body { name, mesh, bb }
        })
        .collect();
    (bodies, notes)
}

fn aabb_gap(a: &Aabb, b: &Aabb) -> f64 {
    let gx = (a.min.x - b.max.x).max(b.min.x - a.max.x).max(0.0);
    let gy = (a.min.y - b.max.y).max(b.min.y - a.max.y).max(0.0);
    let gz = (a.min.z - b.max.z).max(b.min.z - a.max.z).max(0.0);
    (gx * gx + gy * gy + gz * gz).sqrt()
}

#[expect(clippy::too_many_arguments, reason = "the bodies, their plates, the print target and the scene unit")]
fn brief_bodies(
    bodies: &[Body],
    plates: &[usize],
    printer: &PrinterProfile,
    material: &MaterialProfile,
    label: &str,
    mut notes: Vec<String>,
    slots_needed: usize,
    unit: Unit,
) -> PrintBrief {
    let mut issues: Vec<String> = Vec::new();
    // Colours are counted over the whole plate: each body alone may well fit the AMS.
    let slots = usize::from(printer.multi_material_slots.max(1));
    if printer.tech == Tech::Fdm && slots_needed > slots {
        let kind = if printer.id.starts_with("bambu_") { "AMS" } else { "filament" };
        issues.push(format!(
            "{slots_needed} colours > {slots} {kind} slot{} (merge colours or split plates)",
            if slots == 1 { "" } else { "s" }
        ));
    }
    // knife edges and tips print feathered: the brief only reports walls that are thin throughout
    let opts = DfmOptions { ignore_knife_edges: true, ..DfmOptions::default() };
    let bed_z = bodies.iter().map(|b| b.bb.min.z).fold(f64::INFINITY, f64::min);
    let mut any_body_oversize = false;

    for b in bodies {
        let lift = b.bb.min.z - bed_z;
        if lift > TOUCH_MM {
            issues.push(format!("'{}' floats {} mm above the bed (move it down or onto its base)", b.name, f1(lift)));
        }
        let rep = audit_mesh(&b.mesh, printer, material, &opts);
        if rep.issues.iter().any(|i| i.check == "build_volume" && i.severity == FaceSeverity::Critical) {
            any_body_oversize = true;
        }
        summarize_body(&b.name, &rep, printer, unit, &mut issues, &mut notes);
    }

    // Plate-wide: everything on a plate must fit the bed together.
    let mut plate_ids: Vec<usize> = plates.to_vec();
    plate_ids.sort_unstable();
    plate_ids.dedup();
    for &p in plate_ids.iter().filter(|_| !any_body_oversize) {
        let mut all = Aabb::empty();
        for (b, _) in bodies.iter().zip(plates).filter(|(_, q)| **q == p) {
            all.include(b.bb.min);
            all.include(b.bb.max);
        }
        let [bx, by, _] = printer.build_volume_mm;
        let (sx, sy) = (all.max.x - all.min.x, all.max.y - all.min.y);
        let fits = (sx <= bx + 1e-6 && sy <= by + 1e-6) || (sx <= by + 1e-6 && sy <= bx + 1e-6);
        if all.is_valid() && !fits {
            let which = if plate_ids.len() > 1 { format!("plate {p} ") } else { "plate ".to_string() };
            issues.push(format!("{which}{}x{} mm exceeds {}x{} bed (split plates or rearrange)", f0(sx), f0(sy), f0(bx), f0(by)));
        }
    }

    // Gaps between separate bodies that may fuse when printed.
    let min_gap = printer.min_clearance_mm.max(material.min_clearance_mm);
    for i in 0..bodies.len() {
        for j in (i + 1)..bodies.len() {
            if aabb_gap(&bodies[i].bb, &bodies[j].bb) >= min_gap {
                continue;
            }
            let c = clearance(&bodies[i].mesh, &bodies[j].mesh);
            // 1 um slack: a gap drawn at exactly the minimum is fine
            if !c.intersecting && c.min_distance > TOUCH_MM && c.min_distance < min_gap - 1e-3 {
                issues.push(format!(
                    "gap {} mm between '{}' and '{}' < {} (may fuse)",
                    f2(c.min_distance),
                    bodies[i].name,
                    bodies[j].name,
                    f2(min_gap)
                ));
            }
        }
    }

    let ok = issues.is_empty();
    let mut line = format!("PRINT {label}: ");
    if ok {
        line.push_str("ok");
    } else {
        let n = issues.len();
        line.push_str(&format!("{n} issue{}: ", if n == 1 { "" } else { "s" }));
        line.push_str(&join_capped(&issues, MAX_ITEMS));
    }
    if !notes.is_empty() {
        line.push_str("; note: ");
        line.push_str(&join_capped(&notes, MAX_ITEMS.saturating_sub(issues.len()).max(2)));
    }
    PrintBrief { ok, line, issues, notes, fix: None }
}

fn join_capped(items: &[String], cap: usize) -> String {
    let mut s = items.iter().take(cap).cloned().collect::<Vec<_>>().join("; ");
    if items.len() > cap {
        s.push_str(&format!("; +{} more", items.len() - cap));
    }
    s
}

/// Turn one body's DFM report into short phrases.
fn summarize_body(name: &str, rep: &DfmReport, printer: &PrinterProfile, unit: Unit, issues: &mut Vec<String>, notes: &mut Vec<String>) {
    let crit = |i: &&DfmIssue| i.severity == FaceSeverity::Critical;
    let st = &rep.stats;

    // Ceilings / cantilevers: aggregate per body.
    let ceilings: Vec<&DfmIssue> = rep.issues.iter().filter(crit).filter(|i| i.check == "bridges" && i.message.starts_with("unsupported")).collect();
    if !ceilings.is_empty() {
        let area: f64 = ceilings.iter().filter_map(|i| i.measured_value).sum();
        let z = ceilings.iter().filter_map(|i| i.location_mm.map(|l| l[2])).fold(f64::INFINITY, f64::min);
        issues.push(format!(
            "{}unsupported ceiling {} mm² from z={} on '{name}' (support, chamfer or lay_flat)",
            if ceilings.len() > 1 { format!("{} ", ceilings.len()) } else { String::new() },
            f0(area),
            f1(z)
        ));
    }
    let spans: Vec<&DfmIssue> = rep.issues.iter().filter(crit).filter(|i| i.check == "bridges" && i.message.starts_with("bridge span")).collect();
    if let Some(worst) = spans.iter().max_by(|a, b| a.measured_value.unwrap_or(0.0).total_cmp(&b.measured_value.unwrap_or(0.0))) {
        issues.push(format!(
            "bridge {} mm > {} at z={} on '{name}'",
            f1(worst.measured_value.unwrap_or(0.0)),
            f0(worst.threshold_value.unwrap_or(printer.max_bridge_mm)),
            f1(worst.location_mm.map_or(0.0, |l| l[2]))
        ));
    }

    let point_contact = rep
        .issues
        .iter()
        .any(|i| i.check == "bed_adhesion" && i.severity == FaceSeverity::Critical && i.message.contains("contact area"));
    for i in &rep.issues {
        let is_crit = i.severity == FaceSeverity::Critical;
        match (i.check.as_str(), is_crit) {
            ("bridges", _) => {}
            ("overhangs", true) => issues.push(format!(
                "overhang {}° {} mm² on '{name}' (chamfer to 45° or lay_flat)",
                f0(i.measured_value.unwrap_or(0.0)),
                f0(st.overhang_area_mm2)
            )),
            ("overhangs", false) => {}
            ("floating_islands", true) => issues.push(format!(
                "{} floating island{} from z={} on '{name}'",
                i.count,
                if i.count == 1 { "" } else { "s" },
                f1(i.location_mm.map_or(0.0, |l| l[2]))
            )),
            ("wall_thickness", crit) => {
                let (w, t) = (i.measured_value.unwrap_or(0.0), i.threshold_value.unwrap_or(0.0));
                let (ws, ts) = if f2(w) == f2(t) { (format!("{w:.3}"), format!("{t:.3}")) } else { (f2(w), f2(t)) };
                let msg = format!("wall {ws} < {ts} mm on '{name}'");
                // "recommended" (two perimeters) is noise down to ~3/4 of it; one perimeter still prints.
                if crit {
                    issues.push(msg)
                } else if w < 0.75 * t {
                    notes.push(msg)
                }
            }
            // A point/edge contact also "tips" and is "slender": say it once.
            ("bed_adhesion", _) if point_contact && !i.message.contains("contact area") => {}
            ("bed_adhesion", true) if i.message.contains("tip") => {
                issues.push(format!("'{name}' tips over: centre of mass outside its footprint (lay_flat)"))
            }
            ("bed_adhesion", true) => {
                let a = i.measured_value.unwrap_or(0.0);
                issues.push(if a < 0.5 {
                    format!("'{name}' rests on a point or edge (lay_flat, or add a flat base)")
                } else {
                    format!("'{name}' touches the bed with only {} mm² (lay_flat, brim or raft)", f1(a))
                })
            }
            ("bed_adhesion", false) if i.message.contains("slender") => notes.push(format!(
                "'{name}' tall/slender h/w {} (brim)",
                f1(i.measured_value.unwrap_or(0.0))
            )),
            ("bed_adhesion", false) => {
                let a = i.measured_value.unwrap_or(f64::INFINITY);
                if a < LOW_CONTACT_MM2 {
                    notes.push(format!("'{name}' small bed contact {} mm² (brim)", f0(a)));
                }
            }
            ("build_volume", true) => {
                let [bx, by, bz] = printer.build_volume_mm;
                let [sx, sy, sz] = st.size_mm;
                // over 10x the bed in a unit other than mm: most likely drawn in mm without units("mm")
                let how = if i.message.contains("exclusion") {
                    "exclusion zone".to_string()
                } else if unit != Unit::Millimeter && (sx / bx).max(sy / by).max(sz / bz) > 10.0 {
                    format!("1.0 = 1 {} here: add units(\"mm\")", unit.symbol())
                } else {
                    "scale down or split".to_string()
                };
                issues.push(format!(
                    "'{name}' {}x{}x{} mm does not fit {}x{}x{} ({how})",
                    f0(sx),
                    f0(sy),
                    f0(sz),
                    f0(bx),
                    f0(by),
                    f0(bz),
                ))
            }
            ("material_and_swaps", _) if i.message.contains("purge") => {}
            // slots are counted per plate in `brief_bodies`
            ("material_and_swaps", _) if i.message.contains("multi-material slot") => {}
            ("material_and_swaps", true) => issues.push(i.message.clone()),
            ("material_and_swaps", false) => notes.push(i.message.replace("mesh uses", &format!("'{name}' uses"))),
            (_, true) => issues.push(format!("{} on '{name}': {}", i.check, i.message)),
            (_, false) => {}
        }
    }
}

fn f0(v: f64) -> String {
    format!("{v:.0}")
}

fn f1(v: f64) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

fn f2(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s.is_empty() || s == "-" { "0".into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codesculpt_lang::{eval_script, Dialect};

    fn brief(src: &str, spec: &str) -> PrintBrief {
        let mut scene = Scene::new();
        eval_script(&mut scene, Dialect::Pipe, src).expect("script evaluates");
        print_brief(&scene, spec).expect("brief runs")
    }

    #[test]
    fn target_parsing_and_label() {
        let (p, m, l) = parse_print_target("").expect("default");
        assert_eq!((p.id, m.id, l.as_str()), ("bambu_a1", "PLA", "a1/pla"));
        let (p, m, l) = parse_print_target("p1s/PETG").expect("p1s");
        assert_eq!((p.id, m.id, l.as_str()), ("bambu_p1s", "PETG", "p1s/petg"));
        assert!(parse_print_target("nope").is_err());
        assert!(parse_print_target("a1/unobtainium").is_err());
    }

    #[test]
    fn normal_maker_parts_are_ok() {
        for src in [
            "units(\"mm\")\np = pot(60, 70, belly=0.5, wall=2.4)",
            "units(\"mm\")\nt = plaque(70, 24, border=2)",
            "units(\"mm\")\nbase, lid = lidbox(46, 46, 18, fit=\"slip\")",
            "units(\"mm\")\nt = tray(80, 60, 20)",
            "units(\"mm\")\nv = pot(70, 50, neck=30) | displace(\"ribs\", depth=0.7, repeat=(24, 1))",
            "units(\"mm\")\nb = pot(60, 70, belly=0.5, wall=2.4) | displace(\"weave\", depth=0.8, repeat=(18, 8))",
            "units(\"mm\")\ns = star(10, 6)",
            "units(\"mm\")\nc = cyl(14, 3, z0=0, segs=96) | fillet(top_rim, 0.8)",
            "units(\"mm\")\ng = gear(20, m=2, h=6, bore=5)",
            "units(\"mm\")\nb = box(30, 20, 15) | align_z0() | cut(teardrop(5, 40) | move(0, 0, 7))",
            "units(\"mm\")\nb = box(40, 20, 3) | align_z0() | add(box(3, 20, 30) | align_z0())",
        ] {
            let b = brief(src, "a1");
            assert!(b.ok, "{src}\n{}", b.line);
            assert!(b.line.starts_with("PRINT a1/pla: ok"), "{}", b.line);
        }
    }

    #[test]
    fn text_sitting_in_a_plaque_prints_as_one_body() {
        let b = brief(
            "units(\"mm\")\ntag = plaque(70, 26, t=3, border=2)\nname = text3d(\"Hi\", height=10, depth=1.2) | move(0, 0, 2.99)",
            "",
        );
        assert!(b.ok, "{}", b.line);
    }

    #[test]
    fn floating_text_and_overhang_are_reported() {
        let b = brief(
            "units(\"mm\")\ntag = plaque(70, 24, border=2)\nname = text3d(\"MAKER\", height=9, depth=1) | move(0, 0, 3.0)",
            "a1",
        );
        assert!(!b.ok);
        assert!(b.line.contains("'name' floats 3 mm above the bed"), "{}", b.line);

        let b = brief("units(\"mm\")\ns = sphere(10) | align_z0()", "a1/petg");
        assert!(b.line.starts_with("PRINT a1/petg: "), "{}", b.line);
        assert!(b.line.contains("overhang"), "{}", b.line);
        assert!(b.line.contains("rests on a point or edge"), "{}", b.line);
        assert!(!b.line.contains("tips over") && !b.line.contains("slender"), "said once: {}", b.line);
    }

    #[test]
    fn knife_edges_are_not_thin_walls_but_fins_are() {
        // 18 deg rim of a wide cone, upright and laid on its rim; a 30 deg spire
        for src in [
            "units(\"mm\")\nc = cone(20, 5, 5, segs=64)",
            "units(\"mm\")\nc = cone(5, 20, 5, segs=64) | rot(180, 0, 0) | lay_flat()",
            "units(\"mm\")\nc = cone(5, 0, 20, segs=64)",
            "units(\"mm\")\nw = extrude2d([(-2.6, 0), (2.6, 0), (0, 20)], 0, 20) | rot(90, 0, 0) | align_z0()",
        ] {
            let b = brief(src, "a1");
            assert!(!b.line.contains("wall"), "{src}\n{}", b.line);
        }
        // even 0.3 mm fin, a fin tapering 1.0 -> 0.3 mm, and a needle (11 deg) stay flagged
        for src in [
            "units(\"mm\")\nb = box(20, 20, 2) | align_z0() | add(box(0.3, 15, 10) | align_z0())",
            "units(\"mm\")\nb = box(20, 20, 2) | align_z0() | add(loft([(1.9, [(-0.5, -7.5), (0.5, -7.5), (0.5, 7.5), (-0.5, 7.5)]), (12, [(-0.15, -7.5), (0.15, -7.5), (0.15, 7.5), (-0.15, 7.5)])]))",
            "units(\"mm\")\nc = cone(2, 0, 20, segs=32)",
        ] {
            let b = brief(src, "a1");
            assert!(b.issues.iter().any(|i| i.starts_with("wall ")), "{src}\n{}", b.line);
        }
    }

    #[test]
    fn engraved_notches_and_thread_crests_are_not_thin_walls() {
        // The corner of solid left where two engraved strokes meet, and a thread's crests near
        // its ends, read as thin but end before a wedge would reach one wall: slicers print them.
        for src in [
            "units(\"mm\")\ng = box(60, 20, 5, z0=0) | cut(text3d(\"g\", height=7, depth=1, at=(0, 0, 4.4)))",
            "units(\"mm\")\np = box(80, 20, 4, z0=0) | cut(text3d(\"Hello g&y 8%\", height=8, depth=1, at=(0, 0, 3.4)))",
            "units(\"mm\")\nb = thread(3.3, 4, 1.25, 8)",
            "units(\"mm\")\nb = thread(2.5, 3, 1.0, 10)",
        ] {
            let b = brief(src, "a1");
            assert!(!b.issues.iter().any(|i| i.starts_with("wall ")), "{src}\n{}", b.line);
        }
        // Thin shells and walls between pockets stay flagged, smooth or bumpy.
        for src in [
            "units(\"mm\")\nb = box(30, 30, 20, z0=0) | shell(0.4)",
            "units(\"mm\")\nc = cyl(10, 20, z0=0) | shell(0.3)",
            "units(\"mm\")\nc = cone(20, 30, 40, z0=0) | shell(0.4, open_top=true)",
            "units(\"mm\")\np = box(30, 20, 5, z0=0) | cut(box(10, 10, 10, at=(-5.15, 0, 2))) | cut(box(10, 10, 10, at=(5.15, 0, 2)))",
            "units(\"mm\")\np = pot(60, 70, belly=0.5, wall=0.4) | displace(\"weave\", depth=0.3, repeat=(18, 8))",
            "units(\"mm\")\np = pot(60, 70, belly=0.5, wall=0.5) | displace(\"ribs\", depth=0.3, repeat=(24, 1))",
        ] {
            let b = brief(src, "a1");
            assert!(b.issues.iter().any(|i| i.starts_with("wall ")), "{src}\n{}", b.line);
        }
    }

    #[test]
    fn engraved_digits_are_not_thin_walls_at_any_height() {
        // The solid cusp where the tail of a 6 or a 9 meets its bowl is a 28 deg wedge whose
        // flank curves: samples stepped back beside that flank left the solid, so at heights
        // 4.25 to 6 it read as "wall 0.03 < 0.84 mm".
        for h in [4.25, 4.75, 5.0, 5.5, 6.0, 7.0] {
            for text in ["60 90", "0689"] {
                let src = format!("units(\"mm\")\np = box(40, 20, 5, z0=0) | cut(text3d(\"{text}\", height={h}, depth=1, at=(0, 0, 4.4)))");
                let b = brief(&src, "a1");
                assert!(!b.issues.iter().any(|i| i.starts_with("wall ")), "{src}\n{}", b.line);
            }
        }
        // Thin walls next to engraving stay flagged: 0.3 mm between two grooves, between two
        // round pockets, and between the strokes of a small engraved %.
        for src in [
            "units(\"mm\")\np = box(30, 20, 5, z0=0) | cut(box(3, 15, 2, at=(-1.65, 0, 5))) | cut(box(3, 15, 2, at=(1.65, 0, 5)))",
            "units(\"mm\")\np = box(30, 20, 5, z0=0) | cut(cyl(3, 10, at=(-3.15, 0, 5))) | cut(cyl(3, 10, at=(3.15, 0, 5)))",
            "units(\"mm\")\np = box(30, 20, 5, z0=0) | cut(text3d(\"%\", height=4, depth=1, at=(0, 0, 4.4)))",
        ] {
            let b = brief(src, "a1");
            assert!(b.issues.iter().any(|i| i.starts_with("wall ")), "{src}\n{}", b.line);
        }
    }

    #[test]
    fn colours_are_counted_over_the_whole_plate() {
        let mut src = String::from("units(\"mm\")\n");
        for (i, c) in ["1, 0, 0", "0, 0, 1", "0, 0.5, 0", "1, 1, 0", "1, 1, 1"].iter().enumerate() {
            src.push_str(&format!("p{i} = box(10, 10, 5) | align_z0() | move({}, 0, 0) | color({c})\n", 20 * i));
        }
        let b = brief(&src, "a1");
        assert_eq!(b.issues, vec!["5 colours > 4 AMS slots (merge colours or split plates)".to_string()], "{}", b.line);
        assert!(brief(&src, "h2d").ok, "16 slots");
        // four colours fit; a color_change() slot counts too
        let four: String = src.lines().take(5).map(|l| format!("{l}\n")).collect();
        assert!(brief(&four, "a1").ok, "{}", brief(&four, "a1").line);
        let b = brief(&format!("{four}color_change(2, 5)\n"), "a1");
        assert!(b.line.contains("5 colours > 4 AMS slots"), "{}", b.line);
    }

    #[test]
    fn floating_islands_report_the_lowest_every_run() {
        // Eight boxes floating in one part, bottoms at z = 3, 6, ... 24 in shuffled order. The
        // line names the lowest, however the hash maps inside the check order them, so it and
        // the --json fields are the same on every run.
        let src = "units(\"mm\")\np = box(80, 80, 2) | align_z0()\n\
                   p = p | union([box(4, 4, 2, at=(-35 + 9 * i, 20, 4 + 3 * ((5 * i + 3) % 8))) for i in range(8)])";
        let first = brief(src, "a1");
        assert!(first.line.contains(" floating islands from z=3 on 'p'"), "{}", first.line);
        let json = serde_json::to_string(&first).unwrap();
        for _ in 0..8 {
            let again = brief(src, "a1");
            assert_eq!(serde_json::to_string(&again).unwrap(), json);
        }
    }

    #[test]
    fn each_floating_island_is_counted_once() {
        // The plateau and slice passes both find a floating box; it used to read as 2 islands.
        let cube = "units(\"mm\")\np = box(80, 80, 2) | align_z0()\np = p | union(box(10, 10, 10, at=(0, 0, 10)))";
        let b = brief(cube, "a1");
        assert!(b.line.contains("; 1 floating island from z=5 on 'p'"), "{}", b.line);
        let eight = "units(\"mm\")\np = box(80, 80, 2) | align_z0()\n\
                     p = p | union([box(4, 4, 2, at=(-35 + 9 * i, 20, 4 + 3 * i)) for i in range(8)])";
        let b = brief(eight, "a1");
        assert!(b.line.contains("; 8 floating islands from z=3 on 'p'"), "{}", b.line);
        let none = "units(\"mm\")\np = box(80, 80, 2) | align_z0()\np = p | union(box(10, 10, 10, at=(0, 0, 6)))";
        let b = brief(none, "a1");
        assert!(b.ok && !b.line.contains("floating"), "{}", b.line);
    }

    #[test]
    fn lay_flat_fixes_a_standing_plate() {
        let standing = brief("units(\"mm\")\nb = box(40, 3, 20) | rot(0, 0, 0) | align_z0()\nc = cone(10, 0.5, 20) | rot(180, 0, 0) | align_z0() | move(50, 0, 0)", "a1");
        assert!(!standing.ok, "{}", standing.line);
        let flat = brief("units(\"mm\")\nc = cone(10, 0.5, 20) | rot(180, 0, 0) | lay_flat() | move(50, 0, 0)", "a1");
        assert!(flat.ok, "{}", flat.line);
    }
    #[test]
    fn an_arranged_scene_is_checked_plate_by_plate() {
        // 30 tiles in two colours need two plates: together they are far wider than the bed, each
        // plate fits and needs only two filaments
        let src = "units(\"mm\")\nt = plaque(45, 45, t=3) | color(0.9, 0.2, 0.2)\nu = plaque(45, 45, t=3) | color(0.2, 0.2, 0.9)\ncopies(t, 15)\ncopies(u, 15)\narrange()";
        let b = brief(src, "a1");
        assert!(b.ok, "{}", b.line);
        // without the layout the same scene is one plate that does not fit
        let unarranged = brief("units(\"mm\")\nt = plaque(45, 45, t=3)\ncopies(t, 30)", "a1");
        assert!(unarranged.line.contains("exceeds 256x256 bed"), "{}", unarranged.line);
    }

    #[test]
    fn a_script_without_units_is_told_first() {
        let fix = "no units() set, so 1.0 = 1 m; add units(\"mm\") (or --unit mm) for print parts";
        // A 70 mm tag drawn without units() is 70 m: the line starts with the fix, and the bed fit
        // names units("mm") instead of "scale down or split".
        let b = brief("t = plaque(70, 26, t=3, border=2)", "a1");
        assert_eq!(b.fix.as_deref(), Some(fix));
        assert!(!b.ok);
        assert!(b.line.starts_with(&format!("PRINT a1/pla: fix: {fix}; ")), "{}", b.line);
        assert!(b.line.contains("70000x26000x4000 mm does not fit 256x256x256 (1.0 = 1 m here: add units(\"mm\"))"), "{}", b.line);
        // a part that really is in metres still gets the fix, and keeps its verdict
        let b = brief("b = box(0.02, 0.02, 0.01) | align_z0()", "a1");
        assert!(b.ok, "{}", b.line);
        assert_eq!(b.line, format!("PRINT a1/pla: fix: {fix}; ok"));
        // a set unit, even metres, gives no fix; only a huge part in metres names units("mm")
        let b = brief("units(\"m\")\nb = box(0.02, 0.02, 0.01) | align_z0()", "a1");
        assert_eq!((b.line.as_str(), b.fix.is_none()), ("PRINT a1/pla: ok", true));
        let b = brief("units(\"m\")\nt = plaque(70, 26, t=3, border=2)", "a1");
        assert!(b.line.starts_with("PRINT a1/pla: ") && !b.line.contains("fix:"), "{}", b.line);
        assert!(b.line.contains("(1.0 = 1 m here: add units(\"mm\"))"), "{}", b.line);
        let b = brief("units(\"mm\")\nb = box(3000, 20, 10) | align_z0()", "a1");
        assert!(b.line.contains("3000x20x10 mm does not fit 256x256x256 (scale down or split)"), "{}", b.line);
    }
}
