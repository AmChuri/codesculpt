//! Watertight, manifold, semantically tagged primitive & procedural generators.
//! All primitives follow Z-up right-handed coordinates with exact outward winding.

use crate::analytic::{AnalyticSurface, SurfaceRef, MIN_ANALYTIC_CURVED_SEGS};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;
use std::collections::BTreeMap;
use std::f64::consts::PI;

/// Axis-aligned box centered at the origin with dimensions (sx, sy, sz).
pub fn make_box(sx: f64, sy: f64, sz: f64, op_id: u32) -> PolyMesh {
    if !sx.is_finite() || !sy.is_finite() || !sz.is_finite() || sx <= 1e-9 || sy <= 1e-9 || sz <= 1e-9 {
        return PolyMesh::new();
    }
    let hx = sx * 0.5;
    let hy = sy * 0.5;
    let hz = sz * 0.5;
    let mut m = PolyMesh::new();
    let v = [
        m.add_vert(Vec3::new(-hx, -hy, -hz)), // 0
        m.add_vert(Vec3::new(hx, -hy, -hz)),  // 1
        m.add_vert(Vec3::new(hx, hy, -hz)),   // 2
        m.add_vert(Vec3::new(-hx, hy, -hz)),  // 3
        m.add_vert(Vec3::new(-hx, -hy, hz)),  // 4
        m.add_vert(Vec3::new(hx, -hy, hz)),   // 5
        m.add_vert(Vec3::new(hx, hy, hz)),    // 6
        m.add_vert(Vec3::new(-hx, hy, hz)),   // 7
    ];
    let s_top = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hz), Vec3::Z));
    let s_bot = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, -hz), -Vec3::Z));
    let s_front = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, -hy, 0.0), -Vec3::Y));
    let s_back = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, hy, 0.0), Vec3::Y));
    let s_left = m.add_surface(AnalyticSurface::plane(Vec3::new(-hx, 0.0, 0.0), -Vec3::X));
    let s_right = m.add_surface(AnalyticSurface::plane(Vec3::new(hx, 0.0, 0.0), Vec3::X));
    let f_top = m.add_face(smallvec![v[4], v[5], v[6], v[7]], op_id, Some("top"));
    let f_bot = m.add_face(smallvec![v[0], v[3], v[2], v[1]], op_id, Some("bottom"));
    let f_front = m.add_face(smallvec![v[0], v[1], v[5], v[4]], op_id, Some("front"));
    let f_back = m.add_face(smallvec![v[2], v[3], v[7], v[6]], op_id, Some("back"));
    let f_left = m.add_face(smallvec![v[3], v[0], v[4], v[7]], op_id, Some("left"));
    let f_right = m.add_face(smallvec![v[1], v[2], v[6], v[5]], op_id, Some("right"));
    m.faces[f_top].surface = Some(SurfaceRef::new(s_top, true));
    m.faces[f_bot].surface = Some(SurfaceRef::new(s_bot, true));
    m.faces[f_front].surface = Some(SurfaceRef::new(s_front, true));
    m.faces[f_back].surface = Some(SurfaceRef::new(s_back, true));
    m.faces[f_left].surface = Some(SurfaceRef::new(s_left, true));
    m.faces[f_right].surface = Some(SurfaceRef::new(s_right, true));
    m
}

/// Regular N-sided prism (or cylinder when segs is large) aligned with Z, centered at origin.
/// Vertices start at angle 0 (+X), so a 6-sided prism has X in [-r, r] and Y in [-0.866r, 0.866r].
pub fn make_cylinder(radius: f64, height: f64, segs: usize, op_id: u32) -> PolyMesh {
    make_cone(radius, radius, height, segs, op_id)
}

/// Most segments round a circle that the core primitives take. The script calls keep their own
/// lower limits (128 for `cyl`, 96 for `sphere`, ...) and only go above them for `chord_tol()`.
pub const MAX_CHORD_SEGS: usize = 1024;

/// Segments round a circle of `radius` so that the gap between the circle and the middle of
/// each straight side (the sagitta `radius * (1 - cos(pi / n))`) is at most `chord_tol`.
/// `requested` is the least count returned and `max_segs` the most. Returns the count and
/// whether `max_segs` was too few to reach `chord_tol`.
pub fn segs_for_chord_tol(radius: f64, chord_tol: f64, requested: usize, max_segs: usize) -> (usize, bool) {
    let max_segs = max_segs.max(3);
    if !radius.is_finite() || !chord_tol.is_finite() || radius <= 1e-12 || chord_tol <= 0.0 || chord_tol >= radius {
        return (requested.clamp(3, max_segs), false);
    }
    let half_angle = (1.0 - chord_tol / radius).clamp(-1.0, 1.0 - 1e-15).acos();
    if half_angle <= 1e-12 {
        return (max_segs, true);
    }
    let needed = (PI / half_angle).ceil();
    if needed > max_segs as f64 {
        return (max_segs, true);
    }
    ((needed as usize).max(requested).clamp(3, max_segs), false)
}

/// Cone or frustum aligned with Z, centered at origin (z in [-h/2, +h/2]).
pub fn make_cone(r_bot: f64, r_top: f64, height: f64, segs: usize, op_id: u32) -> PolyMesh {
    let segs = segs.clamp(3, MAX_CHORD_SEGS);
    let hz = height * 0.5;
    let mut m = PolyMesh::new();

    if !height.is_finite()
        || height <= 1e-9
        || !r_bot.is_finite()
        || !r_top.is_finite()
        || r_bot < 0.0
        || r_top < 0.0
        || (r_top <= 1e-9 && r_bot <= 1e-9)
    {
        return m;
    }

    let tag_planar_face = |mesh: &mut PolyMesh, fi: usize| {
        let n = mesh.face_normal(fi);
        if n.len_sq() > 0.5 {
            let p0 = mesh.verts[mesh.faces[fi].verts[0]];
            let sid = mesh.add_surface(AnalyticSurface::plane(p0, n));
            mesh.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    };

    if r_top <= 1e-9 {
        let apex = m.add_vert(Vec3::new(0.0, 0.0, hz));
        let mut bot_ring = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = 2.0 * PI * (i as f64) / (segs as f64);
            bot_ring.push(m.add_vert(Vec3::new(r_bot * a.cos(), r_bot * a.sin(), -hz)));
        }
        let side_surf = if segs >= MIN_ANALYTIC_CURVED_SEGS {
            let semi = (r_bot / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, hz), -Vec3::Z, 0.0, semi)),
                true,
            ))
        } else {
            None
        };
        for i in 0..segs {
            let j = (i + 1) % segs;
            let fi = m.add_face(smallvec![bot_ring[i], bot_ring[j], apex], op_id, Some("side"));
            if let Some(sr) = side_surf {
                m.faces[fi].surface = Some(sr);
            } else {
                tag_planar_face(&mut m, fi);
            }
        }
        let bot_rev: smallvec::SmallVec<[usize; 4]> = bot_ring.iter().rev().copied().collect();
        let fb = m.add_face(bot_rev, op_id, Some("bottom"));
        let sb = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, -hz), -Vec3::Z));
        m.faces[fb].surface = Some(SurfaceRef::new(sb, true));
        if m.faces.len() >= 64 {
            m.add_certificates(true, true);
        }
        return m;
    }

    if r_bot <= 1e-9 {
        let apex = m.add_vert(Vec3::new(0.0, 0.0, -hz));
        let mut top_ring = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = 2.0 * PI * (i as f64) / (segs as f64);
            top_ring.push(m.add_vert(Vec3::new(r_top * a.cos(), r_top * a.sin(), hz)));
        }
        let side_surf = if segs >= MIN_ANALYTIC_CURVED_SEGS {
            let semi = (r_top / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, -hz), Vec3::Z, 0.0, semi)),
                true,
            ))
        } else {
            None
        };
        for i in 0..segs {
            let j = (i + 1) % segs;
            let fi = m.add_face(smallvec![apex, top_ring[j], top_ring[i]], op_id, Some("side"));
            if let Some(sr) = side_surf {
                m.faces[fi].surface = Some(sr);
            } else {
                tag_planar_face(&mut m, fi);
            }
        }
        let top_f: smallvec::SmallVec<[usize; 4]> = top_ring.iter().copied().collect();
        let ft = m.add_face(top_f, op_id, Some("top"));
        let st = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hz), Vec3::Z));
        m.faces[ft].surface = Some(SurfaceRef::new(st, true));
        if m.faces.len() >= 64 {
            m.add_certificates(true, true);
        }
        return m;
    }

    let mut bot_ring = Vec::with_capacity(segs);
    let mut top_ring = Vec::with_capacity(segs);
    for i in 0..segs {
        let a = 2.0 * PI * (i as f64) / (segs as f64);
        let (s, c) = a.sin_cos();
        bot_ring.push(m.add_vert(Vec3::new(r_bot * c, r_bot * s, -hz)));
        top_ring.push(m.add_vert(Vec3::new(r_top * c, r_top * s, hz)));
    }
    let side_surf = if segs >= MIN_ANALYTIC_CURVED_SEGS {
        if (r_top - r_bot).abs() <= 1e-12 {
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r_bot)),
                true,
            ))
        } else if r_top > r_bot {
            let semi = ((r_top - r_bot) / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, -hz), Vec3::Z, r_bot, semi)),
                true,
            ))
        } else {
            let semi = ((r_bot - r_top) / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, hz), -Vec3::Z, r_top, semi)),
                true,
            ))
        }
    } else {
        None
    };
    for i in 0..segs {
        let j = (i + 1) % segs;
        let fi = m.add_face(
            smallvec![bot_ring[i], bot_ring[j], top_ring[j], top_ring[i]],
            op_id,
            Some("side"),
        );
        if let Some(sr) = side_surf {
            m.faces[fi].surface = Some(sr);
        } else {
            tag_planar_face(&mut m, fi);
        }
    }
    let bot_rev: smallvec::SmallVec<[usize; 4]> = bot_ring.iter().rev().copied().collect();
    let fb = m.add_face(bot_rev, op_id, Some("bottom"));
    let sb = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, -hz), -Vec3::Z));
    m.faces[fb].surface = Some(SurfaceRef::new(sb, true));
    let top_f: smallvec::SmallVec<[usize; 4]> = top_ring.iter().copied().collect();
    let ft = m.add_face(top_f, op_id, Some("top"));
    let st = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hz), Vec3::Z));
    m.faces[ft].surface = Some(SurfaceRef::new(st, true));
    if m.faces.len() >= 64 {
        m.add_certificates(true, true);
    }
    m
}

/// UV sphere centered at origin.
pub fn make_sphere(radius: f64, u_segs: usize, v_segs: usize, op_id: u32) -> PolyMesh {
    if !radius.is_finite() || radius <= 1e-9 {
        return PolyMesh::new();
    }
    let u_segs = u_segs.clamp(4, MAX_CHORD_SEGS);
    let v_segs = v_segs.clamp(3, MAX_CHORD_SEGS / 2);
    let mut m = PolyMesh::new();
    let south = m.add_vert(Vec3::new(0.0, 0.0, -radius));
    let north = m.add_vert(Vec3::new(0.0, 0.0, radius));
    let mut rings = Vec::with_capacity(v_segs - 1);
    for iv in 1..v_segs {
        let phi = -PI * 0.5 + PI * (iv as f64) / (v_segs as f64);
        let (sp, cp) = phi.sin_cos();
        let mut ring = Vec::with_capacity(u_segs);
        for iu in 0..u_segs {
            let th = 2.0 * PI * (iu as f64) / (u_segs as f64);
            let (st, ct) = th.sin_cos();
            ring.push(m.add_vert(Vec3::new(radius * cp * ct, radius * cp * st, radius * sp)));
        }
        rings.push(ring);
    }
    // South cap
    for iu in 0..u_segs {
        let j = (iu + 1) % u_segs;
        m.add_face(smallvec![south, rings[0][j], rings[0][iu]], op_id, Some("surface"));
    }
    // Middle quads
    for ir in 0..(rings.len() - 1) {
        for iu in 0..u_segs {
            let j = (iu + 1) % u_segs;
            m.add_face(
                smallvec![rings[ir][iu], rings[ir][j], rings[ir + 1][j], rings[ir + 1][iu]],
                op_id,
                Some("surface"),
            );
        }
    }
    // North cap
    let last = rings.len() - 1;
    for iu in 0..u_segs {
        let j = (iu + 1) % u_segs;
        m.add_face(smallvec![north, rings[last][iu], rings[last][j]], op_id, Some("surface"));
    }
    if u_segs >= MIN_ANALYTIC_CURVED_SEGS && v_segs >= 8 {
        let sid = m.add_surface(AnalyticSurface::sphere(Vec3::ZERO, radius));
        let sr = SurfaceRef::new(sid, true);
        for f in &mut m.faces {
            f.surface = Some(sr);
        }
    }
    if m.faces.len() >= 64 {
        m.add_certificates(true, true);
    }
    m
}

/// Maximum subdivision level of [`make_icosphere`]: 20 * 4^5 = 20,480 faces.
pub const MAX_ICOSPHERE_SUBDIV: usize = 5;

/// Number of triangles an icosphere at `subdiv` has: 20 * 4^subdiv.
pub fn icosphere_face_count(subdiv: usize) -> usize {
    20usize.saturating_mul(4usize.saturating_pow(subdiv.min(31) as u32))
}

