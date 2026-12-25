//! `param()`: declaration, validation, overrides (as CLI `--set`, MCP `params` and the WASM session
//! set them), clamping, and the params list in the observation.
use codesculpt_core::params::{Param, ParamValue};
use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect, SPEC_PIPE};
use std::collections::BTreeMap;

const SCRIPT: &str = r#"units("mm")
w = param("width", 60, min=40, max=120, step=1, label="Width (mm)", group="Size")
style = param("style", "round", choices=["round", "square"])
name = param("name", "ADA")
holes = param("holes", 2, choices=[0, 2, 4])
hollow = param("hollow", false)
b = box(w, 20, 5) if style == "square" else cyl(w / 2, 5)
"#;

fn scene_with(overrides: &[(&str, ParamValue)]) -> Scene {
    let mut s = Scene::new();
    s.strict_manifold = true;
    s.params.overrides = overrides.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<BTreeMap<_, _>>();
    s
}

fn text(v: &str) -> ParamValue {
    ParamValue::Text(v.into())
}

#[test]
fn declares_params_and_reports_them() {
    let mut s = scene_with(&[]);
    let obs = eval_script(&mut s, Dialect::Pipe, SCRIPT).expect("evaluates");
    let names: Vec<&str> = obs.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["width", "style", "name", "holes", "hollow"]);
    let w = &obs.params[0];
    assert_eq!((w.min, w.max, w.step), (Some(40.0), Some(120.0), Some(1.0)));
    assert_eq!((w.label.as_deref(), w.group.as_deref()), (Some("Width (mm)"), Some("Size")));
    assert_eq!(w.value, ParamValue::Num(60.0));
    assert_eq!(w.default, None, "default is listed only when an override changed the value");
    assert_eq!(obs.params[1].choices, vec![text("round"), text("square")]);
    assert_eq!(obs.params[4].value, ParamValue::Bool(false));
    // one line in the text, also in terse mode
    let line = "params: width=60 [40..120], style=round {round,square}, name=\"ADA\", holes=2 {0,2,4}, hollow=false";
    assert!(obs.text.ends_with(line), "{}", obs.text);
    let mut terse = scene_with(&[]);
    terse.terse = true;
    let t = eval_script(&mut terse, Dialect::Pipe, SCRIPT).expect("evaluates").text;
    assert_eq!(t.lines().filter(|l| l.starts_with("params: ")).count(), 1, "{t}");
    // numbers persist as scene scalars like any assignment; text and switches are script values
    assert_eq!(s.get_scalar("w"), Some(60.0));
    assert_eq!(s.params.declared, obs.params);
    // JSON: compact, and absent when a script has no params
    let js = serde_json::to_value(&obs).expect("serialises");
    assert_eq!(js["params"][0]["name"], "width");
    assert!(js["params"][2].get("min").is_none());
    let plain = eval_script(&mut scene_with(&[]), Dialect::Pipe, "b = box(1, 1, 1)").expect("evaluates");
    assert!(plain.params.is_empty() && !plain.text.contains("params:"));
    assert!(serde_json::to_value(&plain).expect("serialises").get("params").is_none());
}

#[test]
fn overrides_change_the_model() {
    let mut s = scene_with(&[("width", text("80")), ("style", text("square")), ("name", ParamValue::Num(7.0)), ("hollow", text("yes")), ("holes", text("4"))]);
    let obs = eval_script(&mut s, Dialect::Pipe, SCRIPT).expect("evaluates");
    assert!(obs.warnings.is_empty(), "{:?}", obs.warnings);
    let size = obs.parts["b"].size;
    assert_eq!(size, [80.0, 20.0, 5.0]);
    let v: Vec<&ParamValue> = obs.params.iter().map(|p| &p.value).collect();
    assert_eq!(v, [&ParamValue::Num(80.0), &text("square"), &text("7"), &ParamValue::Num(4.0), &ParamValue::Bool(true)]);
    assert_eq!(obs.params[0].default, Some(ParamValue::Num(60.0)));
    assert!(obs.text.ends_with("params: width=80 [40..120], style=square {round,square}, name=\"7\", holes=4 {0,2,4}, hollow=true"), "{}", obs.text);
}

#[test]
fn out_of_range_values_are_clamped_with_a_warning() {
    for (given, held) in [(500.0, 120.0), (-3.0, 40.0)] {
        let mut s = scene_with(&[("width", ParamValue::Num(given))]);
        let obs = eval_script(&mut s, Dialect::Pipe, SCRIPT).expect("evaluates");
        assert_eq!(obs.params[0].value, ParamValue::Num(held));
        let want = format!("param width={given} clamped to {held} (range 40..120)");
        assert!(obs.warnings.contains(&want), "{:?}", obs.warnings);
        assert!(obs.text.contains("WARN: param width="), "{}", obs.text);
    }
    // a min-only range clamps from below only
    let mut s = scene_with(&[("n", ParamValue::Num(-1.0))]);
    let obs = eval_script(&mut s, Dialect::Pipe, "n = param(\"n\", 3, min=1)\nb = box(n, 1, 1)").expect("evaluates");
    assert_eq!(obs.params[0].value, ParamValue::Num(1.0));
    assert!(obs.warnings[0].contains("(range 1..)"), "{:?}", obs.warnings);
}

