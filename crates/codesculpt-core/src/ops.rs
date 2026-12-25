//! Watertight topological & geometric modeling operations operating via semantic selectors.
//! Includes: extrude, inset, bevel (exact circular/chamfer fillets + general polyhedral bevel),
//! Catmull-Clark subdivision, shell/hollow, mirror, linear/radial/grid arrays, and relational placement.

use crate::analytic::{AnalyticSurface, SurfaceRef};
use crate::boolean::{
    boolean_op, check_self_intersections, BoolOp, CollapseIndex, OverlapCheck, SELF_INTERSECTION_BUDGET,
};
use crate::curves::{
    make_extrude_2d_with_known_holes, poly_area_2d, segs_properly_intersect,
    triangulate_polygon_with_holes_2d, HoleLoop2d,
};
use crate::invariants::MeshInvariants;
use crate::math::Vec3;
use crate::mesh::{edge_key, Face, PolyMesh, Tag};
use crate::primitives::make_extrude_2d;
use crate::selector::{EdgeSelector, FaceSelector};
use smallvec::{smallvec, SmallVec};
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

mod inset_each;
pub use inset_each::inset_individual_faces;

/// Extrude selected faces along their average normal (or explicit offset vector),
/// replacing the selected patch with clean side walls and an extruded cap.
pub fn extrude_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    dist: f64,
    dir: Option<Vec3>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut sorted_selected: Vec<usize> = sel.select(mesh);
    sorted_selected.sort_unstable();
    sorted_selected.dedup();
    if sorted_selected.is_empty() {
        return Err("extrude: face selector matched 0 faces".into());
    }
    let selected: HashSet<usize> = sorted_selected.iter().copied().collect();
    let avg_normal = if let Some(d) = dir {
        d.normalized()
    } else {
        let mut s = Vec3::ZERO;
        for &fi in &sorted_selected {
            s += mesh.face_normal(fi);
        }
        s.normalized()
    };
    if avg_normal.len_sq() < 1e-12 {
        return Err("extrude: selected faces have zero average normal".into());
    }
    let offset = avg_normal * dist;
    if !offset.is_finite() {
        return Err(format!("extrude: distance must be finite (got {dist})"));
    }
    // A zero distance would stitch zero-area walls onto a duplicated cap.
    if dist == 0.0 {
        return Err(format!("extrude: distance must be non-zero (got {dist})"));
    }

    // Inward extrusion (offset against the selected faces' own normals) cannot be built by
    // stitching walls: they would fold back through the solid and the moved cap would pass
    // through it. It is a pocket: subtract the swept prism from the part instead.
    let mut own_normal = Vec3::ZERO;
    for &fi in &sorted_selected {
        own_normal += mesh.face_normal(fi) * mesh.face_area(fi);
    }
    if offset.dot(own_normal) < 0.0 {
        return extrude_inward_pocket(mesh, &selected, offset, dist, op_id);
    }

    let mut out = mesh.clone();
    // Collect boundary directed edges of the selected region
    let mut sel_dir_edges: HashSet<(usize, usize)> = HashSet::new();
    let mut sel_verts: HashSet<usize> = HashSet::new();
    for &fi in &selected {
        let fv = &mesh.faces[fi].verts;
        let n = fv.len();
        for i in 0..n {
            sel_verts.insert(fv[i]);
            sel_dir_edges.insert((fv[i], fv[(i + 1) % n]));
        }
    }

    // Duplicate vertices belonging to the selected patch
    let mut dup_map: HashMap<usize, usize> = HashMap::new();
    let mut sorted_verts: Vec<usize> = sel_verts.into_iter().collect();
    sorted_verts.sort_unstable();
    for v in sorted_verts {
        let nv = out.add_vert(mesh.verts[v] + offset);
        dup_map.insert(v, nv);
    }

    // Move selected faces onto duplicated vertices (preserving tags + adding "cap").
    // Iterate in sorted face-index order so newly allocated analytic surface IDs are deterministic.
    let mut shifted_surfs: HashMap<u32, u32> = HashMap::new();
    for &fi in &sorted_selected {
        for vi in &mut out.faces[fi].verts {
            *vi = dup_map[vi];
        }
        if let Some(sr) = out.faces[fi].surface {
            if let Some(base) = out.surfaces.get(sr.id as usize).copied() {
                let new_id = *shifted_surfs
                    .entry(sr.id)
                    .or_insert_with(|| out.add_surface(base.translated(offset)));
                out.faces[fi].surface =
                    Some(crate::analytic::SurfaceRef::new(new_id, sr.same_sense));
            } else {
                out.faces[fi].surface = None;
            }
        }
        out.faces[fi].add_tag("cap");
        out.faces[fi].op_id = op_id;
    }

    // Stitch boundary edges of the selected region with quad walls
    let mut wall_edges: Vec<(usize, usize)> = sel_dir_edges
        .iter()
        .copied()
        .filter(|&(u, v)| !sel_dir_edges.contains(&(v, u)))
        .collect();
    wall_edges.sort_unstable();
    for (u, v) in wall_edges {
        let nu = dup_map[&u];
        let nv = dup_map[&v];
        out.add_face(smallvec![u, v, nv, nu], op_id, Some("wall"));
    }

    out.compact_unused_verts();
    out.ensure_outward_winding();
    Ok(out)
}

/// Inward `extrude`: removes the prism swept by the selected faces along `offset`.
fn extrude_inward_pocket(
    mesh: &PolyMesh,
    selected: &HashSet<usize>,
    offset: Vec3,
    dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut sel_sorted: Vec<usize> = selected.iter().copied().collect();
    sel_sorted.sort_unstable();
    let mut tool = PolyMesh::new();
    let mut top: HashMap<usize, usize> = HashMap::new();
    let mut bot: HashMap<usize, usize> = HashMap::new();
    let mut dir_edges: HashSet<(usize, usize)> = HashSet::new();
    for &fi in &sel_sorted {
        let fv = &mesh.faces[fi].verts;
        let n = fv.len();
        for i in 0..n {
            let v = fv[i];
            top.entry(v).or_insert_with(|| {
                let t = tool.add_vert(mesh.verts[v]);
                let b = tool.add_vert(mesh.verts[v] + offset);
                bot.insert(v, b);
                t
            });
            dir_edges.insert((v, fv[(i + 1) % n]));
        }
    }
    for &fi in &sel_sorted {
        let fv = &mesh.faces[fi].verts;
        let up: SmallVec<[usize; 4]> = fv.iter().map(|v| top[v]).collect();
        let down: SmallVec<[usize; 4]> = fv.iter().rev().map(|v| bot[v]).collect();
        tool.add_face(up, op_id, None);
        tool.add_face(down, op_id, None);
    }
    let mut walls: Vec<(usize, usize)> = dir_edges.iter().copied().filter(|&(u, v)| !dir_edges.contains(&(v, u))).collect();
    walls.sort_unstable();
    for (u, v) in walls {
        tool.add_face(smallvec![top[&v], top[&u], bot[&u], bot[&v]], op_id, None);
    }
    let tool_vol = tool.signed_volume();
    if !tool_vol.is_finite() || tool_vol.abs() < 1e-300 {
        return Err(format!("extrude: distance {dist} sweeps no volume (selected faces are parallel to the extrusion direction)"));
    }
    if tool_vol < 0.0 {
        tool.flip_winding();
    }
    let mut out = crate::boolean::boolean_op(mesh, &tool, crate::boolean::BoolOp::Difference, Some("extrude"), op_id)
        .map_err(|e| format!("extrude: inward distance {dist} could not be cut as a pocket ({e})"))?;
    if out.faces.is_empty() {
        return Err(format!("extrude: inward distance {dist} pushes the selected faces through the whole part (nothing would remain)"));
    }
    let dir = offset.normalized();
    for fi in 0..out.faces.len() {
        if out.faces[fi].has_tag("bool:extrude") {
            let tag = if out.face_normal(fi).dot(dir) < -0.5 { "cap" } else { "wall" };
            out.faces[fi].add_tag(tag);
        }
    }
    Ok(out)
}

/// Inset the selected faces by a uniform border `amount` wide (every outline edge offset inward
/// by `amount` in the face plane, mitered corners), optionally offsetting the inner part along
/// its normal by `depth`; the border is a rim from the old outline to the moved inner part.
///
/// Selected faces that share edges and lie in one plane (a cap that a boolean or `bisect` split
/// into triangles) are inset together as one flat region: the border runs along the region's
/// outer edge and round each of its holes, not round every triangle (upstream #799), and an
/// outline edge that shrinks to nothing on the way drops out. A face with no such neighbour is
/// inset on its own, as before.
/// Errors when the amount is not positive or does not fit a face or region.
pub fn inset_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    amount: f64,
    depth: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: Vec<usize> = sel.select(mesh);
    if selected.is_empty() {
        return Err("inset: face selector matched 0 faces".into());
    }
    if !amount.is_finite() || amount <= 0.0 {
        return Err(format!("inset: amount must be a finite distance > 0 (got {amount})"));
    }
    if !depth.is_finite() {
        return Err(format!("inset: depth must be finite (got {depth})"));
    }
    let regions = inset_flat_regions(mesh, &selected);
    let mut region_of: HashMap<usize, usize> = HashMap::with_capacity(selected.len());
    for (ri, r) in regions.iter().enumerate() {
        for &fi in &r.faces {
            region_of.insert(fi, ri);
        }
    }
    let mut out = PolyMesh::new();
    out.verts = mesh.verts.clone();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.surfaces = mesh.surfaces.clone();

    for (fi, f) in mesh.faces.iter().enumerate() {
        let Some(&ri) = region_of.get(&fi) else {
            out.faces.push(f.clone());
            continue;
        };
        // A region is built where its first face was, so a lone face keeps its place.
        match &regions[ri].plan {
            None => inset_one_face(mesh, fi, amount, depth, op_id, &mut out)?,
            Some(plan) if regions[ri].faces[0] == fi => {
                inset_flat_region(mesh, &regions[ri].faces, plan, amount, depth, op_id, &mut out)?
            }
            Some(_) => {}
        }
    }
    out.compact_unused_verts();
    out.ensure_outward_winding();
    Ok(out)
}

/// Inset one face on its own (a selected face with no coplanar selected neighbour).
fn inset_one_face(
    mesh: &PolyMesh,
    fi: usize,
    amount: f64,
    depth: f64,
    op_id: u32,
    out: &mut PolyMesh,
) -> Result<(), String> {
    let f = &mesh.faces[fi];
    let nrm = mesh.face_normal(fi);
    let n = f.verts.len();
    // True polygon offset: every edge moves inward by `amount` in the face plane, so the
    // border is `amount` wide on every side (mitered corners).
    let mut edge_dir: SmallVec<[Vec3; 4]> = SmallVec::with_capacity(n);
    let mut edge_len: SmallVec<[f64; 4]> = SmallVec::with_capacity(n);
    for i in 0..n {
        let e = mesh.verts[f.verts[(i + 1) % n]] - mesh.verts[f.verts[i]];
        // Keep the direction in the face plane (faces may be slightly non-planar).
        let e = e - nrm * e.dot(nrm);
        let l = e.len();
        if n < 3 || !l.is_finite() || l < 1e-12 || nrm.len_sq() < 0.5 {
            return Err(format!("inset: face {fi} is degenerate (zero-length edge or zero area)"));
        }
        edge_dir.push(e / l);
        edge_len.push(l);
    }
    // Per-unit-amount displacement of each corner (miter of its two edge offsets).
    let mut corner: SmallVec<[Vec3; 4]> = SmallVec::with_capacity(n);
    for i in 0..n {
        let n_prev = nrm.cross(edge_dir[(i + n - 1) % n]);
        let n_next = nrm.cross(edge_dir[i]);
        let denom = 1.0 + n_prev.dot(n_next);
        if denom < 1e-6 {
            return Err(format!("inset: face {fi} has a corner that folds back on itself; it cannot be offset"));
        }
        corner.push((n_prev + n_next) / denom);
    }
    // Each edge shrinks linearly with the amount; the first edge to reach zero sets the limit.
    let mut max_amount = f64::INFINITY;
    for i in 0..n {
        let rate = (corner[(i + 1) % n] - corner[i]).dot(edge_dir[i]);
        if rate < -1e-12 {
            max_amount = max_amount.min(edge_len[i] / -rate);
        }
    }
    if amount >= max_amount * (1.0 - 1e-9) {
        return Err(format!(
            "inset: amount {amount} does not fit face {fi} (a uniform border on it must be narrower than {max_amount:.6})"
        ));
    }

    let mut inner_verts: SmallVec<[usize; 4]> = SmallVec::with_capacity(n);
    for (i, &vi) in f.verts.iter().enumerate() {
        let p = mesh.verts[vi];
        let np = p + corner[i] * amount + nrm * depth;
        inner_verts.push(out.add_vert(np));
    }
    // Rim quads
    for i in 0..n {
        let j = (i + 1) % n;
        let rim_fi = out.add_face(
            smallvec![f.verts[i], f.verts[j], inner_verts[j], inner_verts[i]],
            op_id,
            Some("rim"),
        );
        out.faces[rim_fi].mat_id = f.mat_id;
    }
    // Inner face
    let mut inner_tags = f.tags.clone();
    if !inner_tags.iter().any(|t| t == "inner") {
        inner_tags.push("inner".into());
    }
    let inner_fi = out.add_face_with_tags(inner_verts, op_id, Some(f.lineage), &inner_tags);
    out.faces[inner_fi].mat_id = f.mat_id;
    Ok(())
}

/// Selected faces grouped for `inset`: `faces` ascending; `plan` is `Some` for a flat region of
/// several faces and `None` for a face inset on its own.
struct InsetRegion {
    faces: Vec<usize>,
    plan: Option<FlatRegionPlan>,
}

/// Outline of a flat region: boundary loops as vertex ids with the region on their left (the
/// outer loop first, then the holes) and the region's plane (unit normal, in-plane axes `u` and
/// `v` with `u x v = normal`, and an origin on it).
struct FlatRegionPlan {
    loops: Vec<Vec<usize>>,
    normal: Vec3,
    u: Vec3,
    v: Vec3,
    origin: Vec3,
}

impl FlatRegionPlan {
    fn to_2d(&self, p: Vec3) -> (f64, f64) {
        let d = p - self.origin;
        (d.dot(self.u), d.dot(self.v))
    }
}

/// Split the selected faces into connected flat regions: faces joined by a manifold edge, with
/// one material, facing the same way and with every vertex on the plane of the region's largest
/// face (within 1e-7 of the part's size). A region of one face, or one whose outline cannot be
/// walked (see [`flat_region_plan`]), becomes faces inset one by one.
fn inset_flat_regions(mesh: &PolyMesh, selected: &[usize]) -> Vec<InsetRegion> {
    let mut sel: Vec<usize> = selected.to_vec();
    sel.sort_unstable();
    sel.dedup();
    // Directed edges of the selected faces; one used twice the same way is not manifold and
    // never joins two faces.
    let mut owner: HashMap<(usize, usize), usize> = HashMap::with_capacity(4 * sel.len());
    let mut doubled: HashSet<(usize, usize)> = HashSet::new();
    for &fi in &sel {
        let fv = &mesh.faces[fi].verts;
        for i in 0..fv.len() {
            let e = (fv[i], fv[(i + 1) % fv.len()]);
            if owner.insert(e, fi).is_some() {
                doubled.insert(e);
            }
        }
    }
    let bb = mesh.aabb();
    let tol = 1e-7 * (bb.max - bb.min).len();
    // Grow each region from its largest face: its plane is the most accurate.
    let mut seeds: Vec<(f64, usize)> = sel.iter().map(|&fi| (mesh.face_area(fi), fi)).collect();
    seeds.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut taken: HashSet<usize> = HashSet::with_capacity(sel.len());
    let mut regions: Vec<InsetRegion> = Vec::new();
    for (_, seed) in seeds {
        if !taken.insert(seed) {
            continue;
        }
        let mut faces = vec![seed];
        let n0 = mesh.face_normal(seed);
        if n0.len_sq() > 0.5 {
            let p0 = mesh.verts[mesh.faces[seed].verts[0]];
            let mat = mesh.faces[seed].mat_id;
            let mut stack = vec![seed];
            while let Some(f) = stack.pop() {
                let fv = &mesh.faces[f].verts;
                for i in 0..fv.len() {
                    let (a, b) = (fv[i], fv[(i + 1) % fv.len()]);
                    if doubled.contains(&(a, b)) || doubled.contains(&(b, a)) {
                        continue;
                    }
                    let Some(&g) = owner.get(&(b, a)) else { continue };
                    if taken.contains(&g)
                        || mesh.faces[g].mat_id != mat
                        || mesh.face_normal(g).dot(n0) < 0.9
                        || mesh.faces[g].verts.iter().any(|&w| (mesh.verts[w] - p0).dot(n0).abs() > tol)
                    {
                        continue;
                    }
                    taken.insert(g);
                    faces.push(g);
                    stack.push(g);
                }
            }
        }
        faces.sort_unstable();
        if faces.len() > 1 {
            if let Some(plan) = flat_region_plan(mesh, &faces) {
                regions.push(InsetRegion { faces, plan: Some(plan) });
                continue;
            }
        }
        regions.extend(faces.into_iter().map(|fi| InsetRegion { faces: vec![fi], plan: None }));
    }
    regions
}

/// Walk the outline of the flat region made of `faces`: `None` when an edge inside it is not
/// manifold, it has no single outer loop, or a loop has no area (such a region is inset face by
/// face, as before regions existed).
fn flat_region_plan(mesh: &PolyMesh, faces: &[usize]) -> Option<FlatRegionPlan> {
    let mut dir: HashSet<(usize, usize)> = HashSet::new();
    let mut area_vec = Vec3::ZERO;
    for &fi in faces {
        let fv = &mesh.faces[fi].verts;
        for i in 0..fv.len() {
            if !dir.insert((fv[i], fv[(i + 1) % fv.len()])) {
                return None;
            }
        }
        area_vec += mesh.face_normal(fi) * mesh.face_area(fi);
    }
    let normal = area_vec.normalized();
    if !normal.is_finite() || normal.len_sq() <= 0.5 {
        return None;
    }
    let u = if normal.x.abs() < 0.9 { normal.cross(Vec3::X) } else { normal.cross(Vec3::Y) }.normalized();
    let v = normal.cross(u);
    let mut boundary: Vec<(usize, usize)> = dir.iter().copied().filter(|&(a, b)| !dir.contains(&(b, a))).collect();
    boundary.sort_unstable();
    let origin = mesh.verts[boundary.first()?.0];
    let mut plan = FlatRegionPlan { loops: Vec::new(), normal, u, v, origin };
    let mut leaving: HashMap<usize, SmallVec<[usize; 2]>> = HashMap::with_capacity(boundary.len());
    for &(a, b) in &boundary {
        leaving.entry(a).or_default().push(b);
    }
    // Clockwise turn from `back` to `d`, in (0, 2 pi].
    let cw_turn = |back: (f64, f64), d: (f64, f64)| {
        let ccw = (back.0 * d.1 - back.1 * d.0).atan2(back.0 * d.0 + back.1 * d.1);
        if ccw >= 0.0 { 2.0 * PI - ccw } else { -ccw }
    };
    let mut used: HashSet<(usize, usize)> = HashSet::with_capacity(boundary.len());
    let mut holes: Vec<Vec<usize>> = Vec::new();
    for &start in &boundary {
        if used.contains(&start) {
            continue;
        }
        let mut lp: Vec<usize> = Vec::new();
        let (mut a, mut b) = start;
        loop {
            if !used.insert((a, b)) {
                return None;
            }
            lp.push(a);
            let outs = leaving.get(&b)?;
            let c = if outs.len() == 1 {
                outs[0]
            } else {
                // The outline touches itself at `b`: leave by the first edge clockwise from the
                // way back, the one that closes the corner of the region we arrived in.
                let (pa, pb) = (plan.to_2d(mesh.verts[a]), plan.to_2d(mesh.verts[b]));
                let back = (pa.0 - pb.0, pa.1 - pb.1);
                let turn = |w: usize| {
                    let pw = plan.to_2d(mesh.verts[w]);
                    cw_turn(back, (pw.0 - pb.0, pw.1 - pb.1))
                };
                *outs.iter().min_by(|&&x, &&y| turn(x).total_cmp(&turn(y)).then(x.cmp(&y)))?
            };
            if (b, c) == start {
                break;
            }
            (a, b) = (b, c);
        }
        let pts: Vec<(f64, f64)> = lp.iter().map(|&w| plan.to_2d(mesh.verts[w])).collect();
        let area = poly_area_2d(&pts);
        if area > 0.0 && plan.loops.is_empty() {
            plan.loops.push(lp);
        } else if area < 0.0 {
            holes.push(lp);
        } else {
            return None;
        }
    }
    if plan.loops.is_empty() {
        return None;
    }
    plan.loops.extend(holes);
    Some(plan)
}

/// Inset the flat region made of `faces` as one piece: its outline loops (outer edge and holes)
/// move inward together by `amount` ([`inset_front`]), each old edge gets a rim face up to where
/// it ended, and the inner region (moved `depth` along the normal) is triangulated with its holes.
fn inset_flat_region(
    mesh: &PolyMesh,
    faces: &[usize],
    plan: &FlatRegionPlan,
    amount: f64,
    depth: f64,
    op_id: u32,
    out: &mut PolyMesh,
) -> Result<(), String> {
    let first = faces[0];
    let what = format!("the flat region of {} faces at face {first}", faces.len());
    let mut outline = InsetOutline {
        verts: plan.loops.clone(),
        pts: Vec::new(),
        dirs: Vec::new(),
        corners: Vec::new(),
        ids: Vec::new(),
        size: 0.0,
    };
    // Outline points are named by position: a boolean can leave two vertices on one point (two
    // holes touching at a corner), and segments that only meet there do not collide.
    let mut at_point: HashMap<[u64; 3], usize> = HashMap::new();
    for lp in &plan.loops {
        let m = lp.len();
        let p: Vec<(f64, f64)> = lp.iter().map(|&w| plan.to_2d(mesh.verts[w])).collect();
        let mut dirs: Vec<(f64, f64)> = Vec::with_capacity(m);
        for i in 0..m {
            let (a, b) = (p[i], p[(i + 1) % m]);
            let l = (b.0 - a.0).hypot(b.1 - a.1);
            if m < 3 || !l.is_finite() || l < 1e-12 {
                return Err(format!("inset: {what} is degenerate (zero-length edge on its outline)"));
            }
            dirs.push(((b.0 - a.0) / l, (b.1 - a.1) / l));
        }
        let mut c: Vec<(f64, f64)> = Vec::with_capacity(m);
        for i in 0..m {
            let folds = || format!("inset: {what} has a corner that folds back on itself; it cannot be offset");
            c.push(miter_2d(dirs[(i + m - 1) % m], dirs[i]).ok_or_else(folds)?);
        }
        outline.ids.push(
            lp.iter()
                .map(|&w| {
                    let q = mesh.verts[w];
                    *at_point.entry([(q.x + 0.0).to_bits(), (q.y + 0.0).to_bits(), (q.z + 0.0).to_bits()]).or_insert(w)
                })
                .collect(),
        );
        outline.pts.push(p);
        outline.dirs.push(dirs);
        outline.corners.push(c);
    }
    let (lo, hi) = outline.pts[0].iter().fold(((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)), |(lo, hi), p| {
        ((lo.0.min(p.0), lo.1.min(p.1)), (hi.0.max(p.0), hi.1.max(p.1)))
    });
    outline.size = (hi.0 - lo.0).hypot(hi.1 - lo.1);
    let front = match inset_front(&outline, amount) {
        Ok(f) if inset_front_clear(&outline, &f, amount) => f,
        res => {
            // The front stops where the region closes up or a corner folds flat (`Err`), or its
            // loops run into each other or the old outline (a hole near the edge) before that.
            let reach = |t: f64| inset_front(&outline, t).is_ok_and(|f| inset_front_clear(&outline, &f, t));
            let stop = res.err().unwrap_or(amount).min(amount);
            let fit = if stop < amount && reach(stop * (1.0 - 1e-9)) {
                stop
            } else {
                let (mut ok, mut bad) = (0.0, stop);
                for _ in 0..40 {
                    let mid = 0.5 * (ok + bad);
                    if reach(mid) {
                        ok = mid;
                    } else {
                        bad = mid;
                    }
                }
                ok
            };
            // Six decimals as for a lone face; a sliver of a gap still shows its size.
            let fit = if fit >= 1e-4 { format!("{fit:.6}") } else { format!("{fit:.3e}") };
            return Err(format!(
                "inset: amount {amount} does not fit {what} (a uniform border on it must be narrower than {fit})"
            ));
        }
    };

    // Mesh vertices of the new points, each placed from the point it moved from, rising
    // linearly to `depth` at the full amount.
    let rise = |s: f64| if s >= amount { depth } else { depth * s / amount };
    let mut vid: Vec<usize> = Vec::with_capacity(front.nodes.len());
    for node in &front.nodes {
        let v = match node.from {
            None => node.vert,
            Some((p, c)) => {
                let parent = &front.nodes[p];
                let shift = |s: f64, h: f64| (plan.u * c.0 + plan.v * c.1) * s + plan.normal * h;
                let pos = match parent.from {
                    None => mesh.verts[parent.vert] + shift(node.s, rise(node.s)),
                    Some(_) => out.verts[vid[p]] + shift(node.s - parent.s, rise(node.s) - rise(parent.s)),
                };
                out.add_vert(pos)
            }
        };
        vid.push(v);
    }
    let mat = mesh.faces[first].mat_id;
    for rim in &front.rims {
        let rim_fi = out.add_face(rim.iter().map(|&k| vid[k]).collect::<SmallVec<[usize; 4]>>(), op_id, Some("rim"));
        out.faces[rim_fi].mat_id = mat;
    }
    // Inner region: the offset loops with their holes, triangulated.
    let ring = |lp: &Vec<usize>| -> HoleLoop2d {
        (lp.iter().map(|&k| front.nodes[k].pos).collect(), lp.iter().map(|&k| vid[k]).collect())
    };
    let (outer_pts, outer_ids) = ring(&front.loops[0]);
    let holes: Vec<HoleLoop2d> = front.loops[1..].iter().map(ring).collect();
    // Constrained Delaunay first (fast with many holes, well-shaped), ear clipping if it fails.
    let rings: Vec<&[(f64, f64)]> =
        std::iter::once(outer_pts.as_slice()).chain(holes.iter().map(|(p, _)| p.as_slice())).collect();
    let ring_ids: Vec<usize> = outer_ids.iter().chain(holes.iter().flat_map(|(_, i)| i)).copied().collect();
    let tris: Vec<[usize; 3]> = match crate::cdt::ring_caps(&rings) {
        Some(t) => t.into_iter().map(|t| t.map(|k| ring_ids[k])).collect(),
        None => triangulate_polygon_with_holes_2d(&outer_pts, &outer_ids, &holes),
    };
    let pos_of: HashMap<usize, (f64, f64)> =
        front.loops.iter().flatten().map(|&k| (vid[k], front.nodes[k].pos)).collect();
    let region_area: f64 = poly_area_2d(&outer_pts) + holes.iter().map(|(p, _)| poly_area_2d(p)).sum::<f64>();
    let size = outline.size;
    let mut tri_area = 0.0;
    let mut turned = false;
    for t in &tris {
        let a = poly_area_2d(&[pos_of[&t[0]], pos_of[&t[1]], pos_of[&t[2]]]);
        turned |= a < -1e-12 * size * size;
        tri_area += a;
    }
    let total = pos_of.len();
    if turned
        || tris.len() != total + 2 * holes.len() - 2
        || (tri_area - region_area).abs() > 1e-9 * region_area.abs().max(size * size)
    {
        return Err(format!("inset: {what} could not be triangulated after the inset by {amount}"));
    }
    let mut tags: Vec<Tag> = Vec::new();
    for &fi in faces {
        for t in &mesh.faces[fi].tags {
            if !tags.contains(t) {
                tags.push(t.clone());
            }
        }
    }
    if !tags.iter().any(|t| t == "inner") {
        tags.push("inner".into());
    }
    let lineage = mesh.faces[first].lineage;
    for t in tris {
        let fi = out.add_face_with_tags(smallvec![t[0], t[1], t[2]], op_id, Some(lineage), &tags);
        out.faces[fi].mat_id = mat;
    }
    Ok(())
}