/// Icosphere centered at the origin: the 12 vertices and 20 faces of an icosahedron, each triangle
/// split into four per subdivision level with the new vertices pushed out to the radius.
pub fn make_icosphere(radius: f64, subdiv: usize, op_id: u32) -> PolyMesh {
    if !radius.is_finite() || radius <= 1e-9 {
        return PolyMesh::new();
    }
    let subdiv = subdiv.min(MAX_ICOSPHERE_SUBDIV);
    let t = (1.0 + 5.0_f64.sqrt()) * 0.5;
    let mut verts = vec![
        Vec3::new(-1.0, t, 0.0),
        Vec3::new(1.0, t, 0.0),
        Vec3::new(-1.0, -t, 0.0),
        Vec3::new(1.0, -t, 0.0),
        Vec3::new(0.0, -1.0, t),
        Vec3::new(0.0, 1.0, t),
        Vec3::new(0.0, -1.0, -t),
        Vec3::new(0.0, 1.0, -t),
        Vec3::new(t, 0.0, -1.0),
        Vec3::new(t, 0.0, 1.0),
        Vec3::new(-t, 0.0, -1.0),
        Vec3::new(-t, 0.0, 1.0),
    ];
    for v in &mut verts {
        *v = v.normalized() * radius;
    }
    let mut faces: Vec<[usize; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    for _ in 0..subdiv {
        let mut mids: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut next = Vec::with_capacity(faces.len() * 4);
        for tri in &faces {
            let mut mid = [0usize; 3];
            for k in 0..3 {
                let a = tri[k];
                let b = tri[(k + 1) % 3];
                let key = if a < b { (a, b) } else { (b, a) };
                mid[k] = *mids.entry(key).or_insert_with(|| {
                    verts.push((verts[a] + verts[b]).normalized() * radius);
                    verts.len() - 1
                });
            }
            let [ab, bc, ca] = mid;
            next.push([tri[0], ab, ca]);
            next.push([tri[1], bc, ab]);
            next.push([tri[2], ca, bc]);
            next.push([ab, bc, ca]);
        }
        faces = next;
    }
    let mut m = PolyMesh::new();
    for &v in &verts {
        m.add_vert(v);
    }
    for tri in &faces {
        m.add_face(
            smallvec![tri[0], tri[1], tri[2]],
            op_id,
            Some("surface"),
        );
    }
    m.ensure_outward_winding();
    if subdiv >= 2 {
        let sid = m.add_surface(AnalyticSurface::sphere(Vec3::ZERO, radius));
        let sr = SurfaceRef::new(sid, true);
        for f in &mut m.faces {
            f.surface = Some(sr);
        }
    }
    if m.faces.len() >= 64 {
        m.add_certificates(true, true);
    }
    m
}

/// Torus centered at origin lying in the XY plane.
pub fn make_torus(major_r: f64, minor_r: f64, major_segs: usize, minor_segs: usize, op_id: u32) -> PolyMesh {
    if !major_r.is_finite() || !minor_r.is_finite() || major_r <= 1e-9 || minor_r <= 1e-9 {
        return PolyMesh::new();
    }
    let major_segs = major_segs.clamp(3, MAX_CHORD_SEGS);
    let minor_segs = minor_segs.clamp(3, MAX_CHORD_SEGS / 2);
    let mut m = PolyMesh::new();
    let mut rings = Vec::with_capacity(major_segs);
    for i in 0..major_segs {
        let u = 2.0 * PI * (i as f64) / (major_segs as f64);
        let (su, cu) = u.sin_cos();
        let mut ring = Vec::with_capacity(minor_segs);
        for j in 0..minor_segs {
            let v = 2.0 * PI * (j as f64) / (minor_segs as f64);
            let (sv, cv) = v.sin_cos();
            let r = major_r + minor_r * cv;
            ring.push(m.add_vert(Vec3::new(r * cu, r * su, minor_r * sv)));
        }
        rings.push(ring);
    }
    for i in 0..major_segs {
        let ni = (i + 1) % major_segs;
        for j in 0..minor_segs {
            let nj = (j + 1) % minor_segs;
            m.add_face(
                smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]],
                op_id,
                Some("surface"),
            );
        }
    }
    m.ensure_outward_winding();
    if major_segs >= MIN_ANALYTIC_CURVED_SEGS && minor_segs >= 12 && major_r > minor_r + 1e-9 {
        let sid = m.add_surface(AnalyticSurface::torus(Vec3::ZERO, Vec3::Z, major_r, minor_r));
        let sr = SurfaceRef::new(sid, true);
        for f in &mut m.faces {
            f.surface = Some(sr);
        }
    }
    if m.faces.len() >= 64 {
        m.add_certificates(major_r > minor_r + 1e-9, true);
    }
    m
}

/// Detect an open outline that could be a ring cross-section (#535). Use the
/// same validated, deduplicated points as the mesh builder, before adding poles.
fn revolve_fill_warning(pts: &[(f64, f64)]) -> Option<String> {
    let (&(r0, z0), middle) = pts.split_first()?;
    let (&(r1, z1), middle) = middle.split_last()?;
    if middle.is_empty() || r0 <= 1e-7 || r1 <= 1e-7 || z0 == z1 {
        return None;
    }

    // The ends must span the full height (a cup only fills its floor). Within
    // that span a straight closing edge cuts or touches the profile if its
    // intermediate vertices change sides or land on the edge. Check just this
    // new edge in linear time, using local differences for translated profiles.
    let mut side = None;
    for &(r, z) in middle {
        let t = (z - z0) / (z1 - z0);
        if r <= 1e-7 || !(0.0..=1.0).contains(&t) {
            return None;
        }
        let dr = r - r0;
        let closing_dr = (r1 - r0) * t;
        let delta = dr - closing_dr;
        if delta.abs() <= 1e-12 * dr.abs().max(closing_dr.abs()) {
            return None;
        }
        let positive = delta > 0.0;
        if side.is_some_and(|prev| prev != positive) {
            return None;
        }
        side = Some(positive);
    }
    Some(format!(
        "The open revolve profile never reaches r=0, so both ends were joined to the axis. \
         For a hollow ring, end the profile on its first point ({r0}, {z0})."
    ))
}

/// Revolve a 2D (radius, z) profile around the Z axis to form a watertight solid of revolution.
/// Open single-wall profiles with endpoints at `r > 0` are automatically closed to the Z axis,
/// except when both endpoints have `r > 0` and either share the same `z` or lie on the same side
/// of interior axis contacts (in which case the endpoints are joined directly so hollow bowls and
/// annular rings are not capped across their cavity).
pub fn make_revolve(profile: &[(f64, f64)], segs: usize, op_id: u32) -> Result<PolyMesh, String> {
    make_revolve_with_warning(profile, segs, op_id).map(|(mesh, _)| mesh)
}

/// Like [`make_revolve`], with guidance when an open outline fills the centre.
pub fn make_revolve_with_warning(
    profile: &[(f64, f64)],
    segs: usize,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    if profile.len() < 2 {
        return Err("revolve profile requires at least 2 (r, z) points".into());
    }
    if let Some((i, &(r, z))) = profile.iter().enumerate().find(|(_, p)| !p.0.is_finite() || !p.1.is_finite()) {
        return Err(format!("revolve: profile point {i} ({r}, {z}) is not finite"));
    }
    if let Some((i, &(r, z))) = profile.iter().enumerate().find(|(_, p)| p.0 < 0.0) {
        return Err(format!(
            "revolve: profile point {i} ({r}, {z}) has a negative radius; radii must be >= 0 (the profile is (r, z) on one side of the axis)"
        ));
    }
    let segs = segs.clamp(3, MAX_CHORD_SEGS);
    // Clean consecutive duplicates and build explicit list starting/ending at r=0 if needed
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for &(r, z) in profile {
        let r = r.max(0.0);
        if let Some(&(pr, pz)) = pts.last() {
            if (pr - r).hypot(pz - z) < 1e-9 {
                continue;
            }
        }
        pts.push((r, z));
    }
    if pts.len() < 2 {
        return Err("revolve profile collapsed to fewer than 2 distinct points".into());
    }
    let last = *pts.last().expect("revolve profile has at least 2 points");
    let explicit_loop = (pts[0].0 - last.0).hypot(pts[0].1 - last.1) < 1e-7;
    let implicit_loop = if !explicit_loop && pts.len() >= 3 && pts[0].0 > 1e-7 && last.0 > 1e-7 {
        let same_end_z = (pts[0].1 - last.1).abs() <= 1e-7;
        let interior_axis_caps_cavity = {
            let mut min_axis_z = f64::INFINITY;
            let mut max_axis_z = f64::NEG_INFINITY;
            for &(r, z) in &pts[1..pts.len() - 1] {
                if r <= 1e-7 {
                    min_axis_z = min_axis_z.min(z);
                    max_axis_z = max_axis_z.max(z);
                }
            }
            min_axis_z.is_finite()
                && ((pts[0].1 > max_axis_z + 1e-7 && last.1 > max_axis_z + 1e-7)
                    || (pts[0].1 < min_axis_z - 1e-7 && last.1 < min_axis_z - 1e-7))
        };
        same_end_z || interior_axis_caps_cavity
    } else {
        false
    };
    let closed_loop = explicit_loop || implicit_loop;
    // An open outline joined to the axis that could be a ring cross-section (upstream #538).
    let warning = if closed_loop { None } else { revolve_fill_warning(&pts) };
    if explicit_loop {
        pts.pop();
    } else if !implicit_loop {
        if pts[0].0 > 1e-7 {
            pts.insert(0, (0.0, pts[0].1));
        }
        if let Some(&(lr, lz)) = pts.last() {
            if lr > 1e-7 {
                pts.push((0.0, lz));
            }
        }
    }

    let mut m = PolyMesh::new();
    enum Ring {
        Pole(usize),
        Circle(Vec<usize>),
    }
    let mut rings = Vec::with_capacity(pts.len());
    for &(r, z) in &pts {
        if r <= 1e-7 {
            rings.push(Ring::Pole(m.add_vert(Vec3::new(0.0, 0.0, z))));
        } else {
            let mut ring = Vec::with_capacity(segs);
            for j in 0..segs {
                let a = 2.0 * PI * (j as f64) / (segs as f64);
                ring.push(m.add_vert(Vec3::new(r * a.cos(), r * a.sin(), z)));
            }
            rings.push(Ring::Circle(ring));
        }
    }

    let n = rings.len();
    let seg_count = if closed_loop { n } else { n - 1 };
    let mut band_faces: Vec<(usize, usize, Vec<usize>)> = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        let mut faces_i = Vec::with_capacity(segs);
        match (&rings[i], &rings[ni]) {
            (Ring::Pole(_), Ring::Pole(_)) => {}
            (Ring::Pole(p), Ring::Circle(c)) => {
                for j in 0..segs {
                    let nj = (j + 1) % segs;
                    faces_i.push(m.add_face(smallvec![*p, c[nj], c[j]], op_id, Some("cap")));
                }
            }
            (Ring::Circle(c), Ring::Pole(p)) => {
                for j in 0..segs {
                    let nj = (j + 1) % segs;
                    faces_i.push(m.add_face(smallvec![c[j], c[nj], *p], op_id, Some("cap")));
                }
            }
            (Ring::Circle(c0), Ring::Circle(c1)) => {
                for j in 0..segs {
                    let nj = (j + 1) % segs;
                    faces_i.push(m.add_face(smallvec![c0[j], c0[nj], c1[nj], c1[j]], op_id, Some("profile")));
                }
            }
        }
        if !faces_i.is_empty() {
            band_faces.push((i, ni, faces_i));
        }
    }
    m.ensure_outward_winding();
    if segs >= MIN_ANALYTIC_CURVED_SEGS {
        for (i, ni, fis) in band_faces {
            let (r0, z0) = pts[i];
            let (r1, z1) = pts[ni];
            let dz = z1 - z0;
            let dr = r1 - r0;
            let surf_opt = if dz.abs() <= 1e-9 {
                let n0 = m.face_normal(fis[0]);
                let nz = if n0.z >= 0.0 { Vec3::Z } else { -Vec3::Z };
                Some(AnalyticSurface::plane(Vec3::new(0.0, 0.0, z0), nz))
            } else if dr.abs() <= 1e-9 && r0 > 1e-7 {
                Some(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r0))
            } else if dz.abs() > 1e-9 && dr.abs() > 1e-9 {
                let semi = (dr.abs() / dz.abs()).atan();
                if r1 > r0 {
                    let axis = if dz > 0.0 { Vec3::Z } else { -Vec3::Z };
                    Some(AnalyticSurface::cone(Vec3::new(0.0, 0.0, z0), axis, r0, semi))
                } else {
                    let axis = if dz > 0.0 { -Vec3::Z } else { Vec3::Z };
                    Some(AnalyticSurface::cone(Vec3::new(0.0, 0.0, z1), axis, r1, semi))
                }
            } else {
                None
            };
            if let Some(surf) = surf_opt {
                if surf.is_valid() {
                    let c0 = m.face_centroid(fis[0]);
                    let fn0 = m.face_normal(fis[0]);
                    let same_sense = fn0.dot(surf.unit_normal(c0)) >= 0.0;
                    let sid = m.add_surface(surf);
                    let sr = SurfaceRef::new(sid, same_sense);
                    for fi in fis {
                        m.faces[fi].surface = Some(sr);
                    }
                }
            }
        }
    }
    Ok((m, warning))
}

