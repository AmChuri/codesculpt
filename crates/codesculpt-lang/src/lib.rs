//! codesculpt-lang: Parsers and transactional evaluators for CodeSculpt's modeling languages.
//!
//! - `pipeline` (`CodeSculpt-Pipe`, default): Declarative pipe notation
//!   (`name = prim(...) | op(...)`) with named keyword arguments and semantic selectors.
//! - `compact` (`CodeSculpt-DSL`): Positional line-oriented notation
//!   (`new f box 4 2 .4` / `sub f cyl .5 1 @ ...`).

pub mod anim;
mod arrange_ops;
mod bare_expr;
pub mod compact;
mod curve_profile;
pub mod expect;
mod fab_ops;
mod geom_ops;
mod param_ops;
mod pipe_expr;
pub mod pipeline;
mod repair;
mod sketch_ops;
mod stage_ops;

use codesculpt_core::{Observation, Scene, SceneError};
pub use expect::{ExpectCheck, ExpectReport, PrintCheck};
use std::fmt;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

/// Typed error returned by `eval_script_typed`, eliminating string-sniffing at CLI/server boundaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LangError {
    InvariantViolation {
        context: String,
        part: String,
        reason: String,
    },
    Message(String),
    /// A failed `expect()` check in a strict-expect run (`--strict-expect`, MCP `strict_expect`):
    /// the script ran, then was rolled back. Holds the EXPECT lines.
    ExpectFailed(String),
}

impl LangError {
    pub fn from_scene(context: impl Into<String>, err: SceneError) -> Self {
        let context = context.into();
        match err {
            SceneError::InvariantViolation { part, reason } => Self::InvariantViolation {
                context,
                part,
                reason,
            },
            other => Self::Message(format!("{context}: {other}")),
        }
    }

    pub fn is_invariant_violation(&self) -> bool {
        matches!(self, Self::InvariantViolation { .. })
    }

    /// The script evaluated, but a strict-expect run had a failed `expect()` check.
    pub fn is_expect_failure(&self) -> bool {
        matches!(self, Self::ExpectFailed(_))
    }
}

