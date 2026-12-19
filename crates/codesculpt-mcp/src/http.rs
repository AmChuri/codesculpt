//! Minimal HTTP/1.1 for the remote MCP server: one request at a time per connection, keep-alive,
//! `Content-Length` or chunked bodies with a size cap, `Expect: 100-continue`, read deadlines.
//! No TLS: run it behind the platform's HTTPS proxy (Fly.io, Render, Railway, Cloudflare).

use std::io::{self, BufRead, Read, Write};

const MAX_LINE: usize = 16 * 1024;
const MAX_HEADERS: usize = 100;

#[derive(Debug)]
pub(crate) struct Request {
    pub method: String,
    /// Path without the query string.
    pub path: String,
    pub http11: bool,
    /// Header names in lower case, in arrival order.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// HTTP/1.1 keeps the connection unless `Connection: close`; HTTP/1.0 closes unless keep-alive.
    pub fn keep_alive(&self) -> bool {
        let conn = self.header("connection").unwrap_or("").to_ascii_lowercase();
        if self.http11 {
            !conn.split(',').any(|t| t.trim() == "close")
        } else {
            conn.split(',').any(|t| t.trim() == "keep-alive")
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ReadError {
    /// The peer closed the connection before a request started.
    Closed,
    TimedOut,
    /// The body is larger than the cap (`Content-Length` or chunked total).
    TooLarge,
    HeaderTooLarge,
    Bad(&'static str),
    Unsupported(&'static str),
}

impl ReadError {
    /// Status code and message for the error response (None: close without answering).
    pub fn status(&self) -> Option<(u16, &'static str)> {
        match self {
            ReadError::Closed => None,
            ReadError::TimedOut => Some((408, "request read timed out")),
            ReadError::TooLarge => Some((413, "request body is larger than this server accepts")),
            ReadError::HeaderTooLarge => Some((431, "request headers too large")),
            ReadError::Bad(m) => Some((400, m)),
            ReadError::Unsupported(m) => Some((501, m)),
        }
    }
}

fn io_err(e: &io::Error) -> ReadError {
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => ReadError::TimedOut,
        _ => ReadError::Bad("read error"),
    }
}

/// Read one line (up to and including `\n`), at most `MAX_LINE` bytes. `Ok(None)` at EOF.
fn read_line<R: BufRead>(r: &mut R, tick: &mut impl FnMut(&mut R) -> bool) -> Result<Option<String>, ReadError> {
    let mut raw: Vec<u8> = Vec::new();
    loop {
        if !tick(r) {
            return Err(ReadError::TimedOut);
        }
        let avail = match r.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(io_err(&e)),
        };
        if avail.is_empty() {
            return if raw.is_empty() { Ok(None) } else { Err(ReadError::Bad("connection closed mid-line")) };
        }
        let nl = avail.iter().position(|&b| b == b'\n');
        let take = nl.map_or(avail.len(), |p| p + 1);
        if raw.len() + take > MAX_LINE {
            return Err(ReadError::HeaderTooLarge);
        }
        raw.extend_from_slice(&avail[..take]);
        r.consume(take);
        if nl.is_some() {
            break;
        }
    }
    let line = String::from_utf8(raw).map_err(|_| ReadError::Bad("invalid utf-8 in request head"))?;
    Ok(Some(line.trim_end_matches(['\r', '\n']).to_string()))
}

fn read_exact_body<R: BufRead>(
    r: &mut R,
    out: &mut Vec<u8>,
    mut n: usize,
    tick: &mut impl FnMut(&mut R) -> bool,
) -> Result<(), ReadError> {
    while n > 0 {
        if !tick(r) {
            return Err(ReadError::TimedOut);
        }
        let avail = match r.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(io_err(&e)),
        };
        if avail.is_empty() {
            return Err(ReadError::Bad("incomplete request body"));
        }
        let take = avail.len().min(n);
        out.extend_from_slice(&avail[..take]);
        r.consume(take);
        n -= take;
    }
    Ok(())
}

/// Read one request. `tick` runs before every read and re-arms the socket timeout for the
/// request deadline (false = the deadline has passed); `send_continue` answers
/// `Expect: 100-continue` once the size is known to be acceptable.
pub(crate) fn read_request<R: BufRead>(
    r: &mut R,
    max_body: usize,
    mut tick: impl FnMut(&mut R) -> bool,
    mut send_continue: impl FnMut() -> bool,
) -> Result<Request, ReadError> {
    // Tolerate stray CRLFs between keep-alive requests (RFC 9112 section 2.2).
    let line = loop {
        match read_line(r, &mut tick)? {
            None => return Err(ReadError::Closed),
            Some(l) if l.is_empty() => continue,
            Some(l) => break l,
        }
    };
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(ReadError::Bad("malformed request line"));
    };
    if parts.next().is_some() || method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(ReadError::Bad("malformed request line"));
    }
    let http11 = match version {
        "HTTP/1.1" => true,
        "HTTP/1.0" => false,
        _ => return Err(ReadError::Unsupported("only HTTP/1.0 and HTTP/1.1 are supported")),
    };
    let path = target.split(['?', '#']).next().unwrap_or("").to_string();
    if !path.starts_with('/') {
        return Err(ReadError::Bad("request target must be a path"));
    }

