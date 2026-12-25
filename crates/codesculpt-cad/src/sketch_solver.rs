//! Pure-Rust 2D parametric sketch constraint solver (upstream #883).
//!
//! Solves named 2D entities (points, circles, centred rectangles) under driving and reference
//! constraints (`fix_x`, `fix_y`, `horizontal`, `vertical`, `coincident`, `distance`,
//! `distance_x`, `distance_y`, `symmetric_x`, `symmetric_y`, `equal_radius`, `radius`,
//! `tangent_circles`) with damped Gauss-Newton (Levenberg-Marquardt) steps, and reports:
//! - solved coordinates and radii,
//! - the remaining `degrees_of_freedom` (free variables minus the Jacobian rank),
//! - `conflicting_constraints` when over-constrained, leaving the input entities untouched,
//! - measured values of non-driving (`driving = false`) reference dimensions.
#![warn(missing_docs)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Most free variables (unfixed coordinates, radii and sizes) one sketch may have.
pub const MAX_SKETCH_VARIABLES: usize = 256;
/// Most constraints one sketch may have.
pub const MAX_SKETCH_CONSTRAINTS: usize = 512;

/// A point on a named entity: its centre, or for a rect an edge midpoint or corner.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityRef {
    /// Id of the referenced entity.
    pub entity: String,
    /// Anchor on a rect: `center` (default), `left`, `right`, `bottom`, `top`, `bottom_left`,
    /// `bottom_right`, `top_left` or `top_right`. Points and circles only take `center`.
    #[serde(default)]
    pub anchor: Option<String>,
}

/// Named 2D sketch entity. Its numbers are the starting guess; `fixed*` flags pin them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SketchEntity {
    /// A point at `(x, y)`.
    Point {
        /// Entity id, unique in the sketch.
        id: String,
        /// X coordinate.
        x: f64,
        /// Y coordinate.
        y: f64,
        /// Pin both coordinates.
        #[serde(default)]
        fixed: bool,
    },
    /// A circle centred at `(x, y)` with radius `r`.
    Circle {
        /// Entity id, unique in the sketch.
        id: String,
        /// Centre X.
        x: f64,
        /// Centre Y.
        y: f64,
        /// Radius.
        r: f64,
        /// Pin the centre.
        #[serde(default)]
        fixed_center: bool,
        /// Pin the radius.
        #[serde(default)]
        fixed_radius: bool,
    },
    /// An axis-aligned rectangle centred at `(cx, cy)`, `w` wide and `h` high.
    Rect {
        /// Entity id, unique in the sketch.
        id: String,
        /// Centre X.
        cx: f64,
        /// Centre Y.
        cy: f64,
        /// Width (X size).
        w: f64,
        /// Height (Y size).
        h: f64,
        /// Pin the centre.
        #[serde(default)]
        fixed_center: bool,
        /// Pin the width and height.
        #[serde(default)]
        fixed_size: bool,
    },
}

impl SketchEntity {
    /// The entity id.
    pub fn id(&self) -> &str {
        match self {
            Self::Point { id, .. } | Self::Circle { id, .. } | Self::Rect { id, .. } => id,
        }
    }
}

fn default_true() -> bool {
    true
}