#[test]
fn choices_unknown_names_and_bad_values() {
    // not a choice: the default, with a warning
    let mut s = scene_with(&[("style", text("sqare")), ("holes", ParamValue::Num(3.0))]);
    let obs = eval_script(&mut s, Dialect::Pipe, SCRIPT).expect("evaluates");
    assert_eq!(obs.params[1].value, text("round"));
    assert_eq!(obs.params[3].value, ParamValue::Num(2.0));
    assert!(obs.warnings.iter().any(|w| w == "param style=\"sqare\" is not one of the choices (round, square); using round"), "{:?}", obs.warnings);
    // an override no param() uses: a warning naming the nearest param
    let mut s = scene_with(&[("widht", ParamValue::Num(70.0))]);
    let obs = eval_script(&mut s, Dialect::Pipe, SCRIPT).expect("evaluates");
    assert!(obs.warnings.iter().any(|w| w.contains("param 'widht' is not in this script (did you mean 'width'?)")), "{:?}", obs.warnings);
    let mut s = scene_with(&[("x", ParamValue::Num(1.0))]);
    let obs = eval_script(&mut s, Dialect::Pipe, "b = box(1, 1, 1)").expect("evaluates");
    assert!(obs.warnings.iter().any(|w| w.contains("the script declares no param()")), "{:?}", obs.warnings);
    // a value that cannot be read as the param's kind is an error
    for (name, v, want) in [("width", text("wide"), "\"wide\" is not a number"), ("hollow", text("maybe"), "\"maybe\" is not true or false")] {
        let mut s = scene_with(&[(name, v)]);
        let err = eval_script(&mut s, Dialect::Pipe, SCRIPT).expect_err("refused");
        assert!(err.contains(want) && err.contains("line "), "{err}");
    }
}

#[test]
fn declarations_are_validated() {
    let cases = [
        ("p = param(\"w\")", "missing default"),
        ("p = param(60)", "the name must be a string"),
        ("p = param(\"2w\", 1)", "is not a parameter name"),
        ("p = param(\"w\", 150, min=0, max=100)", "outside min..max"),
        ("p = param(\"w\", 5, min=10, max=1)", "min (10) is greater than max (1)"),
        ("p = param(\"w\", 5, step=0)", "step= must be greater than 0"),
        ("p = param(\"w\", \"a\", min=1)", "min=, max= and step= are for number parameters"),
        ("p = param(\"w\", \"c\", choices=[\"a\", \"b\"])", "not one of the choices (a, b)"),
        ("p = param(\"w\", 1, choices=[1, \"b\"])", "all be numbers or all be strings"),
        ("p = param(\"w\", 1, choices=[1, 2], min=0)", "cannot be combined"),
        ("p = param(\"w\", [1, 2])", "must be a number, true/false or a string"),
        ("p = param(\"w\", 1, colour=2)", "unknown keyword argument 'colour'"),
        ("p = param(\"w\", 1)\nq = param(\"w\", 2)", "declared twice with different settings"),
        ("p = param(\"w\", 1, label=3)", "label= must be a string"),
    ];
    for (src, want) in cases {
        let err = eval_script(&mut scene_with(&[]), Dialect::Pipe, src).expect_err(src);
        assert!(err.contains(want), "{src}: {err}");
    }
    // the same declaration twice (a def called twice) is one param with one value
    let src = "def leg(i) = box(param(\"t\", 2, min=1, max=5), 1, 1, at=(3 * i, 0, 0))\nlegs = [leg(i) for i in range(3)]\nb = union(legs)";
    let mut s = scene_with(&[("t", ParamValue::Num(4.0))]);
    let obs = eval_script(&mut s, Dialect::Pipe, src).expect("evaluates");
    assert_eq!(obs.params.len(), 1);
    assert!((obs.parts["b"].size[0] - 10.0).abs() < 1e-9, "{:?}", obs.parts["b"].size);
}

#[test]
fn a_failed_eval_keeps_the_last_declared_params() {
    let mut s = scene_with(&[]);
    eval_script(&mut s, Dialect::Pipe, SCRIPT).expect("evaluates");
    let before: Vec<Param> = s.params.declared.clone();
    assert!(eval_script(&mut s, Dialect::Pipe, "q = param(\"q\", 1)\nb = bx(1)").is_err());
    assert_eq!(s.params.declared, before);
    // an eval without params clears them; so does the compact dialect
    eval_script(&mut s, Dialect::Pipe, "c = box(1, 1, 1)").expect("evaluates");
    assert!(s.params.declared.is_empty());
    eval_script(&mut s, Dialect::Pipe, SCRIPT).expect("evaluates");
    eval_script(&mut s, Dialect::Compact, "new d box 1 1 1").expect("evaluates");
    assert!(s.params.declared.is_empty());
}

#[test]
fn spec_documents_param() {
    assert!(SPEC_PIPE.contains("param(\"w\", 60, min=40, max=120"), "{SPEC_PIPE}");
    assert!(SPEC_PIPE.contains("--set w=80"));
}
