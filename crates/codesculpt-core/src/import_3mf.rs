//! `.3mf` import (3D Manufacturing Format): slicer projects (Bambu Studio, OrcaSlicer,
//! PrusaSlicer) and plain 3MF downloads, zero external crates.
//!
//! Reads the zip (stored or deflate entries, zip64 sizes), the root model named by `_rels/.rels`
//! (default `3D/3dmodel.model`), `<components>` including production-extension `p:path`
//! references to `3D/Objects/*.model` (Bambu style), component and `<build><item>` 3x4
//! transforms, and the model `unit`. Every build item becomes one named part.
//!
//! Plates: a Bambu Studio / OrcaSlicer project with several plates keeps plates 2+ at the
//! slicer's grid offsets ([`crate::arrange::plate_origin`]: plate `i` at `(col, -row) * 1.2 * bed`,
//! `cols` from `compute_colum_count`; the bed from `printable_area`, else from a CodeSculpt
//! project's `Metadata/codesculpt_layout.config`, else 256 mm). The plates are read from `<plate>`
//! in `Metadata/model_settings.config`;
//! each plate's objects are moved back onto the bed and the plates are laid left to right,
//! [`PLATE_GAP_MM`] apart, with part names prefixed `p1_`, `p2_` ... ([`read_3mf_plates`] with
//! `plate: Some(n)` reads one plate at its bed position instead).
//!
//! Colours, first match wins per triangle:
//! 1. Bambu / OrcaSlicer: the object or part `extruder` in `Metadata/model_settings.config`,
//!    looked up in `filament_colour` of `Metadata/project_settings.config`;
//! 2. the triangle's `pid`/`p1` property, else the object's `pid`/`pindex`: `<basematerials>`
//!    `displaycolor` or materials-extension `<colorgroup>` colours.
//!
//! Skipped: Bambu modifier / negative / support-blocker volumes, `type="support"` objects, MMU
//! painting (`paint_color`), and textures.

use crate::math::Vec3;
use crate::mesh::{Material, PolyMesh};
use crate::units::Unit;
use smallvec::SmallVec;
use std::collections::HashMap;

/// Largest `.3mf` archive accepted (slicer projects embed G-code and thumbnails).
const MAX_3MF_BYTES: usize = 256 * 1024 * 1024;
/// Largest decompressed zip entry.
const MAX_ENTRY_BYTES: usize = 512 * 1024 * 1024;
/// Triangle budget over all imported parts (slicer projects often exceed the STL/GLB budget);
/// `CODESCULPT_3MF_MAX_FACES` overrides it.
const MAX_3MF_FACES: usize = 8_000_000;

fn max_3mf_faces() -> usize {
    std::env::var("CODESCULPT_3MF_MAX_FACES").ok().and_then(|v| v.parse().ok()).filter(|&n| n > 0).unwrap_or(MAX_3MF_FACES)
}
/// Component nesting limit (also stops reference cycles).
const MAX_DEPTH: usize = 16;

// ---------------------------------------------------------------- zip

struct ZipEntry {
    method: u16,
    flags: u16,
    csize: usize,
    usize_: usize,
    offset: usize,
}

struct Zip<'a> {
    bytes: &'a [u8],
    /// lower-case name without a leading '/' -> entry
    entries: HashMap<String, ZipEntry>,
}

fn le16(b: &[u8], at: usize) -> Result<usize, String> {
    b.get(at..at + 2).map(|s| usize::from(u16::from_le_bytes([s[0], s[1]]))).ok_or_else(|| "3MF zip: truncated".to_string())
}

fn le32(b: &[u8], at: usize) -> Result<usize, String> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize).ok_or_else(|| "3MF zip: truncated".to_string())
}

fn le64(b: &[u8], at: usize) -> Result<usize, String> {
    let s = b.get(at..at + 8).ok_or("3MF zip: truncated")?;
    usize::try_from(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])).map_err(|_| "3MF zip: size overflow".to_string())
}

fn zip_key(name: &str) -> String {
    name.trim_start_matches('/').replace('\\', "/").to_ascii_lowercase()
}

impl<'a> Zip<'a> {
    fn open(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.len() < 22 || !bytes.starts_with(b"PK") {
            return Err("not a 3MF file (expected a zip archive)".into());
        }
        let lo = bytes.len().saturating_sub(22 + 65_535);
        let eocd = (lo..=bytes.len() - 22)
            .rev()
            .find(|&i| bytes[i..i + 4] == [0x50, 0x4B, 0x05, 0x06])
            .ok_or("3MF zip: end of central directory not found")?;
        let (mut count, mut cd_off) = (le16(bytes, eocd + 10)?, le32(bytes, eocd + 16)?);
        if (count == 0xFFFF || cd_off == 0xFFFF_FFFF) && eocd >= 20 && bytes[eocd - 20..eocd - 16] == [0x50, 0x4B, 0x06, 0x07] {
            let z64 = le64(bytes, eocd - 20 + 8)?;
            if bytes.get(z64..z64 + 4) != Some(&[0x50, 0x4B, 0x06, 0x06][..]) {
                return Err("3MF zip: bad zip64 directory".into());
            }
            count = le64(bytes, z64 + 32)?;
            cd_off = le64(bytes, z64 + 48)?;
        }
        let mut entries = HashMap::new();
        let mut p = cd_off;
        for _ in 0..count {
            if le32(bytes, p)? != 0x0201_4B50 {
                return Err("3MF zip: bad central directory".into());
            }
            let (flags, method) = (le16(bytes, p + 8)?, le16(bytes, p + 10)?);
            let (mut csize, mut usize_) = (le32(bytes, p + 20)?, le32(bytes, p + 24)?);
            let (nlen, xlen, clen) = (le16(bytes, p + 28)?, le16(bytes, p + 30)?, le16(bytes, p + 32)?);
            let mut offset = le32(bytes, p + 42)?;
            let name = bytes.get(p + 46..p + 46 + nlen).ok_or("3MF zip: truncated name")?;
            // zip64 extra field: the 0xFFFFFFFF fields follow in order usize, csize, offset
            let mut x = p + 46 + nlen;
            let xend = x + xlen;
            while x + 4 <= xend {
                let (id, len) = (le16(bytes, x)?, le16(bytes, x + 2)?);
                if id == 1 {
                    let mut q = x + 4;
                    for v in [&mut usize_, &mut csize, &mut offset] {
                        if *v == 0xFFFF_FFFF && q + 8 <= x + 4 + len {
                            *v = le64(bytes, q)?;
                            q += 8;
                        }
                    }
                }
                x += 4 + len;
            }
            entries.insert(
                zip_key(&String::from_utf8_lossy(name)),
                ZipEntry { method: method as u16, flags: flags as u16, csize, usize_, offset },
            );
            p = xend + clen;
        }
        Ok(Zip { bytes, entries })
    }

