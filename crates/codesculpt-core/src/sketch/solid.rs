//! Solids from sketches: `extrude`, `revolve`, `loft` and `sweep`, holes kept.
//!
//! Each outer ring of a sketch with its holes is one region and one solid; the solids of a
//! sketch's regions are disjoint, so they are appended, never booleaned. Walls join the same ring
//! from one layer to the next; caps are the region triangulated once.

use super::{area, Pt, Sketch};
use crate::analytic::{AnalyticSurface, SurfaceRef};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;

/// Cap triangles of a region (`rings[0]` its outline, the rest holes), as indices into the
/// rings' points taken in order: the constrained Delaunay triangulation (any number of holes,
/// points in a straight run are fine), else checked ear clipping (rings sharing a point).
fn cap_tris(rings: &[&[Pt]]) -> Vec<[usize; 3]> {
    crate::cdt::ring_caps(rings).unwrap_or_else(|| crate::curves::ring_cap_triangles(rings))
}

/// Wall and cap faces between layers of vertex ids (`layers[k]`: every ring's points at layer
/// k, outline first, ring sizes `lens`). Caps at the first and last layer unless `closed`.
struct Faces<'a> {
    wall: &'a str,
    first: &'a str,
    last: &'a str,
}

fn stack(m: &mut PolyMesh, layers: &[Vec<usize>], lens: &[usize], caps: (&[[usize; 3]], &[[usize; 3]]), closed: bool, tags: &Faces, op_id: u32) {
    let nl = layers.len();
    let steps = if closed { nl } else { nl - 1 };
    for k in 0..steps {
        let (l0, l1) = (&layers[k], &layers[(k + 1) % nl]);
        let mut start = 0;
        for (ri, &len) in lens.iter().enumerate() {
            let tag = if ri == 0 { tags.wall } else { "hole" };
            for i in 0..len {
                let (a, b) = (start + i, start + (i + 1) % len);
                m.add_face(smallvec![l0[a], l0[b], l1[b], l1[a]], op_id, Some(tag));
            }
            start += len;
        }
    }
    if !closed {
        let (f, l) = (&layers[0], &layers[nl - 1]);
        for &[a, b, c] in caps.0 {
            m.add_face(smallvec![f[a], f[c], f[b]], op_id, Some(tags.first));
        }
        for &[a, b, c] in caps.1 {
            m.add_face(smallvec![l[a], l[b], l[c]], op_id, Some(tags.last));
        }
    }
}

fn region_rings(sk: &Sketch) -> Vec<Vec<&[Pt]>> {
    sk.regions()
        .into_iter()
        .map(|(o, hs)| std::iter::once(o).chain(hs).map(|i| sk.rings[i].as_slice()).collect())
        .collect()
}

fn empty_error() -> String {
    "the sketch is empty (nothing left after the booleans)".into()
}

/// Extrude between heights `z0` and `z1`, with flat caps and holes.
pub fn extrude(sk: &Sketch, z0: f64, z1: f64, op_id: u32) -> Result<PolyMesh, String> {
    if sk.is_empty() {
        return Err(empty_error());
    }
    if !(z0.is_finite() && z1.is_finite()) || (z1 - z0).abs() < 1e-9 {
        return Err(format!("z0 and z1 must differ (got {z0} and {z1})"));
    }
    let (lo, hi) = (z0.min(z1), z0.max(z1));
    let mut out = PolyMesh::new();
    for rings in region_rings(sk) {
        let tris = cap_tris(&rings);
        let lens: Vec<usize> = rings.iter().map(|r| r.len()).collect();
        let mut m = PolyMesh::new();
        let layer = |z: f64, m: &mut PolyMesh| -> Vec<usize> { rings.iter().flat_map(|r| r.iter()).map(|&(x, y)| m.add_vert(Vec3::new(x, y, z))).collect() };
        let layers = vec![layer(lo, &mut m), layer(hi, &mut m)];
        stack(&mut m, &layers, &lens, (&tris, &tris), false, &Faces { wall: "side", first: "bottom", last: "top" }, op_id);
        let walls = lens.iter().sum::<usize>();
        let s_top = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hi), Vec3::Z));
        let s_bot = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, lo), -Vec3::Z));
        for fi in 0..m.faces.len() {
            let sid = if fi < walls {
                let n = m.face_normal(fi);
                if n.len_sq() < 0.5 {
                    continue;
                }
                m.add_surface(AnalyticSurface::plane(m.verts[m.faces[fi].verts[0]], n))
            } else if m.faces[fi].has_tag("top") {
                s_top
            } else {
                s_bot
            };
            m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
        out.append_mesh(&m);
    }
    Ok(out)
}

