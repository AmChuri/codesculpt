//! `--http` options. Every flag has an environment variable (`CODESCULPT_MCP_<NAME>`), so a
//! container can be configured without a command line; a flag wins over its variable.

use std::net::IpAddr;
use std::time::Duration;

pub(crate) struct Config {
    /// Address to listen on, `host:port`.
    pub bind: String,
    /// Bearer tokens; empty = no authentication.
    pub tokens: Vec<String>,
    /// Public base URL for download and upload links (else taken from the request's Host).
    pub public_url: Option<String>,
    /// Browser origins allowed to call the server (`*` = any). Loopback origins are always allowed.
    pub allow_origins: Vec<String>,
    pub max_sessions: usize,
    pub session_ttl: Duration,
    pub call_timeout: Duration,
    /// Tool calls running at once, across all sessions (calls that ran past the limit still count
    /// until they really end).
    pub max_calls: usize,
    pub max_conns: usize,
    pub max_body: usize,
    pub max_upload: usize,
    pub max_export: usize,
    /// Exports up to this size are also embedded in the tool result.
    pub inline_max: usize,
    pub download_ttl: Duration,
    /// All download links together.
    pub download_store: usize,
    /// Faces of all parts and instances in one session.
    pub max_faces: usize,
    /// Requests per minute per client IP (0 = off).
    pub rate_per_min: u32,
    /// Header that carries the client IP behind a proxy (`fly-client-ip`, `cf-connecting-ip`,
    /// `x-forwarded-for` = its last entry).
    pub ip_header: Option<String>,
    /// Resident memory limit in MiB: `None` = 90% of the container's cgroup limit, `Some(0)` = off.
    pub max_rss_mb: Option<u64>,
    pub deny_ips: Vec<IpAddr>,
    pub terse: bool,
}

/// Origins of the hosted chat apps that may send an `Origin` header on connector requests.
pub(crate) const DEFAULT_ORIGINS: &[&str] = &["https://claude.ai", "https://chatgpt.com", "https://chat.openai.com"];

/// (flag, env suffix) of the options that take a value.
const VALUE_FLAGS: &[(&str, &str)] = &[
    ("--token", "TOKEN"),
    ("--public-url", "PUBLIC_URL"),
    ("--allow-origin", "ALLOW_ORIGINS"),
    ("--max-sessions", "MAX_SESSIONS"),
    ("--session-ttl", "SESSION_TTL"),
    ("--call-timeout", "CALL_TIMEOUT"),
    ("--max-calls", "MAX_CALLS"),
    ("--max-conns", "MAX_CONNS"),
    ("--max-body", "MAX_BODY"),
    ("--max-upload", "MAX_UPLOAD"),
    ("--max-export", "MAX_EXPORT"),
    ("--inline-max", "INLINE_MAX"),
    ("--download-ttl", "DOWNLOAD_TTL"),
    ("--download-store", "DOWNLOAD_STORE"),
    ("--max-faces", "MAX_FACES"),
    ("--rate", "RATE"),
    ("--ip-header", "IP_HEADER"),
    ("--max-rss-mb", "MAX_RSS_MB"),
    ("--deny-ip", "DENY_IPS"),
];

/// Options that may be repeated (or given comma-separated in the environment variable).
const LIST_FLAGS: &[&str] = &["--token", "--allow-origin", "--deny-ip"];

/// stdio-only options: they would do nothing in a remote server, so they stop it instead.
const STDIO_ONLY: &[&str] = &["--root", "--log"];

const DEFAULT_PORT: u16 = 8787;

