//! Print plates: `arrange()` packs a scene's printable objects onto printer beds, `copies()` adds
//! copies of a part to print, and the plate geometry that `.bambu.3mf` export and `.3mf` import
//! share.
//!
//! An object is what a slicer gets as one object: a part, all parts of one `group()` (they move
//! together), or an instance. Its footprint is the bounding box of its XY projection. Objects keep
//! their orientation (the same face stays down); one may turn 90 degrees about z when that packs
//! better. Packing is MaxRects with the bottom-left rule: largest footprint first, each into the
//! first plate with room, a new plate when none has. Every plate's layout is then centred on its
//! bed and every object stands on z = 0. `gap` is kept between objects and from the bed edge; on a
//! multi-colour plate the back-left corner ([`TOWER_ZONE_MM`] square) stays free for the prime
//! tower, where Bambu Studio and OrcaSlicer put it.
//!
//! Scene coordinates: plate `n` is centred on x = `(n - 1) * (bed width + 20 mm)`, y = 0, so the
//! plates sit side by side, as `load()` lays out a multi-plate project. The `.bambu.3mf` writer
//! puts each object on the plate it stands over, at the slicer's plate grid offset
//! ([`plate_origin`]).

use crate::instancing::Trs;
use crate::math::{Aabb, Vec3};
use crate::mesh::PolyMesh;
use crate::scene::{Scene, SceneError};
use std::sync::Arc;

/// Space kept between objects and from the bed edge (mm) when `gap=` is not given.
pub const DEFAULT_GAP_MM: f64 = 5.0;
/// Printer whose bed is used when neither `bed=` nor `printer=` is given.
pub const DEFAULT_PRINTER: &str = "a1";
/// Most copies one `copies()` call makes.
pub const MAX_COPIES: usize = 500;
/// Side (mm) of the back-left corner kept free for the prime tower on multi-colour plates.
pub const TOWER_ZONE_MM: f64 = 60.0;
/// Zip entry of a `.bambu.3mf` that records the layout (JSON); slicers ignore it.
pub const LAYOUT_CONFIG: &str = "Metadata/codesculpt_layout.config";

/// Printable bed (width, depth in mm) of common FDM printers by short name. The same numbers as
/// `build_volume_mm` in codesculpt-print's printer profiles (a test there keeps them in step).
pub const PRINTER_BEDS: &[(&str, f64, f64)] = &[
    ("a1", 256.0, 256.0),
    ("a1_mini", 180.0, 180.0),
    ("a2l", 330.0, 320.0),
    ("p1s", 256.0, 256.0),
    ("p1p", 256.0, 256.0),
    ("x1c", 256.0, 256.0),
    ("x1e", 256.0, 256.0),
    ("h2d", 325.0, 320.0),
    ("h2d_dual", 300.0, 320.0),
    ("mk4s", 250.0, 210.0),
    ("core_one", 250.0, 220.0),
    ("xl", 360.0, 360.0),
    ("k1c", 220.0, 220.0),
    ("k2_plus", 350.0, 350.0),
    ("kobra_3_v2", 255.0, 255.0),
    ("voron_24_250", 250.0, 250.0),
    ("voron_24_300", 300.0, 300.0),
    ("voron_24_350", 350.0, 350.0),
];

const EPS: f64 = 1e-9;

fn num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// `(short name, width, depth)` of a printer: `a1`, `A1 mini`, `Bambu Lab P1S`,
/// `Bambu Lab A1 0.4 nozzle`, `mk4` ...
pub fn printer_bed(name: &str) -> Option<(&'static str, f64, f64)> {
    let mut k: String = name.trim().to_ascii_lowercase().chars().map(|c| if matches!(c, '-' | ' ' | '/') { '_' } else { c }).collect();
    for prefix in ["bambu_lab_", "bambu_", "prusa_", "creality_", "anycubic_"] {
        if let Some(rest) = k.strip_prefix(prefix) {
            k = rest.to_string();
        }
    }
    // slicer preset names end in the nozzle: "a1_0.4_nozzle"
    if let Some(i) = k.find("_0.") {
        k.truncate(i);
    }
    let id = match k.as_str() {
        "a1mini" => "a1_mini",
        "x1" | "x1_carbon" => "x1c",
        "h2d_single" => "h2d",
        "mk4" => "mk4s",
        "coreone" => "core_one",
        "k2plus" => "k2_plus",
        "kobra3_v2" | "kobra3v2" | "kobra_3v2" => "kobra_3_v2",
        "voron_2.4_250" | "voron24_250" => "voron_24_250",
        "voron_2.4_300" | "voron24_300" => "voron_24_300",
        "voron_2.4_350" | "voron24_350" => "voron_24_350",
        other => other,
    };
    PRINTER_BEDS.iter().find(|(n, ..)| *n == id).copied()
}

/// Short names [`printer_bed`] knows, for error messages.
pub fn printer_names() -> String {
    PRINTER_BEDS.iter().map(|(n, ..)| *n).collect::<Vec<_>>().join(", ")
}