/// Displacement per unit offset of a corner between edges with unit directions `prev` and
/// `next` (both edge offsets moved to their left by 1, mitered); `None` when the corner folds
/// back on itself.
fn miter_2d(prev: (f64, f64), next: (f64, f64)) -> Option<(f64, f64)> {
    let (np, nn) = ((-prev.1, prev.0), (-next.1, next.0));
    let denom = 1.0 + np.0 * nn.0 + np.1 * nn.1;
    (denom >= 1e-6).then_some(((np.0 + nn.0) / denom, (np.1 + nn.1) / denom))
}

/// Outline loops of a flat region in its plane: mesh vertices, points, unit edge directions
/// (edge `i` runs from point `i` to `i + 1`), corner miters at offset 0, point ids (one per
/// position) and the outer loop's diagonal.
struct InsetOutline {
    verts: Vec<Vec<usize>>,
    pts: Vec<Vec<(f64, f64)>>,
    dirs: Vec<Vec<(f64, f64)>>,
    corners: Vec<Vec<(f64, f64)>>,
    ids: Vec<Vec<usize>>,
    size: f64,
}

/// A point of the moving outline: an old outline point (`from` is `None`; `vert` is its mesh
/// vertex) or the place where a moving point reached offset `s`, having moved from point
/// `from.0` by `from.1` per unit offset. `id` names its position for [`inset_front_clear`].
struct FrontNode {
    pos: (f64, f64),
    s: f64,
    from: Option<(usize, (f64, f64))>,
    vert: usize,
    id: usize,
}

/// The outline offset inward: its points, the rim face of every old edge (as points, wound
/// like the region), the offset loops and the paths the points moved along (point pairs).
struct InsetFront {
    nodes: Vec<FrontNode>,
    rims: Vec<Vec<usize>>,
    loops: Vec<Vec<usize>>,
    paths: Vec<(usize, usize)>,
}

/// An edge of a moving loop shrinking to nothing at offset `s`: the edge from slot `a` to slot
/// `b`, valid while both slots still have the versions `va` and `vb`.
struct FrontEvent {
    s: f64,
    a: usize,
    b: usize,
    va: u32,
    vb: u32,
}

impl PartialEq for FrontEvent {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == std::cmp::Ordering::Equal
    }
}
impl Eq for FrontEvent {}
impl PartialOrd for FrontEvent {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for FrontEvent {
    // Reversed: the max-heap pops the earliest event (ties: the lowest slot).
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.s.total_cmp(&self.s).then(o.a.cmp(&self.a)).then(o.b.cmp(&self.b))
    }
}

/// The moving points of one outline loop. Slot `i` starts as point `i` and the start of edge
/// `i`; when the edge from slot `a` to slot `b` shrinks away, `a` takes over `b`'s outgoing edge
/// and goes on from the point where they met.
struct FrontSlots {
    /// Point each slot last passed (its position at that point's offset) and its miter since.
    node: Vec<usize>,
    corner: Vec<(f64, f64)>,
    next: Vec<usize>,
    prev: Vec<usize>,
    /// Outgoing edge of each slot.
    edge: Vec<usize>,
    alive: Vec<bool>,
    version: Vec<u32>,
}

impl FrontSlots {
    /// Where slot `a` is at offset `s`.
    fn at(&self, nodes: &[FrontNode], a: usize, s: f64) -> (f64, f64) {
        let n = &nodes[self.node[a]];
        (n.pos.0 + self.corner[a].0 * (s - n.s), n.pos.1 + self.corner[a].1 * (s - n.s))
    }

    /// When the edge leaving slot `a` shrinks to nothing, if it shrinks (`dirs`: edge directions).
    fn event(&self, nodes: &[FrontNode], dirs: &[(f64, f64)], a: usize) -> Option<FrontEvent> {
        let (b, d) = (self.next[a], dirs[self.edge[a]]);
        let rate = (self.corner[b].0 - self.corner[a].0) * d.0 + (self.corner[b].1 - self.corner[a].1) * d.1;
        if rate >= -1e-12 {
            return None;
        }
        let now = nodes[self.node[a]].s.max(nodes[self.node[b]].s);
        let (pa, pb) = (self.at(nodes, a, now), self.at(nodes, b, now));
        let len = ((pb.0 - pa.0) * d.0 + (pb.1 - pa.1) * d.1).max(0.0);
        Some(FrontEvent { s: now + len / -rate, a, b, va: self.version[a], vb: self.version[b] })
    }
}

/// Move every outline loop inward by `t`: each edge moves `t` along its inner normal and the
/// points follow the corner miters. An edge that shrinks to nothing on the way is dropped and
/// its two ends go on as one point (mitered between the edges either side); its rim face then
/// ends in that point. `Err(s)` when a loop closes up or a corner folds flat at offset `s <= t`.
/// Loops running into each other are not checked here ([`inset_front_clear`]).
fn inset_front(outline: &InsetOutline, t: f64) -> Result<InsetFront, f64> {
    let mut front = InsetFront { nodes: Vec::new(), rims: Vec::new(), loops: Vec::new(), paths: Vec::new() };
    // Points closer than this in offset are one point.
    let tol = 1e-10 * t;
    for (k, pts) in outline.pts.iter().enumerate() {
        let (dirs, m, base) = (&outline.dirs[k], pts.len(), front.nodes.len());
        let nodes = &mut front.nodes;
        nodes.extend(pts.iter().enumerate().map(|(i, &p)| FrontNode {
            pos: p,
            s: 0.0,
            from: None,
            vert: outline.verts[k][i],
            id: outline.ids[k][i],
        }));
        let mut sl = FrontSlots {
            node: (base..base + m).collect(),
            corner: outline.corners[k].clone(),
            next: (0..m).map(|i| (i + 1) % m).collect(),
            prev: (0..m).map(|i| (i + m - 1) % m).collect(),
            edge: (0..m).collect(),
            alive: vec![true; m],
            version: vec![0; m],
        };
        let mut alive_n = m;
        // Rim face of each edge: the path of its start point and of its end point.
        let mut start_path: Vec<Vec<usize>> = (0..m).map(|i| vec![base + i]).collect();
        let mut end_path: Vec<Vec<usize>> = (0..m).map(|i| vec![base + (i + 1) % m]).collect();
        let mut rims: Vec<Vec<usize>> = vec![Vec::new(); m];
        let mut heap: std::collections::BinaryHeap<FrontEvent> =
            (0..m).filter_map(|a| sl.event(nodes, dirs, a)).collect();
        while let Some(ev) = heap.pop() {
            let (a, b) = (ev.a, ev.b);
            if !sl.alive[a] || !sl.alive[b] || sl.next[a] != b || sl.version[a] != ev.va || sl.version[b] != ev.vb {
                continue;
            }
            if ev.s > t + tol {
                break;
            }
            if alive_n <= 3 {
                return Err(ev.s.min(t));
            }
            let s = ev.s.min(t);
            let (gone, before, after) = (sl.edge[a], sl.edge[sl.prev[a]], sl.edge[b]);
            // Both ends meet at `x` (a point just made by an earlier event is reused).
            let x = if s - nodes[sl.node[a]].s <= tol && nodes[sl.node[a]].from.is_some() {
                sl.node[a]
            } else {
                let pos = sl.at(nodes, a, s);
                let id = usize::MAX / 2 + nodes.len();
                nodes.push(FrontNode { pos, s, from: Some((sl.node[a], sl.corner[a])), vert: 0, id });
                nodes.len() - 1
            };
            for from in [sl.node[a], sl.node[b]] {
                if from != x {
                    front.paths.push((from, x));
                }
            }
            let mut rim = vec![start_path[gone][0]];
            rim.extend_from_slice(&end_path[gone]);
            rim.push(x);
            rim.extend(start_path[gone][1..].iter().rev());
            rims[gone] = rim;
            end_path[before].push(x);
            start_path[after].push(x);
            sl.alive[b] = false;
            alive_n -= 1;
            sl.next[a] = sl.next[b];
            let after_b = sl.next[b];
            sl.prev[after_b] = a;
            sl.edge[a] = after;
            sl.node[a] = x;
            sl.corner[a] = miter_2d(dirs[before], dirs[after]).ok_or(s)?;
            sl.version[a] += 1;
            heap.extend(sl.event(nodes, dirs, sl.prev[a]));
            heap.extend(sl.event(nodes, dirs, a));
        }
        // Where every remaining point ends at offset `t`.
        let first = (0..m).find(|&i| sl.alive[i]).unwrap_or(0);
        let mut end_of = vec![usize::MAX; m];
        let mut lp = Vec::with_capacity(alive_n);
        let mut a = first;
        loop {
            let n = sl.node[a];
            end_of[a] = if t - nodes[n].s <= tol {
                n
            } else {
                let pos = sl.at(nodes, a, t);
                let id = usize::MAX / 2 + nodes.len();
                nodes.push(FrontNode { pos, s: t, from: Some((n, sl.corner[a])), vert: 0, id });
                front.paths.push((n, nodes.len() - 1));
                nodes.len() - 1
            };
            lp.push(end_of[a]);
            a = sl.next[a];
            if a == first {
                break;
            }
        }
        for a in (0..m).filter(|&a| sl.alive[a]) {
            let e = sl.edge[a];
            let mut rim = vec![start_path[e][0]];
            rim.extend_from_slice(&end_path[e]);
            rim.extend([end_of[sl.next[a]], end_of[a]]);
            rim.extend(start_path[e][1..].iter().rev());
            rims[e] = rim;
        }
        for mut rim in rims {
            // A point reused for a later event or as an end shows up twice in a row.
            rim.dedup();
            while rim.len() > 1 && rim.first() == rim.last() {
                rim.pop();
            }
            front.rims.push(rim);
        }
        front.loops.push(lp);
    }
    Ok(front)
}

/// True when the old outline, the paths its points moved along and the offset loops leave a gap
/// between every two of their segments that share no point: the rim faces and the inner region
/// then do not overlap (no loop ran into another or into the old outline, e.g. a hole near the
/// edge).
fn inset_front_clear(outline: &InsetOutline, front: &InsetFront, t: f64) -> bool {
    type Seg = ((f64, f64), (f64, f64));
    let eps = (1e-10 * outline.size).min(0.25 * t);
    let mut segs: Vec<Seg> = Vec::new();
    // End point ids, and whether the segment is an old edge (old edges never meet each other).
    let mut ends: Vec<(usize, usize, bool)> = Vec::new();
    for (pts, ids) in outline.pts.iter().zip(&outline.ids) {
        let m = pts.len();
        for i in 0..m {
            segs.push((pts[i], pts[(i + 1) % m]));
            ends.push((ids[i], ids[(i + 1) % m], true));
        }
    }
    for &(p, q) in &front.paths {
        let (p, q) = (&front.nodes[p], &front.nodes[q]);
        segs.push((p.pos, q.pos));
        ends.push((p.id, q.id, false));
    }
    for lp in &front.loops {
        let m = lp.len();
        for i in 0..m {
            let (a, b) = (&front.nodes[lp[i]], &front.nodes[lp[(i + 1) % m]]);
            segs.push((a.pos, b.pos));
            ends.push((a.id, b.id, false));
        }
    }
    let near = |p: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        let ab = (b.0 - a.0, b.1 - a.1);
        let len_sq = ab.0 * ab.0 + ab.1 * ab.1;
        let s = if len_sq < 1e-300 {
            0.0
        } else {
            (((p.0 - a.0) * ab.0 + (p.1 - a.1) * ab.1) / len_sq).clamp(0.0, 1.0)
        };
        (p.0 - a.0 - s * ab.0).hypot(p.1 - a.1 - s * ab.1)
    };
    let mut hit = false;
    crate::polyfill::sweep_segment_pairs(&segs, eps, |x, y| {
        let ((a0, a1, a_old), (b0, b1, b_old)) = (ends[x], ends[y]);
        if (a_old && b_old) || a0 == b0 || a0 == b1 || a1 == b0 || a1 == b1 {
            return false;
        }
        let ((p, q), (r, s)) = (segs[x], segs[y]);
        hit = segs_properly_intersect(p, q, r, s)
            || near(p, r, s).min(near(q, r, s)).min(near(r, p, q)).min(near(s, p, q)) <= eps;
        hit
    });
    !hit
}

/// `segments + 1` points `(u, v)` on the quarter superellipse `u^r + v^r = 1`, from `(1, 0)` to
/// `(0, 1)`, with `r = -2 ln 2 / ln(shape)` so that `shape` is where the curve crosses the diagonal
/// (`0.5`: a circle, `r = 2`). The round profile keeps the exact angle steps of a circular fillet;
/// any other shape is resampled to equal arc length, so the flat ends of a squarish profile do not
/// get all the points.
fn superellipse_arc_points(segments: usize, shape: f64) -> Vec<(f64, f64)> {
    if segments <= 1 {
        return vec![(1.0, 0.0), (0.0, 1.0)];
    }
    if (shape - 0.5).abs() <= 1e-12 {
        return (0..=segments)
            .map(|s| {
                let a = s as f64 / segments as f64 * PI * 0.5;
                (a.cos(), a.sin())
            })
            .collect();
    }
    let r = -2.0 * std::f64::consts::LN_2 / shape.ln();
    const FINE: usize = 256;
    let fine: Vec<(f64, f64)> = (0..=FINE)
        .map(|i| match i {
            0 => (1.0, 0.0),
            FINE => (0.0, 1.0),
            _ => {
                let (s, c) = (i as f64 / FINE as f64 * PI * 0.5).sin_cos();
                let k = (c.powf(r) + s.powf(r)).powf(-1.0 / r);
                (c * k, s * k)
            }
        })
        .collect();
    let mut cum = Vec::with_capacity(FINE + 1);
    cum.push(0.0);
    for w in fine.windows(2) {
        let last = cum.last().copied().unwrap_or(0.0);
        cum.push(last + (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1));
    }
    let total = cum.last().copied().unwrap_or(1.0).max(1e-12);
    let mut out = Vec::with_capacity(segments + 1);
    out.push((1.0, 0.0));
    for s in 1..segments {
        let target = total * s as f64 / segments as f64;
        let i = cum.partition_point(|&d| d < target).saturating_sub(1).min(FINE - 1);
        let f = ((target - cum[i]) / (cum[i + 1] - cum[i]).max(1e-12)).clamp(0.0, 1.0);
        let (a, b) = (fine[i], fine[i + 1]);
        out.push((a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f));
    }
    out.push((0.0, 1.0));
    out
}

/// Exact polyhedral edge bevel supporting:
/// - Vertical edges on box/prismatic solids (exact circular corner fillet with `segments`)
/// - Top / bottom / outer rim edges on boxes, prisms, and cylinders (exact chamfer/fillet profile)
/// - General sharp-edge bevels on arbitrary convex/manifold polyhedra.
pub fn bevel_edges(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    bevel_edges_with_warning(mesh, sel, width, segments, op_id).map(|(m, _)| m)
}

/// Bevel selected edges, optionally returning a non-fatal warning (e.g. when `segments > 1`
/// is requested on the general 1-segment chamfer fallback).
pub fn bevel_edges_with_warning(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    bevel_edges_with_shape(mesh, sel, width, segments, 0.5, op_id)
}

/// [`bevel_edges_with_warning`] with a profile `shape` strictly between 0 and 1: `0.5` is the
/// round (quarter-circle) profile, lower values pull the curve in towards a straight chamfer,
/// higher values push it out towards a square corner with flat ends (a squircle). The shape
/// applies to the `vertical`, `top_rim`, `bottom_rim` and `outer_rim` paths; other selectors
/// keep the round profile and say so in the warning.
pub fn bevel_edges_with_shape(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    shape: f64,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    if !width.is_finite() || width <= 0.0 {
        return Err(format!(
            "bevel: width must be finite and > 0 (got {width}); a zero or negative width is not a no-op"
        ));
    }
    if !shape.is_finite() || shape <= 0.0 || shape >= 1.0 {
        return Err(format!(
            "bevel: shape must be strictly between 0 and 1 (got {shape}); 0.5 is round, lower is flatter, higher is squarer"
        ));
    }
    let (out, warning) = bevel_edges_unchecked(mesh, sel, width, segments, shape, op_id)?;
    // Never trade a closed solid for an open or non-manifold one. When the edges leave
    // almost no room (the width collapses to ~0), the chamfer can tear the surface instead.
    let before = crate::invariants::MeshInvariants::compute(mesh);
    if before.watertight && before.non_manifold_edges == 0 {
        let after = crate::invariants::MeshInvariants::compute(&out);
        if !after.watertight || after.non_manifold_edges > 0 {
            let room = warning
                .as_deref()
                .filter(|w| w.contains("clamped to"))
                .map(|_| " (there is almost no room between these edges)")
                .unwrap_or("");
            return Err(format!(
                "bevel: width={width} would leave an open surface ({} boundary, {} non-manifold edges){room}; \
                 use a smaller width, select fewer edges, or bevel before adding fine detail",
                after.boundary_edges, after.non_manifold_edges
            ));
        }
        // A width squeezed by neighbouring edges can also fold faces through each other (#241).
        // Only then is the (costlier) self-intersection test run, and only a bevel that turns a
        // clean input into a self-intersecting one is rejected.
        if warning.as_deref().is_some_and(|w| w.contains("clamped to")) {
            use crate::boolean::{check_self_intersections_with_witness, OverlapCheck, SELF_INTERSECTION_BUDGET};
            if let (OverlapCheck::Overlap, at) = check_self_intersections_with_witness(&out, SELF_INTERSECTION_BUDGET) {
                if check_self_intersections_with_witness(mesh, SELF_INTERSECTION_BUDGET).0 == OverlapCheck::Clear {
                    let near = at
                        .filter(|p| p.is_finite())
                        .map(|p| format!(" near ({:.3}, {:.3}, {:.3})", p.x, p.y, p.z))
                        .unwrap_or_default();
                    return Err(format!(
                        "bevel: width={width} folds faces through each other{near} (there is almost no room between \
                         these edges); use a smaller width, select fewer edges, or bevel before adding fine detail"
                    ));
                }
            }
        }
    }
    Ok((out, warning))
}

fn bevel_edges_unchecked(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    shape: f64,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    if width <= 1e-7 {
        return Ok((mesh.clone(), None));
    }
    let mut warnings: Vec<String> = Vec::new();
    // The prism and rim paths build their profile ring by ring, so they take more segments.
    let rim_or_vertical = matches!(
        sel,
        EdgeSelector::Vertical | EdgeSelector::TopRim | EdgeSelector::BottomRim | EdgeSelector::OuterRim
    );
    let max_segs = if rim_or_vertical { 32 } else { 8 };
    let clamped_segs = segments.clamp(1, max_segs);
    if segments != clamped_segs {
        warnings.push(format!(
            "bevel: segs={segments} clamped to {clamped_segs} (supported range 1..={max_segs})"
        ));
    }
    let segments = clamped_segs;
    let edges = sel.select(mesh);
    if edges.is_empty() {
        return Err("bevel: edge selector matched 0 edges".into());
    }
    if (shape - 0.5).abs() > 1e-12 && !rim_or_vertical {
        warnings.push(format!(
            "bevel: shape={shape} applies to vertical, top_rim, bottom_rim and outer_rim edges only; these edges keep the round profile"
        ));
    }

    let join_warnings = |ws: Vec<String>| -> Option<String> {
        if ws.is_empty() {
            None
        } else {
            Some(ws.join("; "))
        }
    };

    // Specialized exact path 1: Vertical edges of a Z-prism/box (with or without holes)
    if matches!(sel, EdgeSelector::Vertical) {
        if let Some((filleted, clamped_w)) = try_bevel_vertical_prism(mesh, width, segments, shape, op_id) {
            if let Some(w_used) = clamped_w {
                warnings.push(format!(
                    "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
                ));
            }
            return Ok((filleted, join_warnings(warnings)));
        }
    }

    // Specialized exact path 2: TopRim / BottomRim / OuterRim on a Z-prism/box/cylinder
    if matches!(
        sel,
        EdgeSelector::TopRim | EdgeSelector::BottomRim | EdgeSelector::OuterRim
    ) {
        let do_top = matches!(sel, EdgeSelector::TopRim | EdgeSelector::OuterRim);
        let do_bot = matches!(sel, EdgeSelector::BottomRim | EdgeSelector::OuterRim);
        if let Some((mut beveled, clamped_w, skipped_holes)) =
            try_bevel_z_rims(mesh, width, segments, shape, do_top, do_bot, op_id)
        {
            if let Some(w_used) = clamped_w {
                warnings.push(format!(
                    "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
                ));
            }
            if skipped_holes > 0 {
                let plural = if skipped_holes == 1 { "rim" } else { "rims" };
                let sel_name = match sel {
                    EdgeSelector::TopRim => "top_rim",
                    EdgeSelector::BottomRim => "bottom_rim",
                    _ => "outer_rim",
                };
                // Upstream's hint names between(top, sides), an edge selector this tree does not
                // have; horizontal is the selector here that also takes hole rims.
                warnings.push(format!(
                    "bevel: {sel_name} skipped {skipped_holes} hole {plural} (it bevels the outer rim only); \
                     horizontal also takes hole rims, top and bottom"
                ));
            }
            // Intersect with the original as the left operand to retain its faces
            // and material boundaries, including boundaries inside a planar cap.
            let base_material = mesh.faces[0].mat_id;
            if mesh.faces.iter().any(|face| face.mat_id != base_material) {
                beveled = boolean_op(mesh, &beveled, BoolOp::Intersect, None, op_id)?;
            } else if base_material != 0 {
                for face in &mut beveled.faces {
                    face.mat_id = base_material;
                }
            }
            return Ok((beveled, join_warnings(warnings)));
        }
        // Hollow and shelled parts (tray, pot, box | shell): round every rim loop of the cap,
        // each clamped to under half its own wall, so a thin wall gets a bullnose.
        if let Some((rounded, clamped_w)) = try_round_cap_rims(mesh, width, segments, shape, do_top, do_bot, op_id) {
            if let Some(w_used) = clamped_w {
                warnings.push(format!(
                    "bevel: width={width} clamped to {w_used:.4} to fit edge geometry (a rim takes at most half its wall, \
                     or 0.9 of the height to the next ledge)"
                ));
            }
            return Ok((rounded, join_warnings(warnings)));
        }
    }

    if matches!(sel, EdgeSelector::All) && segments > 1 {
        if let Some((rounded, used_width)) = try_bevel_box_all(mesh, width, segments, op_id) {
            if used_width < width {
                warnings.push(format!(
                    "bevel: width={width} clamped to {used_width:.4} to fit edge geometry"
                ));
            }
            return Ok((rounded, join_warnings(warnings)));
        }
    }

    // General path: chamfer/bevel arbitrary selected edges via vertex-split & corner bridging
    if segments > 1 {
        warnings.push(format!(
            "bevel: segs={segments} requires a supported prism/rim selection or an axis-aligned box; fell back to 1-segment chamfer"
        ));
    }
    let (out, clamped_w) = bevel_general_polyhedron(mesh, &edges, width, op_id)?;
    if let Some(w_used) = clamped_w {
        warnings.push(format!(
            "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
        ));
    }
    Ok((out, join_warnings(warnings)))
}

fn simplify_collinear_2d(pts: &[(f64, f64)], rel_eps: f64) -> Vec<(f64, f64)> {
    let mut cur: Vec<(f64, f64)> = Vec::with_capacity(pts.len());
    for &p in pts {
        if cur.last().is_none_or(|&q| (p.0 - q.0).hypot(p.1 - q.1) > 1e-12) {
            cur.push(p);
        }
    }
    if cur.len() > 1
        && cur
            .last()
            .is_some_and(|&last| (cur[0].0 - last.0).hypot(cur[0].1 - last.1) <= 1e-12)
    {
        cur.pop();
    }
    let mut changed = true;
    while changed && cur.len() >= 3 {
        changed = false;
        let n = cur.len();
        let mut next_pts = Vec::with_capacity(n);
        for i in 0..n {
            let a = cur[(i + n - 1) % n];
            let b = cur[i];
            let c = cur[(i + 1) % n];
            let dx1 = b.0 - a.0;
            let dy1 = b.1 - a.1;
            let dx2 = c.0 - b.0;
            let dy2 = c.1 - b.1;
            let l1 = dx1.hypot(dy1);
            let l2 = dx2.hypot(dy2);
            if l1 < 1e-12 || l2 < 1e-12 {
                changed = true;
                continue;
            }
            let cross = (dx1 * dy2 - dy1 * dx2).abs();
            let dot = dx1 * dx2 + dy1 * dy2;
            if cross <= rel_eps * l1 * l2 && dot > 0.0 {
                changed = true;
                continue;
            }
            next_pts.push(b);
        }
        cur = next_pts;
    }
    cur
}

fn point_in_poly_2d(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    let mut inside = false;
    let mut j = n.saturating_sub(1);
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if ((yi > p.1) != (yj > p.1)) && (p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn poly_has_self_intersection_2d(poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if segs_properly_intersect(a, b, poly[j], poly[(j + 1) % n]) {
                return true;
            }
        }
    }
    false
}

fn loops_disjoint_and_contained(outer: &[(f64, f64)], hole: &[(f64, f64)]) -> bool {
    if hole.is_empty() || outer.len() < 3 {
        return false;
    }
    if !hole.iter().all(|&p| point_in_poly_2d(p, outer)) {
        return false;
    }
    let no = outer.len();
    let nh = hole.len();
    for i in 0..no {
        let a = outer[i];
        let b = outer[(i + 1) % no];
        for j in 0..nh {
            if segs_properly_intersect(a, b, hole[j], hole[(j + 1) % nh]) {
                return false;
            }
        }
    }
    true
}

struct ZPrismFootprint {
    z0: f64,
    z1: f64,
    outer: Vec<(f64, f64)>,
    holes: Vec<Vec<(f64, f64)>>,
}

/// Extract the 2D footprint if `mesh` is a watertight axis-aligned Z-prism
/// (possibly with triangulated caps and up to 32 inner through-holes).
fn extract_z_prism_footprint(mesh: &PolyMesh) -> Option<ZPrismFootprint> {
    let bb = mesh.aabb();
    if !bb.is_valid() {
        return None;
    }
    let z0 = bb.min.z;
    let z1 = bb.max.z;
    let h = z1 - z0;
    if h < 1e-9 {
        return None;
    }
    let z_tol = (1e-4 * h).max(1e-9);

    let mut top_faces: Vec<usize> = Vec::new();
    let mut bot_count = 0usize;
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.verts.len() < 3 {
            return None;
        }
        let all_top = f.verts.iter().all(|&vi| (mesh.verts[vi].z - z1).abs() < z_tol);
        let all_bot = f.verts.iter().all(|&vi| (mesh.verts[vi].z - z0).abs() < z_tol);
        let fnrm = mesh.face_normal(fi);
        if all_top && (fnrm.z > 0.99 || fnrm.len_sq() < 1e-12) {
            top_faces.push(fi);
        } else if all_bot && (fnrm.z < -0.99 || fnrm.len_sq() < 1e-12) {
            bot_count += 1;
        } else {
            let vertical_face = fnrm.z.abs() < 0.02 || fnrm.len_sq() < 1e-12;
            let verts_on_caps = f.verts.iter().all(|&vi| {
                (mesh.verts[vi].z - z0).abs() < z_tol || (mesh.verts[vi].z - z1).abs() < z_tol
            });
            if !vertical_face || !verts_on_caps {
                return None;
            }
        }
    }
    if top_faces.is_empty() || bot_count == 0 {
        return None;
    }

    let mut top_dir: HashSet<(usize, usize)> = HashSet::new();
    for &fi in &top_faces {
        let fv = &mesh.faces[fi].verts;
        let k = fv.len();
        for i in 0..k {
            let u = fv[i];
            let v = fv[(i + 1) % k];
            if u != v {
                top_dir.insert((u, v));
            }
        }
    }

    let mut next_v: HashMap<usize, usize> = HashMap::new();
    for &(u, v) in &top_dir {
        if !top_dir.contains(&(v, u)) && next_v.insert(u, v).is_some() {
            return None; // non-manifold boundary pinch on top cap
        }
    }
    if next_v.is_empty() {
        return None;
    }

    let mut starts: Vec<usize> = next_v.keys().copied().collect();
    starts.sort_unstable();
    let mut visited: HashSet<usize> = HashSet::new();
    let mut outer_ccw: Option<Vec<(f64, f64)>> = None;
    let mut holes_cw: Vec<Vec<(f64, f64)>> = Vec::new();
    let rel_eps = 1e-7;

    for s in starts {
        if visited.contains(&s) {
            continue;
        }
        let mut loop_v = Vec::new();
        let mut cur = s;
        while !visited.contains(&cur) {
            visited.insert(cur);
            loop_v.push((mesh.verts[cur].x, mesh.verts[cur].y));
            cur = *next_v.get(&cur)?;
        }
        if cur != s {
            return None;
        }
        let simp = simplify_collinear_2d(&loop_v, rel_eps);
        if simp.len() < 3 {
            return None;
        }
        let area = poly_area_2d(&simp);
        if area > 1e-12 {
            if outer_ccw.is_some() {
                return None; // multiple disconnected islands
            }
            outer_ccw = Some(simp);
        } else if area < -1e-12 {
            holes_cw.push(simp);
        } else {
            return None;
        }
    }

    if holes_cw.len() > 32 {
        return None;
    }
    let outer = outer_ccw?;
    Some(ZPrismFootprint {
        z0,
        z1,
        outer,
        holes: holes_cw,
    })
}