    let mut headers: Vec<(String, String)> = Vec::new();
    loop {
        let Some(line) = read_line(r, &mut tick)? else {
            return Err(ReadError::Bad("connection closed in headers"));
        };
        if line.is_empty() {
            break;
        }
        if headers.len() >= MAX_HEADERS {
            return Err(ReadError::HeaderTooLarge);
        }
        let Some((k, v)) = line.split_once(':') else {
            return Err(ReadError::Bad("malformed header line"));
        };
        let k = k.trim();
        if k.is_empty() || k.bytes().any(|b| b.is_ascii_whitespace()) {
            return Err(ReadError::Bad("malformed header name"));
        }
        headers.push((k.to_ascii_lowercase(), v.trim().to_string()));
    }
    let mut req = Request {
        method: method.to_string(),
        path,
        http11,
        headers,
        body: Vec::new(),
    };

    let chunked = match req.header("transfer-encoding") {
        None => false,
        Some(te) if te.eq_ignore_ascii_case("chunked") => true,
        Some(_) => return Err(ReadError::Unsupported("only chunked transfer-encoding is supported")),
    };
    let lengths: Vec<&str> = req
        .headers
        .iter()
        .filter(|(k, _)| k == "content-length")
        .map(|(_, v)| v.as_str())
        .collect();
    if chunked && !lengths.is_empty() {
        // request smuggling guard (RFC 9112 section 6.3)
        return Err(ReadError::Bad("both Content-Length and Transfer-Encoding"));
    }
    let length = match lengths.as_slice() {
        [] => None,
        [one] => Some(one.parse::<usize>().map_err(|_| ReadError::Bad("invalid Content-Length"))?),
        _ => return Err(ReadError::Bad("repeated Content-Length")),
    };
    if length.is_some_and(|n| n > max_body) {
        return Err(ReadError::TooLarge);
    }
    let has_body = chunked || length.is_some_and(|n| n > 0);
    if has_body
        && req
            .header("expect")
            .is_some_and(|e| e.eq_ignore_ascii_case("100-continue"))
        && !send_continue()
    {
        return Err(ReadError::Closed);
    }
    if let Some(n) = length {
        let mut body = Vec::with_capacity(n.min(1 << 20));
        read_exact_body(r, &mut body, n, &mut tick)?;
        req.body = body;
    } else if chunked {
        let mut body = Vec::new();
        loop {
            let Some(size_line) = read_line(r, &mut tick)? else {
                return Err(ReadError::Bad("connection closed in chunked body"));
            };
            let hex = size_line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(hex, 16).map_err(|_| ReadError::Bad("invalid chunk size"))?;
            if size == 0 {
                // trailers until the empty line
                loop {
                    match read_line(r, &mut tick)? {
                        Some(l) if !l.is_empty() => continue,
                        _ => break,
                    }
                }
                break;
            }
            if body.len().saturating_add(size) > max_body {
                return Err(ReadError::TooLarge);
            }
            read_exact_body(r, &mut body, size, &mut tick)?;
            match read_line(r, &mut tick)? {
                Some(l) if l.is_empty() => {}
                _ => return Err(ReadError::Bad("missing CRLF after chunk")),
            }
        }
        req.body = body;
    }
    Ok(req)
}

pub(crate) struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        Response {
            status,
            headers: vec![("Content-Type".into(), content_type.into())],
            body,
        }
    }

    pub fn empty(status: u16) -> Self {
        Response {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn json(status: u16, v: &serde_json::Value) -> Self {
        Self::new(status, "application/json", v.to_string().into_bytes())
    }

    pub fn text(status: u16, s: &str) -> Self {
        Self::new(status, "text/plain; charset=utf-8", s.as_bytes().to_vec())
    }

    pub fn header(mut self, k: &str, v: impl Into<String>) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }
}

pub(crate) fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        200 => "OK",
        202 => "Accepted",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        408 => "Request Timeout",
        410 => "Gone",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

/// A header value is written only if it has no control characters (no response splitting).
fn safe_header_value(v: &str) -> bool {
    !v.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f)
}