/// The plates a scene was arranged for (sizes in mm).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// printable width and depth
    pub bed: (f64, f64),
    /// short printer name when the bed came from one, for messages
    pub printer: Option<String>,
    /// space kept between objects and from the bed edge
    pub gap: f64,
}

impl Layout {
    /// Scene x distance from one plate's centre to the next.
    pub fn step(&self) -> f64 {
        self.bed.0 + crate::import_3mf::PLATE_GAP_MM
    }

    /// Scene x of plate `n`'s centre (1-based; y is 0).
    pub fn plate_centre_x(&self, n: usize) -> f64 {
        n.saturating_sub(1) as f64 * self.step()
    }

    /// The plate (1-based) an object centred at scene x `x` (mm) stands over.
    pub fn plate_of(&self, x: f64) -> usize {
        let k = (x / self.step()).round();
        if k.is_finite() && k > 0.0 {
            k as usize + 1
        } else {
            1
        }
    }

    /// `a1 256x256` or `bed 200x180`.
    pub fn label(&self) -> String {
        let size = format!("{}x{}", num(self.bed.0), num(self.bed.1));
        match &self.printer {
            Some(p) => format!("{p} {size}"),
            None => format!("bed {size}"),
        }
    }

    /// The [`LAYOUT_CONFIG`] text.
    pub fn to_config(&self, plates: usize) -> String {
        serde_json::json!({
            "bed": [self.bed.0, self.bed.1],
            "printer": self.printer,
            "gap": self.gap,
            "plates": plates,
            "plate_gap": crate::import_3mf::PLATE_GAP_MM,
        })
        .to_string()
    }

    /// Read [`LAYOUT_CONFIG`] text.
    pub fn from_config(text: &str) -> Option<Layout> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        let bed = v.get("bed")?.as_array()?;
        let (w, d) = (bed.first()?.as_f64()?, bed.get(1)?.as_f64()?);
        (w > 0.0 && d > 0.0).then(|| Layout {
            bed: (w, d),
            printer: v.get("printer").and_then(|p| p.as_str()).map(str::to_string),
            gap: v.get("gap").and_then(serde_json::Value::as_f64).unwrap_or(DEFAULT_GAP_MM),
        })
    }
}

/// What a scene asks of the slicer beyond geometry (`Scene::slicer`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlicerPlan {
    /// the plates `arrange()` laid the scene out on
    pub layout: Option<Layout>,
    /// per-part slicer settings (`| print(...)`), by part or instance name
    pub settings: std::collections::BTreeMap<String, crate::bambu::ObjectSettings>,
    /// filament swaps by height for the whole plate (`layer_colors([...])`)
    pub layer_colors: Option<crate::fab::layer_colors::LayerColors>,
}

/// Columns of Bambu Studio / OrcaSlicer's plate grid for `count` plates
/// (`PartPlateList::compute_colum_count`).
pub fn plate_cols(count: usize) -> usize {
    let root = (count.max(1) as f64).sqrt();
    let r = root.round();
    (if root > r { r as usize + 1 } else { r as usize }).max(1)
}

/// Where plate `n` (1-based) of `count` sits in Bambu Studio / OrcaSlicer coordinates: plates
/// fill a grid of [`plate_cols`] columns, `(col, -row) * 1.2 * bed` (`compute_shape_position`).
pub fn plate_origin(n: usize, count: usize, bed: (f64, f64)) -> (f64, f64) {
    let cols = plate_cols(count);
    let i = n.saturating_sub(1);
    let (row, col) = (i / cols, i % cols);
    (col as f64 * bed.0 * 1.2, -(row as f64) * bed.1 * 1.2)
}

// ------------------------------------------------------------------------------------ packing

/// Axis-aligned rectangle on a bed (mm, origin at the front-left corner).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub d: f64,
}

impl Rect {
    fn x1(&self) -> f64 {
        self.x + self.w
    }
    fn y1(&self) -> f64 {
        self.y + self.d
    }
    /// The interiors overlap.
    pub fn overlaps(&self, o: &Rect) -> bool {
        self.x < o.x1() - EPS && o.x < self.x1() - EPS && self.y < o.y1() - EPS && o.y < self.y1() - EPS
    }
    fn contains(&self, o: &Rect) -> bool {
        o.x >= self.x - EPS && o.y >= self.y - EPS && o.x1() <= self.x1() + EPS && o.y1() <= self.y1() + EPS
    }
    fn grown(&self, by: f64) -> Rect {
        Rect { x: self.x - by, y: self.y - by, w: self.w + 2.0 * by, d: self.d + 2.0 * by }
    }
}

/// One footprint to pack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PackItem {
    pub w: f64,
    pub d: f64,
    /// may turn 90 degrees
    pub turn: bool,
}

/// Packing inputs (mm).
#[derive(Clone, Debug)]
pub struct PackOpts<'a> {
    pub bed: (f64, f64),
    /// space between footprints and from the bed edge
    pub gap: f64,
    /// areas no plate may use (the prime tower corner)
    pub keep_out: &'a [Rect],
    /// areas already used, per plate (index 0 = the first plate packed)
    pub taken: &'a [Vec<Rect>],
}

