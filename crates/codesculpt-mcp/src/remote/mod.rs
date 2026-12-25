//! Remote MCP server: `codesculpt-mcp --http [ADDR]`.
//!
//! MCP Streamable HTTP transport (protocol 2025-11-25, also 2025-06-18, 2025-03-26 and
//! 2024-11-05) on one endpoint, `/mcp`:
//!   POST   one JSON-RPC message (or a batch); requests are answered with JSON, or with an SSE
//!          stream when the client accepts only `text/event-stream`; notifications get 202
//!   GET    405 (the server never starts requests of its own)
//!   DELETE ends the session named by `Mcp-Session-Id`
//! `initialize` opens a session (`Mcp-Session-Id` header); later requests without it get 400,
//! with an ended one 404 and a JSON-RPC error that says why (expired, evicted, deleted).
//!
//! The tools are the stdio server's tools, run by the same handlers (`handle_tool_call_in`),
//! plus `upload`. Remote sessions never touch the server's disk: `load()` reads uploaded files
//! and two built-in examples, and export paths are file names whose bytes come back as download
//! links (`GET /dl/<id>/<name>`), embedded resources (small files) or inline PNGs.
//!
//! Limits: request body cap, per-call deadline (the call runs on its own thread; past the
//! deadline the session goes on with a fresh scene), faces per session, sessions with idle TTL
//! and LRU eviction, concurrent calls, connections, per-IP rate, an optional bearer token,
//! Origin/CORS checks, and a memory guard. One JSON access-log line per request on stderr,
//! with no tokens, no full session ids and no request bodies.

mod config;
mod export;
mod store;

pub(crate) use config::{Config, HELP};
pub(crate) use export::{deliver_made, export_one, file_names, Delivery, MAX_CLIP_BYTES};

use crate::http::{self, Request, Response};
use crate::ToolCallResult;
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use store::{human_bytes, human_duration, lock, Downloads, Ended, RateLimiter, Session, Sessions, UploadSlots};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Newest first; an unknown requested version is answered with the newest.
pub(crate) const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const KEEP_ALIVE_IDLE: Duration = Duration::from_secs(15);
const REQUEST_DEADLINE: Duration = Duration::from_secs(30);
const MAX_REQUESTS_PER_CONN: usize = 1000;
const MAX_BATCH: usize = 32;
/// Stack of a tool-call thread (deep scripts recurse; the stdio server runs on the main thread).
const CALL_STACK: usize = 64 << 20;

pub(crate) struct Server {
    pub(crate) cfg: Config,
    local: SocketAddr,
    sessions: Mutex<Sessions>,
    pub(crate) downloads: Mutex<Downloads>,
    uploads: Mutex<UploadSlots>,
    rate: Mutex<RateLimiter>,
    /// Tool-call threads alive, including calls past their deadline that are still finishing.
    calls: AtomicUsize,
    conns: AtomicUsize,
    tools: Value,
    started: Instant,
}

/// Decrements a counter when dropped (a call thread or connection ended).
struct Slot<'a>(&'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// `n` random bytes as hex, from the OS (`/dev/urandom`), else from std's randomly keyed SipHash.
pub(crate) fn random_hex(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    let from_os = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_ok();
    if !from_os {
        use std::hash::{BuildHasher, Hasher};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        for chunk in bytes.chunks_mut(8) {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_usize(COUNTER.fetch_add(1, Ordering::Relaxed));
            h.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
            let v = h.finish().to_le_bytes();
            chunk.copy_from_slice(&v[..chunk.len()]);
        }
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// RFC 4648 base64 (standard or URL-safe alphabet, padding and whitespace optional).
pub(crate) fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3 + 3);
    let (mut buf, mut bits, mut pad) = (0u32, 0u8, 0usize);
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => {
                pad += 1;
                continue;
            }
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err(format!("invalid base64 byte 0x{b:02x}")),
        };
        if pad > 0 {
            return Err("base64 data after '=' padding".into());
        }
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Ok(out)
}

/// UTC time as `2026-12-19T10:20:30.123Z` (no date crate).
fn utc_now() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs();
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // civil-from-days (Howard Hinnant)
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        d.subsec_millis()
    )
}

/// Constant-time string comparison (tokens).
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn negotiate(requested: Option<&str>) -> &'static str {
    requested
        .and_then(|r| PROTOCOL_VERSIONS.iter().find(|v| **v == r).copied())
        .unwrap_or(PROTOCOL_VERSIONS[0])
}

fn is_loopback_origin(origin: &str) -> bool {
    let Some(rest) = origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")) else {
        return false;
    };
    let host = if rest.starts_with('[') {
        rest.split(']').next().map(|h| format!("{h}]")).unwrap_or_default()
    } else {
        rest.split(':').next().unwrap_or("").to_string()
    };
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]")
}

/// Fields for the access log.
#[derive(Default)]
struct Note {
    rpc: Option<String>,
    tool: Option<String>,
    sid: Option<String>,
    error: Option<bool>,
    why: Option<&'static str>,
}

fn short(s: &str, n: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(n).collect()
}

/// A path for the log, with capabilities (tokens, link ids) removed.
fn log_path(path: &str) -> String {
    for prefix in ["/mcp/", "/dl/", "/upload/"] {
        if path.starts_with(prefix) {
            return format!("{prefix}***");
        }
    }
    short(path, 64)
}

fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

