//! A blank, bare or missing `--root`, or a `CODESCULPT_MCP_ROOT` naming no folder, must stop the
//! native server with exit 2. Each used to start it with no limit at all, or with a limit that
//! looked set but allowed nothing.

use std::process::{Command, Output, Stdio};

fn run(args: &[&str], env_root: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_codesculpt-mcp"));
    cmd.args(args)
        .env_remove("CODESCULPT_MCP_ROOT")
        .env_remove("CODESCULPT_MCP_LOG")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(v) = env_root {
        cmd.env("CODESCULPT_MCP_ROOT", v);
    }
    cmd.output().expect("spawn codesculpt-mcp")
}

#[test]
fn bad_roots_exit_2() {
    let base = std::env::temp_dir().join(format!("codesculpt_mcp_root_args_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let dir = base.to_str().unwrap().to_string();
    let missing = base.join("no-such-folder");
    let missing = missing.to_str().unwrap();
    let sep = if cfg!(windows) { ";" } else { ":" };
    let trailing = format!("{dir}{sep}");

    let cases: Vec<(Vec<&str>, Option<&str>, &str)> = vec![
        (vec!["--root", ""], None, "--root '' is not a folder"),
        (vec!["--root", "  "], None, "--root '' is not a folder"),
        (vec!["--root="], None, "--root '' is not a folder"),
        (vec!["--root"], None, "--root needs a folder"),
        (vec!["--root", missing], None, "no-such-folder' is not a folder"),
        // A bare --root must not swallow the next flag as its folder.
        (vec!["--root", "--log", "x.jsonl"], None, "--root '--log' is not a folder"),
        (vec![], Some(sep), "--root '' is not a folder"),
        (vec![], Some(&trailing), "--root '' is not a folder"),
        (vec!["--root", &dir, "--root="], None, "--root '' is not a folder"),
    ];
    for (args, env, message) in cases {
        let out = run(&args, env);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?} env={env:?} must exit 2: {stderr}");
        assert!(stderr.contains(message), "{args:?} env={env:?}: {stderr}");
    }

    // Still accepted: a real folder, no root at all, and an empty CODESCULPT_MCP_ROOT.
    for (args, env) in [
        (vec!["--root", dir.as_str()], None),
        (vec![], None),
        (vec![], Some("")),
        (vec![], Some(dir.as_str())),
    ] {
        let out = run(&args, env);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?} env={env:?} must start: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// Run the server in `dir` with `args`, send `calls` as `tools/call` requests, return the texts.
fn call_in(dir: &std::path::Path, args: &[&str], calls: &[(&str, &str)]) -> Vec<(bool, String)> {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_codesculpt-mcp"))
        .args(args)
        .current_dir(dir)
        .env_remove("CODESCULPT_MCP_ROOT")
        .env_remove("CODESCULPT_MCP_LOG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt-mcp");
    let mut input = String::new();
    for (i, (tool, arguments)) in calls.iter().enumerate() {
        input.push_str(&format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{i},\"method\":\"tools/call\",\"params\":{{\"name\":\"{tool}\",\"arguments\":{arguments}}}}}\n"
        ));
    }
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(input.as_bytes())
        .expect("write requests");
    let out = child.wait_with_output().expect("wait for codesculpt-mcp");
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout)
        .expect("utf-8 output")
        .lines()
        .map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).expect("JSON-RPC response");
            let r = &v["result"];
            let text = r["content"][0]["text"].as_str().expect("text content");
            (r["isError"] == true, text.to_string())
        })
        .collect()
}