    fn has(&self, name: &str) -> bool {
        self.entries.contains_key(&zip_key(name))
    }

    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(e) = self.entries.get(&zip_key(name)) else { return Ok(None) };
        if e.flags & 1 != 0 {
            return Err(format!("3MF zip: '{name}' is encrypted"));
        }
        if le32(self.bytes, e.offset)? != 0x0403_4B50 {
            return Err(format!("3MF zip: bad local header for '{name}'"));
        }
        let start = e.offset + 30 + le16(self.bytes, e.offset + 26)? + le16(self.bytes, e.offset + 28)?;
        let data = self.bytes.get(start..start.saturating_add(e.csize)).ok_or_else(|| format!("3MF zip: '{name}' is truncated"))?;
        match e.method {
            0 => Ok(Some(data.to_vec())),
            8 => crate::image_io::inflate_raw(data, MAX_ENTRY_BYTES.min(e.usize_.max(1).saturating_mul(2))).map(Some).map_err(|err| format!("3MF zip: '{name}': {err}")),
            m => Err(format!("3MF zip: '{name}' uses unsupported compression method {m} (only stored and deflate)")),
        }
    }

    fn read_text(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.read(name)?.map(|b| String::from_utf8_lossy(&b).into_owned()))
    }
}

// ---------------------------------------------------------------- tiny XML tag scanner

struct Tag<'a> {
    /// local name (namespace prefix removed)
    name: &'a str,
    attrs: &'a str,
    close: bool,
    empty: bool,
}

/// Iterate the element tags of `xml` (text, comments, PIs, CDATA and DOCTYPE are skipped).
fn tags(xml: &str) -> impl Iterator<Item = Tag<'_>> {
    let b = xml.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || loop {
        let lt = i + memchr(b'<', &b[i.min(b.len())..])?;
        let rest = &xml[lt..];
        if rest.starts_with("<!--") {
            i = lt + rest.find("-->").map_or(rest.len(), |k| k + 3);
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            i = lt + rest.find("]]>").map_or(rest.len(), |k| k + 3);
            continue;
        }
        let gt = lt + memchr(b'>', &b[lt..])?;
        i = gt + 1;
        if rest.starts_with("<?") || rest.starts_with("<!") {
            continue;
        }
        let mut inner = &xml[lt + 1..gt];
        let close = inner.starts_with('/');
        if close {
            inner = &inner[1..];
        }
        let empty = inner.ends_with('/');
        if empty {
            inner = &inner[..inner.len() - 1];
        }
        let n = inner.find(|c: char| c.is_ascii_whitespace()).unwrap_or(inner.len());
        let qname = &inner[..n];
        let name = qname.rsplit(':').next().unwrap_or(qname);
        return Some(Tag { name, attrs: &inner[n..], close, empty });
    })
}

fn memchr(c: u8, s: &[u8]) -> Option<usize> {
    s.iter().position(|&x| x == c)
}

/// `(local name, value)` pairs of a tag's attribute text (namespace prefixes removed).
fn attr_pairs(attrs: &str) -> impl Iterator<Item = (&str, &str)> {
    let b = attrs.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let ns = i;
        while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        let name = &attrs[ns..i];
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if b.get(i) != Some(&b'=') {
            return None;
        }
        i += 1;
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let q = *b.get(i).filter(|&&q| q == b'"' || q == b'\'')?;
        let vs = i + 1;
        let ve = vs + memchr(q, &b[vs..])?;
        i = ve + 1;
        let local = name.as_bytes().iter().rposition(|&c| c == b':').map_or(name, |k| &name[k + 1..]);
        Some((local, &attrs[vs..ve]))
    })
}

/// Value of attribute `key` (matched on its local name) in a tag's attribute text.
fn attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    attr_pairs(attrs).find(|(k, _)| *k == key).map(|(_, v)| v)
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

fn num<T: std::str::FromStr>(attrs: &str, key: &str) -> Option<T> {
    attr(attrs, key).and_then(|v| v.trim().parse().ok())
}

/// `#RRGGBB` or `#RRGGBBAA` -> sRGB + alpha in 0..1.
fn parse_hex_colour(s: &str) -> Option<[f32; 4]> {
    let h = s.trim().strip_prefix('#')?;
    if !(h.len() == 6 || h.len() == 8) || !h.is_ascii() {
        return None;
    }
    let ch = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| f32::from(v) / 255.0);
    Some([ch(0)?, ch(2)?, ch(4)?, if h.len() == 8 { ch(6)? } else { 1.0 }])
}

// ---------------------------------------------------------------- 3MF model

/// Affine 3MF transform `m00 m01 m02 m10 m11 m12 m20 m21 m22 m30 m31 m32` (row vectors:
/// `p' = p * M`, so `x' = x*m00 + y*m10 + z*m20 + m30`).
#[derive(Clone, Copy)]
struct Xf([f64; 12]);

const IDENTITY: Xf = Xf([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);

impl Xf {
    fn parse(s: Option<&str>) -> Result<Xf, String> {
        let Some(s) = s else { return Ok(IDENTITY) };
        let v: Vec<f64> = s.split_ascii_whitespace().map(str::parse).collect::<Result<_, _>>().map_err(|_| format!("3MF: bad transform '{s}'"))?;
        if v.len() != 12 || v.iter().any(|x| !x.is_finite()) {
            return Err(format!("3MF: transform needs 12 finite numbers, got '{s}'"));
        }
        let mut m = [0.0; 12];
        m.copy_from_slice(&v);
        Ok(Xf(m))
    }
    fn apply(&self, p: [f64; 3]) -> Vec3 {
        let m = &self.0;
        Vec3::new(
            p[0] * m[0] + p[1] * m[3] + p[2] * m[6] + m[9],
            p[0] * m[1] + p[1] * m[4] + p[2] * m[7] + m[10],
            p[0] * m[2] + p[1] * m[5] + p[2] * m[8] + m[11],
        )
    }
    /// `self` applied first, then `outer`.
    fn then(&self, outer: &Xf) -> Xf {
        let (a, b) = (&self.0, &outer.0);
        let mut m = [0.0; 12];
        for r in 0..4 {
            for c in 0..3 {
                m[r * 3 + c] = a[r * 3] * b[c] + a[r * 3 + 1] * b[3 + c] + a[r * 3 + 2] * b[6 + c] + if r == 3 { b[9 + c] } else { 0.0 };
            }
        }
        Xf(m)
    }
    fn det(&self) -> f64 {
        let m = &self.0;
        m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6]) + m[2] * (m[3] * m[7] - m[4] * m[6])
    }
}

struct Component {
    path: Option<String>,
    objectid: u32,
    xf: Xf,
}

#[derive(Default)]
struct Object {
    name: Option<String>,
    support: bool,
    prop: Option<(u32, u32)>,
    verts: Vec<[f64; 3]>,
    tris: Vec<[u32; 3]>,
    /// per-triangle `(pid, p1)`, only when some triangle has one
    tri_props: Vec<Option<(u32, u32)>>,
    components: Vec<Component>,
}

/// `(name, sRGB + alpha)` per property index.
type PropGroup = Vec<(String, [f32; 4])>;

