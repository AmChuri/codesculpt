//! `codesculpt slice FILE`: slice a `.sculpt` script, `.3mf` or `.stl` with an installed slicer
//! CLI (Bambu Studio, OrcaSlicer or PrusaSlicer), headless, and print a short summary an agent can
//! iterate on: print time, grams per filament slot, colour changes, flush, layers, warnings.
//!
//! Bambu Studio / OrcaSlicer get flattened system presets (`inherits` and `include` merged, or the
//! CLI writes generic G-code), absolute paths, a private `--datadir`, embedded placeholder
//! thumbnails (without them Bambu's CLI opens an OpenGL window for ~70 s, or hangs headless) and a
//! timeout that kills only the child it started.
//!
//! Multi-plate projects (`arrange()` layouts, or Bambu/Orca projects with several plates) slice
//! every plate (or `--plate N`) at the positions they were laid out at (`--arrange 0`), and report
//! time and grams per plate. A script arranged for another bed is re-arranged for the printer.

use codesculpt_core::{Scene, Unit};
use codesculpt_lang::{eval_script_typed, Dialect};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::time::{Duration, Instant};

/// Usage line shared with `codesculpt --help` and `codesculpt slice --help`.
pub const USAGE: &str = "codesculpt slice FILE.(sculpt|3mf|stl) [--slicer auto|orca|prusa|bambu|cura] [--printer NAME] [--process NAME] [--filament NAME[,NAME...]] [--layer 0.2] [--plate N] [--out x.gcode|x.gcode.3mf] [--timeout 300] [--json] [--keep]";

const DEFAULT_PRINTER: &str = "Bambu Lab A1 0.4 nozzle";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Bambu,
    Orca,
    Prusa,
}

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Kind::Bambu => "bambu",
            Kind::Orca => "orca",
            Kind::Prusa => "prusa",
        }
    }
    fn app(self) -> &'static str {
        match self {
            Kind::Bambu => "BambuStudio",
            Kind::Orca => "OrcaSlicer",
            Kind::Prusa => "PrusaSlicer",
        }
    }
}

struct Opts {
    file: PathBuf,
    slicer: String,
    printer: Option<String>,
    process: Option<String>,
    filament: Option<String>,
    layer: Option<f64>,
    /// slice only this plate (1-based)
    plate: Option<usize>,
    out: Option<PathBuf>,
    timeout: u64,
    json: bool,
    keep: bool,
}

/// Exit with `code` after printing `msg` (as JSON with `--json`).
fn fail(json_mode: bool, code: i32, msg: &str) -> ! {
    if json_mode {
        println!("{}", json!({ "ok": false, "code": code, "error": msg }));
    } else {
        eprintln!("ERR: {msg}");
    }
    process::exit(code)
}

fn parse_args(args: &[String]) -> Opts {
    let json_mode = args.iter().any(|a| a == "--json");
    let usage = |m: String| -> ! { fail(json_mode, 2, &format!("{m}\nUSAGE: {USAGE}")) };
    let mut o = Opts { file: PathBuf::new(), slicer: "auto".into(), printer: None, process: None, filament: None, layer: None, plate: None, out: None, timeout: 300, json: json_mode, keep: false };
    let mut file: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let val = |i: usize| -> String { args.get(i + 1).cloned().unwrap_or_else(|| usage(format!("{a} requires a value"))) };
        match a {
            "--slicer" => {
                o.slicer = val(i).to_lowercase();
                if !matches!(o.slicer.as_str(), "auto" | "bambu" | "orca" | "prusa" | "cura") {
                    usage(format!("--slicer must be auto|orca|prusa|bambu|cura (got '{}')", o.slicer));
                }
            }
            "--printer" => o.printer = Some(val(i)),
            "--process" => o.process = Some(val(i)),
            "--filament" => o.filament = Some(val(i)),
            "--layer" => o.layer = Some(val(i).parse::<f64>().ok().filter(|l| *l > 0.0 && *l < 2.0).unwrap_or_else(|| usage("--layer expects a layer height in mm, e.g. 0.2".into()))),
            "--plate" => o.plate = Some(val(i).parse::<usize>().ok().filter(|n| *n > 0).unwrap_or_else(|| usage("--plate expects a plate number from 1".into()))),
            "--out" | "-o" => o.out = Some(PathBuf::from(val(i))),
            "--timeout" => o.timeout = val(i).parse::<u64>().ok().filter(|t| *t > 0).unwrap_or_else(|| usage("--timeout expects seconds, e.g. 300".into())),
            "--json" => {
                i += 1;
                continue;
            }
            "--keep" => {
                o.keep = true;
                i += 1;
                continue;
            }
            f if f.starts_with('-') => usage(format!("unknown flag '{f}' for `codesculpt slice`")),
            f if file.is_none() => {
                file = Some(PathBuf::from(f));
                i += 1;
                continue;
            }
            f => usage(format!("unexpected extra argument '{f}'")),
        }
        i += 2;
    }
    o.file = file.unwrap_or_else(|| usage("`codesculpt slice` needs a model file".into()));
    let ext = ext_of(&o.file);
    if !matches!(ext.as_str(), "sculpt" | "3mf" | "stl") {
        usage(format!("cannot slice '{}': expected .sculpt, .3mf or .stl", o.file.display()));
    }
    if let Some(out) = &o.out {
        let n = out.to_string_lossy().to_lowercase();
        if !(n.ends_with(".gcode") || n.ends_with(".3mf")) {
            usage(format!("--out expects x.gcode or x.gcode.3mf (got '{}')", out.display()));
        }
    }
    o
}

fn ext_of(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase()
}

// ------------------------------------------------------------------------------------ slicers

struct Slicer {
    kind: Kind,
    exe: PathBuf,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default()
}

/// Fixed install locations and the command names looked up on PATH.
fn candidates(kind: Kind) -> (Vec<PathBuf>, &'static [&'static str]) {
    let h = home();
    let (mac, names, extra): (&str, &'static [&'static str], &[&str]) = match kind {
        Kind::Bambu => ("BambuStudio.app/Contents/MacOS/BambuStudio", &["bambu-studio", "BambuStudio"], &["/opt/bambu-studio/bin/bambu-studio", r"C:\Program Files\Bambu Studio\bambu-studio.exe"]),
        Kind::Orca => ("OrcaSlicer.app/Contents/MacOS/OrcaSlicer", &["orca-slicer", "OrcaSlicer"], &["/opt/OrcaSlicer/bin/orca-slicer", r"C:\Program Files\OrcaSlicer\orca-slicer.exe"]),
        Kind::Prusa => ("PrusaSlicer.app/Contents/MacOS/PrusaSlicer", &["prusa-slicer", "PrusaSlicer", "prusa-slicer-console"], &[r"C:\Program Files\Prusa3D\PrusaSlicer\prusa-slicer-console.exe"]),
    };
    let mut v = vec![Path::new("/Applications").join(mac), h.join("Applications").join(mac)];
    v.extend(extra.iter().map(PathBuf::from));
    (v, names)
}

fn locate(kind: Kind) -> Option<PathBuf> {
    let (fixed, names) = candidates(kind);
    let path = std::env::var_os("PATH").unwrap_or_default();
    fixed.into_iter().chain(names.iter().flat_map(|n| std::env::split_paths(&path).map(move |d| d.join(n)))).find(|p| p.is_file())
}

/// The slicers `slice --slicer auto` can find, in its order of preference, with where each one is
/// (`None`: not installed). Only looks at files: nothing is run. For `codesculpt doctor`.
pub(crate) fn installed_slicers() -> Vec<(&'static str, Option<PathBuf>)> {
    [Kind::Orca, Kind::Prusa, Kind::Bambu].into_iter().map(|k| (k.id(), locate(k))).collect()
}

/// True when the Bambu Studio GUI is running (a CLI run next to it is avoided in `auto`).
fn bambu_gui_running() -> bool {
    ["BambuStudio", "bambu-studio"].iter().any(|n| Command::new("pgrep").args(["-x", n]).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()))
}

fn kind_from_name(p: &Path) -> Option<Kind> {
    let n = p.to_string_lossy().to_lowercase();
    if n.contains("bambu") {
        Some(Kind::Bambu)
    } else if n.contains("orca") {
        Some(Kind::Orca)
    } else if n.contains("prusa") {
        Some(Kind::Prusa)
    } else {
        None
    }
}

/// The slicer to run, or (exit code 3) everything that was searched.
fn find_slicer(want: &str, notes: &mut Vec<String>) -> Result<Slicer, String> {
    if want == "cura" {
        return Err("Cura has no headless slicing here: open the .3mf in Cura (File > Open) and slice there".into());
    }
    if let Some(p) = std::env::var_os("CODESCULPT_SLICER").map(PathBuf::from) {
        let kind = match want {
            "bambu" => Some(Kind::Bambu),
            "orca" => Some(Kind::Orca),
            "prusa" => Some(Kind::Prusa),
            _ => kind_from_name(&p),
        };
        let Some(kind) = kind else {
            return Err(format!("CODESCULPT_SLICER={}: cannot tell which slicer it is; add --slicer bambu|orca|prusa", p.display()));
        };
        if !p.is_file() {
            return Err(format!("CODESCULPT_SLICER={} does not exist", p.display()));
        }
        return Ok(Slicer { kind, exe: p });
    }
    let order: Vec<Kind> = match want {
        "bambu" => vec![Kind::Bambu],
        "orca" => vec![Kind::Orca],
        "prusa" => vec![Kind::Prusa],
        // auto: OrcaSlicer first (its CLI is the most robust headless), Bambu Studio last
        _ => vec![Kind::Orca, Kind::Prusa, Kind::Bambu],
    };
    let mut gui_skipped: Option<PathBuf> = None;
    for k in &order {
        if let Some(c) = locate(*k) {
            let gui = *k == Kind::Bambu && bambu_gui_running();
            if gui && want == "auto" {
                gui_skipped = Some(c);
                continue;
            }
            if gui {
                notes.push("Bambu Studio is open; slicing with a private --datadir".into());
            }
            return Ok(Slicer { kind: *k, exe: c });
        }
    }
    if let Some(p) = gui_skipped {
        return Err(format!("only Bambu Studio found ({}) and its window is open: close it or pass --slicer bambu", p.display()));
    }
    let mut searched: Vec<String> = Vec::new();
    for k in &order {
        let (fixed, names) = candidates(*k);
        searched.extend(fixed.iter().map(|p| p.display().to_string()));
        searched.push(format!("PATH: {}", names.join("/")));
    }
    Err(format!(
        "no slicer found. Searched: {}. Install Bambu Studio, OrcaSlicer or PrusaSlicer, or set CODESCULPT_SLICER=/path/to/slicer (add --slicer bambu|orca|prusa if its name does not say). Cura: open the .3mf in Cura.",
        searched.join(", ")
    ))
}

// ------------------------------------------------------------------------------------ presets

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sub {
    Machine,
    Process,
    Filament,
}

impl Sub {
    fn dir(self) -> &'static str {
        match self {
            Sub::Machine => "machine",
            Sub::Process => "process",
            Sub::Filament => "filament",
        }
    }
}

#[derive(Debug)]
struct Entry {
    sub: Sub,
    stem: String,
    path: PathBuf,
    vendor: PathBuf,
    user: bool,
}

