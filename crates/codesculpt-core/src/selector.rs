//! Persistent semantic & geometric selectors for faces and edges.
//!
//! Solves the Topological Naming Problem for LLM modeling: agents address geometry by
//! semantic tags, creation lineage, surface normals, dihedral angles, or spatial predicates
//! instead of ephemeral integer indices.

use crate::math::Vec3;
use crate::mesh::PolyMesh;
use serde::{Deserialize, Serialize};

/// The absolute tolerances the extreme tests always used, in model units: faces at `max_z`,
/// `min_x`, ... within 1.1e-3 (written as the old `1e-4 + 1e-3`), rim edges within 1e-3. Parts
/// larger than about one model unit keep them, so millimetre models select exactly as before.
const FACE_EXTREME_TOL: f64 = 1e-4 + 1e-3;
const RIM_TOL: f64 = 1e-3;

/// Tolerance of an "on the max (or min) plane of this axis" test, scaled to the part.
///
/// Never more than `cap`; below that, 0.1% of the bounding-box diagonal, and at most 10% of
/// the part's own extent along the tested axis. So in a metre scene the side faces of a
/// 1 mm plate are not "at the top" (a fixed 1e-3 matched every face of it). A floor of a
/// millionth of the diagonal keeps a flat axis (zero extent, float noise) selectable.
fn extreme_tol(cap: f64, diag: f64, span: f64) -> f64 {
    let thin = (0.1 * span).max(1e-6 * diag);
    cap.min(1e-3 * diag).min(thin).max(1e-12)
}

/// A mesh's bounds and the extreme-test tolerances scaled to them, computed once per `select`.
struct Bounds {
    min: Vec3,
    max: Vec3,
    /// Per-axis tolerance of the `max_z` / `min_x` / ... face tests.
    face_tol: Vec3,
    /// Z tolerance of the `top_rim` / `bottom_rim` / `outer_rim` edge tests.
    rim_tol: f64,
}

impl Bounds {
    fn of(mesh: &PolyMesh) -> Self {
        let bb = mesh.aabb();
        let size = bb.size();
        let diag = size.len();
        let face = |span| extreme_tol(FACE_EXTREME_TOL, diag, span);
        Self {
            min: bb.min,
            max: bb.max,
            face_tol: Vec3::new(face(size.x), face(size.y), face(size.z)),
            rim_tol: extreme_tol(RIM_TOL, diag, size.z),
        }
    }
}