/// Revolve about the y axis of the sketch (x is the radius, y becomes z), `segs` steps round.
pub fn revolve(sk: &Sketch, segs: usize, op_id: u32) -> Result<PolyMesh, String> {
    if sk.is_empty() {
        return Err(empty_error());
    }
    let b = sk.bbox();
    let tol = super::scale_of(sk.rings.iter().flatten()) * 1e-9;
    if b[0] < -tol {
        let p = sk.rings.iter().flatten().fold((f64::INFINITY, 0.0), |m, p| if p.0 < m.0 { *p } else { m });
        return Err(format!(
            "the sketch crosses the axis: x = {} at ({}, {}); revolve turns the side x >= 0 (x is the radius): move2d it right or cut2d away the part at x < 0",
            super::fmt(p.0),
            super::fmt(p.0),
            super::fmt(p.1)
        ));
    }
    let mut out = PolyMesh::new();
    for r in &sk.rings {
        let mut prof: Vec<Pt> = r.iter().map(|&(x, y)| (x.max(0.0), y)).collect();
        prof.push(prof[0]);
        let (mut m, _) = crate::primitives::make_revolve_with_warning(&prof, segs, op_id)?;
        if area(r) < 0.0 {
            // a hole turns into a hollow inside the solid: its faces look inwards
            m.flip_winding();
        }
        m.tag_all_faces(if area(r) < 0.0 { "hole" } else { "profile" });
        out.append_mesh(&m);
    }
    Ok(out)
}

fn centroid(r: &[Pt]) -> Pt {
    let n = r.len().max(1) as f64;
    let s = r.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
    (s.0 / n, s.1 / n)
}

/// `count` points along the ring: its own points kept, the rest spread over the edges by length.
fn resample(r: &[Pt], count: usize) -> Vec<Pt> {
    let n = r.len();
    if count <= n {
        return r.to_vec();
    }
    let lens: Vec<f64> = (0..n).map(|i| super::dist(r[i], r[(i + 1) % n])).collect();
    let total: f64 = lens.iter().sum::<f64>().max(1e-300);
    let extra = count - n;
    let share: Vec<f64> = lens.iter().map(|l| l / total * extra as f64).collect();
    let mut k: Vec<usize> = share.iter().map(|s| s.floor() as usize).collect();
    let mut left = extra - k.iter().sum::<usize>();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| (share[b] - share[b].floor()).total_cmp(&(share[a] - share[a].floor())).then(a.cmp(&b)));
    for &i in &order {
        if left == 0 {
            break;
        }
        k[i] += 1;
        left -= 1;
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..n {
        let (a, b) = (r[i], r[(i + 1) % n]);
        out.push(a);
        for j in 1..=k[i] {
            let t = j as f64 / (k[i] + 1) as f64;
            out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
    }
    out
}

/// `cur` turned (cyclically) to line up with `prev` point for point, about their centres.
fn align(prev: &[Pt], cur: &mut [Pt]) {
    let n = prev.len();
    if n == 0 || cur.len() != n {
        return;
    }
    let (cp, cc) = (centroid(prev), centroid(cur));
    let cost = |shift: usize| -> f64 {
        (0..n)
            .map(|i| {
                let (p, q) = (prev[i], cur[(i + shift) % n]);
                ((q.0 - cc.0) - (p.0 - cp.0)).powi(2) + ((q.1 - cc.1) - (p.1 - cp.1)).powi(2)
            })
            .sum()
    };
    let best = (0..n).min_by(|&a, &b| cost(a).total_cmp(&cost(b)).then(a.cmp(&b))).unwrap_or(0);
    cur.rotate_left(best);
}

/// Greedy pairing of `b`'s items to `a`'s by nearest centre: `out[i]` is the item of `b` for `a[i]`.
fn pair(a: &[Pt], b: &[Pt]) -> Vec<usize> {
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, p) in a.iter().enumerate() {
        for (j, q) in b.iter().enumerate() {
            pairs.push(((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2), i, j));
        }
    }
    pairs.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    let (mut out, mut used) = (vec![usize::MAX; a.len()], vec![false; b.len()]);
    for (_, i, j) in pairs {
        if out[i] == usize::MAX && !used[j] {
            out[i] = j;
            used[j] = true;
        }
    }
    out
}

