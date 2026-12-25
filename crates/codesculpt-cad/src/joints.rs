//! Assembly joints (`rigid`, `revolute`, `slider`) and kinematic motion-envelope checks
//! driven from named local frames (upstream #885).
#![warn(missing_docs)]

use crate::{CadError, Result};
use codesculpt_core::math::Vec3;
use codesculpt_core::PolyMesh;
use serde::{Deserialize, Serialize};

/// Named local coordinate frame attached to a host or child part (e.g., hinge bore axis,
/// guide rail axis, or mounting face).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JointFrame {
    /// Frame name, used in reports.
    pub name: String,
    /// Part the frame belongs to.
    pub part: String,
    /// Frame origin in that part's coordinates (e.g. a point on a hinge bore axis).
    pub origin: [f64; 3],
    /// Joint axis (frame Z): the hinge axis of a revolute joint, the travel of a slider.
    pub axis: [f64; 3],
    /// Preferred frame X, projected square to `axis` (default `[1, 0, 0]`).
    #[serde(default = "default_ref_dir")]
    pub ref_dir: [f64; 3],
}

fn default_ref_dir() -> [f64; 3] {
    [1.0, 0.0, 0.0]
}

impl JointFrame {
    fn orthonormal_basis(&self) -> Result<(Vec3, Vec3, Vec3, Vec3)> {
        let o = Vec3::new(self.origin[0], self.origin[1], self.origin[2]);
        let a_raw = Vec3::new(self.axis[0], self.axis[1], self.axis[2]);
        if a_raw.len_sq() < 1e-18 {
            return Err(CadError::InvalidOption(format!(
                "joint frame '{}' has zero axis",
                self.name
            )));
        }
        let z = a_raw.normalized();
        let pref = Vec3::new(self.ref_dir[0], self.ref_dir[1], self.ref_dir[2]);
        let x = codesculpt_core::analytic::ortho_ref_dir(z, Some(pref));
        let y = z.cross(x).normalized();
        Ok((o, x, y, z))
    }
}

/// Supported kinematic joint kinds with explicit travel limits.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JointKind {
    /// No motion: the child frame sits on the host frame.
    Rigid,
    /// Rotation about the host axis, in degrees within `[min_deg, max_deg]`.
    Revolute {
        /// Lowest allowed angle (degrees).
        min_deg: f64,
        /// Highest allowed angle (degrees).
        max_deg: f64,
    },
    /// Travel along the host axis, in model units within `[min_dist, max_dist]`.
    Slider {
        /// Lowest allowed travel.
        min_dist: f64,
        /// Highest allowed travel.
        max_dist: f64,
    },
}

/// A named assembly joint constraining `child` to `host`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JointSpec {
    /// Joint name, used in reports.
    pub name: String,
    /// Frame on the fixed (host) part.
    pub host: JointFrame,
    /// Frame on the moving (child) part, brought onto `host`.
    pub child: JointFrame,
    /// Motion type and travel limits.
    pub kind: JointKind,
}

/// Result of sweeping a joint through a motion range and checking clearance against obstacles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JointMotionReport {
    /// Joint name.
    pub joint: String,
    /// `true` when the sweep stays within the travel limits and every pose keeps the clearance.
    pub clear: bool,
    /// `true` when the requested sweep leaves the joint's travel limits.
    pub limit_exceeded: bool,
    /// What limit the sweep breaks, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_violation: Option<String>,
    /// Number of poses checked (`steps + 1`).
    pub steps_evaluated: usize,
    /// Smallest clearance to any obstacle over the sweep (negative when they intersect).
    pub min_clearance: f64,
    /// Joint value (degrees or travel) at the smallest clearance.
    pub worst_value: f64,
    /// First joint value whose clearance falls below the tolerance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_failing_value: Option<f64>,
    /// Obstacle hit at `first_failing_value`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colliding_obstacle: Option<String>,
    /// Obstacles named as bearing parts, so their expected contact was not counted.
    pub bearing_contacts_ignored: Vec<String>,
    /// One-line human summary.
    pub summary: String,
}

fn rotate_around_unit_axis(v: Vec3, axis: Vec3, rad: f64) -> Vec3 {
    let (s, c) = rad.sin_cos();
    v * c + axis.cross(v) * s + axis * (axis.dot(v) * (1.0 - c))
}

/// Rigidly place `moving` so the `child` frame lands on the `host` frame, then apply the joint
/// value (`dof_value` in degrees for `Revolute`, model length units for `Slider`, ignored for
/// `Rigid`). Analytic surface records move with the mesh.
///
/// Errors on a non-finite `dof_value` and a frame with a zero axis. Travel limits are not
/// checked here (see [`evaluate_joint_motion`]).
pub fn place_by_joint(
    moving: &PolyMesh,
    host: &JointFrame,
    child: &JointFrame,
    kind: &JointKind,
    dof_value: f64,
) -> Result<PolyMesh> {
    if !dof_value.is_finite() {
        return Err(CadError::InvalidOption(
            "joint DOF value must be finite".into(),
        ));
    }
    let (ho, hx, hy, hz) = host.orthonormal_basis()?;
    let (co, cx, cy, cz) = child.orthonormal_basis()?;

    let (deg, slide) = match *kind {
        JointKind::Rigid => (0.0, 0.0),
        JointKind::Revolute { .. } => (dof_value, 0.0),
        JointKind::Slider { .. } => (0.0, dof_value),
    };
    let rad = deg.to_radians();

    // Linear part: child frame axes onto the host frame axes, then the joint rotation about the
    // host axis. Its images of the unit axes are the columns of the placement rotation.
    let map_dir = |d: Vec3| -> Vec3 {
        let aligned = hx * d.dot(cx) + hy * d.dot(cy) + hz * d.dot(cz);
        rotate_around_unit_axis(aligned, hz, rad)
    };
    let cols = [map_dir(Vec3::X), map_dir(Vec3::Y), map_dir(Vec3::Z)];
    // The child origin lands on the host origin, then slides along the host axis.
    let t = ho + hz * slide - (cols[0] * co.x + cols[1] * co.y + cols[2] * co.z);
    let mut out = moving.clone();
    crate::rigid::apply(&mut out, cols, t);
    Ok(out)
}