/// Bambu/Orca preset files: bundled system profiles (`<vendor>/{machine,process,filament}/**.json`)
/// and the user's own presets (`user/<id>/{machine,process,filament}/*.json`), user first.
#[derive(Default)]
struct Presets {
    entries: Vec<Entry>,
    /// When set, process/filament searches stay in these folders (the printer's vendor and
    /// shared libraries); Orca ships 12k presets and flattening them all takes seconds.
    scope: std::cell::RefCell<Vec<PathBuf>>,
}

type Obj = Map<String, Value>;

fn read_json(p: &Path) -> Result<Obj, String> {
    let s = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
    match serde_json::from_str::<Value>(&s) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(format!("{}: not a JSON preset", p.display())),
    }
}

fn walk_json(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_json(&p, out);
        } else if ext_of(&p) == "json" {
            out.push(p);
        }
    }
}

fn str_of<'a>(o: &'a Obj, k: &str) -> &'a str {
    o.get(k).and_then(Value::as_str).unwrap_or_default()
}

fn list_has(o: &Obj, k: &str, name: &str) -> bool {
    o.get(k).and_then(Value::as_array).is_some_and(|a| a.iter().any(|v| v.as_str() == Some(name)))
}

impl Presets {
    fn add_tree(&mut self, vendor_like: &Path, user: bool) {
        for sub in [Sub::Machine, Sub::Process, Sub::Filament] {
            let mut files = Vec::new();
            walk_json(&vendor_like.join(sub.dir()), &mut files);
            files.sort();
            for path in files {
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
                self.entries.push(Entry { sub, stem, path, vendor: vendor_like.to_path_buf(), user });
            }
        }
    }

    /// Index the slicer's bundled profiles plus the user's presets.
    fn load(kind: Kind, exe: &Path) -> Presets {
        let mut ps = Presets::default();
        let app = kind.app();
        let h = home();
        let user_roots = [
            h.join("Library/Application Support").join(app).join("user"),
            h.join(".config").join(app).join("user"),
            std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(app).join("user")).unwrap_or_default(),
        ];
        for r in user_roots.iter().filter(|r| r.is_dir()) {
            if let Ok(rd) = std::fs::read_dir(r) {
                let mut ids: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
                ids.sort();
                for id in ids {
                    ps.add_tree(&id, true);
                }
            }
        }
        for root in profile_roots(kind, exe) {
            if let Ok(rd) = std::fs::read_dir(&root) {
                let mut vendors: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
                vendors.sort();
                for v in vendors {
                    ps.add_tree(&v, false);
                }
            }
        }
        ps
    }

    /// Entry named `name` (user presets first); `near` prefers the same vendor folder, which
    /// matters for Orca where every vendor ships its own `fdm_filament_pla` base.
    fn find(&self, sub: Sub, name: &str, near: Option<&Path>) -> Option<&Entry> {
        let hits: Vec<&Entry> = self.entries.iter().filter(|e| e.sub == sub && e.stem == name).collect();
        let lib = |e: &&&Entry| e.vendor.file_name().is_some_and(|n| n.to_string_lossy().contains("Library"));
        let same = |e: &&&Entry| near.is_some_and(|v| e.vendor == v);
        if let Some(e) = hits.iter().find(same).or_else(|| hits.iter().find(lib)).or(hits.first()) {
            return Some(e);
        }
        // the file name differs from the preset name: slow scan
        self.entries.iter().filter(|e| e.sub == sub).find(|e| read_json(&e.path).is_ok_and(|o| str_of(&o, "name") == name))
    }

    /// The preset with its `inherits` chain and `include` templates merged in, ready for
    /// `--load-settings` / `--load-filaments`.
    fn flatten(&self, e: &Entry, depth: usize) -> Result<Obj, String> {
        if depth > 24 {
            return Err(format!("preset '{}': inherits chain too deep", e.stem));
        }
        let own = read_json(&e.path)?;
        let mut out = match own.get("inherits").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            Some(parent) => {
                let pe = self.find(e.sub, parent, Some(&e.vendor)).ok_or_else(|| format!("preset '{}' inherits '{parent}', which was not found", e.stem))?;
                self.flatten(pe, depth + 1)?
            }
            None => Obj::new(),
        };
        for (k, v) in own {
            out.insert(k, v);
        }
        out.remove("inherits");
        if let Some(Value::Array(incs)) = out.remove("include") {
            for inc in incs.iter().filter_map(Value::as_str) {
                let ie = self.find(e.sub, inc, Some(&e.vendor)).ok_or_else(|| format!("preset '{}' includes '{inc}', which was not found", e.stem))?;
                for (k, v) in self.flatten(ie, depth + 1)? {
                    if !matches!(k.as_str(), "name" | "instantiation" | "type" | "from" | "setting_id" | "inherits" | "include") {
                        out.insert(k, v);
                    }
                }
            }
        }
        Ok(out)
    }

    /// A usable preset whose name is `lower` (any case); skips templates and `machine_model` files
    /// such as "Bambu Lab P1S.json".
    fn exact(&self, sub: Sub, lower: &str) -> Option<&Entry> {
        self.scan(sub, |n| n.to_lowercase() == lower).into_iter().find(|(_, o)| str_of(o, "type") != "machine_model" && !str_of(o, "name").contains("template")).map(|(e, _)| e)
    }

    /// `compatible_printers` names `machine`, in the preset itself or (Voron, others) a parent.
    fn fits(&self, e: &Entry, own: &Obj, machine: &str) -> bool {
        match own.get("compatible_printers").and_then(Value::as_array) {
            Some(a) if !a.is_empty() => list_has(own, "compatible_printers", machine),
            _ => own.contains_key("inherits") && self.flatten(e, 0).is_ok_and(|f| list_has(&f, "compatible_printers", machine)),
        }
    }

    fn in_scope(&self, vendor: &Path) -> bool {
        let s = self.scope.borrow();
        s.is_empty() || s.iter().any(|v| v == vendor)
    }

    /// `f` within the scope, then (when it finds nothing) over every vendor.
    fn widen<'a, T>(&'a self, f: impl Fn(&'a Self) -> Result<T, String>) -> Result<T, String> {
        f(self).or_else(|_| {
            let saved = std::mem::take(&mut *self.scope.borrow_mut());
            let r = f(self);
            *self.scope.borrow_mut() = saved;
            r
        })
    }

    /// Instantiable presets of `sub` whose name satisfies `keep`, with their own JSON.
    fn scan(&self, sub: Sub, keep: impl Fn(&str) -> bool) -> Vec<(&Entry, Obj)> {
        self.entries
            .iter()
            .filter(|e| e.sub == sub && (e.user || self.in_scope(&e.vendor)) && keep(&e.stem))
            .filter_map(|e| read_json(&e.path).ok().map(|o| (e, o)))
            .filter(|(e, o)| e.user || str_of(o, "instantiation") != "false")
            .collect()
    }

    fn pick_machine(&self, q: &str) -> Result<&Entry, String> {
        let ql = q.to_lowercase();
        if let Some(e) = self.exact(Sub::Machine, &ql) {
            return Ok(e);
        }
        // every word must appear; Bambu's short names map to the preset spelling
        let words: Vec<String> = ql
            .split_whitespace()
            .flat_map(|w| match w {
                "x1c" => vec!["x1".to_string(), "carbon".to_string()],
                "a1m" => vec!["a1".to_string(), "mini".to_string()],
                w => vec![w.to_string()],
            })
            .collect();
        let mut c = self.scan(Sub::Machine, |n| {
            let n = n.to_lowercase();
            words.iter().all(|w| n.contains(w.as_str()))
        });
        c.retain(|(_, o)| !str_of(o, "name").contains("template") && str_of(o, "type") != "machine_model");
        c.sort_by_key(|(e, _)| (e.user, !e.stem.contains("0.4 nozzle"), e.stem.len()));
        match c.first() {
            Some((e, _)) => Ok(e),
            None => {
                let word = ql.split_whitespace().last().unwrap_or_default().to_string();
                let mut near: Vec<&str> = self.entries.iter().filter(|e| e.sub == Sub::Machine && e.stem.to_lowercase().contains(&word) && !e.stem.contains("template") && !e.stem.starts_with("fdm")).map(|e| e.stem.as_str()).collect();
                near.dedup();
                near.truncate(6);
                Err(format!("no printer preset matches '{q}'{}", if near.is_empty() { String::new() } else { format!(" (try: {})", near.join("; ")) }))
            }
        }
    }

    /// Process for `machine` at `layer` mm: "Standard" first. Returns (entry, layer override)
    /// where the override is set when no preset has that layer height.
    fn pick_process(&self, machine: &str, layer: f64) -> Result<(&Entry, Option<f64>), String> {
        let prefix = format!("{layer:.2}mm");
        let rank = |n: &str| if n.contains("Standard") { 0 } else if n.contains("Optimal") || n.contains("Balanced") { 1 } else { 2 };
        let mut c: Vec<(&Entry, Obj)> = self.scan(Sub::Process, |n| n.starts_with(&prefix));
        c.retain(|(e, o)| !e.user && self.fits(e, o, machine));
        c.sort_by_key(|(e, _)| (rank(&e.stem), e.stem.len()));
        if let Some((e, _)) = c.first() {
            return Ok((e, None));
        }
        let mut any: Vec<(&Entry, Obj)> = self.scan(Sub::Process, |_| true);
        any.retain(|(e, o)| !e.user && self.fits(e, o, machine));
        let lh = |n: &str| n.split("mm").next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(9.0);
        any.sort_by(|a, b| (rank(&a.0.stem), (lh(&a.0.stem) - layer).abs()).partial_cmp(&(rank(&b.0.stem), (lh(&b.0.stem) - layer).abs())).unwrap_or(std::cmp::Ordering::Equal));
        any.first().map(|(e, _)| (*e, Some(layer))).ok_or_else(|| format!("no process preset is compatible with '{machine}'"))
    }

    /// Filament for `machine` matching `q` ("PLA", "PETG", or a full preset name).
    fn pick_filament(&self, machine: &str, q: &str) -> Result<&Entry, String> {
        let ql = q.to_lowercase();
        if let Some(e) = self.exact(Sub::Filament, &ql) {
            return Ok(e);
        }
        let bambu = machine.starts_with("Bambu Lab");
        // "PLA" should find "Generic PLA" / "Bambu PLA Basic", not "Generic PLA-CF" or "PLA Silk"
        let qt: Vec<&str> = ql.split_whitespace().collect();
        type Rank = (u8, u8, u8, usize, usize);
        let mut c: Vec<(&Entry, Rank)> = self
            .scan(Sub::Filament, |n| n.to_lowercase().contains(&ql))
            .into_iter()
            .filter(|(e, _)| !e.user)
            .filter_map(|(e, o)| {
                let fit = self.fits(e, &o, machine);
                if !fit && o.get("compatible_printers").and_then(Value::as_array).is_some_and(|a| !a.is_empty()) {
                    return None;
                }
                let n = e.stem.to_lowercase();
                let toks: Vec<&str> = n.split([' ', '@', '(', ')']).filter(|t| !t.is_empty()).collect();
                let whole = u8::from(!qt.iter().all(|q| toks.contains(q)));
                let kind = if bambu && n.starts_with(&format!("bambu {ql} basic")) {
                    0
                } else if toks.contains(&"generic") {
                    1
                } else if bambu && n.starts_with(&format!("bambu {ql}")) {
                    2
                } else {
                    3
                };
                Some((e, (u8::from(!fit), whole, kind, toks.len(), n.len())))
            })
            .collect();
        c.sort_by_key(|(_, r)| *r);
        c.first().map(|(e, _)| *e).ok_or_else(|| format!("no filament preset matches '{q}' for '{machine}'"))
    }
}

