//! Non-mutating deformation samplers: full-range taper positions and truncated-Gaussian wave
//! heights (upstream #893, #894). They return new positions or heights in input order and never
//! change mesh topology, so callers can blend, inspect or apply them as they like.
#![warn(missing_docs)]

use super::check_axis;
use crate::math::Vec3;
use crate::mesh::PolyMesh;

/// Scale the two coordinates across `axis` of `p` about `origin` by `scale`, keeping the axial one.
#[inline]
fn taper_point_about(p: Vec3, origin: Vec3, axis: char, scale: f64) -> Vec3 {
    let rel = p - origin;
    match axis {
        'x' | 'X' => Vec3::new(p.x, origin.y + rel.y * scale, origin.z + rel.z * scale),
        'y' | 'Y' => Vec3::new(origin.x + rel.x * scale, p.y, origin.z + rel.z * scale),
        _ => Vec3::new(origin.x + rel.x * scale, origin.y + rel.y * scale, p.z),
    }
}

/// Sample full-range tapered vertex positions about the local origin `(0, 0, 0)`, in vertex
/// order, without changing the mesh (upstream #894).
///
/// The transverse coordinates scale by `1 + factor * (coord / span)`, where `coord` is the
/// vertex coordinate along `axis` and `span` the mesh extent along it, so the scale is exactly 1
/// at axial coordinate zero (the simple-deform taper convention of Blender's
/// `MOD_simpledeform.cc`, GPL-2.0-or-later). Unlike `deform_simple(.., "taper", ..)` this
/// neither subdivides nor clamps.
///
/// Errors on an axis other than x/y/z, a non-finite `factor`, an empty mesh, zero extent along
/// `axis`, or a vertex whose transverse scale is not positive (the taper would fold the section).
pub fn taper_positions(mesh: &PolyMesh, axis: char, factor: f64) -> Result<Vec<Vec3>, String> {
    check_axis(axis)?;
    if !factor.is_finite() {
        return Err("taper_positions: factor must be finite".into());
    }
    if mesh.verts.is_empty() {
        return Err("taper_positions: empty mesh".into());
    }
    let sz = mesh.aabb().size();
    let span = match axis {
        'x' | 'X' => sz.x,
        'y' | 'Y' => sz.y,
        _ => sz.z,
    };
    if !span.is_finite() || span <= 1e-12 {
        return Err(format!("taper_positions: mesh has zero extent along axis '{axis}'"));
    }
    let mut out = Vec::with_capacity(mesh.verts.len());
    for &p in &mesh.verts {
        let coord = match axis {
            'x' | 'X' => p.x,
            'y' | 'Y' => p.y,
            _ => p.z,
        };
        let scale = 1.0 + factor * (coord / span);
        if !scale.is_finite() || scale <= 0.0 {
            return Err(format!(
                "taper_positions: factor {factor} reverses or collapses the section (scale={scale})"
            ));
        }
        out.push(taper_point_about(p, Vec3::ZERO, axis, scale));
    }
    Ok(out)
}

/// Propagation shape for [`wave_heights`] (upstream #893).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaveMotion {
    /// Planar wave travelling along X (distance `|p.x - origin.x|`).
    X,
    /// Planar wave travelling along Y (distance `|p.y - origin.y|`).
    Y,
    /// Circular wave spreading from `origin` in the XY plane.
    XY,
}

/// Sample signed single-precision wave heights at `points` (upstream #893).
///
/// Each height is a truncated Gaussian pulse of the point's distance from `origin` (per
/// `motion`), shifted by `offset`: `height * (exp(-(1.5 x)^2) - exp(-(1.5 width)^2))` for
/// `|x| < width`, else `0` (the pulse of Blender's `MOD_wave.cc`, GPL-2.0-or-later). With
/// `repeat`, distances wrap with period `2 * width` so the pulse repeats.
///
/// Errors on non-finite parameters or points and a non-positive `width`.
pub fn wave_heights(
    points: &[Vec3],
    motion: WaveMotion,
    origin: Vec3,
    offset: f64,
    width: f64,
    height: f64,
    repeat: bool,
) -> Result<Vec<f32>, String> {
    if !origin.is_finite() || !offset.is_finite() || !width.is_finite() || !height.is_finite() {
        return Err("wave_heights: parameters must be finite".into());
    }
    let w = width as f32;
    if w <= 0.0 {
        return Err("wave_heights: width must be positive".into());
    }
    const NARROWNESS: f32 = 1.5;
    let nw = NARROWNESS * w;
    let edge_val = (-(nw * nw)).exp();
    let h = height as f32;
    let off = offset as f32;
    let period = 2.0 * w;

    let mut out = Vec::with_capacity(points.len());
    for &p in points {
        if !p.is_finite() {
            return Err("wave_heights: input point is non-finite".into());
        }
        let dx = (p.x - origin.x) as f32;
        let dy = (p.y - origin.y) as f32;
        let dist = match motion {
            WaveMotion::X => dx.abs(),
            WaveMotion::Y => dy.abs(),
            WaveMotion::XY => dx.hypot(dy),
        };
        let mut x = dist - off;
        if repeat {
            // Wrap symmetrically into [-w, w) with period 2w.
            x = (x + w).rem_euclid(period) - w;
        }
        if x.abs() >= w {
            out.push(0.0);
        } else {
            let nx = NARROWNESS * x;
            out.push(h * ((-(nx * nx)).exp() - edge_val));
        }
    }
    Ok(out)
}
