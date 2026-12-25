//! Queryable analytic trimmed solid (planes + cylinders) retained across CSG cuts and STEP export
//! (upstream #887).
//!
//! An [`AnalyticSolid`] groups a mesh's faces by their exact analytic surface records and reports
//! per-surface areas and the solid's volume independently of the tessellation density. A value
//! is only called exact when the faces prove it: every cylinder patch is checked to be complete
//! (its tessellated area equals the area of its chords over its full height), and a closed-form
//! volume is only given for shapes where that formula holds (see [`AnalyticSolid::exact_volume`]).
#![warn(missing_docs)]

use crate::{CadError, Result};
use codesculpt_core::analytic::{ortho_ref_dir, AnalyticSurface};
use codesculpt_core::boolean::{boolean_op, BoolOp};
use codesculpt_core::math::Vec3;
use codesculpt_core::{PolyMesh, Unit};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};

/// Summary of one analytic surface (face group) of an [`AnalyticSolid`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnalyticFaceSummary {
    /// A planar face group.
    Plane {
        /// Index into the mesh's analytic surface records.
        surface_id: u32,
        /// A point on the plane.
        origin: [f64; 3],
        /// Outward unit normal of the faces.
        normal: [f64; 3],
        /// Number of mesh faces on this plane.
        mesh_face_count: usize,
        /// Face area: exact when the solid's volume is exact or the solid has no cylinders,
        /// otherwise the tessellated area (round holes in it are polygons).
        exact_area: f64,
    },
    /// A cylindrical face group (boss or bore).
    Cylinder {
        /// Index into the mesh's analytic surface records.
        surface_id: u32,
        /// A point on the cylinder axis.
        origin: [f64; 3],
        /// Unit axis direction.
        axis: [f64; 3],
        /// Exact radius.
        radius: f64,
        /// Exact diameter.
        diameter: f64,
        /// Axial extent of the faces.
        height: f64,
        /// `true` for an inward-facing surface (a bore), `false` for a boss or shaft.
        concave_bore: bool,
        /// Angle (degrees) the faces sweep round the axis when they form one complete band
        /// over `height` (360 for a full bore or boss); `None` when they do not (e.g. a bore that
        /// another cut breaks into), in which case `exact_area` is the tessellated area.
        arc_deg: Option<f64>,
        /// Number of mesh faces on this cylinder.
        mesh_face_count: usize,
        /// `arc * radius * height` for a complete band, else the tessellated area.
        exact_area: f64,
    },
    /// A cone, sphere or torus face group (recorded, not measured).
    OtherAnalytic {
        /// Index into the mesh's analytic surface records.
        surface_id: u32,
        /// `cone`, `sphere` or `torus`.
        surface_type: String,
        /// Number of mesh faces on this surface.
        mesh_face_count: usize,
    },
}

/// Consistency audit of an [`AnalyticSolid`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyticAudit {
    /// Every edge is shared by exactly two faces.
    pub watertight: bool,
    /// Edges shared by more than two faces.
    pub non_manifold_edges: usize,
    /// Number of analytic face groups.
    pub analytic_face_groups: usize,
    /// Faces without an analytic surface record.
    pub faceted_face_count: usize,
    /// Pairs of analytic surfaces that share a mesh edge.
    pub adjacency_pairs: usize,
    /// Exact volume, when the shape is one the closed form covers.
    pub exact_volume: Option<f64>,
    /// Volume of the tessellated mesh.
    pub mesh_volume: f64,
    /// `|mesh_volume - exact_volume| / exact_volume` in percent (the tessellation error).
    pub volume_delta_pct: Option<f64>,
    /// Sum of the face group areas (see [`AnalyticFaceSummary`] for when each is exact).
    pub exact_area: f64,
    /// Watertight, manifold and fully analytic: [`AnalyticSolid::export_step_strict`] will write it.
    pub step_ready: bool,
}

/// A solid whose analytic surface records (planes and cylinders) are compiled and queryable
/// independently of the polyhedral tessellation density.
#[derive(Debug, Clone)]
pub struct AnalyticSolid {
    mesh: PolyMesh,
    faces: Vec<AnalyticFaceSummary>,
    adjacency: Vec<(u32, u32)>,
    faceted_face_count: usize,
    exact_volume: Option<f64>,
    exact_area: f64,
}

/// What the faces of one cylinder surface record cover.
struct CylinderBand {
    /// Axial extent of the faces.
    height: f64,
    /// Swept angle (radians) when the faces form one complete band over `height`.
    arc: Option<f64>,
}

