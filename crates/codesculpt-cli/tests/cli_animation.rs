//! `codesculpt eval/render` clips: `animate()`, `--frames/--fps/--turntable`, the output formats
//! picked by extension, the one-line report and the failing-frame message.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn run_codesculpt(args: &[&str], stdin_data: &str) -> (i32, String, String) {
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

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codesculpt_anim_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the test folder");
    dir
}

fn p(path: &Path) -> &str {
    path.to_str().expect("UTF-8 temp path")
}

/// Width, height, image count and summed delays (1/100 s) of a GIF, walking its blocks.
fn gif_facts(b: &[u8]) -> (usize, usize, usize, u32) {
    assert_eq!(&b[..6], b"GIF89a");
    let le = |i: usize| usize::from(u16::from_le_bytes([b[i], b[i + 1]]));
    let mut pos = 13 + 3 * (2usize << (b[10] & 7));
    let skip_blocks = |mut pos: usize| {
        while b[pos] != 0 {
            pos += usize::from(b[pos]) + 1;
        }
        pos + 1
    };
    let (mut images, mut delays) = (0, 0u32);
    loop {
        match b[pos] {
            0x21 => {
                if b[pos + 1] == 0xF9 {
                    delays += le(pos + 4) as u32;
                }
                pos = skip_blocks(pos + 2);
            }
            0x2C => {
                images += 1;
                pos = skip_blocks(pos + 11);
            }
            0x3B => return (le(6), le(8), images, delays),
            other => panic!("unexpected GIF block 0x{other:02X}"),
        }
    }
}

const SPIN: &str = "units(\"mm\")\nanimate(frames=6)\narm = box(40, 4, 4, at=(20, 0, 2)) | rot(0, 0, 60 * frame)\n";