fn rpc_error_response(status: u16, id: Value, code: i64, message: impl Into<String>) -> Response {
    Response::json(status, &rpc_error(id, code, message))
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

impl Server {
    fn new(cfg: Config, local: SocketAddr) -> Self {
        Server {
            cfg,
            local,
            sessions: Mutex::new(Sessions::new()),
            downloads: Mutex::new(Downloads::new()),
            uploads: Mutex::new(UploadSlots::new()),
            rate: Mutex::new(RateLimiter::new()),
            calls: AtomicUsize::new(0),
            conns: AtomicUsize::new(0),
            tools: remote_tools(),
            started: Instant::now(),
        }
    }

    fn client_ip(&self, req: &Request, peer: IpAddr) -> IpAddr {
        let Some(h) = &self.cfg.ip_header else { return peer };
        let Some(v) = req.header(h) else { return peer };
        // x-forwarded-for: the proxy appends the address it saw, so the last entry is the one to trust
        let v = if h == "x-forwarded-for" { v.rsplit(',').next().unwrap_or("") } else { v };
        let v = v.trim().trim_start_matches('[');
        let v = v.split(']').next().unwrap_or(v);
        v.parse().unwrap_or(peer)
    }

    fn origin_allowed(&self, origin: &str) -> bool {
        is_loopback_origin(origin)
            || self.cfg.allow_origins.iter().any(|o| o == "*" || o.eq_ignore_ascii_case(origin))
    }

    fn base_url(&self, req: &Request) -> String {
        if let Some(u) = &self.cfg.public_url {
            return u.clone();
        }
        let first = |v: &str| v.split(',').next().unwrap_or("").trim().to_string();
        let proto = req
            .header("x-forwarded-proto")
            .map(first)
            .filter(|p| p == "https" || p == "http")
            .unwrap_or_else(|| "http".into());
        let host = req
            .header("x-forwarded-host")
            .or_else(|| req.header("host"))
            .map(first)
            .filter(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b)));
        match host {
            Some(h) => format!("{proto}://{h}"),
            None => format!("http://{}", self.local),
        }
    }

    fn end_all(&self, gone: Vec<Arc<Session>>, why: Ended) {
        for s in gone {
            s.end(why);
        }
    }

    fn session(&self, id: &str) -> Result<Arc<Session>, Ended> {
        let got = lock(&self.sessions).get(id, self.cfg.session_ttl, Instant::now());
        got.map_err(|(why, gone)| {
            if let Some(s) = gone {
                s.end(why);
            }
            why
        })
    }

    /// Housekeeping: expired sessions, links and rate buckets.
    fn sweep(&self) {
        let now = Instant::now();
        let gone = lock(&self.sessions).sweep(self.cfg.session_ttl, now);
        self.end_all(gone, Ended::Expired);
        lock(&self.downloads).sweep(now);
        lock(&self.uploads).sweep(now);
        lock(&self.rate).sweep(now);
    }
}

fn remote_tools() -> Value {
    let mut tools = crate::tools_schema();
    if let Some(list) = tools.as_array_mut() {
        for t in list.iter_mut() {
            t["annotations"] = match t["name"].as_str() {
                Some("inspect") => json!({ "readOnlyHint": true, "openWorldHint": false }),
                Some("export") => json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }),
                _ => json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false }),
            };
        }
        list.push(json!({
            "name": "upload",
            "description": "Add a file for load()/outline()/heightmap() in this session: data = base64 bytes (small files), or no data for a one-time URL to PUT the file to (e.g. curl -T part.stl URL).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "File name, e.g. part.stl" },
                    "data": { "type": "string", "description": "Base64 file bytes." }
                },
                "required": ["name"]
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }));
    }
    tools
}

fn instructions(cfg: &Config) -> String {
    format!(
        "Remote CodeSculpt server. Each session has its own scene and ends after {} idle. \
         Paths in out/path/paths are file names: PNG previews come back inline, other files as download links \
         (small ones also embedded). load(), outline() and heightmap() read only files sent with the upload tool \
         and the built-in {}. A call running over {} is stopped and the scene starts empty again.",
        human_duration(cfg.session_ttl),
        store::BUILTIN_NAMES,
        human_duration(cfg.call_timeout)
    )
}

/// Run one tool call in its own thread, with the session's scene, up to the call deadline.
fn call_tool(srv: &Arc<Server>, sess: &Arc<Session>, name: &str, args: Value, base_url: &str) -> ToolCallResult {
    let running = srv.calls.fetch_add(1, Ordering::SeqCst);
    let slot = CallSlot(Arc::clone(srv));
    if running >= srv.cfg.max_calls {
        return ToolCallResult::err(format!(
            "ERR: the server is busy ({running} calls running); retry in a few seconds"
        ));
    }
    let (scene, generation) = match sess.checkout(&srv.cfg, srv.cfg.call_timeout) {
        Ok(x) => x,
        Err(e) => return ToolCallResult::err(e),
    };
    let (tx, rx) = mpsc::channel();
    let worker_sess = Arc::clone(sess);
    let worker_srv = Arc::clone(srv);
    let (tool, base) = (name.to_string(), base_url.to_string());
    let spawned = thread::Builder::new()
        .name("codesculpt-call".into())
        .stack_size(CALL_STACK)
        .spawn(move || {
            let _slot = slot;
            let mut scene = scene;
            let mut delivery = Delivery::new(Arc::clone(&worker_srv), worker_sess.id.clone(), base);
            let max_faces = worker_srv.cfg.max_faces;
            let res = catch_unwind(AssertUnwindSafe(|| run_tool(&mut scene, &tool, &args, &mut delivery, max_faces)))
                .unwrap_or_else(|payload| {
                    let msg = payload
                        .downcast_ref::<&str>()
                        .copied()
                        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                        .unwrap_or("internal panic");
                    ToolCallResult::err(format!("ERR: internal panic in tool '{tool}': {msg}"))
                });
            worker_sess.checkin(scene, generation);
            let _ = tx.send(res);
        });
    if spawned.is_err() {
        sess.cut_off(&srv.cfg, generation);
        return ToolCallResult::err("ERR: the server could not start the call; retry in a few seconds");
    }
    match rx.recv_timeout(srv.cfg.call_timeout) {
        Ok(res) => res,
        Err(mpsc::RecvTimeoutError::Disconnected) => ToolCallResult::err("ERR: the call ended without a result"),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            if let Ok(res) = rx.try_recv() {
                return res; // finished right at the deadline
            }
            sess.cut_off(&srv.cfg, generation);
            ToolCallResult::err(format!(
                "ERR: '{name}' ran longer than this server's {} limit and was stopped. The scene was reset \
                 (parts, checkpoints and undo history are gone; uploaded files are kept). Run it again with \
                 lighter settings (fewer segs, smaller size) or split the script over several eval calls.",
                human_duration(srv.cfg.call_timeout)
            ))
        }
    }
}

/// Counts a running call; dropped when the call's thread ends (even after its deadline).
struct CallSlot(Arc<Server>);