pub(crate) fn write_response<W: Write>(w: &mut W, resp: &Response, keep_alive: bool, head_only: bool) -> io::Result<()> {
    let mut head = format!("HTTP/1.1 {} {}\r\n", resp.status, reason(resp.status));
    for (k, v) in &resp.headers {
        if safe_header_value(k) && safe_header_value(v) {
            head.push_str(k);
            head.push_str(": ");
            head.push_str(v);
            head.push_str("\r\n");
        }
    }
    if resp.status != 204 {
        head.push_str(&format!("Content-Length: {}\r\n", resp.body.len()));
    }
    head.push_str("X-Content-Type-Options: nosniff\r\n");
    head.push_str(if keep_alive { "Connection: keep-alive\r\n\r\n" } else { "Connection: close\r\n\r\n" });
    w.write_all(head.as_bytes())?;
    if !head_only && resp.status != 204 {
        w.write_all(&resp.body)?;
    }
    w.flush()
}

/// After an error response on a connection we will close: stop writing and drain what the client
/// is still sending (up to `limit` bytes), so closing does not reset the connection before the
/// client has read the response.
pub(crate) fn linger<R: Read>(r: &mut R, limit: usize) {
    let mut buf = [0u8; 8192];
    let mut seen = 0usize;
    while seen < limit {
        match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => seen += n,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Cursor};

    fn parse(raw: &[u8], max: usize) -> Result<Request, ReadError> {
        let mut r = BufReader::with_capacity(7, Cursor::new(raw.to_vec()));
        read_request(&mut r, max, |_| true, || true)
    }

    #[test]
    fn content_length_and_keep_alive() {
        let req = parse(b"POST /mcp?x=1 HTTP/1.1\r\nHost: a\r\nContent-Length: 5\r\n\r\nhello", 16).unwrap();
        assert_eq!((req.method.as_str(), req.path.as_str()), ("POST", "/mcp"));
        assert_eq!(req.body, b"hello");
        assert_eq!(req.header("host"), Some("a"));
        assert!(req.keep_alive());
        let req = parse(b"GET / HTTP/1.0\r\n\r\n", 16).unwrap();
        assert!(!req.keep_alive());
        let req = parse(b"GET / HTTP/1.1\r\nConnection: close\r\n\r\n", 16).unwrap();
        assert!(!req.keep_alive());
    }

    #[test]
    fn chunked_body_with_extension_and_trailer() {
        let raw = b"POST /mcp HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n4;x=y\r\nWiki\r\n5\r\npedia\r\n0\r\nT: 1\r\n\r\n";
        assert_eq!(parse(raw, 64).unwrap().body, b"Wikipedia");
        assert_eq!(parse(raw, 8).unwrap_err(), ReadError::TooLarge);
    }

    #[test]
    fn limits_and_malformed_requests() {
        assert_eq!(parse(b"POST / HTTP/1.1\r\nContent-Length: 17\r\n\r\n", 16).unwrap_err(), ReadError::TooLarge);
        assert_eq!(parse(b"", 16).unwrap_err(), ReadError::Closed);
        assert!(matches!(parse(b"GET / HTTP/2\r\n\r\n", 16), Err(ReadError::Unsupported(_))));
        assert!(matches!(parse(b"get / HTTP/1.1\r\n\r\n", 16), Err(ReadError::Bad(_))));
        assert!(matches!(
            parse(b"POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab", 16),
            Err(ReadError::Bad(_))
        ));
        assert!(matches!(
            parse(b"POST / HTTP/1.1\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n", 16),
            Err(ReadError::Bad(_))
        ));
        let long = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(MAX_LINE));
        assert_eq!(parse(long.as_bytes(), 16).unwrap_err(), ReadError::HeaderTooLarge);
        assert!(matches!(parse(b"POST / HTTP/1.1\r\nContent-Length: 9\r\n\r\nabc", 16), Err(ReadError::Bad(_))));
    }

    #[test]
    fn expect_continue_is_answered_only_for_a_body() {
        let mut sent = 0;
        let mut r = BufReader::new(Cursor::new(b"POST / HTTP/1.1\r\nExpect: 100-continue\r\nContent-Length: 2\r\n\r\nok".to_vec()));
        let req = read_request(&mut r, 16, |_| true, || {
            sent += 1;
            true
        })
        .unwrap();
        assert_eq!((req.body.as_slice(), sent), (&b"ok"[..], 1));
        let mut r = BufReader::new(Cursor::new(b"POST / HTTP/1.1\r\nExpect: 100-continue\r\nContent-Length: 20\r\n\r\n".to_vec()));
        assert_eq!(read_request(&mut r, 16, |_| true, || panic!("no 100 for a refused body")).unwrap_err(), ReadError::TooLarge);
    }

    #[test]
    fn responses_drop_unsafe_header_values() {
        let resp = Response::text(200, "hi").header("X-A", "ok").header("X-B", "bad\r\nSet-Cookie: x");
        let mut out = Vec::new();
        write_response(&mut out, &resp, true, false).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.starts_with("HTTP/1.1 200 OK\r\n"), "{s}");
        assert!(s.contains("X-A: ok\r\n") && !s.contains("Set-Cookie"), "{s}");
        assert!(s.contains("Content-Length: 2\r\n") && s.ends_with("\r\n\r\nhi"), "{s}");
    }
}