/// Where [`pack`] put one footprint.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Placed {
    /// plate, counting from 0 (the first plate packed)
    pub plate: usize,
    /// front-left corner of the footprint on the bed
    pub x: f64,
    pub y: f64,
    /// turned 90 degrees about z
    pub rotated: bool,
    /// larger than the bed: alone on its plate, centred, hanging over the edge
    pub oversize: bool,
}

/// One plate's free space (MaxRects).
struct Bin {
    free: Vec<Rect>,
    /// holds one object too big to share (no more items)
    closed: bool,
}

impl Bin {
    fn new(area: Rect, blocked: &[Rect]) -> Bin {
        let mut b = Bin { free: vec![area], closed: false };
        for r in blocked {
            b.occupy(*r);
        }
        b
    }

    /// Bottom-left position for a `w x d` item (or turned): lowest top edge, then leftmost.
    fn find(&self, w: f64, d: f64, turn: bool) -> Option<(f64, f64, bool)> {
        let mut best: Option<(f64, f64, f64, f64, bool)> = None; // (top, x, x, y, turned)
        let orients: &[(f64, f64, bool)] = if turn && (w - d).abs() > EPS { &[(w, d, false), (d, w, true)] } else { &[(w, d, false)] };
        for &(iw, id, t) in orients {
            for f in &self.free {
                if iw <= f.w + EPS && id <= f.d + EPS {
                    let top = f.y + id;
                    let better = match best {
                        None => true,
                        Some((bt, bx, ..)) => top < bt - EPS || ((top - bt).abs() <= EPS && f.x < bx - EPS),
                    };
                    if better {
                        best = Some((top, f.x, f.x, f.y, t));
                    }
                }
            }
        }
        best.map(|(_, _, x, y, t)| (x, y, t))
    }

    /// Mark `u` used: split every free rectangle it overlaps, then drop contained ones.
    fn occupy(&mut self, u: Rect) {
        let mut next: Vec<Rect> = Vec::with_capacity(self.free.len() + 4);
        for f in &self.free {
            if !f.overlaps(&u) {
                next.push(*f);
                continue;
            }
            if u.x > f.x + EPS {
                next.push(Rect { x: f.x, y: f.y, w: u.x - f.x, d: f.d });
            }
            if u.x1() < f.x1() - EPS {
                next.push(Rect { x: u.x1(), y: f.y, w: f.x1() - u.x1(), d: f.d });
            }
            if u.y > f.y + EPS {
                next.push(Rect { x: f.x, y: f.y, w: f.w, d: u.y - f.y });
            }
            if u.y1() < f.y1() - EPS {
                next.push(Rect { x: f.x, y: u.y1(), w: f.w, d: f.y1() - u.y1() });
            }
        }
        let mut keep = vec![true; next.len()];
        for i in 0..next.len() {
            for j in 0..next.len() {
                if i != j && keep[j] && next[j].contains(&next[i]) && (!next[i].contains(&next[j]) || j < i) {
                    keep[i] = false;
                    break;
                }
            }
        }
        self.free = next.into_iter().zip(keep).filter_map(|(r, k)| k.then_some(r)).collect();
    }
}