/// Left-hand 2D polygon offset by `dist` (inward for CCW outer polygons, outward-into-solid for CW holes).
/// Trims locally inverted short edges (e.g. corner fillets with `radius <= dist`) cleanly.
///
/// Returns `None` rather than an outline closer than `dist` to `pts` anywhere: a shell is refused
/// instead of coming out thinner than asked.
fn offset_polygon_2d(pts: &[(f64, f64)], dist: f64) -> Option<Vec<(f64, f64)>> {
    let out = offset_wavefront_2d(pts, dist, 0)?;
    offset_keeps_distance_2d(&out, pts, dist.abs()).then_some(out)
}

/// Fronts that cross are followed through this many splits before the offset gives up.
const OFFSET_MAX_SPLITS: usize = 8;

/// Mitered offset of `pts` by `dist`, following the wavefront: collapsed edges are dropped in the
/// order they collapse ([`offset_lines_2d`]). Offsets of two non-adjacent edges can also cross
/// without either edge collapsing: a gear tooth whose neck is narrower than `2 * dist` under a
/// wider tip (upstream issue #767). The front is then followed only up to where they first cross
/// (found by bisection), split there into its main loop (the tips stay solid, which only
/// thickens walls) and offset on from that loop by the rest of `dist`.
fn offset_wavefront_2d(pts: &[(f64, f64)], dist: f64, depth: usize) -> Option<Vec<(f64, f64)>> {
    let orig_area = poly_area_2d(pts);
    let simp = offset_lines_2d(pts, dist)?;
    if !poly_has_self_intersection_2d(&simp) {
        let new_area = poly_area_2d(&simp);
        if (orig_area > 0.0 && new_area <= 1e-12) || (orig_area < 0.0 && new_area >= -1e-12) {
            return None;
        }
        return Some(simp);
    }
    if depth >= OFFSET_MAX_SPLITS {
        return None;
    }
    let (mut lo, mut hi) = (0.0, dist);
    for _ in 0..32 {
        let mid = 0.5 * (lo + hi);
        match offset_lines_2d(pts, mid) {
            Some(p) if !poly_has_self_intersection_2d(&p) => lo = mid,
            _ => hi = mid,
        }
    }
    let at = offset_lines_2d(pts, hi)?;
    let main = if poly_has_self_intersection_2d(&at) { largest_uncrossed_loop_2d(&at, orig_area)? } else { at };
    let main = simplify_collinear_2d(&main, 1e-7);
    if main.len() < 3 || poly_has_self_intersection_2d(&main) || poly_area_2d(&main) * orig_area <= 0.0 {
        return None;
    }
    offset_wavefront_2d(&main, dist - hi, depth + 1)
}

/// The offset lines of `pts` at `dist`, intersected in turn, with edges that collapse before
/// `dist` dropped earliest first; collinear points removed. May cross itself.
fn offset_lines_2d(pts: &[(f64, f64)], dist: f64) -> Option<Vec<(f64, f64)>> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    // Each active line: (origin on offset line, unit direction vector)
    let mut lines: Vec<((f64, f64), (f64, f64))> = Vec::with_capacity(n);
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let len = dx.hypot(dy);
        if len < 1e-12 {
            continue;
        }
        let dir = (dx / len, dy / len);
        let left_n = (-dir.1, dir.0);
        lines.push(((a.0 + left_n.0 * dist, a.1 + left_n.1 * dist), dir));
    }
    for _iter in 0..=n {
        let m = lines.len();
        if m < 3 {
            return None;
        }
        let mut merged_parallel = false;
        let mut q: Vec<(f64, f64)> = Vec::with_capacity(m);
        for i in 0..m {
            let j = (i + 1) % m;
            let (o1, d1) = lines[i];
            let (o2, d2) = lines[j];
            let det = d1.0 * d2.1 - d1.1 * d2.0;
            if det.abs() < 1e-9 {
                if d1.0 * d2.0 + d1.1 * d2.1 > 0.0 {
                    lines.remove(j);
                    merged_parallel = true;
                    break;
                } else {
                    return None;
                }
            }
            let diff = (o2.0 - o1.0, o2.1 - o1.1);
            let t = (diff.0 * d2.1 - diff.1 * d2.0) / det;
            q.push((o1.0 + t * d1.0, o1.1 + t * d1.1));
        }
        if merged_parallel {
            continue;
        }

        let mut drop_idx = None;
        let mut first_collapse = f64::INFINITY;
        for i in 0..m {
            let p_start = q[(i + m - 1) % m];
            let p_end = q[i];
            let dir = lines[i].1;
            let proj = (p_end.0 - p_start.0) * dir.0 + (p_end.1 - p_start.1) * dir.1;
            if proj <= 1e-9 {
                // Several edges can be inverted at `dist`; drop the one that collapsed first
                // (each vertex moves linearly with the offset, so its length does too). Dropping
                // a later one first joins the wrong neighbours and leaves walls thinner than `dist`.
                let at_zero = |k: usize| {
                    let (o, d) = lines[k];
                    (o.0 + d.1 * dist, o.1 - d.0 * dist)
                };
                let meet0 = |a: usize, b: usize| {
                    let (o1, d1) = (at_zero(a), lines[a].1);
                    let (o2, d2) = (at_zero(b), lines[b].1);
                    let det = d1.0 * d2.1 - d1.1 * d2.0;
                    let t = ((o2.0 - o1.0) * d2.1 - (o2.1 - o1.1) * d2.0) / det;
                    (o1.0 + t * d1.0, o1.1 + t * d1.1)
                };
                let (s0, e0) = (meet0((i + m - 1) % m, i), meet0(i, (i + 1) % m));
                let proj0 = (e0.0 - s0.0) * dir.0 + (e0.1 - s0.1) * dir.1;
                let when = if proj0 > proj && proj0.is_finite() {
                    dist * proj0 / (proj0 - proj)
                } else {
                    f64::NEG_INFINITY
                };
                if drop_idx.is_none() || when < first_collapse {
                    drop_idx = Some(i);
                    first_collapse = when;
                }
            }
        }
        if let Some(idx) = drop_idx {
            lines.remove(idx);
            continue;
        }

        let ordered: Vec<(f64, f64)> = (0..m).map(|i| q[(i + m - 1) % m]).collect();
        let simp = simplify_collinear_2d(&ordered, 1e-7);
        return (simp.len() >= 3).then_some(simp);
    }
    None
}

/// Split a closed polygon at its proper self-crossings into loops that only touch at those
/// points (at each crossing the walk continues along the other branch), and return the largest
/// loop whose signed area has the sign of `orient`.
fn largest_uncrossed_loop_2d(poly: &[(f64, f64)], orient: f64) -> Option<Vec<(f64, f64)>> {
    let n = poly.len();
    // Proper crossings as (edge, param along it, crossing id); each crossing is on two edges.
    let mut on_edge: Vec<(usize, f64, usize)> = Vec::new();
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut order: Vec<usize> = (0..n).collect();
    let lo_x = |i: usize| poly[i].0.min(poly[(i + 1) % n].0);
    let hi_x = |i: usize| poly[i].0.max(poly[(i + 1) % n].0);
    order.sort_by(|&a, &b| lo_x(a).total_cmp(&lo_x(b)));
    for (k, &i) in order.iter().enumerate() {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        for &j in &order[k + 1..] {
            if lo_x(j) > hi_x(i) {
                break;
            }
            if j == (i + 1) % n || i == (j + 1) % n {
                continue;
            }
            let (c, d) = (poly[j], poly[(j + 1) % n]);
            if !segs_properly_intersect(a, b, c, d) {
                continue;
            }
            let r = (b.0 - a.0, b.1 - a.1);
            let s = (d.0 - c.0, d.1 - c.1);
            let den = r.0 * s.1 - r.1 * s.0;
            if den.abs() < 1e-300 {
                return None;
            }
            let ti = ((c.0 - a.0) * s.1 - (c.1 - a.1) * s.0) / den;
            let tj = ((c.0 - a.0) * r.1 - (c.1 - a.1) * r.0) / den;
            let id = points.len();
            points.push((a.0 + ti * r.0, a.1 + ti * r.1));
            on_edge.push((i, ti, id));
            on_edge.push((j, tj, id));
        }
    }
    if points.is_empty() {
        return None;
    }
    // Walk sequence: each vertex followed by the crossings on its outgoing edge, in order.
    on_edge.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)));
    let mut seq: Vec<((f64, f64), usize)> = Vec::with_capacity(n + on_edge.len());
    let mut k = 0;
    for (i, &p) in poly.iter().enumerate() {
        seq.push((p, usize::MAX));
        while k < on_edge.len() && on_edge[k].0 == i {
            seq.push((points[on_edge[k].2], on_edge[k].2));
            k += 1;
        }
    }
    let mut twin = vec![[usize::MAX; 2]; points.len()];
    for (pos, &(_, id)) in seq.iter().enumerate() {
        if id != usize::MAX {
            let slot = &mut twin[id];
            slot[usize::from(slot[0] != usize::MAX)] = pos;
        }
    }
    let m = seq.len();
    let mut visited = vec![false; m];
    let mut best: Option<(f64, Vec<(f64, f64)>)> = None;
    for start in 0..m {
        if visited[start] {
            continue;
        }
        let mut lp = Vec::new();
        let mut pos = start;
        while !visited[pos] {
            visited[pos] = true;
            let (p, id) = seq[pos];
            lp.push(p);
            let from = if id == usize::MAX {
                pos
            } else if twin[id][0] == pos {
                twin[id][1]
            } else {
                twin[id][0]
            };
            pos = (from + 1) % m;
        }
        let area = poly_area_2d(&lp);
        if area * orient > 0.0 && best.as_ref().is_none_or(|(b, _)| area.abs() > *b) {
            best = Some((area.abs(), lp));
        }
    }
    best.map(|(_, lp)| lp)
}

/// True when the closed polygons `offset` and `src` stay at least `dist` apart (a small relative
/// tolerance allowed): no wall between them is thinner than requested. Two segments that do not
/// cross are nearest at an end point of one of them, so checking every vertex of each polygon
/// against every edge of the other is exact.
fn offset_keeps_distance_2d(offset: &[(f64, f64)], src: &[(f64, f64)], dist: f64) -> bool {
    let min_d = dist * (1.0 - 1e-6) - 1e-12;
    let seg_dist = |p: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        let ab = (b.0 - a.0, b.1 - a.1);
        let len_sq = ab.0 * ab.0 + ab.1 * ab.1;
        let t = if len_sq < 1e-300 {
            0.0
        } else {
            (((p.0 - a.0) * ab.0 + (p.1 - a.1) * ab.1) / len_sq).clamp(0.0, 1.0)
        };
        (p.0 - a.0 - t * ab.0).hypot(p.1 - a.1 - t * ab.1)
    };
    let clear = |pts: &[(f64, f64)], poly: &[(f64, f64)]| {
        let k = poly.len();
        pts.iter()
            .all(|&p| (0..k).all(|i| seg_dist(p, poly[i], poly[(i + 1) % k]) >= min_d))
    };
    clear(offset, src) && clear(src, offset)
}

/// Exact 2D corner-fillet + Z-extrusion for vertical edges of an axis-aligned Z-prism/box
/// (including triangulated prisms and prisms with inner through-holes).
/// Match faces of `dst` against candidate curved analytic surfaces (exact vertex distance +
/// normal agreement) and assign one deduplicated `SurfaceRef` per matching candidate.
fn tag_matching_curved_surfaces(dst: &mut PolyMesh, candidates: &[(AnalyticSurface, bool)]) {
    if candidates.is_empty() || dst.faces.is_empty() {
        return;
    }
    let bb = dst.aabb();
    if !bb.is_valid() {
        return;
    }
    let tol = 1e-4 * bb.size().len().max(1.0);
    let mut assigned_ids: Vec<Option<u32>> = vec![None; candidates.len()];
    for fi in 0..dst.faces.len() {
        let fnrm = dst.face_normal(fi);
        if fnrm.len_sq() < 0.5 {
            continue;
        }
        let c = dst.face_centroid(fi);
        for (ci, &(surf, same_sense)) in candidates.iter().enumerate() {
            if !surf.is_valid() {
                continue;
            }
            let n_surf = surf.oriented_normal(c, same_sense);
            if fnrm.dot(n_surf) < 0.85 {
                continue;
            }
            let all_on = dst.faces[fi]
                .verts
                .iter()
                .all(|&vi| surf.signed_distance(dst.verts[vi]).abs() <= tol);
            if all_on {
                let sid = match assigned_ids[ci] {
                    Some(id) => id,
                    None => {
                        let id = dst.add_surface(surf);
                        assigned_ids[ci] = Some(id);
                        id
                    }
                };
                dst.faces[fi].surface = Some(SurfaceRef::new(sid, same_sense));
                break;
            }
        }
    }
}

/// Tag all remaining untagged planar faces of `dst` with exact [`AnalyticSurface::Plane`] entries.
fn tag_untagged_planar_faces(dst: &mut PolyMesh) {
    for fi in 0..dst.faces.len() {
        if dst.faces[fi].surface.is_some() {
            continue;
        }
        let n = dst.face_normal(fi);
        if n.len_sq() < 0.5 || dst.faces[fi].verts.len() < 3 {
            continue;
        }
        let p0 = dst.verts[dst.faces[fi].verts[0]];
        let max_dev = dst.faces[fi]
            .verts
            .iter()
            .map(|&vi| (dst.verts[vi] - p0).dot(n).abs())
            .fold(0.0_f64, f64::max);
        if max_dev <= 1e-6 {
            let sid = dst.add_surface(AnalyticSurface::plane(p0, n));
            dst.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }
}

/// Collect unique `(Cylinder, same_sense)` pairs present on `mesh`'s faces for Z-aligned cylinders.
fn collect_z_cylinder_surfaces(mesh: &PolyMesh) -> Vec<(AnalyticSurface, bool)> {
    let mut out: Vec<(AnalyticSurface, bool)> = Vec::new();
    let mut seen: Vec<(u32, bool)> = Vec::new();
    for f in &mesh.faces {
        if let Some(sr) = f.surface {
            if seen.contains(&(sr.id, sr.same_sense)) {
                continue;
            }
            if let Some(&surf) = mesh.surfaces.get(sr.id as usize) {
                if let AnalyticSurface::Cylinder { axis, .. } = surf {
                    if axis.z.abs() > 1.0 - 1e-7 {
                        seen.push((sr.id, sr.same_sense));
                        out.push((surf, sr.same_sense));
                    }
                }
            }
        }
    }
    out
}

/// Whether `bevel_edges(mesh, All, w, segments)` can round rather than chamfer: with more than
/// one segment only a box (8 corners, 6 quads, the shape [`try_bevel_box_all`] rounds) rounds,
/// every other mesh falls back to a one-segment chamfer. Cheap: counts only.
pub fn bevel_all_can_round(mesh: &PolyMesh, segments: usize) -> bool {
    segments <= 1 || (mesh.verts.len() == 8 && mesh.faces.len() == 6 && mesh.faces.iter().all(|face| face.verts.len() == 4))
}

/// Build a rounded axis-aligned box from flat sides, edge strips and spherical corner patches.
fn try_bevel_box_all(
    mesh: &PolyMesh,
    width: f64,
    segments: usize,
    op_id: u32,
) -> Option<(PolyMesh, f64)> {
    use std::collections::BTreeMap;

    if mesh.verts.len() != 8 || mesh.faces.len() != 6
        || mesh.faces.iter().any(|face| face.verts.len() != 4)
    {
        return None;
    }
    let bounds = mesh.aabb();
    let center = bounds.center();
    let half = bounds.size() * 0.5;
    let half = [half.x, half.y, half.z];
    let min_half = half[0].min(half[1]).min(half[2]);
    if min_half <= 1e-7 {
        return None;
    }

    // Each source vertex must be a unique corner of this AABB.
    let mut seen = [false; 8];
    let mut corners = Vec::with_capacity(8);
    for point in &mesh.verts {
        let p = *point - center;
        let mut corner = 0;
        for (axis, c) in [p.x, p.y, p.z].into_iter().enumerate() {
            if (c.abs() - half[axis]).abs() > min_half * 1e-9 {
                return None;
            }
            corner |= usize::from(c > 0.0) << axis;
        }
        if seen[corner] {
            return None;
        }
        seen[corner] = true;
        corners.push(corner);
    }
    let width_used = width.min(min_half * 0.95);
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;

    // Integer weights identify vertices shared between a corner patch and adjacent strips.
    let mut ids = BTreeMap::new();
    for corner in 0..8 {
        let sign = |axis: usize| if corner & (1usize << axis) == 0 { -1.0 } else { 1.0 };
        let inset = Vec3::new(
            sign(0) * (half[0] - width_used),
            sign(1) * (half[1] - width_used),
            sign(2) * (half[2] - width_used),
        );
        for y in 0..=segments {
            for z in 0..=segments-y {
                let x = segments - y - z;
                let ray = Vec3::new(sign(0)*x as f64, sign(1)*y as f64, sign(2)*z as f64);
                let vi = out.add_vert(center + inset + ray.normalized() * width_used);
                ids.insert((corner, [x, y, z]), vi);
            }
        }
    }
    let triangle_vertex = |corner, y, z| ids[&(corner, [segments-y-z, y, z])];
    let mut add_face = |mut vertices: SmallVec<[usize; 4]>, tag: Option<&str>, material| {
        let a = out.verts[vertices[0]];
        let b = out.verts[vertices[1]];
        let c = out.verts[vertices[2]];
        if (b - a).cross(c - a).dot(a - center) < 0.0 {
            vertices.reverse();
        }
        let fi = out.add_face(vertices, op_id, tag);
        out.faces[fi].mat_id = material;
        fi
    };

    let bevel_material = mesh.faces[0].mat_id;
    for corner in 0..8 {
        for y in 0..segments {
            for z in 0..segments-y {
                let a = triangle_vertex(corner, y, z);
                let b = triangle_vertex(corner, y + 1, z);
                let c = triangle_vertex(corner, y, z + 1);
                add_face(smallvec![a, b, c], Some("bevel_corner"), bevel_material);
                if y + z + 1 < segments {
                    let d = triangle_vertex(corner, y + 1, z + 1);
                    add_face(smallvec![b, d, c], Some("bevel_corner"), bevel_material);
                }
            }
        }
    }

    for axis in 0..3 {
        let next_axis = (axis + 1) % 3;
        let last_axis = (axis + 2) % 3;
        let weights = |step| {
            let mut w = [0; 3];
            w[next_axis] = step;
            w[last_axis] = segments - step;
            w
        };
        for corner in (0..8).filter(|corner| corner & (1 << axis) == 0) {
            let far = corner | (1 << axis);
            for step in 0..segments {
                let a = weights(step);
                let b = weights(step + 1);
                add_face(smallvec![ids[&(corner,a)], ids[&(far,a)], ids[&(far,b)], ids[&(corner,b)]],
                    Some("bevel"), bevel_material);
            }
        }
    }

    let mut flat = Vec::new();
    let mut used_sides = [false; 6];
    for face in &mesh.faces {
        let axis = (0..3).find(|axis| {
            let bit = 1usize << axis;
            face.verts.iter().all(|&vi| (corners[vi] ^ corners[face.verts[0]]) & bit == 0)
        })?;
        let side = axis * 2 + ((corners[face.verts[0]] >> axis) & 1);
        if used_sides[side] { return None; }
        used_sides[side] = true;
        let mut w = [0; 3];
        w[axis] = segments;
        let verts = face.verts.iter().map(|&vi| ids[&(corners[vi],w)]).collect();
        flat.push((add_face(verts, None, face.mat_id), face));
    }
    for (fi, face) in flat {
        out.faces[fi].tags = face.tags.clone();
    }
    Some((out, width_used))
}

fn try_bevel_vertical_prism(
    mesh: &PolyMesh,
    radius: f64,
    segments: usize,
    shape: f64,
    op_id: u32,
) -> Option<(PolyMesh, Option<f64>)> {
    let custom_shape = (shape - 0.5).abs() > 1e-12;
    let shaped = if custom_shape && segments > 1 { superellipse_arc_points(segments, shape) } else { Vec::new() };
    let ZPrismFootprint { z0, z1, outer: poly, holes } = extract_z_prism_footprint(mesh)?;
    let n = poly.len();
    let mut rounded: Vec<(f64, f64)> = Vec::with_capacity(n * (segments + 1));
    let mut fillet_cyls: Vec<(AnalyticSurface, bool)> = Vec::new();
    let z_mid = 0.5 * (z0 + z1);
    let cos_sharp_thresh = 20.0_f64.to_radians().cos();
    let mut beveled_any = false;
    let mut min_clamped_d: Option<f64> = None;

    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let curr = poly[i];
        let next = poly[(i + 1) % n];
        let e1 = (prev.0 - curr.0, prev.1 - curr.1);
        let e2 = (next.0 - curr.0, next.1 - curr.1);
        let l1 = e1.0.hypot(e1.1);
        let l2 = e2.0.hypot(e2.1);
        if l1 < 1e-6 || l2 < 1e-6 {
            return None;
        }
        let u1 = (e1.0 / l1, e1.1 / l1);
        let u2 = (e2.0 / l2, e2.1 / l2);
        // Skip nearly straight / smooth-curve vertices (turning angle < 20 deg)
        let cos_turn = -(u1.0 * u2.0 + u1.1 * u2.1);
        if cos_turn > cos_sharp_thresh {
            rounded.push(curr);
            continue;
        }
        beveled_any = true;

        // Two rounded corners can share an edge, so each may take up to half of it; at exactly
        // half, the two arcs meet and the edge disappears (a stadium end).
        let d = radius.min(l1 * 0.5).min(l2 * 0.5);
        if d < radius - 1e-9 {
            min_clamped_d = Some(min_clamped_d.map_or(d, |m| m.min(d)));
        }
        let p_start = (curr.0 + u1.0 * d, curr.1 + u1.1 * d);
        let p_end = (curr.0 + u2.0 * d, curr.1 + u2.1 * d);

        if segments == 1 {
            rounded.push(p_start);
            rounded.push(p_end);
        } else if custom_shape {
            // Superellipse corner in the frame of the two edges: (1, 0) lands on p_start and
            // (0, 1) on p_end, both measured from the far corner `curr + (u1 + u2) * d`.
            let far = (curr.0 + (u1.0 + u2.0) * d, curr.1 + (u1.1 + u2.1) * d);
            for &(u, v) in &shaped {
                rounded.push((far.0 - u2.0 * d * u - u1.0 * d * v, far.1 - u2.1 * d * u - u1.1 * d * v));
            }
        } else {
            // Circular fillet tangent to both edges at p_start and p_end
            let dot = (u1.0 * u2.0 + u1.1 * u2.1).clamp(-0.999, 0.999);
            let half_angle = dot.acos() * 0.5;
            let tan_half = half_angle.tan();
            let arc_r = d * tan_half;
            // Bisector direction pointing inward
            let bis = (u1.0 + u2.0, u1.1 + u2.1);
            let bl = bis.0.hypot(bis.1);
            if bl < 1e-6 {
                rounded.push(p_start);
                rounded.push(p_end);
                continue;
            }
            let dist_c = d / half_angle.cos();
            let center = (curr.0 + (bis.0 / bl) * dist_c, curr.1 + (bis.1 / bl) * dist_c);
            if segments >= 3 && arc_r > 1e-7 {
                // CCW outer loop: convex corner turns left (`u2 × u1 > 0`), concave turns right.
                let cross_z = u2.0 * u1.1 - u2.1 * u1.0;
                let same_sense = cross_z >= 0.0;
                fillet_cyls.push((
                    AnalyticSurface::cylinder(Vec3::new(center.0, center.1, z_mid), Vec3::Z, arc_r),
                    same_sense,
                ));
            }
            let a0 = (p_start.1 - center.1).atan2(p_start.0 - center.0);
            let mut a1 = (p_end.1 - center.1).atan2(p_end.0 - center.0);
            let mut da = a1 - a0;
            while da > PI {
                da -= 2.0 * PI;
            }
            while da < -PI {
                da += 2.0 * PI;
            }
            a1 = a0 + da;
            for s in 0..=segments {
                let t = (s as f64) / (segments as f64);
                let a = a0 + (a1 - a0) * t;
                rounded.push((center.0 + arc_r * a.cos(), center.1 + arc_r * a.sin()));
            }
        }
    }
    if !beveled_any {
        return None;
    }
    let rounded = simplify_collinear_2d(&rounded, 1e-8);
    if rounded.len() < 3 || poly_has_self_intersection_2d(&rounded) {
        return None;
    }
    for hole in &holes {
        if !loops_disjoint_and_contained(&rounded, hole) {
            return None;
        }
    }
    let mut res = if holes.is_empty() {
        make_extrude_2d(&rounded, z0, z1, op_id).ok()?
    } else {
        make_extrude_2d_with_known_holes(&rounded, &holes, z0, z1, op_id).ok()?
    };
    // Preserve exact analytic cylinders on both newly filleted corners (segs >= 3) and inherited
    // vertical cylindrical walls/bores from the source mesh.
    fillet_cyls.extend(collect_z_cylinder_surfaces(mesh));
    tag_matching_curved_surfaces(&mut res, &fillet_cyls);
    res.tag_all_faces("bevel");
    if mesh.materials.len() == 1 {
        res.assign_material(mesh.materials[0].clone(), None);
    } else if mesh.materials.len() > 1 {
        transfer_face_materials(mesh, &mut res);
    }
    res.smooth_angle_deg = mesh.smooth_angle_deg;
    res.weighted_normals = mesh.weighted_normals;
    Some((res, min_clamped_d))
}

/// Give every face of `dst` (rebuilt from `src`, e.g. a re-extruded prism) the material of the
/// closest `src` face facing the same way (#173: vertical bevel dropped per-face materials).
fn transfer_face_materials(src: &PolyMesh, dst: &mut PolyMesh) {
    dst.materials = src.materials.clone();
    let info = |m: &PolyMesh, fi: usize| -> (Vec3, Vec3) {
        let f = &m.faces[fi];
        let mut c = Vec3::ZERO;
        for &v in &f.verts {
            c += m.verts[v];
        }
        (c / f.verts.len().max(1) as f64, m.face_normal(fi))
    };
    let src_info: Vec<(Vec3, Vec3, u16)> = (0..src.faces.len())
        .map(|fi| {
            let (c, n) = info(src, fi);
            (c, n, src.faces[fi].mat_id)
        })
        .collect();
    for fi in 0..dst.faces.len() {
        let (c, n) = info(dst, fi);
        let mut best: Option<(f64, u16)> = None;
        for &(sc, sn, mid) in &src_info {
            // Prefer faces facing the same way; break ties by distance.
            let facing = n.dot(sn);
            if facing < 0.5 {
                continue;
            }
            let d = (sc - c).len_sq() * (2.0 - facing);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, mid));
            }
        }
        if let Some((_, mid)) = best {
            dst.faces[fi].mat_id = mid;
        }
    }
}

type ZPrismRing = (Vec<(f64, f64)>, f64);
type TaggedZPrismRing<'a> = (Vec<(f64, f64)>, f64, &'a str);