/// Bundled profile folders for the slicer binary (`CODESCULPT_SLICER_PROFILES` overrides).
fn profile_roots(kind: Kind, exe: &Path) -> Vec<PathBuf> {
    if let Some(p) = std::env::var_os("CODESCULPT_SLICER_PROFILES") {
        return vec![PathBuf::from(p)];
    }
    let exe = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let share = match kind {
        Kind::Bambu => "BambuStudio",
        Kind::Orca => "OrcaSlicer",
        Kind::Prusa => "PrusaSlicer",
    };
    [dir.join("../Resources/profiles"), dir.join("resources/profiles"), dir.join("../resources/profiles"), dir.join("../share").join(share).join("profiles")]
        .into_iter()
        .filter(|p| p.is_dir())
        .collect()
}

// ------------------------------------------------------------------------------------ zip

/// Entries of a zip archive (stored or deflated), in archive order.
fn zip_read(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let u16le = |i: usize| -> Result<usize, String> { data.get(i..i + 2).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]]))).ok_or_else(|| "zip: truncated".to_string()) };
    let u32le = |i: usize| -> Result<usize, String> { data.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(|| "zip: truncated".to_string()) };
    let eocd = (0..data.len().saturating_sub(21)).rev().take(70_000).find(|&i| data[i..].starts_with(b"PK\x05\x06")).ok_or("not a zip/3mf file (no end of central directory)")?;
    let count = u16le(eocd + 10)?;
    let mut p = u32le(eocd + 16)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if !data.get(p..).is_some_and(|d| d.starts_with(b"PK\x01\x02")) {
            return Err("zip: bad central directory".into());
        }
        let method = u16le(p + 10)?;
        let csize = u32le(p + 20)?;
        let usize_ = u32le(p + 24)?;
        let (nlen, xlen, clen) = (u16le(p + 28)?, u16le(p + 30)?, u16le(p + 32)?);
        let local = u32le(p + 42)?;
        if csize == 0xFFFF_FFFF || local == 0xFFFF_FFFF {
            return Err("zip64 archives are not supported".into());
        }
        let name = String::from_utf8_lossy(data.get(p + 46..p + 46 + nlen).ok_or("zip: truncated name")?).into_owned();
        let start = local + 30 + u16le(local + 26)? + u16le(local + 28)?;
        let raw = data.get(start..start + csize).ok_or("zip: truncated entry")?;
        let bytes = match method {
            0 => raw.to_vec(),
            8 => {
                // raw deflate: borrow the PNG decoder's zlib inflater behind a 2-byte zlib header
                let mut z = Vec::with_capacity(raw.len() + 2);
                z.extend_from_slice(&[0x78, 0x01]);
                z.extend_from_slice(raw);
                codesculpt_core::image_io::inflate_zlib(&z, usize_.max(1) + 64).map_err(|e| format!("zip entry '{name}': {e}"))?
            }
            m => return Err(format!("zip entry '{name}': compression method {m} not supported")),
        };
        out.push((name, bytes));
        p += 46 + nlen + xlen + clen;
    }
    Ok(out)
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *t = c;
    }
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = table[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

/// Stored (uncompressed) zip of `files`.
fn zip_write(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let (crc, len, off) = (crc32(data), data.len() as u32, out.len() as u32);
        let n = name.as_bytes();
        let head = |sig: &[u8], central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(sig);
            if central {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            for v in [20u16, 0, 0, 0, 0x21] {
                h.extend_from_slice(&v.to_le_bytes());
            }
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&len.to_le_bytes());
            h.extend_from_slice(&len.to_le_bytes());
            h.extend_from_slice(&(n.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            if central {
                for v in [0u16, 0, 0] {
                    h.extend_from_slice(&v.to_le_bytes());
                }
                h.extend_from_slice(&0u32.to_le_bytes());
                h.extend_from_slice(&off.to_le_bytes());
            }
            h.extend_from_slice(n);
            h
        };
        out.extend(head(b"PK\x03\x04", false));
        out.extend_from_slice(data);
        central.extend(head(b"PK\x01\x02", true));
    }
    let (cd_off, cd_len) = (out.len() as u32, central.len() as u32);
    out.extend(central);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    let n = files.len() as u16;
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn entry<'a>(files: &'a [(String, Vec<u8>)], name: &str) -> Option<&'a [u8]> {
    files.iter().find(|(n, _)| n == name).map(|(_, d)| d.as_slice())
}

/// A 1x1 grey PNG.
const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x00, 0x00, 0x00, 0x00, 0x3a, 0x7e, 0x9b,
    0x55, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x68, 0x00, 0x00, 0x00, 0x82, 0x00, 0x81, 0x77, 0xcd, 0x72, 0xb6, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

/// Give every plate of a Bambu-style project placeholder thumbnails, so the Bambu/Orca CLI does
/// not open an OpenGL window to render them (Bambu Studio 2.09: ~70 s, or a hang when headless).
/// Returns `None` when nothing needed adding.
fn add_thumbnails(files: &[(String, Vec<u8>)]) -> Option<Vec<(String, Vec<u8>)>> {
    let cfg = String::from_utf8_lossy(entry(files, "Metadata/model_settings.config")?).into_owned();
    let mut out_cfg = String::new();
    let mut added: Vec<String> = Vec::new();
    let mut rest = cfg.as_str();
    while let Some(i) = rest.find("<plate>") {
        let end = rest[i..].find("</plate>").map_or(rest.len(), |e| i + e);
        let block = &rest[i..end];
        out_cfg.push_str(&rest[..i]);
        let id = attr_after(block, "key=\"plater_id\" value=\"").unwrap_or_else(|| "1".into());
        if block.contains("thumbnail_file") {
            out_cfg.push_str(block);
        } else {
            let mut meta = String::new();
            for (key, file) in [("thumbnail_file", "plate_"), ("thumbnail_no_light_file", "plate_no_light_"), ("top_file", "top_"), ("pick_file", "pick_")] {
                let path = format!("Metadata/{file}{id}.png");
                meta.push_str(&format!("\n    <metadata key=\"{key}\" value=\"{path}\"/>"));
                added.push(path);
            }
            let at = block.find("<model_instance>").map(|k| block[..k].rfind('\n').unwrap_or(k)).unwrap_or(block.len());
            out_cfg.push_str(&block[..at]);
            out_cfg.push_str(&meta);
            out_cfg.push_str(&block[at..]);
        }
        rest = &rest[end..];
    }
    out_cfg.push_str(rest);
    if added.is_empty() {
        return None;
    }
    let mut out: Vec<(String, Vec<u8>)> = files.iter().map(|(n, d)| (n.clone(), if n == "Metadata/model_settings.config" { out_cfg.clone().into_bytes() } else { d.clone() })).collect();
    for p in added {
        if entry(&out, &p).is_none() {
            out.push((p, PNG_1X1.to_vec()));
        }
    }
    Some(out)
}

fn attr_after(s: &str, pat: &str) -> Option<String> {
    let i = s.find(pat)? + pat.len();
    Some(s[i..].split('"').next()?.to_string())
}

/// XML attribute `name="..."` inside one tag.
fn attr(tag: &str, name: &str) -> Option<String> {
    let pat = format!(" {name}=\"");
    attr_after(tag, &pat)
}

/// Filament slots a project uses (largest `extruder` value; 1 when none) and their display colours.
fn project_slots(files: &[(String, Vec<u8>)]) -> (usize, Vec<String>) {
    let cfg = entry(files, "Metadata/model_settings.config").map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let mut n = 0usize;
    for part in cfg.split("key=\"extruder\" value=\"").skip(1) {
        if let Some(v) = part.split('"').next().and_then(|v| v.parse::<usize>().ok()) {
            n = n.max(v);
        }
    }
    // per-layer filament swaps (`layer_colors()`) name the slots they swap to
    let layers = entry(files, "Metadata/custom_gcode_per_layer.xml").map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    for tag in layers.split("<layer ").skip(1) {
        if attr(&format!(" {tag}"), "type").as_deref() == Some("2") {
            n = n.max(attr(&format!(" {tag}"), "extruder").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0));
        }
    }
    let model = entry(files, "3D/3dmodel.model").map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let colours: Vec<String> = model.split("<base ").skip(1).filter_map(|t| attr(&format!(" {t}"), "displaycolor")).map(|c| c.chars().take(7).collect()).collect();
    (n.max(1).max(if n == 0 { colours.len() } else { 0 }), colours)
}

// ------------------------------------------------------------------------------------ results

#[derive(Default, Debug, Clone, PartialEq)]
struct Slot {
    id: usize,
    grams: f64,
    metres: f64,
    kind: String,
    colour: String,
}

/// What a G-code file says about itself (Bambu/Orca header, PrusaSlicer footer, and the moves).
#[derive(Default, Debug)]
struct GcodeStats {
    time_s: Option<f64>,
    layers: Option<u32>,
    layer_marks: u32,
    grams: Vec<f64>,
    total_g: Option<f64>,
    metres: Vec<f64>,
    tool_changes: u32,
    m600: u32,
    flush_mm: Vec<f64>,
    wipe_tower_g: Option<f64>,
    density: Vec<f64>,
    diameter: Vec<f64>,
    types: Vec<String>,
    colours: Vec<String>,
    printer: Option<String>,
    process: Option<String>,
    filament: Option<String>,
}

/// "1d 2h 3m 4s" / "25m 27s" -> seconds.
fn parse_duration(s: &str) -> Option<f64> {
    let mut total = 0.0;
    let mut any = false;
    for tok in s.split_whitespace() {
        let (num, unit) = tok.split_at(tok.len().saturating_sub(1));
        let v: f64 = num.parse().ok()?;
        total += v * match unit {
            "d" => 86400.0,
            "h" => 3600.0,
            "m" => 60.0,
            "s" => 1.0,
            _ => return None,
        };
        any = true;
    }
    any.then_some(total)
}

fn nums(s: &str) -> Vec<f64> {
    s.split([',', ';']).filter_map(|t| t.trim().parse::<f64>().ok()).collect()
}

fn texts(s: &str) -> Vec<String> {
    s.split(';').map(|t| t.trim().trim_matches('"').to_string()).collect()
}