/// Pack footprints onto as few plates as possible, filling plate 0 first; each plate's layout is
/// centred on the bed. Deterministic: the same input gives the same layout.
pub fn pack(items: &[PackItem], o: &PackOpts) -> Vec<Placed> {
    let (bw, bd) = o.bed;
    let (g, m) = (o.gap.max(0.0), o.gap.max(0.0));
    // bin coordinates: the bed less the margin; every footprint (and obstacle) grows by the gap
    // on its right and back, so neighbours keep `gap` apart and the last one ends at the margin
    let area = Rect { x: 0.0, y: 0.0, w: bw - 2.0 * m + g, d: bd - 2.0 * m + g };
    let to_bin = |r: &Rect| Rect { x: r.x - m, y: r.y - m, w: r.w + g, d: r.d + g };
    let blocked = |k: usize| -> Vec<Rect> { o.keep_out.iter().chain(o.taken.get(k).into_iter().flatten()).map(to_bin).collect() };
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        let (ia, ib) = (items[a], items[b]);
        (ib.w * ib.d).total_cmp(&(ia.w * ia.d)).then(ib.w.max(ib.d).total_cmp(&ia.w.max(ia.d))).then(a.cmp(&b))
    });
    let mut bins: Vec<Bin> = Vec::new();
    let mut out = vec![Placed::default(); items.len()];
    for &i in &order {
        let it = items[i];
        let (iw, id) = (it.w + g, it.d + g);
        let mut placed = false;
        for (k, bin) in bins.iter_mut().enumerate() {
            if bin.closed {
                continue;
            }
            if let Some((x, y, t)) = bin.find(iw, id, it.turn) {
                bin.occupy(Rect { x, y, w: if t { id } else { iw }, d: if t { iw } else { id } });
                out[i] = Placed { plate: k, x: x + m, y: y + m, rotated: t, oversize: false };
                placed = true;
                break;
            }
        }
        while !placed {
            let k = bins.len();
            let blk = blocked(k);
            let has_taken = o.taken.get(k).is_some_and(|t| !t.is_empty());
            let mut bin = Bin::new(area, &blk);
            if let Some((x, y, t)) = bin.find(iw, id, it.turn) {
                bin.occupy(Rect { x, y, w: if t { id } else { iw }, d: if t { iw } else { id } });
                out[i] = Placed { plate: k, x: x + m, y: y + m, rotated: t, oversize: false };
                placed = true;
            } else if !has_taken {
                // too big to share a plate: alone, centred, turned if only that way fits the bed
                let fits = |w: f64, d: f64| w <= bw + EPS && d <= bd + EPS;
                let t = it.turn && !fits(it.w, it.d) && fits(it.d, it.w);
                let (fw, fd) = if t { (it.d, it.w) } else { (it.w, it.d) };
                out[i] = Placed { plate: k, x: (bw - fw) / 2.0, y: (bd - fd) / 2.0, rotated: t, oversize: !fits(fw, fd) };
                bin.closed = true;
                placed = true;
            }
            bins.push(bin);
        }
    }
    // centre each shared plate's layout on the bed, unless that would crowd what must stay free
    for (k, bin) in bins.iter().enumerate() {
        if bin.closed {
            continue;
        }
        let on: Vec<usize> = (0..items.len()).filter(|&i| out[i].plate == k).collect();
        let rect = |i: usize, dx: f64, dy: f64| {
            let (p, it) = (out[i], items[i]);
            let (w, d) = if p.rotated { (it.d, it.w) } else { (it.w, it.d) };
            Rect { x: p.x + dx, y: p.y + dy, w, d }
        };
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &i in &on {
            let r = rect(i, 0.0, 0.0);
            (x0, y0, x1, y1) = (x0.min(r.x), y0.min(r.y), x1.max(r.x1()), y1.max(r.y1()));
        }
        if on.is_empty() {
            continue;
        }
        let (sx, sy) = (bw / 2.0 - (x0 + x1) / 2.0, bd / 2.0 - (y0 + y1) / 2.0);
        let walls: Vec<Rect> = o.keep_out.iter().chain(o.taken.get(k).into_iter().flatten()).map(|r| r.grown(g - EPS)).collect();
        // all the way to the centre, else as far towards it as stays clear (the packed spot always is)
        const STEPS: [f64; 5] = [1.0, 0.75, 0.5, 0.25, 0.0];
        let mut tries: Vec<(f64, f64)> = STEPS.iter().flat_map(|&fx| STEPS.iter().map(move |&fy| (fx, fy))).collect();
        tries.sort_by(|a, b| (b.0 + b.1).total_cmp(&(a.0 + a.1)));
        for (dx, dy) in tries.into_iter().map(|(fx, fy)| (fx * sx, fy * sy)) {
            if on.iter().all(|&i| walls.iter().all(|w| !w.overlaps(&rect(i, dx, dy)))) {
                for &i in &on {
                    out[i].x += dx;
                    out[i].y += dy;
                }
                break;
            }
        }
    }
    out
}

// ------------------------------------------------------------------------------------ scene

/// `arrange()` options (sizes in mm).
#[derive(Clone, Debug)]
pub struct ArrangeOpts {
    pub bed: (f64, f64),
    /// short printer name the bed came from, for messages
    pub printer: Option<String>,
    pub gap: f64,
    /// number of the first plate to fill (1-based)
    pub first_plate: usize,
    /// let objects turn 90 degrees
    pub rotate: bool,
    /// part or group names to arrange; `None` = every object
    pub only: Option<Vec<String>>,
    /// keep the prime tower corner free; `None` = when the scene has 2+ colours
    pub tower: Option<bool>,
}

impl Default for ArrangeOpts {
    fn default() -> Self {
        let (name, w, d) = printer_bed(DEFAULT_PRINTER).unwrap_or((DEFAULT_PRINTER, 256.0, 256.0));
        ArrangeOpts { bed: (w, d), printer: Some(name.to_string()), gap: DEFAULT_GAP_MM, first_plate: 1, rotate: true, only: None, tower: None }
    }
}

/// One slicer object of the scene: its key (group or name), member nodes and bounds (mm).
struct Object {
    key: String,
    members: Vec<String>,
    bb: Aabb,
    turn: bool,
}