impl fmt::Display for LangError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvariantViolation {
                context,
                part,
                reason,
            } => write!(
                f,
                "{context}: invariant violation on '{part}': {reason} (auto-rolled back)"
            ),
            Self::Message(msg) | Self::ExpectFailed(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for LangError {}

impl From<String> for LangError {
    fn from(s: String) -> Self {
        Self::Message(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Pipe,
    Compact,
}

impl Dialect {
    pub fn parse_name(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "pipe" | "codesculpt-pipe" | "a" | "default" => Ok(Self::Pipe),
            "compact" | "dsl" | "codesculpt-dsl" | "b" => Ok(Self::Compact),
            _ => Err(format!("unknown dialect '{s}' (use 'pipe' or 'compact')")),
        }
    }
}

/// Evaluate a script in the chosen dialect against a Scene, returning a compact Observation.
/// On any error, the Scene is automatically rolled back to its pre-eval state (transactional!).
pub fn eval_script(scene: &mut Scene, dialect: Dialect, src: &str) -> Result<Observation, String> {
    eval_script_typed(scene, dialect, src).map_err(|e| e.to_string())
}

/// Typed variant of [`eval_script`] returning [`LangError`] so callers can distinguish
/// strict invariant violations without substring sniffing.
pub fn eval_script_typed(
    scene: &mut Scene,
    dialect: Dialect,
    src: &str,
) -> Result<Observation, LangError> {
    eval_script_with_unit_typed(scene, dialect, src, None)
}

/// Options of [`eval_script_opts`]. The default is a plain eval: no unit, `expect()` report-only,
/// no print checker.
#[derive(Debug, Clone, Copy, Default)]
pub struct EvalOptions {
    /// Starting unit, applied inside the same undo/rollback boundary as the script.
    pub unit: Option<codesculpt_core::Unit>,
    /// A failed `expect()` check fails the run (rolled back, [`LangError::ExpectFailed`])
    /// instead of only being reported.
    pub strict_expect: bool,
    /// Runs `expect(..., printable=)`. Without it those checks are reported as skipped.
    pub print_check: Option<PrintCheck>,
}

/// Evaluate a script with [`EvalOptions`], returning the observation and the `expect()` results.
/// The observation text ends with the `EXPECT` lines when the script has any `expect()`; a script
/// without one gives the same observation as [`eval_script_typed`].
pub fn eval_script_opts(
    scene: &mut Scene,
    dialect: Dialect,
    src: &str,
    opts: &EvalOptions,
) -> Result<(Observation, ExpectReport), LangError> {
    // Scripts pasted from editors/agents often carry a UTF-8 BOM; it is not geometry.
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    match eval_script_core(scene, dialect, src, opts) {
        Err(LangError::Message(msg)) if dialect == Dialect::Pipe => {
            // The failed transaction already rolled `scene` back to its pre-eval state.
            let base = scene.clone();
            // A fix only has to make the script run: expect() results do not matter, and the
            // print check is too slow for the repair budget.
            let check_opts = EvalOptions { strict_expect: false, print_check: None, ..*opts };
            #[cfg(not(target_arch = "wasm32"))]
            let started = Instant::now();
            Err(LangError::Message(repair::annotate(src, msg, |patched| {
                // Verification re-runs the script; heavy scripts keep the plain error.
                #[cfg(not(target_arch = "wasm32"))]
                if started.elapsed() > REPAIR_TIME_BUDGET {
                    return Err("repair budget spent".to_string());
                }
                let mut scratch = base.clone();
                eval_script_core(&mut scratch, dialect, patched, &check_opts)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })))
        }
        other => other,
    }
}

/// Apply an optional starting unit inside the same undo/rollback boundary as the script.
pub fn eval_script_with_unit(
    scene: &mut Scene,
    dialect: Dialect,
    src: &str,
    unit: Option<codesculpt_core::Unit>,
) -> Result<Observation, String> {
    eval_script_with_unit_typed(scene, dialect, src, unit).map_err(|e| e.to_string())
}

/// Typed variant of [`eval_script_with_unit`] using `Scene::with_transaction`.
///
/// When a CodeSculpt-Pipe script fails, the error gains a verified `; fix: <corrected line>`
/// (see `repair`). Scripts that evaluate today are unaffected: repair runs only on failure.
pub fn eval_script_with_unit_typed(
    scene: &mut Scene,
    dialect: Dialect,
    src: &str,
    unit: Option<codesculpt_core::Unit>,
) -> Result<Observation, LangError> {
    let opts = EvalOptions { unit, ..EvalOptions::default() };
    eval_script_opts(scene, dialect, src, &opts).map(|(obs, _)| obs)
}

/// Wall-clock cap on verifying fixes for one failed eval.
#[cfg(not(target_arch = "wasm32"))]
const REPAIR_TIME_BUDGET: std::time::Duration = std::time::Duration::from_millis(400);

fn eval_script_core(
    scene: &mut Scene,
    dialect: Dialect,
    src: &str,
    opts: &EvalOptions,
) -> Result<(Observation, ExpectReport), LangError> {
    #[cfg(not(target_arch = "wasm32"))]
    let t0 = Instant::now();
    let prev = scene.invariants_map();
    let report = scene.with_transaction(|sc| {
        if let Some(unit) = opts.unit {
            sc.unit = unit;
            sc.unit_set = true;
        }
        sc.take_notes();
        sc.take_warnings();
        // `animate(...)` belongs to this run only, not to later evals of a session
        sc.anim.request = None;
        let report = match dialect {
            Dialect::Pipe => pipeline::eval_pipe_report(sc, src, opts.print_check)?,
            Dialect::Compact => compact::eval_compact(sc, src).map(|()| ExpectReport::default()).map_err(|e| {
                if is_invariant_violation_err(&e) {
                    LangError::InvariantViolation {
                        context: String::new(),
                        part: String::new(),
                        reason: e,
                    }
                } else {
                    LangError::Message(e)
                }
            })?,
        };
        if opts.strict_expect && !report.all_ok() {
            return Err(LangError::ExpectFailed(report.strict_error()));
        }
        Ok(report)
    })?;
    #[cfg(not(target_arch = "wasm32"))]
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    #[cfg(target_arch = "wasm32")]
    let ms = 0.0;
    let mut obs = scene.observe(ms, Some(&prev));
    scene.take_notes();
    scene.take_warnings();
    if dialect == Dialect::Compact {
        // the compact dialect has no param(): nothing of an earlier pipe script is declared now
        scene.params.declared.clear();
    }
    if !scene.params.declared.is_empty() {
        obs.params = scene.params.declared.clone();
        obs.text.push('\n');
        obs.text.push_str(&codesculpt_core::params::params_line(&obs.params));
    }
    if !report.is_empty() {
        obs.text.push('\n');
        obs.text.push_str(&report.text());
    }
    Ok((obs, report))
}

/// Returns true when an `eval_script` error string originated from a strict manifold/invariant
/// violation (`SceneError::InvariantViolation`), so CLIs can exit with the documented code `3`.
pub fn is_invariant_violation_err(err: &str) -> bool {
    err.contains("invariant violation on '")
}

/// Formal GBNF grammar for zero-syntax-error constrained decoding (llama.cpp / XGrammar / vLLM).
pub const SPEC_PIPE_GBNF: &str = include_str!("../../../grammar/codesculpt_pipe.gbnf");

/// Concise reference for CodeSculpt-Pipe (~1,040 o200k tokens).
/// It is part of the MCP `eval` tool description (the four tools are ~1,480 o200k tokens in all), so it
/// stays short; advanced topics load on demand via `spec_topic`.
pub const SPEC_PIPE: &str = r#"CodeSculpt-Pipe (Z-up, watertight, default m; scalars persist):
name = expr | op (multi-line: leading |, trailing op or ( ); _tmp local; del("name"); def f(a=1)=expr; [e for x in xs for y in range(x) if c], (a, b) unpack (a mesh list pipes as its union; add/cut/union([..])); # or line-start // comments; math +-*/ // % sqrt sin cos tan asin acos atan atan2 abs exp log hypot sign pi linspace; a if c else b, < > <= >= == != and or not; list+list, "tile_"+i, xs[i], xs[a:b], a, b = [..], len sum; assert cond[, "msg"] fails the run; last part exports, --scene / scene=true = all parts).
Prims (at=(x,y,z)|[...], z0=Z, rot=(rx,ry,rz)):
box(sx,sy,sz) cyl(r,h,segs=32,axis=z) [6:k*60deg] cone(r0,r1,h,segs=32) sphere(r,segs=32,rings=) icosphere(r,subdiv=1) torus(R,r,segs=32,rings=) pipe(ro,ri,h)
revolve(profile,segs=32) [(r,z) pairs or bezier/spline(...) of them] extrude2d([(x,y),...],z0,z1,holes=) loft([(z,[(x,y),...]),...],t=0) sheet([[(x,y,z),...],...],t=0.02,closed=false) gear(z,m=,h=,bore=radius,helix=)
arc_tube(center=,rx=,rz=,start=-90,end=90,r=) tube([(x,y,z),...],r=) thread(r0,r1,pitch,turns) text3d("T",height=,depth=,font="x.ttf")
Ops (| or op(m,...); add/cut take at=, fillet=r rounds their seam):
add(b,at=) cut(b,at=) intersect(b) mirror(x|y|z) array(n,step) radial(n,r=,axis=z) shell(t,open_top=true) subsurf(levels=1,crease=false)
bevel(edges,w,segs=1) fillet(edges,r) chamfer(edges,w) [vertical|top_rim|bottom_rim|outer_rim|sharp|all] extrude(faces,d) inset(faces,amt,depth=0) [top|bottom|sides|all]
move(x,y,z) rot(rx,ry,rz) scale(sx,sy,sz) align(x|y|z,min|center|max,val) on(base) align_z0(z)
mat(name,color=(r,g,b[,a]),metallic=0,roughness=0.5,alpha=1,emissive=(r,g,b),transmission=0,double_sided=false,map="x.jpg") color(r,g,b[,a]) smooth(angle=35) flat() group(path) inst(p,at=,rot=,group=) units("mm") [m cm mm um in ft] clearance(a,b) section(part,z) features(part)
Check: expect(lid, fits=base, clearance="slip"), expect(p, size=(x,y,z), printable="a1") -> EXPECT n/n ok | FAIL+fix
More: w = param("w", 60, min=40, max=120) + --set w=80; camera("hero") lights("product") world("white"); animate() + t (s), out x.gif
Topics (inspect): maker(pot,tray,lidbox,plaque,star,teardrop,fit,outline,heightmap,trace,lay_flat,arrange,copies,print,lithophane,emboss,split_for_bed,layer_colors,chord_tol,ellipsoid,capsule) deform(solidify,deform,offset,conform,noise) curves(bezier,nurbs,spline,sweep,hull,nurbs_surface,ellipse,superellipse,lens) sketch(rect2d,cut2d,smooth_add) uv(unwrap,decimate,vcolor,map,box_uv) remesh(repair,remesh,bisect,load,heightfield,load_csv,load_json) scene(group,inst,camera,light,world,merge,scatter,intent) expect params anim"#;

/// Compact 1-line usage signature for progressive-topic ops, attached inline on errors to save an `inspect(topic=...)` turn.
pub fn op_usage_hint(name: &str) -> Option<&'static str> {
    match name {
        "solidify" => Some("solidify(t, offset=-1.0, open_top=false)"),
        "deform" => Some("deform(\"bend\"|\"twist\"|\"taper\", axis=x|y|z, angle=45, factor=0.5, subdivs=0) | deform(\"shear\", axis=z, factor=0.5 or angle=deg, dir=x|-x|y|-y) | deform(\"curve\", path=[(x,y,z),...], axis=x|y|z) | deform(\"lattice\", corners=[8 pts]) | deform(\"noise\", amount, scale=1, octaves=4, seed=0)"),
        "bezier" => Some("bezier(points2d_or_3d, segs=24)"),
        "nurbs" | "bspline" | "spline" => Some("nurbs(points2d_or_3d, degree=3, segs=32, weights=, interp=false)"),
        "sweep" => Some("sweep(profile2d, path3d, scale_end=1.0, twist=0.0, closed=false)"),
        "hull" => Some("hull(part_or_point, ...) or [a, b] | hull() or part | hull(); topic curves"),
        "nurbs_surface" => Some("nurbs_surface([[(x,y,z),...], ...], degree_u=3, degree_v=3, tol=, t=0.02, wrap_u=false, weights=); topic curves"),
        "ellipse" => Some("ellipse(rx, ry=rx, segs=32, at=(x,y)) -> [(x,y),...]; topic curves"),
        "superellipse" => Some("superellipse(a, b=a, n=4, segs=64, at=(x,y)) -> [(x,y),...]; topic curves"),
        "lens" => Some("lens(a, b, segs=32, at=(x,y)) -> [(x,y),...] with b <= a; topic curves"),
        "unwrap" | "uv" => Some("unwrap(angle=45, margin=0.01) or uv(fn=(p, n) -> (u, v), faces=); topic uv"),
        "box_uv" => Some("box_uv(scale=1, axis=x|y|z, rect=(u0, v0, u1, v1)); topic uv"),
        "vcolor" | "bake_color" => Some("vcolor(color=(r,g,b), low=, high=, ramp=[(pos, (r,g,b)), ...], axis=z, sun=(x,y,z), shadow=, ambient=0.35, steps=0, ao=0, faces=, multiply=false) or vcolor(fn=(p, n) -> (r, g, b), faces=, multiply=false)"),
        "decimate" | "lod" => Some("decimate(ratio=0.5, faces=)"),
        "remesh" => Some("remesh(voxel_size=0.0)"),
        "repair" => Some("repair(tol=, holes=true, max_hole=500, min_part=0)"),
        "bisect" => Some("bisect(normal=(0,0,1), offset=0.0, clear_inner=false)"),
        "load_scene" => Some("load_scene(\"path.glb|gltf|3mf\", yup=, plate=)"),
        "outline" => Some("outline(\"file.svg\", z0, z1, scale=1, width=, height=, center=true, tol=)"),
        "heightmap" => Some("heightmap(\"img.png|pgm\", width=|height=, depth=1, base=1, invert=false, res=200, smooth=0, center=true)"),
        "trace" => Some("trace(\"img.png|pgm\", z0, z1, width=|height=|scale=, threshold=\"auto\"|0..1, invert=false, smooth=0, simplify=, min_area=, stroke=, holes=true, center=true)"),
        "load_solid" => Some("load_solid(\"path.glb|gltf|3mf\", yup=, plate=)"),
        "load" | "import" => Some("load(\"path.glb|gltf|obj|stl|ply|off|3mf\", yup=, plate=)"),
        "obj_up" => Some("obj_up(\"y\"|\"z\")"),
        "group" => Some("group(\"parent/child\") or group(\"parent/child\", [\"a\", \"b\"])"),
        "inst" | "instance" => Some("inst(proto, at=[(x,y,z),...], rot=[(rx,ry,rz),...], scale=, group=, name=)"),
        "arrange" => Some("arrange(parts=all, printer=\"a1\" | bed=(w, d), gap=5, plate=1, rotate=true, tower=auto)"),
        "copies" => Some("copies(part_or_group, n, gap=5)"),
        "camera" => Some("camera(\"iso\"|\"hero\"|\"front\"|\"back\"|\"left\"|\"right\"|\"top\", fov=35, part=) or camera(at, look, fov=35, up=(0,0,1), ortho=false, scale=) or camera(dir=(x,y,z))"),
        "light" => Some("light(\"area\"|\"point\"|\"spot\"|\"sun\", at=, look=, dir=, power=W, strength=, color=(r,g,b), size=, shape=\"rect\"|\"disc\", angle=, name=)"),
        "lights" => Some("lights(\"studio\"|\"product\"|\"rim\"|\"outdoor\"|\"night\"|\"none\")"),
        "world" => Some("world(\"studio\"|\"dark\"|\"white\"|\"sky\", color=, strength=1, hdri=\"x.hdr\", rotate=0, backdrop=true)"),
        "print" => Some("part = part | print(layer=0.12, infill=15, walls=3, top=, bottom=, ironing=true, support=, brim=, pattern=\"gyroid\") or print(part, ...)"),
        "lithophane" => Some("lithophane(\"photo.png\", width=100, t_min=0.8, t_max=3, shape=\"flat\"|\"curved\"|\"cylinder\", border=3, invert=false, stand=true, angle=120, d=, gamma=0.7, res=600)"),
        "emboss" | "deboss" => Some("part | emboss(\"Text\", on=\"side\"|\"front\"|\"back\"|\"left\"|\"right\"|\"top\"|\"bottom\", at=, height=, depth=0.6, font=) (deboss: same, cut in)"),
        "split_for_bed" => Some("split_for_bed(part, printer=\"a1\" | bed=(w, d, h), pegs=true, clearance=\"slip\"|mm, max_parts=, peg_d=5, gap=5, label=true)"),
        "chord_tol" => Some("chord_tol(0.01): round prims made after it get facets at most 0.01 inside the circle (model units; 0 = off); topic maker"),
        "layer_colors" => Some("layer_colors([(0, \"white\"), (3.2, \"red\"), (6, \"black\")], layer=)"),
        "ellipsoid" => Some("ellipsoid(rx, ry=rx, rz=ry, segs=32, rings=); topic maker"),
        "capsule" => Some("capsule(r, h=1, segs=32, axis=z) (h is the straight body; length h + 2r); topic maker"),
        "merge" => Some("merge([a, b]) or [a, b] | merge() or a | merge(b): one mesh, no boolean; topic scene"),
        "offset" => Some("part | offset(d) or offset(part, d): every side moves out by d (in for d < 0); topic deform"),
        "conform" => Some("conform([(x,y),...], onto=part, t=0.05, dir=(0,0,-1), offset=0): the outline laid on the part's surface; topic deform"),
        "noise" => Some("noise(x, y=0, z=0, seed=0) -> 0..1, smooth, one bump per unit; topic deform"),
        "scatter" => Some("scatter(part, n, seed=0, faces=) -> [(x,y,z), ...] on the surface, for inst(at=); topic scene"),
        "intent" => Some("part | intent(\"seated\"|\"reveal\"|\"display\"|\"sheet\"): lint reports that finding as Info; topic scene"),
        "heightfield" => Some("heightfield(\"dem.asc\" | \"rows.csv\" | [[z, ...], ...], cell=1, base=0, z_scale=1, cell_x=, cell_y=); topic remesh"),
        "load_csv" => Some("load_csv(\"t.csv\", header=false, sep=\",\") -> rows of numbers and strings; topic remesh"),
        "load_json" => Some("load_json(\"cfg.json\", key=\"box.w\") -> number, string, bool or list; topic remesh"),
        "rect2d" => Some("rect2d(w, h=w, at=(x,y), r=0, segs=32) -> centred sketch; topic sketch"),
        "circle2d" => Some("circle2d(r or d=, at=(x,y), segs=32) -> sketch; topic sketch"),
        "poly2d" => Some("poly2d([(x,y),...] or [ring, ring, ...], fill=\"nonzero\"|\"evenodd\") -> sketch (nested rings are holes); topic sketch"),
        "slot2d" => Some("slot2d(len, w, at=(x,y), angle=0, segs=32) -> sketch (len between the end centres, along x); topic sketch"),
        "text2d" => Some("text2d(\"Text\", height=, font=\"x.ttf\", at=(x,y)) -> sketch; topic sketch"),
        "union2d" | "add2d" => Some("s | union2d(b, ..., at=(x,y)|[(x,y),...], fillet=r|chamfer=d) or union2d(a, b, ...); topic sketch"),
        "cut2d" => Some("s | cut2d(b, ..., at=(x,y)|[(x,y),...], fillet=r|chamfer=d) or cut2d(s, b); topic sketch"),
        "intersect2d" => Some("s | intersect2d(b, fillet=r|chamfer=d) or intersect2d(s, b); topic sketch"),
        "offset2d" => Some("s | offset2d(d, round=true, segs=32) (d < 0 shrinks); topic sketch"),
        "fillet2d" => Some("s | fillet2d(r, segs=32) rounds every corner; topic sketch"),
        "chamfer2d" => Some("s | chamfer2d(d) cuts every corner; topic sketch"),
        "mirror2d" => Some("s | mirror2d(x|y, union=true); topic sketch"),
        "move2d" => Some("s | move2d(x, y); topic sketch"),
        "rot2d" => Some("s | rot2d(deg, at=(x,y)); topic sketch"),
        "scale2d" => Some("s | scale2d(sx, sy=sx); topic sketch"),
        "array2d" => Some("s | array2d(n, (dx, dy)); topic sketch"),
        "radial2d" => Some("s | radial2d(n, r=0, at=(x,y)); topic sketch"),
        "smooth_add" | "smooth_cut" | "smooth_intersect" => Some("a | smooth_add(b, r, at=, segs=6) or smooth_add(a, b, r); also smooth_cut, smooth_intersect: the boolean with its seam rounded to radius r; topic sketch"),
        _ => None,
    }
}

/// Progressive on-demand domain specs (loaded only when requested).
pub fn spec_topic(topic: &str) -> Result<&'static str, String> {
    match topic.trim().to_lowercase().as_str() {
        "maker" | "recipes" => Ok(
            "CodeSculpt-Pipe // Maker recipes (mm; whole printable parts in one call, on z=0, centred):\n\
             - `pot(h, d, base=0.6d, neck=0.65d, lip=, belly=0.45, wall=2, segs=96, rim=0)` — smooth matki/vase; wall=0 = solid (vase mode); rim= rounds the lip\n\
             - `tray(w, d, h, wall=2, r=4, floor=wall, rim=0)` — open rounded box/dish; rim=wall/2 = bullnose top edge\n\
             - `base, lid = lidbox(w, d, h, wall=2, r=4, lid=6, fit=\"slip\", print=true, rim=0)` — box + plug lid (print=true lays the lid beside it, plate down)\n\
             - `plaque(w, d, t=2.4, r=3, border=0, border_h=1)` — tag/sign plate, optional raised border\n\
             - `star(r, h, points=5, inner=0.382)` — star prism, point up\n\
             - `teardrop(d, len)` — horizontal hole cutter along +y, point up (prints without support); add 0.3 to d for a pin\n\
             - `rrect(w, d, r=0)` -> rounded-rect points for extrude2d/loft\n\
             - joints (pairs fit by measured clearance): `pin, hole = peg(d, h, fit=\"hole\")`, `tail, socket = dovetail(w, h, len, angle=15, fit=\"slip\")` (socket: cut into the part that sits on the tail, at the shared face), `snap_hook(w=6, t=1.2, len=8, bead=0.5)`, `magnet(d=15, h=1)` pocket cutter; cutters reach down from z=0: `part | cut(hole | move(x, y, top))`\n\
             - `| displace(\"knurl\"|\"weave\"|\"ribs\"|\"dots\"|\"brick\"|\"img.png\", depth=0.5, map=cyl|xy|box, where=sides|top|bottom|all, repeat=(12,6))` — surface texture, edges stay crisp\n\
             - `| lay_flat()` — turn a part onto its best flat face (stable, least overhang) and drop it to z=0; check a plate with `codesculpt eval --print [a1[/petg]]` or MCP eval `print: \"a1\"` -> `PRINT a1/pla: ok` or one line per issue\n\
             - `polyhedron(points=[(x,y,z)...], faces=[(i,j,k)...])` — raw mesh from lists (winding fixed automatically)\n\
             - `text3d(\"Name\\nLine 2\", height=8, depth=1.2)` — built-in rounded outline font (Latin, ₹ €), capital H = height; `font=\"/path/Font.ttf\"` for others; Devanagari etc.: make an SVG and use outline()\n\
             - `fit(\"press\"|\"snug\"|\"slip\"|\"loose\"|\"magnet\"|\"hole\")` -> per-side clearance in mm (measured FDM prints)\n\
             - `outline(\"f.svg\", z0, z1, width=)` — SVG shapes/text; `heightmap(\"img.png\", width=, depth=1, base=1)` — picture relief\n\
             - `trace(\"img.png\", z0, z1, width=, threshold=\"auto\", invert=false, smooth=0, simplify=, min_area=, stroke=, holes=true)` — extrude the dark shapes of a drawing/logo/silhouette (PNG; transparent = background; invert=true for light shapes); `stroke=2.4` draws every line of line art 2.4 wide (pencil drawing -> stencil); `min_area` drops specks\n\
             - Bambu: `--out name.bambu.3mf` -> one filament slot per part colour (order of first use), parts in the same `group(\"x\")` become one multi-part object; `color_change(z, slot)` adds a layer colour swap\n\
             - `layer_colors([(0, \"white\"), (3.2, \"red\"), (6, \"black\")])` — one-nozzle colour swaps by height for the whole print (heights snap to layer tops and the note says where; Bambu/Orca filament change + PrusaSlicer M600 in the `.bambu.3mf`; one colour per part)\n\
             - `lithophane(\"photo.png\", width=100, t_min=0.8, t_max=3, shape=\"flat\"|\"curved\"|\"cylinder\", border=3, invert=false, stand=true)` — backlit photo panel, dark = thick; stands upright as built; print 100% infill, layer 0.12, white PLA\n\
             - `| emboss(\"ADA\", on=\"side\", at=(deg, z), height=, depth=0.6)` — raised text wrapped round a cylinder/cone/vase side or projected onto `front|back|left|right|top|bottom` (at=(x, z) etc.); `| deboss(...)` cuts it in\n\
             - `split_for_bed(part, printer=\"a1\", pegs=true, clearance=\"slip\")` — cut a too-big part into numbered pieces that fit the bed, drilled for loose dowel pins (`<part>_pin` copies), arranged onto plates\n\
             - plates: `copies(tile, 12)` prints a part (or group) 12 times; `arrange(printer=\"a1\"|\"a1_mini\"|\"p1s\"..., bed=(w, d), gap=5)` packs every object onto beds (same face down, may turn 90 deg; full -> plate 2, 3 ...; multi-colour keeps the back-left prime tower corner) -> `.bambu.3mf` with real Bambu/Orca plates (PrusaSlicer: one bed); `codesculpt slice` reports each plate, `--plate N` slices one\n\
             - per-object slicer settings: `lid = lid | print(layer=0.12, infill=15, walls=3, top=, bottom=, ironing=true, support=, brim=, pattern=\"gyroid\")` (a prime-tower plate needs one layer height: arrange() splits them)\n\
             - `chord_tol(0.01)` — round prims made after it (cyl, cone, sphere, torus, pipe, revolve) get enough segments that their facets sit at most 0.01 (model units) inside the true circle, up to 1024; the observation measures every cylinder wall and bore (JSON `chord_features`) and a miss fails a strict run; `chord_tol(0)` = off
- `| fillet(top_rim, 2, shape=0.7)`, `| bevel(vertical, 3, segs=12, shape=0.3)` — profile shape: 0.5 round, lower flatter (towards a chamfer), higher squarer (flat ends); for vertical, top_rim, bottom_rim and outer_rim, which take up to segs=32
- `ellipsoid(rx, ry=rx, rz=ry, segs=32, rings=)` — egg/pebble solid with its own size on each axis; `capsule(r, h=1, segs=32, axis=z)` — rounded rod (h is the straight part; full length h + 2r)\n\
             - viewer: `--out model.html` or `codesculpt view a.sculpt b.stl -o gallery.html`; 3-view drawing: `--draw part.svg`, or `--draw part.pdf` for an A4 page\n\
             - photoreal still: `--render shot.studio.png --spp 32 --view iso|front|top`; camera(), lights() and world() set the shot (topic scene)"
        ),
        "deform" => Ok(
            "CodeSculpt-Pipe // Deform & Solidify:\n\
             - `solidify(t, offset=-1.0, open_top=false)` — true vertex-normal offset shell (safe on concave/curved shapes)\n\
             - `deform(\"bend\"|\"twist\"|\"taper\", axis=x|y|z, angle=45, factor=0.5, subdivs=0)` — auto-subdivides & deforms\n\
             - `deform(\"shear\", axis=z, factor=0.5 | angle=15, dir=x|-x|y|-y)` — lean/slant: each point moves along `dir` by (height above the low end of `axis`) x factor (angle: tan(angle)); the base stays put, volume is kept. dir defaults to x (z for axis=x|y). A rigid tilt is `rot()`\n\
             - `deform(\"curve\", path=[(x,y,z),...], axis=x|y|z)` — parallel-transport curve warp (accepts `bezier()`/`nurbs()`)\n\
             - `deform(\"lattice\", corners=[8 Vec3 points in (x,y,z) bit order: 000,100,010,110,001,101,011,111])` — trilinear 3D FFD cage\n\
             - `deform(\"noise\", amount=0.2, scale=1, octaves=4, seed=0)` — seeded bumps (rock, bark, clay): each vertex moves along its normal by up to `amount`, features about `1/scale` across; needs a dense mesh (`icosphere(r, subdiv=3)`, `subsurf`, `remesh`)\n\
             - `noise(x, y=0, z=0, seed=0)` — the same smooth noise as a number in [0, 1] (one bump per unit), for your own sizes and positions; same seed = same result on every run and platform\n\
             - `| offset(d)` / `offset(part, d)` — every side moves out by d (in for d < 0); a box stays a box\n\
             - `conform([(x,y),...], onto=part, t=0.05, dir=(0,0,-1), offset=0)` — a badge or label: the 2D outline (centred on the part, seen along `dir`) laid onto the part's surface and `t` thick along it"
        ),
        "curves" => Ok(
            "CodeSculpt-Pipe // Curves & Sketch Holes:\n\
             - `bezier(points, segs=24)` -> samples a Bézier curve\n\
             - `nurbs(points, degree=3, segs=32, weights=)` -> clamped Cox-de Boor NURBS curve. Aliases: `bspline`, `spline`. Approximating: passes through the first and last point only, pulled toward the others; `interp=true` passes through every point (centripetal Catmull-Rom, `segs=` pieces in all)\n\
             - Curves return the same point dimension as their inputs: 2D (r,z) pairs or planar 3D (r,z,0) / (r,0,z) points for a smooth `revolve()` profile (`revolve(spline([(20,0),(30,15),(12,40)]))`), 2D outlines for `extrude2d()`, 3D paths for `tube()`, `sweep()`, `deform(\"curve\")`\n\
             - `extrude2d(outer, z0, z1, holes=[[(x,y),...], ...])` -> watertight extrusion with inner holes (no booleans)\n\
             - `outline(\"file.svg\", z0, z1, scale=1, width=, height=, center=true, tol=)` -> extrude an SVG's filled shapes (path/polygon/rect/circle/ellipse, transforms; holes by nesting; y flipped to read as drawn)\n\
             - `heightmap(\"img.png|pgm\", width=|height=, depth=1, base=1, invert=false, res=200, smooth=0, center=true)` -> relief solid from a picture (bright = high, flat bottom at z=0)\n\
             - `trace(\"img.png|pgm\", z0, z1, width=|height=|scale=, threshold=\"auto\"|0..1, invert=false, smooth=0, simplify=, min_area=, stroke=, holes=true, center=true)` -> extrude a picture's dark shapes (sub-pixel outlines, holes by nesting)\n\
             - `sweep(profile2d, path3d, scale_end=1.0, twist=0.0, closed=false)` -> tapered/twisted 3D rail sweep\n\
             - 2D outlines `[(x,y),...]` for extrude2d/loft/sweep, centred on `at=(x,y)`: `ellipse(rx, ry=rx, segs=32)`, `superellipse(a, b=a, n=4, segs=64)` (n=2 is an ellipse, bigger n squarer), `lens(a, b, segs=32)` (almond `a` long, `b` <= a wide), `rrect(w, d, r)`\n\
             - `hull(a, b, ...)`, `[a, b] | hull()`, `part | hull()` -> watertight convex hull of parts and `(x,y,z)` points (two cylinders -> a rounded slot)\n\
             - `nurbs_surface(grid, degree_u=3, degree_v=3, tol=size/500, t=0.02, wrap_u=false, weights=)` -> smooth surface through a control grid (rows of `(x,y,z)`), refined until the chord error is under `tol`, thickened `t` into a solid; `wrap_u=true` closes each row into a loop (a vase wall)\n\
             - `gear(z, m=, h=, bore=, helix=deg, helix_steps=)` -> helical gear (|helix| <= 60; a mating gear takes -helix)"
        ),
        "sketch" | "sketches" | "2d" => Ok(
            "CodeSculpt-Pipe // 2D Sketches (flat regions with holes, made into solids):\n\
             - make: `rect2d(w, h=w, at=(x,y), r=0)` (centred; r rounds the corners), `circle2d(r, at=)`, `slot2d(len, w, at=, angle=0)`, `poly2d([(x,y),...])` (must not cross itself; `fill=\"nonzero\"|\"evenodd\"` fills one that does, like SVG; a list of rings: nested rings are holes), `text2d(\"Text\", height=, font=)`. An outline from `ellipse`/`rrect`/`bezier`/`spline`, or a list of sketches (their union), works wherever a sketch does\n\
             - combine (`s | op(...)` or `op(s, ...)`): `union2d(b, ...)` (= `add2d`), `cut2d(b, ..., at=(x,y)|[(x,y),...])` (at= places copies of b), `intersect2d(b)`; exact, holes kept, touching edges merge; `fillet=r` or `chamfer=d` rounds only the corners where the two shapes meet\n\
             - shape: `offset2d(d, round=true)` (d < 0 shrinks), `fillet2d(r)` rounds every corner, convex and concave (r shrinks to fit where sides are short, with a warning), `chamfer2d(d)`; arcs get `segs=32` points per turn (or follow `chord_tol()`)\n\
             - place: `move2d(x, y)`, `rot2d(deg, at=)`, `scale2d(sx, sy=sx)`, `mirror2d(x|y, union=true)`, `array2d(n, (dx, dy))`, `radial2d(n, r=0, at=)`\n\
             - solids (holes kept, watertight): `extrude2d(s, z0, z1)`, `revolve(s, segs=32)` (x is the radius, y the height; nothing at x < 0), `loft([(z, s), ...])` (every section has the same outlines and holes), `sweep(s, path3d, scale_end=1, twist=0, closed=false)`\n\
             - 3D seams: `a | smooth_add(b, r)`, `smooth_cut(b, r)`, `smooth_intersect(b, r)` are add/cut/intersect with `fillet=r`: the seam where the solids meet is rounded (`segs=6`)\n\
             Recipes:\n\
             - plate: `plate = extrude2d(rect2d(60, 40) | fillet2d(6) | cut2d(circle2d(5), at=[(20, 10), (-20, 10)]), 0, 5)`\n\
             - flange: `f = extrude2d(circle2d(30) | cut2d(circle2d(12)) | cut2d(circle2d(3) | radial2d(6, r=22)), 0, 4)`\n\
             - bracket: `l = rect2d(40, 8, at=(20, 4)) | union2d(rect2d(8, 30, at=(4, 15)), fillet=5) | fillet2d(1)`, then `b = extrude2d(l, 0, 10) | smooth_add(cyl(2, 6, at=(20, 4, 12)), 1)`"
        ),
        "uv" | "normals" => Ok(
            "CodeSculpt-Pipe // Smooth Normals & LSCM UVs:\n\
             - `smooth(angle=35, weighted=true)` / `flat()` — auto-smooth & area/angle-weighted normals in GLB\n\
             - Bare `smooth(50)` or bare `flat()` (no part) changes the default for every part that never calls `smooth()`/`flat()`\n\
             - `unwrap(angle=45, margin=0.01)` — pure-Rust LSCM conformal UV unwrap + MaxRects atlas pack into [0,1]^2\n\
             - `vcolor(color=, low=, high=, axis=z, sun=, shadow=, ambient=0.35, steps=0, ao=0, faces=, multiply=false)` — bake per-corner vertex colors (gradients, directional/toon ramps, base/underside AO) exported as glTF 2.0 `COLOR_0`; `ramp=[(0, (0.3, 0.5, 0.2)), (8, (0.6, 0.5, 0.4)), (18, (1, 1, 1))]` = colour stops at model-unit heights along `axis` (two stops at one height = a sharp line)
- your own mapping, once per face corner: `uv(fn=(p, n) -> (p[0] / 20, p[2] / 20), faces=)` sets UVs, `vcolor(fn=(p, n) -> (r, g, b), faces=, multiply=false)` sets colours; `p` and `n` are the corner's position and face normal as (x, y, z); `fn=` also takes `p -> ...` or a def (`def shade(p, n) = ...`, then `fn=shade`)
- `box_uv(scale=1, axis=x|y|z, rect=(u0, v0, u1, v1))` — box (triplanar) UVs at world scale (then `mat(..., map=, project=\"uv\")`); `axis=` is a board's grain direction (V along it), `rect=` fits every face into that tile of a texture atlas while V along the grain keeps world scale, so a long board repeats the tile\n\
             - `decimate(ratio=0.5, faces=)` — Link-Condition QEM LOD reduction keeping WT=ok NM=0\n\
             - `mat(\"oak\", map=\"oak.jpg\", rough_map=, bump_map=, normal_map=, maps=\"oak\", bump=1, tile=auto, project=\"box\"|\"uv\")` — photo textures (JPEG/PNG), box-projected from the part size or on `unwrap()` UVs; drawn by .studio.png, .png and .glb"
        ),
        "remesh" => Ok(
            "CodeSculpt-Pipe // Remesh, Bisect & Import:\n\
             - `repair(tol=, holes=true, max_hole=500, min_part=0)` — fix imported meshes: weld, drop bad/duplicate faces, orient outward, fill holes, drop tiny shells (self-intersections need `| remesh()`)\n\
             - `remesh(voxel_size=0.0)` — Surface Nets voxel remesh (0 = auto diag/28; heals dirty/multi-shell meshes to watertight)\n\
             - `bisect(normal=(0,0,1), offset=0.0, clear_inner=false)` — exact watertight half-space plane cut + planar cap\n\
             - `load(\"path.glb|gltf|obj|stl|ply|off|3mf\")` — import external 3D asset (or uploaded key in codesculpt-server); a multi-plate slicer `.3mf` lays its plates left to right (`plate=N` reads one); `.obj` is read Z-up unless it says `# up: Y`: `yup=true` stands up a Y-up `.obj` from Blender or three.js, and bare `obj_up(\"y\")` writes `.obj` exports Y-up; `load(\"x.blend\")` / `load_scene(\"x.blend\")` read a Blender file through a local Blender (native only); `codesculpt from-blender x.blend` converts it to a script\n\
             - `features(part)` — compile & cache compact CAD facts (planes, bores/bosses, symmetry, wall thickness)\n\
             - data (same file rules as load(): attached assets, or files inside --root; at most 16 MB): `rows = load_csv(\"t.csv\", header=false, sep=\",\")` -> list of rows (numbers stay numbers); `w = load_json(\"cfg.json\", key=\"box.w\")` -> a value (`\"holes.0\"` indexes a list; an object gives [key, value] pairs); `heightfield(\"dem.asc\" | \"rows.csv\" | [[z, ...], ...], cell=1, base=0, z_scale=1)` -> terrain block (ESRI ASCII grid or rows of heights; row 0 at the back)"
        ),
        "scene" => Ok(
            "CodeSculpt-Pipe // Multi-Object Scene Graph, Hierarchy & Instancing:\n\
             - `part = expr | group(\"pavilion/drum\")` or `group(\"pavilion/drum\", [\"a\", \"b\"])` — build nested glTF parent/child node hierarchies with zero booleans.\n\
             - `inst(proto, at=[(x,y,z),...], rot=[(rx,ry,rz),...], scale=..., group=\"pavilion/grille\", name=\"bar\")` — spawn lightweight instances sharing 1 `Arc<PolyMesh>` prototype (O(1) RAM, 1-line observe summary, shared glTF mesh).\n\
             - For three instances, use `scale=[(sx,sy,sz)]` for a shared scale or `scale=[(s,s,s), ...]` for individual sizes. A flat triple of unequal numbers is ambiguous.\n\
             - Automatic O(V) GLB deduplication also collapses identical/translated/rotated/scaled parts into 1 shared glTF mesh automatically.\n\
             - Engine-ready GLB nodes: bare `pivot(\"base\"|\"center\"|\"origin\")` sets every node's origin (geometry is stored relative to it; world placement unchanged); per part `| pivot(\"base\")` or a hinge point `| pivot((x,y,z))` (set last). A scene that uses pivots keeps one mesh per part (no deduplication).\n\
             - Pass `scene: true` to MCP `export` (or `--scene` in `codesculpt eval` / `codesculpt render` / `codesculpt draw`) to export ALL named parts & instances together (`.glb`/`.blend` hierarchy, `.obj` `o <name>` groups, multi-`<object>` `.3mf`, multi-solid `.step`, combined `.stl`, and full-scene `.png`/`.svg` previews). Without `--scene`, only the last-modified part exports.\n\
             - Shot (camera, lights, world; used by `.studio.png`, the `.png` preview and `.glb`/`.html`/`.blend`; each call replaces its earlier self, so a re-run never doubles them):\n\
               `camera(\"hero\"|\"iso\"|\"front\"|\"back\"|\"left\"|\"right\"|\"top\", fov=35, part=)` frames every part (or `part=`) from that side; `camera(dir=(1,-1,0.6))` frames from any side; `camera((x,y,z), look=(x,y,z), fov=35, up=(0,0,1))` places it; `ortho=true, scale=height` for orthographic. An explicit `--view` / `view:` wins; `--view camera` asks for it.\n\
               `lights(\"studio\"|\"product\"|\"rim\"|\"outdoor\"|\"night\")` — a whole rig sized to the parts (a later lights() replaces it; `\"none\"` removes every light). `light(\"area\"|\"point\"|\"spot\"|\"sun\")` alone is placed and powered from the parts; set `at=`, `look=`, `dir=` (where it sits, seen from the parts), `power=` watts (sun: `strength=` W/m²), `color=`, `size=` (area: s or (w, h); `shape=\"disc\"`), `angle=` (spot cone / sun softness, degrees), `name=` (default light1, light2 ...; the same name replaces). Lights replace the built-in studio lights.\n\
               `world(\"studio\"|\"dark\"|\"white\"|\"sky\")`, `world(color=(r,g,b), strength=1)`, or `world(hdri=\"studio.hdr\", strength=1, rotate=0)` (Radiance .hdr, equirectangular, Z up; rotate = degrees about Z; not .exr); `backdrop=false` drops the floor (an HDRI then shows behind the parts).\n\
               Remove: `del(\"light:key\")`, `del(\"light:*\")`, `del(\"camera\")`, `del(\"world\")`.\n\
             - Prefix temporary/helper meshes with `_` (e.g. `_bar = ...`) so they stay local and do not appear in `scene.parts` or `scene: true` exports; remove an existing named part or instance set with `del(\"name\")`.\n\
             - `merge([a, b])`, `[a, b] | merge()` or `a | merge(b)` — one mesh holding every part as it is (no boolean, materials kept): fast for parts that only touch\n\
             - `pts = scatter(part, 20, seed=1, faces=\"top\")` — seeded points spread evenly over the surface, then `inst(pebble, at=pts)`\n\
             - `| intent(\"seated\"|\"reveal\"|\"display\"|\"sheet\")` (last in the pipe) — tells lint a finding is meant: seated = sunk into another part, reveal = hairline gap, display/sheet = thin or long on purpose; it is then Info and the scene stays clean"
        ),
        "expect" | "checks" | "requirements" => Ok(
            "CodeSculpt-Pipe // Requirements: `expect(part, key=value, ...)` measures the part where it is written. All pass: `EXPECT: n/n ok`; each miss: `EXPECT FAIL line N: <measured>, want <wanted>; <fix>`:\n\
             - `size=(x,y,z)` (within `tol=`, default 0.1 mm), `min_size=(x,y,z)`, `max_size=(x,y,z)` — bounding box\n\
             - `fits=other, clearance=\"slip\"|0.25|(lo,hi), axis=z` — per-side clearance in sections across `axis` over the height both share (a fit name is `fit()` ±0.05 mm; default 0.1..0.4 mm). Check fits assembled, before parts are laid out (`lidbox(..., print=false)`)\n\
             - `touches=other` (within 0.05 mm), `no_overlap=other` (flush contact is fine)\n\
             - `min_wall=t` — thinnest 1% of the measured walls; `volume=v|(lo,hi)`, `mass=g, density=1.24` (g/cm3) — within 1% or in the range\n\
             - `watertight=true`, `bodies=n` (a sealed cavity is not a body), `holes=n`, `hole=d` (round bores, d within `tol`)\n\
             - `on_bed=true` (bottom at z=0), `centered=true` (x, y centre at 0)\n\
             - `printable=\"a1\"|\"p1s/petg\"|true` — the `--print` check of the part alone; `expect(printable=\"a1\")` checks the whole plate (CLI and codesculpt-mcp; elsewhere `EXPECT SKIP`)\n\
             - Report-only: the run goes on. `--strict-expect` (CLI, exit 4, nothing written) or MCP `strict_expect: true` rolls the run back on a miss. `expect()` returns true/false: `assert expect(lid, fits=base)`."
        ),
        "params" | "param" | "customizer" => Ok(
            "CodeSculpt-Pipe // Parameters & customizer pages:\n\
             - `w = param(\"w\", 60, min=40, max=120, step=1, label=\"Width (mm)\", group=\"Size\")` — a value the user can change; also `choices=[\"snug\", \"slip\"]`, a `true`/`false` default, or a `\"text\"` default.\n\
             - Override: CLI `--set w=80` (repeatable), MCP eval `params: {\"w\": 80}` (that call only), JS `session.setParams({w: 80})`. Out-of-range values are clamped with a WARN; an unknown name gets a WARN with a suggestion. `--json` and MCP list the params; the summary adds one `params:` line.\n\
             - `.html` output of a script with params is a customizer page: controls grouped by `group=`, live re-run in the browser, STL/3MF/.bambu.3mf downloads, share links. Made by the npm CLI and MCP (`npx codesculpt`), the playground, the hosted MCP image, or a native build with `--features customizer` (default native builds write the plain viewer and a NOTE)."
        ),
        "anim" | "animate" | "animation" => Ok(
            "CodeSculpt-Pipe // Animation:\n\
             - One bare `animate()` line (48 frames at 24 fps) or `animate(frames=, fps=, seconds=, turntable=true)`; the script runs again per frame with `t` (seconds), `frame`, `frames`, `fps` (in a still: 0, 0, 1, 24).\n\
             - Helpers: `lerp(a, b, x)`, `ease(x)`, `pingpong(x)`, `wave(period)` (period defaults to the clip, so it loops). Spin `| rot(0, 0, 180 * t)`, bounce `| move(0, 0, 30 * abs(wave()))`, orbit `camera(dir=(cos(pi * t), sin(pi * t), 0.5))`.\n\
             - Output (native CLI and MCP): `--render clip.gif` (preview renderer), `clip.studio.gif` (path-traced, slow), `clip.y4m`, or a numbered `.png` sequence; `--frames N --fps F --turntable` win over the script. Model files (.glb, .stl, .3mf) hold frame 0."
        ),
        other => Err(format!("unknown spec topic '{other}' (valid: maker, deform, curves, sketch, uv, remesh, scene, expect, params, anim)")),
    }
}

/// Concise reference and EBNF for CodeSculpt-DSL (compact positional notation).
pub const SPEC_COMPACT: &str = r#"CodeSculpt-DSL (Z-up, default meters, watertight 3D line DSL; last modified part exports):
# starts a comment.
EBNF:
  stmt := 'new' ID prim | ('add'|'sub'|'int') ID (ID|prim) ['@' x y z (',' x y z)*] | mod | tx
  prim := 'box' sx sy sz [opts] | 'cyl' r h [segs] [ax] [opts] | 'cone' r0 r1 h [segs] [ax] [opts]
        | 'sph' r [opts] | 'ico' r [subdiv] [opts] | 'tor' R r [opts] | 'rev' segs r0,z0 r1,z1 ...
        | 'arc' cx cy cz rx rz a0 a1 r [segs] | 'tube' r x0,y0,z0 ... | 'ext2' z0 z1 x0,y0 ...
  opts := ('@' x y z | 'z0' z | 'ax' x|y|z | 'rot' rx ry rz)*
  mod  := 'bev' ID vertical|top_rim|bottom_rim|outer_rim|sharp|all w [segs]
        | 'shl' ID t [open|closed] | 'ext' ID top|bottom|sides d | 'ins' ID top|bottom a [d]
        | 'subdiv' ID n | 'mov'|'rot'|'scl' ID a b c | 'z0' ID z | 'mir' ID x|y|z
  tx   := 'ckpt' ID | 'rb' ID | 'undo' | 'units' m|cm|mm|um|in|ft
Notes: centered unless `@ x y z` or `z0 z`. `cyl` 6 segs vertices at k*60deg. Open `rev` profiles close to r=0. Repeat the first r,z pair for a ring. `arc` is XZ ellipse (deg)."#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_topic_error_lists_every_topic() {
        let err = spec_topic("fluid_sim").expect_err("unknown topic is refused");
        let listed: Vec<&str> = err
            .split("(valid: ")
            .nth(1)
            .and_then(|rest| rest.strip_suffix(')'))
            .expect("the error lists the valid topics")
            .split(", ")
            .collect();
        for t in &listed {
            assert!(spec_topic(t).is_ok(), "listed topic '{t}' is refused: {err}");
        }
        // The same topics, in the same order, as the spec's `Topics (inspect):` line.
        let line = SPEC_PIPE
            .lines()
            .find_map(|l| l.strip_prefix("Topics (inspect): "))
            .expect("SPEC_PIPE has a Topics line");
        let named: Vec<&str> = line.split_whitespace().filter_map(|w| w.split('(').next()).collect();
        assert_eq!(listed, named, "{err}");
        assert!(listed.contains(&"maker"), "{err}");
    }

    #[test]
    fn test_unknown_kwargs_and_clamp_warnings() {
        let mut s = Scene::new();
        s.strict_manifold = true;
        // Unknown kwarg rejected
        let err = eval_script(&mut s, Dialect::Pipe, "p = box(1, 1, 1, foo=3)").unwrap_err();
        assert!(err.contains("unknown keyword argument 'foo'"), "err={err}");

        // Typo triggers "did you mean" suggestion
        let err2 = eval_script(&mut s, Dialect::Pipe, "p = box(1, 1, 1, widht=2)").unwrap_err();
        assert!(err2.contains("did you mean 'width'"), "err2={err2}");

        let err3 = eval_script(&mut s, Dialect::Pipe, "p = box(1, 1, 1) | bevel(vertical, 0.1, wdth=0.2)").unwrap_err();
        assert!(err3.contains("did you mean 'width'"), "err3={err3}");

        // Equal counts connect directly, so there is no resampling clamp.
        let obs = eval_script(
            &mut s,
            Dialect::Pipe,
            "p = loft([(0, [(-1,-1),(1,-1),(1,1),(-1,1)]), (2, [(-0.5,-0.5),(0.5,-0.5),(0.5,0.5),(-0.5,0.5)])], segs=200)",
        )
        .unwrap();
        assert!(obs.ok);
        assert!(obs.warnings.is_empty(), "{:?}", obs.warnings);

        // Mixed counts require resampling and must warn about the clamp.
        let obs = eval_script(
            &mut s,
            Dialect::Pipe,
            "p = loft([(0, [(-1,-1),(1,-1),(1,1),(-1,1)]), (2, [(-0.5,-0.5),(0.5,-0.5),(0,0.5)])], segs=200)",
        )
        .unwrap();
        assert!(obs.ok);
        assert!(
            obs.warnings.iter().any(|w| w.contains("loft: segs=200 clamped to 128")),
            "expected clamp warning, got {:?}",
            obs.warnings
        );
        assert!(obs.text.contains("WARN:"));
    }

    #[test]
    fn test_units_statement_sets_scene_unit_and_exports() {
        for (dialect, script) in [
            (Dialect::Pipe, "units(\"mm\")\ncase = box(100, 50, 20)"),
            (Dialect::Pipe, "case = box(100, 50, 20)\nunits(unit=\"MM\")"),
            (Dialect::Compact, "units mm\nnew case box 100 50 20"),
        ] {
            let mut s = Scene::new();
            s.strict_manifold = true;
            let obs = eval_script(&mut s, dialect, script).unwrap();
            assert_eq!(s.unit, codesculpt_core::Unit::Millimeter, "script: {script}");
            assert!(obs.text.contains("unit=mm"), "obs={}", obs.text);
            let mesh = s.merged_mesh(None).unwrap();
            let step = String::from_utf8(s.export_mesh_bytes(&mesh, "step").unwrap()).unwrap();
            assert!(step.contains("SI_UNIT(.MILLI.,.METRE.)"));
            let zip = s.export_mesh_bytes(&mesh, "3mf").unwrap();
            assert!(String::from_utf8_lossy(&zip).contains("<model unit=\"millimeter\""));
        }
    }

    #[test]
    fn test_units_default_and_errors_roll_back() {
        let mut s = Scene::new();
        let obs = eval_script(&mut s, Dialect::Pipe, "p = box(1, 1, 1)").unwrap();
        assert_eq!(s.unit, codesculpt_core::Unit::Meter);
        assert!(!obs.text.contains("unit="), "default metre scenes omit the unit= suffix");

        let err = eval_script(&mut s, Dialect::Pipe, "units(\"parsec\")").unwrap_err();
        assert!(err.contains("unknown unit 'parsec'"), "err={err}");
        assert!(eval_script(&mut s, Dialect::Pipe, "units()").is_err());
        assert!(eval_script(&mut s, Dialect::Compact, "units").is_err());

        // A later failure in the same script undoes the unit change too.
        assert!(eval_script(&mut s, Dialect::Pipe, "units(\"in\")\nq = box(1, 1, nope=2)").is_err());
        assert_eq!(s.unit, codesculpt_core::Unit::Meter);
    }

    #[test]
    fn test_fallback_bevel_segs_warning() {
        let mut s = Scene::new();
        s.strict_manifold = true;
        let obs = eval_script(
            &mut s,
            Dialect::Pipe,
            "a = box(2, 2, 2) | rot(0, 0, 17) | bevel(all, 0.3, segs=4)",
        ).unwrap();
        assert!(obs.ok);
        assert!(
            obs.warnings.iter().any(|w| w.contains("fell back to 1-segment chamfer")),
            "expected fallback warning, got {:?}",
            obs.warnings
        );
    }

    #[test]
    fn test_deform_curve_positional_axis() {
        let mut s = Scene::new();
        s.strict_manifold = true;
        let obs = eval_script(
            &mut s,
            Dialect::Pipe,
            "p = box(2, 0.4, 0.4) | deform(\"curve\", [(0,0,0), (1,0.3,0), (2,0,0)], \"x\")",
        )
        .unwrap();
        assert!(obs.ok, "{}", obs.text);
        let p = s.get_part("p").unwrap();
        let bb = p.aabb();
        assert!(bb.max.y > 0.35, "expected X-axis curve warp to displace in Y, got bbox={bb:?}");
    }

    #[test]
    fn test_features_query_in_pipe() {
        let mut s = Scene::new();
        s.strict_manifold = true;
        let obs = eval_script(
            &mut s,
            Dialect::Pipe,
            "units(\"mm\")\n\
             plate = box(40, 20, 4) | cut(cyl(5, 10))\n\
             n = features(plate)\n",
        )
        .unwrap();
        assert!(obs.ok, "{}", obs.text);
        assert!(obs.text.contains("features(plate):"), "{}", obs.text);
        assert!(obs.text.contains("planes(6):"), "{}", obs.text);
        assert!(obs.text.contains("cylinders(1):"), "{}", obs.text);
        assert!(obs.text.contains("bore axis=+z r=5.000"), "{}", obs.text);
        assert!(obs.text.contains("unit=mm"), "{}", obs.text);
        assert_eq!(s.get_scalar("n"), Some(7.0));
    }

    #[test]
    fn test_topic_usage_hints_on_error_and_spec_discovery() {
        for op in ["solidify", "deform", "bezier", "nurbs", "sweep", "unwrap", "decimate", "remesh", "bisect", "load"] {
            assert!(SPEC_PIPE.contains(op), "SPEC_PIPE should advertise topic op '{op}'");
        }
        let mut s = Scene::new();
        s.strict_manifold = true;

        let e_solidify = eval_script(&mut s, Dialect::Pipe, "a = box(1,1,1) | solidify()").unwrap_err();
        assert!(e_solidify.contains("(usage: solidify(t, offset=-1.0, open_top=false))"), "{e_solidify}");

        let e_deform = eval_script(&mut s, Dialect::Pipe, "a = box(1,1,1) | deform()").unwrap_err();
        assert!(e_deform.contains("(usage: deform("), "{e_deform}");

        let e_sweep = eval_script(&mut s, Dialect::Pipe, "a = sweep()").unwrap_err();
        assert!(e_sweep.contains("(usage: sweep(profile2d, path3d"), "{e_sweep}");

        let e_bisect = eval_script(&mut s, Dialect::Pipe, "a = box(1,1,1) | bisect(normal=123)").unwrap_err();
        assert!(e_bisect.contains("(usage: bisect(normal=(0,0,1), offset=0.0, clear_inner=false))"), "{e_bisect}");

        let e_load = eval_script(&mut s, Dialect::Pipe, "a = load()").unwrap_err();
        assert!(e_load.contains("(usage: load(\"path.glb|gltf|obj|stl|ply|off|3mf\", yup=, plate=))"), "{e_load}");
    }
}