/// Sweep a circular tube along a 3D polyline using twist-free parallel transport frames and miter
/// joints (see `add_sweep_rings`).
pub fn make_tube(points: &[Vec3], radius: f64, ring_segs: usize, closed: bool, op_id: u32) -> Result<PolyMesh, String> {
    if !radius.is_finite() || radius <= 1e-9 {
        return Err(format!("tube requires radius > 0 (got {radius})"));
    }
    if points.len() < 2 {
        return Err("tube requires at least 2 path points".into());
    }
    if points.len() > 256 {
        return Err("tube path exceeds maximum of 256 points".into());
    }
    if let Some(bad) = points.iter().position(|p| !p.is_finite()) {
        return Err(format!("tube: path point {bad} is not finite"));
    }
    // Repeated consecutive points carry no direction and would stack two rings on one spot;
    // a path that returns to its first point is a closed loop (no caps), not two overlapping ends.
    let same_tol_sq = (radius * 1e-6).powi(2);
    let mut cleaned: Vec<Vec3> = Vec::with_capacity(points.len());
    for &p in points {
        if cleaned.last().is_none_or(|q| (p - *q).len_sq() > same_tol_sq) {
            cleaned.push(p);
        }
    }
    let mut closed = closed;
    if cleaned.len() >= 3 && (cleaned[0] - cleaned[cleaned.len() - 1]).len_sq() <= same_tol_sq {
        cleaned.pop();
        closed = true;
    }
    if cleaned.len() < 2 || (closed && cleaned.len() < 3) {
        return Err(format!(
            "tube: path has only {} distinct point(s) after removing repeats (need 2, or 3 for a closed loop)",
            cleaned.len()
        ));
    }
    let points: &[Vec3] = &cleaned;
    let ring_segs = ring_segs.clamp(6, 64);
    let n = points.len();
    let circle: Vec<(f64, f64)> = (0..ring_segs)
        .map(|j| {
            let a = 2.0 * PI * (j as f64) / (ring_segs as f64);
            let (s, c) = a.sin_cos();
            (radius * c, radius * s)
        })
        .collect();
    let mut m = PolyMesh::new();
    let rings = add_sweep_rings(&mut m, points, closed, Vec3::Y, "tube", &|_| circle.clone())?;

    let seg_count = if closed { n } else { n - 1 };
    let mut seg_face_ranges: Vec<(usize, usize, Vec3, Vec3)> = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        let f_start = m.faces.len();
        for j in 0..ring_segs {
            let nj = (j + 1) % ring_segs;
            m.add_face(
                smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]],
                op_id,
                Some("tube"),
            );
        }
        let axis = (points[ni] - points[i]).normalized();
        seg_face_ranges.push((f_start, m.faces.len(), points[i], axis));
    }
    let cap_start_fi = if !closed {
        // Wall faces traverse rings[0] in reverse (nj -> j) and rings[n-1] forward (j -> nj),
        // so start_cap must traverse forward (j -> nj) and end_cap reverse (nj -> j) for consistent manifold winding.
        let start_cap: smallvec::SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        let fs = m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: smallvec::SmallVec<[usize; 4]> = rings[n - 1].iter().rev().copied().collect();
        let fe = m.add_face(end_cap, op_id, Some("cap_end"));
        Some((fs, fe))
    } else {
        None
    };
    m.ensure_outward_winding();
    if crate::boolean::has_self_intersections(&m) {
        return Err(format!(
            "tube: sweep self-intersects (the path folds back or turns tighter than radius {radius} allows; widen the turn or reduce r)"
        ));
    }
    // Tag each straight cylindrical tube segment (exact even across mitered elbow joints!) and planar caps.
    // `tube()` defaults to `segs=12` in CodeSculpt-Pipe, so lift any circular ring with >= 12 sides.
    if ring_segs >= 12 {
        for (f_start, f_end, orig, axis) in seg_face_ranges {
            if axis.len_sq() > 0.5 {
                let sid = m.add_surface(AnalyticSurface::cylinder(orig, axis, radius));
                let sr = SurfaceRef::new(sid, true);
                for face in &mut m.faces[f_start..f_end] {
                    face.surface = Some(sr);
                }
            }
        }
    }
    if let Some((fs, fe)) = cap_start_fi {
        for fi in [fs, fe] {
            let fnrm = m.face_normal(fi);
            if fnrm.len_sq() > 0.5 {
                let p0 = m.verts[m.faces[fi].verts[0]];
                let sid = m.add_surface(AnalyticSurface::plane(p0, fnrm));
                m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
            }
        }
    }
    Ok(m)
}

/// Elliptical arc tube in the XZ plane (ideal for handles, arches, hooks).
#[expect(
    clippy::too_many_arguments,
    reason = "public primitive constructor API"
)]
pub fn make_arc_tube(
    center: Vec3,
    rx: f64,
    rz: f64,
    start_deg: f64,
    end_deg: f64,
    tube_r: f64,
    arc_segs: usize,
    ring_segs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !tube_r.is_finite() || tube_r <= 1e-9 {
        return Err(format!("arc_tube requires r > 0 (got {tube_r})"));
    }
    if !rx.is_finite() || !rz.is_finite() || (rx.abs() <= 1e-9 && rz.abs() <= 1e-9) {
        return Err(format!("arc_tube requires non-zero rx or rz (got rx={rx}, rz={rz})"));
    }
    if !(end_deg - start_deg).is_finite() || (end_deg - start_deg).abs() <= 1e-6 {
        return Err("arc_tube requires non-zero angular span".into());
    }
    let arc_segs = arc_segs.clamp(4, 128);
    let ring_segs = ring_segs.clamp(6, 64);

    // Exact circular arc in XZ plane -> build directly on the true torus surface so vertices sit
    // on `TOROIDAL_SURFACE(center, +Y, rx, tube_r)` with exact circular planar end caps.
    let major_r = rx.abs();
    let span_deg = (end_deg - start_deg).abs();
    if (rx - rz).abs() <= 1e-6 * major_r.max(1.0)
        && major_r > tube_r * 1.001
        && span_deg < 360.0 - 1e-3
    {
        let mut m = PolyMesh::new();
        let mut rings: Vec<Vec<usize>> = Vec::with_capacity(arc_segs + 1);
        for i in 0..=arc_segs {
            let u = (start_deg + (end_deg - start_deg) * (i as f64) / (arc_segs as f64)).to_radians();
            let (su, cu) = u.sin_cos();
            let rad_dir = Vec3::new(cu, 0.0, su);
            let ring_c = center + rad_dir * major_r;
            let mut ring = Vec::with_capacity(ring_segs);
            for j in 0..ring_segs {
                let v = 2.0 * PI * (j as f64) / (ring_segs as f64);
                let (sv, cv) = v.sin_cos();
                let p = ring_c + rad_dir * (tube_r * cv) + Vec3::Y * (tube_r * sv);
                ring.push(m.add_vert(p));
            }
            rings.push(ring);
        }
        let wall_start = m.faces.len();
        for i in 0..arc_segs {
            for j in 0..ring_segs {
                let nj = (j + 1) % ring_segs;
                m.add_face(
                    smallvec![rings[i][j], rings[i + 1][j], rings[i + 1][nj], rings[i][nj]],
                    op_id,
                    Some("tube"),
                );
            }
        }
        let wall_end = m.faces.len();
        let start_cap: smallvec::SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        let fs = m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: smallvec::SmallVec<[usize; 4]> = rings[arc_segs].iter().rev().copied().collect();
        let fe = m.add_face(end_cap, op_id, Some("cap_end"));
        m.ensure_outward_winding();
        if arc_segs >= 12 && ring_segs >= 12 {
            let sid = m.add_surface(AnalyticSurface::torus(center, Vec3::Y, major_r, tube_r));
            let sr = SurfaceRef::new(sid, true);
            for face in &mut m.faces[wall_start..wall_end] {
                face.surface = Some(sr);
            }
        }
        for fi in [fs, fe] {
            let fnrm = m.face_normal(fi);
            if fnrm.len_sq() > 0.5 {
                let p0 = m.verts[m.faces[fi].verts[0]];
                let sid = m.add_surface(AnalyticSurface::plane(p0, fnrm));
                m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
            }
        }
        return Ok(m);
    }

    let mut pts = Vec::with_capacity(arc_segs + 1);
    for i in 0..=arc_segs {
        let t = (start_deg + (end_deg - start_deg) * (i as f64) / (arc_segs as f64)).to_radians();
        pts.push(Vec3::new(center.x + rx * t.cos(), center.y, center.z + rz * t.sin()));
    }
    make_tube(&pts, tube_r, ring_segs, false, op_id)
}

/// Extrude a 2D simple polygon along Z from z0 to z1.
pub fn make_extrude_2d(pts_2d: &[(f64, f64)], z0: f64, z1: f64, op_id: u32) -> Result<PolyMesh, String> {
    if pts_2d.len() < 3 {
        return Err("extrude_2d requires at least 3 2D points".into());
    }
    if !z0.is_finite() || !z1.is_finite() || (z1 - z0).abs() <= 1e-9 {
        return Err(format!("extrude_2d requires |z1 - z0| > 0 (got z0={z0}, z1={z1})"));
    }
    // Ensure CCW winding in XY
    let mut area2 = 0.0;
    let n = pts_2d.len();
    for i in 0..n {
        let (x0, y0) = pts_2d[i];
        let (x1, y1) = pts_2d[(i + 1) % n];
        area2 += x0 * y1 - x1 * y0;
    }
    if !area2.is_finite() || area2.abs() <= 1e-12 {
        return Err("extrude_2d requires non-degenerate 2D polygon with positive area".into());
    }
    let pts: Vec<(f64, f64)> = if area2 < 0.0 {
        pts_2d.iter().rev().copied().collect()
    } else {
        pts_2d.to_vec()
    };

    let mut m = PolyMesh::new();
    let mut bot = Vec::with_capacity(n);
    let mut top = Vec::with_capacity(n);
    for &(x, y) in &pts {
        bot.push(m.add_vert(Vec3::new(x, y, z0)));
        top.push(m.add_vert(Vec3::new(x, y, z1)));
    }
    for i in 0..n {
        let j = (i + 1) % n;
        m.add_face(smallvec![bot[i], bot[j], top[j], top[i]], op_id, Some("side"));
    }
    let bot_rev: smallvec::SmallVec<[usize; 4]> = bot.iter().rev().copied().collect();
    m.add_face(bot_rev, op_id, Some("bottom"));
    let top_f: smallvec::SmallVec<[usize; 4]> = top.iter().copied().collect();
    m.add_face(top_f, op_id, Some("top"));
    m.ensure_outward_winding();
    for fi in 0..m.faces.len() {
        let fnrm = m.face_normal(fi);
        if fnrm.len_sq() > 0.5 {
            let p0 = m.verts[m.faces[fi].verts[0]];
            let sid = m.add_surface(AnalyticSurface::plane(p0, fnrm));
            m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }
    Ok(m)
}

/// Hollow cylinder / pipe aligned with Z, centered at origin (`z in [-h/2, +h/2]`).
/// Exact genus=1 manifold topology with zero booleans required.
pub fn make_pipe(r_out: f64, r_in: f64, height: f64, segs: usize, op_id: u32) -> Result<PolyMesh, String> {
    if r_out <= 1e-6 || r_in <= 1e-6 || r_in >= r_out - 1e-6 {
        return Err(format!("pipe requires 0 < r_in ({r_in}) < r_out ({r_out})"));
    }
    if height <= 1e-6 {
        return Err("pipe height must be positive".into());
    }
    let segs = segs.clamp(3, MAX_CHORD_SEGS);
    let hz = height * 0.5;
    let mut m = PolyMesh::new();
    let mut ob = Vec::with_capacity(segs);
    let mut ot = Vec::with_capacity(segs);
    let mut ib = Vec::with_capacity(segs);
    let mut it = Vec::with_capacity(segs);
    for i in 0..segs {
        let a = 2.0 * PI * (i as f64) / (segs as f64);
        let (s, c) = a.sin_cos();
        ob.push(m.add_vert(Vec3::new(r_out * c, r_out * s, -hz)));
        ot.push(m.add_vert(Vec3::new(r_out * c, r_out * s, hz)));
        ib.push(m.add_vert(Vec3::new(r_in * c, r_in * s, -hz)));
        it.push(m.add_vert(Vec3::new(r_in * c, r_in * s, hz)));
    }
    let s_top = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hz), Vec3::Z));
    let s_bot = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, -hz), -Vec3::Z));
    let (outer_sr, inner_sr) = if segs >= MIN_ANALYTIC_CURVED_SEGS {
        let so = m.add_surface(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r_out));
        let si = m.add_surface(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r_in));
        (Some(SurfaceRef::new(so, true)), Some(SurfaceRef::new(si, false)))
    } else {
        (None, None)
    };
    for i in 0..segs {
        let j = (i + 1) % segs;
        // Outer wall (outward normal)
        let fo = m.add_face(smallvec![ob[i], ob[j], ot[j], ot[i]], op_id, Some("side"));
        if let Some(sr) = outer_sr {
            m.faces[fo].surface = Some(sr);
        } else {
            let n = m.face_normal(fo);
            if n.len_sq() > 0.5 {
                let sid = m.add_surface(AnalyticSurface::plane(m.verts[ob[i]], n));
                m.faces[fo].surface = Some(SurfaceRef::new(sid, true));
            }
        }
        // Inner bore (inward normal toward Z axis)
        let fi = m.add_face(smallvec![ib[j], ib[i], it[i], it[j]], op_id, Some("bore"));
        if let Some(sr) = inner_sr {
            m.faces[fi].surface = Some(sr);
        } else {
            let n = m.face_normal(fi);
            if n.len_sq() > 0.5 {
                let sid = m.add_surface(AnalyticSurface::plane(m.verts[ib[j]], n));
                m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
            }
        }
        // Top annulus (+Z normal)
        let ft = m.add_face(smallvec![ot[i], ot[j], it[j], it[i]], op_id, Some("top"));
        m.faces[ft].surface = Some(SurfaceRef::new(s_top, true));
        // Bottom annulus (-Z normal)
        let fb = m.add_face(smallvec![ob[j], ob[i], ib[i], ib[j]], op_id, Some("bottom"));
        m.faces[fb].surface = Some(SurfaceRef::new(s_bot, true));
    }
    m.ensure_outward_winding();
    Ok(m)
}

