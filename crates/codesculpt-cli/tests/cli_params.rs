//! `codesculpt eval --set NAME=VALUE` and `--out x.html` customizer pages (`--features customizer`).
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SCRIPT: &str = "units(\"mm\")\nw = param(\"width\", 60, min=40, max=120, step=1, label=\"Width </script> (mm)\")\nstyle = param(\"style\", \"round\", choices=[\"round\", \"square\"])\nb = box(w, 20, 5) if style == \"square\" else cyl(w / 2, 5)\n";

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("codesculpt_params_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

fn eval(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_codesculpt")).current_dir(dir).arg("eval").args(args).output().expect("run codesculpt")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn set_overrides_params_and_json_lists_them() {
    let d = dir("set");
    std::fs::write(d.join("tag.sculpt"), SCRIPT).unwrap();
    let o = eval(&d, &["tag.sculpt"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("params: width=60 [40..120], style=round {round,square}"), "{}", text(&o));

    let o = eval(&d, &["--set", "width=80", "--set", "style=square", "--json", "tag.sculpt"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("json");
    let params = &v["observation"]["params"];
    let params = if params.is_null() { &v["params"] } else { params };
    assert_eq!(params[0]["name"], "width", "{v}");
    assert_eq!(params[0]["value"], 80.0);
    assert_eq!(params[0]["default"], 60.0);
    assert_eq!(params[1]["value"], "square");

    // out of range: clamped with a warning, exit 0
    let o = eval(&d, &["--set", "width=500", "--set", "widht=1", "tag.sculpt"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("param width=500 clamped to 120 (range 40..120)"), "{}", text(&o));
    assert!(text(&o).contains("param 'widht' is not in this script (did you mean 'width'?)"), "{}", text(&o));
    // a value that is not a number: an evaluation error
    let o = eval(&d, &["--set", "width=abc", "tag.sculpt"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("\"abc\" is not a number"), "{}", text(&o));
    // usage errors
    for args in [
        &["--set", "width", "tag.sculpt"][..],
        &["--set", "2x=1", "tag.sculpt"],
        &["--set", "width=1", "--set", "width=2", "tag.sculpt"],
        &["--dialect", "compact", "--set", "width=1", "tag.sculpt"],
        &["tag.sculpt", "--set"],
    ] {
        let o = eval(&d, args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", text(&o));
        assert!(text(&o).contains("--set"), "{args:?}: {}", text(&o));
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// Without the `customizer` feature: the plain viewer (the same bytes as the model without
/// params) and a NOTE that says where customizer pages come from.
#[cfg(not(feature = "customizer"))]
#[test]
fn html_out_with_params_is_the_plain_viewer_and_a_note() {
    let d = dir("plain");
    std::fs::write(d.join("tag.sculpt"), SCRIPT).unwrap();
    let o = eval(&d, &["--set", "width=90", "--out", "tag.html", "tag.sculpt"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("NOTE: plain viewer: customizer pages") && text(&o).contains("--features customizer"), "{}", text(&o));
    std::fs::write(d.join("same.sculpt"), "units(\"mm\")\nb = cyl(45, 5)\n").unwrap();
    let o = eval(&d, &["--out", "same.html", "same.sculpt"]);
    assert!(o.status.success() && !text(&o).contains("NOTE:"), "{}", text(&o));
    assert_eq!(std::fs::read(d.join("tag.html")).unwrap(), std::fs::read(d.join("same.html")).unwrap());
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(feature = "customizer")]
#[test]
fn html_out_with_params_is_a_customizer() {
    let d = dir("html");
    std::fs::write(d.join("tag.sculpt"), SCRIPT).unwrap();
    let o = eval(&d, &["--set", "width=90", "--out", "tag.html", "tag.sculpt"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(!text(&o).contains("NOTE:"), "{}", text(&o));
    let page = std::fs::read_to_string(d.join("tag.html")).unwrap();
    for want in ["id=\"cs-custom\"", "id=\"cs-engine\"", "codesculptCustomizer", "#cz", "\"file\":\"tag\"", "\"unit\":null"] {
        assert!(page.contains(want), "missing {want}");
    }
    // the script and the values it opened with travel in the page; `</script>` in a label cannot end the block
    assert!(page.contains("\"value\":90.0") && page.contains("\"default\":60.0"));
    assert!(page.contains("Width \\u003c/script> (mm)"));
    assert_eq!(page.matches("</script>").count(), page.matches("<script").count());
    // the engine is the WebAssembly build, deflated: well under its own size
    let wasm = std::fs::metadata(concat!(env!("CARGO_MANIFEST_DIR"), "/../../wasm/codesculpt.wasm")).unwrap().len();
    assert!((page.len() as u64) < wasm, "{} >= {wasm}", page.len());
    // a rerun replaces the page
    let o = eval(&d, &["--out", "tag.html", "tag.sculpt"]);
    assert!(o.status.success(), "{}", text(&o));

    // without params: the plain viewer
    std::fs::write(d.join("plain.sculpt"), "units(\"mm\")\nb = box(10, 10, 10)\n").unwrap();
    let o = eval(&d, &["--out", "plain.html", "plain.sculpt"]);
    assert!(o.status.success(), "{}", text(&o));
    let page = std::fs::read_to_string(d.join("plain.html")).unwrap();
    assert!(!page.contains("cs-custom") && !page.contains("cs-engine") && !page.contains("#cz"));

    // a script that reads files: the page is written, with a note
    std::fs::write(
        d.join("logo.svg"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><rect width=\"10\" height=\"10\"/></svg>",
    )
    .unwrap();
    std::fs::write(d.join("logo.sculpt"), "units(\"mm\")\nt = param(\"t\", 2, min=1, max=5)\nl = outline(\"logo.svg\", 0, t)\n").unwrap();
    let o = eval(&d, &["--out", "logo.html", "logo.sculpt"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("NOTE: the customizer page has no files, so it cannot run outline again"), "{}", text(&o));
    assert!(d.join("logo.html").is_file());
    let _ = std::fs::remove_dir_all(&d);
}