/// Extract ordered horizontal rings `(poly_xy, z)` from bottom face to top face on a Z-prism
/// (including prisms that already have a top or bottom bevel!). Returns `None` if mesh is not a layered Z-prism.
fn extract_z_prism_rings(mesh: &PolyMesh, bot_fi: usize, top_fi: usize, z_tol: f64) -> Option<Vec<ZPrismRing>> {
    let bot_raw = &mesh.faces[bot_fi].verts;
    let top_raw = &mesh.faces[top_fi].verts;
    let n = bot_raw.len();
    if n < 3 || top_raw.len() != n {
        return None;
    }
    // Bottom face normal points -Z, so reversing gives CCW order looking from +Z
    let mut cur_ring: Vec<usize> = bot_raw.iter().rev().copied().collect();
    let mut visited_faces = vec![false; mesh.faces.len()];
    visited_faces[bot_fi] = true;
    visited_faces[top_fi] = true;

    // Build fast edge -> incident faces lookup
    let adj = mesh.build_adjacency();
    let mut rings: Vec<(Vec<(f64, f64)>, f64)> = Vec::new();
    let ring_to_xy_z = |ring: &[usize]| -> Option<(Vec<(f64, f64)>, f64)> {
        let z = mesh.verts[ring[0]].z;
        let mut pts = Vec::with_capacity(ring.len());
        for &vi in ring {
            let p = mesh.verts[vi];
            if (p.z - z).abs() > z_tol {
                return None;
            }
            pts.push((p.x, p.y));
        }
        Some((pts, z))
    };
    rings.push(ring_to_xy_z(&cur_ring)?);

    let top_set: HashSet<usize> = top_raw.iter().copied().collect();
    for _step in 0..64 {
        if cur_ring.iter().all(|v| top_set.contains(v)) {
            break;
        }
        let mut next_ring = vec![usize::MAX; n];
        for j in 0..n {
            let u = cur_ring[j];
            let v = cur_ring[(j + 1) % n];
            let inc = adj.edge_faces.get(&edge_key(u, v))?;
            let quad_fi = *inc.iter().find(|&&fi| !visited_faces[fi])?;
            let qv = &mesh.faces[quad_fi].verts;
            if qv.len() != 4 {
                return None;
            }
            // Find the edge opposite to (u, v) in quad `qv`
            let pos_u = qv.iter().position(|&x| x == u)?;
            let pos_v = qv.iter().position(|&x| x == v)?;
            let (u_up, v_up) = if (pos_u + 1) % 4 == pos_v {
                (qv[(pos_u + 3) % 4], qv[(pos_v + 1) % 4])
            } else if (pos_v + 1) % 4 == pos_u {
                (qv[(pos_u + 1) % 4], qv[(pos_v + 3) % 4])
            } else {
                return None;
            };
            if next_ring[j] != usize::MAX && next_ring[j] != u_up {
                return None;
            }
            next_ring[j] = u_up;
            let nj = (j + 1) % n;
            if next_ring[nj] != usize::MAX && next_ring[nj] != v_up {
                return None;
            }
            next_ring[nj] = v_up;
        }
        if next_ring.contains(&usize::MAX) {
            return None;
        }
        // Mark strip quads visited
        for j in 0..n {
            let u = cur_ring[j];
            let v = cur_ring[(j + 1) % n];
            if let Some(inc) = adj.edge_faces.get(&edge_key(u, v)) {
                for &fi in inc {
                    visited_faces[fi] = true;
                }
            }
        }
        rings.push(ring_to_xy_z(&next_ring)?);
        cur_ring = next_ring;
    }
    if rings.len() < 2 || !cur_ring.iter().all(|v| top_set.contains(v)) {
        return None;
    }
    Some(rings)
}

fn inset_ccw_poly(poly: &[(f64, f64)], inset_d: f64) -> Vec<(f64, f64)> {
    if inset_d <= 1e-9 {
        return poly.to_vec();
    }
    let n = poly.len();
    let mut cx = 0.0;
    let mut cy = 0.0;
    for &(x, y) in poly {
        cx += x;
        cy += y;
    }
    cx /= n as f64;
    cy /= n as f64;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let curr = poly[i];
        let next = poly[(i + 1) % n];
        let e1 = (curr.0 - prev.0, curr.1 - prev.1);
        let e2 = (next.0 - curr.0, next.1 - curr.1);
        let l1 = e1.0.hypot(e1.1).max(1e-9);
        let l2 = e2.0.hypot(e2.1).max(1e-9);
        // Inward normals for CCW polygon: (-ey, ex)
        let n1 = (-e1.1 / l1, e1.0 / l1);
        let n2 = (-e2.1 / l2, e2.0 / l2);
        let denom = 1.0 + n1.0 * n2.0 + n1.1 * n2.1;
        if denom > 0.1 {
            let mx = (n1.0 + n2.0) / denom;
            let my = (n1.1 + n2.1) / denom;
            out.push((curr.0 + mx * inset_d, curr.1 + my * inset_d));
        } else {
            let dx = cx - curr.0;
            let dy = cy - curr.1;
            let dl = dx.hypot(dy).max(1e-9);
            out.push((curr.0 + dx / dl * inset_d, curr.1 + dy / dl * inset_d));
        }
    }
    out
}

/// Compute a conservative upper bound on inward 2D polygon inset distance so opposite edges
/// cannot cross and no edge can invert during `try_bevel_z_rims`.
fn max_safe_poly_inset(poly: &[(f64, f64)]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    // Precompute miter directions matching `inset_ccw_poly`
    let mut cx = 0.0;
    let mut cy = 0.0;
    for &(x, y) in poly {
        cx += x;
        cy += y;
    }
    cx /= n as f64;
    cy /= n as f64;

    let mut miters = Vec::with_capacity(n);
    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let curr = poly[i];
        let next = poly[(i + 1) % n];
        let e1 = (curr.0 - prev.0, curr.1 - prev.1);
        let e2 = (next.0 - curr.0, next.1 - curr.1);
        let l1 = e1.0.hypot(e1.1).max(1e-9);
        let l2 = e2.0.hypot(e2.1).max(1e-9);
        let n1 = (-e1.1 / l1, e1.0 / l1);
        let n2 = (-e2.1 / l2, e2.0 / l2);
        let denom = 1.0 + n1.0 * n2.0 + n1.1 * n2.1;
        if denom > 0.1 {
            miters.push(((n1.0 + n2.0) / denom, (n1.1 + n2.1) / denom));
        } else {
            let dx = cx - curr.0;
            let dy = cy - curr.1;
            let dl = dx.hypot(dy).max(1e-9);
            miters.push((dx / dl, dy / dl));
        }
    }

    let mut max_d = f64::INFINITY;
    // 1. Edge-collapse bound: keep every edge >= 10% of its original length
    for i in 0..n {
        let j = (i + 1) % n;
        let ex = poly[j].0 - poly[i].0;
        let ey = poly[j].1 - poly[i].1;
        let elen = ex.hypot(ey);
        if elen < 1e-12 {
            continue;
        }
        let tx = ex / elen;
        let ty = ey / elen;
        let shrink_rate = (miters[i].0 * tx + miters[i].1 * ty) - (miters[j].0 * tx + miters[j].1 * ty);
        if shrink_rate > 1e-9 {
            max_d = max_d.min(0.9 * elen / shrink_rate);
        }
    }

    // 2. Opposite-edge clearance bound: prevent vertex/edge collisions across thin walls & rods
    let point_seg_dist = |p: (f64, f64), a: (f64, f64), b: (f64, f64)| -> f64 {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let l2 = dx * dx + dy * dy;
        if l2 < 1e-18 {
            return (p.0 - a.0).hypot(p.1 - a.1);
        }
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0);
        let qx = a.0 + dx * t;
        let qy = a.1 + dy * t;
        (p.0 - qx).hypot(p.1 - qy)
    };
    if n <= 128 {
        for i in 0..n {
            let p = poly[i];
            let mi = miters[i];
            let prev_edge = (i + n - 1) % n;
            for e in 0..n {
                if e == i || e == prev_edge {
                    continue;
                }
                let a = poly[e];
                let b = poly[(e + 1) % n];
                let ex = b.0 - a.0;
                let ey = b.1 - a.1;
                let el = ex.hypot(ey);
                if el < 1e-12 {
                    continue;
                }
                // Only check opposing walls (whose inward normal faces opposite to vertex miter)
                let ne = (-ey / el, ex / el);
                if mi.0 * ne.0 + mi.1 * ne.1 >= -0.1 {
                    continue;
                }
                let dist = point_seg_dist(p, a, b);
                // Two opposite walls approach each other at speed ~2*d, so clamp at 0.45 * clearance
                max_d = max_d.min(0.45 * dist);
            }
        }
    } else {
        // O(n) fallback for very dense polygons: distance from centroid to each edge
        for e in 0..n {
            let dist = point_seg_dist((cx, cy), poly[e], poly[(e + 1) % n]);
            max_d = max_d.min(0.9 * dist);
        }
    }

    if max_d.is_finite() {
        max_d.max(0.0)
    } else {
        0.0
    }
}

/// Exact top and/or bottom perimeter bevel on a Z-prism (box, hex prism, cylinder, etc.).
/// Preserves any existing bevel on the opposite rim so chained `bevel(top_rim) | bevel(bottom_rim)`
/// produces exact, non-shrinking geometry identical to `bevel(outer_rim)`.
fn try_bevel_z_rims(
    mesh: &PolyMesh,
    width: f64,
    segments: usize,
    shape: f64,
    do_top: bool,
    do_bot: bool,
    op_id: u32,
) -> Option<(PolyMesh, Option<f64>, usize)> {
    let bb = mesh.aabb();
    let z0 = bb.min.z;
    let z1 = bb.max.z;
    let h = z1 - z0;
    if h < 1e-9 {
        return None;
    }
    let z_tol = (1e-4 * h).max(1e-9);
    let xy_tol = (1e-5 * bb.size().x.max(bb.size().y)).max(1e-9);
    let top_faces: Vec<usize> = (0..mesh.faces.len())
        .filter(|&fi| {
            mesh.face_normal(fi).z > 0.99 && (mesh.face_centroid(fi).z - z1).abs() < z_tol
        })
        .collect();
    let bot_faces: Vec<usize> = (0..mesh.faces.len())
        .filter(|&fi| {
            mesh.face_normal(fi).z < -0.99 && (mesh.face_centroid(fi).z - z0).abs() < z_tol
        })
        .collect();
    if top_faces.len() != 1 || bot_faces.len() != 1 {
        return try_bevel_z_rims_footprint(mesh, width, segments, shape, do_top, do_bot, op_id);
    }

    let Some(existing) = extract_z_prism_rings(mesh, bot_faces[0], top_faces[0], z_tol) else {
        return try_bevel_z_rims_footprint(mesh, width, segments, shape, do_top, do_bot, op_id);
    };
    let n = existing[0].0.len();
    let k = existing.len();

    // Helper: check if two consecutive rings have identical XY (i.e. a vertical side wall)
    let is_same_xy = |a: &[(f64, f64)], b: &[(f64, f64)]| -> bool {
        a.iter().zip(b.iter()).all(|(p, q)| (p.0 - q.0).hypot(p.1 - q.1) < xy_tol)
    };

    // Build final ring stack `(poly_xy, z, tag_from_prev)` preserving untouched ends!
    let mut final_rings: Vec<TaggedZPrismRing<'_>> = Vec::new();

    // Determine vertical span available at bottom & top, AND clamp against 2D cap XY inradius!
    let bot_avail = existing[1].1 - existing[0].1;
    let top_avail = existing[k - 1].1 - existing[k - 2].1;
    let bot_is_vert = is_same_xy(&existing[0].0, &existing[1].0);
    let top_is_vert = is_same_xy(&existing[k - 2].0, &existing[k - 1].0);
    let bot_xy_max = max_safe_poly_inset(&existing[0].0);
    let top_xy_max = max_safe_poly_inset(&existing[k - 1].0);

    // If k == 2 and both ends requested, share available height symmetrically
    let (w_bot, w_top) = if k == 2 && do_top && do_bot {
        let w = width.min(h * 0.45).min(bot_xy_max).min(top_xy_max);
        (w, w)
    } else {
        let wb = width.min(bot_avail * 0.9).min(bot_xy_max);
        let wt = width.min(top_avail * 0.9).min(top_xy_max);
        (wb, wt)
    };

    let mut clamped_w: Option<f64> = None;
    if do_bot && bot_is_vert && w_bot < width - 1e-9 {
        clamped_w = Some(clamped_w.map_or(w_bot, |m| m.min(w_bot)));
    }
    if do_top && top_is_vert && w_top < width - 1e-9 {
        clamped_w = Some(clamped_w.map_or(w_top, |m| m.min(w_top)));
    }

    let profile = superellipse_arc_points(segments, shape);
    // Bottom end
    if do_bot && bot_is_vert && w_bot > 1e-7 {
        let base_poly = &existing[0].0;
        for (s, &(u, v)) in profile.iter().enumerate() {
            let t = (s as f64) / (segments as f64); // 0 = bottom cap inner, 1 = side start
            let (ins, dz) = if segments == 1 {
                (w_bot * (1.0 - t), w_bot * t)
            } else {
                (w_bot * (1.0 - v), w_bot * (1.0 - u))
            };
            final_rings.push((inset_ccw_poly(base_poly, ins), z0 + dz, "bevel"));
        }
    } else {
        final_rings.push((existing[0].0.clone(), existing[0].1, "side"));
    }

    // Middle untouched rings (preserving any existing bevel on top or bottom!)
    for idx in 1..(k - 1) {
        let tag = if is_same_xy(&existing[idx - 1].0, &existing[idx].0) {
            "side"
        } else {
            "bevel"
        };
        final_rings.push((existing[idx].0.clone(), existing[idx].1, tag));
    }

    // Top end
    if do_top && top_is_vert && w_top > 1e-7 {
        let top_poly = &existing[k - 1].0;
        for (s, &(u, v)) in profile.iter().enumerate() {
            let t = (s as f64) / (segments as f64); // 0 = side end, 1 = top cap inner
            let (ins, dz) = if segments == 1 {
                (w_top * t, w_top * (1.0 - t))
            } else {
                (w_top * (1.0 - u), w_top * (1.0 - v))
            };
            let tag = if s == 0 { "side" } else { "bevel" };
            final_rings.push((inset_ccw_poly(top_poly, ins), z1 - dz, tag));
        }
    } else {
        let tag = if is_same_xy(&existing[k - 2].0, &existing[k - 1].0) {
            "side"
        } else {
            "bevel"
        };
        final_rings.push((existing[k - 1].0.clone(), existing[k - 1].1, tag));
    }

    // Deduplicate consecutive rings at virtually identical Z & XY
    let mut clean_rings: Vec<TaggedZPrismRing<'_>> = Vec::with_capacity(final_rings.len());
    for r in final_rings {
        if let Some(prev) = clean_rings.last() {
            if (prev.1 - r.1).abs() < 1e-7 && is_same_xy(&prev.0, &r.0) {
                continue;
            }
        }
        clean_rings.push(r);
    }

    let mut m = PolyMesh::new();
    m.materials = mesh.materials.clone();
    m.smooth_angle_deg = mesh.smooth_angle_deg;
    m.weighted_normals = mesh.weighted_normals;
    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(clean_rings.len());
    for (p2, z, _) in &clean_rings {
        let mut ring = Vec::with_capacity(n);
        for &(x, y) in p2 {
            ring.push(m.add_vert(Vec3::new(x, y, *z)));
        }
        rings.push(ring);
    }

    // Bottom cap
    let bot_rev: SmallVec<[usize; 4]> = rings[0].iter().rev().copied().collect();
    m.add_face(bot_rev, op_id, Some("bottom"));
    // Side & bevel quad strips
    for i in 0..(rings.len() - 1) {
        let tag = clean_rings[i + 1].2;
        for j in 0..n {
            let nj = (j + 1) % n;
            m.add_face(
                smallvec![rings[i][j], rings[i][nj], rings[i + 1][nj], rings[i + 1][j]],
                op_id,
                Some(tag),
            );
        }
    }
    // Top cap
    let top_f: SmallVec<[usize; 4]> = rings
        .last()
        .expect("prism bevel produces at least two rings")
        .iter()
        .copied()
        .collect();
    m.add_face(top_f, op_id, Some("top"));
    m.ensure_outward_winding();
    let mut rim_cands = collect_z_cylinder_surfaces(mesh);
    if segments == 1 {
        let mut cones_to_snap: Vec<(Vec3, f64, f64)> = Vec::new();
        for &(surf, ss) in &rim_cands.clone() {
            if ss {
                if let AnalyticSurface::Cylinder { origin, radius, .. } = surf {
                    if do_top && top_is_vert && w_top > 1e-7 && radius > w_top + 1e-7 {
                        cones_to_snap.push((origin, z1, radius - w_top));
                        rim_cands.push((
                            AnalyticSurface::cone(
                                Vec3::new(origin.x, origin.y, z1),
                                -Vec3::Z,
                                radius - w_top,
                                std::f64::consts::FRAC_PI_4,
                            ),
                            true,
                        ));
                    }
                    if do_bot && bot_is_vert && w_bot > 1e-7 && radius > w_bot + 1e-7 {
                        cones_to_snap.push((origin, z0, radius - w_bot));
                        rim_cands.push((
                            AnalyticSurface::cone(
                                Vec3::new(origin.x, origin.y, z0),
                                Vec3::Z,
                                radius - w_bot,
                                std::f64::consts::FRAC_PI_4,
                            ),
                            true,
                        ));
                    }
                }
            }
        }
        // Snap miter-drifted circular chamfer rings (`r_miter = R - w*sec(pi/N)`) to exact `R - w`.
        for (origin, z_cap, r_target) in cones_to_snap {
            for v in &mut m.verts {
                if (v.z - z_cap).abs() < 1e-6 {
                    let dx = v.x - origin.x;
                    let dy = v.y - origin.y;
                    let r = dx.hypot(dy);
                    if r > 1e-9 && (r - r_target).abs() < 0.05 * r_target {
                        v.x = origin.x + dx * (r_target / r);
                        v.y = origin.y + dy * (r_target / r);
                    }
                }
            }
        }
    }
    tag_matching_curved_surfaces(&mut m, &rim_cands);
    tag_untagged_planar_faces(&mut m);
    Some((m, clamped_w, 0))
}

/// Minimum 2D Euclidean distance between two closed polygons `a` and `b`.
fn min_poly_clearance_2d(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
    let point_seg_dist = |p: (f64, f64), s0: (f64, f64), s1: (f64, f64)| -> f64 {
        let dx = s1.0 - s0.0;
        let dy = s1.1 - s0.1;
        let l2 = dx * dx + dy * dy;
        if l2 < 1e-18 {
            return (p.0 - s0.0).hypot(p.1 - s0.1);
        }
        let t = (((p.0 - s0.0) * dx + (p.1 - s0.1) * dy) / l2).clamp(0.0, 1.0);
        (p.0 - (s0.0 + dx * t)).hypot(p.1 - (s0.1 + dy * t))
    };
    let mut best = f64::INFINITY;
    for &p in a {
        for j in 0..b.len() {
            best = best.min(point_seg_dist(p, b[j], b[(j + 1) % b.len()]));
        }
    }
    for &p in b {
        for j in 0..a.len() {
            best = best.min(point_seg_dist(p, a[j], a[(j + 1) % a.len()]));
        }
    }
    best
}

/// Exact top and/or bottom outer-rim bevel on an axis-aligned Z-prism with triangulated caps
/// and/or inner through-holes (e.g. a holed disc or plate after `cut()`).
fn try_bevel_z_rims_footprint(
    mesh: &PolyMesh,
    width: f64,
    segments: usize,
    shape: f64,
    do_top: bool,
    do_bot: bool,
    op_id: u32,
) -> Option<(PolyMesh, Option<f64>, usize)> {
    let ZPrismFootprint {
        z0,
        z1,
        outer,
        holes,
    } = extract_z_prism_footprint(mesh)?;
    let h = z1 - z0;
    if h < 1e-9 || outer.len() < 3 {
        return None;
    }

    let z_max = if do_top && do_bot { h * 0.45 } else { h * 0.9 };
    let mut xy_max = max_safe_poly_inset(&outer);
    for hole in &holes {
        let clr = min_poly_clearance_2d(&outer, hole);
        if clr.is_finite() {
            xy_max = xy_max.min(clr * 0.85);
        }
    }
    let mut w = width.min(z_max).min(xy_max);
    if w <= 1e-7 {
        return None;
    }

    // Ensure the inset outer loop stays simple and strictly encloses every through-hole.
    let mut inset_ok = false;
    for _ in 0..6 {
        let inset_outer = inset_ccw_poly(&outer, w);
        if !poly_has_self_intersection_2d(&inset_outer)
            && holes.iter().all(|hole| loops_disjoint_and_contained(&inset_outer, hole))
        {
            inset_ok = true;
            break;
        }
        w *= 0.5;
        if w <= 1e-7 {
            break;
        }
    }
    if !inset_ok {
        return None;
    }

    let clamped_w = if w < width - 1e-9 { Some(w) } else { None };
    let xy_tol = (1e-5 * mesh.aabb().size().x.max(mesh.aabb().size().y)).max(1e-9);
    let is_same_xy = |a: &[(f64, f64)], b: &[(f64, f64)]| -> bool {
        a.iter()
            .zip(b.iter())
            .all(|(p, q)| (p.0 - q.0).hypot(p.1 - q.1) < xy_tol)
    };

    let profile = superellipse_arc_points(segments, shape);
    let mut final_rings: Vec<TaggedZPrismRing<'_>> = Vec::new();
    if do_bot {
        for (s, &(u, v)) in profile.iter().enumerate() {
            let t = (s as f64) / (segments as f64);
            let (ins, dz) = if segments == 1 {
                (w * (1.0 - t), w * t)
            } else {
                (w * (1.0 - v), w * (1.0 - u))
            };
            final_rings.push((inset_ccw_poly(&outer, ins), z0 + dz, "bevel"));
        }
    } else {
        final_rings.push((outer.clone(), z0, "side"));
    }

    if do_top {
        for (s, &(u, v)) in profile.iter().enumerate() {
            let t = (s as f64) / (segments as f64);
            let (ins, dz) = if segments == 1 {
                (w * t, w * (1.0 - t))
            } else {
                (w * (1.0 - u), w * (1.0 - v))
            };
            let tag = if s == 0 { "side" } else { "bevel" };
            final_rings.push((inset_ccw_poly(&outer, ins), z1 - dz, tag));
        }
    } else {
        final_rings.push((outer.clone(), z1, "side"));
    }

    let mut clean_rings: Vec<TaggedZPrismRing<'_>> = Vec::with_capacity(final_rings.len());
    for r in final_rings {
        if let Some(prev) = clean_rings.last() {
            if (prev.1 - r.1).abs() < 1e-7 && is_same_xy(&prev.0, &r.0) {
                continue;
            }
        }
        clean_rings.push(r);
    }
    if clean_rings.len() < 2 {
        return None;
    }

    let mut m = PolyMesh::new();
    m.materials = mesh.materials.clone();
    m.smooth_angle_deg = mesh.smooth_angle_deg;
    m.weighted_normals = mesh.weighted_normals;
    let n = outer.len();

    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(clean_rings.len());
    for (p2, z, _) in &clean_rings {
        let mut ring = Vec::with_capacity(n);
        for &(x, y) in p2 {
            ring.push(m.add_vert(Vec3::new(x, y, *z)));
        }
        rings.push(ring);
    }

    // Outer side & bevel quad strips
    for i in 0..(rings.len() - 1) {
        let tag = clean_rings[i + 1].2;
        for j in 0..n {
            let nj = (j + 1) % n;
            m.add_face(
                smallvec![rings[i][j], rings[i][nj], rings[i + 1][nj], rings[i + 1][j]],
                op_id,
                Some(tag),
            );
        }
    }

    // Inner through-hole vertical walls
    let mut bot_holes = Vec::with_capacity(holes.len());
    let mut top_holes = Vec::with_capacity(holes.len());
    for hole in &holes {
        let hn = hole.len();
        let mut h_bot = Vec::with_capacity(hn);
        let mut h_top = Vec::with_capacity(hn);
        for &(x, y) in hole {
            h_bot.push(m.add_vert(Vec3::new(x, y, z0)));
        }
        for &(x, y) in hole {
            h_top.push(m.add_vert(Vec3::new(x, y, z1)));
        }
        for j in 0..hn {
            let nj = (j + 1) % hn;
            m.add_face(
                smallvec![h_bot[j], h_bot[nj], h_top[nj], h_top[j]],
                op_id,
                Some("side"),
            );
        }
        bot_holes.push((hole.clone(), h_bot));
        top_holes.push((hole.clone(), h_top));
    }

    // Bottom & top caps (supporting both solid and holed footprints cleanly)
    let top_ring = rings.last()?;
    if holes.is_empty() {
        let bot_rev: SmallVec<[usize; 4]> = rings[0].iter().rev().copied().collect();
        m.add_face(bot_rev, op_id, Some("bottom"));
        let top_f: SmallVec<[usize; 4]> = top_ring.iter().copied().collect();
        m.add_face(top_f, op_id, Some("top"));
    } else {
        let bot_tris = triangulate_polygon_with_holes_2d(&clean_rings[0].0, &rings[0], &bot_holes);
        let top_tris = triangulate_polygon_with_holes_2d(
            &clean_rings.last()?.0,
            top_ring,
            &top_holes,
        );
        if bot_tris.is_empty() || top_tris.is_empty() {
            return None;
        }
        for [a, b, c] in bot_tris {
            m.add_face(smallvec![a, c, b], op_id, Some("bottom"));
        }
        for [a, b, c] in top_tris {
            m.add_face(smallvec![a, b, c], op_id, Some("top"));
        }
    }

    m.ensure_outward_winding();
    let inv = MeshInvariants::compute(&m);
    if !inv.is_valid_solid() {
        return None;
    }
    Some((m, clamped_w, holes.len()))
}

/// Steepest wall (largest |normal.z|) the rim rounding follows; flatter faces count as ledges.
const RIM_WALL_MAX_NZ: f64 = 0.6;
/// Share of the local wall thickness one rim may take. Both rims of a wall at this share meet in
/// a hair-thin flat: a bullnose.
const RIM_BULLNOSE_SHARE: f64 = 0.495;

/// Round (`segments > 1`) or chamfer every rim loop of the top and/or bottom cap of a solid whose
/// walls run (near) vertically away from that cap: trays, boxes, pots, tubes, shelled parts,
/// plates with holes. Each loop's width is clamped to just under half its distance to the other
/// loops of the same cap (the local wall thickness), so the two rims of a thin wall meet as a
/// bullnose instead of squeezing every edge to a sliver. Returns the smallest width used when a
/// loop had to shrink noticeably.
fn try_round_cap_rims(
    mesh: &PolyMesh,
    width: f64,
    segments: usize,
    shape: f64,
    do_top: bool,
    do_bot: bool,
    op_id: u32,
) -> Option<(PolyMesh, Option<f64>)> {
    let mut m = mesh.clone();
    let mut used: Option<f64> = None;
    if do_top {
        let (out, u) = round_top_cap_rims(&m, width, segments, shape, "top", op_id)?;
        m = out;
        used = u;
    }
    if do_bot {
        // the bottom cap is the top cap of the mirrored part (mirroring flips the winding back)
        m.scale(Vec3::new(1.0, 1.0, -1.0));
        let (mut out, u) = round_top_cap_rims(&m, width, segments, shape, "bottom", op_id)?;
        out.scale(Vec3::new(1.0, 1.0, -1.0));
        m = out;
        if let Some(u) = u {
            used = Some(used.map_or(u, |p| p.min(u)));
        }
    }
    Some((m, used))
}

/// Round the rims of the top cap only (see [`try_round_cap_rims`]).
pub fn round_top_rims(mesh: &PolyMesh, width: f64, segments: usize, op_id: u32) -> Result<(PolyMesh, Option<f64>), String> {
    if !width.is_finite() || width <= 0.0 {
        return Err(format!("rim: width must be finite and > 0 (got {width})"));
    }
    round_top_cap_rims(mesh, width, segments.clamp(1, 16), 0.5, "top", op_id).ok_or_else(|| {
        "rim: the top of this part is not a flat cap above (near) vertical walls, so its rim cannot be rounded".to_string()
    })
}

/// A 2D segment (wall outline at one height).
type Seg2 = ((f64, f64), (f64, f64));

/// A rim loop of the top cap: its outline (cap orientation: material on the left), the cap loop
/// group it belongs to (an outer loop and its holes) and whether it is an outer loop.
struct CapLoop {
    pts: Vec<(f64, f64)>,
    group: usize,
    outer: bool,
}