/// Validate finite 2D polygon vertices, ensure nonzero perimeter, and orient CCW while
/// preserving vertex 0 at index 0.
fn normalize_ccw_ring_2d(pts_raw: &[(f64, f64)]) -> Result<Vec<(f64, f64)>, String> {
    if pts_raw.len() < 3 {
        return Err("loft profile requires at least 3 2D points".into());
    }
    for &(x, y) in pts_raw {
        if !x.is_finite() || !y.is_finite() {
            return Err("loft profile contains non-finite coordinates".into());
        }
    }
    let m = pts_raw.len();
    let mut area2 = 0.0;
    for i in 0..m {
        let (x0, y0) = pts_raw[i];
        let (x1, y1) = pts_raw[(i + 1) % m];
        area2 += x0 * y1 - x1 * y0;
    }
    let pts: Vec<(f64, f64)> = if area2 < 0.0 {
        let mut rev: Vec<(f64, f64)> = pts_raw.iter().rev().copied().collect();
        rev.rotate_right(1);
        rev
    } else {
        pts_raw.to_vec()
    };
    let total: f64 = (0..m)
        .map(|i| {
            let a = pts[i];
            let b = pts[(i + 1) % m];
            (b.0 - a.0).hypot(b.1 - a.1)
        })
        .sum();
    if total < 1e-9 {
        return Err("loft profile has zero perimeter".into());
    }
    Ok(pts)
}

/// Resample a closed 2D CCW polygon to `n` vertices. When `pts_raw.len() <= n`, preserves every
/// original corner vertex exactly by subdividing edges proportionally to length; otherwise
/// resamples uniformly by perimeter arc-length.
fn resample_closed_2d(pts_raw: &[(f64, f64)], n: usize) -> Result<Vec<(f64, f64)>, String> {
    let pts = normalize_ccw_ring_2d(pts_raw)?;
    let m = pts.len();
    if m == n {
        return Ok(pts);
    }
    let seg_lens: Vec<f64> = (0..m)
        .map(|i| {
            let a = pts[i];
            let b = pts[(i + 1) % m];
            (b.0 - a.0).hypot(b.1 - a.1)
        })
        .collect();
    if m < n {
        let mut counts = vec![1usize; m];
        for _ in m..n {
            let mut best_i = 0usize;
            let mut best_step = -1.0f64;
            for i in 0..m {
                let step = seg_lens[i] / (counts[i] as f64);
                if step > best_step {
                    best_step = step;
                    best_i = i;
                }
            }
            counts[best_i] += 1;
        }
        let mut sampled = Vec::with_capacity(n);
        for i in 0..m {
            let a = pts[i];
            let b = pts[(i + 1) % m];
            let c = counts[i];
            for k in 0..c {
                let t = (k as f64) / (c as f64);
                sampled.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
        }
        return Ok(sampled);
    }
    let total: f64 = seg_lens.iter().sum();
    let mut cum = Vec::with_capacity(m + 1);
    let mut acc = 0.0f64;
    cum.push(acc);
    for &len in &seg_lens {
        acc += len;
        cum.push(acc);
    }
    let mut sampled = Vec::with_capacity(n);
    let mut seg = 0usize;
    for k in 0..n {
        let target = total * (k as f64) / (n as f64);
        while seg + 1 < m && cum[seg + 1] < target {
            seg += 1;
        }
        let s0 = cum[seg];
        let s1 = cum[seg + 1];
        let t = if s1 - s0 > 1e-12 { (target - s0) / (s1 - s0) } else { 0.0 };
        let a = pts[seg];
        let b = pts[(seg + 1) % m];
        sampled.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
    }
    Ok(sampled)
}

/// Cyclically rotate `curr` to minimize centered squared correspondence distance to `prev`.
/// Translation-invariant and twist-free on arbitrary concave, C-shaped, or pleated profiles.
fn align_ring_to_prev(prev: &[(f64, f64)], curr: &mut [(f64, f64)]) {
    let n = prev.len();
    if n == 0 || curr.len() != n {
        return;
    }
    let inv_n = 1.0 / (n as f64);
    let (mut px, mut py) = (0.0, 0.0);
    let (mut cx, mut cy) = (0.0, 0.0);
    for i in 0..n {
        px += prev[i].0;
        py += prev[i].1;
        cx += curr[i].0;
        cy += curr[i].1;
    }
    px *= inv_n;
    py *= inv_n;
    cx *= inv_n;
    cy *= inv_n;

    let mut best_shift = 0usize;
    let mut best_cost = f64::INFINITY;
    for shift in 0..n {
        let mut cost = 0.0;
        for (i, &(prev_x, prev_y)) in prev.iter().enumerate().take(n) {
            let j = (i + shift) % n;
            let dx = (curr[j].0 - cx) - (prev_x - px);
            let dy = (curr[j].1 - cy) - (prev_y - py);
            cost += dx * dx + dy * dy;
            if cost >= best_cost {
                break;
            }
        }
        if cost < best_cost - 1e-12 {
            best_cost = cost;
            best_shift = shift;
        }
    }
    curr.rotate_left(best_shift);
}

/// Watertight loft interpolating arbitrary 2D cross-section polygons across elevations `(z, poly_2d)`.
pub fn make_loft(sections: &[(f64, Vec<(f64, f64)>)], segs: usize, op_id: u32) -> Result<PolyMesh, String> {
    make_loft_ext(sections, segs, 0.0, true, op_id)
}

/// Extended watertight loft supporting concave-safe cyclic ring alignment (`align`) and
/// open-ended thin-walled hollow shells (`thickness > 0`, ideal for draped mantles, skirts,
/// sleeves, collars, and curved architectural drums without booleans).
pub fn make_loft_ext(
    sections: &[(f64, Vec<(f64, f64)>)],
    segs: usize,
    thickness: f64,
    align: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if sections.len() < 2 {
        return Err("loft requires at least 2 (z, profile) sections".into());
    }
    if !thickness.is_finite() || thickness < 0.0 {
        return Err(format!("loft thickness must be finite and >= 0 (got {thickness})"));
    }
    for (z, _) in sections {
        if !z.is_finite() {
            return Err("loft section z elevation must be finite".into());
        }
    }
    let segs = segs.clamp(8, 128);
    let mut ordered = sections.to_vec();
    ordered.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    if let Some(pair) = ordered.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(format!(
            "loft requires distinct section elevations (z={} is repeated)",
            pair[0].0
        ));
    }

    let same_count = {
        let n0 = ordered[0].1.len();
        n0 >= 3 && ordered.iter().skip(1).all(|(_, prof)| prof.len() == n0)
    };
    let mut rings_2d: Vec<(f64, Vec<(f64, f64)>)> = Vec::with_capacity(ordered.len());
    for (z, prof) in &ordered {
        let mut ring = if same_count {
            normalize_ccw_ring_2d(prof)?
        } else {
            resample_closed_2d(prof, segs)?
        };
        if align {
            if let Some((_, prev)) = rings_2d.last() {
                align_ring_to_prev(prev, &mut ring);
            }
        }
        rings_2d.push((*z, ring));
    }
    let ring_segs = rings_2d[0].1.len();

    if thickness > 1e-9 {
        let n_rings = rings_2d.len();
        let outer_pts: Vec<Vec<Vec3>> = rings_2d
            .iter()
            .map(|(z, ring)| ring.iter().map(|&(x, y)| Vec3::new(x, y, *z)).collect())
            .collect();

        // Accumulate smooth outward vertex normals from all incident outer quads
        let mut normals = vec![vec![Vec3::ZERO; ring_segs]; n_rings];
        for s in 0..(n_rings - 1) {
            for i in 0..ring_segs {
                let j = (i + 1) % ring_segs;
                let p00 = outer_pts[s][i];
                let p01 = outer_pts[s][j];
                let p11 = outer_pts[s + 1][j];
                let p10 = outer_pts[s + 1][i];
                let n_tri1 = (p01 - p00).cross(p11 - p00);
                let n_tri2 = (p11 - p00).cross(p10 - p00);
                let qn = n_tri1 + n_tri2;
                if qn.len_sq() > 1e-24 {
                    normals[s][i] += qn;
                    normals[s][j] += qn;
                    normals[s + 1][j] += qn;
                    normals[s + 1][i] += qn;
                }
            }
        }

        let mut m = PolyMesh::new();
        let mut outer_idx = Vec::with_capacity(n_rings);
        let mut inner_idx = Vec::with_capacity(n_rings);
        for s in 0..n_rings {
            let (mut cx, mut cy) = (0.0, 0.0);
            for p in &outer_pts[s] {
                cx += p.x;
                cy += p.y;
            }
            cx /= ring_segs as f64;
            cy /= ring_segs as f64;
            let mut o_ring = Vec::with_capacity(ring_segs);
            let mut i_ring = Vec::with_capacity(ring_segs);
            for i in 0..ring_segs {
                let p = outer_pts[s][i];
                let mut n = normals[s][i];
                if n.len_sq() <= 1e-24 {
                    n = Vec3::new(p.x - cx, p.y - cy, 0.0);
                }
                let unit_n = if n.len_sq() > 1e-24 { n.normalized() } else { Vec3::X };
                o_ring.push(m.add_vert(p));
                i_ring.push(m.add_vert(p - unit_n * thickness));
            }
            outer_idx.push(o_ring);
            inner_idx.push(i_ring);
        }

        for s in 0..(n_rings - 1) {
            for i in 0..ring_segs {
                let j = (i + 1) % ring_segs;
                m.add_face(
                    smallvec![outer_idx[s][i], outer_idx[s][j], outer_idx[s + 1][j], outer_idx[s + 1][i]],
                    op_id,
                    Some("loft"),
                );
                m.add_face(
                    smallvec![inner_idx[s][i], inner_idx[s + 1][i], inner_idx[s + 1][j], inner_idx[s][j]],
                    op_id,
                    Some("inner"),
                );
            }
        }
        let last = n_rings - 1;
        for i in 0..ring_segs {
            let j = (i + 1) % ring_segs;
            m.add_face(
                smallvec![outer_idx[0][i], inner_idx[0][i], inner_idx[0][j], outer_idx[0][j]],
                op_id,
                Some("bottom"),
            );
            m.add_face(
                smallvec![outer_idx[last][i], outer_idx[last][j], inner_idx[last][j], inner_idx[last][i]],
                op_id,
                Some("top"),
            );
        }
        m.ensure_outward_winding();
        return Ok(m);
    }

    let mut m = PolyMesh::new();
    let mut rings = Vec::with_capacity(rings_2d.len());
    for (z, resampled) in &rings_2d {
        let mut ring = Vec::with_capacity(ring_segs);
        for &(x, y) in resampled {
            ring.push(m.add_vert(Vec3::new(x, y, *z)));
        }
        rings.push(ring);
    }
    for s in 0..(rings.len() - 1) {
        for i in 0..ring_segs {
            let j = (i + 1) % ring_segs;
            m.add_face(
                smallvec![rings[s][i], rings[s][j], rings[s + 1][j], rings[s + 1][i]],
                op_id,
                Some("loft"),
            );
        }
    }
    let bot_rev: smallvec::SmallVec<[usize; 4]> = rings[0].iter().rev().copied().collect();
    m.add_face(bot_rev, op_id, Some("bottom"));
    let top_f: smallvec::SmallVec<[usize; 4]> = rings
        .last()
        .expect("loft produces at least two rings")
        .iter()
        .copied()
        .collect();
    m.add_face(top_f, op_id, Some("top"));
    m.ensure_outward_winding();
    Ok(m)
}