/// Measure the faces `fis` of a cylinder of `radius` about (`origin`, unit `axis`).
///
/// The band is complete when the faces' tessellated area equals `height` times the summed chord
/// lengths between the distinct angles of the vertices lying on the circle: either all the way
/// round (a full band, 2π) or round all but the widest gap (an open arc such as a fillet). A
/// band that another cut breaks into, or that stops short of `height` somewhere, has less area
/// and is not complete.
fn measure_cylinder(mesh: &PolyMesh, fis: &[usize], origin: Vec3, axis: Vec3, radius: f64) -> CylinderBand {
    let x = ortho_ref_dir(axis, None);
    let y = axis.cross(x).normalized();
    let mut t_min = f64::INFINITY;
    let mut t_max = f64::NEG_INFINITY;
    let mut angles = Vec::new();
    let on_circle = 1e-6 * radius.max(1.0);
    for &fi in fis {
        for &vi in &mesh.faces[fi].verts {
            let d = mesh.verts[vi] - origin;
            let t = d.dot(axis);
            t_min = t_min.min(t);
            t_max = t_max.max(t);
            let radial = d - axis * t;
            if (radial.len() - radius).abs() <= on_circle {
                angles.push(radial.dot(y).atan2(radial.dot(x)));
            }
        }
    }
    let height = if t_min.is_finite() && t_max.is_finite() { (t_max - t_min).max(0.0) } else { 0.0 };
    angles.sort_by(f64::total_cmp);
    angles.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
    if angles.len() < 2 || height <= 1e-12 {
        return CylinderBand { height, arc: None };
    }
    let mut gaps: Vec<f64> = angles.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.push(TAU - (angles[angles.len() - 1] - angles[0]));
    let chord = |g: f64| 2.0 * radius * (0.5 * g).sin();
    let widest = gaps.iter().copied().fold(0.0_f64, f64::max);
    let all_chords: f64 = gaps.iter().map(|&g| chord(g)).sum();
    let area = sum_face_area(mesh, fis);
    let close = |expected: f64| (area - expected).abs() <= 1e-6 * expected.max(1e-12);
    let arc = if angles.len() >= 3 && close(height * all_chords) {
        Some(TAU)
    } else if close(height * (all_chords - chord(widest))) {
        Some(TAU - widest)
    } else {
        None
    };
    CylinderBand { height, arc }
}

/// One cylinder face group as the volume formulas need it.
struct CylRecord {
    axis: Vec3,
    radius: f64,
    height: f64,
    concave: bool,
    full: bool,
}

fn parallel(a: Vec3, b: Vec3) -> bool {
    a.dot(b).abs() > 1.0 - 1e-9
}

fn same_len(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0)
}