#[derive(Default)]
struct ModelFile {
    unit: Option<Unit>,
    objects: HashMap<u32, Object>,
    /// property group id -> (name, colour) per index (`basematerials` and `colorgroup`)
    props: HashMap<u32, PropGroup>,
    build: Vec<(u32, Xf)>,
}

fn parse_model(xml: &str) -> Result<ModelFile, String> {
    let mut mf = ModelFile::default();
    let mut cur: Option<(u32, Object)> = None;
    let mut group: Option<(u32, PropGroup)> = None;
    let mut in_build = false;
    for t in tags(xml) {
        match (t.name, t.close) {
            ("model", false) => mf.unit = attr(t.attrs, "unit").and_then(|u| Unit::parse(u).ok()),
            ("object", false) => {
                let id = num(t.attrs, "id").ok_or("3MF: object without id")?;
                let pid = num(t.attrs, "pid");
                let obj = Object {
                    name: attr(t.attrs, "name").map(unescape).filter(|n| !n.trim().is_empty()),
                    support: matches!(attr(t.attrs, "type"), Some("support" | "solidsupport")),
                    prop: pid.map(|p| (p, num(t.attrs, "pindex").unwrap_or(0))),
                    ..Object::default()
                };
                if t.empty {
                    mf.objects.insert(id, obj);
                } else {
                    cur = Some((id, obj));
                }
            }
            ("object", true) => {
                if let Some((id, obj)) = cur.take() {
                    mf.objects.insert(id, obj);
                }
            }
            ("vertex", false) => {
                if let Some((_, o)) = cur.as_mut() {
                    let mut p = [f64::NAN; 3];
                    for (k, v) in attr_pairs(t.attrs) {
                        let slot = match k {
                            "x" => &mut p[0],
                            "y" => &mut p[1],
                            "z" => &mut p[2],
                            _ => continue,
                        };
                        *slot = v.trim().parse().unwrap_or(f64::NAN);
                    }
                    if !p.iter().all(|c| c.is_finite()) {
                        return Err("3MF: bad vertex".into());
                    }
                    o.verts.push(p);
                }
            }
            ("triangle", false) => {
                if let Some((_, o)) = cur.as_mut() {
                    let (mut v, mut pid, mut p1) = ([u32::MAX; 3], None, None);
                    for (k, val) in attr_pairs(t.attrs) {
                        let n = val.trim().parse::<u32>().ok();
                        match k {
                            "v1" => v[0] = n.unwrap_or(u32::MAX),
                            "v2" => v[1] = n.unwrap_or(u32::MAX),
                            "v3" => v[2] = n.unwrap_or(u32::MAX),
                            "pid" => pid = n,
                            "p1" => p1 = n,
                            _ => {}
                        }
                    }
                    if v.contains(&u32::MAX) {
                        return Err("3MF: bad triangle".into());
                    }
                    o.tris.push(v);
                    let prop = if pid.is_some() || p1.is_some() {
                        pid.or(o.prop.map(|p| p.0)).map(|pid| (pid, p1.or(o.prop.map(|p| p.1)).unwrap_or(0)))
                    } else {
                        None
                    };
                    if prop.is_some() && o.tri_props.len() < o.tris.len() {
                        o.tri_props.resize(o.tris.len() - 1, None);
                        o.tri_props.push(prop);
                    } else if !o.tri_props.is_empty() {
                        o.tri_props.push(prop);
                    }
                }
            }
            ("component", false) => {
                if let Some((_, o)) = cur.as_mut() {
                    o.components.push(Component {
                        path: attr(t.attrs, "path").map(str::to_string),
                        objectid: num(t.attrs, "objectid").ok_or("3MF: component without objectid")?,
                        xf: Xf::parse(attr(t.attrs, "transform"))?,
                    });
                }
            }
            ("basematerials" | "colorgroup", false) => group = Some((num(t.attrs, "id").ok_or("3MF: property group without id")?, Vec::new())),
            ("basematerials" | "colorgroup", true) => {
                if let Some((id, g)) = group.take() {
                    mf.props.insert(id, g);
                }
            }
            ("base", false) => {
                if let Some((_, g)) = group.as_mut() {
                    let c = attr(t.attrs, "displaycolor").and_then(parse_hex_colour).unwrap_or([0.78, 0.80, 0.84, 1.0]);
                    g.push((attr(t.attrs, "name").map_or_else(|| format!("material {}", g.len()), unescape), c));
                }
            }
            ("color", false) => {
                if let Some((_, g)) = group.as_mut() {
                    let c = attr(t.attrs, "color").and_then(parse_hex_colour).unwrap_or([0.78, 0.80, 0.84, 1.0]);
                    g.push((format!("color {}", g.len()), c));
                }
            }
            ("build", false) => in_build = !t.empty,
            ("build", true) => in_build = false,
            ("item", false) if in_build => {
                mf.build.push((num(t.attrs, "objectid").ok_or("3MF: build item without objectid")?, Xf::parse(attr(t.attrs, "transform"))?));
            }
            _ => {}
        }
    }
    Ok(mf)
}

/// Bambu / OrcaSlicer `Metadata/model_settings.config`.
#[derive(Default)]
struct BambuConfig {
    /// root object id -> (name, extruder)
    objects: HashMap<u32, (Option<String>, Option<u32>)>,
    /// (root object id, part id = component objectid) -> (extruder, is a printable normal part)
    parts: HashMap<(u32, u32), (Option<u32>, bool)>,
    /// `<plate>` blocks: (plater_id, [(object id, instance id)]) in file order
    plates: Vec<(usize, Vec<(u32, u32)>)>,
}