/// Watertight thickened 3D parametric surface sheet built from a `rows x cols` grid of 3D points.
/// When `wrap_u == false`, emits an open-edged curved cloth/panel/cape/canopy patch (genus 0)
/// sealed cleanly along all four rims. When `wrap_u == true`, wraps seamlessly around the U
/// columns to form a draped 3D mantle/poncho/skirt (genus 1) with arbitrary non-planar rims.
pub fn make_sheet(
    grid: &[Vec<Vec3>],
    thickness: f64,
    wrap_u: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let rows = grid.len();
    if rows < 2 {
        return Err("sheet requires at least 2 rows of 3D points".into());
    }
    let cols = grid[0].len();
    let min_cols = if wrap_u { 3 } else { 2 };
    if cols < min_cols {
        return Err(format!("sheet requires at least {min_cols} columns per row (got {cols})"));
    }
    if rows * cols > 65_536 {
        return Err(format!("sheet grid too large ({rows}x{cols} > 65536 vertices)"));
    }
    for (r, row) in grid.iter().enumerate() {
        if row.len() != cols {
            return Err(format!(
                "sheet row {r} has {} points, expected uniform {cols}",
                row.len()
            ));
        }
        for p in row {
            if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
                return Err("sheet grid contains non-finite coordinates".into());
            }
        }
    }
    if !thickness.is_finite() || thickness <= 1e-6 {
        return Err(format!("sheet thickness must be finite and > 0 (got {thickness})"));
    }

    let n_u = if wrap_u { cols } else { cols - 1 };
    let mut normals = vec![vec![Vec3::ZERO; cols]; rows];
    for r in 0..(rows - 1) {
        for c in 0..n_u {
            let cn = (c + 1) % cols;
            let p00 = grid[r][c];
            let p01 = grid[r][cn];
            let p11 = grid[r + 1][cn];
            let p10 = grid[r + 1][c];
            let qn = (p01 - p00).cross(p11 - p00) + (p11 - p00).cross(p10 - p00);
            if qn.len_sq() > 1e-24 {
                normals[r][c] += qn;
                normals[r][cn] += qn;
                normals[r + 1][cn] += qn;
                normals[r + 1][c] += qn;
            }
        }
    }

    let mut any_valid_n = Vec3::Z;
    'find_valid: for row in normals.iter().take(rows) {
        for n in row.iter().take(cols) {
            if n.len_sq() > 1e-24 {
                any_valid_n = n.normalized();
                break 'find_valid;
            }
        }
    }

    let half_t = 0.5 * thickness;
    let mut m = PolyMesh::new();
    let mut front = vec![vec![0usize; cols]; rows];
    let mut back = vec![vec![0usize; cols]; rows];
    for r in 0..rows {
        for c in 0..cols {
            let n = if normals[r][c].len_sq() > 1e-24 {
                normals[r][c].normalized()
            } else {
                let mut fb = Vec3::ZERO;
                for (dr, dc) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                    let nr = r as isize + dr;
                    let nc = c as isize + dc;
                    if nr >= 0 && nr < rows as isize && nc >= 0 && nc < cols as isize {
                        let cand = normals[nr as usize][nc as usize];
                        if cand.len_sq() > 1e-24 {
                            fb += cand.normalized();
                        }
                    }
                }
                if fb.len_sq() > 1e-24 { fb.normalized() } else { any_valid_n }
            };
            let p = grid[r][c];
            front[r][c] = m.add_vert(p + n * half_t);
            back[r][c] = m.add_vert(p - n * half_t);
        }
    }

    for r in 0..(rows - 1) {
        for c in 0..n_u {
            let cn = (c + 1) % cols;
            m.add_face(
                smallvec![front[r][c], front[r][cn], front[r + 1][cn], front[r + 1][c]],
                op_id,
                Some("front"),
            );
            m.add_face(
                smallvec![back[r][c], back[r + 1][c], back[r + 1][cn], back[r][cn]],
                op_id,
                Some("back"),
            );
        }
    }

    let last_r = rows - 1;
    for c in 0..n_u {
        let cn = (c + 1) % cols;
        m.add_face(
            smallvec![front[0][c], back[0][c], back[0][cn], front[0][cn]],
            op_id,
            Some("rim"),
        );
        m.add_face(
            smallvec![front[last_r][c], front[last_r][cn], back[last_r][cn], back[last_r][c]],
            op_id,
            Some("rim"),
        );
    }

    if !wrap_u {
        let last_c = cols - 1;
        for r in 0..(rows - 1) {
            m.add_face(
                smallvec![front[r][0], front[r + 1][0], back[r + 1][0], back[r][0]],
                op_id,
                Some("rim"),
            );
            m.add_face(
                smallvec![front[r][last_c], back[r][last_c], back[r + 1][last_c], front[r + 1][last_c]],
                op_id,
                Some("rim"),
            );
        }
    }

    m.ensure_outward_winding();
    Ok(m)
}

/// Rings per pitch that `make_thread` keeps for the trapezoid profile.
pub const THREAD_RINGS_PER_PITCH: usize = 8;
/// Upper bound on thread rings (256 turns at full resolution; 2048 x 96 segs < 200k verts).
pub const THREAD_MAX_RINGS: usize = 2048;

/// Number of z rings `make_thread` uses: 8 per pitch, at least 8, at most `THREAD_MAX_RINGS`.
pub fn thread_ring_count(turns: f64) -> usize {
    ((turns * THREAD_RINGS_PER_PITCH as f64).ceil() as usize).clamp(8, THREAD_MAX_RINGS)
}

/// Watertight 3D-printable helical screw thread shaft aligned with Z (z in [0, pitch * turns]).
/// Uses smooth trapezoidal V-thread radial displacement with clean entry/exit runout tapers.
pub fn make_thread(
    r_minor: f64,
    r_major: f64,
    pitch: f64,
    turns: f64,
    segs_per_turn: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !r_minor.is_finite()
        || !r_major.is_finite()
        || r_minor <= 1e-5
        || r_major <= r_minor + 1e-5
    {
        return Err("thread requires finite 0 < r_minor < r_major".into());
    }
    if !pitch.is_finite() || !turns.is_finite() || pitch <= 1e-5 || turns <= 0.25 {
        return Err("thread requires finite pitch > 0 and turns > 0.25".into());
    }
    if !(pitch * turns).is_finite() || pitch * turns > 1e9 || r_major > 1e9 {
        return Err("thread dimensions exceed finite geometric bounds".into());
    }
    let segs = segs_per_turn.clamp(12, 96);
    let height = pitch * turns;
    // Keep 8 rings per pitch for any length (the old cap of 128 rings aliased the helix past 16 turns).
    let n_rings = thread_ring_count(turns);
    let depth = r_major - r_minor;

    let mut m = PolyMesh::new();
    let mut rings = Vec::with_capacity(n_rings + 1);
    for ir in 0..=n_rings {
        let u = (ir as f64) / (n_rings as f64);
        let z = u * height;
        // Smooth entry/exit thread fade over first & last 0.35 pitch so end caps stay exact circles
        let fade_lo = (z / (0.35 * pitch)).clamp(0.0, 1.0);
        let fade_hi = ((height - z) / (0.35 * pitch)).clamp(0.0, 1.0);
        let fade = fade_lo.min(fade_hi);

        let mut ring = Vec::with_capacity(segs);
        for j in 0..segs {
            let frac = (j as f64) / (segs as f64);
            let a = 2.0 * PI * frac;
            let phase = ((z / pitch) - frac).rem_euclid(1.0);
            // Crisp ISO-style trapezoidal thread profile: root flat -> flank -> crest flat -> flank
            let wave = if phase < 0.12 {
                0.0
            } else if phase < 0.44 {
                (phase - 0.12) / 0.32
            } else if phase < 0.56 {
                1.0
            } else if phase < 0.88 {
                1.0 - (phase - 0.56) / 0.32
            } else {
                0.0
            };
            let r = r_minor + depth * wave * fade;
            let (s, c) = a.sin_cos();
            ring.push(m.add_vert(Vec3::new(r * c, r * s, z)));
        }
        rings.push(ring);
    }

    for ir in 0..n_rings {
        for j in 0..segs {
            let nj = (j + 1) % segs;
            m.add_face(
                smallvec![rings[ir][j], rings[ir][nj], rings[ir + 1][nj], rings[ir + 1][j]],
                op_id,
                Some("thread"),
            );
        }
    }
    let bot_rev: smallvec::SmallVec<[usize; 4]> = rings[0].iter().rev().copied().collect();
    m.add_face(bot_rev, op_id, Some("bottom"));
    let top_f: smallvec::SmallVec<[usize; 4]> = rings
        .last()
        .expect("loft produces at least two rings")
        .iter()
        .copied()
        .collect();
    m.add_face(top_f, op_id, Some("top"));
    m.ensure_outward_winding();
    Ok(m)
}

/// Sweep an arbitrary closed 2D cross-section polygon along a 3D polyline using twist-free
/// parallel transport frames and miter joints (ideal for I-beams, channels, gaskets, rails, handles).
pub fn make_sweep(
    profile_2d: &[(f64, f64)],
    path: &[Vec3],
    closed: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if profile_2d.len() < 3 {
        return Err("sweep requires a 2D profile with at least 3 points".into());
    }
    if path.len() < 2 {
        return Err("sweep requires a 3D path with at least 2 points".into());
    }
    if profile_2d
        .iter()
        .any(|&(x, y)| !x.is_finite() || !y.is_finite())
    {
        return Err("sweep profile contains non-finite coordinates".into());
    }
    if path.iter().any(|p| !p.is_finite()) {
        return Err("sweep path contains non-finite coordinates".into());
    }
    // Ensure CCW profile in 2D
    let mut area2 = 0.0;
    let np = profile_2d.len();
    for i in 0..np {
        let (x0, y0) = profile_2d[i];
        let (x1, y1) = profile_2d[(i + 1) % np];
        area2 += x0 * y1 - x1 * y0;
    }
    if !area2.is_finite() || area2.abs() <= 1e-12 {
        return Err("sweep requires a non-degenerate 2D profile with non-zero area".into());
    }
    let prof: Vec<(f64, f64)> = if area2 < 0.0 {
        profile_2d.iter().rev().copied().collect()
    } else {
        profile_2d.to_vec()
    };

    let (path, closed) = weld_loop_end(path, closed, &prof);
    let path = path.as_slice();
    let n = path.len();
    let mut m = PolyMesh::new();
    let rings = add_sweep_rings(&mut m, path, closed, Vec3::Z, "sweep", &|_| prof.clone())?;

    let seg_count = if closed { n } else { n - 1 };
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        for j in 0..np {
            let nj = (j + 1) % np;
            m.add_face(
                smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]],
                op_id,
                Some("sweep"),
            );
        }
    }
    if !closed {
        let start_cap: smallvec::SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: smallvec::SmallVec<[usize; 4]> = rings[n - 1].iter().rev().copied().collect();
        m.add_face(end_cap, op_id, Some("cap_end"));
    }
    m.ensure_outward_winding();
    Ok(m)
}

/// Watertight 3D extruded block-stroke typography centered in XY, resting on z in [0, depth].
/// Supports A-Z (lowercase renders as uppercase), 0-9, spaces and `- . _ : / , ' ! ? ( ) [ ] + = % # & ; < > * $`
/// for embossed/debossed CAD labels.
pub fn make_text_3d(text: &str, height: f64, depth: f64, op_id: u32) -> Result<PolyMesh, String> {
    if text.trim().is_empty() {
        return Err("text3d requires non-empty text".into());
    }
    if text.chars().count() > 64 {
        return Err("text3d exceeds maximum of 64 characters".into());
    }
    if !height.is_finite() || !depth.is_finite() || height <= 1e-5 || depth <= 1e-5 {
        return Err("text3d height and depth must be positive".into());
    }
    let glyph = |ch: char| -> [u8; 7] {
        match ch.to_ascii_uppercase() {
            'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
            'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
            'C' => [0b01111, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b01111],
            'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
            'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
            'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
            'G' => [0b01111, 0b10000, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
            'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
            'I' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b11111],
            'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
            'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
            'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
            'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
            'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
            'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
            'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
            'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
            'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
            'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
            'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
            'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
            'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
            'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
            'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
            'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
            'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
            '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
            '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
            '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
            '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
            '4' => [0b10010, 0b10010, 0b10010, 0b11111, 0b00010, 0b00010, 0b00010],
            '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
            '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
            '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
            '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
            '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
            '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
            '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
            '_' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111],
            ':' => [0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000],
            '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
            ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b00100, 0b01000],
            '\'' => [0b00100, 0b00100, 0b01000, 0b00000, 0b00000, 0b00000, 0b00000],
            '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
            '?' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100],
            '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
            ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
            '[' => [0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110],
            ']' => [0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110],
            '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
            '=' => [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000],
            '%' => [0b11000, 0b11001, 0b00010, 0b00100, 0b01000, 0b10011, 0b00011],
            '#' => [0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010],
            '&' => [0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101],
            ';' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b00100, 0b01000],
            '<' => [0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010],
            '>' => [0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000],
            '*' => [0b00000, 0b00100, 0b10101, 0b01110, 0b10101, 0b00100, 0b00000],
            '$' => [0b00100, 0b01111, 0b10100, 0b01110, 0b00101, 0b11110, 0b00100],
            _ => [0; 7],
        }
    };

    let chars: Vec<char> = text.chars().collect();
    // A character outside the built-in 5x7 font would render as a blank cell: refuse it by name
    // instead of silently dropping part of the text.
    let mut unsupported: Vec<char> = Vec::new();
    for &ch in &chars {
        if ch != ' ' && glyph(ch) == [0; 7] && !unsupported.contains(&ch) {
            unsupported.push(ch);
        }
    }
    if !unsupported.is_empty() {
        let list: Vec<String> = unsupported
            .iter()
            .map(|c| {
                if c.is_control() {
                    format!("'{}'", c.escape_default())
                } else {
                    format!("'{c}'")
                }
            })
            .collect();
        return Err(format!(
            "text3d: unsupported character(s) {} (the built-in font has A-Z, 0-9, space and - . _ : / , ' ! ? ( ) [ ] + = % # & ; < > * $ only; lowercase renders as uppercase)",
            list.join(" ")
        ));
    }
    let cell = height / 7.0;
    let pitch_x = cell * 6.0;
    let total_w = (chars.len() as f64) * pitch_x - cell;
    let x_off = -0.5 * total_w;
    let y_off = -0.5 * height;

    // Emit merged horizontal pixel runs as disjoint watertight bars with a 4% inter-row gap
    // so adjacent rows never share non-manifold edges.
    let mut out = PolyMesh::new();
    let gap = cell * 0.04;
    for (ci, &ch) in chars.iter().enumerate() {
        let rows = glyph(ch);
        let gx = x_off + (ci as f64) * pitch_x;
        for (ry, &bits) in rows.iter().enumerate() {
            let mut col = 0usize;
            while col < 5 {
                if (bits >> (4 - col)) & 1 == 0 {
                    col += 1;
                    continue;
                }
                let start = col;
                while col < 5 && ((bits >> (4 - col)) & 1) != 0 {
                    col += 1;
                }
                let run_w = ((col - start) as f64) * cell - gap;
                let bar_h = cell - gap;
                let cx = gx + ((start as f64) + 0.5 * ((col - start) as f64)) * cell;
                let cy = y_off + ((6 - ry) as f64 + 0.5) * cell;
                let mut bar = make_box(run_w, bar_h, depth, op_id);
                bar.translate(Vec3::new(cx, cy, depth * 0.5));
                out.append_mesh(&bar);
            }
        }
    }
    if out.faces.is_empty() {
        return Err("text3d produced no visible glyphs".into());
    }
    out.tag_all_faces("text");
    Ok(out)
}