#[test]
fn eval_writes_a_gif_and_one_anim_line() {
    let dir = tmp_dir("gif");
    let gif = dir.join("spin.gif");
    let (code, out, err) = run_codesculpt(&["eval", "--size", "128", "--render", p(&gif), "-"], SPIN);
    assert_eq!(code, 0, "{err}");
    let anim: Vec<&str> = out.lines().filter(|l| l.starts_with("ANIM:")).collect();
    assert_eq!(anim.len(), 1, "{out}");
    let want = format!("ANIM: 6 frames @ 24 fps (0.25 s) -> {} ", gif.display());
    assert!(anim[0].starts_with(&want) && anim[0].contains(" KB in "), "{}", anim[0]);
    // frame 0's summary is the normal one
    assert!(out.starts_with("OK ") && out.contains("- arm:"), "{out}");
    let bytes = std::fs::read(&gif).unwrap();
    let (w, h, images, delays) = gif_facts(&bytes);
    assert_eq!((w, h, images, delays), (128, 128, 6, 25));
    // the same run gives the same bytes
    let (code, _, err) = run_codesculpt(&["eval", "--size", "128", "--render", p(&gif), "-"], SPIN);
    assert_eq!(code, 0, "{err}");
    assert!(std::fs::read(&gif).unwrap() == bytes, "GIF bytes changed between runs");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn command_line_flags_win_over_animate() {
    let dir = tmp_dir("flags");
    let gif = dir.join("spin.gif");
    let (code, out, err) =
        run_codesculpt(&["eval", "--frames", "4", "--fps", "8", "--size", "64", "--render", p(&gif), "-"], SPIN);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("ANIM: 4 frames @ 8 fps (0.5 s) -> "), "{out}");
    let (_, _, images, delays) = gif_facts(&std::fs::read(&gif).unwrap());
    assert_eq!((images, delays), (4, 50));

    // --turntable animates a still script: 48 frames at 24 fps
    let turn = dir.join("turn.gif");
    let (code, out, err) =
        run_codesculpt(&["render", "--turntable", "--size", "64", "--out", p(&turn), "-"], "b = box(2, 1, 0.5)\n");
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("ANIM: 48 frames @ 24 fps (2.0 s, turntable) -> "), "{out}");

    for bad in [["--frames", "0"], ["--frames", "2.5"], ["--fps", "0"], ["--fps", "999"]] {
        let (code, _, err) = run_codesculpt(&["eval", bad[0], bad[1], "--render", p(&gif), "-"], SPIN);
        assert_eq!(code, 2, "{bad:?}: {err}");
    }
    let (code, _, err) = run_codesculpt(&["eval", "--render", p(&dir.join("x.mp4")), "-"], SPIN);
    assert_eq!(code, 2, "{err}");
    let (code, _, err) =
        run_codesculpt(&["eval", "--mode", "wire", "--render", p(&dir.join("x.studio.gif")), "-"], SPIN);
    assert_eq!(code, 2, "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn y4m_png_sequence_and_model_files() {
    let dir = tmp_dir("formats");
    let y4m = dir.join("clip.y4m");
    let png = dir.join("shot.png");
    let glb = dir.join("part.glb");
    let script = "units(\"mm\")\nanimate(frames=3, fps=12)\nb = box(10, 10, 5 + 5 * frame)\n";
    let (code, out, err) = run_codesculpt(
        &["eval", "--size", "128", "--render", p(&y4m), "--out", p(&png), "--out", p(&glb), "-"],
        script,
    );
    assert_eq!(code, 0, "{err}");
    let line = out.lines().find(|l| l.starts_with("ANIM:")).unwrap_or_else(|| panic!("{out}"));
    assert!(line.starts_with("ANIM: 3 frames @ 12 fps (0.25 s) -> "), "{line}");
    assert!(line.contains("shot_0000..0002.png") && line.contains("clip.y4m"), "{line}");
    assert!(err.contains("part.glb holds frame 0 (t=0) of the 3-frame clip"), "{err}");

    let bytes = std::fs::read(&y4m).unwrap();
    let header = b"YUV4MPEG2 W128 H128 F12:1 Ip A1:1 C420jpeg\n";
    assert!(bytes.starts_with(header));
    assert_eq!(bytes.len(), header.len() + 3 * (6 + 128 * 128 * 3 / 2));
    for i in 0..3 {
        let f = std::fs::read(dir.join(format!("shot_000{i}.png"))).unwrap();
        assert_eq!(&f[..8], b"\x89PNG\r\n\x1a\n");
    }
    assert!(!png.exists(), "a clip writes numbered frames, not shot.png");
    // the model file holds frame 0: a 5 mm tall box
    let (code, out, err) = run_codesculpt(&["inspect", "--unit", "mm", p(&glb)], "");
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("size=[10.00,10.00,5.00]"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failing_frame_stops_the_run_and_names_it() {
    let dir = tmp_dir("fail");
    let gif = dir.join("fail.gif");
    let script = "units(\"mm\")\nanimate(frames=10)\nb = box(10, 10, 10 - 2 * frame)\n";
    let (code, out, err) = run_codesculpt(&["eval", "--size", "64", "--render", p(&gif), "-"], script);
    assert_eq!(code, 1, "{out}");
    let all = format!("{out}{err}");
    assert!(all.contains("ERR: animation: frame 5 (t=0.208 s): "), "{all}");
    assert!(all.contains("fix:"), "{all}");
    assert!(!gif.exists(), "nothing is written for a failed clip");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frame_zero_sees_the_clip_length_and_static_clips_are_noted() {
    let dir = tmp_dir("notes");
    let gif = dir.join("a.gif");
    // frame 0 runs again once animate() has set frames, so its summary shows 5
    let (code, out, err) =
        run_codesculpt(&["eval", "--size", "64", "--render", p(&gif), "-"], "animate(frames=5)\nb = box(frames, 1, 1)\n");
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("size=[5.00,1.00,1.00]"), "{out}");
    // a clip whose frames never change gets a NOTE with a cure
    let (code, _, err) = run_codesculpt(&["eval", "--size", "64", "--render", p(&gif), "-"], "animate()\nb = box(1, 1, 1)\n");
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("all 48 frames are the same") && err.contains("180 * t"), "{err}");
    // animate() with only still outputs says how to get the clip
    let (code, _, err) = run_codesculpt(&["eval", "-"], "animate()\nb = box(1, 1, 1)\n");
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("only frame 0 was built") && err.contains("--render clip.gif"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