fn parse_bambu_config(xml: &str) -> BambuConfig {
    let mut cfg = BambuConfig::default();
    let (mut obj, mut part): (Option<u32>, Option<u32>) = (None, None);
    // inside <plate>: its id and items, and the <model_instance> being read (object id, instance id)
    let mut plate: Option<(usize, Vec<(u32, u32)>)> = None;
    let mut inst: Option<(Option<u32>, u32)> = None;
    for t in tags(xml) {
        if let Some((id, items)) = plate.as_mut() {
            match (t.name, t.close) {
                ("plate", true) => cfg.plates.extend(plate.take()),
                ("model_instance", false) if !t.empty => inst = Some((None, 0)),
                ("model_instance", true) => {
                    if let Some((Some(o), i)) = inst.take() {
                        items.push((o, i));
                    }
                }
                ("metadata", false) => {
                    let (Some(key), Some(val)) = (attr(t.attrs, "key"), attr(t.attrs, "value")) else { continue };
                    match (key, inst.as_mut()) {
                        ("plater_id", None) => *id = val.trim().parse().unwrap_or(*id),
                        ("object_id", Some(i)) => i.0 = val.trim().parse().ok(),
                        ("instance_id", Some(i)) => i.1 = val.trim().parse().unwrap_or(0),
                        _ => {}
                    }
                }
                _ => {}
            }
            continue;
        }
        match (t.name, t.close) {
            ("plate", false) if !t.empty => plate = Some((cfg.plates.len() + 1, Vec::new())),
            ("object", false) => {
                obj = num(t.attrs, "id");
                part = None;
                if let Some(o) = obj {
                    cfg.objects.entry(o).or_default();
                }
            }
            ("object", true) => obj = None,
            ("part", false) => {
                part = num(t.attrs, "id");
                if let (Some(o), Some(p)) = (obj, part) {
                    let normal = attr(t.attrs, "subtype").is_none_or(|s| s == "normal_part");
                    cfg.parts.insert((o, p), (None, normal));
                }
                if t.empty {
                    part = None;
                }
            }
            ("part", true) => part = None,
            ("metadata", false) => {
                let (Some(o), Some(key), Some(val)) = (obj, attr(t.attrs, "key"), attr(t.attrs, "value")) else { continue };
                match (key, part) {
                    ("name", None) => cfg.objects.entry(o).or_default().0 = Some(unescape(val)).filter(|n| !n.trim().is_empty()),
                    ("extruder", None) => cfg.objects.entry(o).or_default().1 = val.trim().parse().ok().filter(|&e| e > 0),
                    ("extruder", Some(p)) => cfg.parts.entry((o, p)).or_insert((None, true)).0 = val.trim().parse().ok().filter(|&e| e > 0),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    cfg
}

/// Strip a source-mesh extension slicers keep in object names (`saraswati.stl` -> `saraswati`).
fn clean_name(name: &str) -> String {
    let n = name.trim();
    for ext in [".stl", ".obj", ".3mf", ".step", ".stp", ".glb", ".gltf", ".amf", ".ply"] {
        if n.len() > ext.len() && n.to_ascii_lowercase().ends_with(ext) {
            return n[..n.len() - ext.len()].to_string();
        }
    }
    n.to_string()
}

struct Importer<'a> {
    zip: Zip<'a>,
    root: String,
    files: HashMap<String, ModelFile>,
    filament: Vec<[f32; 4]>,
    scale: f64,
    faces: usize,
}

/// Per-part output: mesh plus colour -> material slot.
struct PartOut {
    mesh: PolyMesh,
    slots: HashMap<[u32; 4], u16>,
}

impl PartOut {
    fn slot(&mut self, name: &str, c: Option<[f32; 4]>) -> u16 {
        let (name, c) = match c {
            Some(c) => (name, c),
            None => ("default", Material::default().color),
        };
        let key = c.map(f32::to_bits);
        if let Some(&s) = self.slots.get(&key) {
            return s;
        }
        let s = self.mesh.materials.len() as u16;
        self.mesh.materials.push(Material { name: name.to_string(), color: c, ..Material::default() });
        self.slots.insert(key, s);
        s
    }
}

impl Importer<'_> {
    fn load_file(&mut self, path: &str) -> Result<(), String> {
        let key = zip_key(path);
        if self.files.contains_key(&key) {
            return Ok(());
        }
        let xml = self.zip.read_text(path)?.ok_or_else(|| format!("3MF: missing model part '{path}'"))?;
        let mf = parse_model(&xml)?;
        self.files.insert(key, mf);
        Ok(())
    }

    /// Append object `id` of model `file` (and its components) to `out`; `xf` maps the object's
    /// coordinates to the build (model unit), `self.scale` then converts to the target unit.
    #[expect(clippy::too_many_arguments, reason = "recursive walk carries the Bambu part context")]
    fn emit(&mut self, out: &mut PartOut, file: &str, id: u32, xf: &Xf, extruder: Option<u32>, root_id: u32, depth: usize, cfg: &BambuConfig) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err("3MF: components nested too deep (or a reference cycle)".into());
        }
        self.load_file(file)?;
        let fkey = zip_key(file);
        let obj = self.files[&fkey].objects.get(&id).ok_or_else(|| format!("3MF: object {id} not found in '{file}'"))?;
        if obj.support {
            return Ok(());
        }
        let comps: Vec<(Option<String>, u32, Xf)> = obj.components.iter().map(|c| (c.path.clone(), c.objectid, c.xf)).collect();
        let ntris = obj.tris.len();
        if ntris > 0 {
            let max = max_3mf_faces();
            if self.faces + ntris > max {
                return Err(format!(
                    "3MF exceeds max face budget ({max} triangles); set CODESCULPT_3MF_MAX_FACES higher to load it anyway"
                ));
            }
            self.faces += ntris;
            let mf = &self.files[&fkey];
            let obj = &mf.objects[&id];
            let filament = extruder.and_then(|e| self.filament.get(e as usize - 1).map(|c| (format!("filament {e}"), *c)));
            let lookup = |p: Option<(u32, u32)>| p.and_then(|(pid, idx)| mf.props.get(&pid)?.get(idx as usize));
            let obj_colour = lookup(obj.prop);
            let base = out.mesh.verts.len();
            let s = self.scale;
            for v in &obj.verts {
                out.mesh.add_vert(xf.apply(*v) * s);
            }
            let flip = xf.det() < 0.0;
            let nv = obj.verts.len() as u32;
            for (ti, t) in obj.tris.iter().enumerate() {
                if t.iter().any(|&v| v >= nv) {
                    return Err(format!("3MF: triangle index out of range in object {id}"));
                }
                if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                    continue;
                }
                let tri = if flip { [t[0], t[2], t[1]] } else { *t };
                let colour = filament.as_ref().or_else(|| lookup(obj.tri_props.get(ti).copied().flatten())).or(obj_colour);
                let fi = out.mesh.add_face(SmallVec::from_slice(&tri.map(|v| base + v as usize)), 0, Some("imported"));
                if colour.is_some() || !out.slots.is_empty() {
                    if out.slots.is_empty() && fi > 0 {
                        out.slot("", None); // earlier uncoloured faces keep slot 0 = default
                    }
                    out.mesh.faces[fi].mat_id = match colour {
                        Some((name, c)) => out.slot(name, Some(*c)),
                        None => out.slot("", None),
                    };
                }
            }
        }
        for (path, cid, cxf) in comps {
            let child_file = path.unwrap_or_else(|| file.to_string());
            let (mut ext, mut skip) = (extruder, false);
            if depth == 0 {
                // Bambu: part id = component objectid; modifiers / negative volumes are not geometry
                if let Some(&(e, normal)) = cfg.parts.get(&(root_id, cid)) {
                    ext = e.or(extruder);
                    skip = !normal;
                }
            }
            if !skip {
                self.emit(out, &child_file, cid, &cxf.then(xf), ext, root_id, depth + 1, cfg)?;
            }
        }
        Ok(())
    }
}

/// Gap between plates when a multi-plate project is read whole: plate `n` starts at
/// `x = (n - 1) * (bed width + PLATE_GAP_MM)` (millimetres in Bambu/Orca projects).
pub const PLATE_GAP_MM: f64 = 20.0;

/// A `.3mf` read by [`read_3mf_plates`].
#[derive(Debug)]
pub struct Read3mf {
    /// one named part per build item, in the requested unit
    pub parts: Vec<(String, PolyMesh)>,
    /// slicer plates in the project (1 for a plain 3MF or a one-plate project)
    pub plates: usize,
    /// x distance from one plate to the next when every plate was read (requested unit)
    pub plate_step: f64,
}