impl Drop for CallSlot {
    fn drop(&mut self) {
        self.0.calls.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The stdio tool handlers, plus the per-session face limit for `eval`.
fn run_tool(scene: &mut codesculpt_core::Scene, name: &str, args: &Value, delivery: &mut Delivery, max_faces: usize) -> ToolCallResult {
    let before = (name == "eval").then(|| scene.clone());
    let mut res = crate::handle_tool_call_in(scene, name, args, &mut crate::Sink::Remote(delivery));
    // core's sandbox message names the HTTP API's `assets`; here files come from the upload tool
    if res.is_error && res.text.contains(" in request assets") {
        res.text = res.text.replace(" in request assets", " with the upload tool (this server reads no files of its own)");
    }
    if let Some(before) = before {
        let faces: usize = scene.placed_nodes().map(|n| n.mesh.faces.len()).sum();
        if faces > max_faces {
            *scene = before;
            return ToolCallResult::err(format!(
                "ERR: the scene would hold {faces} faces, over this server's limit of {max_faces} per session, \
                 so the eval was undone. Use fewer segments, del() parts you no longer need, or tx reset."
            ));
        }
    }
    res
}

/// The `upload` tool: base64 `data`, or a one-time PUT link.
fn upload_tool(srv: &Server, sess: &Session, args: &Value, base_url: &str) -> ToolCallResult {
    let Some(obj) = args.as_object() else {
        return ToolCallResult::err("ERR: tool arguments must be an object");
    };
    if let Some(k) = obj.keys().find(|k| !matches!(k.as_str(), "name" | "data")) {
        return ToolCallResult::err(format!("ERR: upload: unknown argument '{k}' (valid: data, name)"));
    }
    let Some(raw) = obj.get("name").and_then(Value::as_str) else {
        return ToolCallResult::err("ERR: missing 'name' string");
    };
    let name = match export::file_name(raw) {
        Ok(n) => n,
        Err(e) => return ToolCallResult::err(e),
    };
    let cap = srv.cfg.max_upload;
    match obj.get("data") {
        Some(Value::String(b64)) => {
            if b64.len() / 4 * 3 > cap + 3 {
                return ToolCallResult::err(format!("ERR: '{name}' is over this server's {} upload limit", human_bytes(cap)));
            }
            let bytes = match base64_decode(b64) {
                Ok(b) => b,
                Err(e) => return ToolCallResult::err(format!("ERR: 'data' is not base64: {e}")),
            };
            if bytes.len() > cap {
                return ToolCallResult::err(format!("ERR: '{name}' is over this server's {} upload limit", human_bytes(cap)));
            }
            let n = bytes.len();
            match sess.add_upload(&srv.cfg, &name, bytes) {
                Ok(()) => ToolCallResult::ok(crate::ToolOk::text(format!(
                    "OK uploaded '{name}' ({}): load(\"{name}\") reads it in this session",
                    human_bytes(n)
                ))),
                Err(e) => ToolCallResult::err(e),
            }
        }
        None | Some(Value::Null) => {
            let id = random_hex(16);
            if let Err(e) = lock(&srv.uploads).insert(id.clone(), &sess.id, &name, Instant::now()) {
                return ToolCallResult::err(e);
            }
            let url = format!("{base_url}/upload/{id}");
            ToolCallResult::ok(crate::ToolOk::text(format!(
                "OK send the bytes of '{name}' with one HTTP PUT to {url} within {} (one use, up to {}), \
                 e.g. curl -sS -T {name} '{url}'. Then load(\"{name}\") reads it in this session.",
                human_duration(store::UPLOAD_LINK_TTL),
                human_bytes(cap)
            )))
        }
        Some(other) => ToolCallResult::err(format!("ERR: 'data' must be a base64 string, got {other}")),
    }
}

/// One JSON-RPC message of an established session. `None` for notifications and responses.
fn handle_message(srv: &Arc<Server>, sess: &Arc<Session>, msg: &Value, base_url: &str, note: &mut Note) -> Option<Value> {
    let Some(obj) = msg.as_object() else {
        return Some(rpc_error(Value::Null, -32600, "invalid request: expected a JSON-RPC object"));
    };
    let method = obj.get("method").and_then(Value::as_str);
    let id = obj.get("id").cloned();
    let (method, id) = match (method, id) {
        (Some(m), Some(id)) => (m, id),
        (Some(m), None) => {
            note.rpc.get_or_insert_with(|| short(m, 40));
            return None; // notification
        }
        (None, Some(id)) if !obj.contains_key("result") && !obj.contains_key("error") => {
            return Some(rpc_error(id, -32600, "invalid request: missing 'method'"));
        }
        (None, _) => return None, // a response to a server request: there are none
    };
    note.rpc.get_or_insert_with(|| short(method, 40));
    Some(match method {
        "ping" => rpc_result(id, json!({})),
        "tools/list" => rpc_result(id, json!({ "tools": srv.tools })),
        // compiled-in text only: no file is read for a prompt or a resource
        "prompts/list" => rpc_result(id, crate::prompts::prompts_list()),
        "prompts/get" => match crate::prompts::prompt_get(obj.get("params").unwrap_or(&Value::Null)) {
            Ok(res) => rpc_result(id, res),
            Err(msg) => rpc_error(id, crate::prompts::INVALID_PARAMS, msg),
        },
        "resources/list" => rpc_result(id, crate::prompts::resources_list()),
        "resources/read" => match crate::prompts::resource_read(obj.get("params").unwrap_or(&Value::Null)) {
            Ok(res) => rpc_result(id, res),
            Err((code, msg)) => rpc_error(id, code, msg),
        },
        "tools/call" => {
            let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(rpc_error(id, -32602, "tools/call needs params.name"));
            };
            note.tool = Some(short(name, 32));
            let args = match params.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(a) => a.clone(),
            };
            let res = match name {
                "upload" => upload_tool(srv, sess, &args, base_url),
                "eval" | "inspect" | "tx" | "export" => call_tool(srv, sess, name, args, base_url),
                other => ToolCallResult::err(format!(
                    "ERR: unknown tool '{}' (valid: eval, inspect, tx, export, upload)",
                    short(other, 64)
                )),
            };
            let (content, is_error) = crate::tool_call_content(res);
            note.error = Some(is_error);
            rpc_result(id, json!({ "content": content, "isError": is_error }))
        }
        "initialize" => rpc_error(id, -32600, "this session is already initialized; send initialize without Mcp-Session-Id for a new one"),
        other => rpc_error(id, -32601, format!("method not found: {}", short(other, 64))),
    })
}

