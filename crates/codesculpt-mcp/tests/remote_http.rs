//! The remote MCP server (`codesculpt-mcp --http`) end to end: each test starts the real binary on
//! a random port and talks to it over plain `std::net::TcpStream`.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

struct Server {
    child: Child,
    port: u16,
    log: Arc<Mutex<String>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(args: &[&str], env: &[(&str, &str)]) -> Server {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_codesculpt-mcp"));
    cmd.args(["--http", "127.0.0.1:0"]).args(args);
    for (k, _) in std::env::vars() {
        if k.starts_with("CODESCULPT_") || k == "PORT" {
            cmd.env_remove(k);
        }
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt-mcp --http");
    let stderr = child.stderr.take().expect("stderr is piped");
    let log = Arc::new(Mutex::new(String::new()));
    let (tx, rx) = mpsc::channel();
    let sink = Arc::clone(&log);
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if let Some(rest) = line.split("http://127.0.0.1:").nth(1) {
                if let Ok(port) = rest.split('/').next().unwrap_or("").parse::<u16>() {
                    let _ = tx.send(port);
                }
            }
            let mut log = sink.lock().expect("log lock");
            log.push_str(&line);
            log.push('\n');
        }
    });
    let port = rx.recv_timeout(Duration::from_secs(60)).expect("server prints its address");
    Server { child, port, log }
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Resp {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&self.body)))
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// One HTTP/1.1 request on its own connection (`Connection: close`).
fn send(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Resp {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(120))).expect("read timeout");
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() || method == "POST" || method == "PUT" {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes()).expect("write head");
    let expect_continue = headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("expect") && *v == "100-continue");
    if !expect_continue {
        s.write_all(body).expect("write body");
    }
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    parse(&raw)
}

fn parse(raw: &[u8]) -> Resp {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("response head");
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|c| c.parse().ok())
        .expect("status line");
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    Resp { status, headers, body: raw[split + 4..].to_vec() }
}

const JSON_HEADERS: &[(&str, &str)] = &[("Content-Type", "application/json"), ("Accept", "application/json, text/event-stream")];

fn post(port: u16, sid: Option<&str>, extra: &[(&str, &str)], body: &Value) -> Resp {
    let mut headers: Vec<(&str, &str)> = JSON_HEADERS.to_vec();
    if let Some(sid) = sid {
        headers.push(("Mcp-Session-Id", sid));
    }
    headers.extend_from_slice(extra);
    send(port, "POST", "/mcp", &headers, body.to_string().as_bytes())
}

fn init_msg() -> Value {
    json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } } })
}