fn analyse_gcode(text: &str) -> GcodeStats {
    let mut g = GcodeStats::default();
    let mut tool: Option<usize> = None;
    let (mut relative_e, mut last_e, mut in_flush) = (false, 0.0f64, false);
    let mut m600_at: Option<usize> = None;
    for (ln, line) in text.lines().enumerate() {
        let l = line.trim_end();
        if let Some(c) = l.strip_prefix(';') {
            let c = c.trim_start();
            let kv = |k: &str| c.strip_prefix(k).map(|r| r.trim_start_matches([' ', ':', '=']).trim());
            if c.starts_with("LAYER_CHANGE") || c.starts_with("CHANGE_LAYER") {
                g.layer_marks += 1;
            } else if c.starts_with("FLUSH_START") {
                in_flush = true;
            } else if c.starts_with("FLUSH_END") {
                in_flush = false;
            } else if let Some(v) = kv("total layer number") {
                g.layers = v.parse().ok();
            } else if let Some(i) = c.find("total estimated time:") {
                g.time_s = parse_duration(c[i + 21..].trim());
            } else if let Some(v) = kv("estimated printing time (normal mode)") {
                g.time_s = g.time_s.or_else(|| parse_duration(v));
            } else if let Some(v) = kv("total filament weight [g]") {
                g.grams = nums(v);
            } else if let Some(v) = kv("filament used [g]") {
                g.grams = nums(v);
            } else if let Some(v) = kv("total filament used [g]") {
                g.total_g = v.parse().ok();
            } else if let Some(v) = kv("total filament used for wipe tower [g]") {
                g.wipe_tower_g = v.parse().ok();
            } else if let Some(v) = kv("filament used [mm]") {
                g.metres = nums(v).iter().map(|m| m / 1000.0).collect();
            } else if let Some(v) = kv("total filament length [mm]") {
                g.metres = nums(v).iter().map(|m| m / 1000.0).collect();
            } else if let Some(v) = kv("filament_density") {
                g.density = nums(v);
            } else if let Some(v) = kv("filament_diameter") {
                g.diameter = nums(v);
            } else if let Some(v) = kv("filament_type =") {
                g.types = texts(v);
            } else if let Some(v) = kv("filament_colour =") {
                g.colours = texts(v);
            } else if let Some(v) = kv("printer_settings_id =") {
                g.printer = Some(v.trim_matches('"').to_string());
            } else if let Some(v) = kv("print_settings_id =") {
                g.process = Some(v.trim_matches('"').to_string());
            } else if let Some(v) = kv("filament_settings_id =") {
                g.filament = Some(v.to_string());
            }
            continue;
        }
        let code = l.split(';').next().unwrap_or_default().trim();
        if code.is_empty() {
            continue;
        }
        let mut words = code.split_whitespace();
        let cmd = words.next().unwrap_or_default();
        match cmd {
            "M83" => relative_e = true,
            "M82" => relative_e = false,
            "M600" => {
                g.m600 += 1;
                m600_at = Some(ln);
            }
            "G92" => {
                for w in words {
                    if let Some(v) = w.strip_prefix('E').and_then(|v| v.parse::<f64>().ok()) {
                        last_e = v;
                    }
                }
            }
            "G0" | "G1" | "G2" | "G3" => {
                for w in words {
                    if let Some(v) = w.strip_prefix('E').and_then(|v| v.parse::<f64>().ok()) {
                        let d = if relative_e { v } else { v - last_e };
                        if !relative_e {
                            last_e = v;
                        }
                        if in_flush && d > 0.0 {
                            let t = tool.unwrap_or(0);
                            if g.flush_mm.len() <= t {
                                g.flush_mm.resize(t + 1, 0.0);
                            }
                            g.flush_mm[t] += d;
                        }
                    }
                }
            }
            t if t.len() > 1 && t.starts_with('T') && t[1..].bytes().all(|b| b.is_ascii_digit()) => {
                if let Ok(n) = t[1..].parse::<usize>() {
                    if n < 64 {
                        // single-extruder printers swap with "M600" then "T1": one change, not two
                        if m600_at.take().is_some_and(|at| ln - at <= 10) {
                            g.m600 -= 1;
                        }
                        if tool.is_some_and(|c| c != n) {
                            g.tool_changes += 1;
                        }
                        tool = Some(n);
                    }
                }
            }
            _ => {}
        }
    }
    g
}

impl GcodeStats {
    /// Flush grams from the extrusion inside `; FLUSH_START` blocks.
    fn flush_g(&self) -> Option<f64> {
        if self.flush_mm.is_empty() {
            return None;
        }
        Some(
            self.flush_mm
                .iter()
                .enumerate()
                .map(|(t, mm)| {
                    let d = self.diameter.get(t).or(self.diameter.first()).copied().unwrap_or(1.75);
                    let rho = self.density.get(t).or(self.density.first()).copied().unwrap_or(1.24);
                    mm * std::f64::consts::PI * d * d / 4.0 * rho / 1000.0
                })
                .sum(),
        )
    }
}

/// Per-plate numbers from Bambu/Orca `Metadata/slice_info.config`.
#[derive(Default, Debug)]
struct SliceInfo {
    plates: u32,
    /// (plate number, predicted seconds, grams, objects) of every plate sliced
    per_plate: Vec<(u32, f64, f64, usize)>,
    prediction_s: f64,
    weight_g: f64,
    slots: Vec<Slot>,
    warnings: Vec<String>,
    outside: bool,
}

fn parse_slice_info(xml: &str) -> SliceInfo {
    let mut si = SliceInfo::default();
    for plate in xml.split("<plate>").skip(1) {
        si.plates += 1;
        let meta = |k: &str| attr_after(plate, &format!("key=\"{k}\" value=\"")).and_then(|v| v.parse::<f64>().ok());
        si.prediction_s += meta("prediction").unwrap_or(0.0);
        si.weight_g += meta("weight").unwrap_or(0.0);
        let index = meta("index").map_or(si.plates, |i| i as u32);
        si.per_plate.push((index, meta("prediction").unwrap_or(0.0), meta("weight").unwrap_or(0.0), plate.matches("<object ").count()));
        si.outside |= attr_after(plate, "key=\"outside\" value=\"").is_some_and(|v| v == "true");
        for tag in plate.split("<filament ").skip(1) {
            let tag = format!(" {}", tag.split("/>").next().unwrap_or_default());
            let id: usize = attr(&tag, "id").and_then(|v| v.parse().ok()).unwrap_or(0);
            let g: f64 = attr(&tag, "used_g").and_then(|v| v.parse().ok()).unwrap_or(0.0);
            let m: f64 = attr(&tag, "used_m").and_then(|v| v.parse().ok()).unwrap_or(0.0);
            match si.slots.iter_mut().find(|s| s.id == id) {
                Some(s) => {
                    s.grams += g;
                    s.metres += m;
                }
                None => si.slots.push(Slot { id, grams: g, metres: m, kind: attr(&tag, "type").unwrap_or_default(), colour: attr(&tag, "color").unwrap_or_default() }),
            }
        }
        for tag in plate.split("<warning ").skip(1) {
            let tag = format!(" {}", tag.split("/>").next().unwrap_or_default());
            if let Some(m) = attr(&tag, "msg") {
                // A1/P1 always report this one; it says nothing about the model
                if m != "not_support_traditional_timelapse" && !si.warnings.contains(&m) {
                    si.warnings.push(m);
                }
            }
        }
    }
    si.slots.sort_by_key(|s| s.id);
    si
}

/// One sliced plate: number, print time, grams, objects.
#[derive(Default, Debug, Clone, PartialEq)]
struct PlateRow {
    plate: u32,
    time_s: f64,
    grams: f64,
    objects: usize,
}

#[derive(Default, Debug)]
struct Report {
    per_plate: Vec<PlateRow>,
    time_s: Option<f64>,
    grams: f64,
    slots: Vec<Slot>,
    colour_changes: u32,
    flush_g: Option<f64>,
    layers: Option<u32>,
    plates: u32,
    printer: String,
    process: String,
    filaments: Vec<String>,
    warnings: Vec<String>,
}

fn report_from_gcode(g: &GcodeStats) -> Report {
    let n = g.grams.len().max(g.metres.len());
    let slots: Vec<Slot> = (0..n)
        .map(|i| Slot {
            id: i + 1,
            grams: g.grams.get(i).copied().unwrap_or(0.0),
            metres: g.metres.get(i).copied().unwrap_or(0.0),
            kind: g.types.get(i).or(g.types.first()).cloned().unwrap_or_default(),
            colour: g.colours.get(i).cloned().unwrap_or_default(),
        })
        .filter(|s| s.grams > 0.0 || s.metres > 0.0)
        .collect();
    Report {
        time_s: g.time_s,
        grams: g.total_g.unwrap_or_else(|| slots.iter().map(|s| s.grams).sum()),
        slots,
        colour_changes: g.tool_changes + g.m600,
        flush_g: g.flush_g().or(g.wipe_tower_g.filter(|w| *w > 0.0)),
        layers: g.layers.or((g.layer_marks > 0).then_some(g.layer_marks)),
        plates: 1,
        printer: g.printer.clone().unwrap_or_default(),
        process: g.process.clone().unwrap_or_default(),
        filaments: g.filament.as_deref().map(texts).unwrap_or_default(),
        warnings: Vec::new(),
        per_plate: Vec::new(),
    }
}

/// Summary of a Bambu/Orca `.gcode.3mf`: slice_info for grams per slot, the plate G-code for
/// time, layers, colour changes and flush, project_settings for the presets actually used.
fn report_from_3mf(files: &[(String, Vec<u8>)]) -> Result<Report, String> {
    let si = parse_slice_info(&String::from_utf8_lossy(entry(files, "Metadata/slice_info.config").ok_or("the slicer wrote no Metadata/slice_info.config")?));
    let mut r = Report { plates: si.plates, warnings: si.warnings.clone(), ..Report::default() };
    if si.outside {
        r.warnings.push("object outside the printable area".into());
    }
    let (mut time, mut layers, mut flush) = (0.0, 0u32, None::<f64>);
    let mut gcodes: Vec<&(String, Vec<u8>)> = files.iter().filter(|(n, _)| n.starts_with("Metadata/plate_") && n.ends_with(".gcode")).collect();
    gcodes.sort_by_key(|(n, _)| n.trim_start_matches("Metadata/plate_").trim_end_matches(".gcode").parse::<u32>().unwrap_or(0));
    for (name, d) in &gcodes {
        let g = analyse_gcode(&String::from_utf8_lossy(d));
        let n = name.trim_start_matches("Metadata/plate_").trim_end_matches(".gcode").parse::<u32>().unwrap_or(0);
        if let Some(&(_, pred, grams, objects)) = si.per_plate.iter().find(|p| p.0 == n) {
            r.per_plate.push(PlateRow { plate: n, time_s: g.time_s.filter(|t| *t > 0.0).unwrap_or(pred), grams, objects });
        }
        time += g.time_s.unwrap_or(0.0);
        layers += g.layers.unwrap_or(g.layer_marks);
        r.colour_changes += g.tool_changes + g.m600;
        if let Some(f) = g.flush_g() {
            flush = Some(flush.unwrap_or(0.0) + f);
        }
        if si.slots.is_empty() {
            r.slots = report_from_gcode(&g).slots;
        }
    }
    if gcodes.is_empty() {
        return Err("the slicer wrote no G-code (nothing on the plate?)".into());
    }
    r.time_s = Some(if time > 0.0 { time } else { si.prediction_s });
    r.layers = Some(layers);
    r.flush_g = flush;
    if !si.slots.is_empty() {
        r.slots = si.slots;
    }
    r.grams = r.slots.iter().map(|s| s.grams).sum();
    if let Some(Ok(Value::Object(ps))) = entry(files, "Metadata/project_settings.config").map(serde_json::from_slice::<Value>) {
        r.printer = str_of(&ps, "printer_settings_id").to_string();
        r.process = str_of(&ps, "print_settings_id").to_string();
        r.filaments = ps.get("filament_settings_id").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    }
    Ok(r)
}