pub(crate) const HELP: &str = "codesculpt-mcp --http [HOST[:PORT]]  remote MCP server (Streamable HTTP, endpoint /mcp)
  HOST defaults to 127.0.0.1; PORT to $PORT, else 8787. Each flag also reads CODESCULPT_MCP_<NAME>.
  --token T          bearer token (repeat or comma-separate to rotate); also accepted as /mcp/T
  --public-url URL   base URL for download/upload links (default: from the Host header)
  --allow-origin O   browser origin allowed by CORS/Origin checks (repeatable, * = any)
  --max-sessions N   64          --session-ttl 30m      --call-timeout 30s
  --max-calls N      CPU count   --max-conns 256        --max-body 16M
  --max-upload 8M    --max-export 64M    --inline-max 16K    --download-ttl 15m
  --download-store 256M          --max-faces 500000     --rate 600 (per IP per minute, 0 = off)
  --ip-header NAME   client IP header behind a proxy (fly-client-ip, cf-connecting-ip, x-forwarded-for)
  --max-rss-mb N     memory guard (default: 90% of the container limit, 0 = off)
  --deny-ip IP       refuse this client (repeatable)
  --terse            one short line per healthy part";

impl Config {
    /// `Ok(None)`: no `--http` and no `CODESCULPT_MCP_HTTP`, so run the stdio server.
    pub(crate) fn from_args(args: &[String], env: impl Fn(&str) -> Option<String>) -> Result<Option<Config>, String> {
        let mut http: Option<Option<String>> = None;
        let mut values: Vec<(&'static str, String)> = Vec::new();
        let mut terse = false;
        let mut stray: Vec<String> = Vec::new();
        let mut i = 0;
        while i < args.len() {
            let arg = args[i].as_str();
            let (name, inline) = match arg.split_once('=') {
                Some((n, v)) if n.starts_with("--") => (n, Some(v.to_string())),
                _ => (arg, None),
            };
            let next_value = |i: usize| args.get(i + 1).filter(|v| !v.starts_with("--")).cloned();
            if name == "--http" {
                http = Some(match inline {
                    Some(v) => Some(v),
                    None => {
                        let v = next_value(i);
                        if v.is_some() {
                            i += 1;
                        }
                        v
                    }
                });
            } else if name == "--terse" {
                terse = true;
            } else if let Some((flag, _)) = VALUE_FLAGS.iter().find(|(f, _)| *f == name) {
                let v = match inline {
                    Some(v) => v,
                    None => {
                        let v = next_value(i).ok_or_else(|| format!("{flag} needs a value"))?;
                        i += 1;
                        v
                    }
                };
                values.push((flag, v));
            } else {
                stray.push(name.to_string());
            }
            i += 1;
        }
        let env_http = env("CODESCULPT_MCP_HTTP").filter(|v| !v.trim().is_empty());
        if http.is_none() && env_http.is_none() {
            if let Some((flag, _)) = values.first() {
                return Err(format!("{flag} is an option of the remote server: add --http"));
            }
            return Ok(None);
        }
        if let Some(bad) = stray.iter().find(|s| STDIO_ONLY.contains(&s.as_str())) {
            return Err(format!(
                "{bad} has no effect with --http: remote sessions never read or write the server's disk"
            ));
        }
        if let Some(bad) = stray.first() {
            return Err(format!("unknown option '{bad}' for --http\n{HELP}"));
        }

        // flag values (last wins; lists collect), else CODESCULPT_MCP_<NAME>
        let get = |flag: &str| -> Option<String> {
            values.iter().rev().find(|(f, _)| *f == flag).map(|(_, v)| v.clone()).or_else(|| {
                let suffix = VALUE_FLAGS.iter().find(|(f, _)| *f == flag).map(|(_, s)| *s)?;
                env(&format!("CODESCULPT_MCP_{suffix}"))
            })
        };
        let list = |flag: &str| -> Vec<String> {
            debug_assert!(LIST_FLAGS.contains(&flag));
            let given: Vec<String> = values.iter().filter(|(f, _)| *f == flag).map(|(_, v)| v.clone()).collect();
            let raw = if given.is_empty() {
                VALUE_FLAGS
                    .iter()
                    .find(|(f, _)| *f == flag)
                    .and_then(|(_, s)| env(&format!("CODESCULPT_MCP_{s}")))
                    .into_iter()
                    .collect()
            } else {
                given
            };
            raw.iter()
                .flat_map(|v| v.split(','))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        };
        let num = |flag: &str, default: usize| -> Result<usize, String> {
            get(flag).map_or(Ok(default), |v| parse_size(&v).map_err(|e| format!("{flag}: {e}")))
        };
        let secs = |flag: &str, default: f64| -> Result<Duration, String> {
            get(flag).map_or(Ok(Duration::from_secs_f64(default)), |v| {
                parse_duration(&v).map_err(|e| format!("{flag}: {e}"))
            })
        };

        let addr = http.flatten().or(env_http);
        let bind = resolve_bind(addr.as_deref(), env("PORT").as_deref())?;

        // A token that was meant to be set but came out empty must not start an open server.
        let token_given = values.iter().any(|(f, _)| *f == "--token") || env("CODESCULPT_MCP_TOKEN").is_some();
        let tokens = list("--token");
        if token_given && tokens.is_empty() {
            return Err("--token / CODESCULPT_MCP_TOKEN is set but empty".into());
        }
        for t in &tokens {
            if t.len() < 16 || !t.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b)) {
                return Err(
                    "a token needs 16 or more characters from A-Z a-z 0-9 - . _ ~ + / = (try: openssl rand -hex 32)".into(),
                );
            }
        }
        let public_url = get("--public-url").map(|u| u.trim().trim_end_matches('/').to_string()).filter(|u| !u.is_empty());
        if let Some(u) = &public_url {
            if !(u.starts_with("https://") || u.starts_with("http://")) || u.bytes().any(|b| b <= b' ' || b == 0x7f) {
                return Err(format!("--public-url must be an http(s) URL, got '{u}'"));
            }
        }
        let mut allow_origins = list("--allow-origin");
        if allow_origins.is_empty() {
            allow_origins = DEFAULT_ORIGINS.iter().map(|s| s.to_string()).collect();
        }
        let deny_ips = list("--deny-ip")
            .iter()
            .map(|s| s.parse::<IpAddr>().map_err(|_| format!("--deny-ip: '{s}' is not an IP address")))
            .collect::<Result<Vec<_>, _>>()?;
        let ip_header = get("--ip-header").map(|h| h.trim().to_ascii_lowercase()).filter(|h| !h.is_empty());
        let cpus = std::thread::available_parallelism().map_or(2, |n| n.get());
        let max_rss_mb = match get("--max-rss-mb") {
            Some(v) => Some(v.trim().parse::<u64>().map_err(|_| format!("--max-rss-mb: '{v}' is not a whole number"))?),
            None => None,
        };
        let cfg = Config {
            bind,
            tokens,
            public_url,
            allow_origins,
            max_sessions: num("--max-sessions", 64)?.max(1),
            session_ttl: secs("--session-ttl", 1800.0)?,
            call_timeout: secs("--call-timeout", 30.0)?,
            max_calls: num("--max-calls", cpus.clamp(2, 64))?.max(1),
            max_conns: num("--max-conns", 256)?.max(4),
            max_body: num("--max-body", 16 << 20)?.max(1024),
            max_upload: num("--max-upload", 8 << 20)?,
            max_export: num("--max-export", 64 << 20)?.max(1024),
            inline_max: num("--inline-max", 16 << 10)?,
            download_ttl: secs("--download-ttl", 900.0)?,
            download_store: num("--download-store", 256 << 20)?,
            max_faces: num("--max-faces", 500_000)?.max(1),
            rate_per_min: u32::try_from(num("--rate", 600)?).map_err(|_| "--rate is too large".to_string())?,
            ip_header,
            max_rss_mb,
            deny_ips,
            terse: terse || env("CODESCULPT_TERSE").is_some_and(|v| v == "1"),
        };
        if cfg.session_ttl.is_zero() || cfg.call_timeout.is_zero() || cfg.download_ttl.is_zero() {
            return Err("--session-ttl, --call-timeout and --download-ttl must be more than 0".into());
        }
        Ok(Some(cfg))
    }
}