#[test]
fn relative_paths_land_in_the_root_when_started_outside_it() {
    let base = std::env::temp_dir().join(format!("codesculpt_mcp_relative_root_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("root");
    let elsewhere = base.join("elsewhere");
    let sub = root.join("sub");
    for d in [&root, &elsewhere, &sub] {
        std::fs::create_dir_all(d).unwrap();
    }
    let root_arg = root.to_str().unwrap();

    // An MCP client launches the server from some other folder.
    let res = call_in(
        &elsewhere,
        &["--root", root_arg, "--log", "session.jsonl"],
        &[
            ("eval", r#"{"code":"b = box(1, 1, 1)","out":["b.glb"]}"#),
            ("export", r#"{"paths":["parts/b.stl"]}"#),
            ("eval", r#"{"code":"c = load(\"b.glb\")"}"#),
            ("export", r#"{"path":"../escape.glb"}"#),
        ],
    );
    assert!(!res[0].0, "{}", res[0].1);
    assert!(res[0].1.contains("OK exported 'b.glb'"), "{}", res[0].1);
    assert!(!res[1].0, "{}", res[1].1);
    assert!(!res[2].0, "load() of the file just written: {}", res[2].1);
    assert!(res[3].0 && res[3].1.contains("outside the allowed --root"), "{}", res[3].1);
    assert!(root.join("b.glb").is_file());
    assert!(root.join("parts").join("b.stl").is_file());
    assert!(!elsewhere.join("b.glb").exists());
    assert!(!base.join("escape.glb").exists());
    // The journal is the operator's file, not the agent's: it stays where it was asked for.
    assert!(elsewhere.join("session.jsonl").is_file());
    assert!(!root.join("session.jsonl").exists());

    // Started inside a root, relative paths resolve against the working folder, as before.
    let res = call_in(&sub, &["--root", root_arg], &[("eval", r#"{"code":"b = box(1, 1, 1)","out":["c.glb"]}"#)]);
    assert!(!res[0].0, "{}", res[0].1);
    assert!(sub.join("c.glb").is_file());
    assert!(!root.join("c.glb").exists());

    let _ = std::fs::remove_dir_all(&base);
}

/// Prompts and resources over stdio: compiled-in text, so a `--root` server serves them and
/// still reads no file for a resource URI.
#[test]
fn prompts_and_resources_read_no_files() {
    use std::io::Write;
    let base = std::env::temp_dir().join(format!("codesculpt_mcp_resources_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("secret.txt"), "secret").unwrap();
    let secret = base.join("secret.txt");
    let requests = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.to_string(),
        r#"{"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":"codesculpt://spec/expect"}}"#.to_string(),
        format!(r#"{{"jsonrpc":"2.0","id":3,"method":"resources/read","params":{{"uri":"file://{}"}}}}"#, secret.display()),
        format!(r#"{{"jsonrpc":"2.0","id":4,"method":"resources/read","params":{{"uri":"{}"}}}}"#, secret.display()),
        r#"{"jsonrpc":"2.0","id":5,"method":"prompts/get","params":{"name":"print-part","arguments":{"part":"a hook"}}}"#.to_string(),
    ];
    let mut child = Command::new(env!("CARGO_BIN_EXE_codesculpt-mcp"))
        .args(["--root", base.to_str().unwrap()])
        .env_remove("CODESCULPT_MCP_ROOT")
        .env_remove("CODESCULPT_MCP_LOG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt-mcp");
    child.stdin.take().unwrap().write_all(format!("{}\n", requests.join("\n")).as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let lines: Vec<serde_json::Value> = String::from_utf8_lossy(&out.stdout).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 5, "{lines:?}");
    let caps = &lines[0]["result"]["capabilities"];
    assert!(caps["prompts"].is_object() && caps["resources"].is_object(), "{caps}");
    assert!(lines[1]["result"]["contents"][0]["text"].as_str().unwrap().contains("expect("));
    for l in &lines[2..4] {
        assert_eq!(l["error"]["code"], -32002, "{l}");
        assert!(!l.to_string().contains("\"secret\""), "{l}");
    }
    assert!(lines[4]["result"]["messages"][0]["content"]["text"].as_str().unwrap().starts_with("Make a hook for 3D printing"));
    let _ = std::fs::remove_dir_all(&base);
}