/// Slicer plate layout of a Bambu Studio / OrcaSlicer project.
struct PlateGrid {
    count: usize,
    cols: usize,
    /// printable width, depth and the bed's min corner (model units)
    bed: (f64, f64, f64, f64),
    /// (object id, instance index) -> plate (1-based)
    of: HashMap<(u32, u32), usize>,
}

impl PlateGrid {
    /// `layout`: a CodeSculpt project's recorded bed, used when no printer settings say it.
    fn new(cfg: &BambuConfig, settings: Option<&serde_json::Value>, layout: Option<&crate::arrange::Layout>) -> PlateGrid {
        let count = cfg.plates.iter().map(|(id, _)| *id).max().unwrap_or(0).max(cfg.plates.len()).max(1);
        let cols = crate::arrange::plate_cols(count);
        let pts: Vec<(f64, f64)> = settings
            .and_then(|v| v.get("printable_area")?.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|p| {
                let (x, y) = p.as_str()?.split_once('x')?;
                Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
            })
            .collect();
        let bed = if pts.len() >= 3 {
            let (x0, y0) = pts.iter().fold((f64::MAX, f64::MAX), |a, p| (a.0.min(p.0), a.1.min(p.1)));
            let (x1, y1) = pts.iter().fold((f64::MIN, f64::MIN), |a, p| (a.0.max(p.0), a.1.max(p.1)));
            (x1 - x0, y1 - y0, x0, y0)
        } else if let Some(l) = layout {
            (l.bed.0, l.bed.1, 0.0, 0.0)
        } else {
            (256.0, 256.0, 0.0, 0.0)
        };
        let of = cfg.plates.iter().flat_map(|(id, items)| items.iter().map(move |&k| (k, *id))).collect();
        PlateGrid { count, cols, bed, of }
    }
    /// Where plate `n` (1-based) sits in the slicer's coordinates (`compute_shape_position`).
    fn origin(&self, n: usize) -> (f64, f64) {
        crate::arrange::plate_origin(n, self.count, (self.bed.0, self.bed.1))
    }
    /// The plate of a build item: from the project's plate list, else from where it stands.
    fn plate_of(&self, oid: u32, instance: u32, xf: &Xf) -> usize {
        if let Some(&p) = self.of.get(&(oid, instance)) {
            return p;
        }
        let (x, y) = (xf.0[9] - self.bed.2, xf.0[10] - self.bed.3);
        let col = (x / (self.bed.0 * 1.2)).floor().clamp(0.0, (self.cols - 1) as f64) as usize;
        let row = ((self.bed.1 - y) / (self.bed.1 * 1.2)).floor().max(0.0) as usize;
        (row * self.cols + col + 1).clamp(1, self.count)
    }
}

/// Slicer plates in a `.3mf` (1 for a plain 3MF): reads only `Metadata/model_settings.config`.
pub fn count_3mf_plates(bytes: &[u8]) -> Result<usize, String> {
    let zip = Zip::open(bytes)?;
    let cfg = zip.read_text("Metadata/model_settings.config")?.map(|x| parse_bambu_config(&x)).unwrap_or_default();
    Ok(PlateGrid::new(&cfg, None, None).count)
}

/// One line for `inspect`, `view` and `load()` about a project read whole: how the plates were
/// laid out and how to read one.
pub fn plates_note(file: &str, plates: usize, step: f64, unit: Unit) -> String {
    let step = format!("{step:.4}");
    let step = step.trim_end_matches('0').trim_end_matches('.');
    format!("{file}: {plates} plates, laid left to right {step} {} apart (parts p1_, p2_ ...); load(\"{file}\", plate=N) reads one plate", unit.symbol())
}

/// Read a `.3mf` as named parts (one per build item) with positions in `unit`. A project with
/// several slicer plates comes back as described in the module docs.
pub fn read_3mf_parts(bytes: &[u8], unit: Unit) -> Result<Vec<(String, PolyMesh)>, String> {
    Ok(read_3mf_plates(bytes, unit, None)?.parts)
}

/// Read a `.3mf` as named parts. `plate: None` reads every plate (one-plate projects keep their
/// coordinates; with several plates each plate is moved back onto the bed and the plates are laid
/// left to right, names prefixed `pN_`); `plate: Some(n)` reads plate `n` (1-based) only, at its
/// position on the bed.
pub fn read_3mf_plates(bytes: &[u8], unit: Unit, plate: Option<usize>) -> Result<Read3mf, String> {
    if bytes.len() > MAX_3MF_BYTES {
        return Err(format!("3MF exceeds max size ({MAX_3MF_BYTES} bytes)"));
    }
    let zip = Zip::open(bytes)?;
    let rels = zip.read_text("_rels/.rels")?.unwrap_or_default();
    let root = tags(&rels)
        .filter(|t| t.name == "Relationship" && attr(t.attrs, "Type").is_some_and(|ty| ty.ends_with("/3dmodel")))
        .find_map(|t| attr(t.attrs, "Target").map(str::to_string))
        .filter(|p| zip.has(p))
        .unwrap_or_else(|| "3D/3dmodel.model".to_string());
    if !zip.has(&root) {
        return Err("3MF: no 3D/3dmodel.model in the archive".into());
    }
    let cfg = zip.read_text("Metadata/model_settings.config")?.map(|x| parse_bambu_config(&x)).unwrap_or_default();
    let settings = zip.read("Metadata/project_settings.config")?.and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let filament = settings
        .as_ref()
        .and_then(|v| v.get("filament_colour")?.as_array().map(|a| a.iter().filter_map(|c| c.as_str().and_then(parse_hex_colour)).collect()))
        .unwrap_or_default();
    let layout = zip.read_text(crate::arrange::LAYOUT_CONFIG)?.and_then(|t| crate::arrange::Layout::from_config(&t));
    let grid = PlateGrid::new(&cfg, settings.as_ref(), layout.as_ref());
    if let Some(n) = plate.filter(|&n| n == 0 || n > grid.count) {
        let has = if grid.count == 1 { "1 plate".to_string() } else { format!("{} plates", grid.count) };
        return Err(format!("3MF has {has}; plate={n} does not exist (plates count from 1)"));
    }
    let mut imp = Importer { zip, root: root.clone(), files: HashMap::new(), filament, scale: 1.0, faces: 0 };
    imp.load_file(&root)?;
    let src_unit = imp.files[&zip_key(&root)].unit.unwrap_or(Unit::Millimeter);
    imp.scale = src_unit.meters_per_unit() / unit.meters_per_unit();
    let build = std::mem::take(&mut imp.files.get_mut(&zip_key(&root)).expect("root loaded").build);
    let step = grid.bed.0 + PLATE_GAP_MM * Unit::Millimeter.meters_per_unit() / src_unit.meters_per_unit();
    let mut parts: Vec<(String, PolyMesh)> = Vec::new();
    let mut used: HashMap<String, usize> = HashMap::new();
    let mut instances: HashMap<u32, u32> = HashMap::new();
    for (oid, mut xf) in build {
        let instance = instances.entry(oid).or_insert(0);
        let on = grid.plate_of(oid, *instance, &xf);
        *instance += 1;
        if grid.count > 1 {
            if plate.is_some_and(|n| n != on) {
                continue;
            }
            // back onto the bed, then (whole project) to this plate's slot in the row
            let (ox, oy) = grid.origin(on);
            let slot = if plate.is_some() { 0.0 } else { (on - 1) as f64 * step };
            xf.0[9] += slot - ox;
            xf.0[10] -= oy;
        }
        let mut out = PartOut { mesh: PolyMesh::new(), slots: HashMap::new() };
        let (cfg_name, ext) = cfg.objects.get(&oid).cloned().unwrap_or_default();
        let root_path = imp.root.clone();
        imp.emit(&mut out, &root_path, oid, &xf, ext, oid, 0, &cfg)?;
        if out.mesh.faces.is_empty() {
            continue;
        }
        let obj_name = imp.files[&zip_key(&root_path)].objects.get(&oid).and_then(|o| o.name.clone());
        let mut base = cfg_name.or(obj_name).map(|n| clean_name(&n)).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("object_{oid}"));
        if grid.count > 1 && plate.is_none() {
            base = format!("p{on}_{base}");
        }
        let k = used.entry(base.clone()).or_insert(0);
        *k += 1;
        let name = if *k == 1 { base } else { format!("{base}_{k}") };
        let mut mesh = out.mesh;
        crate::import::ensure_outward_winding_if_closed(&mut mesh);
        parts.push((name, mesh));
    }
    if parts.is_empty() {
        if let Some(n) = plate.filter(|_| grid.count > 1) {
            return Err(format!("3MF plate {n} (of {}) has no objects", grid.count));
        }
        let gcode = imp.zip.entries.keys().any(|k| k.ends_with(".gcode"));
        return Err(if gcode {
            "3MF has no meshes in its build: a sliced .gcode.3mf holds only G-code (open the project .3mf instead)".into()
        } else {
            "3MF has no mesh objects in its build".into()
        });
    }
    Ok(Read3mf { parts, plates: grid.count, plate_step: step * imp.scale })
}