fn round_top_cap_rims(
    mesh: &PolyMesh,
    width: f64,
    segments: usize,
    shape: f64,
    cap_tag: &str,
    op_id: u32,
) -> Option<(PolyMesh, Option<f64>)> {
    let bb = mesh.aabb();
    if !bb.is_valid() || mesh.faces.is_empty() {
        return None;
    }
    let size = bb.size();
    let scale = size.x.max(size.y).max(size.z).max(1e-9);
    let zmax = bb.max.z;
    let cap_tol = 1e-6 * scale;

    // 1. The flat top cap, and how far below it the first face that is neither cap nor wall sits.
    let nf = mesh.faces.len();
    let mut is_cap = vec![false; nf];
    let mut z_feat = f64::NEG_INFINITY;
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.verts.len() < 3 {
            return None;
        }
        let n = mesh.face_normal(fi);
        let ztop = f.verts.iter().map(|&v| mesh.verts[v].z).fold(f64::NEG_INFINITY, f64::max);
        if n.z > 0.99 && f.verts.iter().all(|&v| (mesh.verts[v].z - zmax).abs() < cap_tol) {
            is_cap[fi] = true;
        } else if !(n.len_sq() > 0.5 && n.z.abs() <= RIM_WALL_MAX_NZ) {
            z_feat = z_feat.max(ztop);
        }
    }
    let room = zmax - z_feat;
    if !is_cap.iter().any(|&c| c) || room.is_nan() || room <= 1e-9 * scale {
        return None;
    }

    // 2. The cap's boundary loops (outer CCW, holes CW), grouped outer + its holes.
    let mut cap_dir: HashSet<(usize, usize)> = HashSet::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        if is_cap[fi] {
            let k = f.verts.len();
            for i in 0..k {
                cap_dir.insert((f.verts[i], f.verts[(i + 1) % k]));
            }
        }
    }
    let mut next_v: HashMap<usize, usize> = HashMap::new();
    for &(u, v) in &cap_dir {
        if !cap_dir.contains(&(v, u)) && next_v.insert(u, v).is_some() {
            return None;
        }
    }
    let mut starts: Vec<usize> = next_v.keys().copied().collect();
    starts.sort_unstable();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut cap_loops: Vec<Vec<(f64, f64)>> = Vec::new();
    for s in starts {
        if seen.contains(&s) {
            continue;
        }
        let mut lp = Vec::new();
        let mut cur = s;
        while seen.insert(cur) {
            lp.push((mesh.verts[cur].x, mesh.verts[cur].y));
            cur = *next_v.get(&cur)?;
        }
        if cur != s {
            return None;
        }
        let lp = simplify_collinear_2d(&lp, 1e-9);
        if lp.len() < 3 || poly_area_2d(&lp).abs() < 1e-12 * scale * scale {
            return None;
        }
        cap_loops.push(lp);
    }
    if cap_loops.is_empty() {
        return None;
    }
    let areas: Vec<f64> = cap_loops.iter().map(|l| poly_area_2d(l)).collect();
    let mut loops: Vec<CapLoop> = Vec::with_capacity(cap_loops.len());
    for (i, lp) in cap_loops.iter().enumerate() {
        let group = if areas[i] > 0.0 {
            i
        } else {
            (0..cap_loops.len())
                .filter(|&o| areas[o] > 0.0 && point_in_poly_2d(lp[0], &cap_loops[o]))
                .min_by(|&a, &b| areas[a].total_cmp(&areas[b]))?
        };
        loops.push(CapLoop { pts: lp.clone(), group, outer: areas[i] > 0.0 });
    }

    // 3. Per-loop width: under half the wall to the other loops of its group, and under the room
    //    left above the next ledge.
    let w0 = width.min(0.9 * room);
    let mut w_loop = vec![w0; loops.len()];
    for i in 0..loops.len() {
        for j in (i + 1)..loops.len() {
            if loops[i].group == loops[j].group {
                let c = min_poly_clearance_2d(&loops[i].pts, &loops[j].pts);
                w_loop[i] = w_loop[i].min(RIM_BULLNOSE_SHARE * c);
                w_loop[j] = w_loop[j].min(RIM_BULLNOSE_SHARE * c);
            }
        }
    }

    // 4. Build; a group whose offset rings fold or touch is retried with narrower rims.
    for _ in 0..10 {
        if w_loop.iter().any(|&w| w.is_nan() || w <= 1e-7 * scale) {
            return None;
        }
        match build_rounded_top_cap(mesh, &is_cap, &loops, &w_loop, zmax, segments, shape, cap_tag, op_id) {
            Ok(out) => {
                let w_min = w_loop.iter().copied().fold(f64::INFINITY, f64::min);
                return Some((out, (w_min < width * 0.98).then_some(w_min)));
            }
            Err(Some(g)) => {
                for (i, l) in loops.iter().enumerate() {
                    if l.group == g {
                        w_loop[i] *= 0.7;
                    }
                }
            }
            Err(None) => return None,
        }
    }
    None
}

/// Unit-inset displacement of each vertex of a closed loop (material on the left), skipping
/// near-zero edges. `None` at a spike too sharp to offset cleanly.
fn left_miters(pts: &[(f64, f64)], eps: f64) -> Option<Vec<(f64, f64)>> {
    let n = pts.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let c = pts[i];
        let prev = (1..n).map(|k| pts[(i + n - k) % n]).find(|p| (p.0 - c.0).hypot(p.1 - c.1) > eps)?;
        let next = (1..n).map(|k| pts[(i + k) % n]).find(|p| (p.0 - c.0).hypot(p.1 - c.1) > eps)?;
        let (e1, e2) = ((c.0 - prev.0, c.1 - prev.1), (next.0 - c.0, next.1 - c.1));
        let (l1, l2) = (e1.0.hypot(e1.1), e2.0.hypot(e2.1));
        let n1 = (-e1.1 / l1, e1.0 / l1);
        let n2 = (-e2.1 / l2, e2.0 / l2);
        let denom = 1.0 + n1.0 * n2.0 + n1.1 * n2.1;
        if denom <= 0.1 {
            return None;
        }
        out.push(((n1.0 + n2.0) / denom, (n1.1 + n2.1) / denom));
    }
    Some(out)
}

/// Triangulate the ring between a CCW outer loop and one CW hole loop by zipping along both
/// (always taking the shorter diagonal), as for a thin rim whose two loops run side by side.
fn zip_annulus(o_pts: &[(f64, f64)], o_idx: &[usize], h_pts: &[(f64, f64)], h_idx: &[usize]) -> Option<Vec<[usize; 3]>> {
    let (n, m) = (o_pts.len(), h_pts.len());
    if n < 3 || m < 3 || o_idx.len() != n || h_idx.len() != m {
        return None;
    }
    // walk the hole the same way round as the outline
    let hp: Vec<(f64, f64)> = h_pts.iter().rev().copied().collect();
    let hi: Vec<usize> = h_idx.iter().rev().copied().collect();
    let d2 = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2);
    let j0 = (0..m).min_by(|&a, &b| d2(o_pts[0], hp[a]).total_cmp(&d2(o_pts[0], hp[b])))?;
    let mut tris = Vec::with_capacity(n + m);
    let (mut i, mut j) = (0usize, 0usize);
    while i < n || j < m {
        let (oi, oi1) = (i % n, (i + 1) % n);
        let (hj, hj1) = ((j0 + j) % m, (j0 + j + 1) % m);
        let advance_o = j >= m || (i < n && d2(o_pts[oi1], hp[hj]) <= d2(o_pts[oi], hp[hj1]));
        if advance_o {
            tris.push([o_idx[oi], o_idx[oi1], hi[hj]]);
            i += 1;
        } else {
            tris.push([o_idx[oi], hi[hj1], hi[hj]]);
            j += 1;
        }
    }
    Some(tris)
}

/// For each vertex of a closed loop: the corner before it, the corner after it and its share of
/// the way between them along the loop (`(j, j, 0)` for a corner itself). `None` if the loop
/// has no corners.
fn straight_runs(pts: &[(f64, f64)], eps: f64) -> Option<Vec<(usize, usize, f64)>> {
    let n = pts.len();
    let corner: Vec<bool> = (0..n)
        .map(|i| {
            let c = pts[i];
            let prev = (1..n).map(|k| pts[(i + n - k) % n]).find(|p| (p.0 - c.0).hypot(p.1 - c.1) > eps);
            let next = (1..n).map(|k| pts[(i + k) % n]).find(|p| (p.0 - c.0).hypot(p.1 - c.1) > eps);
            let (Some(p), Some(q)) = (prev, next) else { return true };
            let (e1, e2) = ((c.0 - p.0, c.1 - p.1), (q.0 - c.0, q.1 - c.1));
            let (l1, l2) = (e1.0.hypot(e1.1), e2.0.hypot(e2.1));
            (e1.0 * e2.1 - e1.1 * e2.0).abs() > 1e-7 * l1 * l2 || e1.0 * e2.0 + e1.1 * e2.1 <= 0.0
        })
        .collect();
    let first = corner.iter().position(|&c| c)?;
    let mut out = vec![(0usize, 0usize, 0.0f64); n];
    let mut a = first;
    loop {
        let mut b = (a + 1) % n;
        let mut len = vec![0.0];
        while !corner[b] {
            b = (b + 1) % n;
        }
        // cumulative length a -> b
        let mut k = a;
        while k != b {
            let nk = (k + 1) % n;
            let l = len.last().copied().unwrap_or(0.0) + (pts[nk].0 - pts[k].0).hypot(pts[nk].1 - pts[k].1);
            len.push(l);
            k = nk;
        }
        let total = len.last().copied().unwrap_or(0.0).max(1e-300);
        out[a] = (a, a, 0.0);
        for (s, l) in len.iter().enumerate().skip(1) {
            let j = (a + s) % n;
            if j != b {
                out[j] = (a, b, l / total);
            }
        }
        a = b;
        if a == first {
            break;
        }
    }
    Some(out)
}

/// Cut `mesh` at `zmax - max(w)`, drop everything above and rebuild each rim loop as a stack of
/// offset rings (a quarter round, or a chamfer for one segment) closed by a new flat cap.
/// `Err(Some(group))`: that group's rings fold or touch (retry narrower); `Err(None)`: give up.
#[expect(clippy::too_many_arguments, reason = "internal helper of round_top_cap_rims")]
fn build_rounded_top_cap(
    mesh: &PolyMesh,
    is_cap: &[bool],
    loops: &[CapLoop],
    w_loop: &[f64],
    zmax: f64,
    segments: usize,
    shape: f64,
    cap_tag: &str,
    op_id: u32,
) -> Result<PolyMesh, Option<usize>> {
    let size = mesh.aabb().size();
    let scale = size.x.max(size.y).max(size.z).max(1e-9);
    let tol = 1e-9 * scale;
    let w_max = w_loop.iter().copied().fold(0.0, f64::max);
    let zc = zmax - w_max;
    let side = |z: f64| -> i8 {
        if z > zc + tol {
            1
        } else if z < zc - tol {
            -1
        } else {
            0
        }
    };

    // Split every face crossing z = zc, keep the part below; note the walls of the removed slab.
    let mut out = mesh.clone();
    let mut kept: Vec<Face> = Vec::with_capacity(mesh.faces.len());
    let mut cut_vert: HashMap<(usize, usize), usize> = HashMap::new();
    let mut slab_walls: Vec<usize> = Vec::new();
    let mut sloped = false;
    for (fi, f) in mesh.faces.iter().enumerate() {
        let s: SmallVec<[i8; 8]> = f.verts.iter().map(|&v| side(mesh.verts[v].z)).collect();
        let has_pos = s.iter().any(|&x| x > 0);
        let has_neg = s.iter().any(|&x| x < 0);
        if !has_pos {
            kept.push(f.clone());
            continue;
        }
        if !is_cap[fi] {
            slab_walls.push(fi);
            if mesh.face_normal(fi).z.abs() > 1e-9 {
                sloped = true;
            }
        }
        if !has_neg {
            continue;
        }
        let signs: Vec<i8> = s.iter().copied().filter(|&x| x != 0).collect();
        let changes = (0..signs.len()).filter(|&i| signs[i] != signs[(i + 1) % signs.len()]).count();
        if changes != 2 {
            return Err(None);
        }
        let k = f.verts.len();
        let mut poly: SmallVec<[usize; 4]> = SmallVec::new();
        for i in 0..k {
            let (a, b) = (f.verts[i], f.verts[(i + 1) % k]);
            if s[i] <= 0 {
                poly.push(a);
            }
            if s[i] * s[(i + 1) % k] < 0 {
                let idx = *cut_vert.entry(edge_key(a, b)).or_insert_with(|| {
                    let (pa, pb) = (mesh.verts[a], mesh.verts[b]);
                    let t = (zc - pa.z) / (pb.z - pa.z);
                    let mut p = pa + (pb - pa) * t;
                    p.z = zc;
                    out.add_vert(p)
                });
                poly.push(idx);
            }
        }
        if poly.len() < 3 {
            return Err(None);
        }
        let mut nf = f.clone();
        nf.verts = poly;
        nf.uvs.clear();
        nf.colors.clear();
        kept.push(nf);
    }

    // The cut leaves one open loop per rim; walk them (in the kept faces' direction).
    let mut dir: HashMap<(usize, usize), usize> = HashMap::new();
    for (ki, f) in kept.iter().enumerate() {
        let k = f.verts.len();
        for i in 0..k {
            dir.insert((f.verts[i], f.verts[(i + 1) % k]), ki);
        }
    }
    let mut nxt: HashMap<usize, usize> = HashMap::new();
    for &(u, v) in dir.keys() {
        if !dir.contains_key(&(v, u)) && nxt.insert(u, v).is_some() {
            return Err(None);
        }
    }
    let mut starts: Vec<usize> = nxt.keys().copied().collect();
    starts.sort_unstable();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut cut_loops: Vec<Vec<usize>> = Vec::new();
    for s in starts {
        if seen.contains(&s) {
            continue;
        }
        let mut lp = Vec::new();
        let mut cur = s;
        while seen.insert(cur) {
            if (out.verts[cur].z - zc).abs() > 1e3 * tol {
                return Err(None);
            }
            lp.push(cur);
            cur = *nxt.get(&cur).ok_or(None)?;
        }
        if cur != s || lp.len() < 3 {
            return Err(None);
        }
        lp.reverse(); // cap orientation: material on the left
        cut_loops.push(lp);
    }
    if cut_loops.len() != loops.len() {
        return Err(None);
    }

    // Match each cut loop to its cap rim loop (same orientation, nearest outline).
    let dist_to_loop = |p: (f64, f64), l: &[(f64, f64)]| -> f64 {
        let mut best = f64::INFINITY;
        for j in 0..l.len() {
            let (a, b) = (l[j], l[(j + 1) % l.len()]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l2 = dx * dx + dy * dy;
            let t = if l2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            best = best.min((p.0 - a.0 - dx * t).hypot(p.1 - a.1 - dy * t));
        }
        best
    };
    let mut owner = vec![usize::MAX; cut_loops.len()];
    let mut taken = vec![false; loops.len()];
    for (ci, cl) in cut_loops.iter().enumerate() {
        let pts: Vec<(f64, f64)> = cl.iter().map(|&v| (out.verts[v].x, out.verts[v].y)).collect();
        let outer = poly_area_2d(&pts) > 0.0;
        let mut best = (f64::INFINITY, usize::MAX);
        for (li, l) in loops.iter().enumerate() {
            if l.outer == outer {
                let d = pts.iter().map(|&p| dist_to_loop(p, &l.pts)).fold(0.0, f64::max);
                if d < best.0 {
                    best = (d, li);
                }
            }
        }
        if best.1 == usize::MAX || taken[best.1] || best.0 > w_max + 1e3 * tol {
            return Err(None);
        }
        taken[best.1] = true;
        owner[ci] = best.1;
    }

    // Wall outline at height z: the slab walls cut by that plane, as 2D segments.
    let slice = |z: f64| -> Vec<Seg2> {
        let mut segs = Vec::new();
        for &fi in &slab_walls {
            let fv = &mesh.faces[fi].verts;
            let mut hits: SmallVec<[(f64, f64); 4]> = SmallVec::new();
            for i in 0..fv.len() {
                let (pa, pb) = (mesh.verts[fv[i]], mesh.verts[fv[(i + 1) % fv.len()]]);
                let (da, db) = (pa.z - z, pb.z - z);
                if da.abs() <= tol {
                    hits.push((pa.x, pa.y));
                } else if da * db < 0.0 && db.abs() > tol {
                    let t = da / (da - db);
                    hits.push((pa.x + (pb.x - pa.x) * t, pa.y + (pb.y - pa.y) * t));
                }
            }
            for pair in hits.chunks(2) {
                if pair.len() == 2 {
                    segs.push((pair[0], pair[1]));
                }
            }
        }
        segs
    };

    // Ring heights and insets per loop; rims narrower than the widest first follow the wall up.
    let profile = superellipse_arc_points(segments, shape);
    let levels_for = |w: f64| -> Vec<(f64, f64)> {
        let mut lv = vec![(zc, 0.0)];
        if w < w_max - 1e-12 * scale {
            lv.push((zmax - w, 0.0));
        }
        if segments == 1 {
            lv.push((zmax, w));
        } else {
            for &(u, v) in profile.iter().skip(1) {
                lv.push((zmax - w * (1.0 - v), w * (1.0 - u)));
            }
        }
        lv
    };

    struct Built {
        /// ring 0 is the cut loop itself; rings 1.. hold one vertex per cluster of it
        rings: Vec<Vec<usize>>,
        /// for each vertex of the cut loop, its cluster's slot in rings 1..
        slot: Vec<usize>,
        final_pts: Vec<(f64, f64)>,
    }
    // cut points closer than this (boolean slivers, a wall split next to a corner) move as one
    let eps_c = (1e-3 * w_max).max(1e3 * tol);
    let mut built: Vec<Built> = Vec::with_capacity(cut_loops.len());
    let mut slices: HashMap<u64, Vec<Seg2>> = HashMap::new();
    for (ci, cl) in cut_loops.iter().enumerate() {
        let li = owner[ci];
        let g = loops[li].group;
        let w = w_loop[li];
        let pc: Vec<(f64, f64)> = cl.iter().map(|&v| (out.verts[v].x, out.verts[v].y)).collect();
        let nc = pc.len();
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1) < eps_c;
        let start = (0..nc).find(|&j| !near(pc[(j + nc - 1) % nc], pc[j])).ok_or(None)?;
        let mut slot = vec![0usize; nc];
        let mut keep: Vec<usize> = Vec::new();
        for s in 0..nc {
            let j = (start + s) % nc;
            if s == 0 || !near(pc[(j + nc - 1) % nc], pc[j]) {
                keep.push(j);
            }
            slot[j] = keep.len() - 1;
        }
        if keep.len() < 3 {
            return Err(None);
        }
        let p0: Vec<(f64, f64)> = keep.iter().map(|&j| pc[j]).collect();
        let miters = left_miters(&p0, eps_c).ok_or(Some(g))?;
        let along = straight_runs(&p0, eps_c);
        let mut rings = vec![cl.clone()];
        let mut final_pts = p0.clone();
        for &(z, d) in levels_for(w).iter().skip(1) {
            let wall: Vec<(f64, f64)> = if sloped {
                let zq = z.min(zmax - 1e-4 * w_max);
                let segs = slices.entry(zq.to_bits()).or_insert_with(|| slice(zq));
                let mut pts = Vec::with_capacity(p0.len());
                for (j, &p) in p0.iter().enumerate() {
                    let m = miters[j];
                    let ml = m.0.hypot(m.1);
                    let u = (m.0 / ml, m.1 / ml);
                    let mut best: Option<f64> = None;
                    for &(a, b) in segs.iter() {
                        let e = (b.0 - a.0, b.1 - a.1);
                        let den = u.0 * e.1 - u.1 * e.0;
                        if den.abs() < 1e-15 {
                            continue;
                        }
                        let ap = (a.0 - p.0, a.1 - p.1);
                        let t = (ap.0 * e.1 - ap.1 * e.0) / den;
                        let sp = (ap.0 * u.1 - ap.1 * u.0) / den;
                        if (-1e-9..=1.0 + 1e-9).contains(&sp) && t.abs() <= 1.5 * w_max && best.is_none_or(|bt| t.abs() < bt.abs()) {
                            best = Some(t);
                        }
                    }
                    let t = best.ok_or(None)?;
                    pts.push((p.0 + u.0 * t, p.1 + u.1 * t));
                }
                pts
            } else {
                p0.clone()
            };
            let mut ring_pts: Vec<(f64, f64)> =
                wall.iter().zip(&miters).map(|(&q, &m)| (q.0 + m.0 * d, q.1 + m.1 * d)).collect();
            // points in the middle of a straight run (extra cut points of a split wall) stay on
            // the offset of that run, so a tiny edge next to a corner cannot fold over
            if let Some(along) = &along {
                for (j, &(a, b, t)) in along.iter().enumerate() {
                    if a != j {
                        let (pa, pb) = (ring_pts[a], ring_pts[b]);
                        ring_pts[j] = (pa.0 + (pb.0 - pa.0) * t, pa.1 + (pb.1 - pa.1) * t);
                    }
                }
            }
            // no edge may turn over
            let n = p0.len();
            for j in 0..n {
                let k = (j + 1) % n;
                let e0 = (p0[k].0 - p0[j].0, p0[k].1 - p0[j].1);
                let e1 = (ring_pts[k].0 - ring_pts[j].0, ring_pts[k].1 - ring_pts[j].1);
                if e0.0 * e1.0 + e0.1 * e1.1 <= 0.0 {
                    return Err(Some(g));
                }
            }
            rings.push(ring_pts.iter().map(|&(x, y)| out.add_vert(Vec3::new(x, y, z))).collect());
            final_pts = ring_pts;
        }
        built.push(Built { rings, slot, final_pts });
    }

    // The new cap outlines must stay simple, nested and apart.
    for (ci, b) in built.iter().enumerate() {
        let li = owner[ci];
        let g = loops[li].group;
        let clean = simplify_collinear_2d(&b.final_pts, 1e-12);
        if clean.len() < 3 || poly_has_self_intersection_2d(&clean) || (poly_area_2d(&clean) > 0.0) != loops[li].outer {
            return Err(Some(g));
        }
        if loops[li].outer {
            continue;
        }
        let Some(oc) = (0..built.len()).find(|&o| loops[owner[o]].outer && loops[owner[o]].group == g) else {
            return Err(None);
        };
        if !loops_disjoint_and_contained(&built[oc].final_pts, &b.final_pts) {
            return Err(Some(g));
        }
        for (cj, other) in built.iter().enumerate() {
            if cj != ci && !loops[owner[cj]].outer && loops[owner[cj]].group == g {
                let (a, bb) = (&b.final_pts, &other.final_pts);
                for i in 0..a.len() {
                    for j in 0..bb.len() {
                        if segs_properly_intersect(a[i], a[(i + 1) % a.len()], bb[j], bb[(j + 1) % bb.len()]) {
                            return Err(Some(g));
                        }
                    }
                }
                if point_in_poly_2d(a[0], bb) {
                    return Err(Some(g));
                }
            }
        }
    }

    // Faces: rounded strips per loop, then one cap per group.
    out.faces = kept;
    let kept_mat = |out: &PolyMesh, a: usize, b: usize| -> u16 {
        dir.get(&(b, a)).map_or(0, |&ki| out.faces[ki].mat_id)
    };
    let cap_face = (0..mesh.faces.len()).find(|&fi| is_cap[fi]).ok_or(None)?;
    let cap_mat = mesh.faces[cap_face].mat_id;
    let cap_tags: Vec<Tag> = {
        let mut t: Vec<Tag> = mesh.faces[cap_face].tags.iter().filter(|t| &***t != "top" && &***t != "bottom").cloned().collect();
        t.push(Tag::from(cap_tag));
        t
    };
    for b in &built {
        let (n0, n1) = (b.rings[0].len(), b.rings[1].len());
        let clustered = n0 != n1;
        // the cut-loop edge each upper slot starts at (for its material)
        let mut slot_edge = vec![0usize; n1];
        for j in (0..n0).rev() {
            slot_edge[b.slot[j]] = j;
        }
        for r in 0..b.rings.len() - 1 {
            let (lo, hi) = (&b.rings[r], &b.rings[r + 1]);
            let vertical_band = r == 0 && b.rings.len() > 2 && {
                let (pa, pb) = (out.verts[lo[slot_edge[0]]], out.verts[hi[0]]);
                (pa.x - pb.x).hypot(pa.y - pb.y) <= eps_c
            };
            let tag = if vertical_band { "side" } else { "bevel" };
            let n = lo.len();
            for j in 0..n {
                let k = (j + 1) % n;
                // lower and upper slots of this edge
                let (lj, lk, uj, uk) = if r == 0 { (lo[j], lo[k], hi[b.slot[j]], hi[b.slot[k]]) } else { (lo[j], lo[k], hi[j], hi[k]) };
                let e0 = if r == 0 { j } else { slot_edge[j] };
                let mat = kept_mat(&out, b.rings[0][e0], b.rings[0][(e0 + 1) % n0]);
                let quads: SmallVec<[SmallVec<[usize; 4]>; 2]> = if uj == uk {
                    smallvec![smallvec![lj, lk, uj]]
                } else if sloped || (clustered && r == 0) {
                    smallvec![smallvec![lj, lk, uk], smallvec![lj, uk, uj]]
                } else {
                    smallvec![smallvec![lj, lk, uk, uj]]
                };
                for q in quads {
                    let fi = out.add_face(q, op_id, Some(tag));
                    out.faces[fi].mat_id = mat;
                }
            }
        }
    }
    for (oc, b) in built.iter().enumerate() {
        if !loops[owner[oc]].outer {
            continue;
        }
        let g = loops[owner[oc]].group;
        let top_idx = b.rings.last().ok_or(None)?;
        let holes: Vec<crate::curves::HoleLoop2d> = built
            .iter()
            .enumerate()
            .filter(|&(ci, _)| !loops[owner[ci]].outer && loops[owner[ci]].group == g)
            .map(|(_, h)| (h.final_pts.clone(), h.rings.last().cloned().unwrap_or_default()))
            .collect();
        let tris: Vec<SmallVec<[usize; 4]>> = if holes.is_empty() {
            vec![top_idx.iter().copied().collect()]
        } else {
            // a thin rim between one outline and one hole: zip the two rings; otherwise (or if
            // zipping folds) ear-clip. Either way the triangles must tile the cap exactly.
            let pos_of = |i: usize| -> (f64, f64) { (out.verts[i].x, out.verts[i].y) };
            let cap_area = poly_area_2d(&b.final_pts) + holes.iter().map(|h| poly_area_2d(&h.0)).sum::<f64>();
            let tiles = |t: &[[usize; 3]]| -> bool {
                let mut sum = 0.0;
                for &[a, b, c] in t {
                    let ar = poly_area_2d(&[pos_of(a), pos_of(b), pos_of(c)]);
                    if ar <= 0.0 {
                        return false;
                    }
                    sum += ar;
                }
                !t.is_empty() && (sum - cap_area).abs() <= 1e-6 * cap_area.abs().max(1e-12)
            };
            let zipped = (holes.len() == 1).then(|| zip_annulus(&b.final_pts, top_idx, &holes[0].0, &holes[0].1)).flatten();
            let t = match zipped.filter(|t| tiles(t)) {
                Some(t) => t,
                None => {
                    let t = triangulate_polygon_with_holes_2d(&b.final_pts, top_idx, &holes);
                    if !tiles(&t) {
                        return Err(Some(g));
                    }
                    t
                }
            };
            t.into_iter().map(|[a, b, c]| smallvec![a, b, c]).collect()
        };
        for t in tris {
            let fi = out.add_face_with_tags(t, op_id, None, &cap_tags);
            out.faces[fi].mat_id = cap_mat;
        }
    }
    out.compact_unused_verts();
    let inv = MeshInvariants::compute(&out);
    if !inv.is_valid_solid() || out.signed_volume() <= 0.0 {
        return Err(None);
    }
    Ok(out)
}