/// `x>1.5` / `Z<0` style coordinate selectors: the axis letter in either case, then `>` or `<`.
/// Returns the lower-case axis, whether it is `>`, and the text after the operator.
fn coord_prefix(s: &str) -> Option<(char, bool, &str)> {
    let axis = match s.as_bytes().first()?.to_ascii_lowercase() {
        a @ (b'x' | b'y' | b'z') => a as char,
        _ => return None,
    };
    let gt = match s.as_bytes().get(1)? {
        b'>' => true,
        b'<' => false,
        _ => return None,
    };
    Some((axis, gt, &s[2..]))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FaceSelector {
    All,
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
    Sides,
    Normal { dir: Vec3, tol_deg: f64 },
    Tag(String),
    Op(u32),
    MaxZ,
    MinZ,
    MaxX,
    MinX,
    MaxY,
    MinY,
    CoordGt { axis: char, val: f64 },
    CoordLt { axis: char, val: f64 },
    And(Box<FaceSelector>, Box<FaceSelector>),
    Or(Box<FaceSelector>, Box<FaceSelector>),
    Not(Box<FaceSelector>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EdgeSelector {
    All,
    Vertical,
    Horizontal,
    TopRim,
    BottomRim,
    OuterRim,
    Sharp { min_deg: f64 },
    Boundary,
    OnFaces(FaceSelector),
    Between(FaceSelector, FaceSelector),
    And(Box<EdgeSelector>, Box<EdgeSelector>),
    Or(Box<EdgeSelector>, Box<EdgeSelector>),
    Not(Box<EdgeSelector>),
}

impl FaceSelector {
    pub fn parse_simple(s: &str) -> Result<Self, String> {
        let s = s.trim();
        match s.to_lowercase().as_str() {
            "all" | "*" => Ok(Self::All),
            "top" | "+z" => Ok(Self::Top),
            "bottom" | "bot" | "-z" => Ok(Self::Bottom),
            "front" | "-y" => Ok(Self::Front),
            "back" | "+y" => Ok(Self::Back),
            "left" | "-x" => Ok(Self::Left),
            "right" | "+x" => Ok(Self::Right),
            "sides" | "side" => Ok(Self::Sides),
            "max_z" => Ok(Self::MaxZ),
            "min_z" => Ok(Self::MinZ),
            "max_x" => Ok(Self::MaxX),
            "min_x" => Ok(Self::MinX),
            "max_y" => Ok(Self::MaxY),
            "min_y" => Ok(Self::MinY),
            _ => {
                if let Some(t) = s.strip_prefix("tag:") {
                    Ok(Self::Tag(t.to_string()))
                } else if let Some((axis, gt, rest)) = coord_prefix(s) {
                    let val = rest.trim().parse::<f64>().map_err(|e| e.to_string())?;
                    Ok(if gt { Self::CoordGt { axis, val } } else { Self::CoordLt { axis, val } })
                } else {
                    // Fallback: treat bare identifier as a semantic tag
                    Ok(Self::Tag(s.to_string()))
                }
            }
        }
    }

    pub fn select(&self, mesh: &PolyMesh) -> Vec<usize> {
        let b = Bounds::of(mesh);
        (0..mesh.faces.len()).filter(|&fi| self.matches(mesh, fi, &b)).collect()
    }

    fn matches(&self, mesh: &PolyMesh, fi: usize, b: &Bounds) -> bool {
        match self {
            Self::All => true,
            Self::Top => mesh.face_normal(fi).z > 0.7,
            Self::Bottom => mesh.face_normal(fi).z < -0.7,
            Self::Front => mesh.face_normal(fi).y < -0.7,
            Self::Back => mesh.face_normal(fi).y > 0.7,
            Self::Left => mesh.face_normal(fi).x < -0.7,
            Self::Right => mesh.face_normal(fi).x > 0.7,
            Self::Sides => mesh.face_normal(fi).z.abs() < 0.3,
            Self::Normal { dir, tol_deg } => {
                let n = mesh.face_normal(fi);
                let d = dir.normalized();
                n.dot(d) >= tol_deg.to_radians().cos()
            }
            Self::Tag(t) => mesh.faces[fi].has_tag(t),
            Self::Op(id) => mesh.faces[fi].op_id == *id,
            Self::MaxZ => (mesh.face_centroid(fi).z - b.max.z).abs() < b.face_tol.z,
            Self::MinZ => (mesh.face_centroid(fi).z - b.min.z).abs() < b.face_tol.z,
            Self::MaxX => (mesh.face_centroid(fi).x - b.max.x).abs() < b.face_tol.x,
            Self::MinX => (mesh.face_centroid(fi).x - b.min.x).abs() < b.face_tol.x,
            Self::MaxY => (mesh.face_centroid(fi).y - b.max.y).abs() < b.face_tol.y,
            Self::MinY => (mesh.face_centroid(fi).y - b.min.y).abs() < b.face_tol.y,
            Self::CoordGt { axis, val } => {
                let c = mesh.face_centroid(fi);
                match axis {
                    'x' | 'X' => c.x > *val,
                    'y' | 'Y' => c.y > *val,
                    _ => c.z > *val,
                }
            }
            Self::CoordLt { axis, val } => {
                let c = mesh.face_centroid(fi);
                match axis {
                    'x' | 'X' => c.x < *val,
                    'y' | 'Y' => c.y < *val,
                    _ => c.z < *val,
                }
            }
            Self::And(l, r) => l.matches(mesh, fi, b) && r.matches(mesh, fi, b),
            Self::Or(l, r) => l.matches(mesh, fi, b) || r.matches(mesh, fi, b),
            Self::Not(a) => !a.matches(mesh, fi, b),
        }
    }
}

impl EdgeSelector {
    pub fn parse_simple(s: &str) -> Result<Self, String> {
        let s = s.trim();
        match s.to_lowercase().as_str() {
            "all" | "*" => Ok(Self::All),
            "vertical" | "vert" => Ok(Self::Vertical),
            "horizontal" | "horiz" => Ok(Self::Horizontal),
            "top_rim" | "top" | "top_edges" => Ok(Self::TopRim),
            "bottom_rim" | "bottom" | "bot_rim" => Ok(Self::BottomRim),
            "outer_rim" | "rim" | "rims" | "top_and_bottom" => Ok(Self::OuterRim),
            "sharp" => Ok(Self::Sharp { min_deg: 35.0 }),
            "boundary" => Ok(Self::Boundary),
            _ => {
                if let Some(rest) = s.strip_prefix("sharp:") {
                    rest.parse::<f64>().map(|min_deg| Self::Sharp { min_deg }).map_err(|e| e.to_string())
                } else if let Some(rest) = s.strip_prefix("dihedral>") {
                    rest.parse::<f64>().map(|min_deg| Self::Sharp { min_deg }).map_err(|e| e.to_string())
                } else {
                    Err(format!("unknown edge selector '{s}' (valid: all, vertical, horizontal, top_rim, bottom_rim, outer_rim, sharp, sharp:<deg>, boundary)"))
                }
            }
        }
    }

    pub fn select(&self, mesh: &PolyMesh) -> Vec<(usize, usize)> {
        let adj = mesh.build_adjacency();
        let b = Bounds::of(mesh);
        let mut out: Vec<(usize, usize)> = adj
            .edge_faces
            .keys()
            .copied()
            .filter(|&(u, v)| {
                let faces = &adj.edge_faces[&(u, v)];
                self.matches(mesh, u, v, faces, &b)
            })
            .collect();
        out.sort_unstable();
        out
    }

    fn matches(&self, mesh: &PolyMesh, u: usize, v: usize, faces: &[usize], b: &Bounds) -> bool {
        let pu = mesh.verts[u];
        let pv = mesh.verts[v];
        let d = pv - pu;
        let len = d.len();
        if len < 1e-12 {
            return false;
        }
        match self {
            Self::All => {
                faces.len() != 2 || mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= 2.0
            }
            Self::Vertical => {
                if d.z.abs() <= 0.7 * len {
                    false
                } else if faces.len() == 2 {
                    mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= 20.0
                } else {
                    true
                }
            }
            Self::Horizontal => {
                d.z.abs() < 0.2 * len
                    && (faces.len() != 2
                        || mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= 2.0)
            }
            Self::TopRim => {
                let eps = b.rim_tol;
                (pu.z - b.max.z).abs() < eps
                    && (pv.z - b.max.z).abs() < eps
                    && (faces.len() != 2
                        || mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= 2.0)
            }
            Self::BottomRim => {
                let eps = b.rim_tol;
                (pu.z - b.min.z).abs() < eps
                    && (pv.z - b.min.z).abs() < eps
                    && (faces.len() != 2
                        || mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= 2.0)
            }
            Self::OuterRim => {
                let eps = b.rim_tol;
                (((pu.z - b.max.z).abs() < eps && (pv.z - b.max.z).abs() < eps)
                    || ((pu.z - b.min.z).abs() < eps && (pv.z - b.min.z).abs() < eps))
                    && (faces.len() != 2
                        || mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= 2.0)
            }
            Self::Sharp { min_deg } => {
                if faces.len() == 2 {
                    mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= *min_deg
                } else {
                    false
                }
            }
            Self::Boundary => faces.len() == 1,
            Self::OnFaces(fs) => faces.iter().any(|&fi| fs.matches(mesh, fi, b)),
            Self::Between(l, r) => {
                faces.iter().any(|&fi| l.matches(mesh, fi, b))
                    && faces.iter().any(|&fi| r.matches(mesh, fi, b))
            }
            Self::And(l, r) => {
                l.matches(mesh, u, v, faces, b) && r.matches(mesh, u, v, faces, b)
            }
            Self::Or(l, r) => {
                l.matches(mesh, u, v, faces, b) || r.matches(mesh, u, v, faces, b)
            }
            Self::Not(a) => !a.matches(mesh, u, v, faces, b),
        }
    }
}