/// Watertight involute-approximated metric spur gear aligned with Z, centered at origin
/// (`z in [-height/2, +height/2]`), with tooth 0 centered on the +X axis (angle 0).
///
/// Two meshing gears of the same `module` with tooth counts `z1` and `z2` placed at center
/// distance `module * (z1 + z2) / 2` (with gear 2 rotated by `180 / z2` deg for even `z2`)
/// mesh cleanly with positive clearance.
pub fn make_gear(
    teeth: usize,
    module: f64,
    height: f64,
    pressure_angle_deg: f64,
    bore: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    make_gear_helical(teeth, module, height, pressure_angle_deg, bore, 0.0, None, op_id)
}

/// [`make_gear`] with a helix angle (degrees, -60..=60; 0 = spur). A helical gear's teeth turn about
/// Z by `height * tan(helix) / pitch_radius` over its height, centred on the mid-plane so tooth 0
/// stays on +X at z = 0; mating gears take opposite angles. The flanks are built in `helix_steps`
/// bands (default from the twist, 4-32) and each end face is triangulated once, far fewer faces
/// than `deform("twist")` on a spur gear. From upstream Sculta (#466).
#[expect(clippy::too_many_arguments, reason = "gear dimensions plus helix angle and steps")]
pub fn make_gear_helical(
    teeth: usize,
    module: f64,
    height: f64,
    pressure_angle_deg: f64,
    bore: f64,
    helix_deg: f64,
    helix_steps: Option<usize>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !helix_deg.is_finite() || helix_deg.abs() > 60.0 {
        return Err(format!("gear: helix angle must be in -60..=60 degrees (got {helix_deg})"));
    }
    if !(4..=200).contains(&teeth) {
        return Err(format!("gear: teeth must be in 4..=200 (got {teeth})"));
    }
    if !module.is_finite() || module <= 1e-6 {
        return Err(format!("gear: module must be finite and > 0 (got {module})"));
    }
    if !height.is_finite() || height <= 1e-6 {
        return Err(format!("gear: height must be finite and > 0 (got {height})"));
    }
    if !pressure_angle_deg.is_finite() || !(5.0..=45.0).contains(&pressure_angle_deg) {
        return Err(format!(
            "gear: pressure_angle must be in 5..=45 degrees (got {pressure_angle_deg})"
        ));
    }
    if !bore.is_finite() || bore < 0.0 {
        return Err(format!("gear: bore radius must be finite and >= 0 (got {bore})"));
    }

    let z = teeth as f64;
    let rp = module * z * 0.5;
    let addendum = module;
    let dedendum = 1.25 * module;
    let ra = rp + addendum;
    let rf = (rp - dedendum).max(0.1 * rp);
    let alpha = pressure_angle_deg.to_radians();
    let rb = rp * alpha.cos();

    if bore > 0.0 && bore >= rf - 1e-4 {
        return Err(format!(
            "gear: bore radius ({bore:.4}) must be smaller than root radius ({rf:.4})"
        ));
    }

    let inv_p = alpha.tan() - alpha;
    // Standard circumferential backlash per gear (~0.04 * module) ensures meshing teeth clear cleanly.
    let backlash_half_ang = (0.04 * module) / (2.0 * rp);
    let half_tooth_ang = (PI / (2.0 * z)) - backlash_half_ang;
    let half_pitch = PI / z;
    let max_half_ang = half_pitch * 0.92;
    let min_tip_ang = (half_pitch * 0.06).min(0.01);

    let inv_at_r = |r: f64| -> f64 {
        if r <= rb {
            0.0
        } else {
            let phi = (rb / r).clamp(-1.0, 1.0).acos();
            phi.tan() - phi
        }
    };
    let raw_half_ang = |r: f64| -> f64 { half_tooth_ang + inv_p - inv_at_r(r) };

    let r_start = rb.max(rf);
    // Truncate tip radius if flanks would otherwise cross (extreme low-tooth / high-pressure-angle gears).
    let r_tip = if raw_half_ang(ra) >= min_tip_ang {
        ra
    } else {
        let mut lo = r_start;
        let mut hi = ra;
        for _ in 0..24 {
            let mid = 0.5 * (lo + hi);
            if raw_half_ang(mid) >= min_tip_ang {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    };

    let has_root_step = rf < rb - 1e-6 * module;
    let n_flank: usize = if teeth <= 64 { 4 } else { 3 };
    let mut flank_samples: Vec<(f64, f64)> = Vec::with_capacity(n_flank);
    for j in 0..n_flank {
        let t = (j as f64) / ((n_flank - 1) as f64);
        let r = r_start + t * (r_tip - r_start);
        let ang = raw_half_ang(r).clamp(min_tip_ang, max_half_ang);
        flank_samples.push((r, ang));
    }
    let root_ang = flank_samples[0].1;
    let tip_ang = flank_samples[n_flank - 1].1;
    // Only emit arc midpoints when arc curvature clearly exceeds self-intersection plane_eps (1e-7 * scale).
    let emit_valley_mid = (half_pitch - root_ang) > 0.015;
    let emit_tip_mid = tip_ang > 0.015;
    let pts_per_tooth = (if emit_valley_mid { 1 } else { 0 })
        + (if has_root_step { 2 } else { 0 })
        + 2 * n_flank
        + (if emit_tip_mid { 1 } else { 0 });
    let mut profile: Vec<(f64, f64)> = Vec::with_capacity(teeth * pts_per_tooth);

    for k in 0..teeth {
        let theta_c = 2.0 * PI * (k as f64) / z;
        // Valley midpoint on root circle (when wide enough to avoid near-collinear slivers)
        if emit_valley_mid {
            let (sv, cv) = (theta_c - half_pitch).sin_cos();
            profile.push((rf * cv, rf * sv));
        }

        // Lower root corner (when root circle lies below base circle)
        if has_root_step {
            let (sr, cr) = (theta_c - root_ang).sin_cos();
            profile.push((rf * cr, rf * sr));
        }

        // Lower involute flank (from r_start up to r_tip)
        for &(r, ang) in &flank_samples {
            let (s, c) = (theta_c - ang).sin_cos();
            profile.push((r * c, r * s));
        }

        // Tip midpoint (places tooth 0 tip cleanly at (r_tip, 0) on +X when arc is wide enough)
        if emit_tip_mid {
            let (st, ct) = theta_c.sin_cos();
            profile.push((r_tip * ct, r_tip * st));
        }

        // Upper involute flank (from r_tip down to r_start)
        for &(r, ang) in flank_samples.iter().rev() {
            let (s, c) = (theta_c + ang).sin_cos();
            profile.push((r * c, r * s));
        }

        // Upper root corner
        if has_root_step {
            let (sr, cr) = (theta_c + root_ang).sin_cos();
            profile.push((rf * cr, rf * sr));
        }
    }

    let hz = height * 0.5;
    let bore_hole = (bore > 0.0).then(|| {
        let bore_segs = 32usize;
        (0..bore_segs)
            .map(|i| {
                let (s, c) = (2.0 * PI * (i as f64) / (bore_segs as f64)).sin_cos();
                (bore * c, bore * s)
            })
            .collect::<Vec<_>>()
    });
    if helix_deg.abs() > 1e-9 {
        return Ok(helical_gear_mesh(&profile, bore_hole.as_deref(), height, rp, helix_deg, helix_steps, op_id));
    }
    if let Some(hole) = bore_hole {
        crate::curves::make_extrude_2d_with_holes(&profile, &[hole], -hz, hz, op_id)
    } else {
        let mut mesh = make_extrude_2d(&profile, -hz, hz, op_id)?;
        // Give each tooth its own cap sector around a convex hub. Subdivision then
        // avoids a single face point joined to every tip and flank on the gear.
        let top = mesh.faces.pop().ok_or("gear: missing top cap")?;
        let bottom = mesh.faces.pop().ok_or("gear: missing bottom cap")?;
        for (cap, reverse) in [(top, false), (bottom, true)] {
            let rim = |i: usize| {
                cap.verts[if reverse { profile.len() - 1 - i } else { i }]
            };
            let hub: Vec<usize> = (0..teeth)
                .map(|i| {
                    let p = mesh.verts[rim(i * pts_per_tooth)];
                    let radius = (p.x * p.x + p.y * p.y).sqrt();
                    mesh.add_vert(Vec3::new(p.x * rf / (2.0 * radius), p.y * rf / (2.0 * radius), p.z))
                })
                .collect();

            let mut add_cap_face = |mut vertices: smallvec::SmallVec<[usize; 4]>| {
                if reverse { vertices.reverse(); }
                let fi = mesh.add_face(vertices, op_id, None);
                mesh.faces[fi].tags = cap.tags.clone();
                mesh.faces[fi].surface = cap.surface;
            };
            for i in 0..teeth {
                let next = (i + 1) % teeth;
                let mut sector: smallvec::SmallVec<[usize; 4]> = (0..=pts_per_tooth)
                    .map(|k| rim((i * pts_per_tooth + k) % profile.len()))
                    .collect();
                sector.extend([hub[next], hub[i]]);
                add_cap_face(sector);
            }
            add_cap_face(hub.into_iter().collect());
        }
        Ok(mesh)
    }
}

/// The helical gear body: `profile` (counter-clockwise) and the optional bore circle twisted about Z
/// in bands over `height`, with flat end faces. From upstream Sculta (#466).
fn helical_gear_mesh(
    profile: &[(f64, f64)],
    bore: Option<&[(f64, f64)]>,
    height: f64,
    pitch_r: f64,
    helix_deg: f64,
    helix_steps: Option<usize>,
    op_id: u32,
) -> PolyMesh {
    let hz = height * 0.5;
    let twist = height * helix_deg.to_radians().tan() / pitch_r;
    let steps = helix_steps
        .unwrap_or_else(|| ((twist.abs().to_degrees() / 4.0).ceil() as usize).clamp(4, 32))
        .clamp(2, 64);
    let mut m = PolyMesh::new();
    let rings = |m: &mut PolyMesh, loop2d: &[(f64, f64)]| -> Vec<Vec<usize>> {
        (0..=steps)
            .map(|layer| {
                let u = layer as f64 / steps as f64;
                let (s, c) = (twist * (u - 0.5)).sin_cos();
                let z = -hz + height * u;
                loop2d.iter().map(|&(x, y)| m.add_vert(Vec3::new(x * c - y * s, x * s + y * c, z))).collect()
            })
            .collect()
    };
    let outer = rings(&mut m, profile);
    let n = profile.len();
    for w in outer.windows(2) {
        for i in 0..n {
            let ni = (i + 1) % n;
            // two triangles per band quad, so every face stays planar
            m.add_face(smallvec![w[0][i], w[0][ni], w[1][ni]], op_id, Some("side"));
            m.add_face(smallvec![w[0][i], w[1][ni], w[1][i]], op_id, Some("side"));
        }
    }
    let mut holes: [Vec<crate::curves::HoleLoop2d>; 2] = [Vec::new(), Vec::new()];
    if let Some(hole) = bore {
        let inner = rings(&mut m, hole);
        let k = hole.len();
        for w in inner.windows(2) {
            for i in 0..k {
                let ni = (i + 1) % k;
                m.add_face(smallvec![w[0][i], w[1][ni], w[0][ni]], op_id, Some("bore"));
                m.add_face(smallvec![w[0][i], w[1][i], w[1][ni]], op_id, Some("bore"));
            }
        }
        // the cap triangulation takes holes clockwise
        let ccw = crate::curves::poly_area_2d(hole) > 0.0;
        for (slot, ring) in holes.iter_mut().zip([&inner[0], &inner[steps]]) {
            let (mut pts, mut ids) = (hole.to_vec(), ring.clone());
            if ccw {
                pts.reverse();
                ids.reverse();
            }
            slot.push((pts, ids));
        }
    }
    for [a, b, c] in crate::curves::triangulate_polygon_with_holes_2d(profile, &outer[0], &holes[0]) {
        m.add_face(smallvec![a, c, b], op_id, Some("bottom"));
    }
    for [a, b, c] in crate::curves::triangulate_polygon_with_holes_2d(profile, &outer[steps], &holes[1]) {
        m.add_face(smallvec![a, b, c], op_id, Some("top"));
    }
    m.ensure_outward_winding();
    m
}

/// A turn with cos(turn / 2) below this doubles back on itself: its miter would be over a million
/// times the cross-section, too long for the self-intersection test (tolerance 1e-7 of the part's
/// size) to still resolve the cross-section.
const MIN_MITER_COS: f64 = 1e-6;

/// Adds the cross-section rings of a polyline sweep with miter joints to `m` and returns their
/// vertex indices, one ring per path point (shared by `make_tube`, `make_sweep` and
/// `curves::make_sweep_advanced`). `section(i)` is the 2D cross-section at path point `i`; `path`
/// has at least 2 points.
///
/// Each segment carries a frame, turned from the previous segment's by the minimal rotation between
/// their directions, so a straight run never twists, even on a non-planar path. The first frame is
/// built for the direction at point 0 (the first segment of an open path, `p[1] - p[n-1]` on a
/// closed one): its normal is `direction x up`, or `direction x X` within about 26 degrees of the
/// `up` axis. At a turn the ring lies on the miter plane, through the point and normal to the
/// bisector of the two segment directions: each cross-section point is placed in its segment's
/// frame and slid along the segment onto that plane. Both runs then keep their exact cross-section
/// up to the joint and meet in the same ring, which is stretched by 1 / cos(turn / 2) across the
/// bend.
///
/// Errors name what cannot be built instead of returning a folded solid: a duplicate point, a turn
/// that doubles back (it has no miter plane), and a segment too short for the miters at its ends.
/// A sweep path whose last point repeats its first is a closed loop written out in full (`for i in
/// range(n + 1)` round a circle): drop the repeat, which would be a zero-length segment (or two caps
/// on one spot), and close the loop so the seam ring is shared.
pub(crate) fn weld_loop_end(path: &[Vec3], closed: bool, profile: &[(f64, f64)]) -> (Vec<Vec3>, bool) {
    let reach = profile.iter().fold(0.0f64, |r, &(x, y)| r.max(x.hypot(y)));
    let tol = (reach * 1e-6).max(1e-12);
    match (path.first(), path.last()) {
        (Some(&a), Some(&b)) if path.len() >= 4 && (b - a).len() <= tol => (path[..path.len() - 1].to_vec(), true),
        _ => (path.to_vec(), closed),
    }
}

pub(crate) fn add_sweep_rings(
    m: &mut PolyMesh,
    path: &[Vec3],
    closed: bool,
    up: Vec3,
    what: &str,
    section: &dyn Fn(usize) -> Vec<(f64, f64)>,
) -> Result<Vec<Vec<usize>>, String> {
    let n = path.len();
    let seg_count = if closed { n } else { n - 1 };
    let mut dirs = Vec::with_capacity(seg_count);
    for k in 0..seg_count {
        let d = (path[(k + 1) % n] - path[k]).normalized();
        if d.len_sq() < 1e-12 {
            return Err(format!("{what} path contains duplicate adjacent points"));
        }
        dirs.push(d);
    }
    // `normal` turned by the minimal rotation from direction `from` to `to` (None if parallel).
    let turn = |normal: Vec3, from: Vec3, to: Vec3| {
        let axis = from.cross(to);
        let sin_a = axis.len();
        let angle = sin_a.atan2(from.dot(to).clamp(-1.0, 1.0));
        (sin_a > 1e-9).then(|| rodrigues(normal, axis / sin_a, angle).normalized())
    };
    // The first frame is built for the direction at point 0 and turned onto the first segment. On a
    // closed path that direction is `p[1] - p[n-1]`, which keeps the profile's roll against the loop.
    let seed = if closed { (path[1] - path[n - 1]).normalized() } else { dirs[0] };
    let seed = if seed.len_sq() < 1e-12 { dirs[0] } else { seed };
    let mut normal = if seed.dot(up).abs() < 0.9 {
        seed.cross(up).normalized()
    } else {
        seed.cross(Vec3::X).normalized()
    };
    normal = turn(normal, seed, dirs[0]).unwrap_or(normal);
    let mut binormal = dirs[0].cross(normal).normalized();
    let mut frames = Vec::with_capacity(seg_count);
    frames.push((normal, binormal));
    for k in 1..seg_count {
        if let Some(turned) = turn(normal, dirs[k - 1], dirs[k]) {
            normal = turned;
            binormal = dirs[k].cross(normal).normalized();
        }
        frames.push((normal, binormal));
    }
    if closed {
        close_frame_loop(path, &dirs, &mut frames, &turn);
    }

    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(n);
    for (i, &origin) in path.iter().enumerate() {
        // The ring comes from the segment leaving the point; an open path's last point has none.
        let k = if closed || i + 1 < n { i } else { i - 1 };
        let incoming = if closed {
            Some(dirs[(i + n - 1) % n])
        } else if i > 0 && i + 1 < n {
            Some(dirs[i - 1])
        } else {
            None
        };
        let mut miter = None;
        if let Some(d_in) = incoming {
            let bisector = d_in + dirs[k];
            if 0.5 * bisector.len() < MIN_MITER_COS {
                return Err(format!(
                    "{what}: path turns back on itself at ({}, {}, {}): a 180-degree turn has no miter joint (widen the U-turn with an extra point)",
                    origin.x, origin.y, origin.z
                ));
            }
            if d_in.cross(dirs[k]).len() > 1e-9 {
                miter = Some(bisector.normalized());
            }
        }
        let (normal, binormal, dir) = (frames[k].0, frames[k].1, dirs[k]);
        let ring = section(i).into_iter().map(|(x, y)| match miter {
            None => origin + normal * x + binormal * y,
            Some(plane) => {
                let o = normal * x + binormal * y;
                origin + o - dir * (o.dot(plane) / dir.dot(plane))
            }
        });
        rings.push(ring.collect());
    }

    // A miter that reaches past the far end of its segment makes some cross-section point run
    // backwards along the segment, folding the solid over itself between two rings. The
    // triangle-pair self-intersection test can miss such a fold, so it is refused here.
    for k in 0..seg_count {
        let (a, b) = (path[k], path[(k + 1) % n]);
        let min_run = 1e-9 * (b - a).len();
        if rings[k].iter().zip(&rings[(k + 1) % n]).any(|(p, q)| (*q - *p).dot(dirs[k]) <= min_run) {
            return Err(format!(
                "{what}: the segment from ({}, {}, {}) to ({}, {}, {}) is too short for the miter joints at its ends, so the sweep self-intersects (lengthen it, soften the turn or shrink the cross-section)",
                a.x, a.y, a.z, b.x, b.y, b.z
            ));
        }
    }
    Ok(rings.into_iter().map(|ring| ring.into_iter().map(|p| m.add_vert(p)).collect()).collect())
}

/// Parallel transport round a closed path that does not lie in a plane comes back turned about
/// the tangent (its holonomy: a trefoil knot's frame returns some tens of degrees off). Left as
/// it is, the whole turn lands in the closing segment, which pinches the sweep at the seam. Spread
/// it over the loop instead, in proportion to arc length, so the frame carried round from the last
/// segment meets the first one and every segment twists by the same small amount per unit length.
fn close_frame_loop(
    path: &[Vec3],
    dirs: &[Vec3],
    frames: &mut [(Vec3, Vec3)],
    turn: &dyn Fn(Vec3, Vec3, Vec3) -> Option<Vec3>,
) {
    let n = dirs.len();
    let (first, last) = (frames[0].0, frames[n - 1].0);
    let carried = turn(last, dirs[n - 1], dirs[0]).unwrap_or(last);
    // Angle about the first tangent from the first frame to the frame carried round the loop.
    let holonomy = dirs[0].dot(first.cross(carried)).atan2(first.dot(carried).clamp(-1.0, 1.0));
    if holonomy.abs() < 1e-12 {
        return;
    }
    let lengths: Vec<f64> = (0..n).map(|k| (path[(k + 1) % n] - path[k]).len()).collect();
    let total: f64 = lengths.iter().sum();
    let mut run = 0.0;
    for k in 0..n {
        let angle = -holonomy * run / total;
        let normal = rodrigues(frames[k].0, dirs[k], angle).normalized();
        frames[k] = (normal, dirs[k].cross(normal).normalized());
        run += lengths[k];
    }
}

fn rodrigues(v: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let (s, c) = angle.sin_cos();
    v * c + axis.cross(v) * s + axis * (axis.dot(v) * (1.0 - c))
}

/// Watertight triaxial ellipsoid with semi-axes `(rx, ry, rz)`: a UV sphere of `segs` sectors and
/// `rings` bands scaled per axis (equal semi-axes give the plain [`make_sphere`]).
pub fn make_ellipsoid(
    rx: f64,
    ry: f64,
    rz: f64,
    segs: usize,
    rings: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if [rx, ry, rz].iter().any(|r| !r.is_finite() || *r <= 1e-9) {
        return Err(format!("ellipsoid: semi-axes must be finite and > 0 (got rx={rx}, ry={ry}, rz={rz})"));
    }
    let mut m = if (rx - ry).abs() > 1e-12 || (rx - rz).abs() > 1e-12 {
        let mut m = make_sphere(1.0, segs, rings, op_id);
        // A non-uniform scale is no longer the analytic sphere the faces point at.
        m.surfaces.clear();
        for f in &mut m.faces {
            f.surface = None;
        }
        for v in &mut m.verts {
            v.x *= rx;
            v.y *= ry;
            v.z *= rz;
        }
        m
    } else {
        make_sphere(rx, segs, rings, op_id)
    };
    m.add_certificates(true, true);
    Ok(m)
}

/// Watertight capsule (stadium solid): a cylinder of radius `r` whose straight body is `h` long,
/// capped by two hemispheres, along `axis` (`'x'`, `'y'` or `'z'`); the whole length is `h + 2r`
/// and `h == 0` gives a sphere. `segs` sectors around the axis.
pub fn make_capsule(r: f64, h: f64, segs: usize, axis: char, op_id: u32) -> Result<PolyMesh, String> {
    if !r.is_finite() || r <= 1e-9 {
        return Err(format!("capsule: radius must be finite and > 0 (got {r})"));
    }
    if !h.is_finite() || h < 0.0 {
        return Err(format!("capsule: body length h must be finite and >= 0 (got {h})"));
    }
    let segs = segs.clamp(6, 128);
    let hemi_rings = (segs / 4).clamp(4, 24);
    let mut m = if h <= 1e-9 {
        make_sphere(r, segs, hemi_rings * 2, op_id)
    } else {
        let half_h = h * 0.5;
        let mut prof: Vec<(f64, f64)> = Vec::with_capacity(hemi_rings * 2 + 2);
        // lower hemisphere from the pole to the equator, then the upper one up to its pole
        for i in 0..=hemi_rings {
            let a = -0.5 * PI + 0.5 * PI * (i as f64) / (hemi_rings as f64);
            let (s, c) = a.sin_cos();
            prof.push((if i == 0 { 0.0 } else { r * c }, -half_h + r * s));
        }
        for i in 0..=hemi_rings {
            let a = 0.5 * PI * (i as f64) / (hemi_rings as f64);
            let (s, c) = a.sin_cos();
            prof.push((if i == hemi_rings { 0.0 } else { r * c }, half_h + r * s));
        }
        make_revolve(&prof, segs, op_id)?
    };
    match axis {
        'x' | 'X' => m.rotate_deg(0.0, 90.0, 0.0),
        'y' | 'Y' => m.rotate_deg(-90.0, 0.0, 0.0),
        'z' | 'Z' => {}
        other => return Err(format!("capsule: axis must be x, y or z (got '{other}')")),
    }
    m.add_certificates(true, true);
    Ok(m)
}

/// Most points a [`make_heightfield_from_grid`] grid may have (256 x 256).
pub const MAX_HEIGHTFIELD_POINTS: usize = 65_536;

/// Rows of an ESRI ASCII grid (`.asc`: `ncols`, `nrows`, `cellsize`, `NODATA_value` header lines,
/// then `nrows` rows of `ncols` heights, north row first) and its cell size. No-data cells read as 0.
pub fn parse_esri_ascii_grid(text: &str) -> Result<(Vec<Vec<f64>>, f64), String> {
    let (mut ncols, mut nrows) = (None::<usize>, None::<usize>);
    let mut cellsize = 1.0f64;
    let mut nodata: Option<f64> = None;
    let mut vals: Vec<f64> = Vec::new();
    let mut in_data = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !in_data {
            let mut it = line.split_whitespace();
            if let (Some(k), Some(v)) = (it.next(), it.next()) {
                let k = k.to_ascii_lowercase();
                let header = matches!(
                    k.as_str(),
                    "ncols" | "nrows" | "xllcorner" | "yllcorner" | "xllcenter" | "yllcenter" | "cellsize" | "nodata_value"
                );
                if header {
                    let bad = |what: &str| format!("heightfield: invalid {what} '{v}'");
                    match k.as_str() {
                        "ncols" => ncols = Some(v.parse().map_err(|_| bad("ncols"))?),
                        "nrows" => nrows = Some(v.parse().map_err(|_| bad("nrows"))?),
                        "cellsize" => cellsize = v.parse().map_err(|_| bad("cellsize"))?,
                        "nodata_value" => nodata = v.parse().ok(),
                        _ => {}
                    }
                    continue;
                }
            }
            in_data = true;
            let (nc, nr) = (ncols.ok_or("heightfield: missing 'ncols' header")?, nrows.ok_or("heightfield: missing 'nrows' header")?);
            if nc < 2 || nr < 2 {
                return Err(format!("heightfield: grid must be at least 2x2 (got {nr}x{nc})"));
            }
            if nc.saturating_mul(nr) > MAX_HEIGHTFIELD_POINTS {
                return Err(format!("heightfield: grid {nr}x{nc} has more than {MAX_HEIGHTFIELD_POINTS} points"));
            }
            vals.reserve(nc * nr);
        }
        for tok in line.split_whitespace() {
            let mut z: f64 = tok.parse().map_err(|_| format!("heightfield: invalid height '{tok}'"))?;
            if nodata.is_some_and(|nd| (z - nd).abs() < 1e-9) {
                z = 0.0;
            }
            vals.push(z);
        }
    }
    let nc = ncols.ok_or("heightfield: missing 'ncols' header")?;
    let nr = nrows.ok_or("heightfield: missing 'nrows' header")?;
    if vals.len() < nc * nr {
        return Err(format!("heightfield: expected {} heights for a {nr}x{nc} grid, got {}", nc * nr, vals.len()));
    }
    if !cellsize.is_finite() || cellsize <= 0.0 {
        return Err(format!("heightfield: cellsize must be > 0 (got {cellsize})"));
    }
    Ok((vals.chunks(nc).take(nr).map(<[f64]>::to_vec).collect(), cellsize))
}

/// Rows of heights from plain text: one row per line, numbers split by commas, semicolons or
/// whitespace; blank lines and `#` comments are skipped.
pub fn parse_height_rows(text: &str) -> Result<Vec<Vec<f64>>, String> {
    let mut rows = Vec::new();
    let mut points = 0usize;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let row = line
            .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .filter(|t| !t.is_empty())
            .map(|t| t.parse::<f64>().map_err(|_| format!("heightfield: invalid height '{t}'")))
            .collect::<Result<Vec<f64>, String>>()?;
        points += row.len();
        if points > MAX_HEIGHTFIELD_POINTS {
            return Err(format!("heightfield: more than {MAX_HEIGHTFIELD_POINTS} heights"));
        }
        if !row.is_empty() {
            rows.push(row);
        }
    }
    Ok(rows)
}