/// Answer with JSON, or as an SSE stream for clients that accept only that.
fn rpc_response(payload: Value, sse: bool) -> Response {
    if !sse {
        return Response::json(200, &payload);
    }
    let msgs = match payload {
        Value::Array(a) => a,
        v => vec![v],
    };
    let mut body = String::new();
    for m in msgs {
        body.push_str("event: message\ndata: ");
        body.push_str(&m.to_string());
        body.push_str("\n\n");
    }
    Response::new(200, "text/event-stream", body.into_bytes()).header("Cache-Control", "no-cache")
}

fn mcp_post(srv: &Arc<Server>, req: &Request, note: &mut Note) -> Response {
    let accept = req.header("accept").unwrap_or("*/*").to_ascii_lowercase();
    let json_ok = accept.contains("application/json") || accept.contains("*/*") || accept.contains("application/*");
    let sse_ok = accept.contains("text/event-stream");
    if !json_ok && !sse_ok {
        return rpc_error_response(406, Value::Null, -32600, "Accept must include application/json or text/event-stream");
    }
    let sse = !json_ok;
    if let Some(v) = req.header("mcp-protocol-version") {
        if !PROTOCOL_VERSIONS.contains(&v) {
            return rpc_error_response(
                400,
                Value::Null,
                -32600,
                format!("unsupported MCP-Protocol-Version '{}' (supported: {})", short(v, 32), PROTOCOL_VERSIONS.join(", ")),
            );
        }
    }
    let body: Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(e) => return rpc_error_response(400, Value::Null, -32700, format!("parse error: {e}")),
    };
    let (msgs, batch) = match body {
        Value::Array(a) => (a, true),
        v => (vec![v], false),
    };
    if msgs.is_empty() || msgs.len() > MAX_BATCH {
        return rpc_error_response(400, Value::Null, -32600, format!("a batch holds 1 to {MAX_BATCH} messages"));
    }
    if msgs.iter().any(|m| m.get("method").and_then(Value::as_str) == Some("initialize")) {
        if batch {
            return rpc_error_response(400, Value::Null, -32600, "initialize must be sent on its own, not in a batch");
        }
        return initialize(srv, &msgs[0], sse, note);
    }
    let first_id = msgs.first().and_then(|m| m.get("id")).cloned().unwrap_or(Value::Null);
    let Some(sid) = req.header("mcp-session-id") else {
        return rpc_error_response(400, first_id, -32600, "missing Mcp-Session-Id header: send initialize first");
    };
    note.sid = Some(short(sid, 8));
    let sess = match srv.session(sid) {
        Ok(s) => s,
        Err(why) => {
            note.why = Some("session");
            return rpc_error_response(404, first_id, -32001, store::ended_text(why, &srv.cfg));
        }
    };
    let base = srv.base_url(req);
    let mut out: Vec<Value> = msgs.iter().filter_map(|m| handle_message(srv, &sess, m, &base, note)).collect();
    sess.touch();
    if out.is_empty() {
        return Response::empty(202);
    }
    let payload = if batch { Value::Array(out) } else { out.remove(0) };
    rpc_response(payload, sse)
}

fn initialize(srv: &Arc<Server>, msg: &Value, sse: bool, note: &mut Note) -> Response {
    note.rpc = Some("initialize".into());
    let Some(id) = msg.get("id").cloned() else {
        return rpc_error_response(400, Value::Null, -32600, "initialize is a request: it needs an id");
    };
    let version = negotiate(msg.pointer("/params/protocolVersion").and_then(Value::as_str));
    let session = Arc::new(Session::new(random_hex(16), &srv.cfg));
    let inserted = lock(&srv.sessions).insert(Arc::clone(&session), srv.cfg.max_sessions, srv.cfg.session_ttl, Instant::now());
    match inserted {
        Ok(gone) => srv.end_all(gone, Ended::Evicted),
        Err(()) => {
            note.why = Some("capacity");
            return rpc_error_response(503, id, -32000, "the server is at its session limit and every session is busy; retry shortly")
                .header("Retry-After", "5");
        }
    }
    note.sid = Some(short(&session.id, 8));
    let result = json!({
        "protocolVersion": version,
        "capabilities": {
            "tools": { "listChanged": false },
            "prompts": { "listChanged": false },
            "resources": { "listChanged": false, "subscribe": false }
        },
        "serverInfo": { "name": "codesculpt-mcp", "title": "CodeSculpt", "version": VERSION },
        "instructions": instructions(&srv.cfg),
    });
    rpc_response(rpc_result(id, result), sse).header("Mcp-Session-Id", session.id.clone())
}

fn mcp_delete(srv: &Server, req: &Request, note: &mut Note) -> Response {
    let Some(sid) = req.header("mcp-session-id") else {
        return rpc_error_response(400, Value::Null, -32600, "missing Mcp-Session-Id header");
    };
    note.sid = Some(short(sid, 8));
    let removed = lock(&srv.sessions).remove(sid, Ended::Deleted, Instant::now());
    match removed {
        Some(s) => {
            s.end(Ended::Deleted);
            lock(&srv.downloads).remove_session(&s.id);
            Response::empty(204)
        }
        None => rpc_error_response(404, Value::Null, -32001, store::ended_text(Ended::Unknown, &srv.cfg)),
    }
}

fn download(srv: &Server, path: &str) -> Response {
    let id = path.trim_start_matches("/dl/").split('/').next().unwrap_or("");
    let found = lock(&srv.downloads).get(id, Instant::now());
    let Some((name, mime, bytes)) = found else {
        return Response::text(404, "This download link has expired or never existed. Export the file again for a new link.\n");
    };
    Response::new(200, mime, bytes.to_vec())
        .header("Content-Disposition", format!("attachment; filename=\"{name}\""))
        .header("Cache-Control", "no-store")
        .header("Content-Security-Policy", "sandbox; default-src 'none'")
        .header("Referrer-Policy", "no-referrer")
}