/// Sweep `joint` from `start` to `end` in `steps` increments (1 to 360) and check clearances
/// against `obstacles`, distinguishing expected bearing contacts (`bearing_parts`) from real
/// obstacle collisions and enforcing the joint's travel limits.
///
/// Errors on non-finite `start`, `end` or `clearance_tol` and a frame with a zero axis; a sweep
/// past the travel limits is not an error but a report with `limit_exceeded`.
#[expect(
    clippy::too_many_arguments,
    reason = "sweep parameters mirror swing_clear/slide_clear directly"
)]
pub fn evaluate_joint_motion(
    moving: &PolyMesh,
    joint: &JointSpec,
    obstacles: &[(String, &PolyMesh)],
    start: f64,
    end: f64,
    steps: usize,
    clearance_tol: f64,
    bearing_parts: &[String],
) -> Result<JointMotionReport> {
    if !start.is_finite() || !end.is_finite() || !clearance_tol.is_finite() {
        return Err(CadError::InvalidOption(
            "joint sweep start, end, and clearance_tol must be finite".into(),
        ));
    }
    let steps = steps.clamp(1, 360);

    // Check travel limits first.
    let (lo, hi) = (start.min(end), start.max(end));
    let limit_violation = match joint.kind {
        JointKind::Rigid => {
            if lo.abs() > 1e-9 || hi.abs() > 1e-9 {
                Some(format!(
                    "rigid joint '{}' cannot travel across [{lo:.2}, {hi:.2}]",
                    joint.name
                ))
            } else {
                None
            }
        }
        JointKind::Revolute { min_deg, max_deg } => {
            if lo < min_deg - 1e-9 || hi > max_deg + 1e-9 {
                Some(format!(
                    "revolute joint '{}' sweep [{lo:.1}°, {hi:.1}°] exceeds limits [{min_deg:.1}°, {max_deg:.1}°]",
                    joint.name
                ))
            } else {
                None
            }
        }
        JointKind::Slider { min_dist, max_dist } => {
            if lo < min_dist - 1e-9 || hi > max_dist + 1e-9 {
                Some(format!(
                    "slider joint '{}' sweep [{lo:.3}, {hi:.3}] exceeds limits [{min_dist:.3}, {max_dist:.3}]",
                    joint.name
                ))
            } else {
                None
            }
        }
    };

    let mut bearing_ignored = Vec::new();
    let mut active_obstacles: Vec<(&str, &PolyMesh)> = Vec::new();
    for (name, mesh) in obstacles {
        if bearing_parts.iter().any(|b| b == name) {
            bearing_ignored.push(name.clone());
        } else {
            active_obstacles.push((name.as_str(), *mesh));
        }
    }

    let mut min_clearance = f64::INFINITY;
    let mut worst_value = start;
    let mut first_failing_value: Option<f64> = None;
    let mut colliding_obstacle: Option<String> = None;

    for i in 0..=steps {
        let t = (i as f64) / (steps as f64);
        let val = start + (end - start) * t;
        let posed = place_by_joint(moving, &joint.host, &joint.child, &joint.kind, val)?;
        for &(obs_name, obs_mesh) in &active_obstacles {
            let rep = codesculpt_core::spatial::clearance(&posed, obs_mesh);
            let c = if rep.intersecting {
                -1e-3
            } else if rep.flush_contact {
                0.0
            } else {
                rep.min_distance
            };
            if c < min_clearance {
                min_clearance = c;
                worst_value = val;
            }
            if c < clearance_tol && first_failing_value.is_none() {
                first_failing_value = Some(val);
                colliding_obstacle = Some(obs_name.to_string());
            }
        }
    }

    if !min_clearance.is_finite() {
        min_clearance = f64::MAX;
    }

    let limit_exceeded = limit_violation.is_some();
    let clear = !limit_exceeded && first_failing_value.is_none();
    let summary = if let Some(ref lv) = limit_violation {
        lv.clone()
    } else if let (Some(fv), Some(ref obs)) = (first_failing_value, &colliding_obstacle) {
        format!(
            "joint '{}' interferes with '{}' at pose {:.2} (min clearance {:.4} < tol {:.4})",
            joint.name, obs, fv, min_clearance, clearance_tol
        )
    } else {
        format!(
            "joint '{}' clear across [{start:.2}, {end:.2}] (min clearance {:.4}, {} bearing contacts ignored)",
            joint.name,
            if min_clearance == f64::MAX { 0.0 } else { min_clearance },
            bearing_ignored.len()
        )
    };

    Ok(JointMotionReport {
        joint: joint.name.clone(),
        clear,
        limit_exceeded,
        limit_violation,
        steps_evaluated: steps + 1,
        min_clearance: if min_clearance == f64::MAX {
            0.0
        } else {
            min_clearance
        },
        worst_value,
        first_failing_value,
        colliding_obstacle,
        bearing_contacts_ignored: bearing_ignored,
        summary,
    })
}
