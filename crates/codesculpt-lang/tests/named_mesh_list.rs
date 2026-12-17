//! Upstream Sculta issues #774 and #777: a list of meshes assigned to a name is a variable, not a
//! scene part, and was dropped from the scene without a word (`parts=0`, then "scene has no parts
//! to export"; or an older part with that name exported instead). It now says so in one WARN line.
//! The list stays usable (`add(posts)`), and an earlier part with that name stays in the scene,
//! as it does when the name is reassigned to a number.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

fn run(src: &str) -> (Scene, codesculpt_core::Observation) {
    let mut scene = Scene::new();
    scene.strict_manifold = true;
    let obs = eval_script(&mut scene, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    (scene, obs)
}

fn list_warnings(obs: &codesculpt_core::Observation) -> Vec<&String> {
    obs.warnings.iter().filter(|w| w.contains("list of meshes")).collect()
}

#[test]
fn issue_774_named_mesh_list_warns_with_fix() {
    let (scene, obs) = run("posts = [cyl(0.1, 1, at=(i, 0, 0)) for i in range(3)]");
    assert!(scene.part_names().is_empty());
    let hits = list_warnings(&obs);
    assert_eq!(hits.len(), 1, "{:?}", obs.warnings);
    assert_eq!(
        hits[0],
        "line 1: 'posts' is a list of meshes, not a scene part, so it is not exported; for one part write \
         'posts = union([...])' or 'posts = [...] | flat()', or rename it '_posts' if it is a helper"
    );
    assert!(obs.text.contains("WARN: line 1: 'posts' is a list of meshes"), "{}", obs.text);
    // Still a warning under strict, like the other WARN lines: the run succeeds.
    assert!(obs.ok, "{}", obs.text);
}

#[test]
fn issue_774_reassigned_part_name_keeps_old_part_and_says_so() {
    let (scene, obs) = run(
        "posts = box(4, 5, 6, at=(30, 0, 0))\nposts = [cyl(0.1, 1, at=(i, 0, 0)) for i in range(3)]",
    );
    // The earlier box stays, as it does for `posts = 5` (checked below).
    assert_eq!(scene.part_names(), vec!["posts"]);
    let bb = scene.get_part("posts").unwrap().aabb();
    assert!((bb.max.x - 32.0).abs() < 1e-9, "old box kept: {bb:?}");
    let hits = list_warnings(&obs);
    assert_eq!(hits.len(), 1, "{:?}", obs.warnings);
    assert!(hits[0].starts_with("line 2: 'posts' is a list of meshes"), "{}", hits[0]);
    assert!(
        hits[0].contains("the earlier part 'posts' is still in the scene and will be exported"),
        "{}",
        hits[0]
    );

    // Same engine rule for a number: the part with that name is not removed.
    let (scene, _) = run("posts = box(4, 5, 6, at=(30, 0, 0))\nposts = 5");
    assert_eq!(scene.part_names(), vec!["posts"]);

    // A part made by an earlier eval call (MCP session) counts too.
    let mut scene = Scene::new();
    scene.strict_manifold = true;
    eval_script(&mut scene, Dialect::Pipe, "posts = box(1, 1, 1)").unwrap();
    let obs = eval_script(&mut scene, Dialect::Pipe, "posts = [box(1, 1, 1), box(1, 1, 1, at=(2, 0, 0))]").unwrap();
    assert!(list_warnings(&obs)[0].contains("still in the scene"), "{:?}", obs.warnings);
}

#[test]
fn issue_777_list_beside_flat_list_warns_for_the_list_only() {
    let (scene, obs) = run(
        "a = [box(1, 1, 1), box(1, 1, 1, at=(2, 0, 0))]\nb = [box(1, 1, 1), box(1, 1, 1, at=(2, 0, 0))] | flat()",
    );
    assert_eq!(scene.part_names(), vec!["b"]);
    let hits = list_warnings(&obs);
    assert_eq!(hits.len(), 1, "{:?}", obs.warnings);
    assert!(hits[0].starts_with("line 1: 'a' is a list of meshes"), "{}", hits[0]);
    assert!(!hits[0].contains("still in the scene"), "{}", hits[0]);
}

#[test]
fn named_mesh_list_is_still_usable_as_a_helper() {
    let (scene, obs) = run(
        "posts = [cyl(0.1, 1, at=(i, 0, 0)) for i in range(3)]\nplate = box(5, 5, 0.2) | add(posts)",
    );
    assert_eq!(scene.part_names(), vec!["plate"]);
    assert_eq!(list_warnings(&obs).len(), 1, "{:?}", obs.warnings);
}

#[test]
fn nested_and_unpacked_mesh_lists_warn() {
    let (_, obs) = run("rows = [[box(1, 1, 1)], [box(1, 1, 1, at=(2, 0, 0))]]");
    assert_eq!(list_warnings(&obs).len(), 1, "{:?}", obs.warnings);
    let (scene, obs) = run("a, b = [[box(1, 1, 1), box(1, 1, 1, at=(2, 0, 0))], box(1, 1, 1, at=(5, 0, 0))]");
    assert_eq!(scene.part_names(), vec!["b"]);
    let hits = list_warnings(&obs);
    assert_eq!(hits.len(), 1, "{:?}", obs.warnings);
    assert!(hits[0].contains("'a' is a list of meshes"), "{}", hits[0]);
}

#[test]
fn helpers_number_lists_and_flat_lists_stay_silent() {
    for src in [
        "_posts = [cyl(0.1, 1, at=(i, 0, 0)) for i in range(3)]\nplate = box(5, 5, 0.2) | add(_posts)",
        "posts = [cyl(0.1, 1, at=(i, 0, 0)) for i in range(3)] | flat()",
        "posts = union([cyl(0.1, 1, at=(i, 0, 0)) for i in range(3)])",
        "xs = [1, 2, 3]\npts = [(i, 0, 0) for i in range(3)]\nempty = []\nplate = box(5, 5, 0.2) | add(cyl(0.1, 1), at=pts)",
        "units(\"mm\")\nbase, lid = lidbox(40, 30, 20)",
    ] {
        let (_, obs) = run(src);
        assert!(list_warnings(&obs).is_empty(), "{src}\n{:?}", obs.warnings);
    }
}