/// initialize + notifications/initialized; returns the session id.
fn open(port: u16, extra: &[(&str, &str)]) -> String {
    let r = post(port, None, extra, &init_msg());
    assert_eq!(r.status, 200, "{}", r.text());
    let sid = r.header("mcp-session-id").expect("Mcp-Session-Id").to_string();
    let r = post(port, Some(&sid), extra, &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    assert_eq!(r.status, 202, "{}", r.text());
    assert!(r.body.is_empty());
    sid
}

/// tools/call; returns (isError, text, other content blocks).
fn call(port: u16, sid: &str, tool: &str, args: Value) -> (bool, String, Vec<Value>) {
    let r = post(port, Some(sid), &[], &json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": tool, "arguments": args } }));
    assert_eq!(r.status, 200, "{}", r.text());
    let v = r.json();
    let res = &v["result"];
    let content = res["content"].as_array().expect("content").clone();
    let text = content[0]["text"].as_str().unwrap_or("").to_string();
    (res["isError"] == true, text, content[1..].to_vec())
}

fn b64(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in s.bytes().filter(|&c| c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            _ => 63,
        };
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    out
}

fn link(text: &str, name: &str) -> String {
    let start = text.find("http://").expect("a download link");
    let url = text[start..].split_whitespace().next().expect("url");
    assert!(url.ends_with(name), "{url}");
    let (_, rest) = url.split_once("://").expect("scheme");
    rest.split_once('/').expect("path").1.to_string()
}

#[test]
fn session_flow_eval_export_download_delete() {
    let srv = start(&["--inline-max", "4096"], &[]);
    let port = srv.port;

    let r = post(port, None, &[], &init_msg());
    assert_eq!(r.status, 200, "{}", r.text());
    let sid = r.header("mcp-session-id").unwrap().to_string();
    assert_eq!(sid.len(), 32);
    assert!(sid.bytes().all(|b| b.is_ascii_hexdigit()));
    let init = r.json();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "codesculpt-mcp");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert!(init["result"]["instructions"].as_str().unwrap().contains("upload"));
    let r = post(port, Some(&sid), &[], &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    assert_eq!((r.status, r.body.len()), (202, 0));

    let r = post(port, Some(&sid), &[("MCP-Protocol-Version", "2025-06-18")], &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
    let tools = r.json()["result"]["tools"].as_array().unwrap().clone();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["eval", "inspect", "tx", "export", "upload"]);
    assert!(tools[0]["description"].as_str().unwrap().starts_with("Run CodeSculpt-Pipe"));
    assert_eq!(tools[1]["annotations"]["readOnlyHint"], true);

    // eval a box and export it as .stl in the same call: small, so embedded
    let (err, text, extra) = call(port, &sid, "eval", json!({ "code": "units(\"mm\")\nb = box(20, 10, 4)", "out": ["/srv/out/b.stl"] }));
    assert!(!err, "{text}");
    assert!(text.contains("- b: V=8 F=6 WT=ok"), "{text}");
    assert!(text.contains("OK exported 'b.stl' V=8 F=6 WT=ok NM=0"), "{text}");
    assert!(text.contains("also embedded"), "{text}");
    assert_eq!(extra.len(), 1, "{extra:?}");
    assert_eq!(extra[0]["type"], "resource");
    assert_eq!(extra[0]["resource"]["mimeType"], "model/stl");
    let stl = b64(extra[0]["resource"]["blob"].as_str().unwrap());
    assert_eq!(stl.len(), 84 + 12 * 50, "binary STL of 12 triangles");
    assert_eq!(u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]), 12);
    let uri = extra[0]["resource"]["uri"].as_str().unwrap();
    assert!(uri.contains("/dl/") && uri.ends_with("/b.stl"), "{uri}");

    // a Bambu project is too big to embed here: a download link only
    let (err, text, extra) = call(port, &sid, "export", json!({ "path": "plate.bambu.3mf" }));
    assert!(!err, "{text}");
    assert!(text.starts_with("OK exported 'plate.bambu.3mf' V=8 F=6 WT=ok"), "{text}");
    assert!(extra.is_empty(), "{extra:?}");
    let path = link(&text, "plate.bambu.3mf");
    let dl = send(port, "GET", &format!("/{path}"), &[], b"");
    assert_eq!(dl.status, 200);
    assert_eq!(dl.header("content-type"), Some("model/3mf"));
    assert_eq!(dl.header("content-disposition"), Some("attachment; filename=\"plate.bambu.3mf\""));
    assert_eq!(dl.header("cache-control"), Some("no-store"));
    assert_eq!(&dl.body[..2], b"PK");
    let marker = b"<metadata name=\"Application\">CodeSculpt</metadata>";
    assert!(dl.body.windows(marker.len()).any(|w| w == marker), "the 3MF carries the CodeSculpt marker");

    // PNG previews come back inline as images
    let (err, text, extra) = call(port, &sid, "export", json!({ "path": "p.png", "size": 128 }));
    assert!(!err, "{text}");
    assert_eq!(extra.len(), 1);
    assert_eq!((extra[0]["type"].as_str(), extra[0]["mimeType"].as_str()), (Some("image"), Some("image/png")));
    assert!(!text.contains("/dl/"), "{text}");

    // DELETE ends the session and its links
    let r = send(port, "DELETE", "/mcp", &[("Mcp-Session-Id", &sid)], b"");
    assert_eq!(r.status, 204);
    let r = post(port, Some(&sid), &[], &json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/list" }));
    assert_eq!(r.status, 404);
    assert!(r.json()["error"]["message"].as_str().unwrap().contains("DELETE"), "{}", r.text());
    assert_eq!(send(port, "GET", &format!("/{path}"), &[], b"").status, 404);
    assert_eq!(send(port, "DELETE", "/mcp", &[("Mcp-Session-Id", &sid)], b"").status, 404);

    // the access log has one JSON line per request, without session ids or link ids
    std::thread::sleep(Duration::from_millis(200));
    let log = srv.log.lock().unwrap().clone();
    assert!(!log.contains(&sid), "full session id in the log");
    assert!(!log.contains(&path), "download id in the log");
    assert!(log.contains("\"tool\":\"eval\"") && log.contains(&format!("\"sid\":\"{}\"", &sid[..8])), "{log}");
    for line in log.lines().filter(|l| l.starts_with('{')) {
        let v: Value = serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"));
        assert!(v["status"].is_u64() && v["ts"].is_string(), "{line}");
    }
}

#[test]
fn an_idle_session_expires_with_a_clear_error() {
    let srv = start(&["--session-ttl", "1"], &[]);
    let sid = open(srv.port, &[]);
    let (err, text, _) = call(srv.port, &sid, "eval", json!({ "code": "b = box(1, 1, 1)" }));
    assert!(!err, "{text}");
    std::thread::sleep(Duration::from_millis(1600));
    let r = post(srv.port, Some(&sid), &[], &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "inspect", "arguments": {} } }));
    assert_eq!(r.status, 404, "{}", r.text());
    let v = r.json();
    assert_eq!(v["id"], 3);
    let msg = v["error"]["message"].as_str().unwrap();
    assert!(msg.contains("Session expired") && msg.contains("1 s") && msg.contains("initialize"), "{msg}");
    // a new session starts empty
    let sid2 = open(srv.port, &[]);
    let (_, text, _) = call(srv.port, &sid2, "inspect", json!({}));
    assert!(text.contains("parts=0"), "{text}");
}