fn upload_put(srv: &Server, req: &mut Request, path: &str) -> Response {
    let id = path.trim_start_matches("/upload/");
    let slot = lock(&srv.uploads).take(id, Instant::now());
    let Some(slot) = slot else {
        return Response::json(404, &json!({ "ok": false, "error": "upload link expired or already used: call the upload tool again" }));
    };
    if req.body.len() > srv.cfg.max_upload {
        return Response::json(413, &json!({ "ok": false, "error": format!("over the {} upload limit", human_bytes(srv.cfg.max_upload)) }));
    }
    let sess = match srv.session(&slot.session) {
        Ok(s) => s,
        Err(why) => return Response::json(404, &json!({ "ok": false, "error": store::ended_text(why, &srv.cfg) })),
    };
    let bytes = std::mem::take(&mut req.body);
    let n = bytes.len();
    match sess.add_upload(&srv.cfg, &slot.name, bytes) {
        Ok(()) => Response::json(200, &json!({ "ok": true, "name": slot.name, "bytes": n })),
        Err(e) => Response::json(409, &json!({ "ok": false, "error": e })),
    }
}

fn preflight(srv: &Server, req: &Request) -> Response {
    match req.header("origin") {
        Some(o) if srv.origin_allowed(o) => Response::empty(204)
            .header("Access-Control-Allow-Methods", "GET, POST, PUT, DELETE, OPTIONS")
            .header(
                "Access-Control-Allow-Headers",
                "Authorization, Content-Type, Accept, Mcp-Session-Id, MCP-Protocol-Version, Last-Event-ID",
            )
            .header("Access-Control-Max-Age", "600"),
        Some(_) => Response::text(403, "origin not allowed\n"),
        None => Response::empty(204).header("Allow", "GET, POST, PUT, DELETE, OPTIONS"),
    }
}

fn authorized(srv: &Server, req: &Request, path_token: Option<&str>) -> bool {
    if srv.cfg.tokens.is_empty() {
        return true;
    }
    let given = path_token.or_else(|| {
        req.header("authorization").and_then(|h| {
            let (scheme, rest) = h.split_once(' ')?;
            scheme.eq_ignore_ascii_case("bearer").then(|| rest.trim())
        })
    });
    given.is_some_and(|g| srv.cfg.tokens.iter().any(|t| same(t, g)))
}

/// Route one request. Returns the response and what the access log should say.
fn route(srv: &Arc<Server>, req: &mut Request, peer: IpAddr) -> (Response, Note, IpAddr) {
    let mut note = Note::default();
    let ip = srv.client_ip(req, peer);
    let path = req.path.clone();
    let method = req.method.clone();
    if srv.cfg.deny_ips.contains(&ip) {
        return (Response::text(403, "forbidden\n"), note, ip);
    }
    if path == "/health" && matches!(method.as_str(), "GET" | "HEAD") {
        let body = json!({
            "status": "ok",
            "version": VERSION,
            "sessions": lock(&srv.sessions).len(),
            "calls": srv.calls.load(Ordering::SeqCst),
            "download_bytes": lock(&srv.downloads).total(),
            "uptime_s": srv.started.elapsed().as_secs(),
        });
        return (Response::json(200, &body).header("Cache-Control", "no-store"), note, ip);
    }
    if let Err(wait) = lock(&srv.rate).check(ip, srv.cfg.rate_per_min, Instant::now()) {
        note.why = Some("rate");
        let resp = rpc_error_response(429, Value::Null, -32000, format!("too many requests: retry in {wait} s"))
            .header("Retry-After", wait.to_string());
        return (resp, note, ip);
    }
    let origin = req.header("origin").map(str::to_string);
    let origin_ok = origin.as_deref().is_none_or(|o| srv.origin_allowed(o));
    let mut resp = if method == "OPTIONS" {
        preflight(srv, req)
    } else if !origin_ok && (path == "/mcp" || path.starts_with("/mcp/") || path.starts_with("/upload/")) {
        note.why = Some("origin");
        Response::text(403, "origin not allowed\n")
    } else if path == "/mcp" || path.starts_with("/mcp/") {
        let path_token = path.strip_prefix("/mcp/");
        if path_token.is_some() && srv.cfg.tokens.is_empty() {
            Response::text(404, "not found\n")
        } else if !authorized(srv, req, path_token) {
            note.why = Some("auth");
            rpc_error_response(401, Value::Null, -32001, "missing or wrong bearer token")
                .header("WWW-Authenticate", "Bearer realm=\"codesculpt\"")
        } else {
            match method.as_str() {
                "POST" => mcp_post(srv, req, &mut note),
                "DELETE" => mcp_delete(srv, req, &mut note),
                _ => Response::text(405, "use POST for MCP messages and DELETE to end a session; this server opens no SSE stream on GET\n")
                    .header("Allow", "POST, DELETE, OPTIONS"),
            }
        }
    } else if path.starts_with("/dl/") && matches!(method.as_str(), "GET" | "HEAD") {
        download(srv, &path)
    } else if path.starts_with("/upload/") && matches!(method.as_str(), "PUT" | "POST") {
        upload_put(srv, req, &path)
    } else if path == "/" && matches!(method.as_str(), "GET" | "HEAD") {
        Response::text(
            200,
            &format!("CodeSculpt MCP server {VERSION}. Connect an MCP client to {}/mcp (Streamable HTTP).\n", srv.base_url(req)),
        )
    } else {
        Response::text(404, "not found\n")
    };
    if let Some(o) = origin.filter(|o| srv.origin_allowed(o)) {
        let any = srv.cfg.allow_origins.iter().any(|a| a == "*");
        resp = resp
            .header("Access-Control-Allow-Origin", if any { "*".to_string() } else { o })
            .header("Access-Control-Expose-Headers", "Mcp-Session-Id, MCP-Protocol-Version, WWW-Authenticate")
            .header("Vary", "Origin");
    }
    (resp, note, ip)
}

#[expect(clippy::too_many_arguments, reason = "one log line, plain fields")]
fn access_log(ip: IpAddr, method: &str, path: &str, status: u16, ms: f64, bytes_in: usize, bytes_out: usize, note: &Note) {
    let mut m = Map::new();
    m.insert("ts".into(), json!(utc_now()));
    m.insert("ip".into(), json!(ip.to_string()));
    m.insert("method".into(), json!(short(method, 10)));
    m.insert("path".into(), json!(log_path(path)));
    m.insert("status".into(), json!(status));
    m.insert("ms".into(), json!((ms * 10.0).round() / 10.0));
    m.insert("in".into(), json!(bytes_in));
    m.insert("out".into(), json!(bytes_out));
    for (k, v) in [("rpc", &note.rpc), ("tool", &note.tool), ("sid", &note.sid)] {
        if let Some(v) = v {
            m.insert(k.into(), json!(v));
        }
    }
    if let Some(e) = note.error {
        m.insert("tool_error".into(), json!(e));
    }
    if let Some(w) = note.why {
        m.insert("refused".into(), json!(w));
    }
    eprintln!("{}", Value::Object(m));
}

