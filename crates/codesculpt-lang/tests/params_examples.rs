//! The example models that declare `param()`s give, with their defaults, exactly the model they
//! gave before they had params (same parts, same bytes in every export), and they still run with
//! other values.
use codesculpt_core::params::ParamValue;
use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};
use std::path::Path;

/// (script, the script as it was before its numbers became params)
const BEFORE: &[(&str, &str)] = &[
    ("examples/gallery/gadgets/earbud-case.sculpt", r#"units("mm")
# earbud case: a rounded pebble box with a slip-fit plug lid, both print flat
W = 64
D = 48
H = 26
case, lid = lidbox(W, D, H, wall=1.8, r=20, lid=8, fit="slip", rim=0.8)
case = case | fillet(bottom_rim, 1.5) | color(0.95, 0.55, 0.65)
lid = lid | fillet(bottom_rim, 1.5) | color(0.98, 0.9, 0.92)
"#),
    ("examples/gallery/home/key-holder.sculpt", r#"units("mm")
# key holder: four pegs with a lip on a wall plate, two countersunk screw holes; prints flat
N = 4                                       # pegs
_pegs = [((i - (N - 1) / 2) * 30, -8, 0) for i in range(N)]
_screws = [(-N * 15 + 4, 12, 0), (N * 15 - 4, 12, 0)]
board = plaque(N * 30 + 16, 52, t=5, r=8) | fillet(top_rim, 1.5)
  | add(cyl(4, 22, segs=48, z0=4.9, at=_pegs)) | add(cone(4, 6.5, 2.5, z0=26.8, at=_pegs))
  | add(cyl(6.5, 2, segs=48, z0=29.29, at=_pegs))
  | cut(cyl(2.2, 20, segs=32, z0=-1, at=_screws)) | cut(cone(2.2, 4.6, 2.4, z0=2.61, at=_screws))
  | cut(text3d("KEYS", height=9, depth=2, at=(0, 12, 4.4)))
  | color(0.2, 0.38, 0.55)
"#),
    ("examples/playground/knob.sculpt", r#"units("mm")
# knurled knob for a 6 mm D-shaft, with a pointer groove on top
_shaft = cyl(3.15, 12, segs=48, z0=-0.01)
  | cut(box(10, 10, 30, at=(0, 6.65, 0)))   # the flat of the D
knob = cyl(14, 16, segs=96, z0=0)
  | displace("knurl", depth=0.6, repeat=(30, 5))
  | cut(_shaft) | cut(box(1.6, 9, 2, at=(0, 7.5, 16)))
  | color(0.32, 0.34, 0.4)
"#),
    ("examples/gallery/desk/pen-cup.sculpt", r#"units("mm")
# ribbed pen cup: 72 mm round, 100 mm tall, 2.4 mm wall, a smooth band round the rim
D = 72
H = 100
cup = cyl(D / 2, H, segs=96, z0=0) | cut(cyl(D / 2 - 2.4, H, segs=96, z0=2.4))
  | displace("ribs", depth=1.2, repeat=(36, 1))
  | add(pipe(D / 2 + 1.3, D / 2 - 2.4, 5, segs=96) | move(0, 0, H - 2.5)) | fillet(top_rim, 1)
  | color(0.16, 0.45, 0.62)
"#),
    ("examples/gallery/workshop/screw-tray.sculpt", r#"units("mm")
# screw sorting tray: 4 x 3 compartments, dividers a little lower than the rim
NX = 4
NY = 3
C = 36                                      # compartment size
H = 22                                      # tray height
tray_ = tray(NX * C + 4, NY * C + 4, H, wall=2, r=6, rim=1)
  | add([box(1.6, NY * C, H - 4, z0=0, at=((i - NX / 2) * C, 0, 0)) for i in range(1, NX)])
  | add([box(NX * C, 1.6, H - 4, z0=0, at=(0, (j - NY / 2) * C, 0)) for j in range(1, NY)])
  | color(0.95, 0.6, 0.1)
"#),
];

fn run(src: &str, overrides: &[(&str, f64)]) -> (Scene, codesculpt_core::Observation) {
    let mut s = Scene::new();
    s.strict_manifold = true;
    for (k, v) in overrides {
        s.params.overrides.insert(k.to_string(), ParamValue::Num(*v));
    }
    let obs = eval_script(&mut s, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{e}"));
    (s, obs)
}

#[test]
fn defaults_give_the_same_model_as_before() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (path, before) in BEFORE {
        let now = std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(now.contains("param(\""), "{path} declares no param()");
        let (a, obs_a) = run(before, &[]);
        let (b, obs_b) = run(&now, &[]);
        assert!(!obs_b.params.is_empty() && obs_a.params.is_empty(), "{path}");
        assert!(obs_b.warnings.is_empty(), "{path}: {:?}", obs_b.warnings);
        for ext in ["glb", "stl", "3mf"] {
            let (x, y) = (a.export_scene_bytes(ext).unwrap(), b.export_scene_bytes(ext).unwrap());
            assert!(x == y, "{path}: the default .{ext} changed");
        }
    }
}

#[test]
fn examples_run_at_the_ends_of_their_ranges() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (path, _) in BEFORE {
        let src = std::fs::read_to_string(root.join(path)).unwrap();
        let (_, obs) = run(&src, &[]);
        for end in [0usize, 1] {
            let set: Vec<(&str, f64)> = obs
                .params
                .iter()
                .filter_map(|p| Some((p.name.as_str(), if end == 0 { p.min? } else { p.max? })))
                .collect();
            let (_, o) = run(&src, &set);
            assert!(o.warnings.is_empty(), "{path} {set:?}: {:?}", o.warnings);
            assert!(o.parts.values().all(|p| p.watertight), "{path} {set:?}: {}", o.text);
        }
    }
}