/// Watertight relief block from a grid of heights: `heights[row][col]` times `z_scale` is the top
/// surface, cells `cell_x` by `cell_y`, centred on the origin, with straight walls down to a flat
/// base at `base_z` (moved just under the lowest point if `base_z` is above it). Row 0 is the back
/// (+y) edge, as a map is read.
pub fn make_heightfield_from_grid(
    heights: &[Vec<f64>],
    cell_x: f64,
    cell_y: f64,
    base_z: f64,
    z_scale: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let nr = heights.len();
    let nc = heights.first().map_or(0, Vec::len);
    if nr < 2 || nc < 2 {
        return Err(format!("heightfield: grid must be at least 2x2 (got {nr}x{nc})"));
    }
    if nr.saturating_mul(nc) > MAX_HEIGHTFIELD_POINTS {
        return Err(format!("heightfield: grid {nr}x{nc} has more than {MAX_HEIGHTFIELD_POINTS} points"));
    }
    if !cell_x.is_finite() || cell_x <= 1e-9 || !cell_y.is_finite() || cell_y <= 1e-9 {
        return Err(format!("heightfield: cell size must be finite and > 0 (got {cell_x} x {cell_y})"));
    }
    if !base_z.is_finite() || !z_scale.is_finite() {
        return Err("heightfield: base and z_scale must be finite".into());
    }
    let mut min_top = f64::INFINITY;
    for (r, row) in heights.iter().enumerate() {
        if row.len() != nc {
            return Err(format!("heightfield: row {r} has {} heights, row 0 has {nc}", row.len()));
        }
        for &h in row {
            if !h.is_finite() {
                return Err(format!("heightfield: row {r} has a height that is not a finite number"));
            }
            min_top = min_top.min(h * z_scale);
        }
    }
    let base = base_z.min(min_top - 1e-3 * cell_x.max(cell_y));
    let mut m = PolyMesh::new();
    let ox = -0.5 * ((nc - 1) as f64) * cell_x;
    let oy = -0.5 * ((nr - 1) as f64) * cell_y;
    let mut top = vec![vec![0usize; nc]; nr];
    let mut bot = vec![vec![0usize; nc]; nr];
    for r in 0..nr {
        let y = oy + ((nr - 1 - r) as f64) * cell_y;
        for c in 0..nc {
            let x = ox + (c as f64) * cell_x;
            top[r][c] = m.add_vert(Vec3::new(x, y, heights[r][c] * z_scale));
            bot[r][c] = m.add_vert(Vec3::new(x, y, base));
        }
    }
    for r in 0..nr - 1 {
        for c in 0..nc - 1 {
            let (t00, t10, t11, t01) = (top[r][c], top[r][c + 1], top[r + 1][c + 1], top[r + 1][c]);
            m.add_face(smallvec![t00, t01, t11], op_id, Some("top"));
            m.add_face(smallvec![t00, t11, t10], op_id, Some("top"));
            let (b00, b10, b11, b01) = (bot[r][c], bot[r][c + 1], bot[r + 1][c + 1], bot[r + 1][c]);
            m.add_face(smallvec![b00, b11, b01], op_id, Some("bottom"));
            m.add_face(smallvec![b00, b10, b11], op_id, Some("bottom"));
        }
    }
    for c in 0..nc - 1 {
        m.add_face(smallvec![top[0][c], top[0][c + 1], bot[0][c + 1], bot[0][c]], op_id, Some("back"));
        m.add_face(smallvec![top[nr - 1][c + 1], top[nr - 1][c], bot[nr - 1][c], bot[nr - 1][c + 1]], op_id, Some("front"));
    }
    for r in 0..nr - 1 {
        m.add_face(smallvec![top[r + 1][0], top[r][0], bot[r][0], bot[r + 1][0]], op_id, Some("left"));
        m.add_face(smallvec![top[r][nc - 1], top[r + 1][nc - 1], bot[r + 1][nc - 1], bot[r][nc - 1]], op_id, Some("right"));
    }
    m.ensure_outward_winding();
    Ok(m)
}

