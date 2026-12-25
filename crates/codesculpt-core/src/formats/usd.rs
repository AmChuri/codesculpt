//! Universal Scene Description export: `.usda` text and `.usdz` packages.
//!
//! The stage holds one `Xform "root"` (the default prim) with a `Materials` scope, an `Xform`
//! per `group()` path segment and a `Mesh` per part: triangles, face-varying normals that follow
//! `smooth()` / `flat()`, `primvars:displayColor` (constant, per face, or per corner for
//! `vcolor()`), and `UsdPreviewSurface` materials (bound per face with `GeomSubset`s when a part
//! has several). Coordinates stay in model units (`metersPerUnit` declares the unit) and are
//! turned Y-up like glTF (`upAxis = "Y"`). A `.usdz` is an uncompressed zip whose files start on
//! 64-byte boundaries: the `.usda` first, then the photo maps of `mat(map=...)` materials as
//! `UsdUVTexture` inputs (a `.usda` gets their mean colour instead).

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

use super::tris::{corner_color, group_tree, has_vcolor, ident, mat_slot, material, non_empty, short, triangles, yup, CornerNormals, GroupNode, OutPart};
use crate::export::srgb_to_linear;
use crate::math::Vec3;
use crate::mesh::Material;
use crate::units::Unit;

/// Text USD (`.usda`) of `parts` (model in `unit`); photo maps become their mean colour.
pub fn write_usda(parts: &[OutPart<'_>], unit: Unit) -> Result<Vec<u8>, String> {
    let parts = non_empty(parts, "USD")?;
    Ok(Stage::build(&parts, unit, false).text.into_bytes())
}

/// A `.usdz` package of `parts`: the stage as `scene.usda` plus its texture files.
pub fn write_usdz(parts: &[OutPart<'_>], unit: Unit) -> Result<Vec<u8>, String> {
    let parts = non_empty(parts, "USDZ")?;
    let stage = Stage::build(&parts, unit, true);
    let mut files: Vec<(String, Arc<[u8]>)> = vec![("scene.usda".to_string(), Arc::from(stage.text.into_bytes()))];
    files.extend(stage.textures);
    Ok(usdz_zip(&files))
}

/// A material as written: its prim path and, in a `.usdz`, the texture files it reads.
struct MatEntry {
    path: String,
    textured: bool,
}

struct Stage {
    text: String,
    /// Package path and bytes of every texture file the stage names.
    textures: Vec<(String, Arc<[u8]>)>,
    materials: String,
    mat_index: HashMap<String, usize>,
    mats: Vec<MatEntry>,
    mat_names: HashSet<String>,
    tex_index: HashMap<(u64, u8, u32), String>,
    with_textures: bool,
}

/// A linear-light colour as `(r, g, b)`.
fn lin3(c: [f32; 3]) -> String {
    format!("({}, {}, {})", short(srgb_to_linear(c[0])), short(srgb_to_linear(c[1])), short(srgb_to_linear(c[2])))
}

fn f(x: f64) -> String {
    format!("{}", x as f32 + 0.0)
}

fn vec3(v: Vec3) -> String {
    format!("({}, {}, {})", f(v.x), f(v.y), f(v.z))
}

/// `[a, b, c]` of `items`, broken into lines of 8 entries.
fn list<T: std::fmt::Display>(items: impl IntoIterator<Item = T>) -> String {
    let mut s = String::from("[");
    for (i, it) in items.into_iter().enumerate() {
        if i > 0 {
            s.push_str(if i % 8 == 0 { ",\n                " } else { ", " });
        }
        let _ = write!(s, "{it}");
    }
    s.push(']');
    s
}

impl Stage {
    fn build(parts: &[OutPart<'_>], unit: Unit, with_textures: bool) -> Self {
        let mut st = Stage {
            text: String::new(),
            textures: Vec::new(),
            materials: String::new(),
            mat_index: HashMap::new(),
            mats: Vec::new(),
            mat_names: HashSet::new(),
            tex_index: HashMap::new(),
            with_textures,
        };
        let mut body = String::new();
        let mut taken: HashSet<String> = ["Materials".to_string()].into();
        st.write_group(&mut body, &group_tree(parts), parts, &mut taken, 1);
        let _ = write!(
            st.text,
            "#usda 1.0\n(\n    defaultPrim = \"root\"\n    doc = \"{}\"\n    metersPerUnit = {}\n    upAxis = \"Y\"\n)\n\n\
             def Xform \"root\" (\n    kind = \"component\"\n)\n{{\n    def Scope \"Materials\"\n    {{\n{}    }}\n{}}}\n",
            crate::GENERATOR,
            unit.meters_per_unit(),
            st.materials,
            body
        );
        st
    }

    fn write_group(&mut self, out: &mut String, node: &GroupNode, parts: &[OutPart<'_>], taken: &mut HashSet<String>, depth: usize) {
        for &i in &node.parts {
            self.write_mesh(out, &parts[i], taken, depth);
        }
        for child in &node.children {
            let name = ident(&child.name, taken);
            let pad = "    ".repeat(depth);
            let _ = writeln!(out, "\n{pad}def Xform \"{name}\"\n{pad}{{");
            let mut inner = HashSet::new();
            self.write_group(out, child, parts, &mut inner, depth + 1);
            let _ = writeln!(out, "{pad}}}");
        }
    }

    /// The prim path of material `m`, written on first use.
    fn material(&mut self, m: &Material) -> usize {
        let mut tex_hash = 0u64;
        if let Some(t) = m.tex.as_deref() {
            t.hash_into(|x| tex_hash = (tex_hash ^ x).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        }
        let key = format!(
            "{}|{:?}|{}|{}|{:?}|{}|{}|{}|{tex_hash}",
            m.name, m.color, m.metallic, m.roughness, m.emissive, m.emissive_strength, m.ior, m.double_sided
        );
        if let Some(&i) = self.mat_index.get(&key) {
            return i;
        }
        let name = ident(&m.name, &mut self.mat_names);
        let path = format!("/root/Materials/{name}");
        let tex = if self.with_textures { m.tex.as_deref() } else { None };
        let mut shaders = String::new();
        let mut inputs = String::new();
        let mut textured = false;
        let p = "                ";
        if let Some(t) = tex {
            let reader = format!("{path}/PrimvarReader.outputs:result");
            let mut add_tex = |shaders: &mut String, img: Option<crate::texture::GltfImage>, tex_name: &str, raw: bool, scale: [f32; 4], bias: Option<[f32; 4]>, out: &str| -> Option<String> {
                let img = img?;
                let file = self.texture_file(img);
                let _ = write!(
                    shaders,
                    "\n            def Shader \"{tex_name}\"\n            {{\n{p}uniform token info:id = \"UsdUVTexture\"\n{p}asset inputs:file = @{file}@\n\
                     {p}float2 inputs:st.connect = <{reader}>\n{p}token inputs:wrapS = \"repeat\"\n{p}token inputs:wrapT = \"repeat\"\n\
                     {p}token inputs:sourceColorSpace = \"{}\"\n{p}float4 inputs:scale = ({}, {}, {}, {})\n",
                    if raw { "raw" } else { "sRGB" },
                    scale[0],
                    scale[1],
                    scale[2],
                    scale[3]
                );
                if let Some(b) = bias {
                    let _ = writeln!(shaders, "{p}float4 inputs:bias = ({}, {}, {}, {})", b[0], b[1], b[2], b[3]);
                }
                let _ = write!(shaders, "{p}{out}\n            }}\n");
                Some(format!("{path}/{tex_name}"))
            };
            let tint = t.tint.map(srgb_to_linear);
            if let Some(c) = add_tex(&mut shaders, t.gltf_color(), "ColorMap", false, [tint[0], tint[1], tint[2], 1.0], None, "float3 outputs:rgb") {
                let _ = writeln!(inputs, "{p}color3f inputs:diffuseColor.connect = <{c}.outputs:rgb>");
                textured = true;
            }
            if let Some(r) = add_tex(&mut shaders, t.gltf_rough(m.metallic), "RoughnessMap", true, [1.0, t.rough_factor, 1.0, 1.0], None, "float outputs:g") {
                let _ = writeln!(inputs, "{p}float inputs:roughness.connect = <{r}.outputs:g>");
                textured = true;
            }
            if let Some(n) = add_tex(&mut shaders, t.gltf_normal(), "NormalMap", true, [2.0, 2.0, 2.0, 1.0], Some([-1.0, -1.0, -1.0, 0.0]), "float3 outputs:rgb") {
                let _ = writeln!(inputs, "{p}normal3f inputs:normal.connect = <{n}.outputs:rgb>");
                textured = true;
            }
            if textured {
                let _ = write!(
                    shaders,
                    "\n            def Shader \"PrimvarReader\"\n            {{\n{p}uniform token info:id = \"UsdPrimvarReader_float2\"\n{p}string inputs:varname = \"st\"\n{p}float2 outputs:result\n            }}\n"
                );
            }
        }
        let c = m.color;
        if !inputs.contains("inputs:diffuseColor") {
            let _ = writeln!(inputs, "{p}color3f inputs:diffuseColor = {}", lin3([c[0], c[1], c[2]]));
        }
        if !inputs.contains("inputs:roughness") {
            let _ = writeln!(inputs, "{p}float inputs:roughness = {}", short(m.roughness));
        }
        let _ = writeln!(inputs, "{p}float inputs:metallic = {}", short(m.metallic));
        if c[3] < 1.0 {
            let _ = writeln!(inputs, "{p}float inputs:opacity = {}", short(c[3]));
        }
        if m.emissive.iter().any(|e| *e > 0.0) {
            let k = m.emissive_strength.max(0.0);
            let e = m.emissive.map(|x| srgb_to_linear(x) * k);
            let _ = writeln!(inputs, "{p}color3f inputs:emissiveColor = ({}, {}, {})", e[0], e[1], e[2]);
        }
        if (m.ior - 1.5).abs() > 1e-6 {
            let _ = writeln!(inputs, "{p}float inputs:ior = {}", m.ior);
        }
        let _ = write!(
            self.materials,
            "        def Material \"{name}\"\n        {{\n            token outputs:surface.connect = <{path}/Surface.outputs:surface>\n\n\
             \x20           def Shader \"Surface\"\n            {{\n{p}uniform token info:id = \"UsdPreviewSurface\"\n{inputs}{p}token outputs:surface\n            }}\n{shaders}        }}\n"
        );
        self.mats.push(MatEntry { path, textured });
        self.mat_index.insert(key, self.mats.len() - 1);
        self.mats.len() - 1
    }

    /// The package path of an image, added once.
    fn texture_file(&mut self, img: crate::texture::GltfImage) -> String {
        if let Some(p) = self.tex_index.get(&img.key) {
            return p.clone();
        }
        let ext = if img.mime == "image/png" { "png" } else { "jpg" };
        let path = format!("textures/tex{}.{ext}", self.textures.len());
        self.textures.push((path.clone(), img.bytes));
        self.tex_index.insert(img.key, path.clone());
        path
    }

    fn write_mesh(&mut self, out: &mut String, part: &OutPart<'_>, taken: &mut HashSet<String>, depth: usize) {
        let mesh = part.mesh;
        let tris = triangles(mesh);
        if tris.is_empty() {
            return;
        }
        let name = ident(part.name, taken);
        let pad = "    ".repeat(depth);
        let p2 = "    ".repeat(depth + 1);
        // vertices faces use, in model order, turned Y-up
        let mut used = vec![false; mesh.verts.len()];
        for t in &tris {
            for v in t.verts(mesh) {
                used[v] = true;
            }
        }
        let mut remap = vec![0usize; mesh.verts.len()];
        let mut points = Vec::new();
        let (mut lo, mut hi) = (Vec3::new(f64::MAX, f64::MAX, f64::MAX), Vec3::new(f64::MIN, f64::MIN, f64::MIN));
        for (i, v) in mesh.verts.iter().enumerate() {
            if used[i] {
                remap[i] = points.len();
                let q = yup(*v);
                lo = Vec3::new(lo.x.min(q.x), lo.y.min(q.y), lo.z.min(q.z));
                hi = Vec3::new(hi.x.max(q.x), hi.y.max(q.y), hi.z.max(q.z));
                points.push(vec3(q));
            }
        }
        let cn = CornerNormals::of(mesh);
        let mut normals = Vec::with_capacity(tris.len() * 3);
        let mut indices = Vec::with_capacity(tris.len() * 3);
        for t in &tris {
            for (k, v) in t.verts(mesh).into_iter().enumerate() {
                indices.push(remap[v]);
                normals.push(vec3(yup(cn.get(t.face, t.corners[k]))));
            }
        }
        // material per slot, and the slots in use
        let slots = mesh.materials.len().max(1);
        let mut slot_tris: Vec<Vec<usize>> = vec![Vec::new(); slots];
        for (i, t) in tris.iter().enumerate() {
            slot_tris[mat_slot(mesh, t.face)].push(i);
        }
        let used_slots: Vec<usize> = (0..slots).filter(|s| !slot_tris[*s].is_empty()).collect();
        let slot_mat: HashMap<usize, usize> = used_slots.iter().map(|&s| (s, self.material(&material(mesh, s)))).collect();
        let double = used_slots.iter().any(|&s| material(mesh, s).double_sided);
        let _ = writeln!(out, "\n{pad}def Mesh \"{name}\" (\n{pad}    prepend apiSchemas = [\"MaterialBindingAPI\"]\n{pad})\n{pad}{{");
        let _ = writeln!(out, "{p2}uniform bool doubleSided = {}", i32::from(double));
        let _ = writeln!(out, "{p2}float3[] extent = [{}, {}]", vec3(lo), vec3(hi));
        let _ = writeln!(out, "{p2}int[] faceVertexCounts = {}", list(std::iter::repeat_n(3, tris.len())));
        let _ = writeln!(out, "{p2}int[] faceVertexIndices = {}", list(&indices));
        if let [only] = used_slots[..] {
            let _ = writeln!(out, "{p2}rel material:binding = <{}>", self.mats[slot_mat[&only]].path);
        }
        let _ = writeln!(out, "{p2}normal3f[] normals = {} (\n{p2}    interpolation = \"faceVarying\"\n{p2})", list(&normals));
        let _ = writeln!(out, "{p2}point3f[] points = {}", list(&points));
        // display colours: per corner (vcolor), per face (several materials) or one
        let mat_rgba = |s: usize| material(mesh, s).color;
        let (colours, alphas, interp): (Vec<String>, Vec<f32>, &str) = if has_vcolor(mesh) {
            let mut cs = Vec::new();
            let mut al = Vec::new();
            for t in &tris {
                let base = if mesh.materials.is_empty() { [1.0; 4] } else { mat_rgba(mat_slot(mesh, t.face)) };
                for &ci in &t.corners {
                    let c = corner_color(mesh, t.face, ci).unwrap_or([1.0; 4]);
                    cs.push(lin3([base[0] * c[0], base[1] * c[1], base[2] * c[2]]));
                    al.push(base[3] * c[3]);
                }
            }
            (cs, al, "faceVarying")
        } else if used_slots.len() > 1 {
            let rgba: Vec<[f32; 4]> = tris.iter().map(|t| mat_rgba(mat_slot(mesh, t.face))).collect();
            (rgba.iter().map(|c| lin3([c[0], c[1], c[2]])).collect(), rgba.iter().map(|c| c[3]).collect(), "uniform")
        } else {
            let c = mat_rgba(used_slots[0]);
            (vec![lin3([c[0], c[1], c[2]])], vec![c[3]], "constant")
        };
        let _ = writeln!(out, "{p2}color3f[] primvars:displayColor = {} (\n{p2}    interpolation = \"{interp}\"\n{p2})", list(&colours));
        if alphas.iter().any(|a| *a < 1.0) {
            let _ = writeln!(
                out,
                "{p2}float[] primvars:displayOpacity = {} (\n{p2}    interpolation = \"{interp}\"\n{p2})",
                list(alphas.iter().map(|a| short(*a)))
            );
        }
        // texture coordinates for textured materials (box projection or the part's UVs)
        if used_slots.iter().any(|s| self.mats[slot_mat[s]].textured) {
            let mut st = Vec::with_capacity(tris.len() * 3);
            for t in &tris {
                let tm = mesh.materials.get(mat_slot(mesh, t.face)).and_then(|m| m.tex.as_deref());
                let face = &mesh.faces[t.face];
                let fnrm = mesh.face_normal(t.face);
                for &ci in &t.corners {
                    let uv = match tm {
                        Some(tm) => tm.corner_uv(mesh.verts[face.verts[ci]], fnrm, (face.uvs.len() == face.verts.len()).then(|| face.uvs[ci])),
                        None => [0.0, 0.0],
                    };
                    st.push(format!("({}, {})", uv[0] + 0.0, uv[1] + 0.0));
                }
            }
            let _ = writeln!(out, "{p2}texCoord2f[] primvars:st = {} (\n{p2}    interpolation = \"faceVarying\"\n{p2})", list(&st));
        }
        let _ = writeln!(out, "{p2}uniform token subdivisionScheme = \"none\"");
        if used_slots.len() > 1 {
            let _ = writeln!(out, "{p2}uniform token subsetFamily:materialBind:familyType = \"partition\"");
            let mut subset_names: HashSet<String> = HashSet::new();
            for &s in &used_slots {
                let entry = &self.mats[slot_mat[&s]];
                let sub = ident(&format!("mat_{}", material(mesh, s).name), &mut subset_names);
                let p3 = "    ".repeat(depth + 2);
                let _ = writeln!(
                    out,
                    "\n{p2}def GeomSubset \"{sub}\" (\n{p2}    prepend apiSchemas = [\"MaterialBindingAPI\"]\n{p2})\n{p2}{{\n\
                     {p3}uniform token elementType = \"face\"\n{p3}uniform token familyName = \"materialBind\"\n\
                     {p3}int[] indices = {}\n{p3}rel material:binding = <{}>\n{p2}}}",
                    list(&slot_tris[s]),
                    entry.path
                );
            }
        }
        let _ = writeln!(out, "{pad}}}");
    }
}

/// An uncompressed zip whose every file's data starts on a 64-byte boundary (the USDZ rule), the
/// first file being the stage. Padding goes into an extra field of the local header.
pub(crate) fn usdz_zip(files: &[(String, Arc<[u8]>)]) -> Vec<u8> {
    const ALIGN: usize = 64;
    const PAD_ID: u16 = 0x1986;
    let mut zip = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let off = zip.len();
        let nb = name.as_bytes();
        let crc = crate::export::zip_crc32_pub(data);
        let len = data.len() as u32;
        let base = off + 30 + nb.len();
        let mut pad = (ALIGN - base % ALIGN) % ALIGN;
        if pad > 0 && pad < 4 {
            pad += ALIGN;
        }
        zip.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        for v in [20u16, 0, 0, 0, 0] {
            zip.extend_from_slice(&v.to_le_bytes());
        }
        zip.extend_from_slice(&crc.to_le_bytes());
        zip.extend_from_slice(&len.to_le_bytes());
        zip.extend_from_slice(&len.to_le_bytes());
        zip.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        zip.extend_from_slice(&(pad as u16).to_le_bytes());
        zip.extend_from_slice(nb);
        if pad > 0 {
            zip.extend_from_slice(&PAD_ID.to_le_bytes());
            zip.extend_from_slice(&((pad - 4) as u16).to_le_bytes());
            zip.resize(zip.len() + pad - 4, 0);
        }
        zip.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        for v in [20u16, 20, 0, 0, 0, 0] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        for v in [0u16, 0, 0, 0] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&(off as u32).to_le_bytes());
        central.extend_from_slice(nb);
    }
    let (cd_off, cd_len) = (zip.len() as u32, central.len() as u32);
    zip.extend_from_slice(&central);
    zip.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&(files.len() as u16).to_le_bytes());
    zip.extend_from_slice(&(files.len() as u16).to_le_bytes());
    zip.extend_from_slice(&cd_len.to_le_bytes());
    zip.extend_from_slice(&cd_off.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usdz_files_start_on_64_byte_boundaries() {
        let files: Vec<(String, Arc<[u8]>)> = vec![
            ("scene.usda".into(), Arc::from(&b"#usda 1.0\n"[..])),
            ("textures/tex0.png".into(), Arc::from(vec![7u8; 61])),
            ("textures/tex1.jpg".into(), Arc::from(vec![9u8; 3])),
        ];
        let zip = usdz_zip(&files);
        let mut p = 0usize;
        for (name, data) in &files {
            assert_eq!(&zip[p..p + 4], &0x0403_4B50u32.to_le_bytes());
            let nlen = u16::from_le_bytes([zip[p + 26], zip[p + 27]]) as usize;
            let xlen = u16::from_le_bytes([zip[p + 28], zip[p + 29]]) as usize;
            assert_eq!(&zip[p + 30..p + 30 + nlen], name.as_bytes());
            let start = p + 30 + nlen + xlen;
            assert_eq!(start % 64, 0, "{name}");
            assert_eq!(&zip[start..start + data.len()], &data[..]);
            // stored
            assert_eq!(u16::from_le_bytes([zip[p + 8], zip[p + 9]]), 0);
            p = start + data.len();
        }
    }
}