/// Sector-based general polyhedral chamfer for arbitrary selected edges.
///
/// Around each vertex touched by `>= 2` selected edges, the cyclic fan of incident faces is
/// partitioned into contiguous sectors separated by selected edges. Faces sharing an *unselected*
/// edge stay welded on the same offset vertex (so triangulated flat caps never crack or self-intersect),
/// while each selected edge receives a clean bevel strip and `>= 3`-selected-edge corners receive
/// a topologically ordered corner polygon.
fn bevel_general_polyhedron(
    mesh: &PolyMesh,
    selected_edges: &[(usize, usize)],
    width: f64,
    op_id: u32,
) -> Result<(PolyMesh, Option<f64>), String> {
    let sel_set: HashSet<(usize, usize)> = selected_edges.iter().copied().collect();
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;

    let mut affected_verts: HashSet<usize> = HashSet::new();
    for &(u, v) in &sel_set {
        affected_verts.insert(u);
        affected_verts.insert(v);
    }

    let face_normals: Vec<Vec3> = (0..mesh.faces.len())
        .map(|fi| mesh.face_normal(fi))
        .collect();

    // Build per-vertex incident face records: (fi, prev_v, next_v)
    let mut v_inc: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); mesh.verts.len()];
    for (fi, f) in mesh.faces.iter().enumerate() {
        let n = f.verts.len();
        for i in 0..n {
            let v = f.verts[i];
            let prev = f.verts[(i + n - 1) % n];
            let next = f.verts[(i + 1) % n];
            v_inc[v].push((fi, prev, next));
        }
    }

    // Track output vertex list for every (fi, orig_v) (1 vertex normally; 2 vertices on cap faces
    // meeting an isolated beveled edge endpoint), plus tentative displacement from orig_v
    // so we can perform a global triangle-flip safety clamp before finalizing coordinates.
    let mut face_corner_map: HashMap<(usize, usize), SmallVec<[usize; 2]>> = HashMap::new();
    let mut out_orig_pos: Vec<Vec3> = Vec::new();
    let mut out_disp: Vec<Vec3> = Vec::new();
    let mut corner_polys: Vec<SmallVec<[usize; 4]>> = Vec::new();
    let mut min_clamped_w: Option<f64> = None;

    let mut add_out_vert = |orig: Vec3, disp: Vec3| -> usize {
        let idx = out.add_vert(orig + disp);
        out_orig_pos.push(orig);
        out_disp.push(disp);
        idx
    };

    for (vi, (&p, inc)) in mesh.verts.iter().zip(&v_inc).enumerate() {
        if !affected_verts.contains(&vi) {
            let nvi = add_out_vert(p, Vec3::ZERO);
            for &(fi, _, _) in inc {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        if inc.is_empty() {
            continue;
        }

        // Walk the cyclic face fan around `vi` using half-edge pairing (next_v of F_k == prev_v of F_{k+1}).
        let mut by_prev: HashMap<usize, (usize, usize)> = HashMap::with_capacity(inc.len());
        let mut fan_valid = true;
        for &(fi, prev_v, next_v) in inc {
            if by_prev.insert(prev_v, (fi, next_v)).is_some() {
                fan_valid = false;
                break;
            }
        }

        let mut fan: Vec<(usize, usize, usize)> = Vec::with_capacity(inc.len()); // (fi, prev_v, next_v)
        if fan_valid {
            // Incident faces were inserted in face index order.
            let (start_fi, start_prev, start_next) = inc[0];
            let mut cur_fi = start_fi;
            let mut cur_prev = start_prev;
            let mut cur_next = start_next;
            for _ in 0..inc.len() {
                fan.push((cur_fi, cur_prev, cur_next));
                if let Some(&(nfi, nnext)) = by_prev.get(&cur_next) {
                    cur_prev = cur_next;
                    cur_fi = nfi;
                    cur_next = nnext;
                } else {
                    fan_valid = false;
                    break;
                }
            }
            if cur_fi != start_fi || fan.len() != inc.len() {
                fan_valid = false;
            }
        }

        if !fan_valid {
            let nvi = add_out_vert(p, Vec3::ZERO);
            for &(fi, _, _) in inc {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        let d = fan.len();
        let sel_pos: Vec<usize> = (0..d)
            .filter(|&k| sel_set.contains(&edge_key(vi, fan[k].2)))
            .collect();

        if sel_pos.is_empty() {
            let nvi = add_out_vert(p, Vec3::ZERO);
            for &(fi, _, _) in &fan {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        if sel_pos.len() == 1 {
            // Isolated selected edge endpoint (e.g. vertical edges on a boolean union where the
            // cap edges are not selected): split the corner along the two flanking non-selected
            // edges so the bevel strip ends cleanly in-plane on the cap face(s).
            let s = sel_pos[0];
            let rec_left = fan[s];
            let rec_right = fan[(s + 1) % d];
            let w_sel = rec_left.2;
            let w_left = rec_left.1;
            let w_right = rec_right.2;
            let v_sel = mesh.verts[w_sel] - p;
            let v_left = mesh.verts[w_left] - p;
            let v_right = mesh.verts[w_right] - p;
            let l_sel = v_sel.len();
            let l_left = v_left.len();
            let l_right = v_right.len();
            let u_sel = if l_sel > 1e-12 { v_sel / l_sel } else { Vec3::ZERO };
            let u_left = if l_left > 1e-12 { v_left / l_left } else { Vec3::ZERO };
            let u_right = if l_right > 1e-12 { v_right / l_right } else { Vec3::ZERO };
            let sin_left = u_left.cross(u_sel).len();
            let sin_right = u_right.cross(u_sel).len();
            let collinear_cap = d >= 4 && u_left.cross(u_right).len() <= 1e-3;
            if l_left <= 1e-12
                || l_right <= 1e-12
                || sin_left <= 1e-3
                || sin_right <= 1e-3
                || collinear_cap
            {
                // Degenerate or straight T-junction endpoint: keep welded so the bevel tapers.
                let nvi = add_out_vert(p, Vec3::ZERO);
                for &(fi, _, _) in &fan {
                    face_corner_map.insert((fi, vi), smallvec![nvi]);
                }
                continue;
            }
            let frac_left = if affected_verts.contains(&w_left) { 0.45 } else { 0.85 };
            let frac_right = if affected_verts.contains(&w_right) { 0.45 } else { 0.85 };
            let t_left = (width / sin_left.max(0.35)).min(frac_left * l_left);
            let t_right = (width / sin_right.max(0.35)).min(frac_right * l_right);
            if t_left * sin_left < width - 1e-9 {
                let eff = t_left * sin_left;
                min_clamped_w = Some(min_clamped_w.map_or(eff, |cur| cur.min(eff)));
            }
            if t_right * sin_right < width - 1e-9 {
                let eff = t_right * sin_right;
                min_clamped_w = Some(min_clamped_w.map_or(eff, |cur| cur.min(eff)));
            }
            let vl = add_out_vert(p, u_left * t_left);
            let vr = add_out_vert(p, u_right * t_right);
            face_corner_map.insert((rec_left.0, vi), smallvec![vl]);
            face_corner_map.insert((rec_right.0, vi), smallvec![vr]);
            if d == 3 {
                let f_cap = fan[(s + 2) % 3].0;
                face_corner_map.insert((f_cap, vi), smallvec![vr, vl]);
            } else {
                let vm = add_out_vert(p, Vec3::ZERO);
                let start_cap = (s + 2) % d;
                let end_cap = (s + d - 1) % d;
                face_corner_map.insert((fan[start_cap].0, vi), smallvec![vr, vm]);
                face_corner_map.insert((fan[end_cap].0, vi), smallvec![vm, vl]);
                let mut k = (start_cap + 1) % d;
                while k != end_cap {
                    face_corner_map.insert((fan[k].0, vi), smallvec![vm]);
                    k = (k + 1) % d;
                }
                corner_polys.push(smallvec![vl, vm, vr]);
            }
            continue;
        }

        let m = sel_pos.len();
        let mut sector_verts: Vec<usize> = Vec::with_capacity(m);
        for s in 0..m {
            let start_k = (sel_pos[s] + 1) % d;
            let end_k = sel_pos[(s + 1) % m];
            let mut sec_indices: Vec<usize> = Vec::new();
            let mut k = start_k;
            loop {
                sec_indices.push(k);
                if k == end_k {
                    break;
                }
                k = (k + 1) % d;
            }

            let first_rec = fan[start_k];
            let last_rec = fan[end_k];
            let w_in = first_rec.1; // selected spoke entering first face
            let w_out = last_rec.2; // selected spoke leaving last face
            let v_in = mesh.verts[w_in] - p;
            let v_out = mesh.verts[w_out] - p;
            let l_in = v_in.len().max(1e-12);
            let l_out = v_out.len().max(1e-12);
            let u_in = v_in / l_in;
            let u_out = v_out / l_out;

            let n_first = face_normals[first_rec.0];
            let n_last = face_normals[last_rec.0];
            let all_coplanar = sec_indices
                .iter()
                .all(|&idx| face_normals[fan[idx].0].dot(n_first) > 0.995);

            let dir_scale = if all_coplanar {
                let mut n_avg = Vec3::ZERO;
                for &idx in &sec_indices {
                    n_avg += face_normals[fan[idx].0];
                }
                let n_s = if n_avg.len_sq() > 1e-12 {
                    n_avg.normalized()
                } else {
                    n_first
                };
                let m_in = u_in.cross(n_s).normalized();
                let m_out = n_s.cross(u_out).normalized();
                let denom = 1.0 + m_in.dot(m_out);
                if denom > 0.15 {
                    let miter = (m_in + m_out) / denom;
                    let ml = miter.len();
                    if ml > 2.5 {
                        miter * (2.5 / ml)
                    } else {
                        miter
                    }
                } else {
                    let avg = m_in + m_out;
                    if avg.len_sq() > 1e-12 {
                        avg.normalized()
                    } else {
                        (u_in + u_out).normalized()
                    }
                }
            } else {
                // Non-coplanar sector (e.g. cylinder/box side wall): slide along plane-plane crease line
                let m_in = u_in.cross(n_first).normalized();
                let m_out = n_last.cross(u_out).normalized();
                let m_avg = m_in + m_out;
                let mut crease = n_first.cross(n_last);
                if crease.len_sq() > 1e-10 {
                    crease = crease.normalized();
                    if crease.dot(m_avg) < 0.0 {
                        crease = -crease;
                    }
                    let sin_in = crease.cross(u_in).len();
                    let sin_out = crease.cross(u_out).len();
                    let avg_sin = (0.5 * (sin_in + sin_out)).max(0.4);
                    let scale = (1.0 / avg_sin).min(2.5);
                    crease * scale
                } else if m_avg.len_sq() > 1e-12 {
                    m_avg.normalized()
                } else {
                    Vec3::ZERO
                }
            };

            // Clamp effective width so displacement never crosses adjacent edges in this sector
            let mut max_w = width;
            // Bounding selected edges (only when moving toward them, e.g. 3-edge corners)
            let p_in = dir_scale.dot(u_in);
            if p_in > 1e-6 {
                max_w = max_w.min(0.45 * l_in / p_in);
            }
            let p_out = dir_scale.dot(u_out);
            if p_out > 1e-6 {
                max_w = max_w.min(0.45 * l_out / p_out);
            }
            // Interior unselected spoke edges of the sector
            for &idx in &sec_indices[..sec_indices.len().saturating_sub(1)] {
                let wk = fan[idx].2;
                let vk = mesh.verts[wk] - p;
                let lk = vk.len();
                if lk > 1e-12 {
                    let uk = vk / lk;
                    let pk = dir_scale.dot(uk);
                    if pk > 1e-6 {
                        let frac = if affected_verts.contains(&wk) { 0.45 } else { 0.85 };
                        max_w = max_w.min(frac * lk / pk);
                    }
                }
            }
            if max_w < width - 1e-9 {
                min_clamped_w = Some(min_clamped_w.map_or(max_w, |cur| cur.min(max_w)));
            }

            let nvi = add_out_vert(p, dir_scale * max_w);
            sector_verts.push(nvi);
            for &idx in &sec_indices {
                face_corner_map.insert((fan[idx].0, vi), smallvec![nvi]);
            }
        }

        if m >= 3 {
            // Reverse fan sector order so every corner polygon edge opposes its incident bevel quad.
            let poly: SmallVec<[usize; 4]> = sector_verts.into_iter().rev().collect();
            corner_polys.push(poly);
        }
    }

    // Global face-orientation safety guard: ensure no original mesh triangle flips or collapses
    // (e.g. a narrow boolean triangulation sliver on a flat cap next to a hole).
    let mut global_scale = 1.0f64;
    for (fi, &n_orig) in face_normals.iter().enumerate() {
        if n_orig.len_sq() < 1e-12 {
            continue;
        }
        // Check each triangulated sub-triangle of the face using every mapped corner variant.
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            let Some(mas) = face_corner_map.get(&(fi, ia)) else {
                continue;
            };
            let Some(mbs) = face_corner_map.get(&(fi, ib)) else {
                continue;
            };
            let Some(mcs) = face_corner_map.get(&(fi, ic)) else {
                continue;
            };
            let orig_2a = (mesh.verts[ib] - mesh.verts[ia])
                .cross(mesh.verts[ic] - mesh.verts[ia])
                .dot(n_orig);
            if orig_2a <= 1e-12 {
                continue;
            }
            let min_2a = 0.05 * orig_2a;
            for &ma in mas {
                for &mb in mbs {
                    for &mc in mcs {
                        if out_disp[ma].len_sq() < 1e-24
                            && out_disp[mb].len_sq() < 1e-24
                            && out_disp[mc].len_sq() < 1e-24
                        {
                            continue;
                        }
                        let eval_2a = |t: f64| -> f64 {
                            let pa = out_orig_pos[ma] + out_disp[ma] * t;
                            let pb = out_orig_pos[mb] + out_disp[mb] * t;
                            let pc = out_orig_pos[mc] + out_disp[mc] * t;
                            (pb - pa).cross(pc - pa).dot(n_orig)
                        };
                        if eval_2a(global_scale) < min_2a {
                            let mut lo = 0.0f64;
                            let mut hi = global_scale;
                            for _ in 0..16 {
                                let mid = 0.5 * (lo + hi);
                                if eval_2a(mid) >= min_2a {
                                    lo = mid;
                                } else {
                                    hi = mid;
                                }
                            }
                            global_scale = lo;
                        }
                    }
                }
            }
        }
    }

    if global_scale < 1.0 - 1e-6 {
        let clamped = width * global_scale;
        min_clamped_w = Some(min_clamped_w.map_or(clamped, |cur| cur.min(clamped)));
        for vi in 0..out.verts.len() {
            out.verts[vi] = out_orig_pos[vi] + out_disp[vi] * global_scale;
        }
    }

    // 1. Emit original faces with their sector-mapped vertices
    for (fi, f) in mesh.faces.iter().enumerate() {
        let mut new_fv: SmallVec<[usize; 4]> = SmallVec::with_capacity(f.verts.len());
        for &v in &f.verts {
            if let Some(nvs) = face_corner_map.get(&(fi, v)) {
                for &nvi in nvs {
                    if new_fv.last().copied() != Some(nvi) {
                        new_fv.push(nvi);
                    }
                }
            }
        }
        if new_fv.len() > 1 && new_fv.first() == new_fv.last() {
            new_fv.pop();
        }
        if new_fv.len() >= 3 {
            let out_fi = out.add_face_with_tags(new_fv, op_id, Some(f.lineage), &f.tags);
            out.faces[out_fi].mat_id = f.mat_id;
            out.faces[out_fi].surface = f.surface;
        }
    }

    // 2. Emit bevel strips ONLY across selected edges (deterministic sorted order)
    let adj = mesh.build_adjacency();
    let mut sorted_sel: Vec<(usize, usize)> = sel_set.iter().copied().collect();
    sorted_sel.sort_unstable();
    let mut strips_emitted = 0usize;
    for (u, v) in sorted_sel {
        let Some(inc_faces) = adj.edge_faces.get(&(u, v)) else {
            continue;
        };
        if inc_faces.len() != 2 {
            continue;
        }
        let f0 = inc_faces[0];
        let f1 = inc_faces[1];
        let fv0 = &mesh.faces[f0].verts;
        let mut forward = false;
        for i in 0..fv0.len() {
            if fv0[i] == u && fv0[(i + 1) % fv0.len()] == v {
                forward = true;
                break;
            }
        }
        let (a, b) = if forward { (u, v) } else { (v, u) };
        // `f0` traverses `a -> b`: its corner at `a` leaves along `(a, b)` (last mapped vert),
        // and its corner at `b` enters along `(a, b)` (first mapped vert). Opposite for `f1`.
        let a0 = face_corner_map.get(&(f0, a)).and_then(|v| v.last().copied());
        let b0 = face_corner_map.get(&(f0, b)).and_then(|v| v.first().copied());
        let b1 = face_corner_map.get(&(f1, b)).and_then(|v| v.last().copied());
        let a1 = face_corner_map.get(&(f1, a)).and_then(|v| v.first().copied());
        if let (Some(a0), Some(b0), Some(b1), Some(a1)) = (a0, b0, b1, a1) {
            let mut quad: SmallVec<[usize; 4]> = SmallVec::new();
            for x in [a0, a1, b1, b0] {
                if quad.last().copied() != Some(x) {
                    quad.push(x);
                }
            }
            if quad.len() > 1 && quad.first() == quad.last() {
                quad.pop();
            }
            if quad.len() >= 3 {
                out.add_face(quad, op_id, Some("bevel"));
                strips_emitted += 1;
            }
        }
    }

    if strips_emitted == 0 {
        return Err("bevel: selected edges could not be beveled at this width (0 bevel strips emitted)".into());
    }

    // 3. Emit vertex corner polygons at >= 3-selected-edge junctions
    for poly in corner_polys {
        if poly.len() >= 3 {
            out.add_face(poly, op_id, Some("bevel_corner"));
        }
    }

    let weld_eps = (mesh.aabb().size().len() * 1e-8).clamp(1e-12, 1e-7);
    out.weld_and_clean(weld_eps);
    out.ensure_outward_winding();

    // Tag newly created planar chamfer & corner faces with exact `AnalyticSurface::Plane` so
    // general polyhedron chamfers (e.g. `box | bevel("all", w)`) lift cleanly to analytic STEP.
    let planarity_tol = (out.aabb().size().len() * 1e-5).max(1e-7);
    for fi in 0..out.faces.len() {
        if out.faces[fi].surface.is_some() || out.faces[fi].verts.len() < 3 {
            continue;
        }
        let fnrm = out.face_normal(fi);
        if fnrm.len_sq() < 0.5 {
            continue;
        }
        let p0 = out.verts[out.faces[fi].verts[0]];
        let is_planar = out.faces[fi]
            .verts
            .iter()
            .all(|&vi| (out.verts[vi] - p0).dot(fnrm).abs() <= planarity_tol);
        if is_planar {
            let sid = out.add_surface(AnalyticSurface::plane(p0, fnrm));
            out.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }
    Ok((out, min_clamped_w))
}

/// Exact Catmull-Clark subdivision (`levels` iterations) on closed manifold polyhedral meshes.
pub fn subsurf_catmull_clark(mesh: &PolyMesh, levels: usize, op_id: u32) -> PolyMesh {
    subsurf_catmull_clark_creased(mesh, levels, None, op_id)
}

/// Crease-aware Catmull-Clark subdivision: when `crease_deg` is `Some(deg)` (e.g. `Some(55.0)`),
/// edges with dihedral angle >= `deg` act as sharp Hoppe/DeRose semi-sharp creases (preventing
/// rim/dimension shrinkage on bowls, housings, and mechanical solids).
pub fn subsurf_catmull_clark_creased(
    mesh: &PolyMesh,
    levels: usize,
    crease_deg: Option<f64>,
    op_id: u32,
) -> PolyMesh {
    let cos_thresh = crease_deg.map(|d| d.to_radians().cos());
    let mut curr = mesh.clone();
    for _ in 0..levels.min(4) {
        curr = catmull_clark_step(&curr, cos_thresh, op_id);
    }
    curr
}

/// Zero-HashMap, sort-based Catmull-Clark subdivision step (with optional sharp-crease preservation).
fn catmull_clark_step(mesh: &PolyMesh, crease_cos: Option<f64>, op_id: u32) -> PolyMesh {
    let n_verts = mesh.verts.len();
    let n_faces = mesh.faces.len();

    let face_normals: Vec<Vec3> = if crease_cos.is_some() {
        (0..n_faces).map(|fi| mesh.face_normal(fi)).collect()
    } else {
        Vec::new()
    };

    // 1. Face points & vertex-face accumulation in a single pass
    let mut face_pts: Vec<Vec3> = Vec::with_capacity(n_faces);
    let mut v_face_sum = vec![Vec3::ZERO; n_verts];
    let mut v_face_cnt = vec![0u32; n_verts];
    let mut corner_offsets: Vec<usize> = Vec::with_capacity(n_faces + 1);
    corner_offsets.push(0);
    for f in &mesh.faces {
        corner_offsets.push(corner_offsets.last().copied().unwrap_or(0) + f.verts.len());
    }
    let total_corners = *corner_offsets.last().unwrap_or(&0);
    let mut half_edges: Vec<(u64, u32, u32)> = Vec::with_capacity(total_corners);

    for (fi, f) in mesh.faces.iter().enumerate() {
        let k = f.verts.len();
        let base = corner_offsets[fi];
        let mut sum = Vec3::ZERO;
        for &vi in &f.verts {
            sum += mesh.verts[vi];
        }
        let fp = if k > 0 { sum / (k as f64) } else { Vec3::ZERO };
        face_pts.push(fp);
        for i in 0..k {
            let vi = f.verts[i];
            let vj = f.verts[(i + 1) % k];
            v_face_sum[vi] += fp;
            v_face_cnt[vi] += 1;
            if vi != vj {
                let (u, v) = if vi < vj { (vi, vj) } else { (vj, vi) };
                half_edges.push((
                    ((u as u64) << 32) | (v as u64),
                    fi as u32,
                    (base + i) as u32,
                ));
            }
        }
    }

    // 2. Sort half-edges to find unique edges, edge points, and O(1) corner->edge table (zero HashMaps/binary searches!)
    half_edges.sort_unstable_by_key(|&(k, _, _)| k);

    let mut v_edge_sum = vec![Vec3::ZERO; n_verts];
    let mut v_edge_cnt = vec![0u32; n_verts];
    let mut v_bnd_sum = vec![Vec3::ZERO; n_verts];
    let mut v_bnd_cnt = vec![0u32; n_verts];

    let mut corner_edge: Vec<u32> = vec![u32::MAX; total_corners];
    let mut edge_pts: Vec<Vec3> = Vec::with_capacity(half_edges.len() / 2 + 1);

    let mut i = 0;
    let m = half_edges.len();
    while i < m {
        let key = half_edges[i].0;
        let u = (key >> 32) as usize;
        let v = (key & 0xFFFF_FFFF) as usize;
        let mut j = i + 1;
        while j < m && half_edges[j].0 == key {
            j += 1;
        }
        let run = j - i;
        let mid = (mesh.verts[u] + mesh.verts[v]) * 0.5;
        let is_sharp_crease = if run == 2 {
            if let Some(ct) = crease_cos {
                let f0 = half_edges[i].1 as usize;
                let f1 = half_edges[i + 1].1 as usize;
                face_normals[f0].dot(face_normals[f1]) < ct
            } else {
                false
            }
        } else {
            true
        };
        let ep = if run == 2 && !is_sharp_crease {
            (mesh.verts[u] + mesh.verts[v] + face_pts[half_edges[i].1 as usize] + face_pts[half_edges[i + 1].1 as usize]) * 0.25
        } else {
            mid
        };
        let edge_id = edge_pts.len() as u32;
        edge_pts.push(ep);
        for item in &half_edges[i..j] {
            corner_edge[item.2 as usize] = edge_id;
        }

        v_edge_sum[u] += mid;
        v_edge_cnt[u] += 1;
        v_edge_sum[v] += mid;
        v_edge_cnt[v] += 1;
        if run == 1 || is_sharp_crease {
            v_bnd_sum[u] += mid;
            v_bnd_cnt[u] += 1;
            v_bnd_sum[v] += mid;
            v_bnd_cnt[v] += 1;
        }
        i = j;
    }

    let n_edges = edge_pts.len();
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.verts.reserve(n_verts + n_faces + n_edges);
    out.faces.reserve(n_faces * 4);

    // 3. Updated original vertices at indices 0..n_verts (DeRose crease/corner rules!)
    for vi in 0..n_verts {
        let p = mesh.verts[vi];
        let np = if v_bnd_cnt[vi] >= 3 {
            // Sharp corner (3+ crease edges meet): pin exact vertex position!
            p
        } else if v_bnd_cnt[vi] == 2 {
            // Smooth crease curve: (6*P + v_prev + v_next)/8 = 0.5*P + 0.25*(mid0 + mid1)
            v_bnd_sum[vi] * 0.25 + p * 0.5
        } else if v_bnd_cnt[vi] == 1 {
            (v_bnd_sum[vi] + p) * 0.5
        } else if v_face_cnt[vi] > 0 && v_edge_cnt[vi] == v_face_cnt[vi] {
            let n = v_face_cnt[vi] as f64;
            let inv_n = 1.0 / n;
            let inv_n2 = inv_n * inv_n;
            (v_face_sum[vi] + v_edge_sum[vi] * 2.0) * inv_n2 + p * ((n - 3.0) * inv_n)
        } else {
            p
        };
        out.verts.push(np);
    }

    // 4. Face points at n_verts..n_verts+n_faces
    let face_pt_base = out.verts.len();
    out.verts.extend_from_slice(&face_pts);

    // 5. Edge points at edge_pt_base..edge_pt_base+n_edges (already sorted by edge_key!)
    let edge_pt_base = out.verts.len();
    out.verts.extend_from_slice(&edge_pts);

    // 6. Emit one quad per face corner via O(1) direct `corner_edge` table lookup
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fp_idx = face_pt_base + fi;
        let base = corner_offsets[fi];
        let k = f.verts.len();
        for ci in 0..k {
            let v_curr = f.verts[ci];
            let idx_next = corner_edge[base + ci];
            let idx_prev = corner_edge[base + (ci + k - 1) % k];
            if idx_next == u32::MAX || idx_prev == u32::MAX {
                continue;
            }
            let e_next = edge_pt_base + idx_next as usize;
            let e_prev = edge_pt_base + idx_prev as usize;
            let mut nf = Face::new(smallvec![v_curr, e_next, fp_idx, e_prev], f.lineage, op_id);
            nf.tags = f.tags.clone();
            nf.mat_id = f.mat_id;
            out.faces.push(nf);
        }
    }
    out
}

/// Hollow a closed solid with wall thickness `t`, optionally opening the top face
/// (ideal for enclosures, cups, housings).
pub fn shell_solid(
    mesh: &PolyMesh,
    thickness: f64,
    open_top: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !thickness.is_finite() || thickness <= 1e-9 {
        return Err("shell thickness must be positive".into());
    }
    let bb = mesh.aabb();
    let sz = bb.size();
    let sx = (sz.x - 2.0 * thickness) / sz.x.max(1e-9);
    let sy = (sz.y - 2.0 * thickness) / sz.y.max(1e-9);
    if sx <= 0.01 || sy <= 0.01 {
        return Err("shell thickness exceeds part dimensions".into());
    }
    if open_top {
        if thickness >= sz.z * 0.99 {
            return Err("shell thickness exceeds part height".into());
        }
    } else {
        let sz_s = (sz.z - 2.0 * thickness) / sz.z.max(1e-9);
        if sz_s <= 0.01 {
            return Err("shell thickness exceeds part height".into());
        }
    }

    if let Some(ZPrismFootprint { z0, z1, outer, holes }) = extract_z_prism_footprint(mesh) {
        let inner_outer = offset_polygon_2d(&outer, thickness)
            .ok_or_else(|| "shell thickness exceeds wall or notch width".to_string())?;
        let mut inner_holes: Vec<Vec<(f64, f64)>> = Vec::with_capacity(holes.len());
        for hole in &holes {
            let ih = offset_polygon_2d(hole, thickness)
                .ok_or_else(|| "shell thickness exceeds hole offset clearance".to_string())?;
            if !loops_disjoint_and_contained(&inner_outer, &ih) {
                return Err("shell thickness exceeds wall clearance around hole".into());
            }
            for prev in &inner_holes {
                let overlap = prev.iter().any(|&p| point_in_poly_2d(p, &ih))
                    || ih.iter().any(|&p| point_in_poly_2d(p, prev))
                    || (0..prev.len()).any(|i| {
                        let a = prev[i];
                        let b = prev[(i + 1) % prev.len()];
                        (0..ih.len()).any(|j| segs_properly_intersect(a, b, ih[j], ih[(j + 1) % ih.len()]))
                    });
                if overlap {
                    return Err("shell thickness exceeds clearance between adjacent holes".into());
                }
            }
            inner_holes.push(ih);
        }
        let z_floor = z0 + thickness;
        let z_top_ext = if open_top {
            z1 + thickness.max(0.05 * sz.z.max(1e-6))
        } else {
            z1 - thickness
        };
        let mut cavity = if inner_holes.is_empty() {
            make_extrude_2d(&inner_outer, z_floor, z_top_ext, op_id)?
        } else {
            make_extrude_2d_with_known_holes(&inner_outer, &inner_holes, z_floor, z_top_ext, op_id)?
        };
        // Offset vertical analytic cylinders (outer curved walls, vertical corner fillets, and
        // through-hole bosses) inward by `thickness`. Snap polygon-mitered arc vertices onto the
        // exact analytic offset radius `R ± thickness` (eliminating `t * (sec(theta/2) - 1)` chord
        // miter drift) so shelled enclosures and cups export as 100% exact analytic B-Reps.
        let offset_cyls: Vec<(AnalyticSurface, bool, f64)> = collect_z_cylinder_surfaces(mesh)
            .into_iter()
            .filter_map(|(surf, ss)| {
                let r_orig = match surf {
                    AnalyticSurface::Cylinder { radius, .. } => radius,
                    _ => return None,
                };
                let d = if ss { -thickness } else { thickness };
                surf.offset(d).map(|off| (off, ss, r_orig))
            })
            .collect();
        if !offset_cyls.is_empty() {
            // Collect per-vertex incident vertical side-face normals on `cavity`.
            let nv = cavity.verts.len();
            let mut v_side_normals: Vec<SmallVec<[Vec3; 2]>> = vec![SmallVec::new(); nv];
            for fi in 0..cavity.faces.len() {
                let n = cavity.face_normal(fi);
                if n.len_sq() > 0.5 && n.z.abs() < 0.25 {
                    for &vi in &cavity.faces[fi].verts {
                        v_side_normals[vi].push(n);
                    }
                }
            }
            for (vi, side_normals) in v_side_normals.iter().enumerate() {
                if side_normals.is_empty() {
                    continue;
                }
                let p = cavity.verts[vi];
                for &(surf, ss, r_orig) in &offset_cyls {
                    let AnalyticSurface::Cylinder { origin, radius: r_off, .. } = surf else {
                        continue;
                    };
                    let dx = p.x - origin.x;
                    let dy = p.y - origin.y;
                    let r = dx.hypot(dy);
                    if r < 1e-9 {
                        continue;
                    }
                    // Polygon-edge mitering shifts inscribed arc vertices strictly inward (`r < r_off`
                    // for convex `ss=true`, `r > r_off` for concave `ss=false`). At a flat-wall
                    // tangent point (`r > r_off` for convex), project along the flat wall to the exact
                    // tangent point (`r == r_off`) instead of pulling it off the flat wall!
                    let max_miter = (0.12 * thickness).min(0.25 * r_orig).max(1e-4);
                    if (r - r_off).abs() > max_miter || (r - r_off).abs() < 1e-12 {
                        continue;
                    }
                    let radial = Vec3::new(dx / r, dy / r, 0.0);
                    let expected_n = if ss { radial } else { -radial };
                    let inward_sag = if ss { r < r_off } else { r > r_off };
                    if inward_sag && side_normals.iter().all(|&fnrm| fnrm.dot(expected_n) > 0.85) {
                        cavity.verts[vi].x = origin.x + radial.x * r_off;
                        cavity.verts[vi].y = origin.y + radial.y * r_off;
                        break;
                    } else if !inward_sag && side_normals.len() == 2 {
                        // Tangent transition between a flat wall (normal `n_flat` exact at distance
                        // `r_off` from `origin`) and the first fillet chord: snap strictly along
                        // the flat wall so the flat wall stays planar AND the fillet touches at `r_off`.
                        let mut snapped = false;
                        for &n_flat in side_normals {
                            let d_flat = (p - origin).dot(n_flat);
                            if (d_flat.abs() - r_off).abs() < 1e-6 {
                                let sign = if d_flat >= 0.0 { 1.0 } else { -1.0 };
                                cavity.verts[vi].x = origin.x + n_flat.x * (sign * r_off);
                                cavity.verts[vi].y = origin.y + n_flat.y * (sign * r_off);
                                snapped = true;
                                break;
                            }
                        }
                        if snapped {
                            break;
                        }
                    }
                }
            }
            let cands: Vec<(AnalyticSurface, bool)> =
                offset_cyls.iter().map(|&(s, ss, _)| (s, ss)).collect();
            tag_matching_curved_surfaces(&mut cavity, &cands);
        }
        return boolean_op(mesh, &cavity, BoolOp::Difference, Some("cavity"), op_id);
    }

    crate::deform::solidify_mesh(mesh, thickness, -1.0, open_top, op_id)
}

/// Mirror a mesh across the X=0, Y=0, or Z=0 plane, optionally unioning with the original.
pub fn mirror_mesh(mesh: &PolyMesh, axis: char, union_with_orig: bool, op_id: u32) -> Result<PolyMesh, String> {
    let mut m = mesh.clone();
    match axis.to_ascii_lowercase() {
        'x' => m.scale(Vec3::new(-1.0, 1.0, 1.0)),
        'y' => m.scale(Vec3::new(1.0, -1.0, 1.0)),
        'z' => m.scale(Vec3::new(1.0, 1.0, -1.0)),
        _ => return Err(format!("invalid mirror axis '{axis}' (use x, y, z)")),
    }
    if union_with_orig {
        boolean_op(mesh, &m, BoolOp::Union, Some("mirror"), op_id)
    } else {
        Ok(m)
    }
}

/// Repeat a mesh linearly (defaulting to union for overlapping instances; pairwise-disjoint
/// instances use an O(1) AABB fast-path with zero CSG overhead).
/// Allows up to 256 total instances while bounding overlapping CSG unions at 64.
pub fn array_linear(
    mesh: &PolyMesh,
    count: usize,
    step: Vec3,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_linear_bounded(mesh, count, step, union_all, 0, op_id)
}

pub fn array_linear_bounded(
    mesh: &PolyMesh,
    count: usize,
    step: Vec3,
    union_all: bool,
    max_faces: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if count == 0 {
        return Err("array count must be >= 1".into());
    }
    const MAX_TOTAL: usize = 256;
    const MAX_CSG_UNIONS: usize = 64;
    if count > MAX_TOTAL {
        return Err(format!("array count {count} exceeds limit ({MAX_TOTAL})"));
    }
    let mut acc = mesh.clone();
    let mut inst_bbs: Vec<crate::math::Aabb> = Vec::with_capacity(count);
    inst_bbs.push(mesh.aabb());
    let mut csg_unions = 0usize;
    for i in 1..count {
        let mut inst = mesh.clone();
        inst.translate(step * (i as f64));
        let ibb = inst.aabb();
        if union_all && inst_bbs.iter().any(|b| b.overlaps(&ibb, 1e-5)) {
            csg_unions += 1;
            if csg_unions > MAX_CSG_UNIONS {
                return Err(format!(
                    "overlapping array CSG unions exceed limit ({MAX_CSG_UNIONS}); separate instances or reduce count"
                ));
            }
            acc = boolean_op(&acc, &inst, BoolOp::Union, None, op_id)?;
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "array union exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        } else {
            acc.append_mesh(&inst);
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "array exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        }
        inst_bbs.push(ibb);
    }
    Ok(acc)
}

/// Repeat a mesh radially around the specified axis (`'x'`, `'y'`, or `'z'`), optionally
/// offset radially by `radius` before rotating.
/// Pairwise-disjoint instances use an O(1) AABB fast-path with zero CSG overhead (up to 256
/// total instances; overlapping CSG unions bounded at 64).
pub fn array_radial_ex(
    mesh: &PolyMesh,
    count: usize,
    radius: f64,
    axis: char,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_radial_ex_bounded(mesh, count, radius, axis, union_all, 0, op_id)
}

pub fn array_radial_ex_bounded(
    mesh: &PolyMesh,
    count: usize,
    radius: f64,
    axis: char,
    union_all: bool,
    max_faces: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if count == 0 {
        return Err("radial array count must be >= 1".into());
    }
    if !radius.is_finite() {
        return Err("radial array radius must be finite".into());
    }
    let ax = axis.to_ascii_lowercase();
    if !matches!(ax, 'x'..='z') {
        return Err(format!("invalid radial array axis '{axis}' (use x, y, or z)"));
    }
    const MAX_TOTAL: usize = 256;
    const MAX_CSG_UNIONS: usize = 64;
    if count > MAX_TOTAL {
        return Err(format!("radial array count {count} exceeds limit ({MAX_TOTAL})"));
    }
    let mut base = mesh.clone();
    if radius.abs() > 1e-12 {
        let offset = match ax {
            'x' => Vec3::new(0.0, radius, 0.0),
            'y' => Vec3::new(radius, 0.0, 0.0),
            _ => Vec3::new(radius, 0.0, 0.0),
        };
        base.translate(offset);
    }
    let mut acc = base.clone();
    let mut inst_bbs: Vec<crate::math::Aabb> = Vec::with_capacity(count);
    inst_bbs.push(base.aabb());
    let mut csg_unions = 0usize;
    for i in 1..count {
        let mut inst = base.clone();
        let ang = 360.0 * (i as f64) / (count as f64);
        match ax {
            'x' => inst.rotate_deg(ang, 0.0, 0.0),
            'y' => inst.rotate_deg(0.0, ang, 0.0),
            _ => inst.rotate_deg(0.0, 0.0, ang),
        }
        let ibb = inst.aabb();
        if union_all && inst_bbs.iter().any(|b| b.overlaps(&ibb, 1e-5)) {
            csg_unions += 1;
            if csg_unions > MAX_CSG_UNIONS {
                return Err(format!(
                    "overlapping radial array CSG unions exceed limit ({MAX_CSG_UNIONS}); increase r or reduce count"
                ));
            }
            acc = boolean_op(&acc, &inst, BoolOp::Union, None, op_id)?;
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "radial array union exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        } else {
            acc.append_mesh(&inst);
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "radial array exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        }
        inst_bbs.push(ibb);
    }
    Ok(acc)
}

/// Repeat a mesh radially around the Z axis, optionally offset radially by `radius` along +X before rotating.
pub fn array_radial_with_radius(
    mesh: &PolyMesh,
    count: usize,
    radius: f64,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_radial_ex(mesh, count, radius, 'z', union_all, op_id)
}

/// Repeat a mesh radially around the Z axis (zero radial offset).
pub fn array_radial(
    mesh: &PolyMesh,
    count: usize,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_radial_ex(mesh, count, 0.0, 'z', union_all, op_id)
}

/// Topology-preserving Quadric Error Metric (QEM) mesh decimation with Edelsbrunner Link-Condition.
/// Reduces face count toward `target_ratio` (in `(0, 1]`, with a 5% floor) or `target_faces` while keeping
/// watertight manifold solids watertight (`NM=0`) and preventing normal flips. On inputs
/// cleared by the strict self-intersection check, only return a cleared simplification.
pub fn decimate_mesh(
    mesh: &PolyMesh,
    target_ratio: f64,
    target_faces: Option<usize>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let out = decimate_guarded(mesh, target_ratio, target_faces, op_id)?;
    // A valid edge link does not prevent independent shells from crossing.
    // Keep the original when a simplification cannot preserve shell separation.
    use crate::boolean::check_overlapping_components;
    if check_overlapping_components(&out) != OverlapCheck::Clear
        && check_overlapping_components(mesh) == OverlapCheck::Clear
    {
        return Ok(mesh.clone());
    }
    Ok(out)
}

fn decimate_guarded(
    mesh: &PolyMesh,
    target_ratio: f64,
    target_faces: Option<usize>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("decimate: empty mesh".into());
    }
    if !target_ratio.is_finite() || target_ratio <= 0.0 || target_ratio > 1.0 {
        return Err(format!(
            "decimate: ratio must be finite and in (0, 1] (got {target_ratio}); use faces= for an absolute target"
        ));
    }
    let ratio = target_ratio.max(0.05);
    let mut tris = decimation_triangles(mesh);
    let orig_tris = tris.len();
    let mut goal = target_faces
        .map(|tf| tf.max(4))
        .unwrap_or_else(|| ((orig_tris as f64) * ratio).round().max(4.0) as usize);
    if orig_tris <= goal {
        return Ok(mesh.clone());
    }

    let clean = check_self_intersections(mesh, SELF_INTERSECTION_BUDGET) == OverlapCheck::Clear;
    loop {
        let index = if clean {
            CollapseIndex::new(mesh.aabb(), &mesh.verts, tris.iter().map(|t| t.0))
        } else {
            None
        };
        let mut out = decimate_to_goal(mesh, tris, goal, op_id, index);
        if !clean {
            return Ok(out);
        }
        if check_self_intersections(&out, SELF_INTERSECTION_BUDGET) == OverlapCheck::Clear {
            out.add_certificates(true, false);
            return Ok(out);
        }
        // Compaction can change the validator's normalization, choice of frame or
        // candidate budget. In that rare case try a shorter prefix of safe collapses.
        let collapses = (orig_tris - out.faces.len()) / 2;
        if collapses <= 1 {
            let mut original = mesh.clone();
            original.add_certificates(true, false);
            return Ok(original);
        }
        goal = orig_tris - 2 * (collapses / 2);
        tris = decimation_triangles(mesh);
    }
}

type DecimationTri = ([usize; 3], u16, SmallVec<[Tag; 2]>);

fn decimation_triangles(mesh: &PolyMesh) -> Vec<DecimationTri> {
    let mut tris = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for tri in mesh.triangulate_face(fi) {
            if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
                tris.push((tri, f.mat_id, f.tags.clone()));
            }
        }
    }
    tris
}

fn preserves_incident_normal(t: [usize; 3], verts: &[Vec3], u: usize, v: usize, p: Vec3) -> bool {
    if t.contains(&u) && t.contains(&v) {
        return true; // This triangle disappears.
    }
    let [a, b, c] = t.map(|i| verts[i]);
    let old = (b - a).cross(c - a);
    let old_len = old.len();
    if old_len < 1e-12 {
        return true;
    }
    let [a, b, c] = t.map(|i| if i == u || i == v { p } else { verts[i] });
    let new = (b - a).cross(c - a);
    let new_len = new.len();
    new_len >= 1e-12 && old.dot(new) / (old_len * new_len) >= 0.25
}

fn decimate_to_goal(
    mesh: &PolyMesh,
    mut tris: Vec<DecimationTri>,
    goal: usize,
    op_id: u32,
    mut index: Option<CollapseIndex>,
) -> PolyMesh {
    use std::cmp::Ordering;
    use std::collections::{BinaryHeap, HashSet};

    let mut verts = mesh.verts.clone();
    let orig_tris = tris.len();
    // Per-vertex 4x4 symmetric Quadric Error Matrix stored as 10 upper-triangular floats
    #[derive(Clone, Copy, Default)]
    struct Quadric([f64; 10]);
    impl Quadric {
        #[inline]
        fn from_plane(a: f64, b: f64, c: f64, d: f64) -> Self {
            Self([
                a * a, a * b, a * c, a * d,
                b * b, b * c, b * d,
                c * c, c * d,
                d * d,
            ])
        }
        #[inline]
        fn add_assign(&mut self, o: &Quadric) {
            for i in 0..10 { self.0[i] += o.0[i]; }
        }
        #[inline]
        fn add(&self, o: &Quadric) -> Quadric {
            let mut r = Quadric::default();
            for i in 0..10 { r.0[i] = self.0[i] + o.0[i]; }
            r
        }
        #[inline]
        fn eval(&self, p: Vec3) -> f64 {
            let (x, y, z) = (p.x, p.y, p.z);
            let q = &self.0;
            (x * (q[0] * x + 2.0 * (q[1] * y + q[2] * z + q[3]))
                + y * (q[4] * y + 2.0 * (q[5] * z + q[6]))
                + z * (q[7] * z + 2.0 * q[8])
                + q[9])
            .max(0.0)
        }
    }

    let mut quadrics = vec![Quadric::default(); verts.len()];
    let mut v_tris: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    let mut alive_tri = vec![true; tris.len()];
    let mut alive_vert = vec![true; verts.len()];

    for (ti, (t, _, _)) in tris.iter().enumerate() {
        let p0 = verts[t[0]];
        let p1 = verts[t[1]];
        let p2 = verts[t[2]];
        let cr = (p1 - p0).cross(p2 - p0);
        let area2 = cr.len();
        if area2 > 1e-12 {
            let scale = (area2 * 0.5).sqrt().max(1e-4) / area2;
            let nw = cr * scale;
            let dw = -nw.dot(p0);
            let pq = Quadric::from_plane(nw.x, nw.y, nw.z, dw);
            for &vi in t {
                quadrics[vi].add_assign(&pq);
            }
        }
        for &vi in t {
            v_tris[vi].push(ti);
        }
    }

    #[derive(Clone, Copy)]
    struct EdgeItem {
        cost: f64,
        u: usize,
        v: usize,
        ver_u: u32,
        ver_v: u32,
        best_pt: Vec3,
    }
    impl PartialEq for EdgeItem {
        fn eq(&self, other: &Self) -> bool {
            self.cost.total_cmp(&other.cost) == Ordering::Equal
                && self.u == other.u
                && self.v == other.v
        }
    }
    impl Eq for EdgeItem {}
    impl PartialOrd for EdgeItem {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
    }
    impl Ord for EdgeItem {
        fn cmp(&self, other: &Self) -> Ordering {
            other.cost.total_cmp(&self.cost).then_with(|| self.u.cmp(&other.u)).then_with(|| self.v.cmp(&other.v))
        }
    }

    let qem_aabb_pad: f64 = 0.25;
    let qem_det_eps: f64 = 1e-8;
    let eval_edge = |u: usize, v: usize, verts: &[Vec3], quadrics: &[Quadric]| -> (f64, Vec3) {
        let q = quadrics[u].add(&quadrics[v]);
        let pu = verts[u];
        let pv = verts[v];
        let pm = (pu + pv) * 0.5;
        let mut best = (q.eval(pm), pm);
        let eu = q.eval(pu);
        if eu < best.0 { best = (eu, pu); }
        let ev = q.eval(pv);
        if ev < best.0 { best = (ev, pv); }

        // Exact Garland-Heckbert 3x3 symmetric QEM optimal point: A * x = -b
        let a00 = q.0[0]; let a01 = q.0[1]; let a02 = q.0[2]; let b0 = -q.0[3];
        let a11 = q.0[4]; let a12 = q.0[5]; let b1 = -q.0[6];
        let a22 = q.0[7]; let b2 = -q.0[8];
        let c00 = a11 * a22 - a12 * a12;
        let c01 = a02 * a12 - a01 * a22;
        let c02 = a01 * a12 - a02 * a11;
        let det = a00 * c00 + a01 * c01 + a02 * c02;
        if det.abs() > qem_det_eps {
            let inv_d = 1.0 / det;
            let c11 = a00 * a22 - a02 * a02;
            let c12 = a01 * a02 - a00 * a12;
            let c22 = a00 * a11 - a01 * a01;
            let opt = Vec3::new(
                (c00 * b0 + c01 * b1 + c02 * b2) * inv_d,
                (c01 * b0 + c11 * b1 + c12 * b2) * inv_d,
                (c02 * b0 + c12 * b1 + c22 * b2) * inv_d,
            );
            let elen = (pu - pv).len() * qem_aabb_pad;
            let mn = Vec3::new(pu.x.min(pv.x) - elen, pu.y.min(pv.y) - elen, pu.z.min(pv.z) - elen);
            let mx = Vec3::new(pu.x.max(pv.x) + elen, pu.y.max(pv.y) + elen, pu.z.max(pv.z) + elen);
            if opt.x.is_finite() && opt.y.is_finite() && opt.z.is_finite()
                && opt.x >= mn.x && opt.x <= mx.x
                && opt.y >= mn.y && opt.y <= mx.y
                && opt.z >= mn.z && opt.z <= mx.z
            {
                let eo = q.eval(opt);
                if eo < best.0 {
                    best = (eo, opt);
                }
            }
        }
        let len_pen = (pu - pv).len_sq() * 1e-10;
        (best.0 + len_pen, best.1)
    };

    let mut vert_ver = vec![0u32; verts.len()];
    let mut seen_edges: HashSet<(usize, usize)> = HashSet::with_capacity(tris.len() * 2);
    let mut heap: BinaryHeap<EdgeItem> = BinaryHeap::with_capacity(tris.len() * 2);

    for (t, _, _) in &tris {
        for &(a, b) in &[(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let e = if a < b { (a, b) } else { (b, a) };
            if seen_edges.insert(e) {
                let (cost, best_pt) = eval_edge(e.0, e.1, &verts, &quadrics);
                heap.push(EdgeItem { cost, u: e.0, v: e.1, ver_u: 0, ver_v: 0, best_pt });
            }
        }
    }

    let mut live_count = orig_tris;
    let mut nbrs_u: Vec<usize> = Vec::with_capacity(16);
    let mut nbrs_v: Vec<usize> = Vec::with_capacity(16);

    while live_count > goal {
        let Some(item) = heap.pop() else { break };
        let (u, v) = (item.u, item.v);
        if !alive_vert[u] || !alive_vert[v] || vert_ver[u] != item.ver_u || vert_ver[v] != item.ver_v {
            continue;
        }

        // Gather neighbors of u and v across live incident triangles
        nbrs_u.clear();
        nbrs_v.clear();
        let mut shared_tris = 0usize;
        for &ti in &v_tris[u] {
            if !alive_tri[ti] { continue; }
            let t = tris[ti].0;
            let has_v = t[0] == v || t[1] == v || t[2] == v;
            if has_v { shared_tris += 1; }
            for &w in &t {
                if w != u && !nbrs_u.contains(&w) { nbrs_u.push(w); }
            }
        }
        if shared_tris != 2 {
            // Skip boundary or non-2-manifold edges to guarantee closed manifold preservation
            continue;
        }
        for &ti in &v_tris[v] {
            if !alive_tri[ti] { continue; }
            for &w in &tris[ti].0 {
                if w != v && !nbrs_v.contains(&w) { nbrs_v.push(w); }
            }
        }

        // Full Edelsbrunner Link-Condition:
        // 0-simplex: lk(u) ∩ lk(v) must equal the 2 opposite vertices (c0, c1) of the shared tris.
        // 1-simplex: (c0, c1) cannot simultaneously form surviving triangles with both u and v
        // (which collapses a 4-tri tetrahedron component into two zero-volume opposing triangles).
        let mut common_verts = [0usize; 2];
        let mut common = 0usize;
        for &w in &nbrs_u {
            if w != v && nbrs_v.contains(&w) {
                if common < 2 {
                    common_verts[common] = w;
                }
                common += 1;
            }
        }
        if common != 2 {
            continue;
        }
        let (c0, c1) = (common_verts[0], common_verts[1]);
        let u_has_c0c1 = v_tris[u].iter().any(|&ti| {
            alive_tri[ti] && {
                let t = tris[ti].0;
                t.contains(&c0) && t.contains(&c1)
            }
        });
        let v_has_c0c1 = v_tris[v].iter().any(|&ti| {
            alive_tri[ti] && {
                let t = tris[ti].0;
                t.contains(&c0) && t.contains(&c1)
            }
        });
        if u_has_c0c1 && v_has_c0c1 {
            continue;
        }

        let incident = v_tris[u].iter().chain(&v_tris[v])
            .copied().filter(|&ti| alive_tri[ti]).map(|ti| (ti, tris[ti].0));
        // On a guarded edge an endpoint may keep a thin wall intact even when
        // the QEM optimum crosses it. Apply the same normal check to each point.
        let endpoints = [verts[u], verts[v]];
        let fallback = if index.is_some() { &endpoints[..] } else { &[] };
        let mut candidates = std::iter::once(item.best_pt)
            .chain(fallback.iter().copied().filter(|&p| p != item.best_pt));
        let Some(new_p) = candidates.find(|&p| {
            p.is_finite()
                && incident.clone().all(|(_, t)| preserves_incident_normal(t, &verts, u, v, p))
                && index.as_mut().is_none_or(|idx| idx.try_collapse(u, v, p, &verts, incident.clone()))
        }) else {
            continue;
        };

        // Perform collapse: merge v into u at new_p
        verts[u] = new_p;
        quadrics[u] = quadrics[u].add(&quadrics[v]);
        alive_vert[v] = false;
        vert_ver[u] = vert_ver[u].wrapping_add(1);

        let moved = std::mem::take(&mut v_tris[v]);
        for ti in moved {
            if !alive_tri[ti] { continue; }
            let t = &mut tris[ti].0;
            if t[0] == u || t[1] == u || t[2] == u {
                alive_tri[ti] = false;
                live_count = live_count.saturating_sub(1);
            } else {
                for slot in t.iter_mut() {
                    if *slot == v { *slot = u; }
                }
                v_tris[u].push(ti);
            }
        }
        v_tris[u].retain(|&ti| alive_tri[ti]);

        // Re-score incident edges of u
        let mut uniq_n: Vec<usize> = Vec::with_capacity(16);
        for &ti in &v_tris[u] {
            for &w in &tris[ti].0 {
                if w != u && alive_vert[w] && !uniq_n.contains(&w) {
                    uniq_n.push(w);
                }
            }
        }
        for w in uniq_n {
            let (a, b) = if u < w { (u, w) } else { (w, u) };
            let (cost, best_pt) = eval_edge(a, b, &verts, &quadrics);
            heap.push(EdgeItem { cost, u: a, v: b, ver_u: vert_ver[a], ver_v: vert_ver[b], best_pt });
        }
    }

    // Compact live vertices and triangles into output PolyMesh
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    let mut remap: Vec<Option<usize>> = vec![None; verts.len()];
    for (ti, (t, mat_id, tags)) in tris.into_iter().enumerate() {
        if !alive_tri[ti] { continue; }
        let mut nv = SmallVec::<[usize; 4]>::new();
        for vi in t {
            let mapped = match remap[vi] {
                Some(id) => id,
                None => {
                    let id = out.add_vert(verts[vi]);
                    remap[vi] = Some(id);
                    id
                }
            };
            nv.push(mapped);
        }
        let fi = out.add_face(nv, op_id, None);
        out.faces[fi].mat_id = mat_id;
        out.faces[fi].tags = tags;
    }
    if let Some(field) = crate::spatial::CornerColorField::of(mesh) {
        field.paint(&mut out);
    }
    out.ensure_outward_winding();
    out
}

/// Parameters for painting or baking per-face-corner vertex colors (`COLOR_0` in glTF 2.0).
#[derive(Debug, Clone)]
pub struct VColorParams {
    /// Optional face selector (`None` = all faces).
    pub selector: Option<FaceSelector>,
    /// Solid base color in display sRGB + alpha (used when `low`/`high` are not set).
    pub color: Option<[f32; 4]>,
    /// Optional gradient low-end color (display sRGB + alpha) along `axis`.
    pub low: Option<[f32; 4]>,
    /// Optional gradient high-end color (display sRGB + alpha) along `axis`.
    pub high: Option<[f32; 4]>,
    /// Gradient axis: `0` = X, `1` = Y, `2` = Z (default `2`).
    pub axis: usize,
    /// Optional directional light vector for baked shading (normalized internally).
    pub sun: Option<Vec3>,
    /// Optional shadow tint color (display sRGB + alpha); when `None`, blends toward `base * ambient`.
    pub shadow: Option<[f32; 4]>,
    /// Ambient floor in `[0, 1]` when baking directional shading without explicit `shadow` (default `0.35`).
    pub ambient: f32,
    /// Stepped toon ramp count (`0` = smooth half-Lambert, `>= 2` = discrete toon bands, e.g. `3`).
    pub steps: u32,
    /// Underside / ground-base ambient occlusion strength in `[0, 1]` (default `0.0`).
    pub ao: f32,
    /// When `true`, multiplies into existing corner colors instead of replacing them.
    pub multiply: bool,
    /// Colour stops `(position, rgba)` along `axis` in model units, positions never decreasing:
    /// colours blend between stops, two stops at one position give a sharp edge, and points
    /// outside the first/last stop take its colour. Not together with `low`/`high`.
    pub ramp: Option<Vec<(f64, [f32; 4])>>,
}

/// Colour of a [`VColorParams::ramp`] at `coord` (the stops are checked by [`op_vcolor`]).
fn ramp_color(stops: &[(f64, [f32; 4])], coord: f64) -> [f32; 4] {
    let idx = stops.partition_point(|s| s.0 <= coord);
    if idx == 0 {
        return stops[0].1;
    }
    if idx == stops.len() {
        return stops[idx - 1].1;
    }
    let ((p0, c0), (p1, c1)) = (stops[idx - 1], stops[idx]);
    let t = ((coord - p0) / (p1 - p0)).clamp(0.0, 1.0) as f32;
    [c0[0] + (c1[0] - c0[0]) * t, c0[1] + (c1[1] - c0[1]) * t, c0[2] + (c1[2] - c0[2]) * t, c0[3] + (c1[3] - c0[3]) * t]
}

impl Default for VColorParams {
    fn default() -> Self {
        Self {
            selector: None,
            color: None,
            low: None,
            high: None,
            axis: 2,
            sun: None,
            shadow: None,
            ambient: 0.35,
            steps: 0,
            ao: 0.0,
            multiply: false,
            ramp: None,
        }
    }
}

/// Paint or bake per-face-corner vertex colors (`Face::colors`, display sRGB RGBA) for
/// glTF 2.0 `COLOR_0` export: solid face painting, axis gradients, directional/toon shading,
/// and underside/base ambient occlusion darkening.
pub fn op_vcolor(mesh: &PolyMesh, params: &VColorParams) -> Result<PolyMesh, String> {
    if params.axis > 2 {
        return Err(format!("vcolor: axis must be 0 (x), 1 (y), or 2 (z) (got {})", params.axis));
    }
    if !params.ambient.is_finite() || !(0.0..=1.0).contains(&params.ambient) {
        return Err(format!("vcolor: ambient must be in [0, 1] (got {})", params.ambient));
    }
    if !params.ao.is_finite() || !(0.0..=1.0).contains(&params.ao) {
        return Err(format!("vcolor: ao must be in [0, 1] (got {})", params.ao));
    }
    if params.steps == 1 {
        return Err("vcolor: steps must be 0 (smooth) or >= 2 (toon bands)".into());
    }
    if let Some(stops) = &params.ramp {
        if params.low.is_some() || params.high.is_some() {
            return Err("vcolor: use ramp= or low=/high=, not both".into());
        }
        if stops.len() < 2 {
            return Err(format!("vcolor: ramp= needs at least 2 stops (got {})", stops.len()));
        }
        for (i, &(pos, col)) in stops.iter().enumerate() {
            if !pos.is_finite() || !col.iter().all(|c| c.is_finite()) {
                return Err(format!("vcolor: ramp stop {} is not finite", i + 1));
            }
            if i > 0 && pos < stops[i - 1].0 {
                return Err(format!(
                    "vcolor: ramp positions must not decrease (stop {} at {pos} comes after stop {} at {})",
                    i + 1,
                    i,
                    stops[i - 1].0
                ));
            }
        }
    }

    let do_shade = params.sun.is_some() || params.steps >= 2 || params.shadow.is_some();
    let sun_dir = if do_shade {
        let raw = params.sun.unwrap_or(Vec3::new(0.4, -0.4, 0.8));
        if raw.len_sq() <= 1e-12 || !raw.x.is_finite() || !raw.y.is_finite() || !raw.z.is_finite() {
            return Err("vcolor: sun direction must be a finite non-zero vector".into());
        }
        raw.normalized()
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };

    let mut out = mesh.clone();
    let bb = out.aabb();
    let (ax_min, ax_span) = if bb.is_valid() {
        let (lo, hi) = match params.axis {
            0 => (bb.min.x, bb.max.x),
            1 => (bb.min.y, bb.max.y),
            _ => (bb.min.z, bb.max.z),
        };
        (lo, (hi - lo).max(1e-9))
    } else {
        (0.0, 1.0)
    };
    let (z_min, z_span) = if bb.is_valid() {
        (bb.min.z, (bb.max.z - bb.min.z).max(1e-9))
    } else {
        (0.0, 1.0)
    };

    let selected: Vec<bool> = match &params.selector {
        Some(sel) => {
            let mut flags = vec![false; out.faces.len()];
            for fi in sel.select(&out) {
                if fi < flags.len() {
                    flags[fi] = true;
                }
            }
            flags
        }
        None => vec![true; out.faces.len()],
    };

    let corner_normals = if out.smooth_angle_deg.is_some() {
        Some(out.compute_corner_normals_flat())
    } else {
        None
    };

    for (fi, &is_sel) in selected.iter().enumerate() {
        if !is_sel {
            continue;
        }
        let face_n = out.face_normal(fi);
        let n_verts = out.faces[fi].verts.len();
        let has_prev = out.faces[fi].colors.len() == n_verts;
        let prev_colors = if has_prev {
            out.faces[fi].colors.clone()
        } else {
            Vec::new()
        };

        let mut new_colors = Vec::with_capacity(n_verts);
        for (ci, &vi) in out.faces[fi].verts.iter().enumerate() {
            let p = out.verts[vi];
            let n = corner_normals
                .as_ref()
                .and_then(|(flat, offs)| flat.get(offs[fi] + ci))
                .copied()
                .unwrap_or(face_n);

            // 1. Base color: ramp > gradient (low..high) > explicit color > existing corner color > white
            let mut rgba = if let Some(stops) = &params.ramp {
                ramp_color(stops, [p.x, p.y, p.z][params.axis])
            } else if let (Some(lo_c), Some(hi_c)) = (params.low, params.high) {
                let coord = match params.axis {
                    0 => p.x,
                    1 => p.y,
                    _ => p.z,
                };
                let t = ((coord - ax_min) / ax_span).clamp(0.0, 1.0) as f32;
                [
                    lo_c[0] + (hi_c[0] - lo_c[0]) * t,
                    lo_c[1] + (hi_c[1] - lo_c[1]) * t,
                    lo_c[2] + (hi_c[2] - lo_c[2]) * t,
                    lo_c[3] + (hi_c[3] - lo_c[3]) * t,
                ]
            } else if let Some(c) = params.color {
                c
            } else if has_prev && !params.multiply {
                prev_colors[ci]
            } else {
                [1.0, 1.0, 1.0, 1.0]
            };

            // 2. Directional / stepped toon shading
            if do_shade {
                let ndl = n.dot(sun_dir).clamp(-1.0, 1.0) as f32;
                let half_lambert = (0.5 * ndl + 0.5).clamp(0.0, 1.0);
                let factor = if params.steps >= 2 {
                    let s = params.steps as f32;
                    ((half_lambert * s).floor().min(s - 1.0)) / (s - 1.0)
                } else {
                    half_lambert
                };
                if let Some(sh) = params.shadow {
                    for (ch, &sh_c) in rgba.iter_mut().zip(&sh).take(3) {
                        *ch = sh_c + (*ch - sh_c) * factor;
                    }
                } else {
                    let shade = params.ambient + (1.0 - params.ambient) * factor;
                    for ch in rgba.iter_mut().take(3) {
                        *ch *= shade;
                    }
                }
            }

            // 3. Underside & ground-base ambient occlusion darkening
            if params.ao > 1e-6 {
                let underside = (0.5 * (1.0 - n.z as f32)).clamp(0.0, 1.0);
                let z_norm = ((p.z - z_min) / z_span).clamp(0.0, 1.0) as f32;
                let base_occ = 1.0 - z_norm.powf(0.6);
                let occ = (0.55 * underside + 0.45 * base_occ).clamp(0.0, 1.0);
                let ao_mul = (1.0 - params.ao * occ).clamp(0.0, 1.0);
                for ch in rgba.iter_mut().take(3) {
                    *ch *= ao_mul;
                }
            }

            // 4. Optional multiply mode for layering passes
            if params.multiply && has_prev {
                let pc = prev_colors[ci];
                for (ch, &p_c) in rgba.iter_mut().zip(&pc) {
                    *ch *= p_c;
                }
            }

            for ch in &mut rgba {
                *ch = ch.clamp(0.0, 1.0);
            }
            new_colors.push(rgba);
        }
        out.faces[fi].colors = new_colors;
    }

    Ok(out)
}

/// Grow (`distance > 0`) or shrink (`< 0`) a part: every vertex moves along its angle-weighted
/// normal, lengthened at edges and corners so flat faces move by `distance` (a box stays a box,
/// `distance` bigger on every side; the stretch is capped at 2.2x for very sharp corners).
/// Refuses a shrink that turns the part inside out.
pub fn offset_mesh(mesh: &PolyMesh, distance: f64, _op_id: u32) -> Result<PolyMesh, String> {
    if !distance.is_finite() {
        return Err(format!("offset: distance must be finite (got {distance})"));
    }
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("offset: empty mesh".into());
    }
    let nv = mesh.verts.len();
    let mut v_norm = vec![Vec3::ZERO; nv];
    let mut min_dot_src: Vec<SmallVec<[Vec3; 6]>> = vec![SmallVec::new(); nv];
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fnrm = mesh.face_normal(fi);
        if fnrm.len_sq() < 1e-12 {
            continue;
        }
        let k = f.verts.len();
        for ci in 0..k {
            let vi = f.verts[ci];
            let p = mesh.verts[vi];
            let e1 = (mesh.verts[f.verts[(ci + k - 1) % k]] - p).normalized();
            let e2 = (mesh.verts[f.verts[(ci + 1) % k]] - p).normalized();
            let ang = e1.dot(e2).clamp(-1.0, 1.0).acos().max(1e-4);
            v_norm[vi] += fnrm * ang;
            if !min_dot_src[vi].iter().any(|n| n.dot(fnrm) > 1.0 - 1e-9) {
                min_dot_src[vi].push(fnrm);
            }
        }
    }
    let mut out = mesh.clone();
    out.surfaces.clear();
    for f in &mut out.faces {
        f.surface = None;
    }
    for (vi, v) in out.verts.iter_mut().enumerate() {
        let n = v_norm[vi].normalized();
        if n.len_sq() < 1e-12 {
            continue;
        }
        let min_dot = min_dot_src[vi].iter().map(|f| n.dot(*f)).filter(|d| *d > 0.1).fold(1.0f64, f64::min);
        let miter = (1.0 / min_dot.max(0.45)).clamp(1.0, 2.2);
        *v += n * (distance * miter);
    }
    let (before, after) = (mesh.signed_volume(), out.signed_volume());
    if distance < 0.0 && (after <= 0.0 || after.signum() != before.signum()) {
        return Err(format!("offset: d={distance} turns the part inside out (it is thinner than 2*|d| somewhere); use a smaller |d|"));
    }
    Ok(out)
}

/// A raised patch of `profile2d` laid onto `target`: the outline (seen along `ray_dir`, centred on
/// the target's middle, x to the right and y up as seen from where the rays come from) is
/// projected along `ray_dir` onto the first surface it meets, and thickened `thickness` along the
/// surface normal, starting `offset` off the surface. The patch is refined so it follows a curved
/// surface inside the outline too. A point that misses the target is an error.
pub fn conform_profile_onto_mesh(
    profile2d: &[(f64, f64)],
    target: &PolyMesh,
    ray_dir: Vec3,
    thickness: f64,
    offset: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut poly = profile2d.to_vec();
    if poly.len() > 3 && poly.first() == poly.last() {
        poly.pop();
    }
    if poly.len() < 3 {
        return Err("conform: the 2D profile needs at least 3 points".into());
    }
    if poly.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
        return Err("conform: profile points must be finite".into());
    }
    if !thickness.is_finite() || thickness <= 1e-9 {
        return Err(format!("conform: t must be finite and > 0 (got {thickness})"));
    }
    if !offset.is_finite() {
        return Err(format!("conform: offset must be finite (got {offset})"));
    }
    if !(ray_dir.x.is_finite() && ray_dir.y.is_finite() && ray_dir.z.is_finite()) || ray_dir.len_sq() < 1e-18 {
        return Err("conform: dir must be a non-zero direction".into());
    }
    let dir = ray_dir.normalized();
    let bb = target.aabb();
    if !bb.is_valid() || target.faces.is_empty() {
        return Err("conform: onto= part is empty".into());
    }
    // Frame of the profile plane as seen by someone looking along `dir`: u right, v up.
    let toward_viewer = -dir;
    let up_hint = if toward_viewer.z.abs() < 0.9 { Vec3::Z } else { Vec3::Y };
    let u_ax = up_hint.cross(toward_viewer).normalized();
    let v_ax = toward_viewer.cross(u_ax).normalized();
    let diag = bb.size().len().max(1e-9);
    let start = bb.center() - dir * (2.0 * diag);

    // Normals smoothed across soft edges (under 30 degrees) and kept sharp at real corners, so the
    // patch does not fold where it crosses the facets of a faceted curve.
    let mut soft = target.clone();
    soft.smooth_angle_deg = Some(30.0);
    let (corner_n, corner_off) = soft.compute_corner_normals_flat();
    drop(soft);
    let mut target_tris: Vec<([Vec3; 3], [Vec3; 3])> = Vec::with_capacity(target.faces.len() * 2);
    for fi in 0..target.faces.len() {
        let fv = &target.faces[fi].verts;
        for [i, j, k] in target.triangulate_face_corners(fi) {
            let (a, b, c) = (target.verts[fv[i]], target.verts[fv[j]], target.verts[fv[k]]);
            if (b - a).cross(c - a).len() > 1e-15 {
                let o = corner_off[fi];
                target_tris.push(([a, b, c], [corner_n[o + i], corner_n[o + j], corner_n[o + k]]));
            }
        }
    }
    if target_tris.is_empty() {
        return Err("conform: onto= part has no triangles".into());
    }
    // first surface along `dir` from `orig`, with the (interpolated) surface normal facing back up
    // the ray
    let ray_hit = |orig: Vec3| -> Option<(Vec3, Vec3)> {
        let mut best_t = f64::INFINITY;
        let mut best_n = toward_viewer;
        for &([a, b, c], [na, nb, nc]) in &target_tris {
            let e1 = b - a;
            let e2 = c - a;
            let h = dir.cross(e2);
            let det = e1.dot(h);
            if det.abs() < 1e-15 {
                continue;
            }
            let inv = 1.0 / det;
            let s = orig - a;
            let u = inv * s.dot(h);
            if !(-1e-9..=1.0 + 1e-9).contains(&u) {
                continue;
            }
            let q = s.cross(e1);
            let v = inv * dir.dot(q);
            if v < -1e-9 || u + v > 1.0 + 1e-9 {
                continue;
            }
            let t = inv * e2.dot(q);
            if t > 0.0 && t < best_t {
                let mut n = (na * (1.0 - u - v) + nb * u + nc * v).normalized();
                if n.len_sq() < 0.5 {
                    n = e1.cross(e2).normalized();
                }
                best_t = t;
                best_n = if n.dot(toward_viewer) >= 0.0 { n } else { -n };
            }
        }
        best_t.is_finite().then(|| (orig + dir * best_t, best_n))
    };

    if crate::curves::poly_area_2d(&poly) < 0.0 {
        poly.reverse();
    }
    let n0 = poly.len();
    let idx: Vec<usize> = (0..n0).collect();
    let mut tris = crate::curves::triangulate_polygon_with_holes_2d(&poly, &idx, &[]);
    // every outline edge must be a triangle edge, or the walls would not close the patch
    let mut directed: HashSet<(usize, usize)> = HashSet::new();
    for t in &tris {
        for k in 0..3 {
            directed.insert((t[k], t[(k + 1) % 3]));
        }
    }
    if tris.is_empty() || (0..n0).any(|i| !directed.contains(&(i, (i + 1) % n0))) {
        return Err("conform: could not triangulate the profile (remove repeated, collinear or crossing points)".into());
    }

    let miss = |(px, py): (f64, f64)| {
        format!("conform: profile point ({px:.4}, {py:.4}) misses the onto= part along dir (profile points are relative to its middle)")
    };
    let cast = |p: (f64, f64)| ray_hit(start + u_ax * p.0 + v_ax * p.1).ok_or_else(|| miss(p));
    let mut pts = poly.clone();
    let mut hits: Vec<(Vec3, Vec3)> = pts.iter().map(|&p| cast(p)).collect::<Result<_, _>>()?;

    // Refine by splitting every triangle into four while the surface under the patch still bends
    // (an edge midpoint lands off the chord, or its normal turns) and edges are long next to the
    // target; a patch on a flat face keeps the plain outline triangulation.
    let max_edge = tris
        .iter()
        .flat_map(|t| (0..3).map(move |k| (t[k], t[(k + 1) % 3])))
        .map(|(a, b)| (poly[a].0 - poly[b].0).hypot(poly[a].1 - poly[b].1))
        .fold(0.0f64, f64::max);
    let want = diag / 48.0;
    let mut levels = 0usize;
    while levels < 5 && max_edge / f64::from(1u32 << levels) > want {
        levels += 1;
    }
    // at most ~16k top triangles, and a bounded amount of brute-force ray work
    while levels > 0 && ((tris.len() << (2 * levels)) > 16_384 || (tris.len() << (2 * levels)).saturating_mul(target_tris.len()) > 200_000_000) {
        levels -= 1;
    }
    let sag_tol = 1e-5 * diag;
    let mut boundary: Vec<usize> = idx;
    for _ in 0..levels {
        let mut mid: HashMap<(usize, usize), usize> = HashMap::new();
        let mut bends = false;
        for &[a, b, c] in &tris {
            for (p, q) in [(a, b), (b, c), (c, a)] {
                let key = (p.min(q), p.max(q));
                if mid.contains_key(&key) {
                    continue;
                }
                let m = (0.5 * (pts[p].0 + pts[q].0), 0.5 * (pts[p].1 + pts[q].1));
                let h = cast(m)?;
                let chord = (hits[p].0 + hits[q].0) * 0.5;
                if (h.0 - chord).len() > sag_tol || h.1.dot(hits[p].1) < 1.0 - 1e-9 || h.1.dot(hits[q].1) < 1.0 - 1e-9 {
                    bends = true;
                }
                pts.push(m);
                hits.push(h);
                mid.insert(key, pts.len() - 1);
            }
        }
        if !bends {
            pts.truncate(hits.len() - mid.len());
            hits.truncate(pts.len());
            break;
        }
        let midpoint = |a: usize, b: usize| mid[&(a.min(b), a.max(b))];
        let mut next = Vec::with_capacity(tris.len() * 4);
        for &[a, b, c] in &tris {
            let (ab, bc, ca) = (midpoint(a, b), midpoint(b, c), midpoint(c, a));
            next.extend_from_slice(&[[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
        tris = next;
        let mut ring = Vec::with_capacity(boundary.len() * 2);
        for i in 0..boundary.len() {
            let (a, b) = (boundary[i], boundary[(i + 1) % boundary.len()]);
            ring.push(a);
            ring.push(midpoint(a, b));
        }
        boundary = ring;
    }

    let mut out = PolyMesh::new();
    let mut bot = Vec::with_capacity(pts.len());
    let mut top = Vec::with_capacity(pts.len());
    for &(hit, n) in &hits {
        bot.push(out.add_vert(hit + n * offset));
        top.push(out.add_vert(hit + n * (offset + thickness)));
    }
    for &[a, b, c] in &tris {
        out.add_face(smallvec![top[a], top[b], top[c]], op_id, Some("top"));
        out.add_face(smallvec![bot[a], bot[c], bot[b]], op_id, Some("bottom"));
    }
    for i in 0..boundary.len() {
        let (a, b) = (boundary[i], boundary[(i + 1) % boundary.len()]);
        out.add_face(smallvec![bot[a], bot[b], top[b], top[a]], op_id, Some("side"));
    }
    out.ensure_outward_winding();
    Ok(out)
}

/// Most distinct points `convex_hull_points` takes (the incremental hull is O(points x faces)).
pub const MAX_HULL_POINTS: usize = 50_000;

/// Watertight convex hull of a point set: incremental insertion with horizon edges, from upstream
/// Sculta (#354). Deterministic: the same points in the same order give the same mesh. Needs at
/// least 4 points that do not all lie in one plane.
pub fn convex_hull_points(points: &[Vec3], op_id: u32) -> Result<PolyMesh, String> {
    if points.len() < 4 {
        return Err("hull: needs at least 4 points (or parts) that do not all lie in one plane".into());
    }
    let mut bb = crate::math::Aabb::empty();
    for &p in points {
        if !p.is_finite() {
            return Err("hull: a point is not finite".into());
        }
        bb.include(p);
    }
    let scale = bb.size().len().max(1.0);
    let eps = 1e-9 * scale;
    let eps_sq = eps * eps;

    // Drop duplicates (quantised grid, then exact distance), keeping first-seen order.
    let mut pts: Vec<Vec3> = Vec::with_capacity(points.len().min(65_536));
    let inv_q = 1.0 / eps.max(1e-12);
    let mut seen: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for &p in points {
        let key = ((p.x * inv_q).round() as i64, (p.y * inv_q).round() as i64, (p.z * inv_q).round() as i64);
        if seen.get(&key).is_some_and(|b| b.iter().any(|&i| (pts[i] - p).len_sq() <= eps_sq)) {
            continue;
        }
        seen.entry(key).or_default().push(pts.len());
        pts.push(p);
    }
    if pts.len() < 4 {
        return Err("hull: needs at least 4 distinct points that do not all lie in one plane".into());
    }
    if pts.len() > MAX_HULL_POINTS {
        return Err(format!(
            "hull: {} distinct points is over the limit of {MAX_HULL_POINTS}; decimate() the parts first",
            pts.len()
        ));
    }

    // 1. A starting tetrahedron from extreme points.
    let lowest = |a: &usize, b: &usize| {
        pts[*a].x.total_cmp(&pts[*b].x).then_with(|| pts[*a].y.total_cmp(&pts[*b].y)).then_with(|| pts[*a].z.total_cmp(&pts[*b].z))
    };
    let i0 = (0..pts.len()).min_by(lowest).ok_or("hull: no points")?;
    let i1 = (0..pts.len())
        .max_by(|&a, &b| (pts[a] - pts[i0]).len_sq().total_cmp(&(pts[b] - pts[i0]).len_sq()))
        .ok_or("hull: no points")?;
    let e01 = pts[i1] - pts[i0];
    if e01.len() <= eps {
        return Err("hull: the points are all in one place".into());
    }
    let i2 = (0..pts.len())
        .max_by(|&a, &b| (pts[a] - pts[i0]).cross(e01).len_sq().total_cmp(&(pts[b] - pts[i0]).cross(e01).len_sq()))
        .ok_or("hull: no points")?;
    let base_n = e01.cross(pts[i2] - pts[i0]);
    if base_n.len() <= eps * e01.len() {
        return Err("hull: the points lie on one line (no volume)".into());
    }
    let base_unit = base_n.normalized();
    let i3 = (0..pts.len())
        .max_by(|&a, &b| (pts[a] - pts[i0]).dot(base_unit).abs().total_cmp(&(pts[b] - pts[i0]).dot(base_unit).abs()))
        .ok_or("hull: no points")?;
    if (pts[i3] - pts[i0]).dot(base_unit).abs() <= eps {
        return Err("hull: the points lie in one plane (no volume)".into());
    }
    let center = (pts[i0] + pts[i1] + pts[i2] + pts[i3]) * 0.25;
    let make_face = |a: usize, b: usize, c: usize| -> ([usize; 3], Vec3, f64) {
        let mut tri = [a, b, c];
        let mut n = (pts[b] - pts[a]).cross(pts[c] - pts[a]);
        if n.dot(pts[a] - center) < 0.0 {
            tri.swap(1, 2);
            n = -n;
        }
        let nu = n.normalized();
        (tri, nu, nu.dot(pts[tri[0]]))
    };
    let mut faces: Vec<([usize; 3], Vec3, f64)> =
        vec![make_face(i0, i1, i2), make_face(i0, i1, i3), make_face(i1, i2, i3), make_face(i2, i0, i3)];

    // 2. Add each outside point: drop the faces it sees, fan new faces from their horizon.
    let plane_eps = 1e-8 * scale;
    let mut visible = Vec::new();
    let mut edges: HashSet<(usize, usize)> = HashSet::new();
    let mut horizon: Vec<(usize, usize)> = Vec::new();
    for (pi, &p) in pts.iter().enumerate() {
        if [i0, i1, i2, i3].contains(&pi) {
            continue;
        }
        visible.clear();
        visible.extend(faces.iter().enumerate().filter(|(_, f)| f.1.dot(p) - f.2 > plane_eps).map(|(fi, _)| fi));
        if visible.is_empty() {
            continue;
        }
        edges.clear();
        for &fi in &visible {
            let [a, b, c] = faces[fi].0;
            edges.extend([(a, b), (b, c), (c, a)]);
        }
        // An edge of the visible region whose reverse is not in it is on the horizon. Walk the
        // visible faces in order (not the set), so the new faces come out in a fixed order.
        horizon.clear();
        for &fi in &visible {
            let [a, b, c] = faces[fi].0;
            horizon.extend([(a, b), (b, c), (c, a)].into_iter().filter(|&(u, v)| !edges.contains(&(v, u))));
        }
        for &fi in visible.iter().rev() {
            faces.swap_remove(fi);
        }
        for &(u, v) in &horizon {
            let n = (pts[v] - pts[u]).cross(p - pts[u]);
            let len = n.len();
            if len <= 1e-12 * scale * scale {
                continue;
            }
            let nu = n * (1.0 / len);
            faces.push(([u, v, pi], nu, nu.dot(pts[u])));
        }
    }

    // 3. Keep only the vertices the faces use.
    let mut mesh = PolyMesh::new();
    let mut vmap: HashMap<usize, usize> = HashMap::new();
    for &(tri, _, _) in &faces {
        let fv: SmallVec<[usize; 4]> = tri.iter().map(|&vi| *vmap.entry(vi).or_insert_with(|| mesh.add_vert(pts[vi]))).collect();
        mesh.add_face(fv, op_id, Some("hull"));
    }
    mesh.ensure_outward_winding();
    let inv = MeshInvariants::compute(&mesh);
    if !inv.is_valid_solid() {
        return Err(format!(
            "hull: the hull is not a closed solid (B={}, NM={}); the points may be nearly flat",
            inv.boundary_edges, inv.non_manifold_edges
        ));
    }
    mesh.add_certificates(true, true);
    Ok(mesh)
}

/// `count` points spread over the surface (or the faces `selector` picks) with equal chance per
/// unit of area, fixed by `seed`: the same mesh, count and seed give the same points on every run
/// and platform (from upstream Sculta #463). For `inst(..., at=points)` and similar.
pub fn scatter_points(mesh: &PolyMesh, count: usize, seed: u64, selector: Option<&FaceSelector>) -> Result<Vec<Vec3>, String> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if mesh.faces.is_empty() {
        return Err("scatter: the part has no faces".into());
    }
    let faces: Vec<usize> = match selector {
        Some(sel) => sel.select(mesh),
        None => (0..mesh.faces.len()).collect(),
    };
    if faces.is_empty() {
        return Err("scatter: faces= picks no faces of the part".into());
    }
    // triangles with their running total of area (a cumulative distribution)
    let mut tris: Vec<(Vec3, Vec3, Vec3, f64)> = Vec::new();
    let mut total = 0.0f64;
    for fi in faces {
        for [a, b, c] in mesh.triangulate_face(fi) {
            let (pa, pb, pc) = (mesh.verts[a], mesh.verts[b], mesh.verts[c]);
            let area = 0.5 * (pb - pa).cross(pc - pa).len();
            if area.is_finite() && area > 1e-18 {
                total += area;
                tris.push((pa, pb, pc, total));
            }
        }
    }
    if tris.is_empty() {
        return Err("scatter: the faces have no area".into());
    }
    let mix = |mut z: u64| -> u64 {
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let unit = |bits: u64| (bits >> 11) as f64 * (1.0 / (1u64 << 53) as f64);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add((i as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
        let pick = unit(mix(base ^ 1)) * total;
        // sqrt is exactly rounded in IEEE 754, so it is the same on every target
        let r1 = unit(mix(base ^ 2)).sqrt();
        let r2 = unit(mix(base ^ 3));
        let (pa, pb, pc, _) = tris[tris.partition_point(|t| t.3 < pick).min(tris.len() - 1)];
        out.push(pa * (1.0 - r1) + pb * (r1 * (1.0 - r2)) + pc * (r1 * r2));
    }
    Ok(out)
}