/// Loft through sketches at heights `z` (sorted here): every section needs the same number of
/// outlines and of holes in each; matching rings are paired by position and resampled to the same
/// number of points (their corners kept).
pub fn loft(sections: &[(f64, Sketch)], op_id: u32) -> Result<PolyMesh, String> {
    if sections.len() < 2 {
        return Err("loft needs at least 2 sections (z, sketch)".into());
    }
    let mut secs: Vec<&(f64, Sketch)> = sections.iter().collect();
    secs.sort_by(|a, b| a.0.total_cmp(&b.0));
    for w in secs.windows(2) {
        if !w[0].0.is_finite() || w[0].0 == w[1].0 {
            return Err(format!("loft sections need distinct, finite heights (z={} repeats)", w[0].0));
        }
    }
    // chains[c][k]: ring c of every region, at section k
    let first = region_rings(&secs[0].1);
    if first.is_empty() {
        return Err(format!("loft section at z={}: {}", secs[0].0, empty_error()));
    }
    let shape = |rs: &[Vec<&[Pt]>]| -> String {
        let holes: Vec<String> = rs.iter().map(|r| (r.len() - 1).to_string()).collect();
        format!("{} outline(s) with {} hole(s)", rs.len(), holes.join("+"))
    };
    let mut regions: Vec<Vec<Vec<Vec<Pt>>>> = first.iter().map(|r| r.iter().map(|x| vec![x.to_vec()]).collect()).collect();
    let mut prev = first;
    for s in &secs[1..] {
        let cur = region_rings(&s.1);
        let order = pair(&prev.iter().map(|r| centroid(r[0])).collect::<Vec<_>>(), &cur.iter().map(|r| centroid(r[0])).collect::<Vec<_>>());
        let same = cur.len() == prev.len() && order.iter().enumerate().all(|(i, &j)| j != usize::MAX && cur[j].len() == prev[i].len());
        if !same {
            return Err(format!(
                "loft section at z={} has {} but the one below has {}; every section needs the same outlines and holes",
                s.0,
                shape(&cur),
                shape(&prev)
            ));
        }
        let mut next = Vec::with_capacity(cur.len());
        for (i, &j) in order.iter().enumerate() {
            let (p, c) = (&prev[i], &cur[j]);
            let hole_order = pair(&p[1..].iter().map(|h| centroid(h)).collect::<Vec<_>>(), &c[1..].iter().map(|h| centroid(h)).collect::<Vec<_>>());
            let mut ring_list: Vec<&[Pt]> = vec![c[0]];
            ring_list.extend(hole_order.iter().map(|&h| c[1 + h]));
            for (k, r) in ring_list.iter().enumerate() {
                regions[i][k].push(r.to_vec());
            }
            next.push(ring_list);
        }
        prev = next;
    }
    let mut out = PolyMesh::new();
    for chains in regions.iter_mut() {
        for chain in chains.iter_mut() {
            let count = chain.iter().map(Vec::len).max().unwrap_or(3);
            for k in 0..chain.len() {
                chain[k] = resample(&chain[k], count);
                if k > 0 {
                    let (a, b) = chain.split_at_mut(k);
                    align(&a[k - 1], &mut b[0]);
                }
            }
        }
        let lens: Vec<usize> = chains.iter().map(|c| c[0].len()).collect();
        let cap = |k: usize| cap_tris(&chains.iter().map(|c| c[k].as_slice()).collect::<Vec<_>>());
        let last = secs.len() - 1;
        let (bottom, top) = (cap(0), cap(last));
        let mut m = PolyMesh::new();
        let layers: Vec<Vec<usize>> = (0..secs.len())
            .map(|k| chains.iter().flat_map(|c| c[k].iter()).map(|&(x, y)| m.add_vert(Vec3::new(x, y, secs[k].0))).collect())
            .collect();
        stack(&mut m, &layers, &lens, (&bottom, &top), false, &Faces { wall: "loft", first: "bottom", last: "top" }, op_id);
        m.ensure_outward_winding();
        out.append_mesh(&m);
    }
    Ok(out)
}

/// Sweep along a 3D path (twist-free frames, mitred joints), optionally scaled to `scale_end`
/// and turned `twist_deg` by the end; `closed` joins the ends into a ring.
pub fn sweep(sk: &Sketch, path: &[Vec3], closed: bool, scale_end: f64, twist_deg: f64, op_id: u32) -> Result<PolyMesh, String> {
    if sk.is_empty() {
        return Err(empty_error());
    }
    if path.len() < 2 {
        return Err("sweep needs a 3D path of at least 2 points".into());
    }
    if path.iter().any(|p| !p.is_finite()) {
        return Err("sweep path has a point that is not finite".into());
    }
    let all: Vec<Pt> = sk.rings.iter().flatten().copied().collect();
    let (path, closed) = crate::primitives::weld_loop_end(path, closed, &all);
    let n = path.len();
    let steps = if closed { n } else { n - 1 };
    let sc_end = scale_end.clamp(0.05, 10.0);
    let twist = twist_deg.to_radians();
    let mut out = PolyMesh::new();
    for rings in region_rings(sk) {
        let pts: Vec<Pt> = rings.iter().flat_map(|r| r.iter()).copied().collect();
        let lens: Vec<usize> = rings.iter().map(|r| r.len()).collect();
        let tris = cap_tris(&rings);
        let mut m = PolyMesh::new();
        let layers = crate::primitives::add_sweep_rings(&mut m, &path, closed, Vec3::Z, "sweep", &|i| {
            let u = i as f64 / steps.max(1) as f64;
            let sc = 1.0 + (sc_end - 1.0) * u;
            let (st, ct) = (twist * u).sin_cos();
            pts.iter().map(|&(x, y)| ((x * ct - y * st) * sc, (x * st + y * ct) * sc)).collect()
        })?;
        stack(&mut m, &layers, &lens, (&tris, &tris), closed, &Faces { wall: "sweep", first: "cap_start", last: "cap_end" }, op_id);
        m.ensure_outward_winding();
        out.append_mesh(&m);
    }
    Ok(out)
}