fn serve_conn(srv: &Arc<Server>, stream: TcpStream, peer: SocketAddr) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
    let Ok(mut writer) = stream.try_clone() else { return };
    let mut reader = BufReader::with_capacity(64 * 1024, stream);
    for n in 0..MAX_REQUESTS_PER_CONN {
        // wait for the next request on a kept-alive connection
        let _ = reader.get_ref().set_read_timeout(Some(KEEP_ALIVE_IDLE));
        match reader.fill_buf() {
            Ok([]) | Err(_) => return,
            Ok(_) => {}
        }
        let t0 = Instant::now();
        let deadline = t0 + REQUEST_DEADLINE;
        let read = http::read_request(
            &mut reader,
            srv.cfg.max_body,
            |r: &mut BufReader<TcpStream>| match deadline.checked_duration_since(Instant::now()) {
                Some(left) if !left.is_zero() => r.get_ref().set_read_timeout(Some(left)).is_ok(),
                _ => false,
            },
            || writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").and_then(|()| writer.flush()).is_ok(),
        );
        let mut req = match read {
            Ok(r) => r,
            Err(e) => {
                if let Some((status, msg)) = e.status() {
                    let resp = Response::text(status, &format!("{msg}\n"));
                    let _ = http::write_response(&mut writer, &resp, false, false);
                    access_log(peer.ip(), "-", "-", status, t0.elapsed().as_secs_f64() * 1000.0, 0, resp.body.len(), &Note::default());
                    let _ = writer.shutdown(std::net::Shutdown::Write);
                    let _ = reader.get_ref().set_read_timeout(Some(Duration::from_secs(1)));
                    http::linger(&mut reader, 4 << 20);
                }
                return;
            }
        };
        let keep = req.keep_alive() && n + 1 < MAX_REQUESTS_PER_CONN;
        let head = req.method == "HEAD";
        let bytes_in = req.body.len();
        let routed = catch_unwind(AssertUnwindSafe(|| route(srv, &mut req, peer.ip())));
        let (resp, note, ip) = routed.unwrap_or_else(|_| {
            (Response::text(500, "internal error\n"), Note::default(), peer.ip())
        });
        let wrote = http::write_response(&mut writer, &resp, keep, head);
        access_log(ip, &req.method, &req.path, resp.status, t0.elapsed().as_secs_f64() * 1000.0, bytes_in, resp.body.len(), &note);
        if wrote.is_err() || !keep {
            return;
        }
    }
}

/// Resident memory in MiB (Linux), else None.
fn rss_mb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

/// The container's memory limit in MiB (cgroup v2, then v1), if there is one.
fn cgroup_limit_mb() -> Option<u64> {
    for path in ["/sys/fs/cgroup/memory.max", "/sys/fs/cgroup/memory/memory.limit_in_bytes"] {
        if let Some(bytes) = std::fs::read_to_string(path).ok().and_then(|s| s.trim().parse::<u64>().ok()) {
            if bytes < 1 << 50 {
                return Some(bytes >> 20);
            }
        }
    }
    None
}

/// Memory guard: at 80% of the limit drop idle sessions (least recently used first); at the
/// limit exit, so the platform restarts a clean process instead of the kernel killing it later.
fn memory_guard(srv: Arc<Server>, limit_mb: u64) {
    let mut shed_logged = false;
    loop {
        thread::sleep(Duration::from_secs(1));
        let Some(rss) = rss_mb() else { return };
        if rss >= limit_mb {
            eprintln!("{}", json!({ "ts": utc_now(), "event": "memory_limit", "rss_mb": rss, "limit_mb": limit_mb, "action": "exit" }));
            std::process::exit(70);
        }
        if rss * 10 >= limit_mb * 8 {
            let gone = lock(&srv.sessions).shed(Duration::from_secs(60), Instant::now());
            let n = gone.len();
            srv.end_all(gone, Ended::Evicted);
            lock(&srv.downloads).sweep(Instant::now());
            if !shed_logged || n > 0 {
                eprintln!("{}", json!({ "ts": utc_now(), "event": "memory_high", "rss_mb": rss, "limit_mb": limit_mb, "sessions_dropped": n }));
            }
            shed_logged = true;
            if n == 0 && rss * 10 >= limit_mb * 9 {
                lock(&srv.downloads).clear();
            }
        } else {
            shed_logged = false;
        }
    }
}