impl AnalyticSolid {
    /// Compile an [`AnalyticSolid`] from a [`PolyMesh`]: group faces by `(surface_id,
    /// same_sense)`, build the analytic face adjacency graph, and compute exact areas and volume
    /// where the faces prove them.
    ///
    /// Errors on an empty mesh.
    pub fn from_mesh(mesh: PolyMesh) -> Result<Self> {
        if mesh.faces.is_empty() {
            return Err(CadError::InvalidGeometry("empty mesh".into()));
        }
        let mut groups: BTreeMap<(u32, bool), Vec<usize>> = BTreeMap::new();
        let mut faceted_face_count = 0usize;
        for (fi, f) in mesh.faces.iter().enumerate() {
            if let Some(sref) = f.surface {
                if (sref.id as usize) < mesh.surfaces.len() {
                    groups.entry((sref.id, sref.same_sense)).or_default().push(fi);
                    continue;
                }
            }
            faceted_face_count += 1;
        }

        // Adjacency between distinct surface ids across shared mesh edges.
        let mut edge_surfs: BTreeMap<(usize, usize), BTreeSet<u32>> = BTreeMap::new();
        for f in &mesh.faces {
            let Some(sref) = f.surface else { continue };
            let m = f.verts.len();
            for k in 0..m {
                let a = f.verts[k];
                let b = f.verts[(k + 1) % m];
                let key = if a < b { (a, b) } else { (b, a) };
                edge_surfs.entry(key).or_default().insert(sref.id);
            }
        }
        let mut adj_set: BTreeSet<(u32, u32)> = BTreeSet::new();
        for sids in edge_surfs.values() {
            let v: Vec<u32> = sids.iter().copied().collect();
            for i in 0..v.len() {
                for j in (i + 1)..v.len() {
                    adj_set.insert((v[i], v[j]));
                }
            }
        }
        let adjacency: Vec<(u32, u32)> = adj_set.into_iter().collect();

        let mut faces = Vec::with_capacity(groups.len());
        let mut cyls: Vec<CylRecord> = Vec::new();
        // (index in `faces`, outward normal, plane origin) of each plane group.
        let mut planes: Vec<(usize, Vec3, Vec3)> = Vec::new();
        let mut other_count = 0usize;
        for ((sid, same_sense), fis) in &groups {
            let surface = mesh.surfaces[*sid as usize];
            match surface {
                AnalyticSurface::Plane { origin, normal, .. } => {
                    let n = if *same_sense { normal } else { -normal }.normalized();
                    planes.push((faces.len(), n, origin));
                    faces.push(AnalyticFaceSummary::Plane {
                        surface_id: *sid,
                        origin: origin.to_array(),
                        normal: n.to_array(),
                        mesh_face_count: fis.len(),
                        exact_area: sum_face_area(&mesh, fis),
                    });
                }
                AnalyticSurface::Cylinder { origin, axis, radius, .. } => {
                    let ax = axis.normalized();
                    let band = measure_cylinder(&mesh, fis, origin, ax, radius);
                    let concave = !*same_sense;
                    let full = band.arc.is_some_and(|a| a >= TAU);
                    cyls.push(CylRecord { axis: ax, radius, height: band.height, concave, full });
                    faces.push(AnalyticFaceSummary::Cylinder {
                        surface_id: *sid,
                        origin: origin.to_array(),
                        axis: ax.to_array(),
                        radius,
                        diameter: 2.0 * radius,
                        height: band.height,
                        concave_bore: concave,
                        arc_deg: band.arc.map(f64::to_degrees),
                        mesh_face_count: fis.len(),
                        exact_area: band.arc.map_or_else(|| sum_face_area(&mesh, fis), |a| a * radius * band.height),
                    });
                }
                AnalyticSurface::Cone { .. } | AnalyticSurface::Sphere { .. } | AnalyticSurface::Torus { .. } => {
                    let surface_type = match surface {
                        AnalyticSurface::Cone { .. } => "cone",
                        AnalyticSurface::Sphere { .. } => "sphere",
                        _ => "torus",
                    };
                    other_count += 1;
                    faces.push(AnalyticFaceSummary::OtherAnalytic {
                        surface_id: *sid,
                        surface_type: surface_type.into(),
                        mesh_face_count: fis.len(),
                    });
                }
            }
        }

        let exact_volume = if faceted_face_count > 0 || other_count > 0 {
            None
        } else if cyls.is_empty() {
            // A planar polyhedron: the tessellation is the exact shape.
            Some(codesculpt_core::MeshInvariants::compute(&mesh).volume)
        } else {
            coaxial_prism_volume(&cyls, &planes, &mut faces).or_else(|| bored_box_volume(&mesh, &cyls, &planes, &mut faces))
        };

        let exact_area: f64 = faces
            .iter()
            .map(|f| match f {
                AnalyticFaceSummary::Plane { exact_area, .. } | AnalyticFaceSummary::Cylinder { exact_area, .. } => {
                    *exact_area
                }
                AnalyticFaceSummary::OtherAnalytic { .. } => 0.0,
            })
            .sum();

        Ok(Self { mesh, faces, adjacency, faceted_face_count, exact_volume, exact_area })
    }

    /// An analytic cylinder of `radius` and `height` centred at the origin along +Z, tessellated
    /// with `segs` sides (at least the core's minimum for analytic curved surfaces).
    ///
    /// Errors when `radius` or `height` is not finite and positive.
    pub fn cylinder(radius: f64, height: f64, segs: usize) -> Result<Self> {
        if !radius.is_finite() || radius <= 1e-9 || !height.is_finite() || height <= 1e-9 {
            return Err(CadError::InvalidOption("cylinder radius and height must be finite and > 0".into()));
        }
        let segs = segs.max(codesculpt_core::analytic::MIN_ANALYTIC_CURVED_SEGS);
        Self::from_mesh(codesculpt_core::primitives::make_cylinder(radius, height, segs, 1))
    }

    /// An analytic axis-aligned box `sx` x `sy` x `sz` centred at the origin.
    ///
    /// Errors when a size is not finite and positive.
    pub fn box_solid(sx: f64, sy: f64, sz: f64) -> Result<Self> {
        if [sx, sy, sz].iter().any(|s| !s.is_finite() || *s <= 1e-9) {
            return Err(CadError::InvalidOption("box dimensions must be finite and > 0".into()));
        }
        Self::from_mesh(codesculpt_core::primitives::make_box(sx, sy, sz, 1))
    }

