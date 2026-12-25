//! What the writers of this module share: parts, triangles with their face corners, material
//! slots, corner colours and normals, names that are valid identifiers, and the `group()` tree.

use std::borrow::Cow;
use std::collections::HashSet;

use crate::math::Vec3;
use crate::mesh::{Material, PolyMesh};

/// One part handed to a writer: its name, its `group()` path (`"a/b"`) and its mesh in world
/// coordinates (model units).
#[derive(Clone, Copy)]
pub struct OutPart<'a> {
    pub name: &'a str,
    pub group: Option<&'a str>,
    pub mesh: &'a PolyMesh,
}

/// One triangle of a mesh: the face it comes from and three of that face's corner indices
/// (positions in `face.verts`), in the face's winding.
#[derive(Clone, Copy)]
pub(crate) struct Tri {
    pub face: usize,
    pub corners: [usize; 3],
}

impl Tri {
    /// The triangle's vertex indices into `mesh.verts`.
    pub fn verts(&self, mesh: &PolyMesh) -> [usize; 3] {
        let f = &mesh.faces[self.face].verts;
        self.corners.map(|c| f[c])
    }
}

/// Every triangle of `mesh`, n-gons split as the STL and glTF writers split them; triangles that
/// repeat a vertex are left out.
pub(crate) fn triangles(mesh: &PolyMesh) -> Vec<Tri> {
    let mut out = Vec::with_capacity(mesh.faces.len() * 2);
    for fi in 0..mesh.faces.len() {
        for corners in mesh.triangulate_face_corners(fi) {
            let t = Tri { face: fi, corners };
            let [a, b, c] = t.verts(mesh);
            if a != b && b != c && c != a {
                out.push(t);
            }
        }
    }
    out
}

/// The material slot of face `fi` (0 for a mesh without materials).
pub(crate) fn mat_slot(mesh: &PolyMesh, fi: usize) -> usize {
    if mesh.materials.is_empty() {
        0
    } else {
        (mesh.faces[fi].mat_id as usize).min(mesh.materials.len() - 1)
    }
}

/// The material of `slot`; the default material for a mesh without any.
pub(crate) fn material(mesh: &PolyMesh, slot: usize) -> Cow<'_, Material> {
    match mesh.materials.get(slot) {
        Some(m) => Cow::Borrowed(m),
        None => Cow::Owned(Material::default()),
    }
}

/// Whether any face carries per-corner colours (`vcolor()`).
pub(crate) fn has_vcolor(mesh: &PolyMesh) -> bool {
    mesh.faces.iter().any(|f| !f.colors.is_empty() && f.colors.len() == f.verts.len())
}

/// The `vcolor()` colour (display sRGB RGBA) of corner `ci` of face `fi`, if the face has them.
pub(crate) fn corner_color(mesh: &PolyMesh, fi: usize, ci: usize) -> Option<[f32; 4]> {
    let f = &mesh.faces[fi];
    if f.colors.len() != f.verts.len() {
        return None;
    }
    Some(f.colors[ci].map(|c| if c.is_finite() { c.clamp(0.0, 1.0) } else { 1.0 }))
}

/// Unit corner normals of every face corner, following the part's `smooth()` / `flat()` like the
/// glTF writer, with `offsets[fi] + ci` indexing corner `ci` of face `fi`.
pub(crate) struct CornerNormals {
    pub normals: Vec<Vec3>,
    pub offsets: Vec<usize>,
}

impl CornerNormals {
    pub fn of(mesh: &PolyMesh) -> Self {
        let (raw, offsets) = mesh.compute_corner_normals_flat();
        let mut normals = raw;
        for (fi, w) in offsets.windows(2).enumerate() {
            for n in &mut normals[w[0]..w[1]] {
                *n = if n.len_sq() > 1e-18 {
                    n.normalized()
                } else {
                    let f = mesh.face_normal(fi);
                    if f.len_sq() > 1e-18 { f.normalized() } else { Vec3::Z }
                };
            }
        }
        Self { normals, offsets }
    }

    pub fn get(&self, fi: usize, ci: usize) -> Vec3 {
        self.normals[self.offsets[fi] + ci]
    }
}

/// The glTF turn from CodeSculpt's Z-up to Y-up: `(x, y, z) -> (x, z, -y)` (`+ 0.0` keeps a zero
/// from printing as `-0`).
pub(crate) fn yup(v: Vec3) -> Vec3 {
    Vec3::new(v.x + 0.0, v.z + 0.0, -v.y + 0.0)
}

