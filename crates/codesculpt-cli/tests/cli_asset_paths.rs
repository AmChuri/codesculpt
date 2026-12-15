//! `codesculpt eval FILE` resolves relative asset paths from the script's folder (like
//! `codesculpt view`); stdin scripts use the current directory; output paths stay cwd-relative.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const TET: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n";

fn run(cwd: &Path, args: &[&str], stdin: Option<&str>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_codesculpt"))
        .current_dir(cwd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt");
    // a command that fails on its flags exits before reading stdin: a broken pipe here is fine
    let _ = child.stdin.take().expect("stdin piped").write_all(stdin.unwrap_or("").as_bytes());
    child.wait_with_output().expect("wait for codesculpt")
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn eval_file_resolves_assets_from_the_script_folder() {
    let tmp = std::env::temp_dir().join(format!("codesculpt_cli_asset_paths_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let sub = tmp.join("proj").join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("tet.obj"), TET).unwrap();
    std::fs::write(sub.join("model.sculpt"), "a = load(\"tet.obj\")\n").unwrap();

    // from elsewhere: asset found next to the script, --out lands in the current directory
    let o = run(&tmp, &["eval", "--out", "out.stl", "proj/sub/model.sculpt"], None);
    assert!(o.status.success(), "{}", err(&o));
    assert!(tmp.join("out.stl").is_file(), "--out must stay relative to the current directory");
    assert!(!sub.join("out.stl").exists());
    assert!(!err(&o).contains("NOTE: asset paths"), "{}", err(&o));

    // from the script's own folder
    let o = run(&sub, &["eval", "model.sculpt"], None);
    assert!(o.status.success(), "{}", err(&o));

    // a relative --allow-import-dir is taken from the current directory
    let o = run(&tmp, &["eval", "--allow-import-dir", "proj", "proj/sub/model.sculpt"], None);
    assert!(o.status.success(), "{}", err(&o));
    std::fs::create_dir_all(tmp.join("elsewhere")).unwrap();
    let o = run(&tmp, &["eval", "--allow-import-dir", "elsewhere", "proj/sub/model.sculpt"], None);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("escapes allowed directory"), "{}", err(&o));

    // --no-fs still blocks the import
    let o = run(&tmp, &["eval", "--no-fs", "proj/sub/model.sculpt"], None);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("filesystem import disabled"), "{}", err(&o));

    // stdin scripts keep using the current directory
    let o = run(&tmp, &["eval", "-"], Some("a = load(\"tet.obj\")\n"));
    assert_eq!(o.status.code(), Some(1), "tet.obj is not in the current directory");
    let o = run(&sub, &["eval", "-"], Some("a = load(\"tet.obj\")\n"));
    assert!(o.status.success(), "{}", err(&o));

    // old scripts written with cwd-relative paths still run, with a note
    std::fs::write(sub.join("old.sculpt"), "a = load(\"proj/sub/tet.obj\")\n").unwrap();
    let o = run(&tmp, &["eval", "proj/sub/old.sculpt"], None);
    assert!(o.status.success(), "{}", err(&o));
    assert!(err(&o).contains("NOTE: asset paths were resolved from the current directory"), "{}", err(&o));

    // a file missing everywhere is still an error
    std::fs::write(sub.join("missing.sculpt"), "a = load(\"nope.obj\")\n").unwrap();
    let o = run(&tmp, &["eval", "proj/sub/missing.sculpt"], None);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("nope.obj"), "{}", err(&o));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn subcommand_help_exits_zero() {
    let cwd = std::env::temp_dir();
    for cmd in ["eval", "lint", "render", "draw", "view", "inspect", "spec", "version"] {
        for flag in ["--help", "-h"] {
            let o = run(&cwd, &[cmd, flag], None);
            assert_eq!(o.status.code(), Some(0), "{cmd} {flag}: {}", err(&o));
            let out = String::from_utf8_lossy(&o.stdout);
            assert!(out.contains(&format!("codesculpt {cmd}")), "{cmd} {flag}: {out}");
        }
    }
    // after other flags too, and `codesculpt help CMD`
    let o = run(&cwd, &["render", "--scene", "--help"], None);
    assert_eq!(o.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&o.stdout).contains("--view VIEW"));
    let o = run(&cwd, &["help", "spec"], None);
    assert_eq!(o.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&o.stdout).contains("codesculpt spec"));
}

#[test]
fn invalid_view_is_a_usage_error() {
    let cwd = std::env::temp_dir();
    let png = cwd.join(format!("codesculpt_view_check_{}.studio.png", std::process::id()));
    let png = png.to_str().unwrap();
    for args in [
        vec!["render", "--view", "bogus", "--out", "x.png", "-"],
        vec!["eval", "--view", "bogus", "--render", png, "-"],
        vec!["eval", "--view", "sideways", "--out", png, "-"],
    ] {
        let o = run(&cwd, &args, Some("a = box(1,1,1)\n"));
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", err(&o));
        assert!(err(&o).contains("invalid --view"), "{}", err(&o));
    }
    assert!(!Path::new(png).exists());
}

#[test]
fn bg_picks_the_studio_backdrop() {
    let cwd = std::env::temp_dir();
    let png = cwd.join(format!("codesculpt_bg_{}.studio.png", std::process::id()));
    let p = png.to_str().unwrap();
    let o = run(&cwd, &["eval", "--bg", "purple", "--out", p, "-"], Some("a = box(1,1,1)\n"));
    assert_eq!(o.status.code(), Some(2), "{}", err(&o));
    assert!(err(&o).contains("--bg needs light or dark"), "{}", err(&o));
    assert!(!png.exists());
    let o = run(&cwd, &["eval", "--bg", "dark", "--spp", "2", "--size", "64", "--out", p, "-"], Some("a = box(1,1,1)\n"));
    assert!(o.status.success(), "{}", err(&o));
    let bytes = std::fs::read(&png).unwrap();
    assert_eq!(&bytes[1..4], b"PNG");
    let _ = std::fs::remove_file(&png);
}

#[test]
fn view_rejects_unsupported_files() {
    let tmp = std::env::temp_dir().join(format!("codesculpt_cli_view_ext_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    for name in ["a.bambu.3mf", "b.3mf", "c.step"] {
        std::fs::write(tmp.join(name), [0x50u8, 0x4b, 0x03, 0x04, 0xff, 0xfe]).unwrap();
        let o = run(&tmp, &["view", name], None);
        let e = err(&o);
        if name.ends_with(".3mf") {
            // .3mf is read now: a broken archive is a clean 3MF error, not a script parse
            assert_eq!(o.status.code(), Some(1), "{name}: {e}");
            assert!(e.contains("3MF"), "{e}");
        } else {
            assert_eq!(o.status.code(), Some(2), "{name}: {e}");
            assert!(e.contains(".sculpt, .glb, .3mf, .stl, .obj"), "{e}");
        }
        assert!(!e.contains("UTF-8"), "{e}");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