#[test]
fn a_body_over_the_cap_is_refused() {
    let srv = start(&["--max-body", "4096"], &[]);
    let big = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping", "pad": "x".repeat(5000) }).to_string();
    let r = send(srv.port, "POST", "/mcp", JSON_HEADERS, big.as_bytes());
    assert_eq!(r.status, 413, "{}", r.text());
    // with Expect: 100-continue the body is refused before it is sent
    let mut headers = JSON_HEADERS.to_vec();
    headers.push(("Expect", "100-continue"));
    let r = send(srv.port, "POST", "/mcp", &headers, big.as_bytes());
    assert_eq!(r.status, 413, "{}", r.text());
    // a body under the cap still works
    let sid = open(srv.port, &[]);
    assert_eq!(sid.len(), 32);
}

#[test]
fn a_call_over_the_time_limit_is_cut_off_and_the_scene_reset() {
    let srv = start(&["--call-timeout", "0.5"], &[]);
    let sid = open(srv.port, &[]);
    let (err, text, _) = call(srv.port, &sid, "eval", json!({ "code": "keep = box(1, 1, 1)" }));
    assert!(!err, "{text}");
    let slow = "parts = [sphere(1, segs=96, at=(i*3,0,0)) | cut(sphere(0.9, segs=96, at=(i*3+0.3,0,0))) for i in range(60)]";
    let t0 = Instant::now();
    let (err, text, _) = call(srv.port, &sid, "eval", json!({ "code": slow, "strict": false }));
    let took = t0.elapsed();
    assert!(err, "{text}");
    assert!(text.contains("ran longer than this server's 0.5 s limit") && text.contains("scene was reset"), "{text}");
    assert!(took < Duration::from_secs(4), "the client waited {took:?} for a 0.5 s limit");
    // the session goes on with an empty scene (the cut-off call still finishes in the background)
    let (err, text, _) = call(srv.port, &sid, "inspect", json!({}));
    assert!(!err, "{text}");
    assert!(text.contains("parts=0"), "{text}");
    let (err, text, _) = call(srv.port, &sid, "eval", json!({ "code": "again = box(2, 2, 2)" }));
    assert!(!err, "{text}");
}