    /// Subtract a cylindrical bore of `radius`, `depth` long, centred on `origin` along `axis`
    /// (tessellated with `segs` sides), keeping the analytic surface records.
    ///
    /// Errors when `radius` or `depth` is not finite and positive, `origin` is not finite,
    /// `axis` is zero or not finite, or the boolean fails.
    pub fn cut_cylinder(&self, origin: Vec3, axis: Vec3, radius: f64, depth: f64, segs: usize) -> Result<Self> {
        if !radius.is_finite() || radius <= 1e-9 || !depth.is_finite() || depth <= 1e-9 {
            return Err(CadError::InvalidOption("cut_cylinder radius and depth must be finite and > 0".into()));
        }
        if !origin.is_finite() || !axis.is_finite() || axis.len_sq() < 1e-18 {
            return Err(CadError::InvalidOption("cut_cylinder origin must be finite and axis non-zero".into()));
        }
        let ax = axis.normalized();
        let segs = segs.max(codesculpt_core::analytic::MIN_ANALYTIC_CURVED_SEGS);
        let mut tool = codesculpt_core::primitives::make_cylinder(radius, depth, segs, 2);
        // Turn the tool's +Z onto `ax` and move it to `origin`.
        let x = ortho_ref_dir(ax, Some(Vec3::X));
        let y = ax.cross(x).normalized();
        crate::rigid::apply(&mut tool, [x, y, ax], origin);
        let cut = boolean_op(&self.mesh, &tool, BoolOp::Difference, None, 3).map_err(CadError::InvalidGeometry)?;
        Self::from_mesh(cut)
    }

    /// The underlying mesh.
    #[must_use]
    pub fn mesh(&self) -> &PolyMesh {
        &self.mesh
    }

    /// One summary per analytic face group, in surface id order.
    #[must_use]
    pub fn faces(&self) -> &[AnalyticFaceSummary] {
        &self.faces
    }

    /// Pairs of surface ids `(a, b)` with `a < b` that share a mesh edge.
    #[must_use]
    pub fn adjacency(&self) -> &[(u32, u32)] {
        &self.adjacency
    }

    /// Exact volume, independent of the tessellation, for the shapes the closed form covers:
    /// a planar polyhedron; parallel cylinders (bosses and bores) between two caps square to
    /// them, each a complete band over the full height (a disc, ring or perforated puck); or
    /// an axis-aligned box with complete axis-aligned through-bores. `None` otherwise.
    #[must_use]
    pub fn exact_volume(&self) -> Option<f64> {
        self.exact_volume
    }

    /// Sum of the face group areas (see [`AnalyticFaceSummary`] for when each is exact).
    #[must_use]
    pub fn exact_area(&self) -> f64 {
        self.exact_area
    }

    /// Audit closure, analytic surface coverage, and exact against tessellated volume.
    #[must_use]
    pub fn audit_consistency(&self) -> AnalyticAudit {
        let inv = codesculpt_core::MeshInvariants::compute(&self.mesh);
        let volume_delta_pct =
            self.exact_volume.map(|ev| if ev > 1e-12 { ((inv.volume - ev).abs() / ev) * 100.0 } else { 0.0 });
        let step_ready = inv.watertight && inv.non_manifold_edges == 0 && self.faceted_face_count == 0;
        AnalyticAudit {
            watertight: inv.watertight,
            non_manifold_edges: inv.non_manifold_edges,
            analytic_face_groups: self.faces.len(),
            faceted_face_count: self.faceted_face_count,
            adjacency_pairs: self.adjacency.len(),
            exact_volume: self.exact_volume,
            mesh_volume: inv.volume,
            volume_delta_pct,
            exact_area: self.exact_area,
            step_ready,
        }
    }

    /// Export as an analytic ISO 10303-21 AP214 STEP solid, refusing (instead of silently
    /// writing planar facets) when any face lacks an analytic surface record.
    ///
    /// Errors when the solid is not watertight and manifold, has faceted faces, or the STEP
    /// writer does not produce a `MANIFOLD_SOLID_BREP`.
    pub fn export_step_strict(&self, unit: Unit) -> Result<Vec<u8>> {
        let audit = self.audit_consistency();
        if !audit.watertight || audit.non_manifold_edges > 0 {
            return Err(CadError::Export(format!(
                "strict STEP export refused: solid is not watertight (watertight={}, nm={})",
                audit.watertight, audit.non_manifold_edges
            )));
        }
        if audit.faceted_face_count > 0 {
            return Err(CadError::Export(format!(
                "strict STEP export refused: {} faceted face(s) lack analytic surface definitions",
                audit.faceted_face_count
            )));
        }
        let bytes = codesculpt_core::export::write_step_bytes_with_unit(&self.mesh, unit).map_err(CadError::Export)?;
        let text = std::str::from_utf8(&bytes).map_err(|e| CadError::Export(format!("STEP output not UTF-8: {e}")))?;
        if !text.contains("MANIFOLD_SOLID_BREP") {
            return Err(CadError::Export("strict STEP export failed: output missing MANIFOLD_SOLID_BREP".into()));
        }
        Ok(bytes)
    }
}