/// `HOST:PORT`, `HOST` (port from `$PORT`, else 8787), `:PORT` (all interfaces) or nothing
/// (127.0.0.1).
fn resolve_bind(addr: Option<&str>, port_env: Option<&str>) -> Result<String, String> {
    let port = || -> Result<u16, String> {
        match port_env.map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => p.parse::<u16>().map_err(|_| format!("PORT='{p}' is not a port number")),
            None => Ok(DEFAULT_PORT),
        }
    };
    let addr = addr.map(str::trim).unwrap_or("");
    if addr.is_empty() {
        return Ok(format!("127.0.0.1:{}", port()?));
    }
    if addr.parse::<std::net::SocketAddr>().is_ok() {
        return Ok(addr.to_string());
    }
    match addr.parse::<IpAddr>() {
        Ok(IpAddr::V6(ip)) => return Ok(format!("[{ip}]:{}", port()?)),
        Ok(IpAddr::V4(ip)) => return Ok(format!("{ip}:{}", port()?)),
        Err(_) => {}
    }
    if let Some(p) = addr.strip_prefix(':') {
        let p: u16 = p.parse().map_err(|_| format!("--http: '{addr}' has no valid port"))?;
        return Ok(format!("0.0.0.0:{p}"));
    }
    match addr.rsplit_once(':') {
        Some((host, p)) if !host.is_empty() && !host.contains(':') => {
            p.parse::<u16>().map_err(|_| format!("--http: '{addr}' has no valid port"))?;
            Ok(addr.to_string())
        }
        None => Ok(format!("{addr}:{}", port()?)),
        _ => Err(format!("--http: cannot read '{addr}' as HOST[:PORT]")),
    }
}