#[test]
fn a_bearer_token_guards_the_endpoint() {
    let token = "test-token-0123456789abcdef";
    let srv = start(&[], &[("CODESCULPT_MCP_TOKEN", token)]);
    let r = post(srv.port, None, &[], &init_msg());
    assert_eq!(r.status, 401, "{}", r.text());
    assert!(r.header("www-authenticate").is_some_and(|v| v.starts_with("Bearer")));
    let r = post(srv.port, None, &[("Authorization", "Bearer not-the-token-0000000")], &init_msg());
    assert_eq!(r.status, 401);
    let auth = format!("Bearer {token}");
    let sid = open(srv.port, &[("Authorization", auth.as_str())]);
    // the session id alone is not enough
    let r = post(srv.port, Some(&sid), &[], &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
    assert_eq!(r.status, 401);
    // the token as the last path segment, for clients that cannot send headers
    let r = send(srv.port, "POST", &format!("/mcp/{token}"), JSON_HEADERS, init_msg().to_string().as_bytes());
    assert_eq!(r.status, 200, "{}", r.text());
    let r = send(srv.port, "POST", "/mcp/not-the-token-0000000", JSON_HEADERS, init_msg().to_string().as_bytes());
    assert_eq!(r.status, 401);
    assert_eq!(send(srv.port, "GET", "/health", &[], b"").status, 200);
    std::thread::sleep(Duration::from_millis(200));
    let log = srv.log.lock().unwrap().clone();
    assert!(!log.contains(token), "token in the log:\n{log}");
    assert!(log.contains("\"refused\":\"auth\""), "{log}");
    assert!(log.contains("\"path\":\"/mcp/***\""), "{log}");
}

#[test]
fn cors_preflight_and_origin_checks() {
    let srv = start(&["--allow-origin", "https://app.example"], &[]);
    let port = srv.port;
    let pre = |origin: &str| {
        send(port, "OPTIONS", "/mcp", &[
            ("Origin", origin),
            ("Access-Control-Request-Method", "POST"),
            ("Access-Control-Request-Headers", "content-type, mcp-session-id"),
        ], b"")
    };
    let r = pre("https://app.example");
    assert_eq!(r.status, 204);
    assert_eq!(r.header("access-control-allow-origin"), Some("https://app.example"));
    assert!(r.header("access-control-allow-methods").unwrap().contains("POST"));
    let allowed = r.header("access-control-allow-headers").unwrap().to_ascii_lowercase();
    assert!(allowed.contains("mcp-session-id") && allowed.contains("authorization") && allowed.contains("mcp-protocol-version"));
    assert_eq!(r.header("vary"), Some("Origin"));
    assert_eq!(pre("http://localhost:6274").status, 204, "loopback origins are always allowed");
    assert_eq!(pre("https://evil.example").status, 403);
    // a POST from a foreign origin is refused (DNS rebinding guard)
    let r = post(port, None, &[("Origin", "https://evil.example")], &init_msg());
    assert_eq!(r.status, 403);
    // an allowed origin can read the session id
    let r = post(port, None, &[("Origin", "https://app.example")], &init_msg());
    assert_eq!(r.status, 200);
    assert_eq!(r.header("access-control-allow-origin"), Some("https://app.example"));
    assert!(r.header("access-control-expose-headers").unwrap().contains("Mcp-Session-Id"));
    // no Origin (server-side connectors): no CORS headers, still served
    let r = post(port, None, &[], &init_msg());
    assert_eq!(r.status, 200);
    assert!(r.header("access-control-allow-origin").is_none());
}

#[test]
fn transport_rules_and_json_rpc_errors() {
    let srv = start(&[], &[]);
    let port = srv.port;
    // requests other than initialize need a session
    let r = post(port, None, &[], &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
    assert_eq!(r.status, 400);
    assert!(r.text().contains("Mcp-Session-Id"));
    let sid = open(port, &[]);
    let r = post(port, Some(&sid), &[("MCP-Protocol-Version", "1999-01-01")], &json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }));
    assert_eq!(r.status, 400);
    let r = send(port, "POST", "/mcp", &[("Mcp-Session-Id", &sid), ("Content-Type", "application/json")], b"{nope");
    assert_eq!((r.status, r.json()["error"]["code"].as_i64()), (400, Some(-32700)));
    let r = post(port, Some(&sid), &[], &json!({ "jsonrpc": "2.0", "id": 2, "method": "completion/complete" }));
    assert_eq!(r.json()["error"]["code"], -32601);
    assert_eq!(send(port, "GET", "/mcp", &[("Accept", "text/event-stream")], b"").status, 405);
    // a client that accepts only SSE gets the response as one event
    let r = send(port, "POST", "/mcp", &[("Mcp-Session-Id", &sid), ("Accept", "text/event-stream")],
        json!({ "jsonrpc": "2.0", "id": 5, "method": "ping" }).to_string().as_bytes());
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("text/event-stream"));
    let text = r.text();
    assert!(text.starts_with("event: message\ndata: ") && text.ends_with("\n\n"), "{text}");
    let v: Value = serde_json::from_str(text.trim_start_matches("event: message\ndata: ").trim()).unwrap();
    assert_eq!((v["id"].as_i64(), v["result"].is_object()), (Some(5), true));
    // batches (2025-03-26 clients) answer every request in one array
    let r = post(port, Some(&sid), &[], &json!([
        { "jsonrpc": "2.0", "id": "a", "method": "ping" },
        { "jsonrpc": "2.0", "method": "notifications/cancelled", "params": {} },
        { "jsonrpc": "2.0", "id": "b", "method": "tools/list" }
    ]));
    let v = r.json();
    let ids: Vec<&str> = v.as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["a", "b"]);
    // an unknown protocol version is answered with the newest
    let r = post(port, None, &[], &json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2099-01-01" } }));
    assert_eq!(r.json()["result"]["protocolVersion"], "2025-11-25");
    let h = send(port, "GET", "/health", &[], b"").json();
    assert_eq!(h["status"], "ok");
}