fn fmt_time(s: f64) -> String {
    let s = s.round() as u64;
    let (h, m, sec) = (s / 3600, s % 3600 / 60, s % 60);
    if h > 0 {
        format!("{h}h{m:02}m")
    } else {
        format!("{m}m{sec:02}s")
    }
}

/// "print 25m27s, 6.80 g: slot1 6.17 g PLA #EDE6D1, slot2 0.63 g PLA #D4A338, 5 colour changes (flush 1.21 g), 21 layers"
fn summary_line(r: &Report) -> String {
    let mut s = format!("print {}", r.time_s.map_or("?".into(), fmt_time));
    let kinds: Vec<&str> = r.slots.iter().map(|x| x.kind.as_str()).filter(|k| !k.is_empty()).collect();
    if r.slots.len() > 1 {
        s.push_str(&format!(", {:.2} g: ", r.grams));
        s.push_str(&r.slots.iter().map(|x| format!("slot{} {:.2} g{}{}", x.id, x.grams, if x.kind.is_empty() { String::new() } else { format!(" {}", x.kind) }, if x.colour.is_empty() { String::new() } else { format!(" {}", x.colour) })).collect::<Vec<_>>().join(", "));
    } else {
        s.push_str(&format!(", {:.2} g{}", r.grams, kinds.first().map(|k| format!(" {k}")).unwrap_or_default()));
    }
    if r.colour_changes > 0 {
        s.push_str(&format!(", {} colour change{}", r.colour_changes, if r.colour_changes == 1 { "" } else { "s" }));
        if let Some(f) = r.flush_g {
            s.push_str(&format!(" (flush {f:.2} g)"));
        }
    }
    if let Some(l) = r.layers {
        s.push_str(&format!(", {l} layers"));
    }
    match r.per_plate.as_slice() {
        [] | [PlateRow { plate: 1, .. }] => {
            if r.plates > 1 {
                s.push_str(&format!(", {} plates", r.plates));
            }
        }
        [one] => s.push_str(&format!(", plate {}", one.plate)),
        rows => {
            let each: Vec<String> = rows.iter().map(|p| format!("{}: {} {:.2} g", p.plate, fmt_time(p.time_s), p.grams)).collect();
            s.push_str(&format!(", {} plates ({})", rows.len(), each.join(", ")));
        }
    }
    s
}

// ------------------------------------------------------------------------------------ running

/// Shortest useful line of a failed slicer run.
fn error_line(log: &str, rc: Option<i32>) -> String {
    let noise = ["opengl", "glfw", "thumbnail", "invalid opengl"];
    let lines: Vec<&str> = log.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let pick = lines.iter().rev().find(|l| {
        let ll = l.to_lowercase();
        (ll.contains("error") || ll.contains("failed") || ll.contains("exception") || ll.contains("empty")) && !noise.iter().any(|n| ll.contains(n))
    });
    let line = pick.or(lines.last()).map(|l| l.chars().take(240).collect::<String>()).unwrap_or_default();
    let rc = match rc {
        Some(c) => format!("exit {c}"),
        None => "killed by a signal (crash)".into(),
    };
    if line.is_empty() {
        format!("slicer failed ({rc})")
    } else {
        format!("slicer failed ({rc}): {line}")
    }
}

/// Run `cmd` in `cwd` with output to log files; kill only this child after `timeout`.
fn run_child(mut cmd: Command, cwd: &Path, timeout: u64) -> Result<(Option<i32>, String), String> {
    let out = std::fs::File::create(cwd.join("slicer.log")).map_err(|e| e.to_string())?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let mut child = cmd.current_dir(cwd).stdin(Stdio::null()).stdout(out).stderr(err).spawn().map_err(|e| format!("cannot start the slicer: {e}"))?;
    let t0 = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if t0.elapsed() > Duration::from_secs(timeout) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("slicer timed out after {timeout} s and was stopped (raise --timeout)"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let mut log = std::fs::read_to_string(cwd.join("slicer.log")).unwrap_or_default();
    // OrcaSlicer logs the real reason to 00000.log in its working folder
    if status.code() != Some(0) {
        if let Ok(l) = std::fs::read_to_string(cwd.join("00000.log")) {
            log.push('\n');
            log.push_str(&l);
        }
    }
    // Bambu's own verdict
    if let Ok(Value::Object(r)) = std::fs::read_to_string(cwd.join("result.json")).map(|s| serde_json::from_str::<Value>(&s).unwrap_or(Value::Null)) {
        let e = str_of(&r, "error_string");
        if !e.is_empty() && !e.starts_with("Success") {
            log.push_str(&format!("\nerror: {e}"));
        }
    }
    Ok((status.code(), log))
}

fn write_json(path: &Path, o: &Obj) -> Result<String, String> {
    std::fs::write(path, serde_json::to_string_pretty(o).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.display().to_string())
}

/// Model bytes as a Bambu-style 3MF: a `.sculpt` is evaluated (all parts, like `eval --scene`),
/// an `.stl` is wrapped, a `.3mf` is used as is. A script's scene comes back too (it is
/// re-arranged when the printer's bed differs from its `arrange()` bed).
fn model_3mf(file: &Path) -> Result<(Vec<u8>, bool, Option<Scene>), String> {
    match ext_of(file).as_str() {
        "3mf" => Ok((std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?, false, None)),
        "stl" => {
            let mut scene = Scene::new();
            scene.unit = Unit::Millimeter;
            let mesh = scene.load_asset_mesh_with_opts(&file.to_string_lossy(), None)?;
            let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_string();
            scene.set_part(name, mesh).map_err(|e| e.to_string())?;
            Ok((scene.export_bambu_3mf_bytes(true, None).map_err(|e| e.to_string())?, true, None))
        }
        _ => {
            let src = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
            let here = std::env::current_dir().map_err(|e| e.to_string())?;
            let dir = file.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf);
            if let Some(d) = &dir {
                std::env::set_current_dir(d).map_err(|e| format!("{}: {e}", d.display()))?;
            }
            let mut scene = Scene::new();
            scene.strict_manifold = true;
            let res = eval_script_typed(&mut scene, Dialect::Pipe, &src).map(|_| ()).map_err(|e| format!("{}: {e}", file.display()));
            let bytes = res.and_then(|()| scene.export_bambu_3mf_bytes(true, None).map_err(|e| e.to_string()));
            std::env::set_current_dir(&here).map_err(|e| e.to_string())?;
            Ok((bytes?, true, Some(scene)))
        }
    }
}

/// Printable width and depth of a machine preset (mm).
fn bed_size(machine: &Obj) -> Option<(f64, f64)> {
    let pts: Vec<(f64, f64)> = machine
        .get("printable_area")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str()).filter_map(|s| s.split_once('x')).filter_map(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?))).collect())
        .unwrap_or_default();
    (!pts.is_empty()).then(|| pts.iter().fold((0.0f64, 0.0f64), |a, p| (a.0.max(p.0), a.1.max(p.1))))
}

/// A number from a preset value: `"35"`, `"150%"`, `["15"]` or a JSON number.
fn preset_num(o: &Obj, k: &str) -> Option<f64> {
    let v = o.get(k)?;
    let v = v.as_array().and_then(|a| a.first()).unwrap_or(v);
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().trim_end_matches('%').parse().ok()))
}

/// Height of the model in a 3MF: the z span of every mesh vertex (an upper bound for the tallest
/// object, which sets the slicer's minimum prime tower depth).
fn model_height(files: &[(String, Vec<u8>)]) -> f64 {
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for (_, d) in files.iter().filter(|(n, _)| n.starts_with("3D/") && n.ends_with(".model")) {
        for part in String::from_utf8_lossy(d).split(" z=\"").skip(1) {
            if let Some(z) = part.split('"').next().and_then(|v| v.parse::<f64>().ok()) {
                lo = lo.min(z);
                hi = hi.max(z);
            }
        }
    }
    if hi >= lo {
        hi - lo
    } else {
        0.0
    }
}

/// Where the prime tower must go so it stays on the bed, or `None` when the preset spot fits.
///
/// Without `--arrange` the Bambu/Orca CLI keeps the preset spot (15, 220 on a 256 mm bed) and
/// never checks the tower against the bed; its footprint grows with the filament count, so a
/// 4-colour plate on an A1 ran off the back edge ("found gcode in unprintable area"). The
/// footprint is estimated as OrcaSlicer 2.4 does (`PartPlate::estimate_wipe_tower_size`): rib
/// wall towers are square, rectangle towers `prime_tower_width` wide. The tower then moves the
/// least distance that keeps it, its brim and a 5 mm margin on the bed.
fn tower_spot(process: &Obj, bed: (f64, f64), filaments: usize, height: f64) -> Option<(f64, f64)> {
    if filaments < 2 || preset_num(process, "enable_prime_tower") == Some(0.0) {
        return None;
    }
    let num = |k: &str, d: f64| preset_num(process, k).filter(|v| v.is_finite()).unwrap_or(d);
    let layer = num("layer_height", 0.2).max(0.04);
    let width = num("prime_tower_width", 35.0).max(1.0);
    let volume = num("prime_volume", 45.0).max(0.0) * (filaments - 1) as f64;
    let gap = num("prime_tower_infill_gap", 150.0) / 100.0;
    // WipeTower::min_depth_per_height: a tall tower needs a wider base
    let min_depth = {
        let t = [(5.0, 5.0), (100.0, 20.0), (250.0, 40.0), (350.0, 60.0)];
        match t.iter().position(|&(h, _)| h >= height) {
            Some(0) => t[0].1,
            Some(i) => t[i - 1].1 + (height - t[i - 1].0) / (t[i].0 - t[i - 1].0) * (t[i].1 - t[i - 1].1),
            None => t[t.len() - 1].1,
        }
    };
    let (w, d) = if process.get("wipe_tower_wall_type").and_then(Value::as_str).unwrap_or("rib") == "rib" {
        let volume_depth = (volume / layer * gap).sqrt();
        let depth = volume_depth.max(min_depth);
        let rib = num("wipe_tower_rib_width", 8.0).min(depth / 2.0);
        let side = rib / std::f64::consts::SQRT_2 + (depth + num("wipe_tower_extra_rib_length", 0.0)).max(volume_depth);
        (side, side)
    } else {
        (width, (volume / (layer * width) * gap).max(min_depth))
    };
    let brim = match num("prime_tower_brim_width", 3.0) {
        b if b < 0.0 => (height / 100.0).min(1.0) * 8.0,
        b => b,
    };
    let reach = brim + 5.0;
    let (x0, y0) = (num("wipe_tower_x", 15.0), num("wipe_tower_y", 220.0));
    let x = x0.min(bed.0 - w - reach).max(brim);
    let y = y0.min(bed.1 - d - reach).max(brim);
    ((x - x0).abs() > 0.05 || (y - y0).abs() > 0.05).then_some(((x * 10.0).floor() / 10.0, (y * 10.0).floor() / 10.0))
}