fn objects(scene: &Scene, mm: f64) -> Vec<Object> {
    let mut out: Vec<Object> = Vec::new();
    for node in scene.placed_nodes() {
        let key = node.group.unwrap_or(node.name).to_string();
        let b = node.trs.transform_aabb(node.mesh.aabb());
        if !b.is_valid() {
            continue;
        }
        let bb = Aabb { min: b.min * mm, max: b.max * mm };
        let turn = !node.trs.is_nonuniform_scale();
        match out.iter_mut().find(|o| o.key == key) {
            Some(o) => {
                o.members.push(node.name.to_string());
                o.bb.include(bb.min);
                o.bb.include(bb.max);
                o.turn &= turn;
            }
            None => out.push(Object { key, members: vec![node.name.to_string()], bb, turn }),
        }
    }
    out
}

/// Turn `mesh` a quarter turn (90 degrees counter-clockwise) about the vertical line through `c`.
fn quarter_turn(mesh: &mut PolyMesh, c: Vec3) {
    const R: [[f64; 3]; 3] = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    for v in &mut mesh.verts {
        let (x, y) = (v.x - c.x, v.y - c.y);
        v.x = c.x - y;
        v.y = c.y + x;
    }
    let back = Vec3::new(-c.x, -c.y, -c.z);
    for s in &mut mesh.surfaces {
        *s = s.translated(back).rotated_mat3(&R).translated(c);
    }
}

/// Move one placed node: a quarter turn about `c` (if `turn`), then by `delta` (model units).
fn move_node(scene: &mut Scene, name: &str, c: Vec3, delta: Vec3, turn: bool) -> Result<(), SceneError> {
    if let Ok(arc) = scene.get_part(name) {
        let arc = Arc::clone(arc);
        let certs = scene.part_certificates_for_arc(name, &arc);
        let consumed = scene.is_consumed_operand(name);
        let mut m = (*arc).clone();
        if turn {
            quarter_turn(&mut m, c);
        }
        m.translate(delta);
        // a rigid move keeps the part's manifold and self-intersection certificates
        scene.set_part_certified(name, m, certs)?;
        if consumed {
            scene.mark_consumed_operand(name);
        }
        return Ok(());
    }
    let inst = scene.instance_node_mut(name).ok_or_else(|| SceneError::OpFailed(format!("arrange: no part or instance '{name}'")))?;
    if turn {
        // p' = Rz (p - c) + c + delta
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let outer = Trs { translation: [c.x + c.y + delta.x, c.y - c.x + delta.y, delta.z], rotation: [0.0, 0.0, h, h], scale: [1.0, 1.0, 1.0] };
        inst.trs = outer.compose(&inst.trs).ok_or_else(|| SceneError::OpFailed(format!("arrange: cannot turn instance '{name}'")))?;
    } else {
        for (t, d) in inst.trs.translation.iter_mut().zip([delta.x, delta.y, delta.z]) {
            *t += d;
        }
    }
    Ok(())
}

/// What [`arrange`] did.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrangeReport {
    /// `arrange: 7 parts on 2 plates (a1 256x256): plate 1 5 parts 82%, plate 2 2 parts 30%`
    pub line: String,
    /// number of the last plate used
    pub last_plate: usize,
}

