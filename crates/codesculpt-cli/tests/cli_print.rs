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