pub fn run(args: &[String]) {
    let o = parse_args(args);
    let jm = o.json;
    let mut notes: Vec<String> = Vec::new();
    let slicer = find_slicer(&o.slicer, &mut notes).unwrap_or_else(|e| fail(jm, 3, &e));
    if !o.file.is_file() {
        fail(jm, 2, &format!("'{}' does not exist", o.file.display()));
    }
    if slicer.kind == Kind::Prusa && o.out.as_ref().is_some_and(|p| ext_of(p) == "3mf") {
        fail(jm, 2, "PrusaSlicer writes plain G-code: use --out x.gcode");
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let work = std::env::temp_dir().join(format!("codesculpt-slice-{}-{stamp}", process::id()));
    std::fs::create_dir_all(&work).unwrap_or_else(|e| fail(jm, 1, &format!("cannot create {}: {e}", work.display())));
    let result = slice(&o, &slicer, &work, &mut notes);
    if !o.keep {
        let _ = std::fs::remove_dir_all(&work);
    }
    let (r, out) = match result {
        Ok(x) => x,
        Err(e) => {
            if o.keep {
                notes.push(format!("work dir kept: {}", work.display()));
            }
            for n in &notes {
                eprintln!("NOTE: {n}");
            }
            fail(jm, 1, &e)
        }
    };
    if o.keep {
        notes.push(format!("work dir: {}", work.display()));
    }
    if jm {
        let v = json!({
            "ok": true,
            "slicer": slicer.kind.id(),
            "exe": slicer.exe.display().to_string(),
            "printer": r.printer, "process": r.process, "filaments": r.filaments,
            "time_s": r.time_s.map(f64::round), "time": r.time_s.map(fmt_time),
            "grams": (r.grams * 100.0).round() / 100.0,
            "slots": r.slots.iter().map(|s| json!({"slot": s.id, "grams": s.grams, "metres": s.metres, "type": s.kind, "colour": s.colour})).collect::<Vec<_>>(),
            "colour_changes": r.colour_changes,
            "flush_g": r.flush_g.map(|f| (f * 100.0).round() / 100.0),
            "layers": r.layers, "plates": r.plates,
            "per_plate": r.per_plate.iter().map(|p| json!({"plate": p.plate, "time_s": p.time_s.round(), "time": fmt_time(p.time_s), "grams": (p.grams * 100.0).round() / 100.0, "objects": p.objects})).collect::<Vec<_>>(),
            "warnings": r.warnings, "notes": notes,
            "out": out.as_ref().map(|p| p.display().to_string()),
            "summary": summary_line(&r),
        });
        println!("{v}");
    } else {
        println!("{}", summary_line(&r));
        let fil = {
            let mut f = r.filaments.clone();
            f.dedup();
            f.join(", ")
        };
        println!("{}: {} | {} | {}{}", slicer.kind.id(), r.printer, r.process, fil, out.map(|p| format!(" -> {}", p.display())).unwrap_or_default());
        if !r.warnings.is_empty() {
            println!("WARN: {}", r.warnings.join("; "));
        }
        for n in &notes {
            eprintln!("NOTE: {n}");
        }
    }
}

/// Prepare inputs, run the slicer, read what it wrote. Returns the report and the kept output.
fn slice(o: &Opts, s: &Slicer, work: &Path, notes: &mut Vec<String>) -> Result<(Report, Option<PathBuf>), String> {
    let (mut bytes, generated, mut scene) = model_3mf(&o.file)?;
    let plates_in = codesculpt_core::import_3mf::count_3mf_plates(&bytes).unwrap_or(1);
    if let Some(n) = o.plate.filter(|&n| n > plates_in) {
        return Err(format!("--plate {n}: the project has {plates_in} plate{}", if plates_in == 1 { "" } else { "s" }));
    }
    let out_abs = o.out.as_ref().map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone()));
    if let Some(p) = &out_abs {
        // the input is only ever read (sliced from a copy); never write over it or over a saved project
        if std::path::absolute(&o.file).is_ok_and(|f| &f == p) {
            return Err(format!("--out {} is the input file; pick a new name", p.display()));
        }
        codesculpt_core::overwrite_guard::check(p)?;
    }
    if let Some(dir) = out_abs.as_ref().and_then(|p| p.parent()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    if s.kind == Kind::Prusa {
        if plates_in > 1 {
            return Err(format!("PrusaSlicer has no plates and this project has {plates_in}: slice it with --slicer orca (or bambu), or arrange() it onto one plate"));
        }
        let input = work.join("model.3mf");
        std::fs::write(&input, &bytes).map_err(|e| e.to_string())?;
        let gcode = out_abs.clone().unwrap_or_else(|| work.join("model.gcode"));
        let mut cmd = Command::new(&s.exe);
        cmd.arg("--export-gcode");
        if let Some(p) = &o.printer {
            if Path::new(p).is_file() {
                cmd.arg("--load").arg(std::path::absolute(p).unwrap_or_else(|_| PathBuf::from(p)));
            } else {
                cmd.args(["--printer-profile", p]);
            }
        }
        if let Some(p) = &o.process {
            cmd.args(["--print-profile", p]);
        }
        if let Some(f) = &o.filament {
            cmd.args(["--material-profile", f]);
        }
        if let Some(l) = o.layer {
            cmd.args(["--layer-height", &format!("{l}")]);
        }
        cmd.arg("--output").arg(&gcode).arg(&input);
        let (rc, log) = run_child(cmd, work, o.timeout)?;
        if rc != Some(0) || !gcode.is_file() {
            return Err(error_line(&log, rc));
        }
        let mut r = report_from_gcode(&analyse_gcode(&std::fs::read_to_string(&gcode).map_err(|e| e.to_string())?));
        let mut warns: Vec<String> = log.lines().map(str::trim).filter(|l| l.to_lowercase().starts_with("warning")).map(|l| l.chars().take(200).collect()).collect();
        warns.dedup();
        warns.truncate(3);
        r.warnings = warns;
        return Ok((r, out_abs));
    }

    // Bambu Studio / OrcaSlicer
    let mut files = zip_read(&bytes)?;
    let (mut slots, mut colours) = project_slots(&files);
    let input = work.join("model.3mf");
    // laid out by arrange() (script or saved project): slice at those places, plate by plate
    let laid_out = scene.as_ref().map_or_else(|| entry(&files, codesculpt_core::arrange::LAYOUT_CONFIG).and_then(|b| codesculpt_core::arrange::Layout::from_config(&String::from_utf8_lossy(b))), |sc| sc.slicer.layout.clone());
    let embedded = entry(&files, "Metadata/project_settings.config").is_some();
    let use_embedded = embedded && !generated && o.printer.is_none() && o.process.is_none() && o.filament.is_none() && o.layer.is_none();
    let gcode3mf = match &out_abs {
        Some(p) if ext_of(p) == "3mf" => p.clone(),
        _ => work.join("out.gcode.3mf"),
    };
    let datadir = work.join("slicer-data");
    std::fs::create_dir_all(&datadir).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&s.exe);
    cmd.arg("--datadir").arg(&datadir).args(["--slice", &o.plate.unwrap_or(0).to_string()]);
    // a saved project laid out for another bed: what to do when the slicer cannot re-arrange it
    let mut other_bed: Option<String> = None;
    if use_embedded {
        notes.push("sliced with the settings saved in the 3mf".into());
    } else {
        let ps = Presets::load(s.kind, &s.exe);
        if ps.entries.is_empty() {
            return Err(format!("no {} profiles found next to {} (set CODESCULPT_SLICER_PROFILES=/path/to/profiles)", s.kind.app(), s.exe.display()));
        }
        let me = ps.pick_machine(o.printer.as_deref().unwrap_or(DEFAULT_PRINTER))?;
        let mut machine = ps.flatten(me, 0)?;
        let mname = str_of(&machine, "name").to_string();
        let mname = if mname.is_empty() { me.stem.clone() } else { mname };
        let mut scope = vec![me.vendor.clone()];
        scope.extend(ps.entries.iter().map(|e| &e.vendor).filter(|v| v.file_name().is_some_and(|n| n.to_string_lossy().contains("Library"))).cloned());
        scope.dedup();
        *ps.scope.borrow_mut() = scope;
        let layer = o.layer.unwrap_or(0.2);
        let (pe, layer_override) = match &o.process {
            Some(p) => (ps.find(Sub::Process, p, None).ok_or_else(|| format!("no process preset named '{p}'"))?, o.layer),
            None => ps.widen(|p| p.pick_process(&mname, layer))?,
        };
        let mut process = ps.flatten(pe, 0)?;
        if let Some(l) = layer_override {
            notes.push(format!("no {l:.2} mm process for {mname}: using '{}' with layer_height {l}", pe.stem));
            process.insert("layer_height".into(), Value::String(format!("{l}")));
        }
        machine.insert("type".into(), "machine".into());
        process.insert("type".into(), "process".into());
        let wanted: Vec<String> = o.filament.as_deref().unwrap_or("PLA").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        // an arranged script follows the printer's bed: arrange() again for it
        let bed = bed_size(&machine);
        let mut layout = laid_out.clone();
        if let (Some(sc), Some((w, d)), Some(l)) = (scene.as_mut(), bed, laid_out.as_ref()) {
            if (l.bed.0 - w).abs() > 1.0 || (l.bed.1 - d).abs() > 1.0 {
                let short = codesculpt_core::arrange::printer_bed(&mname).map(|b| b.0.to_string());
                let rep = codesculpt_core::arrange::rearrange_for(sc, (w, d), short).map_err(|e| e.to_string())?;
                notes.push(format!("arranged for {} by the script; {}", l.label(), rep.line.replacen("arrange: ", "re-arranged: ", 1)));
                bytes = sc.export_bambu_3mf_bytes(true, None).map_err(|e| e.to_string())?;
                files = zip_read(&bytes)?;
                (slots, colours) = project_slots(&files);
                layout = sc.slicer.layout.clone();
            }
        }
        let fits_layout = layout.as_ref().is_some_and(|l| bed.is_none_or(|(w, d)| (l.bed.0 - w).abs() <= 1.0 && (l.bed.1 - d).abs() <= 1.0));
        if let (Some(l), Some((w, d)), false) = (layout.as_ref(), bed, fits_layout) {
            notes.push(format!("the project is laid out for {}, the printer bed is {w:.0}x{d:.0}: the slicer re-arranges it", l.label()));
            other_bed = Some(format!(
                "the project is laid out for {} plates; slice the .sculpt script (it is arranged again for this printer) or export it with arrange(printer=...) for this bed",
                l.label()
            ));
        }
        // Bambu / Orca keep one prime tower spot per plate: every plate gets the one set here
        let plates_now = codesculpt_core::import_3mf::count_3mf_plates(&bytes).unwrap_or(1).max(1);
        let per_plate = |v: String| json!(vec![v; plates_now]);
        if fits_layout || (layout.is_none() && plates_in > 1) {
            // keep every object where arrange() (or the project) put it, on its plate
            cmd.args(["--arrange", "0"]);
        } else if let Some((w, d)) = bed.filter(|(w, d)| (generated || layout.is_some()) && ((w - 256.0).abs() > 1.0 || (d - 256.0).abs() > 1.0)) {
            // CodeSculpt projects sit centred on a 256 mm bed; on other beds let the slicer
            // arrange them and keep the prime tower (default 15,220) on the plate
            cmd.args(["--arrange", "1"]);
            if slots > 1 && (d < 280.0 || w < 60.0) {
                process.insert("wipe_tower_x".into(), per_plate("15".into()));
                process.insert("wipe_tower_y".into(), per_plate(format!("{:.0}", (d - 60.0).max(0.0))));
            }
        }
        if let Some((x, y)) = bed_size(&machine).and_then(|bed| tower_spot(&process, bed, slots, model_height(&files))) {
            process.insert("wipe_tower_x".into(), per_plate(format!("{x}")));
            process.insert("wipe_tower_y".into(), per_plate(format!("{y}")));
            notes.push(format!("prime tower for {slots} filaments moved to x={x} y={y} to stay on the bed"));
        }
        // the CLI defaults to Cool Plate (35 C bed for PLA, refuses PETG); Bambu printers ship
        // with the Textured PEI plate
        if mname.starts_with("Bambu Lab") && !process.contains_key("curr_bed_type") {
            process.insert("curr_bed_type".into(), "Textured PEI Plate".into());
        }
        let mut fpaths = Vec::new();
        for i in 0..slots {
            let q = wanted.get(i).or(wanted.last()).cloned().unwrap_or_else(|| "PLA".into());
            let fe = ps.widen(|p| p.pick_filament(&mname, &q))?;
            let mut f = ps.flatten(fe, 0)?;
            f.insert("type".into(), "filament".into());
            if let Some(c) = colours.get(i) {
                f.insert("filament_colour".into(), json!([c]));
            }
            // Orca refuses several filaments when a non-Bambu preset lacks this one
            f.entry("filament_is_support").or_insert_with(|| json!(["0"]));
            fpaths.push(write_json(&work.join(format!("filament{}.json", i + 1)), &f)?);
        }
        let mf = write_json(&work.join("machine.json"), &machine)?;
        let pf = write_json(&work.join("process.json"), &process)?;
        cmd.arg("--load-settings").arg(format!("{mf};{pf}"));
        cmd.arg("--load-filaments").arg(fpaths.join(";"));
    }
    std::fs::write(&input, add_thumbnails(&files).map_or_else(|| bytes.clone(), |f| zip_write(&f))).map_err(|e| e.to_string())?;
    cmd.arg("--export-3mf").arg(&gcode3mf).arg(&input);
    let (rc, log) = run_child(cmd, work, o.timeout)?;
    if rc != Some(0) || !gcode3mf.is_file() {
        return Err(match other_bed {
            Some(hint) => format!("{}; {hint}", error_line(&log, rc)),
            None => error_line(&log, rc),
        });
    }
    let outf = zip_read(&std::fs::read(&gcode3mf).map_err(|e| e.to_string())?)?;
    let mut r = report_from_3mf(&outf)?;
    // the vitrification check is about enclosed printers; the open A1 / A1 mini print PLA on
    // the 65 C textured plate every day
    if r.printer.starts_with("Bambu Lab A1") {
        r.warnings.retain(|w| w != "bed_temperature_too_high_than_filament");
    }
    let kept = match &out_abs {
        Some(p) if ext_of(p) == "gcode" => {
            let mut plates: Vec<(u32, &Vec<u8>)> = outf
                .iter()
                .filter(|(n, _)| n.starts_with("Metadata/plate_") && n.ends_with(".gcode"))
                .map(|(n, d)| (n.trim_start_matches("Metadata/plate_").trim_end_matches(".gcode").parse::<u32>().unwrap_or(0), d))
                .collect();
            plates.sort_by_key(|(n, _)| *n);
            // the first plate sliced takes the name asked for, the others `_plateN`
            for (i, (n, d)) in plates.iter().enumerate() {
                let path = if i == 0 { p.clone() } else { p.with_file_name(format!("{}_plate{n}.gcode", p.file_stem().and_then(|s| s.to_str()).unwrap_or("out").trim_end_matches(".gcode"))) };
                std::fs::write(&path, d).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            Some(p.clone())
        }
        Some(p) => Some(p.clone()),
        None => None,
    };
    Ok((r, kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRUSA_FOOTER: &str = "M600\nG1 X0\nT0\nM107\n;LAYER_CHANGE\n;Z:0.2\nT0\nG1 X1 E1\n;LAYER_CHANGE\n;Z:0.4\nT1\nG1 X2 E1\n;LAYER_CHANGE\n;Z:0.6\nT0\n;LAYER_CHANGE\n;Z:0.8\nM600\n\
; filament used [mm] = 1234.56, 789.00\n; filament used [cm3] = 2.97, 1.90\n; filament used [g] = 3.69, 2.36\n; filament cost = 0.07, 0.05\n\
; total filament used [g] = 6.05\n; total filament cost = 0.12\n; total filament used for wipe tower [g] = 1.40\n\
; estimated printing time (normal mode) = 1h 2m 3s\n; estimated printing time (silent mode) = 1h 5m 0s\n\
; prusaslicer_config = begin\n; filament_colour = #FF8000;#FFFFFF\n; filament_type = PLA;PETG\n; filament_settings_id = \"Prusament PLA\";\"Prusament PETG\"\n\
; print_settings_id = 0.20mm QUALITY @MK4\n; printer_settings_id = Original Prusa MK4 Input Shaper 0.4 nozzle\n; prusaslicer_config = end\n";

    #[test]
    fn prusa_footer_parses() {
        let g = analyse_gcode(PRUSA_FOOTER);
        let r = report_from_gcode(&g);
        assert_eq!(r.time_s, Some(3723.0));
        assert_eq!(r.layers, Some(4));
        assert!((r.grams - 6.05).abs() < 1e-9);
        assert_eq!(r.slots.len(), 2);
        assert_eq!((r.slots[1].grams, r.slots[1].kind.as_str(), r.slots[1].colour.as_str()), (2.36, "PETG", "#FFFFFF"));
        assert!((r.slots[0].metres - 1.23456).abs() < 1e-9);
        assert_eq!(r.colour_changes, 3, "T0->T1, T1->T0 and one lone M600 (the start M600+T0 is a load)");
        assert_eq!(r.flush_g, Some(1.40), "wipe tower grams stand in for flush");
        assert_eq!(r.printer, "Original Prusa MK4 Input Shaper 0.4 nozzle");
        assert_eq!(r.filaments, vec!["Prusament PLA", "Prusament PETG"]);
        assert_eq!(summary_line(&r), "print 1h02m, 6.05 g: slot1 3.69 g PLA #FF8000, slot2 2.36 g PETG #FFFFFF, 3 colour changes (flush 1.40 g), 4 layers");
    }

    const BAMBU_GCODE: &str = "; HEADER_BLOCK_START\n; BambuStudio 02.09.01.70\n; model printing time: 19m 9s; total estimated time: 25m 26s\n; total layer number: 21\n\
; total filament length [mm] : 2137.31,229.54\n; total filament weight [g] : 6.48,0.70\n; filament_density: 1.26,1.26\n; filament_diameter: 1.75,1.75\n; HEADER_BLOCK_END\n\
M83\nM620 S0A\nT0\nM621 S0A\nT1000\n; CHANGE_LAYER\nG1 X1 E2\nM620 S1A\nT1\n; FLUSH_START\nG1 E23.7 F100\nG1 E-1\nG1 E6.3\n; FLUSH_END\nG1 E5\n; CHANGE_LAYER\nT1\nT255\n";

    #[test]
    fn bambu_header_and_flush() {
        let g = analyse_gcode(BAMBU_GCODE);
        assert_eq!(g.time_s, Some(1526.0));
        assert_eq!(g.layers, Some(21));
        assert_eq!(g.layer_marks, 2);
        assert_eq!(g.grams, vec![6.48, 0.70]);
        assert_eq!(g.tool_changes, 1, "T1000/T255 are not filaments; repeated T1 is no change");
        // 30 mm of 1.75 mm filament at 1.26 g/cm3
        let want = 30.0 * std::f64::consts::PI * 1.75 * 1.75 / 4.0 * 1.26 / 1000.0;
        assert!((g.flush_g().expect("flush") - want).abs() < 1e-9);
    }

    #[test]
    fn absolute_e_flush() {
        let g = analyse_gcode("M82\nG92 E0\nT0\nG1 E5\nT1\n; FLUSH_START\nG1 E15\nG92 E0\nG1 E4\n; FLUSH_END\nG1 E10\n");
        assert_eq!(g.flush_mm, vec![0.0, 14.0]);
        assert_eq!(g.tool_changes, 1);
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("25m 27s"), Some(1527.0));
        assert_eq!(parse_duration("1d 2h 3m 4s"), Some(93784.0));
        assert_eq!(parse_duration("soon"), None);
        assert_eq!(fmt_time(1527.0), "25m27s");
        assert_eq!(fmt_time(7980.0), "2h13m");
    }

    #[test]
    fn slice_info_parses() {
        let xml = r##"<config><plate>
    <metadata key="prediction" value="1526"/>
    <metadata key="weight" value="7.17"/>
    <metadata key="outside" value="false"/>
    <filament id="1" tray_info_idx="GFA00" type="PLA" color="#EDE6D1" used_m="2.14" used_g="6.48" group_id="0"/>
    <filament id="2" tray_info_idx="GFA00" type="PLA" color="#D4A338" used_m="0.23" used_g="0.70" group_id="0"/>
    <warning msg="not_support_traditional_timelapse" level="2" error_code ="10018003"  />
    <warning msg="filament_too_hot" level="1" error_code ="1"  />
  </plate></config>"##;
        let si = parse_slice_info(xml);
        assert_eq!((si.plates, si.prediction_s, si.weight_g), (1, 1526.0, 7.17));
        assert_eq!(si.slots.len(), 2);
        assert_eq!((si.slots[1].id, si.slots[1].grams, si.slots[1].colour.as_str()), (2, 0.70, "#D4A338"));
        assert_eq!(si.warnings, vec!["filament_too_hot"]);
    }

    #[test]
    fn plates_are_reported_one_by_one() {
        let xml = r##"<config><plate>
    <metadata key="index" value="1"/>
    <metadata key="prediction" value="600"/>
    <metadata key="weight" value="2.50"/>
    <object identify_id="504" name="a" skipped="false" />
    <object identify_id="505" name="b" skipped="false" />
    <filament id="1" type="PLA" color="#FFFFFF" used_m="0.80" used_g="2.50"/>
  </plate><plate>
    <metadata key="index" value="3"/>
    <metadata key="prediction" value="120"/>
    <metadata key="weight" value="1.25"/>
    <object identify_id="506" name="c" skipped="false" />
    <filament id="1" type="PLA" color="#FFFFFF" used_m="0.40" used_g="1.25"/>
  </plate></config>"##;
        let si = parse_slice_info(xml);
        assert_eq!(si.per_plate, vec![(1, 600.0, 2.5, 2), (3, 120.0, 1.25, 1)]);
        // G-code without a time header: the slicer's prediction per plate
        let files: Vec<(String, Vec<u8>)> = vec![
            ("Metadata/slice_info.config".into(), xml.as_bytes().to_vec()),
            ("Metadata/plate_3.gcode".into(), b"G1 X1\n".to_vec()),
            ("Metadata/plate_1.gcode".into(), b"G1 X1\n".to_vec()),
        ];
        let r = report_from_3mf(&files).unwrap();
        assert_eq!(r.per_plate, vec![PlateRow { plate: 1, time_s: 600.0, grams: 2.5, objects: 2 }, PlateRow { plate: 3, time_s: 120.0, grams: 1.25, objects: 1 }]);
        let line = summary_line(&r);
        assert!(line.ends_with(", 2 plates (1: 10m00s 2.50 g, 3: 2m00s 1.25 g)"), "{line}");
        // `--plate 3`: one plate, named
        let one = Report { per_plate: vec![PlateRow { plate: 3, time_s: 120.0, grams: 1.25, objects: 1 }], plates: 1, ..Report::default() };
        assert!(summary_line(&one).ends_with(", plate 3"), "{}", summary_line(&one));
    }

    /// A deflated two-entry zip written by Python's zipfile.
    const DEFLATED_ZIP: &[u8] = &[
        80, 75, 3, 4, 20, 0, 0, 0, 8, 0, 20, 85, 138, 93, 0, 42, 9, 107, 29, 0, 0, 0, 114, 0, 0, 0, 5, 0, 0, 0, 97, 46, 116, 120, 116, 203, 72, 205, 201, 201, 87, 200, 192, 32, 83, 82, 211, 114, 18, 75, 82, 21,
        202, 243, 139, 114, 82, 184, 48, 229, 201, 87, 5, 0, 80, 75, 3, 4, 20, 0, 0, 0, 8, 0, 20, 85, 138, 93, 43, 132, 38, 18, 6, 0, 0, 0, 4, 0, 0, 0, 17, 0, 0, 0, 77, 101, 116, 97, 100, 97, 116, 97, 47,
        98, 46, 99, 111, 110, 102, 105, 103, 179, 169, 208, 183, 3, 0, 80, 75, 1, 2, 20, 3, 20, 0, 0, 0, 8, 0, 20, 85, 138, 93, 0, 42, 9, 107, 29, 0, 0, 0, 114, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        128, 1, 0, 0, 0, 0, 97, 46, 116, 120, 116, 80, 75, 1, 2, 20, 3, 20, 0, 0, 0, 8, 0, 20, 85, 138, 93, 43, 132, 38, 18, 6, 0, 0, 0, 4, 0, 0, 0, 17, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 1, 64, 0, 0,
        0, 77, 101, 116, 97, 100, 97, 116, 97, 47, 98, 46, 99, 111, 110, 102, 105, 103, 80, 75, 5, 6, 0, 0, 0, 0, 2, 0, 2, 0, 114, 0, 0, 0, 117, 0, 0, 0, 0, 0,
    ];

    #[test]
    fn zip_deflate_and_roundtrip() {
        let f = zip_read(DEFLATED_ZIP).expect("read");
        assert_eq!(f[0].0, "a.txt");
        assert_eq!(String::from_utf8_lossy(&f[0].1), "hello hello hello hello deflate world\n".repeat(3));
        assert_eq!(entry(&f, "Metadata/b.config"), Some(&b"<x/>"[..]));
        let back = zip_read(&zip_write(&f)).expect("roundtrip");
        assert_eq!(back, f);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn thumbnails_and_slots() {
        let cfg = "<config>\n  <object id=\"4\">\n    <metadata key=\"extruder\" value=\"1\"/>\n    <part id=\"2\">\n      <metadata key=\"extruder\" value=\"2\"/>\n    </part>\n  </object>\n  <plate>\n    <metadata key=\"plater_id\" value=\"1\"/>\n    <model_instance>\n    </model_instance>\n  </plate>\n</config>\n";
        let model = "<resources><basematerials id=\"1\"><base name=\"filament 1\" displaycolor=\"#EDE6D1FF\"/><base name=\"filament 2\" displaycolor=\"#D4A338FF\"/></basematerials></resources>";
        let files = vec![("3D/3dmodel.model".to_string(), model.as_bytes().to_vec()), ("Metadata/model_settings.config".to_string(), cfg.as_bytes().to_vec())];
        assert_eq!(project_slots(&files), (2, vec!["#EDE6D1".to_string(), "#D4A338".to_string()]));
        let t = add_thumbnails(&files).expect("thumbnails added");
        let c = String::from_utf8_lossy(entry(&t, "Metadata/model_settings.config").expect("cfg")).into_owned();
        assert!(c.contains("<metadata key=\"thumbnail_file\" value=\"Metadata/plate_1.png\"/>") && c.contains("pick_1.png"), "{c}");
        assert!(c.find("top_file").expect("top") < c.find("<model_instance>").expect("instance"));
        assert_eq!(entry(&t, "Metadata/plate_no_light_1.png"), Some(PNG_1X1));
        assert!(add_thumbnails(&t).is_none(), "already has thumbnails");
    }

    #[test]
    fn presets_flatten_and_pick() {
        let root = std::env::temp_dir().join(format!("codesculpt-slice-presets-{}", process::id()));
        let v = root.join("VENDOR");
        for d in ["machine", "process", "filament"] {
            std::fs::create_dir_all(v.join(d)).expect("mkdir");
        }
        let w = |p: &str, s: &str| std::fs::write(v.join(p), s).expect("write");
        w("machine/fdm_common.json", r#"{"name":"fdm_common","instantiation":"false","printable_area":["0x0","180x0","180x180","0x180"],"machine_start_gcode":"G28"}"#);
        w("machine/Printer X 0.4 nozzle template start.json", r#"{"name":"Printer X 0.4 nozzle template start","instantiation":"false","machine_start_gcode":";===== machine: X"}"#);
        w("machine/Printer X 0.4 nozzle.json", r#"{"name":"Printer X 0.4 nozzle","inherits":"fdm_common","instantiation":"true","include":["Printer X 0.4 nozzle template start"]}"#);
        w("machine/Printer X 0.6 nozzle.json", r#"{"name":"Printer X 0.6 nozzle","inherits":"fdm_common","instantiation":"true"}"#);
        w("process/fdm_process_0.20.json", r#"{"name":"fdm_process_0.20","instantiation":"false","layer_height":"0.2"}"#);
        w("process/0.20mm Strength @X.json", r#"{"name":"0.20mm Strength @X","inherits":"fdm_process_0.20","instantiation":"true","compatible_printers":["Printer X 0.4 nozzle"]}"#);
        w("process/0.20mm Standard @X.json", r#"{"name":"0.20mm Standard @X","inherits":"fdm_process_0.20","instantiation":"true","compatible_printers":["Printer X 0.4 nozzle"]}"#);
        w("filament/Generic PLA @X.json", r#"{"name":"Generic PLA @X","instantiation":"true","compatible_printers":["Printer X 0.4 nozzle"]}"#);
        w("filament/Fancy PLA Silk @X.json", r#"{"name":"Fancy PLA Silk @X","instantiation":"true","compatible_printers":["Printer X 0.4 nozzle"]}"#);
        let mut ps = Presets::default();
        ps.add_tree(&v, false);
        let m = ps.pick_machine("printer x").expect("machine");
        assert_eq!(m.stem, "Printer X 0.4 nozzle", "0.4 nozzle preferred");
        let flat = ps.flatten(m, 0).expect("flatten");
        assert_eq!(str_of(&flat, "machine_start_gcode"), ";===== machine: X", "include merged over the parent");
        assert!(!flat.contains_key("inherits") && !flat.contains_key("include"));
        assert_eq!(bed_size(&flat), Some((180.0, 180.0)));
        let (p, over) = ps.pick_process("Printer X 0.4 nozzle", 0.2).expect("process");
        assert_eq!((p.stem.as_str(), over), ("0.20mm Standard @X", None));
        assert_eq!(str_of(&ps.flatten(p, 0).expect("flat"), "layer_height"), "0.2");
        let (_, over) = ps.pick_process("Printer X 0.4 nozzle", 0.16).expect("fallback process");
        assert_eq!(over, Some(0.16));
        assert_eq!(ps.pick_filament("Printer X 0.4 nozzle", "PLA").expect("pla").stem, "Generic PLA @X");
        assert!(ps.pick_filament("Printer X 0.4 nozzle", "PETG").is_err());
        assert!(ps.pick_machine("Nope 9000").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prime_tower_stays_on_the_bed() {
        // the A1 process as OrcaSlicer 2.4 ships it: no tower keys, so the defaults apply
        let a1: Obj = serde_json::from_str(r#"{"layer_height":"0.2","prime_tower_width":"35","prime_tower_brim_width":"3","enable_prime_tower":"1"}"#).expect("json");
        let bed = (256.0, 256.0);
        assert_eq!(tower_spot(&a1, bed, 1, 10.0), None, "one filament: no tower");
        assert_eq!(tower_spot(&a1, bed, 2, 10.0), None, "two filaments fit at the preset spot");
        // measured with OrcaSlicer 2.4.2 (all filaments on every layer): 3 -> 37.3 mm square,
        // 4 -> 44.0, 8 -> 62.7, brim included; the tower must end below y = 256
        for (n, side) in [(3usize, 37.3), (4, 44.0), (5, 49.3), (6, 55.2), (8, 62.7)] {
            let (x, y) = tower_spot(&a1, bed, n, 10.0).expect("moved");
            assert_eq!(x, 15.0, "{n}: x stays");
            let top = y - 3.2 + side;
            assert!(top < 255.0 && top > 248.0, "{n} filaments: tower top {top:.1} (y {y})");
        }
        assert_eq!(tower_spot(&a1, bed, 4, 10.0), Some((15.0, 210.5)));
        // finer layers need more tower; a tall model a deeper one
        let fine: Obj = serde_json::from_str(r#"{"layer_height":"0.08"}"#).expect("json");
        assert!(tower_spot(&fine, bed, 4, 10.0).expect("0.08").1 < 210.0);
        assert!(tower_spot(&a1, bed, 2, 200.0).is_some(), "200 mm tall: the minimum tower depth pushes it off the bed");
        // the preset spot is respected when it already fits, and a disabled tower is left alone
        let low: Obj = serde_json::from_str(r#"{"wipe_tower_x":["15"],"wipe_tower_y":["120"]}"#).expect("json");
        assert_eq!(tower_spot(&low, bed, 4, 10.0), None);
        let off: Obj = serde_json::from_str(r#"{"enable_prime_tower":"0"}"#).expect("json");
        assert_eq!(tower_spot(&off, bed, 8, 10.0), None);
        // rectangle towers are prime_tower_width wide: a narrow bed pulls x in too
        let rect: Obj = serde_json::from_str(r#"{"wipe_tower_wall_type":"rectangle","wipe_tower_x":["200"]}"#).expect("json");
        let (x, y) = tower_spot(&rect, (220.0, 256.0), 4, 10.0).expect("moved");
        assert!(x + 35.0 + 3.0 <= 220.0 && y + 28.9 + 3.0 <= 256.0, "{x} {y}");
        assert_eq!(preset_num(&serde_json::from_str(r#"{"g":"150%"}"#).expect("json"), "g"), Some(150.0));
    }

    #[test]
    fn error_line_skips_noise() {
        let log = "Failed to create GLFW window; skipping thumbnail rendering\n[error] Slicing failed: object is empty\nbye\n";
        assert_eq!(error_line(log, Some(1)), "slicer failed (exit 1): [error] Slicing failed: object is empty");
        assert_eq!(error_line("", None), "slicer failed (killed by a signal (crash))");
    }
}