/// Bytes: `1048576`, `64k`, `16M`, `1G` (binary multiples; `KiB`/`MB` spellings too).
pub(crate) fn parse_size(v: &str) -> Result<usize, String> {
    let s = v.trim().to_ascii_lowercase();
    let s = s.strip_suffix("ib").or_else(|| s.strip_suffix('b')).unwrap_or(&s);
    let (digits, mult) = match s.chars().last() {
        Some('k') => (&s[..s.len() - 1], 1usize << 10),
        Some('m') => (&s[..s.len() - 1], 1 << 20),
        Some('g') => (&s[..s.len() - 1], 1 << 30),
        _ => (s, 1),
    };
    let n: f64 = digits.trim().parse().map_err(|_| format!("'{v}' is not a size (e.g. 16M)"))?;
    if !n.is_finite() || n < 0.0 {
        return Err(format!("'{v}' is not a size (e.g. 16M)"));
    }
    Ok((n * mult as f64).round() as usize)
}

/// Seconds: `30`, `1.5`, `30s`, `500ms`, `30m`, `2h`.
pub(crate) fn parse_duration(v: &str) -> Result<Duration, String> {
    let s = v.trim().to_ascii_lowercase();
    let (digits, mult) = if let Some(d) = s.strip_suffix("ms") {
        (d, 0.001)
    } else if let Some(d) = s.strip_suffix('s') {
        (d, 1.0)
    } else if let Some(d) = s.strip_suffix('m') {
        (d, 60.0)
    } else if let Some(d) = s.strip_suffix('h') {
        (d, 3600.0)
    } else {
        (s.as_str(), 1.0)
    };
    let n: f64 = digits.trim().parse().map_err(|_| format!("'{v}' is not a duration (e.g. 30s, 15m)"))?;
    if !n.is_finite() || n < 0.0 || n * mult > 1e9 {
        return Err(format!("'{v}' is not a duration (e.g. 30s, 15m)"));
    }
    Ok(Duration::from_secs_f64(n * mult))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(args: &[&str], env: &[(&str, &str)]) -> Result<Option<Config>, String> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let env: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Config::from_args(&args, |k| env.get(k).cloned())
    }

    #[test]
    fn stdio_unless_http_is_asked_for() {
        assert!(cfg(&[], &[]).unwrap().is_none());
        assert!(cfg(&["--root", "/x", "--terse", "--log", "a.jsonl"], &[]).unwrap().is_none());
        let e = cfg(&["--token", "0123456789abcdef"], &[]).err().unwrap();
        assert!(e.contains("add --http"), "{e}");
        assert!(cfg(&[], &[("CODESCULPT_MCP_HTTP", "127.0.0.1:9")]).unwrap().is_some());
        assert!(cfg(&[], &[("CODESCULPT_MCP_HTTP", " ")]).unwrap().is_none());
    }

    #[test]
    fn bind_address_forms() {
        let bind = |a: &[&str], env: &[(&str, &str)]| cfg(a, env).unwrap().unwrap().bind;
        assert_eq!(bind(&["--http"], &[]), "127.0.0.1:8787");
        assert_eq!(bind(&["--http", "--terse"], &[]), "127.0.0.1:8787");
        assert_eq!(bind(&["--http", "0.0.0.0"], &[("PORT", "10000")]), "0.0.0.0:10000");
        assert_eq!(bind(&["--http=0.0.0.0:9000"], &[("PORT", "10000")]), "0.0.0.0:9000");
        assert_eq!(bind(&["--http", ":9001"], &[]), "0.0.0.0:9001");
        assert_eq!(bind(&["--http", "::"], &[]), "[::]:8787");
        assert_eq!(bind(&["--http", "localhost:7"], &[]), "localhost:7");
        assert!(cfg(&["--http", "0.0.0.0"], &[("PORT", "x")]).is_err());
    }

    #[test]
    fn options_flags_env_and_errors() {
        let c = cfg(
            &["--http", "--max-body", "4k", "--call-timeout", "250ms", "--allow-origin", "https://a.example", "--allow-origin=*"],
            &[("CODESCULPT_MCP_SESSION_TTL", "2m"), ("CODESCULPT_MCP_TOKEN", "aaaaaaaaaaaaaaaa,bbbbbbbbbbbbbbbb")],
        )
        .unwrap()
        .unwrap();
        assert_eq!(c.max_body, 4096);
        assert_eq!(c.call_timeout, Duration::from_millis(250));
        assert_eq!(c.session_ttl, Duration::from_secs(120));
        assert_eq!(c.tokens.len(), 2);
        assert_eq!(c.allow_origins, vec!["https://a.example".to_string(), "*".into()]);
        let d = cfg(&["--http"], &[]).unwrap().unwrap();
        assert!(d.tokens.is_empty() && d.allow_origins.len() == DEFAULT_ORIGINS.len());
        assert_eq!((d.max_sessions, d.inline_max, d.rate_per_min), (64, 16 << 10, 600));

        for (args, env, needle) in [
            (vec!["--http", "--root", "/tmp"], vec![], "--root has no effect"),
            (vec!["--http", "--log", "x"], vec![], "--log has no effect"),
            (vec!["--http", "--tokn", "x"], vec![], "unknown option '--tokn'"),
            (vec!["--http", "--token", "short"], vec![], "16 or more"),
            (vec!["--http", "--token", "has space in it!!!!"], vec![], "16 or more"),
            (vec!["--http"], vec![("CODESCULPT_MCP_TOKEN", " , ")], "set but empty"),
            (vec!["--http", "--max-body"], vec![], "--max-body needs a value"),
            (vec!["--http", "--rate", "lots"], vec![], "--rate"),
            (vec!["--http", "--deny-ip", "nope"], vec![], "not an IP"),
            (vec!["--http", "--public-url", "ftp://x"], vec![], "http(s) URL"),
            (vec!["--http", "--call-timeout", "0"], vec![], "more than 0"),
        ] {
            let e = cfg(&args, &env).err().unwrap_or_else(|| panic!("{args:?} must fail"));
            assert!(e.contains(needle), "{args:?}: {e}");
        }
    }

    #[test]
    fn sizes_and_durations() {
        assert_eq!(parse_size("16M").unwrap(), 16 << 20);
        assert_eq!(parse_size("64KiB").unwrap(), 64 << 10);
        assert_eq!(parse_size("1.5k").unwrap(), 1536);
        assert_eq!(parse_size("100").unwrap(), 100);
        assert!(parse_size("-1").is_err() && parse_size("lots").is_err());
        assert_eq!(parse_duration("1.5").unwrap(), Duration::from_millis(1500));
        assert_eq!(parse_duration("15m").unwrap(), Duration::from_secs(900));
        assert_eq!(parse_duration("2h").unwrap(), Duration::from_secs(7200));
        assert!(parse_duration("soon").is_err());
    }
}