/// Lay the scene's objects out on plates (see the module docs) and record the layout in
/// `scene.slicer.layout`.
pub fn arrange(scene: &mut Scene, o: &ArrangeOpts) -> Result<ArrangeReport, SceneError> {
    let fail = |m: String| SceneError::OpFailed(format!("arrange: {m}"));
    let (bw, bd) = o.bed;
    if !(bw.is_finite() && bd.is_finite() && bw > 0.0 && bd > 0.0) {
        return Err(fail(format!("bed must be a positive size in mm (got {bw}x{bd})")));
    }
    if !o.gap.is_finite() || o.gap < 0.0 || 2.0 * o.gap >= bw.min(bd) {
        return Err(fail(format!("gap must be at least 0 mm and smaller than half the bed (got {})", o.gap)));
    }
    if o.first_plate == 0 {
        return Err(fail("plates count from 1".into()));
    }
    let mm = scene.unit.meters_per_unit() * 1000.0;
    let all = objects(scene, mm);
    if all.is_empty() {
        return Err(fail("nothing to arrange (no parts)".into()));
    }
    let mut chosen = vec![o.only.is_none(); all.len()];
    for name in o.only.iter().flatten() {
        let i = all.iter().position(|ob| ob.key == *name || ob.members.contains(name)).ok_or_else(|| {
            let names: Vec<&str> = all.iter().map(|ob| ob.key.as_str()).take(12).collect();
            fail(format!("no part or group '{name}' (objects: {})", names.join(", ")))
        })?;
        chosen[i] = true;
    }
    let layout = Layout { bed: o.bed, printer: o.printer.clone(), gap: o.gap };
    // objects left out stay where they are and keep their space on the plate they stand over
    let was = scene.slicer.layout.clone().unwrap_or_else(|| layout.clone());
    let mut taken: Vec<Vec<Rect>> = Vec::new();
    for ob in all.iter().zip(&chosen).filter(|(_, c)| !**c).map(|(ob, _)| ob) {
        let n = was.plate_of(ob.bb.center().x);
        if n < o.first_plate {
            continue;
        }
        let k = n - o.first_plate;
        if taken.len() <= k {
            taken.resize(k + 1, Vec::new());
        }
        let (x, y) = (ob.bb.min.x - was.plate_centre_x(n) + bw / 2.0, ob.bb.min.y + bd / 2.0);
        let s = ob.bb.size();
        taken[k].push(Rect { x, y, w: s.x, d: s.y });
    }
    // multi-colour plates keep the back-left corner for the prime tower
    let mut colours: Vec<String> = Vec::new();
    for node in scene.placed_nodes() {
        let c = crate::bambu::part_slot_colour(node.mesh);
        if !colours.contains(&c) {
            colours.push(c);
        }
    }
    let tower = o.tower.unwrap_or(colours.len() > 1 || !scene.bambu_changes.is_empty() || scene.slicer.layer_colors.is_some());
    let keep_out: Vec<Rect> = if tower && bw > 2.0 * TOWER_ZONE_MM && bd > 2.0 * TOWER_ZONE_MM {
        vec![Rect { x: 0.0, y: bd - TOWER_ZONE_MM, w: TOWER_ZONE_MM, d: TOWER_ZONE_MM }]
    } else {
        Vec::new()
    };
    let picked: Vec<usize> = (0..all.len()).filter(|&i| chosen[i]).collect();
    let items: Vec<PackItem> = picked
        .iter()
        .map(|&i| {
            let s = all[i].bb.size();
            PackItem { w: s.x, d: s.y, turn: o.rotate && all[i].turn }
        })
        .collect();
    // a prime tower needs one layer height per plate (Bambu Studio / OrcaSlicer refuse to slice
    // otherwise): objects with their own `print(layer=)` get plates of their own
    let layer_of = |i: usize| -> Option<f64> {
        let mut st = crate::bambu::ObjectSettings::default();
        for m in &all[i].members {
            if let Some(s) = scene.slicer.settings.get(m) {
                st.merge(s);
            }
        }
        st.layer
    };
    let mut layers: Vec<Option<f64>> = picked.iter().map(|&i| layer_of(i)).collect();
    if !tower {
        layers.iter_mut().for_each(|l| *l = None);
    }
    let mut kinds: Vec<Option<f64>> = layers.clone();
    kinds.sort_by(|a, b| a.unwrap_or(0.0).total_cmp(&b.unwrap_or(0.0)).then(a.is_some().cmp(&b.is_some())));
    kinds.dedup();
    let mut placed = vec![Placed::default(); items.len()];
    let mut next = 0usize;
    for kind in kinds {
        let idx: Vec<usize> = (0..items.len()).filter(|&j| layers[j] == kind).collect();
        let sub: Vec<PackItem> = idx.iter().map(|&j| items[j]).collect();
        let sub_taken = taken.get(next..).unwrap_or(&[]);
        let got = pack(&sub, &PackOpts { bed: o.bed, gap: o.gap, keep_out: &keep_out, taken: sub_taken });
        let used = got.iter().map(|p| p.plate + 1).max().unwrap_or(0);
        for (&j, mut p) in idx.iter().zip(got) {
            p.plate += next;
            placed[j] = p;
        }
        next += used;
    }
    for (j, &i) in picked.iter().enumerate() {
        let (p, ob, it) = (placed[j], &all[i], items[j]);
        let (w, d) = if p.rotated { (it.d, it.w) } else { (it.w, it.d) };
        let plate = o.first_plate + p.plate;
        let target = (p.x + w / 2.0 - bw / 2.0 + layout.plate_centre_x(plate), p.y + d / 2.0 - bd / 2.0);
        let c = ob.bb.center();
        let delta = Vec3::new(target.0 - c.x, target.1 - c.y, -ob.bb.min.z) * (1.0 / mm);
        let c_units = c * (1.0 / mm);
        for name in &ob.members {
            move_node(scene, name, c_units, delta, p.rotated)?;
        }
    }
    scene.slicer.layout = Some(layout.clone());
    // report
    let plates = placed.iter().map(|p| p.plate + 1).max().unwrap_or(1);
    let per: Vec<String> = (0..plates)
        .filter_map(|k| {
            let on: Vec<usize> = (0..items.len()).filter(|&j| placed[j].plate == k).collect();
            if on.is_empty() {
                return None;
            }
            let area: f64 = on.iter().map(|&j| items[j].w * items[j].d).sum();
            let n = on.len();
            Some(format!("plate {} {n} part{} {:.0}%", o.first_plate + k, if n == 1 { "" } else { "s" }, 100.0 * area / (bw * bd)))
        })
        .collect();
    let n = items.len();
    let mut line = format!(
        "arrange: {n} part{} on {plates} plate{} ({}): {}",
        if n == 1 { "" } else { "s" },
        if plates == 1 { "" } else { "s" },
        layout.label(),
        per.join(", ")
    );
    let big: Vec<String> = picked
        .iter()
        .zip(&placed)
        .filter(|(_, p)| p.oversize)
        .map(|(&i, _)| {
            let s = all[i].bb.size();
            format!("'{}' {}x{} mm", all[i].key, num(s.x), num(s.y))
        })
        .collect();
    if !big.is_empty() {
        line.push_str(&format!("; larger than the bed: {}", big.join(", ")));
    }
    if !keep_out.is_empty() {
        line.push_str("; back-left corner kept for the prime tower");
    }
    Ok(ArrangeReport { line, last_plate: o.first_plate + plates - 1 })
}