/// A weighted tensor-product NURBS surface patch from a control grid (`ctrl[v][u]`), sampled
/// finely enough in `u` and `v` (each on its own) that the chord error stays under `tol`, and
/// thickened into a closed solid by [`make_sheet`]. `wrap_u` closes the patch round `u` (a periodic
/// surface: a tube or vase wall). Degrees are clamped to 1..=5 and below the control count.
/// From upstream Sculta (#759).
#[expect(clippy::too_many_arguments, reason = "control grid, weights, two degrees, tolerance, thickness, wrap")]
pub fn make_nurbs_surface(
    ctrl: &[Vec<Vec3>],
    weights: Option<&[Vec<f64>]>,
    degree_u: usize,
    degree_v: usize,
    tol: f64,
    thickness: f64,
    wrap_u: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let nv = ctrl.len();
    if nv < 2 {
        return Err("nurbs_surface needs at least 2 rows of control points".into());
    }
    let nu = ctrl[0].len();
    let min_u = if wrap_u { 3 } else { 2 };
    if nu < min_u {
        return Err(format!("nurbs_surface needs at least {min_u} control points per row (got {nu})"));
    }
    if nu * nv > 4096 {
        return Err(format!("nurbs_surface: {nv}x{nu} control points is over the limit of 4096"));
    }
    for (r, row) in ctrl.iter().enumerate() {
        if row.len() != nu {
            return Err(format!("nurbs_surface: row {r} has {} points, the first row has {nu}", row.len()));
        }
        if row.iter().any(|p| !p.is_finite()) {
            return Err("nurbs_surface: control points must be finite".into());
        }
    }
    if let Some(ws) = weights {
        if ws.len() != nv || ws.iter().any(|r| r.len() != nu) {
            return Err(format!("nurbs_surface: weights must have the control grid's shape ({nv} rows of {nu})"));
        }
        if ws.iter().flatten().any(|&w| !w.is_finite() || w <= 0.0) {
            return Err("nurbs_surface: weights must be finite and > 0".into());
        }
    }
    if !tol.is_finite() || tol <= 0.0 {
        return Err(format!("nurbs_surface: tol must be finite and > 0 (got {tol})"));
    }
    let pv = degree_v.clamp(1, (nv - 1).min(5));
    let pu = degree_u.clamp(1, (nu - 1).min(5));
    // A periodic u repeats the first `pu` columns after the last.
    let nu_eff = if wrap_u { nu + pu } else { nu };
    let clamped_knots = |n: usize, p: usize| -> Vec<f64> {
        let m = n + p;
        let inner = (m - 2 * p).max(1) as f64;
        (0..=m)
            .map(|i| if i <= p { 0.0 } else if i >= m - p { 1.0 } else { (i - p) as f64 / inner })
            .collect()
    };
    let knots_v = clamped_knots(nv, pv);
    let knots_u = if wrap_u { (0..=nu_eff + pu).map(|i| i as f64).collect() } else { clamped_knots(nu_eff, pu) };
    let (u_min, u_max) = if wrap_u { (knots_u[pu], knots_u[nu_eff]) } else { (0.0, 1.0) };

    // Cox-de Boor basis values of all `n` functions at `t` (the top end is nudged inside).
    let basis = |n: usize, p: usize, knots: &[f64], t: f64, t_hi: f64| -> Vec<f64> {
        let t = if (t - t_hi).abs() < 1e-13 { t_hi - 1e-12 * (t_hi - knots[0]).abs().max(1.0) } else { t };
        let mut b: Vec<f64> = (0..n).map(|i| if t >= knots[i] && t < knots[i + 1] { 1.0 } else { 0.0 }).collect();
        for d in 1..=p {
            b = (0..n)
                .map(|i| {
                    let d1 = knots[i + d] - knots[i];
                    let left = if d1.abs() > 1e-12 { (t - knots[i]) / d1 * b[i] } else { 0.0 };
                    let right = if i + 1 < n {
                        let d2 = knots[i + d + 1] - knots[i + 1];
                        if d2.abs() > 1e-12 { (knots[i + d + 1] - t) / d2 * b[i + 1] } else { 0.0 }
                    } else {
                        0.0
                    };
                    left + right
                })
                .collect();
        }
        b
    };
    let eval_uv = |un: f64, vn: f64| -> Vec3 {
        let bu = basis(nu_eff, pu, &knots_u, u_min + un.clamp(0.0, 1.0) * (u_max - u_min), u_max);
        let bv = basis(nv, pv, &knots_v, vn.clamp(0.0, 1.0), 1.0);
        let (mut num, mut den) = (Vec3::ZERO, 0.0f64);
        for (j, &bj) in bv.iter().enumerate().filter(|(_, b)| **b != 0.0) {
            for (i, &bi) in bu.iter().enumerate().filter(|(_, b)| **b != 0.0) {
                let ci = i % nu;
                let bw = bi * bj * weights.map_or(1.0, |ws| ws[j][ci]);
                num += ctrl[j][ci] * bw;
                den += bw;
            }
        }
        if den.abs() > 1e-12 { num * (1.0 / den) } else { ctrl[0][0] }
    };

    // Halve any span whose midpoint is more than `tol` off its chord (probed across the other
    // direction), u and v independently; degree 1 stays as given.
    const MAX_GRID_PTS: usize = 65_536;
    let start = |n: usize, p: usize| if p == 1 { n - 1 } else { (n - 1).max(2) };
    let init_u = if wrap_u { nu.max(6) } else { start(nu, pu) };
    let init_v = start(nv, pv);
    let mut us: Vec<f64> = (0..=init_u).map(|i| i as f64 / init_u as f64).collect();
    let mut vs: Vec<f64> = (0..=init_v).map(|i| i as f64 / init_v as f64).collect();
    let probes = [0.0, 0.25, 0.5, 0.75, 1.0];
    for _ in 0..8 {
        let mut changed = false;
        if pu > 1 {
            let mut next = Vec::with_capacity(us.len() * 2);
            for w in us.windows(2) {
                next.push(w[0]);
                let mid = 0.5 * (w[0] + w[1]);
                let err = probes
                    .iter()
                    .map(|&v| (eval_uv(mid, v) - (eval_uv(w[0], v) + eval_uv(w[1], v)) * 0.5).len())
                    .fold(0.0_f64, f64::max);
                if err > tol && (next.len() + us.len()) * vs.len() < MAX_GRID_PTS {
                    next.push(mid);
                    changed = true;
                }
            }
            next.extend(us.last().copied());
            us = next;
        }
        if pv > 1 {
            let mut next = Vec::with_capacity(vs.len() * 2);
            for w in vs.windows(2) {
                next.push(w[0]);
                let mid = 0.5 * (w[0] + w[1]);
                let err = probes
                    .iter()
                    .map(|&u| (eval_uv(u, mid) - (eval_uv(u, w[0]) + eval_uv(u, w[1])) * 0.5).len())
                    .fold(0.0_f64, f64::max);
                if err > tol && us.len() * (next.len() + vs.len()) < MAX_GRID_PTS {
                    next.push(mid);
                    changed = true;
                }
            }
            next.extend(vs.last().copied());
            vs = next;
        }
        if !changed {
            break;
        }
    }
    if wrap_u {
        us.pop(); // the seam column u = 1 is u = 0 again
    }
    let grid: Vec<Vec<Vec3>> = vs.iter().map(|&v| us.iter().map(|&u| eval_uv(u, v)).collect()).collect();
    make_sheet(&grid, thickness, wrap_u, op_id)
}