/// Run the server until the process is stopped.
pub(crate) fn serve(cfg: Config) -> Result<(), String> {
    let listener = TcpListener::bind(&cfg.bind).map_err(|e| format!("cannot listen on {}: {e}", cfg.bind))?;
    let local = listener.local_addr().map_err(|e| e.to_string())?;
    let srv = Arc::new(Server::new(cfg, local));
    let cfg = &srv.cfg;
    eprintln!(
        "codesculpt-mcp {VERSION}: MCP over HTTP on http://{local}/mcp (auth: {}; sessions <= {}, idle {}; calls <= {} at once, {} each)",
        if cfg.tokens.is_empty() { "none" } else { "bearer token" },
        cfg.max_sessions,
        human_duration(cfg.session_ttl),
        cfg.max_calls,
        human_duration(cfg.call_timeout)
    );
    if cfg.tokens.is_empty() && !local.ip().is_loopback() {
        eprintln!("WARN: no --token: anyone who can reach {local} can use this server (and its CPU)");
    }
    if cfg.public_url.is_none() && !local.ip().is_loopback() {
        eprintln!("NOTE: no --public-url: download links use the request's Host header");
    }
    let janitor = Arc::clone(&srv);
    let every = (srv.cfg.session_ttl / 4).clamp(Duration::from_secs(1), Duration::from_secs(30));
    let _ = thread::Builder::new().name("codesculpt-janitor".into()).spawn(move || loop {
        thread::sleep(every);
        janitor.sweep();
    });
    let limit = match srv.cfg.max_rss_mb {
        Some(0) => None,
        Some(mb) => Some(mb),
        None => cgroup_limit_mb().map(|mb| mb * 9 / 10),
    };
    if let (Some(limit), Some(_)) = (limit, rss_mb()) {
        let guard = Arc::clone(&srv);
        let _ = thread::Builder::new().name("codesculpt-memory".into()).spawn(move || memory_guard(guard, limit));
    }

    for incoming in listener.incoming() {
        let stream = match incoming {
            Ok(s) => s,
            Err(_) => {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
        };
        let peer = match stream.peer_addr() {
            Ok(p) => p,
            Err(_) => continue,
        };
        if srv.conns.fetch_add(1, Ordering::SeqCst) >= srv.cfg.max_conns {
            srv.conns.fetch_sub(1, Ordering::SeqCst);
            let mut s = stream;
            let _ = s.set_write_timeout(Some(Duration::from_millis(250)));
            let resp = Response::text(503, "too many connections; retry shortly\n").header("Retry-After", "1");
            let _ = http::write_response(&mut s, &resp, false, false);
            continue;
        }
        let conn_srv = Arc::clone(&srv);
        let spawned = thread::Builder::new().name("codesculpt-conn".into()).spawn(move || {
            let _slot = Slot(&conn_srv.conns);
            serve_conn(&conn_srv, stream, peer);
        });
        if spawned.is_err() {
            srv.conns.fetch_sub(1, Ordering::SeqCst);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trip_and_errors() {
        for data in [&b""[..], b"f", b"fo", b"foo", b"foob", &[0, 255, 7, 128, 64]] {
            assert_eq!(base64_decode(&crate::base64_encode(data)).unwrap(), data);
        }
        assert_eq!(base64_decode("Zm9v\nYmFy").unwrap(), b"foobar");
        assert_eq!(base64_decode("_-8").unwrap(), [0xff, 0xef]);
        assert!(base64_decode("Zm9v!").is_err());
        assert!(base64_decode("Zg==Zg").is_err());
    }

    #[test]
    fn protocol_negotiation() {
        assert_eq!(negotiate(Some("2025-06-18")), "2025-06-18");
        assert_eq!(negotiate(Some("2024-11-05")), "2024-11-05");
        assert_eq!(negotiate(Some("2099-01-01")), PROTOCOL_VERSIONS[0]);
        assert_eq!(negotiate(None), PROTOCOL_VERSIONS[0]);
    }

    #[test]
    fn ids_logs_and_origins() {
        let a = random_hex(16);
        assert_eq!(a.len(), 32);
        assert_ne!(a, random_hex(16));
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
        assert_eq!(log_path("/mcp/secret-token"), "/mcp/***");
        assert_eq!(log_path("/dl/abcd/x.stl"), "/dl/***");
        assert_eq!(log_path("/mcp"), "/mcp");
        assert!(is_loopback_origin("http://localhost:6274"));
        assert!(is_loopback_origin("http://[::1]:3000"));
        assert!(!is_loopback_origin("http://localhost.evil.example"));
        assert!(!is_loopback_origin("https://example.com"));
        let ts = utc_now();
        assert_eq!(ts.len(), 24, "{ts}");
        assert!(ts.ends_with('Z') && ts.as_bytes()[10] == b'T', "{ts}");
    }

    #[test]
    fn remote_tools_are_the_stdio_tools_plus_upload() {
        let tools = remote_tools();
        let list = tools.as_array().unwrap();
        let stdio = crate::tools_schema();
        for (remote, local) in list.iter().zip(stdio.as_array().unwrap()) {
            assert_eq!(remote["name"], local["name"]);
            assert_eq!(remote["description"], local["description"]);
            assert_eq!(remote["inputSchema"], local["inputSchema"]);
        }
        assert_eq!(list.len(), 5);
        assert_eq!(list[4]["name"], "upload");
    }

    /// Remote exports are the bytes the stdio server writes to disk, for every format.
    #[test]
    fn remote_export_bytes_match_disk_exports() {
        let dir = std::env::temp_dir().join(format!("codesculpt-remote-parity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let args: Vec<String> = vec!["--http".into(), "--inline-max".into(), "100M".into()];
        let cfg = Config::from_args(&args, |_| None).unwrap().unwrap();
        let srv = Arc::new(Server::new(cfg, "127.0.0.1:1".parse().unwrap()));
        let code = "units(\"mm\")\nbase = box(20, 10, 4) | color(0.8, 0.2, 0.2)\npeg = cyl(3, 8, at=(30, 0, 0))";
        for (is_scene, part) in [(false, None), (true, None), (false, Some("base"))] {
            for name in ["a.stl", "a.obj", "a.glb", "a.3mf", "a.bambu.3mf", "a.step", "a.svg", "a.html", "a.png"] {
                let mut local = codesculpt_core::Scene::new();
                let mut remote = codesculpt_core::Scene::new();
                for s in [&mut local, &mut remote] {
                    let r = crate::handle_tool_call(s, "eval", &json!({ "code": code }));
                    assert!(!r.is_error, "{}", r.text);
                }
                let path = dir.join(name);
                let _ = std::fs::remove_file(&path);
                let opts = crate::ExportOptions { part, is_scene, size: 64, view: "iso", script: None };
                let (disk_msg, _) = crate::export_single_path(&mut local, path.to_str().unwrap(), &opts).unwrap();
                let disk = std::fs::read(&path).unwrap();
                let mut delivery = Delivery::new(Arc::clone(&srv), "s".into(), "http://h".into());
                let (msg, png) = export_one(&mut remote, &mut delivery, name, part, is_scene, 64, "iso").unwrap();
                let bytes = match png {
                    Some(b) => b,
                    None => {
                        let res = delivery.take_resources();
                        assert_eq!(res.len(), 1, "{name}: {msg}");
                        base64_decode(res[0]["resource"]["blob"].as_str().unwrap()).unwrap()
                    }
                };
                let what = format!("{name} scene={is_scene} part={part:?}");
                assert_eq!(bytes.len(), disk.len(), "{what}");
                assert!(bytes == disk, "{what}: bytes differ");
                // same report line, with the file name in place of the disk path
                let disk_first = disk_msg.replace(path.to_str().unwrap(), name);
                let strip_ms = |s: &str| s.split(" [").next().unwrap_or(s).to_string();
                assert_eq!(strip_ms(msg.lines().next().unwrap()), strip_ms(&disk_first), "{what}");
            }
        }
        let mut scene = codesculpt_core::Scene::new();
        let r = crate::handle_tool_call(&mut scene, "eval", &json!({ "code": "b = box(1,1,1)" }));
        assert!(!r.is_error);
        let mut delivery = Delivery::new(Arc::clone(&srv), "s".into(), "http://h".into());
        let e = export_one(&mut scene, &mut delivery, "b.blend", None, false, 64, "iso").unwrap_err();
        assert!(e.contains("needs Blender on the server"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `eval(out=["x.html"])` of a script with `param()` gives a customizer page here too.
    #[cfg(feature = "customizer")]
    #[test]
    fn remote_html_of_a_script_with_params_is_a_customizer() {
        let args: Vec<String> = vec!["--http".into(), "--inline-max".into(), "100M".into()];
        let cfg = Config::from_args(&args, |_| None).unwrap().unwrap();
        let srv = Arc::new(Server::new(cfg, "127.0.0.1:1".parse().unwrap()));
        let mut scene = codesculpt_core::Scene::new();
        let mut delivery = Delivery::new(Arc::clone(&srv), "s".into(), "http://h".into());
        let code = "units(\"mm\")\nw = param(\"w\", 20, min=10, max=40)\nb = box(w, 10, 2)";
        let args = json!({ "code": code, "params": { "w": 30 }, "out": ["dir/plate.html"] });
        let ok = crate::handle_tool_call_result(&mut scene, "eval", &args, &mut crate::Sink::Remote(&mut delivery)).unwrap();
        assert!(ok.text.contains("OK exported customizer 'plate.html'") && ok.text.contains("params: w=30"), "{}", ok.text);
        assert_eq!(ok.resources.len(), 1, "{}", ok.text);
        let page = base64_decode(ok.resources[0]["resource"]["blob"].as_str().unwrap()).unwrap();
        let page = String::from_utf8(page).unwrap();
        assert!(page.contains("id=\"cs-custom\"") && page.contains("id=\"cs-engine\"") && page.contains("\"file\":\"plate\""));
    }

    /// Clips on a hosted server are encoded in memory and handed out as links, never written to
    /// its disk; path-traced clips and one-file-per-frame sequences are refused.
    #[test]
    fn remote_clips_are_links_and_slow_or_many_file_clips_are_refused() {
        let cfg = |extra: &[&str]| {
            let mut args: Vec<String> = vec!["--http".into(), "--inline-max".into(), "100M".into()];
            args.extend(extra.iter().map(|s| s.to_string()));
            Arc::new(Server::new(Config::from_args(&args, |_| None).unwrap().unwrap(), "127.0.0.1:1".parse().unwrap()))
        };
        let srv = cfg(&[]);
        let call = |srv: &Arc<Server>, tool: &str, args: Value| {
            let mut scene = codesculpt_core::Scene::new();
            let mut delivery = Delivery::new(Arc::clone(srv), "s".into(), "http://h".into());
            crate::handle_tool_call_in(&mut scene, tool, &args, &mut crate::Sink::Remote(&mut delivery))
        };
        let code = "animate(frames=4)\nb = box(10, 10, 5 + 5 * t)";
        let name = format!("clip-{}.gif", std::process::id());
        let r = call(&srv, "eval", json!({ "code": code, "out": [&name], "size": 128 }));
        assert!(!r.is_error, "{}", r.text);
        assert!(r.text.contains("ANIM: 4 frames"), "{}", r.text);
        assert!(r.text.contains(&format!("file '{name}': http://h/dl/")), "{}", r.text);
        assert!(!std::path::Path::new(&name).exists(), "a hosted clip is never written to disk");
        assert_eq!(r.png_blocks.len(), 1, "frame 0 inline");
        assert_eq!(r.resources.len(), 1, "{}", r.text);
        assert_eq!(r.resources[0]["resource"]["mimeType"], "image/gif");
        let gif = base64_decode(r.resources[0]["resource"]["blob"].as_str().unwrap()).unwrap();
        assert!(gif.starts_with(b"GIF89a"));
        // export turns the scene as it is
        let mut scene = codesculpt_core::Scene::new();
        assert!(!crate::handle_tool_call(&mut scene, "eval", &json!({ "code": "b = box(10, 10, 5)" })).is_error);
        let mut delivery = Delivery::new(Arc::clone(&srv), "s".into(), "http://h".into());
        let r = crate::handle_tool_call_in(&mut scene, "export", &json!({ "paths": ["spin.y4m"], "size": 128 }), &mut crate::Sink::Remote(&mut delivery));
        assert!(!r.is_error && r.text.contains("ANIM: 48 frames") && r.text.contains("file 'spin.y4m': http://h/dl/"), "{}", r.text);
        assert!(!std::path::Path::new("spin.y4m").exists());
        // refused: path-traced clips (minutes, over the per-call limit) and PNG sequences
        let r = call(&srv, "eval", json!({ "code": code, "out": ["c.studio.gif"] }));
        assert!(r.is_error && r.text.contains("path-traced clip") && r.text.contains("30 s limit per call"), "{}", r.text);
        let r = call(&srv, "eval", json!({ "code": code, "out": ["f.png"] }));
        assert!(r.is_error && r.text.contains("one file per frame"), "{}", r.text);
        // a frame over the face limit fails, though frame 0 is small
        let small = cfg(&["--max-faces", "300"]);
        let r = call(&small, "eval", json!({ "code": "animate(frames=3)\nb = sphere(5, segs=8 + 16 * frame)", "out": ["s.gif"] }));
        assert!(r.is_error && r.text.contains("over the limit of 300 per frame"), "{}", r.text);
        // the per-file limit still holds, with advice for clips
        let tiny = cfg(&["--max-export", "1k"]);
        let r = call(&tiny, "eval", json!({ "code": code, "out": ["big.gif"], "size": 512 }));
        assert!(r.is_error && r.text.contains("limit per file") && r.text.contains("fewer frames"), "{}", r.text);
    }
}