#[test]
fn uploads_feed_load_and_nothing_reads_the_server_disk() {
    let srv = start(&["--inline-max", "64k"], &[]);
    let port = srv.port;
    let sid = open(port, &[]);
    let (err, text, _) = call(port, &sid, "eval", json!({ "code": "x = load(\"/etc/hosts.stl\")" }));
    assert!(err && text.contains("filesystem import disabled") && text.contains("with the upload tool"), "{text}");
    let (err, text, _) = call(port, &sid, "eval", json!({ "code": "units(\"mm\")\nm = heightmap(\"flower.png\", width=30, depth=1.5, base=1)" }));
    assert!(!err, "built-in example: {text}");
    // export an STL, upload it back under another name, load it
    let (_, _, extra) = call(port, &sid, "eval", json!({ "code": "b = box(10, 10, 10)", "out": ["b.stl"] }));
    let stl = extra[0]["resource"]["blob"].as_str().unwrap().to_string();
    let (err, text, _) = call(port, &sid, "upload", json!({ "name": "../up/part.stl", "data": stl }));
    assert!(!err && text.contains("OK uploaded 'part.stl' (684 B)"), "{text}");
    let (err, text, _) = call(port, &sid, "eval", json!({ "code": "p = load(\"part.stl\") | move(30, 0, 0)" }));
    assert!(!err && text.contains("- p:"), "{text}");
    // uploads survive tx reset
    let (err, text, _) = call(port, &sid, "tx", json!({ "action": "reset" }));
    assert!(!err, "{text}");
    let (err, text, _) = call(port, &sid, "eval", json!({ "code": "q = load(\"part.stl\")" }));
    assert!(!err, "{text}");
    // a one-time upload link
    let (err, text, _) = call(port, &sid, "upload", json!({ "name": "big.stl" }));
    assert!(!err && text.contains("curl -sS -T big.stl"), "{text}");
    let url = text.split_whitespace().find(|w| w.starts_with("http://")).unwrap();
    let path = url.split_once("://").unwrap().1.split_once('/').unwrap().1;
    let bytes = b64(&stl);
    let r = send(port, "PUT", &format!("/{path}"), &[], &bytes);
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.json()["bytes"], 684);
    assert_eq!(send(port, "PUT", &format!("/{path}"), &[], &bytes).status, 404, "one use");
    let (err, text, _) = call(port, &sid, "eval", json!({ "code": "r = load(\"big.stl\")" }));
    assert!(!err, "{text}");
    // exports: paths become file names, .blend needs a local Blender
    let (err, text, _) = call(port, &sid, "export", json!({ "path": "../../../escape.glb" }));
    assert!(!err && text.contains("OK exported 'escape.glb'"), "{text}");
    let (err, text, _) = call(port, &sid, "export", json!({ "path": "x.blend" }));
    assert!(err && text.contains("needs Blender on the server"), "{text}");
    let (err, text, _) = call(port, &sid, "upload", json!({ "name": "a.stl", "data": "not base64!" }));
    assert!(err && text.contains("not base64"), "{text}");
    let (err, text, _) = call(port, &sid, "upload", json!({ "name": "a.stl", "path": "/etc/passwd" }));
    assert!(err && text.contains("unknown argument 'path'"), "{text}");
}