/// Re-arrange every object for another bed (the slicer's printer), keeping gap and printer label
/// rules of the scene's layout. Used by `codesculpt slice --printer`.
pub fn rearrange_for(scene: &mut Scene, bed: (f64, f64), printer: Option<String>) -> Result<ArrangeReport, SceneError> {
    let gap = scene.slicer.layout.as_ref().map_or(DEFAULT_GAP_MM, |l| l.gap);
    arrange(scene, &ArrangeOpts { bed, printer, gap, ..ArrangeOpts::default() })
}

/// `copies(part, n)`: print `part` (with every part of its `group()`, or a group by name) `n`
/// times in all. The `n - 1` copies are instances named `part_2`, `part_3` ... (a set
/// `part_copies` per part; a grouped copy is group `group_2` ...), laid in a grid beside the
/// original; `arrange()` then packs them. They copy the part's geometry, colour and print settings
/// as they are now. `n = 1` removes earlier copies. Returns `n`.
pub fn copies(scene: &mut Scene, name: &str, n: usize, gap_mm: f64) -> Result<usize, SceneError> {
    let fail = |m: String| SceneError::OpFailed(format!("copies: {m}"));
    if n == 0 || n > MAX_COPIES {
        return Err(fail(format!("n must be 1 to {MAX_COPIES} (got {n})")));
    }
    let (key, grouped) = match scene.get_part(name) {
        Ok(_) => match scene.part_group(name) {
            Some(g) => (g.to_string(), true),
            None => (name.to_string(), false),
        },
        Err(_) => (name.to_string(), true),
    };
    let members: Vec<String> = if grouped {
        scene.part_names().into_iter().filter(|p| scene.part_group(p) == Some(key.as_str())).collect()
    } else {
        vec![key.clone()]
    };
    if members.is_empty() {
        let parts = scene.part_names();
        return Err(fail(format!("no part or group '{name}' (parts: {})", parts.iter().take(12).cloned().collect::<Vec<_>>().join(", "))));
    }
    // earlier copies of these parts go first
    for m in &members {
        let set = format!("{m}_copies");
        let old: Vec<String> = scene.instance_set_mut(&set).map(|l| l.iter().map(|i| i.name.clone()).collect()).unwrap_or_default();
        if scene.has_instance_set(&set) {
            scene.remove_part(&set)?;
        }
        for o in old {
            scene.slicer.settings.remove(&o);
        }
    }
    if n == 1 {
        return Ok(1);
    }
    let taken: Vec<String> = scene.placed_nodes().map(|nd| nd.name.to_string()).collect();
    for m in &members {
        if let Some(clash) = (2..=n).map(|k| format!("{m}_{k}")).find(|c| taken.contains(c)) {
            return Err(fail(format!("'{clash}' already exists; rename it or the part")));
        }
    }
    let mut bb = Aabb::empty();
    for m in &members {
        let b = scene.get_part(m)?.aabb();
        bb.include(b.min);
        bb.include(b.max);
    }
    let g = gap_mm / (scene.unit.meters_per_unit() * 1000.0);
    let s = bb.size();
    let cols = (n as f64).sqrt().ceil() as usize;
    let offsets: Vec<Vec3> = (1..n).map(|k| Vec3::new((k % cols) as f64 * (s.x + g), -((k / cols) as f64) * (s.y + g), 0.0)).collect();
    for m in &members {
        let proto = (**scene.get_part(m)?).clone();
        let set = format!("{m}_copies");
        scene.add_instances(set.clone(), proto, offsets.iter().map(|&t| Trs::from_translation(t)).collect(), None)?;
        if let Some(list) = scene.instance_set_mut(&set) {
            for (j, inst) in list.iter_mut().enumerate() {
                inst.name = format!("{m}_{}", j + 2);
                inst.group = grouped.then(|| format!("{key}_{}", j + 2));
            }
        }
        if let Some(st) = scene.slicer.settings.get(m).cloned() {
            for k in 2..=n {
                scene.slicer.settings.insert(format!("{m}_{k}"), st.clone());
            }
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts<'a>(bed: (f64, f64), gap: f64, keep_out: &'a [Rect], taken: &'a [Vec<Rect>]) -> PackOpts<'a> {
        PackOpts { bed, gap, keep_out, taken }
    }

    fn rects(items: &[PackItem], placed: &[Placed]) -> Vec<(usize, Rect)> {
        items
            .iter()
            .zip(placed)
            .map(|(it, p)| (p.plate, Rect { x: p.x, y: p.y, w: if p.rotated { it.d } else { it.w }, d: if p.rotated { it.w } else { it.d } }))
            .collect()
    }

    /// No two footprints on one plate closer than `gap`, all inside the bed less `gap`.
    fn check(items: &[PackItem], placed: &[Placed], bed: (f64, f64), gap: f64) {
        let r = rects(items, placed);
        for (i, (pi, a)) in r.iter().enumerate() {
            assert!(a.x >= gap - 1e-6 && a.y >= gap - 1e-6 && a.x1() <= bed.0 - gap + 1e-6 && a.y1() <= bed.1 - gap + 1e-6, "item {i} {a:?} leaves the bed");
            for (pj, b) in r.iter().skip(i + 1) {
                if pi == pj {
                    assert!(!a.grown(gap / 2.0 - 1e-6).overlaps(&b.grown(gap / 2.0 - 1e-6)), "{a:?} and {b:?} closer than {gap}");
                }
            }
        }
    }

    #[test]
    fn tiles_pack_in_rows_centred_and_spill_to_a_second_plate() {
        let tiles = vec![PackItem { w: 50.0, d: 50.0, turn: true }; 12];
        let p = pack(&tiles, &opts((256.0, 256.0), 5.0, &[], &[]));
        check(&tiles, &p, (256.0, 256.0), 5.0);
        // 4 x 4 = 16 fit one plate (4 * 55 - 5 = 215 <= 246)
        assert!(p.iter().all(|x| x.plate == 0 && !x.rotated));
        let (x0, x1) = p.iter().fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q.x), a.1.max(q.x + 50.0)));
        assert!(((x0 + x1) / 2.0 - 128.0).abs() < 1e-6, "centred: {x0}..{x1}");
        let many = vec![PackItem { w: 50.0, d: 50.0, turn: true }; 20];
        let q = pack(&many, &opts((256.0, 256.0), 5.0, &[], &[]));
        check(&many, &q, (256.0, 256.0), 5.0);
        assert_eq!(q.iter().filter(|x| x.plate == 0).count(), 16);
        assert_eq!(q.iter().filter(|x| x.plate == 1).count(), 4);
    }

    #[test]
    fn long_parts_turn_and_big_parts_get_their_own_plate() {
        let items = [PackItem { w: 20.0, d: 200.0, turn: true }, PackItem { w: 300.0, d: 40.0, turn: true }, PackItem { w: 240.0, d: 30.0, turn: false }];
        let p = pack(&items, &opts((256.0, 256.0), 5.0, &[], &[]));
        assert!(p[1].oversize && p[1].plate != p[0].plate, "{p:?}");
        assert!(p[0].rotated, "a tall part lies along x: {p:?}");
        assert!(!p[2].rotated);
        let shared: Vec<PackItem> = vec![items[0], items[2]];
        let q: Vec<Placed> = vec![p[0], p[2]];
        check(&shared, &q, (256.0, 256.0), 5.0);
    }

    #[test]
    fn keep_out_and_taken_space_stay_free_and_packing_is_deterministic() {
        let items: Vec<PackItem> = (0..30).map(|i| PackItem { w: 10.0 + (i * 7 % 23) as f64, d: 8.0 + (i * 11 % 17) as f64, turn: true }).collect();
        let keep = [Rect { x: 0.0, y: 186.0, w: 70.0, d: 70.0 }];
        let taken = vec![vec![Rect { x: 150.0, y: 20.0, w: 60.0, d: 60.0 }]];
        let o = opts((256.0, 256.0), 5.0, &keep, &taken);
        let p = pack(&items, &o);
        check(&items, &p, (256.0, 256.0), 5.0);
        for (plate, r) in rects(&items, &p) {
            assert!(!r.overlaps(&keep[0].grown(4.99)), "{r:?} in the tower corner");
            if plate == 0 {
                assert!(!r.overlaps(&taken[0][0].grown(4.99)), "{r:?} on a taken spot");
            }
        }
        assert_eq!(p, pack(&items, &o));
    }

    #[test]
    fn plate_grid_matches_bambu() {
        assert_eq!([1, 2, 3, 4, 5, 9, 10].map(plate_cols), [1, 2, 2, 2, 3, 3, 4]);
        assert_eq!(plate_origin(2, 2, (256.0, 256.0)), (307.2, 0.0));
        assert_eq!(plate_origin(3, 3, (256.0, 256.0)), (0.0, -307.2));
        let l = Layout { bed: (180.0, 180.0), printer: Some("a1_mini".into()), gap: 5.0 };
        assert_eq!((l.plate_of(0.0), l.plate_of(150.0), l.plate_of(200.0), l.plate_of(-40.0)), (1, 2, 2, 1));
        assert_eq!(Layout::from_config(&l.to_config(2)), Some(l));
        assert_eq!(printer_bed("Bambu Lab A1 mini 0.4 nozzle"), Some(("a1_mini", 180.0, 180.0)));
        assert_eq!(printer_bed("P1S").map(|b| b.0), Some("p1s"));
        assert_eq!(printer_bed("ender"), None);
    }
}