/// Read a `.3mf` as one mesh (every build item, colours kept as materials) in `unit`.
pub fn read_3mf_mesh(bytes: &[u8], unit: Unit) -> Result<PolyMesh, String> {
    let mut parts = read_3mf_parts(bytes, unit)?.into_iter();
    let (_, mut mesh) = parts.next().ok_or("3MF has no mesh objects")?;
    for (_, m) in parts {
        mesh.append_mesh(&m);
    }
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bambu::zip_store;
    use crate::primitives::make_box;
    use crate::scene::Scene;

    const CORE: &str = r##"xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06""##;

    /// Unit cube (0..1) as 3MF `<mesh>` XML, outward winding.
    fn cube_mesh(extra_tri_attr: &str) -> String {
        let mut s = String::from("<mesh><vertices>");
        for i in 0..8 {
            s.push_str(&format!(r##"<vertex x="{}" y="{}" z="{}"/>"##, i & 1, (i >> 1) & 1, (i >> 2) & 1));
        }
        s.push_str("</vertices><triangles>");
        let tris = [[0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]];
        for (i, t) in tris.iter().enumerate() {
            let a = if i == 0 { extra_tri_attr } else { "" };
            s.push_str(&format!(r##"<triangle v1="{}" v2="{}" v3="{}"{a}/>"##, t[0], t[1], t[2]));
        }
        s.push_str("</triangles></mesh>");
        s
    }

    /// Raw deflate made of one stored block (exercises the method-8 path).
    fn deflate_stored(data: &[u8]) -> Vec<u8> {
        let n = data.len() as u16;
        let mut out = vec![1u8];
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&(!n).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    /// `zip_store`, then rewrite entry `name` as a deflate entry.
    fn zip_with_deflated(files: &[(&str, &[u8])], name: &str) -> Vec<u8> {
        let deflated: Vec<(String, Vec<u8>, bool)> = files
            .iter()
            .map(|(n, d)| if *n == name { (n.to_string(), deflate_stored(d), true) } else { (n.to_string(), d.to_vec(), false) })
            .collect();
        let refs: Vec<(&str, &[u8])> = deflated.iter().map(|(n, d, _)| (n.as_str(), d.as_slice())).collect();
        let mut zip = zip_store(&refs);
        // patch method (8) and uncompressed size in the local and central headers
        let real = files.iter().find(|(n, _)| *n == name).unwrap().1.len() as u32;
        let mut i = 0;
        while i + 46 < zip.len() {
            let sig = u32::from_le_bytes([zip[i], zip[i + 1], zip[i + 2], zip[i + 3]]);
            let (meth, usz, nlen, noff) = match sig {
                0x0403_4B50 => (8, 22, 26, 30),
                0x0201_4B50 => (10, 24, 28, 46),
                _ => {
                    i += 1;
                    continue;
                }
            };
            let nl = usize::from(u16::from_le_bytes([zip[i + nlen], zip[i + nlen + 1]]));
            if &zip[i + noff..i + noff + nl] == name.as_bytes() {
                zip[i + meth..i + meth + 2].copy_from_slice(&8u16.to_le_bytes());
                zip[i + usz..i + usz + 4].copy_from_slice(&real.to_le_bytes());
            }
            i += noff + nl;
        }
        zip
    }

    fn colour(m: &PolyMesh) -> Vec<String> {
        m.materials.iter().map(|x| format!("{}:{:.3},{:.3},{:.3}", x.name, x.color[0], x.color[1], x.color[2])).collect()
    }

    #[test]
    fn components_paths_transforms_units_and_colours() {
        // root: object 10 = two components from an external file (one translated, one mirrored);
        // object 11 = a mesh coloured by its object pid; unit centimetre
        let objects = format!(
            r##"<?xml version="1.0"?><model unit="millimeter" {CORE}><resources><basematerials id="1"><base name="red" displaycolor="#FF0000"/><base name="blue" displaycolor="#0000FFFF"/></basematerials><object id="1" type="model">{}</object><object id="2" type="model" pid="1" pindex="0">{}</object></resources><build/></model>"##,
            cube_mesh(r##" pid="1" p1="1""##),
            cube_mesh("")
        );
        let root = format!(
            r##"<?xml version="1.0"?><model unit="centimeter" {CORE}><resources><colorgroup id="5"><color color="#00FF00"/></colorgroup><object id="10" name="pair &amp; co" type="model"><components><component p:path="/3D/Objects/a.model" objectid="1" transform="1 0 0 0 1 0 0 0 1 2 0 0"/><component p:path="/3D/Objects/a.model" objectid="2" transform="-1 0 0 0 1 0 0 0 1 0 0 0"/></components></object><object id="11" type="model" pid="5" pindex="0">{}</object><object id="12" type="support">{}</object></resources><build><item objectid="10" transform="2 0 0 0 2 0 0 0 2 0 0 1"/><item objectid="11"/><item objectid="11" transform="1 0 0 0 1 0 0 0 1 5 5 5"/><item objectid="12"/></build></model>"##,
            cube_mesh(""),
            cube_mesh("")
        );
        let rels = r##"<Relationships><Relationship Target="/3D/3dmodel.model" Id="r" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"##;
        let zip = zip_with_deflated(&[("_rels/.rels", rels.as_bytes()), ("3D/3dmodel.model", root.as_bytes()), ("3D/Objects/a.model", objects.as_bytes())], "3D/Objects/a.model");
        let parts = read_3mf_parts(&zip, Unit::Millimeter).unwrap();
        let names: Vec<&str> = parts.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(names, ["pair & co", "object_11", "object_11_2"]); // support object skipped
        let pair = &parts[0].1;
        // 2 cubes of 1 cm, scaled x2 -> 2 cm = 20 mm edge: 2 * 8000 mm^3, the mirrored one wound outward
        assert!((pair.signed_volume() - 16_000.0).abs() < 1e-6, "{}", pair.signed_volume());
        let bb = pair.aabb();
        assert!((bb.min.x + 20.0).abs() < 1e-9 && (bb.max.x - 60.0).abs() < 1e-9 && (bb.min.z - 10.0).abs() < 1e-9, "{bb:?}");
        // mesh 1: triangle 0 blue (triangle pid), the rest uncoloured -> default; mesh 2 red (object pid)
        assert_eq!(colour(pair), ["blue:0.000,0.000,1.000", "default:0.780,0.800,0.840", "red:1.000,0.000,0.000"]);
        assert_eq!(pair.faces.iter().filter(|f| f.mat_id == 0).count(), 1);
        assert_eq!(pair.faces.iter().filter(|f| f.mat_id == 2).count(), 12);
        assert_eq!(colour(&parts[1].1), ["color 0:0.000,1.000,0.000"]);
        let b2 = parts[2].1.aabb();
        assert!((b2.min.x - 50.0).abs() < 1e-9 && (b2.max.z - 60.0).abs() < 1e-9, "{b2:?}");
        // one mesh in metres
        let one = read_3mf_mesh(&zip, Unit::Meter).unwrap();
        assert!((one.signed_volume() - (16_000.0 + 2.0 * 1000.0) * 1e-9).abs() < 1e-15);
    }

    #[test]
    fn bambu_extruder_and_filament_colours_win_and_modifiers_are_skipped() {
        let sub = format!(r##"<model unit="millimeter" {CORE}><resources><object id="1" type="model">{}</object><object id="2" type="model">{}</object></resources><build/></model>"##, cube_mesh(""), cube_mesh(""));
        let root = format!(
            r##"<model unit="millimeter" {CORE}><resources><basematerials id="1"><base name="x" displaycolor="#123456"/></basematerials><object id="3" type="model" pid="1" pindex="0"><components><component p:path="/3D/Objects/object_1.model" objectid="1"/><component p:path="/3D/Objects/object_1.model" objectid="2" transform="1 0 0 0 1 0 0 0 1 3 0 0"/></components></object></resources><build><item objectid="3"/></build></model>"##
        );
        let cfg = r##"<config><object id="3"><metadata key="name" value="lamp.stl"/><metadata key="extruder" value="2"/><part id="1" subtype="normal_part"><metadata key="name" value="a"/></part><part id="2" subtype="modifier_part"><metadata key="extruder" value="1"/></part></object></config>"##;
        let settings = r##"{"filament_colour": ["#FFFFFF", "#D4A437"]}"##;
        let zip = zip_store(&[("3D/3dmodel.model", root.as_bytes()), ("3D/Objects/object_1.model", sub.as_bytes()), ("Metadata/model_settings.config", cfg.as_bytes()), ("Metadata/project_settings.config", settings.as_bytes())]);
        let parts = read_3mf_parts(&zip, Unit::Millimeter).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].0, "lamp");
        assert_eq!(parts[0].1.faces.len(), 12, "modifier volume dropped");
        assert_eq!(parts[0].1.materials[0].name, "filament 2");
        assert_eq!(colour(&parts[0].1), ["filament 2:0.831,0.643,0.216"]);
    }

    /// A Bambu-style project: 5 plates on a 256 mm bed (3 columns, plate stride 307.2 mm), cubes
    /// (0..1 mm, scaled x10) on plates 1, 2, 2, 5 and one item missing from the plate list.
    fn five_plate_project() -> Vec<u8> {
        let cube = cube_mesh("");
        let objects: String = (1..=5).map(|i| format!(r##"<object id="{i}" type="model">{cube}</object>"##)).collect();
        // plate 2 = col 1 row 0 -> (307.2, 0); plate 5 = col 1 row 1 -> (307.2, -307.2);
        // object 5 is not listed but stands on plate 4 = col 0 row 1 -> (0, -307.2)
        let items = [(1, 100.0, 100.0), (2, 407.2, 50.0), (3, 437.2, 150.0), (4, 507.2, -207.2), (5, 30.0, -287.2)];
        let build: String = items.iter().map(|(id, x, y)| format!(r##"<item objectid="{id}" transform="10 0 0 0 10 0 0 0 10 {x} {y} 0"/>"##)).collect();
        let root = format!(r##"<model unit="millimeter" {CORE}><resources>{objects}</resources><build>{build}</build></model>"##);
        let plate = |id: usize, objs: &[u32]| {
            let inst: String = objs.iter().map(|o| format!(r##"<model_instance><metadata key="object_id" value="{o}"/><metadata key="instance_id" value="0"/></model_instance>"##)).collect();
            format!(r##"<plate><metadata key="plater_id" value="{id}"/><metadata key="plater_name" value=""/>{inst}</plate>"##)
        };
        let names: String = (1..=5).map(|i| format!(r##"<object id="{i}"><metadata key="name" value="c{i}.stl"/></object>"##)).collect();
        let cfg = format!("<config>{names}{}{}{}{}{}</config>", plate(1, &[1]), plate(2, &[2, 3]), plate(3, &[]), plate(4, &[]), plate(5, &[4]));
        let settings = r##"{"printable_area": ["0x0", "256x0", "256x256", "0x256"]}"##;
        zip_store(&[("3D/3dmodel.model", root.as_bytes()), ("Metadata/model_settings.config", cfg.as_bytes()), ("Metadata/project_settings.config", settings.as_bytes())])
    }

    #[test]
    fn plates_are_laid_left_to_right_or_read_one_at_a_time() {
        let zip = five_plate_project();
        assert_eq!(count_3mf_plates(&zip).unwrap(), 5);
        let min = |m: &PolyMesh| (m.aabb().min.x, m.aabb().min.y);
        // every plate: back on the bed, then plate n at x + (n - 1) * (256 + 20)
        let all = read_3mf_plates(&zip, Unit::Millimeter, None).unwrap();
        assert_eq!((all.plates, all.plate_step), (5, 276.0));
        let got: Vec<(&str, (f64, f64))> = all.parts.iter().map(|(n, m)| (n.as_str(), min(m))).collect();
        let want = [("p1_c1", (100.0, 100.0)), ("p2_c2", (376.0, 50.0)), ("p2_c3", (406.0, 150.0)), ("p5_c4", (1304.0, 100.0)), ("p4_c5", (858.0, 20.0))];
        assert_eq!(got.len(), want.len());
        for ((n, (x, y)), (wn, (wx, wy))) in got.iter().zip(want) {
            assert!(*n == wn && (x - wx).abs() < 1e-9 && (y - wy).abs() < 1e-9, "{got:?}");
        }
        // one plate: its objects only, at their place on the bed, names as in the slicer
        let p2 = read_3mf_plates(&zip, Unit::Millimeter, Some(2)).unwrap();
        let got: Vec<(&str, (f64, f64))> = p2.parts.iter().map(|(n, m)| (n.as_str(), min(m))).collect();
        assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), ["c2", "c3"]);
        assert!((got[0].1 .0 - 100.0).abs() < 1e-9 && (got[1].1 .1 - 150.0).abs() < 1e-9, "{got:?}");
        // in metres, the step follows the unit
        assert!((read_3mf_plates(&zip, Unit::Meter, None).unwrap().plate_step - 0.276).abs() < 1e-12);
        assert!(read_3mf_plates(&zip, Unit::Millimeter, Some(3)).unwrap_err().contains("plate 3 (of 5) has no objects"));
        assert!(read_3mf_plates(&zip, Unit::Millimeter, Some(6)).unwrap_err().contains("3MF has 5 plates; plate=6 does not exist"));
        assert!(read_3mf_plates(&zip, Unit::Millimeter, Some(0)).is_err());
        let note = plates_note("kit.3mf", 5, 276.0, Unit::Millimeter);
        assert_eq!(note, "kit.3mf: 5 plates, laid left to right 276 mm apart (parts p1_, p2_ ...); load(\"kit.3mf\", plate=N) reads one plate");
        // a plain 3MF is one plate: plate=1 reads it unchanged, plate=2 does not exist
        let plain = zip_store(&[("3D/3dmodel.model", format!(r##"<model {CORE}><resources><object id="1">{}</object></resources><build><item objectid="1" transform="1 0 0 0 1 0 0 0 1 500 -300 0"/></build></model>"##, cube_mesh("")).as_bytes())]);
        assert_eq!(count_3mf_plates(&plain).unwrap(), 1);
        let one = read_3mf_plates(&plain, Unit::Millimeter, Some(1)).unwrap();
        assert_eq!((one.plates, one.parts[0].0.as_str(), min(&one.parts[0].1)), (1, "object_1", (500.0, -300.0)));
        assert!(read_3mf_plates(&plain, Unit::Millimeter, Some(2)).unwrap_err().contains("3MF has 1 plate; plate=2"));
    }

    #[test]
    fn bad_input_is_a_clean_error() {
        assert!(read_3mf_parts(b"solid x", Unit::Millimeter).unwrap_err().contains("zip"));
        let gcode_only = zip_store(&[("3D/3dmodel.model", format!("<model {CORE}><resources/><build/></model>").as_bytes()), ("Metadata/plate_1.gcode", b"G1")]);
        assert!(read_3mf_parts(&gcode_only, Unit::Millimeter).unwrap_err().contains("G-code"));
        let oob = format!(r##"<model {CORE}><resources><object id="1"><mesh><vertices><vertex x="0" y="0" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object></resources><build><item objectid="1"/></build></model>"##);
        assert!(read_3mf_parts(&zip_store(&[("3D/3dmodel.model", oob.as_bytes())]), Unit::Millimeter).unwrap_err().contains("out of range"));
        let cyc = format!(r##"<model {CORE}><resources><object id="1"><components><component objectid="1"/></components></object></resources><build><item objectid="1"/></build></model>"##);
        assert!(read_3mf_parts(&zip_store(&[("3D/3dmodel.model", cyc.as_bytes())]), Unit::Millimeter).unwrap_err().contains("deep"));
        // truncated archive
        let good = zip_store(&[("3D/3dmodel.model", b"<model/>")]);
        assert!(read_3mf_parts(&good[..good.len() - 30], Unit::Millimeter).is_err());
    }

    fn coloured_box(sx: f64, at: f64, rgb: [f32; 3]) -> PolyMesh {
        let mut m = make_box(sx, 4.0, 3.0, 1);
        m.translate(Vec3::new(at, 0.0, 1.5));
        m.materials = vec![Material { name: "c".into(), color: [rgb[0], rgb[1], rgb[2], 1.0], ..Material::default() }];
        m
    }

    #[test]
    fn round_trips_our_plain_and_bambu_exports() {
        for unit in [Unit::Millimeter, Unit::Centimeter] {
            let mut s = Scene::new();
            s.unit = unit;
            s.set_part("red", coloured_box(10.0, 0.0, [1.0, 0.0, 0.0])).unwrap();
            s.set_part("gold", coloured_box(6.0, 20.0, [0.831, 0.643, 0.216])).unwrap();
            let want: Vec<(String, f64, [f32; 3])> = ["red", "gold"]
                .iter()
                .map(|n| {
                    let m = s.get_part(n).unwrap();
                    let c = m.materials[0].color;
                    (n.to_string(), m.signed_volume(), [c[0], c[1], c[2]])
                })
                .collect();
            // plain .3mf: same names, positions and volumes (no colours in plain 3MF)
            s.insert_asset("plain.3mf", s.export_scene_bytes("3mf").unwrap());
            let plain = s.load_glb_parts("plain.3mf", None).unwrap();
            assert_eq!(plain.len(), 2);
            for (wn, wv, _) in &want {
                let (name, mesh) = plain.iter().find(|p| &p.0 == wn).unwrap();
                assert!((mesh.signed_volume() - wv).abs() < wv * 1e-9, "{unit:?} {name}");
                assert!((mesh.aabb().min - s.get_part(name).unwrap().aabb().min).len() < 1e-9);
            }
            // .bambu.3mf: written in mm and moved onto the bed; volumes and colours come back
            s.insert_asset("x.bambu.3mf", s.export_bambu_3mf_bytes(true, None).unwrap());
            let bambu = s.load_glb_parts("x.bambu.3mf", None).unwrap();
            assert_eq!(bambu.len(), 2);
            for (wn, wv, wc) in &want {
                let (name, mesh) = bambu.iter().find(|p| &p.0 == wn).unwrap();
                assert!((mesh.signed_volume() - wv).abs() < wv * 1e-4, "{unit:?} {name}: {} vs {wv}", mesh.signed_volume());
                let c = mesh.materials[0].color;
                for k in 0..3 {
                    assert!((c[k] - wc[k]).abs() <= 0.5 / 255.0 + 1e-6, "{name}: {c:?} vs {wc:?}");
                }
            }
            // load(): every object in one mesh
            let one = s.load_asset_mesh("x.bambu.3mf").unwrap();
            assert!((one.signed_volume() - want.iter().map(|w| w.1).sum::<f64>()).abs() < 1e-3 * want[0].1);
            assert_eq!(one.materials.len(), 2);
        }
    }
}