/// Named 2D geometric or dimensional constraint. Every kind takes `driving` (default `true`);
/// a non-driving constraint does not act on the sketch and is measured instead (a reference
/// dimension, reported under its `name`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SketchConstraint {
    /// `x(target) == value`.
    FixX {
        /// Constraint name, used in reports.
        name: String,
        /// Constrained point.
        target: EntityRef,
        /// Required X.
        value: f64,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// `y(target) == value`.
    FixY {
        /// Constraint name, used in reports.
        name: String,
        /// Constrained point.
        target: EntityRef,
        /// Required Y.
        value: f64,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// `y(a) == y(b)`.
    Horizontal {
        /// Constraint name, used in reports.
        name: String,
        /// First point.
        a: EntityRef,
        /// Second point.
        b: EntityRef,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// `x(a) == x(b)`.
    Vertical {
        /// Constraint name, used in reports.
        name: String,
        /// First point.
        a: EntityRef,
        /// Second point.
        b: EntityRef,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// `a` and `b` are the same point.
    Coincident {
        /// Constraint name, used in reports.
        name: String,
        /// First point.
        a: EntityRef,
        /// Second point.
        b: EntityRef,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// Straight-line distance `|b - a| == value`.
    Distance {
        /// Constraint name, used in reports.
        name: String,
        /// First point.
        a: EntityRef,
        /// Second point.
        b: EntityRef,
        /// Required distance.
        value: f64,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// X distance: `x(b) - x(a) == value` when `signed`, else `|x(b) - x(a)| == value`.
    DistanceX {
        /// Constraint name, used in reports.
        name: String,
        /// First point.
        a: EntityRef,
        /// Second point.
        b: EntityRef,
        /// Required distance.
        value: f64,
        /// Signed (default) or absolute distance.
        #[serde(default = "default_true")]
        signed: bool,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// Y distance: `y(b) - y(a) == value` when `signed`, else `|y(b) - y(a)| == value`.
    DistanceY {
        /// Constraint name, used in reports.
        name: String,
        /// First point.
        a: EntityRef,
        /// Second point.
        b: EntityRef,
        /// Required distance.
        value: f64,
        /// Signed (default) or absolute distance.
        #[serde(default = "default_true")]
        signed: bool,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// `a` and `b` mirror each other across the vertical line `x = axis_x`.
    SymmetricX {
        /// Constraint name, used in reports.
        name: String,
        /// First point.
        a: EntityRef,
        /// Second point.
        b: EntityRef,
        /// X of the mirror line (default 0).
        #[serde(default)]
        axis_x: f64,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// `a` and `b` mirror each other across the horizontal line `y = axis_y`.
    SymmetricY {
        /// Constraint name, used in reports.
        name: String,
        /// First point.
        a: EntityRef,
        /// Second point.
        b: EntityRef,
        /// Y of the mirror line (default 0).
        #[serde(default)]
        axis_y: f64,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// Circles `a` and `b` have the same radius.
    EqualRadius {
        /// Constraint name, used in reports.
        name: String,
        /// First circle id.
        a: String,
        /// Second circle id.
        b: String,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// Circle `circle` has radius `value`.
    Radius {
        /// Constraint name, used in reports.
        name: String,
        /// Circle id.
        circle: String,
        /// Required radius.
        value: f64,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
    /// Circles `a` and `b` touch: outside each other, or one inside the other when `internal`.
    TangentCircles {
        /// Constraint name, used in reports.
        name: String,
        /// First circle id.
        a: String,
        /// Second circle id.
        b: String,
        /// Internal tangency (centre distance `|ra - rb|`) instead of external (`ra + rb`).
        #[serde(default)]
        internal: bool,
        /// Acts on the sketch (`true`) or is only measured (`false`).
        #[serde(default = "default_true")]
        driving: bool,
    },
}

impl SketchConstraint {
    /// The constraint name.
    pub fn name(&self) -> &str {
        match self {
            Self::FixX { name, .. }
            | Self::FixY { name, .. }
            | Self::Horizontal { name, .. }
            | Self::Vertical { name, .. }
            | Self::Coincident { name, .. }
            | Self::Distance { name, .. }
            | Self::DistanceX { name, .. }
            | Self::DistanceY { name, .. }
            | Self::SymmetricX { name, .. }
            | Self::SymmetricY { name, .. }
            | Self::EqualRadius { name, .. }
            | Self::Radius { name, .. }
            | Self::TangentCircles { name, .. } => name,
        }
    }

    /// Whether the constraint acts on the sketch (`false`: a measured reference dimension).
    pub fn is_driving(&self) -> bool {
        match self {
            Self::FixX { driving, .. }
            | Self::FixY { driving, .. }
            | Self::Horizontal { driving, .. }
            | Self::Vertical { driving, .. }
            | Self::Coincident { driving, .. }
            | Self::Distance { driving, .. }
            | Self::DistanceX { driving, .. }
            | Self::DistanceY { driving, .. }
            | Self::SymmetricX { driving, .. }
            | Self::SymmetricY { driving, .. }
            | Self::EqualRadius { driving, .. }
            | Self::Radius { driving, .. }
            | Self::TangentCircles { driving, .. } => *driving,
        }
    }

    /// The numeric parameters of the constraint (for input validation).
    fn numbers(&self) -> &[f64] {
        match self {
            Self::FixX { value, .. }
            | Self::FixY { value, .. }
            | Self::Distance { value, .. }
            | Self::DistanceX { value, .. }
            | Self::DistanceY { value, .. }
            | Self::Radius { value, .. } => std::slice::from_ref(value),
            Self::SymmetricX { axis_x, .. } => std::slice::from_ref(axis_x),
            Self::SymmetricY { axis_y, .. } => std::slice::from_ref(axis_y),
            Self::Horizontal { .. }
            | Self::Vertical { .. }
            | Self::Coincident { .. }
            | Self::EqualRadius { .. }
            | Self::TangentCircles { .. } => &[],
        }
    }
}

/// Complete 2D sketch passed to [`solve_sketch`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SketchSpec {
    /// Entities with their starting values.
    pub entities: Vec<SketchEntity>,
    /// Driving constraints and reference dimensions.
    pub constraints: Vec<SketchConstraint>,
}

/// Constraint status of a solved sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SketchStatus {
    /// Every driving constraint holds and no degree of freedom is left.
    FullyConstrained,
    /// Every driving constraint holds but some entities can still move.
    UnderConstrained,
    /// The driving constraints cannot all hold at once.
    Conflicting,
}

/// Result of [`solve_sketch`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SketchSolveResult {
    /// Fully constrained, under-constrained or conflicting.
    pub status: SketchStatus,
    /// Whether every driving residual is within `1e-5`.
    pub converged: bool,
    /// Free variables minus the Jacobian rank: how many independent ways the sketch can move.
    pub degrees_of_freedom: usize,
    /// Number of unfixed scalar values.
    pub free_variables: usize,
    /// Numerical rank of the driving-constraint Jacobian at the solution.
    pub jacobian_rank: usize,
    /// Largest absolute driving-constraint residual.
    pub max_residual: f64,
    /// Solver iterations used.
    pub iterations: usize,
    /// Solved entities, in input order (the input entities unchanged when conflicting).
    pub entities: Vec<SketchEntity>,
    /// Measured value of each non-driving constraint, by name.
    pub reference_dimensions: BTreeMap<String, f64>,
    /// Names of the driving constraints left unsatisfied (empty unless conflicting).
    pub conflicting_constraints: Vec<String>,
}

#[derive(Clone, Copy)]
enum Slot {
    Fixed(f64),
    Var(usize),
}

impl Slot {
    fn get(self, vars: &[f64]) -> f64 {
        match self {
            Self::Fixed(v) => v,
            Self::Var(i) => vars[i],
        }
    }
}

enum EntitySlots {
    Point { x: Slot, y: Slot },
    Circle { x: Slot, y: Slot, r: Slot },
    Rect { cx: Slot, cy: Slot, w: Slot, h: Slot },
}

fn eval_ref_xy(
    map: &BTreeMap<String, EntitySlots>,
    r: &EntityRef,
    vars: &[f64],
) -> std::result::Result<(f64, f64), String> {
    let ent = map
        .get(&r.entity)
        .ok_or_else(|| format!("unknown sketch entity '{}'", r.entity))?;
    match ent {
        EntitySlots::Point { x, y } | EntitySlots::Circle { x, y, .. } => match r.anchor.as_deref() {
            None | Some("center") => Ok((x.get(vars), y.get(vars))),
            Some(other) => Err(format!(
                "anchor '{other}' on '{}': only rect anchors name edges or corners; points and circles take 'center' or no anchor",
                r.entity
            )),
        },
        EntitySlots::Rect { cx, cy, w, h } => {
            let (cxv, cyv, wv, hv) = (cx.get(vars), cy.get(vars), w.get(vars), h.get(vars));
            match r.anchor.as_deref().unwrap_or("center") {
                "center" => Ok((cxv, cyv)),
                "left" => Ok((cxv - 0.5 * wv, cyv)),
                "right" => Ok((cxv + 0.5 * wv, cyv)),
                "bottom" => Ok((cxv, cyv - 0.5 * hv)),
                "top" => Ok((cxv, cyv + 0.5 * hv)),
                "bottom_left" => Ok((cxv - 0.5 * wv, cyv - 0.5 * hv)),
                "bottom_right" => Ok((cxv + 0.5 * wv, cyv - 0.5 * hv)),
                "top_left" => Ok((cxv - 0.5 * wv, cyv + 0.5 * hv)),
                "top_right" => Ok((cxv + 0.5 * wv, cyv + 0.5 * hv)),
                other => Err(format!(
                    "unknown anchor '{other}' on rect '{}' (expected center, left, right, bottom, top, bottom_left, bottom_right, top_left or top_right)",
                    r.entity
                )),
            }
        }
    }
}

fn eval_circle_r(
    map: &BTreeMap<String, EntitySlots>,
    id: &str,
    vars: &[f64],
) -> std::result::Result<f64, String> {
    match map.get(id) {
        Some(EntitySlots::Circle { r, .. }) => Ok(r.get(vars)),
        Some(_) => Err(format!("entity '{id}' is not a circle")),
        None => Err(format!("unknown circle entity '{id}'")),
    }
}

fn eval_constraint_residuals(
    c: &SketchConstraint,
    map: &BTreeMap<String, EntitySlots>,
    vars: &[f64],
    out: &mut Vec<f64>,
) -> std::result::Result<(), String> {
    match c {
        SketchConstraint::FixX { target, value, .. } => {
            let (x, _) = eval_ref_xy(map, target, vars)?;
            out.push(x - value);
        }
        SketchConstraint::FixY { target, value, .. } => {
            let (_, y) = eval_ref_xy(map, target, vars)?;
            out.push(y - value);
        }
        SketchConstraint::Horizontal { a, b, .. } => {
            let (_, ya) = eval_ref_xy(map, a, vars)?;
            let (_, yb) = eval_ref_xy(map, b, vars)?;
            out.push(ya - yb);
        }
        SketchConstraint::Vertical { a, b, .. } => {
            let (xa, _) = eval_ref_xy(map, a, vars)?;
            let (xb, _) = eval_ref_xy(map, b, vars)?;
            out.push(xa - xb);
        }
        SketchConstraint::Coincident { a, b, .. } => {
            let (xa, ya) = eval_ref_xy(map, a, vars)?;
            let (xb, yb) = eval_ref_xy(map, b, vars)?;
            out.push(xa - xb);
            out.push(ya - yb);
        }
        SketchConstraint::Distance { a, b, value, .. } => {
            let (xa, ya) = eval_ref_xy(map, a, vars)?;
            let (xb, yb) = eval_ref_xy(map, b, vars)?;
            out.push((xb - xa).hypot(yb - ya) - value);
        }
        SketchConstraint::DistanceX {
            a,
            b,
            value,
            signed,
            ..
        } => {
            let (xa, _) = eval_ref_xy(map, a, vars)?;
            let (xb, _) = eval_ref_xy(map, b, vars)?;
            if *signed {
                out.push((xb - xa) - value);
            } else {
                out.push((xb - xa).abs() - value);
            }
        }
        SketchConstraint::DistanceY {
            a,
            b,
            value,
            signed,
            ..
        } => {
            let (_, ya) = eval_ref_xy(map, a, vars)?;
            let (_, yb) = eval_ref_xy(map, b, vars)?;
            if *signed {
                out.push((yb - ya) - value);
            } else {
                out.push((yb - ya).abs() - value);
            }
        }
        SketchConstraint::SymmetricX {
            a, b, axis_x, ..
        } => {
            let (xa, ya) = eval_ref_xy(map, a, vars)?;
            let (xb, yb) = eval_ref_xy(map, b, vars)?;
            out.push(0.5 * (xa + xb) - axis_x);
            out.push(ya - yb);
        }
        SketchConstraint::SymmetricY {
            a, b, axis_y, ..
        } => {
            let (xa, ya) = eval_ref_xy(map, a, vars)?;
            let (xb, yb) = eval_ref_xy(map, b, vars)?;
            out.push(0.5 * (ya + yb) - axis_y);
            out.push(xa - xb);
        }
        SketchConstraint::EqualRadius { a, b, .. } => {
            let ra = eval_circle_r(map, a, vars)?;
            let rb = eval_circle_r(map, b, vars)?;
            out.push(ra - rb);
        }
        SketchConstraint::Radius { circle, value, .. } => {
            let r = eval_circle_r(map, circle, vars)?;
            out.push(r - value);
        }
        SketchConstraint::TangentCircles {
            a, b, internal, ..
        } => {
            let ra_ref = EntityRef {
                entity: a.clone(),
                anchor: None,
            };
            let rb_ref = EntityRef {
                entity: b.clone(),
                anchor: None,
            };
            let (xa, ya) = eval_ref_xy(map, &ra_ref, vars)?;
            let (xb, yb) = eval_ref_xy(map, &rb_ref, vars)?;
            let ra = eval_circle_r(map, a, vars)?;
            let rb = eval_circle_r(map, b, vars)?;
            let target = if *internal { (ra - rb).abs() } else { ra + rb };
            out.push((xb - xa).hypot(yb - ya) - target);
        }
    }
    Ok(())
}

fn measure_reference_value(
    c: &SketchConstraint,
    map: &BTreeMap<String, EntitySlots>,
    vars: &[f64],
) -> std::result::Result<f64, String> {
    match c {
        SketchConstraint::FixX { target, .. } => Ok(eval_ref_xy(map, target, vars)?.0),
        SketchConstraint::FixY { target, .. } => Ok(eval_ref_xy(map, target, vars)?.1),
        SketchConstraint::Distance { a, b, .. } => {
            let (xa, ya) = eval_ref_xy(map, a, vars)?;
            let (xb, yb) = eval_ref_xy(map, b, vars)?;
            Ok((xb - xa).hypot(yb - ya))
        }
        SketchConstraint::DistanceX { a, b, signed, .. } => {
            let (xa, _) = eval_ref_xy(map, a, vars)?;
            let (xb, _) = eval_ref_xy(map, b, vars)?;
            Ok(if *signed { xb - xa } else { (xb - xa).abs() })
        }
        SketchConstraint::DistanceY { a, b, signed, .. } => {
            let (_, ya) = eval_ref_xy(map, a, vars)?;
            let (_, yb) = eval_ref_xy(map, b, vars)?;
            Ok(if *signed { yb - ya } else { (yb - ya).abs() })
        }
        SketchConstraint::Radius { circle, .. } => eval_circle_r(map, circle, vars),
        _ => {
            let mut r = Vec::new();
            eval_constraint_residuals(c, map, vars, &mut r)?;
            Ok(r.into_iter().map(f64::abs).fold(0.0_f64, f64::max))
        }
    }
}

fn solve_linear_system(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for col in 0..n {
        let mut piv = col;
        let mut best = a[col][col].abs();
        for (row, r_vals) in a.iter().enumerate().skip(col + 1) {
            let v = r_vals[col].abs();
            if v > best {
                best = v;
                piv = row;
            }
        }
        if best < 1e-14 {
            return None;
        }
        if piv != col {
            a.swap(col, piv);
            b.swap(col, piv);
        }
        let diag = a[col][col];
        for row in (col + 1)..n {
            let f = a[row][col] / diag;
            if f == 0.0 {
                continue;
            }
            for k in col..n {
                a[row][k] -= f * a[col][k];
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = vec![0.0; n];
    for row in (0..n).rev() {
        let mut s = b[row];
        for k in (row + 1)..n {
            s -= a[row][k] * x[k];
        }
        x[row] = s / a[row][row];
    }
    Some(x)
}

/// Compute numerical rank of an `m x n` Jacobian via column-pivoted Gaussian elimination.
fn matrix_rank(mut mat: Vec<Vec<f64>>, tol: f64) -> usize {
    if mat.is_empty() || mat[0].is_empty() {
        return 0;
    }
    let m = mat.len();
    let n = mat[0].len();
    let mut rank = 0usize;
    for col in 0..n {
        if rank >= m {
            break;
        }
        let mut piv = rank;
        let mut best = mat[rank][col].abs();
        for (r, row) in mat.iter().enumerate().skip(rank + 1) {
            let v = row[col].abs();
            if v > best {
                best = v;
                piv = r;
            }
        }
        if best <= tol {
            continue;
        }
        mat.swap(rank, piv);
        let diag = mat[rank][col];
        for r in (rank + 1)..m {
            let f = mat[r][col] / diag;
            for k in col..n {
                mat[r][k] -= f * mat[rank][k];
            }
        }
        rank += 1;
    }
    rank
}

/// Check sizes and numbers before solving: the solver's work grows with the cube of the variable
/// count, and a NaN would silently poison every residual.
fn validate_spec(spec: &SketchSpec) -> crate::Result<()> {
    let bad = |msg: String| Err(crate::CadError::InvalidOption(msg));
    if spec.constraints.len() > MAX_SKETCH_CONSTRAINTS {
        return bad(format!(
            "sketch has {} constraints (limit {MAX_SKETCH_CONSTRAINTS}); split it into smaller sketches",
            spec.constraints.len()
        ));
    }
    let mut free = 0usize;
    for ent in &spec.entities {
        let (nums, unfixed): (Vec<f64>, usize) = match ent {
            SketchEntity::Point { x, y, fixed, .. } => (vec![*x, *y], if *fixed { 0 } else { 2 }),
            SketchEntity::Circle { x, y, r, fixed_center, fixed_radius, .. } => {
                if *r < 0.0 {
                    return bad(format!("circle '{}' has a negative radius {r}", ent.id()));
                }
                (vec![*x, *y, *r], usize::from(!fixed_center) * 2 + usize::from(!fixed_radius))
            }
            SketchEntity::Rect { cx, cy, w, h, fixed_center, fixed_size, .. } => {
                (vec![*cx, *cy, *w, *h], usize::from(!fixed_center) * 2 + usize::from(!fixed_size) * 2)
            }
        };
        if nums.iter().any(|v| !v.is_finite()) {
            return bad(format!("sketch entity '{}' has a non-finite number", ent.id()));
        }
        free += unfixed;
    }
    if free > MAX_SKETCH_VARIABLES {
        return bad(format!(
            "sketch has {free} free variables (limit {MAX_SKETCH_VARIABLES}); fix some entities or split the sketch"
        ));
    }
    for c in &spec.constraints {
        if c.numbers().iter().any(|v| !v.is_finite()) {
            return bad(format!("sketch constraint '{}' has a non-finite value", c.name()));
        }
    }
    Ok(())
}

/// Solve a 2D parametric sketch, returning the solved entities, the degrees of freedom left and
/// any conflicting constraints (upstream #883).
///
/// Errors (as [`crate::CadError::InvalidOption`]) on a duplicate entity id, an unknown entity or
/// anchor, a radius constraint on a non-circle, a non-finite number, a negative circle radius,
/// more than [`MAX_SKETCH_CONSTRAINTS`] constraints or more than [`MAX_SKETCH_VARIABLES`] free
/// variables. Over-constrained sketches are not errors: they come back as
/// [`SketchStatus::Conflicting`] with the unsatisfied constraint names.
pub fn solve_sketch(spec: &SketchSpec) -> crate::Result<SketchSolveResult> {
    validate_spec(spec)?;
    let mut vars: Vec<f64> = Vec::new();
    let mut slots: BTreeMap<String, EntitySlots> = BTreeMap::new();
    let mut alloc = |val: f64, fixed: bool| -> Slot {
        if fixed {
            Slot::Fixed(val)
        } else {
            let idx = vars.len();
            vars.push(val);
            Slot::Var(idx)
        }
    };

    for ent in &spec.entities {
        if slots.contains_key(ent.id()) {
            return Err(crate::CadError::InvalidOption(format!(
                "duplicate sketch entity id '{}'",
                ent.id()
            )));
        }
        let es = match ent {
            SketchEntity::Point { x, y, fixed, .. } => EntitySlots::Point {
                x: alloc(*x, *fixed),
                y: alloc(*y, *fixed),
            },
            SketchEntity::Circle {
                x,
                y,
                r,
                fixed_center,
                fixed_radius,
                ..
            } => EntitySlots::Circle {
                x: alloc(*x, *fixed_center),
                y: alloc(*y, *fixed_center),
                r: alloc(*r, *fixed_radius),
            },
            SketchEntity::Rect {
                cx,
                cy,
                w,
                h,
                fixed_center,
                fixed_size,
                ..
            } => EntitySlots::Rect {
                cx: alloc(*cx, *fixed_center),
                cy: alloc(*cy, *fixed_center),
                w: alloc(*w, *fixed_size),
                h: alloc(*h, *fixed_size),
            },
        };
        slots.insert(ent.id().to_string(), es);
    }

    let driving: Vec<&SketchConstraint> = spec
        .constraints
        .iter()
        .filter(|c| c.is_driving())
        .collect();

    let eval_all = |x: &[f64]| -> std::result::Result<(Vec<f64>, Vec<String>), String> {
        let mut r = Vec::new();
        let mut names = Vec::new();
        for c in &driving {
            let before = r.len();
            eval_constraint_residuals(c, &slots, x, &mut r)?;
            for _ in before..r.len() {
                names.push(c.name().to_string());
            }
        }
        Ok((r, names))
    };

    let n = vars.len();
    let (mut res, row_names) = eval_all(&vars).map_err(crate::CadError::InvalidOption)?;
    let m = res.len();
    let mut lambda = 1e-6_f64;
    let mut iterations = 0usize;
    let tol = 1e-7_f64;

    let build_jacobian = |x: &[f64]| -> std::result::Result<Vec<Vec<f64>>, String> {
        let mut jac = vec![vec![0.0; n]; m];
        let mut xp = x.to_vec();
        let mut xm = x.to_vec();
        for j in 0..n {
            let h = 1e-6 * (1.0 + x[j].abs());
            xp[j] = x[j] + h;
            xm[j] = x[j] - h;
            let (rp, _) = eval_all(&xp)?;
            let (rm, _) = eval_all(&xm)?;
            xp[j] = x[j];
            xm[j] = x[j];
            for i in 0..m {
                jac[i][j] = (rp[i] - rm[i]) / (2.0 * h);
            }
        }
        Ok(jac)
    };

    if n > 0 && m > 0 {
        for iter in 1..=80 {
            iterations = iter;
            let max_r = res.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
            if max_r < tol {
                break;
            }
            let jac = build_jacobian(&vars).map_err(crate::CadError::InvalidOption)?;
            // Normal equations: (J^T J + lambda I) dx = -J^T r
            let mut jtj = vec![vec![0.0; n]; n];
            let mut jtr = vec![0.0; n];
            for i in 0..m {
                for j in 0..n {
                    let jij = jac[i][j];
                    jtr[j] -= jij * res[i];
                    for k in j..n {
                        jtj[j][k] += jij * jac[i][k];
                    }
                }
            }
            for j in 0..n {
                for k in 0..j {
                    jtj[j][k] = jtj[k][j];
                }
                jtj[j][j] += lambda * (1.0 + jtj[j][j]);
            }
            let cur_cost: f64 = res.iter().map(|v| v * v).sum();
            if let Some(dx) = solve_linear_system(jtj, jtr) {
                let step_norm: f64 = dx.iter().map(|v| v * v).sum::<f64>().sqrt();
                let cand: Vec<f64> = vars.iter().zip(&dx).map(|(v, d)| v + d).collect();
                let (cand_res, _) = eval_all(&cand).map_err(crate::CadError::InvalidOption)?;
                let cand_cost: f64 = cand_res.iter().map(|v| v * v).sum();
                if cand_cost < cur_cost {
                    vars = cand;
                    res = cand_res;
                    lambda = (lambda * 0.3).max(1e-12);
                    if step_norm < 1e-11 {
                        break;
                    }
                } else {
                    lambda = (lambda * 5.0).min(1e6);
                }
            } else {
                lambda = (lambda * 10.0).min(1e6);
            }
        }
    }

    let max_residual = res.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let converged = max_residual <= 1e-5;
    let jac = if n > 0 && m > 0 {
        build_jacobian(&vars).map_err(crate::CadError::InvalidOption)?
    } else {
        Vec::new()
    };
    let jacobian_rank = matrix_rank(jac, 1e-6);
    let degrees_of_freedom = n.saturating_sub(jacobian_rank);

    let mut conflicting_constraints = Vec::new();
    if !converged {
        for (val, name) in res.iter().zip(&row_names) {
            if val.abs() > 1e-5 && !conflicting_constraints.contains(name) {
                conflicting_constraints.push(name.clone());
            }
        }
    }

    let status = if !converged {
        SketchStatus::Conflicting
    } else if degrees_of_freedom == 0 {
        SketchStatus::FullyConstrained
    } else {
        SketchStatus::UnderConstrained
    };

    let mut reference_dimensions = BTreeMap::new();
    for c in &spec.constraints {
        if !c.is_driving() {
            let v = measure_reference_value(c, &slots, &vars)
                .map_err(crate::CadError::InvalidOption)?;
            reference_dimensions.insert(c.name().to_string(), v);
        }
    }

    // Reconstruct solved entities (if conflicting, keep the caller's original entities intact).
    let solved_entities = if converged {
        spec.entities
            .iter()
            .map(|ent| match (ent, slots.get(ent.id())) {
                (SketchEntity::Point { id, fixed, .. }, Some(EntitySlots::Point { x, y })) => {
                    SketchEntity::Point {
                        id: id.clone(),
                        x: x.get(&vars),
                        y: y.get(&vars),
                        fixed: *fixed,
                    }
                }
                (
                    SketchEntity::Circle {
                        id,
                        fixed_center,
                        fixed_radius,
                        ..
                    },
                    Some(EntitySlots::Circle { x, y, r }),
                ) => SketchEntity::Circle {
                    id: id.clone(),
                    x: x.get(&vars),
                    y: y.get(&vars),
                    r: r.get(&vars),
                    fixed_center: *fixed_center,
                    fixed_radius: *fixed_radius,
                },
                (
                    SketchEntity::Rect {
                        id,
                        fixed_center,
                        fixed_size,
                        ..
                    },
                    Some(EntitySlots::Rect { cx, cy, w, h }),
                ) => SketchEntity::Rect {
                    id: id.clone(),
                    cx: cx.get(&vars),
                    cy: cy.get(&vars),
                    w: w.get(&vars),
                    h: h.get(&vars),
                    fixed_center: *fixed_center,
                    fixed_size: *fixed_size,
                },
                (orig, _) => orig.clone(),
            })
            .collect()
    } else {
        spec.entities.clone()
    };

    Ok(SketchSolveResult {
        status,
        converged,
        degrees_of_freedom,
        free_variables: n,
        jacobian_rank,
        max_residual,
        iterations,
        entities: solved_entities,
        reference_dimensions,
        conflicting_constraints,
    })
}
