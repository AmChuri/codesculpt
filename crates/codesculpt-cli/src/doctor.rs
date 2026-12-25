//! `codesculpt doctor [--json]`: what this install can do, checked offline.
//!
//! Reports the build (version, platform, customizer pages), whether `CODESCULPT_MCP_ROOT` names
//! usable folders (the same rules as `codesculpt-mcp`), and where the optional programs other
//! commands use are: Blender (`.blend`, `from-blender`), a slicer (`slice`), Node.js (the npm
//! package and its MCP server). Those are found by looking at files only: doctor runs no other
//! program and opens no network connection. Only a bad `CODESCULPT_MCP_ROOT` fails (exit 1).

use serde_json::json;
use std::path::PathBuf;

pub const USAGE: &str = "codesculpt doctor [--json]";

/// The MCP root setting: `(ok, status, folders, error)`.
fn mcp_roots(raw: Result<String, std::env::VarError>) -> (bool, &'static str, Vec<String>, Option<String>) {
    match raw {
        Err(std::env::VarError::NotPresent) => (true, "unrestricted", Vec::new(), None),
        Err(std::env::VarError::NotUnicode(_)) => {
            (false, "error", Vec::new(), Some("CODESCULPT_MCP_ROOT is not valid UTF-8".into()))
        }
        Ok(raw) if raw.trim().is_empty() => (true, "unrestricted", Vec::new(), None),
        Ok(raw) => match codesculpt_core::fs_roots::parse_roots_from(std::iter::empty::<&str>(), Some(raw)) {
            Ok(roots) => (true, "ok", roots.iter().map(|p| p.display().to_string()).collect(), None),
            Err(e) => (false, "error", Vec::new(), Some(format!("CODESCULPT_MCP_ROOT: {e}"))),
        },
    }
}

/// `name` in a `PATH` folder, without running it.
fn on_path(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(&exe)).find(|p| p.is_file())
}

fn shown(p: &Option<PathBuf>) -> Option<String> {
    p.as_ref().map(|p| p.display().to_string())
}

/// Run `codesculpt doctor`; returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let mut as_json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => as_json = true,
            other => {
                eprintln!("ERR: unknown argument '{other}' for `codesculpt doctor`. Usage: {USAGE}");
                return 2;
            }
        }
    }
    let version = env!("CARGO_PKG_VERSION");
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let exe = std::env::current_exe().ok();
    let customizer = cfg!(feature = "customizer");
    let (root_ok, root_status, roots, root_err) = mcp_roots(std::env::var("CODESCULPT_MCP_ROOT"));
    let blender = codesculpt_core::blender::find_blender(None).ok();
    let slicers = crate::slice_cmd::installed_slicers();
    let node = on_path("node");
    let ok = root_ok;

    if as_json {
        let slicer_map: serde_json::Map<String, serde_json::Value> =
            slicers.iter().map(|(id, p)| ((*id).to_string(), json!(shown(p)))).collect();
        let payload = json!({
            "ok": ok,
            "cli": { "version": version, "os": os, "arch": arch, "exe": shown(&exe), "customizer": customizer },
            "mcp_root": { "status": root_status, "roots": roots, "error": root_err },
            "blender": shown(&blender),
            "slicers": slicer_map,
            "node": shown(&node),
        });
        crate::write_stdout_line(&payload.to_string());
    } else {
        let optional = |p: &Option<PathBuf>, needed_for: &str| match p {
            Some(p) => p.display().to_string(),
            None => format!("not found (optional: {needed_for})"),
        };
        let mut lines = vec![format!("codesculpt doctor ({version} {os}-{arch})")];
        if let Some(e) = &exe {
            lines.push(format!("  exe:        {}", e.display()));
        }
        lines.push(format!(
            "  customizer: {}",
            if customizer { "built in" } else { "plain viewer (build with --features customizer, or use the npm package)" }
        ));
        lines.push(match (&root_err, roots.is_empty()) {
            (Some(e), _) => format!("  mcp_root:   ERROR {e}"),
            (None, true) => "  mcp_root:   unrestricted (CODESCULPT_MCP_ROOT unset; codesculpt-mcp --root DIR limits it)".into(),
            (None, false) => format!("  mcp_root:   ok ({})", roots.join(", ")),
        });
        lines.push(format!("  blender:    {}", optional(&blender, ".blend export, from-blender")));
        let found: Vec<String> =
            slicers.iter().filter_map(|(id, p)| p.as_ref().map(|p| format!("{id} {}", p.display()))).collect();
        lines.push(format!(
            "  slicers:    {}",
            if found.is_empty() { "none found (optional: slice)".to_string() } else { found.join("; ") }
        ));
        lines.push(format!("  node:       {}", optional(&node, "npm package, npx codesculpt-mcp")));
        lines.push(if ok { "OK".into() } else { "ERR: doctor found a problem (see above)".into() });
        for l in lines {
            crate::write_stdout_line(&l);
        }
    }
    i32::from(!ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_root_states() {
        assert_eq!(mcp_roots(Err(std::env::VarError::NotPresent)).1, "unrestricted");
        assert_eq!(mcp_roots(Ok("  ".into())).1, "unrestricted");
        let dir = std::env::temp_dir();
        let (ok, status, roots, err) = mcp_roots(Ok(dir.display().to_string()));
        assert!(ok && status == "ok" && roots.len() == 1 && err.is_none());
        let (ok, status, _, err) = mcp_roots(Ok(dir.join("codesculpt-doctor-missing-dir").display().to_string()));
        assert!(!ok && status == "error");
        assert!(err.unwrap().contains("not a folder"));
    }
}