/// `name` as an identifier (`[A-Za-z_][A-Za-z0-9_]*`, as USD prim names and XML IDs accept),
/// made unique among `taken` with a `_2`, `_3`... suffix and added to it.
pub(crate) fn ident(name: &str, taken: &mut HashSet<String>) -> String {
    let mut base: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    if base.is_empty() || base.starts_with(|c: char| c.is_ascii_digit()) {
        base.insert(0, '_');
    }
    let mut out = base.clone();
    let mut n = 2;
    while taken.contains(&out) {
        out = format!("{base}_{n}");
        n += 1;
    }
    taken.insert(out.clone());
    out
}

/// `s` escaped for XML text and attribute values (control characters become spaces).
pub(crate) fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// A node of the `group()` tree: named child groups, then the indices of the parts placed here.
#[derive(Default)]
pub(crate) struct GroupNode {
    pub name: String,
    pub children: Vec<GroupNode>,
    pub parts: Vec<usize>,
}

/// The `group()` paths of `parts` as a tree (the root has no name), in first-use order.
pub(crate) fn group_tree(parts: &[OutPart<'_>]) -> GroupNode {
    let mut root = GroupNode::default();
    for (i, p) in parts.iter().enumerate() {
        let mut node = &mut root;
        for seg in p.group.unwrap_or("").split('/').map(str::trim).filter(|s| !s.is_empty()) {
            let at = match node.children.iter().position(|c| c.name == seg) {
                Some(at) => at,
                None => {
                    node.children.push(GroupNode { name: seg.to_string(), ..GroupNode::default() });
                    node.children.len() - 1
                }
            };
            node = &mut node.children[at];
        }
        node.parts.push(i);
    }
    root
}

/// A non-empty part list, or the error every writer gives for an empty export.
pub(crate) fn non_empty<'a, 'b>(parts: &'b [OutPart<'a>], format: &str) -> Result<Vec<OutPart<'a>>, String> {
    let kept: Vec<OutPart<'a>> = parts.iter().copied().filter(|p| !p.mesh.faces.is_empty() && !p.mesh.verts.is_empty()).collect();
    if kept.is_empty() {
        return Err(format!("cannot export empty mesh to {format}"));
    }
    Ok(kept)
}

/// sRGB `[0, 1]` colour as `r g b` text with at most 4 decimals.
pub(crate) fn rgb_text(c: [f32; 3]) -> String {
    format!("{} {} {}", short(c[0]), short(c[1]), short(c[2]))
}

/// A `0..1` value rounded to 4 decimals, without trailing zeros.
pub(crate) fn short(x: f32) -> String {
    let r = (f64::from(x.clamp(0.0, 1.0)) * 10_000.0).round() / 10_000.0;
    format!("{}", r + 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idents_are_valid_and_unique() {
        let mut taken = HashSet::new();
        assert_eq!(ident("lid", &mut taken), "lid");
        assert_eq!(ident("lid", &mut taken), "lid_2");
        assert_eq!(ident("2 part/x", &mut taken), "_2_part_x");
        assert_eq!(ident("", &mut taken), "_");
        assert_eq!(ident("नाम", &mut taken), "___");
    }

    #[test]
    fn group_tree_nests_paths_in_first_use_order() {
        let m = PolyMesh::new();
        let parts = [
            OutPart { name: "a", group: Some("kit/box"), mesh: &m },
            OutPart { name: "b", group: None, mesh: &m },
            OutPart { name: "c", group: Some("kit"), mesh: &m },
            OutPart { name: "d", group: Some(" kit / box "), mesh: &m },
        ];
        let t = group_tree(&parts);
        assert_eq!(t.parts, vec![1]);
        assert_eq!(t.children.len(), 1);
        let kit = &t.children[0];
        assert_eq!((kit.name.as_str(), kit.parts.clone()), ("kit", vec![2]));
        assert_eq!((kit.children[0].name.as_str(), kit.children[0].parts.clone()), ("box", vec![0, 3]));
    }

    #[test]
    fn short_numbers() {
        assert_eq!(short(0.5), "0.5");
        assert_eq!(short(1.0), "1");
        assert_eq!(short(0.123_456), "0.1235");
        assert_eq!(short(-0.0), "0");
    }
}
