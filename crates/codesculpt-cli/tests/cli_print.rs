use std::io::Write;
use std::process::{Command, Stdio};

fn run(args: &[&str], stdin_data: &str) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_codesculpt"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt binary");
    if let Some(mut stdin) = child.stdin.take() {
        match stdin.write_all(stdin_data.as_bytes()) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
            Err(e) => panic!("write stdin to codesculpt: {e}"),
        }
    }
    let out = child.wait_with_output().expect("wait for codesculpt process");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

const PLAQUE: &str = "units(\"mm\")\nt = plaque(70, 24, border=2)\n";

#[test]
fn eval_print_appends_one_line_and_default_output_is_unchanged() {
    let (code, plain, _) = run(&["eval", "-"], PLAQUE);
    assert_eq!(code, 0);
    assert!(!plain.contains("PRINT"), "{plain}");

    let (code, out, err) = run(&["eval", "--print", "-"], PLAQUE);
    assert_eq!(code, 0, "{err}");
    // Same eval text (minus the timing on the first line), then the PRINT line.
    let body = |s: &str| s.lines().skip(1).filter(|l| !l.starts_with("PRINT")).collect::<Vec<_>>().join("\n");
    assert_eq!(body(&out), body(&plain), "eval text must stay the same:\n{out}");
    assert_eq!(out.lines().last(), Some("PRINT a1/pla: ok"), "{out}");

    let (_, out, _) = run(&["eval", "--print", "p1s/petg", "-"], PLAQUE);
    assert_eq!(out.lines().last(), Some("PRINT p1s/petg: ok"), "{out}");
    let (_, out, _) = run(&["eval", "--print=a1_mini", "-"], PLAQUE);
    assert_eq!(out.lines().last(), Some("PRINT a1_mini/pla: ok"), "{out}");
}

#[test]
fn eval_print_reports_issues_and_lay_flat_fixes_them() {
    let cone = "units(\"mm\")\nc = cone(15, 1, 6) | rot(180, 0, 0) | align_z0()\n";
    let (code, out, _) = run(&["eval", "--print", "-"], cone);
    assert_eq!(code, 0, "a print issue is a report, not an error");
    let last = out.lines().last().unwrap_or_default();
    assert!(last.starts_with("PRINT a1/pla: "), "{out}");
    assert!(last.contains("overhang") && last.contains("on 'c'"), "{out}");

    let fixed = "units(\"mm\")\nc = cone(15, 1, 6) | rot(180, 0, 0) | lay_flat()\n";
    let (_, out, _) = run(&["eval", "--print", "-"], fixed);
    assert_eq!(out.lines().last(), Some("PRINT a1/pla: ok"), "{out}");
}

#[test]
fn eval_print_json_and_bad_printer() {
    let (_, out, _) = run(&["eval", "--json", "--print", "-"], PLAQUE);
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect("json");
    assert_eq!(v["print"]["ok"], true);
    assert_eq!(v["print"]["line"], "PRINT a1/pla: ok");

    let (code, _, err) = run(&["eval", "--print=x9", "-"], PLAQUE);
    assert_eq!(code, 2);
    assert!(err.contains("unknown printer 'x9'"), "{err}");

    let (code, _, err) = run(&["render", "--print", "--out", "x.png", "-"], PLAQUE);
    assert_eq!(code, 2);
    assert!(err.contains("--print only works with `codesculpt eval`"), "{err}");
}

#[test]
fn eval_print_without_units_starts_with_the_fix() {
    // No units() and no --unit: 1.0 = 1 m, so this 70 mm tag is 70 m wide.
    let tag = "tag = plaque(70, 26, t=3, border=2)\nname = text3d(\"Hi\", height=10, depth=1.2) | move(0, 0, 2.99)\n";
    let fix = "no units() set, so 1.0 = 1 m; add units(\"mm\") (or --unit mm) for print parts";
    let (code, out, _) = run(&["eval", "--print", "-"], tag);
    assert_eq!(code, 0);
    let last = out.lines().last().unwrap_or_default();
    assert!(last.starts_with(&format!("PRINT a1/pla: fix: {fix}; ")), "{out}");
    assert!(last.contains("does not fit 256x256x256 (1.0 = 1 m here: add units(\"mm\"))"), "{out}");
    let (_, out, _) = run(&["eval", "--json", "--print", "-"], tag);
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect("json");
    assert_eq!(v["print"]["fix"], fix);
    // --unit mm sets it as units("mm") does; a script with units() has no `fix` key
    let (_, out, _) = run(&["eval", "--print", "--unit", "mm", "-"], tag);
    assert!(out.lines().last().unwrap_or_default().starts_with("PRINT a1/pla: ok"), "{out}");
    let (_, out, _) = run(&["eval", "--json", "--print", "-"], PLAQUE);
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect("json");
    assert!(v["print"].get("fix").is_none(), "{out}");
}