#[test]
fn per_ip_rate_limit_and_face_limit() {
    let srv = start(&["--rate", "10", "--max-faces", "2000"], &[]);
    let port = srv.port;
    let sid = open(port, &[]); // 2 requests
    let (err, text, _) = call(port, &sid, "eval", json!({ "code": "s = sphere(1, segs=64)" }));
    assert!(err && text.contains("over this server's limit of 2000 per session"), "{text}");
    let (_, text, _) = call(port, &sid, "inspect", json!({}));
    assert!(text.contains("parts=0"), "the over-limit eval is undone: {text}");
    let mut limited = None;
    for _ in 0..10 {
        let r = send(port, "GET", "/", &[], b"");
        if r.status == 429 {
            limited = Some(r);
            break;
        }
    }
    let r = limited.expect("a 429 within the burst");
    assert!(r.header("retry-after").is_some_and(|v| v.parse::<u64>().unwrap() >= 1));
    assert_eq!(send(port, "GET", "/health", &[], b"").status, 200, "health checks are not limited");
}

#[test]
fn prompts_and_spec_resources_without_files() {
    let srv = start(&[], &[]);
    let port = srv.port;
    let r = post(port, None, &[], &init_msg());
    let caps = &r.json()["result"]["capabilities"];
    assert!(caps["prompts"].is_object() && caps["resources"].is_object(), "{caps}");
    let sid = open(port, &[]);
    let rpc = |method: &str, params: Value| post(port, Some(&sid), &[], &json!({ "jsonrpc": "2.0", "id": 3, "method": method, "params": params })).json();

    let list = rpc("prompts/list", json!({}));
    let names: Vec<&str> = list["result"]["prompts"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["print-part", "fit-parts", "review-model"]);
    let got = rpc("prompts/get", json!({ "name": "fit-parts", "arguments": { "parts": "a lid for a 50 mm box" } }));
    let text = got["result"]["messages"][0]["content"]["text"].as_str().unwrap();
    assert!(text.starts_with("Make a lid for a 50 mm box so they fit"), "{text}");
    assert_eq!(rpc("prompts/get", json!({ "name": "nope" }))["error"]["code"], -32602);

    let list = rpc("resources/list", json!({}));
    let uris: Vec<String> = list["result"]["resources"].as_array().unwrap().iter().map(|r| r["uri"].as_str().unwrap().to_string()).collect();
    assert_eq!(uris[0], "codesculpt://spec");
    assert!(uris.contains(&"codesculpt://spec/maker".to_string()));
    let maker = rpc("resources/read", json!({ "uri": "codesculpt://spec/maker" }));
    assert!(maker["result"]["contents"][0]["text"].as_str().unwrap().contains("lidbox"), "{maker}");

    // a hosted server never reads a file for a resource, not even its own download links
    let (err, text, _) = call(port, &sid, "eval", json!({ "code": "units(\"mm\")\nb = box(20, 10, 4)", "out": ["b.stl"] }));
    assert!(!err, "{text}");
    let dl = text[text.find("http://").unwrap()..].split_whitespace().next().unwrap().to_string();
    for uri in ["file:///etc/passwd", "codesculpt://spec/../../etc/passwd", "/etc/hosts", dl.as_str()] {
        let r = rpc("resources/read", json!({ "uri": uri }));
        assert_eq!(r["error"]["code"], -32002, "{uri}: {r}");
        assert!(r.get("result").is_none(), "{uri}");
    }
}