/// Parallel cylinders between two caps square to them, every cylinder a complete full band over
/// the cap distance: volume = sum of `+pi r^2 h` (bosses) and `-pi r^2 h` (bores), and each cap
/// then has area `volume / h`.
fn coaxial_prism_volume(
    cyls: &[CylRecord],
    planes: &[(usize, Vec3, Vec3)],
    faces: &mut [AnalyticFaceSummary],
) -> Option<f64> {
    let axis = cyls.first()?.axis;
    let [(_, n0, o0), (_, n1, o1)] = planes else { return None };
    if !parallel(*n0, axis) || !parallel(*n1, axis) {
        return None;
    }
    let h = (*o1 - *o0).dot(axis).abs();
    if h <= 1e-12 || !cyls.iter().all(|c| c.full && parallel(c.axis, axis) && same_len(c.height, h)) {
        return None;
    }
    let v: f64 = cyls.iter().map(|c| if c.concave { -1.0 } else { 1.0 } * PI * c.radius * c.radius * c.height).sum();
    if v <= 0.0 {
        return None;
    }
    for (fi, _, _) in planes {
        if let AnalyticFaceSummary::Plane { exact_area, .. } = &mut faces[*fi] {
            *exact_area = v / h;
        }
    }
    Some(v)
}

/// Index `k` of the world axis `v` is parallel to, if any.
fn world_axis(v: Vec3) -> Option<usize> {
    [Vec3::X, Vec3::Y, Vec3::Z].iter().position(|&e| parallel(v, e))
}

/// An axis-aligned box (exactly its 6 faces as planes) with complete axis-aligned through-bores:
/// volume = box - sum of `pi r^2 h`, and each face loses `pi r^2` per bore through it.
fn bored_box_volume(
    mesh: &PolyMesh,
    cyls: &[CylRecord],
    planes: &[(usize, Vec3, Vec3)],
    faces: &mut [AnalyticFaceSummary],
) -> Option<f64> {
    let bb = mesh.aabb();
    if !bb.is_valid() || planes.len() != 6 {
        return None;
    }
    let size = bb.size().to_array();
    let (lo, hi) = (bb.min.to_array(), bb.max.to_array());
    let mut seen = [false; 6];
    for (_, n, o) in planes {
        let k = world_axis(*n)?;
        let outward_positive = n.to_array()[k] > 0.0;
        let face_coord = if outward_positive { hi[k] } else { lo[k] };
        let slot = 2 * k + usize::from(outward_positive);
        if seen[slot] || !same_len(o.to_array()[k], face_coord) {
            return None;
        }
        seen[slot] = true;
    }
    let mut bore_axes = Vec::with_capacity(cyls.len());
    for c in cyls {
        let k = world_axis(c.axis)?;
        if !c.concave || !c.full || !same_len(c.height, size[k]) {
            return None;
        }
        bore_axes.push(k);
    }
    let bores: f64 = cyls.iter().map(|c| PI * c.radius * c.radius * c.height).sum();
    let v = size[0] * size[1] * size[2] - bores;
    if v <= 0.0 {
        return None;
    }
    for (fi, n, _) in planes {
        let k = world_axis(*n)?;
        let holes: f64 =
            cyls.iter().zip(&bore_axes).filter(|&(_, &bk)| bk == k).map(|(c, _)| PI * c.radius * c.radius).sum();
        if let AnalyticFaceSummary::Plane { exact_area, .. } = &mut faces[*fi] {
            *exact_area = size[(k + 1) % 3] * size[(k + 2) % 3] - holes;
        }
    }
    Some(v)
}

fn sum_face_area(mesh: &PolyMesh, fis: &[usize]) -> f64 {
    let mut area = 0.0;
    for &fi in fis {
        let f = &mesh.faces[fi];
        if f.verts.len() < 3 {
            continue;
        }
        let p0 = mesh.verts[f.verts[0]];
        for k in 1..f.verts.len() - 1 {
            let a = mesh.verts[f.verts[k]] - p0;
            let b = mesh.verts[f.verts[k + 1]] - p0;
            area += 0.5 * a.cross(b).len();
        }
    }
    area
}
