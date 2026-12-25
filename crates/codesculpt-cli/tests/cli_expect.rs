//! `expect()` in `codesculpt eval`: report-only by default, `--strict-expect` fails the run (exit 4,
//! nothing written), `--json` carries an `expect` object, and `printable=` runs the print check.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const LIDBOX: &str = "units(\"mm\")\nbase, lid = lidbox(80, 60, 40, fit=\"snug\", print=false)\n";
const FAIL_LINE: &str = "EXPECT FAIL line 3: lid fits base: clearance 0.15 per side, want 0.25±0.05 (fit(\"slip\")); \
                         too tight: make lid 0.2 smaller across (0.1 per side)";

fn run(cwd: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_codesculpt"))
        .current_dir(cwd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt");
    let _ = child.stdin.take().expect("stdin piped").write_all(stdin.as_bytes());
    child.wait_with_output().expect("wait for codesculpt")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("codesculpt_cli_expect_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

fn script(checks: &str) -> String {
    format!("{LIDBOX}{checks}")
}

#[test]
fn passing_expects_add_one_line() {
    let d = tmp_dir("pass");
    let src = script("expect(lid, fits=base, clearance=\"snug\")\nexpect(base, size=(80, 60, 40), min_wall=1.8, on_bed=true)\n");
    let o = run(&d, &["eval", "--terse", "--scene", "--strict-expect"], &src);
    assert!(o.status.success(), "{}", text(&o.stderr));
    let out = text(&o.stdout);
    assert_eq!(out.lines().last(), Some("EXPECT: 4/4 ok"), "{out}");
    assert_eq!(out.matches("EXPECT").count(), 1, "{out}");
}

#[test]
fn a_failed_expect_is_reported_and_the_run_carries_on() {
    let d = tmp_dir("report");
    let src = script("expect(lid, fits=base, clearance=\"slip\")\nexpect(base, on_bed=true)\n");
    let o = run(&d, &["eval", "--terse", "--scene", "--out", "box.stl"], &src);
    assert!(o.status.success(), "report-only: exit 0\n{}", text(&o.stderr));
    let out = text(&o.stdout);
    assert!(out.ends_with(&format!("EXPECT: 1/2 ok\n{FAIL_LINE}\n")), "{out}");
    assert!(d.join("box.stl").is_file(), "the model is still written");
}

#[test]
fn strict_expect_exits_4_and_writes_nothing() {
    let d = tmp_dir("strict");
    let src = script("expect(lid, fits=base, clearance=\"slip\")\nexpect(base, on_bed=true)\n");
    let o = run(&d, &["eval", "--terse", "--scene", "--strict-expect", "--out", "box.stl"], &src);
    assert_eq!(o.status.code(), Some(4), "{}", text(&o.stdout));
    let err = format!("{}{}", text(&o.stderr), text(&o.stdout));
    assert!(err.contains("expect: 1 of 2 checks failed (strict: script rolled back)"), "{err}");
    assert!(err.contains(FAIL_LINE), "{err}");
    assert!(!d.join("box.stl").exists(), "nothing is written");

    let o = run(&d, &["eval", "--json", "--scene", "--strict-expect"], &src);
    assert_eq!(o.status.code(), Some(4));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("JSON error object");
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().starts_with("expect: 1 of 2 checks failed"), "{v}");
}

#[test]
fn json_has_an_expect_object() {
    let d = tmp_dir("json");
    let src = script("expect(lid, fits=base, clearance=\"slip\")\nexpect(base, on_bed=true)\n");
    let o = run(&d, &["eval", "--json", "--scene"], &src);
    assert!(o.status.success(), "{}", text(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let e = &v["expect"];
    assert_eq!((e["ok"].as_bool(), e["passed"].as_u64(), e["total"].as_u64()), (Some(false), Some(1), Some(2)), "{e}");
    let first = &e["checks"][0];
    assert_eq!(first["line"], 3);
    assert_eq!(first["part"], "lid");
    assert_eq!(first["check"], "fits");
    assert_eq!(first["ok"], false);
    assert_eq!(e["checks"][1]["text"], "base on the bed");

    // no expect(): no expect key
    let o = run(&d, &["eval", "--json", "--scene"], LIDBOX);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v.get("expect").is_none(), "{v}");
}

#[test]
fn printable_runs_the_print_check() {
    let d = tmp_dir("print");
    let src = "units(\"mm\")\nplate = box(40, 30, 4, z0=0)\nfloat = box(10, 10, 10, at=(40, 0, 20))\n\
               expect(plate, printable=\"a1\")\nexpect(printable=\"a1\")\n";
    let o = run(&d, &["eval", "--terse", "--scene"], src);
    assert!(o.status.success(), "{}", text(&o.stderr));
    let out = text(&o.stdout);
    assert!(out.contains("EXPECT: 1/2 ok\nEXPECT FAIL line 5: plate printable a1/pla: "), "{out}");
    assert!(!out.contains("EXPECT SKIP"), "{out}");
}

#[test]
fn unknown_key_is_a_script_error() {
    let d = tmp_dir("unknown");
    let o = run(&d, &["eval"], &script("expect(lid, fit=base)\n"));
    assert_eq!(o.status.code(), Some(1));
    let err = format!("{}{}", text(&o.stderr), text(&o.stdout));
    assert!(err.contains("expect(): unknown keyword argument 'fit' — did you mean 'fits'? (valid: size, min_size,"), "{err}");
}

#[test]
fn help_lists_strict_expect_and_exit_4() {
    let o = run(Path::new("."), &["help"], "");
    let help = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert!(help.contains("--strict-expect"), "{help}");
    assert!(help.contains("4  An expect() check failed with --strict-expect"), "{help}");
}
