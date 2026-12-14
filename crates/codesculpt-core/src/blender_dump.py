# CodeSculpt Blender scene dump (embedded in codesculpt-core with include_str!).
#
# Run headless on a COPY of the .blend file:
#   blender -b --factory-startup --disable-autoexec copy.blend --python-exit-code 1 \
#           --python blender_dump.py -- OUT_DIR MAX_BASE_VERTS MAX_FACES
#
# Writes OUT_DIR/scene.json describing every geometry object (mesh, curve, text, surface,
# metaball) of the active scene: world matrix, collection path, materials, modifier stack,
# the un-modified base mesh (small meshes only, for primitive recognition) and, for every
# visible object or instance, its evaluated mesh (modifiers applied, world space, Blender
# units) as OUT_DIR/obj_N.bin:
#   b"CSMB", u32 version=1, u32 vert_count, u32 tri_count, f32 xyz * verts, u32 abc * tris
# MAX_FACES > 0 decimates evaluated meshes with more triangles than that (original stats kept).
# Never saves anything: the .blend is only read.
import json
import os
import struct
import sys

import bpy

try:
    import numpy as np
except ImportError:  # Blender always bundles numpy; keep a clear message just in case
    np = None

GEOM_TYPES = {"MESH", "CURVE", "FONT", "SURFACE", "META", "CURVES"}

argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
OUT_DIR = argv[0] if argv else os.getcwd()
MAX_BASE_VERTS = int(argv[1]) if len(argv) > 1 else 4096
MAX_FACES = int(argv[2]) if len(argv) > 2 else 0


def plain(v):
    """JSON-friendly copy of an RNA property value."""
    if isinstance(v, (bool, int, float, str)) or v is None:
        return v
    if isinstance(v, bpy.types.ID):
        return v.name
    try:
        return [plain(x) for x in v]
    except TypeError:
        return str(v)


def matrix_rows(m):
    return [[float(m[r][c]) for c in range(4)] for r in range(4)]


def collection_paths(scene):
    """Map collection name -> path of names below the scene's root collection."""
    paths = {}

    def walk(coll, prefix):
        for child in coll.children:
            p = prefix + [child.name]
            paths.setdefault(child.name, p)
            walk(child, p)

    walk(scene.collection, [])
    return paths


def material_info(m):
    if m is None:
        return None
    col = list(m.diffuse_color)
    info = {
        "name": m.name,
        "base_color": [float(c) for c in col[:3]],
        "alpha": float(col[3]) if len(col) > 3 else 1.0,
        "metallic": float(getattr(m, "metallic", 0.0)),
        "roughness": float(getattr(m, "roughness", 0.5)),
        "textured": False,
    }
    nt = getattr(m, "node_tree", None)
    if nt is not None:
        bsdf = None
        for n in nt.nodes:
            if n.type == "BSDF_PRINCIPLED":
                bsdf = n
                break
        if bsdf is not None:
            bc = bsdf.inputs.get("Base Color")
            if bc is not None:
                info["base_color"] = [float(c) for c in list(bc.default_value)[:3]]
                info["textured"] = bool(bc.is_linked)
            for key, name in (("metallic", "Metallic"), ("roughness", "Roughness"), ("alpha", "Alpha")):
                s = bsdf.inputs.get(name)
                if s is not None and not s.is_linked:
                    info[key] = float(s.default_value)
    return info


MOD_FIELDS = {
    "BEVEL": ("width", "segments", "limit_method", "angle_limit", "offset_type", "affect",
              "profile", "profile_type", "use_clamp_overlap", "vertex_group"),
    "BOOLEAN": ("operation", "operand_type", "object", "collection", "solver"),
    "SOLIDIFY": ("thickness", "offset", "use_even_offset", "use_rim", "use_rim_only",
                 "solidify_mode", "vertex_group", "use_flip_normals"),
    "ARRAY": ("count", "fit_type", "use_relative_offset", "relative_offset_displace",
              "use_constant_offset", "constant_offset_displace", "use_object_offset",
              "offset_object", "start_cap", "end_cap", "use_merge_vertices"),
    "MIRROR": ("use_axis", "use_bisect_axis", "use_bisect_flip_axis", "mirror_object",
               "use_mirror_merge", "merge_threshold"),
}


def modifier_info(md):
    d = {"type": md.type, "name": md.name, "show_viewport": bool(md.show_viewport)}
    params = {}
    for f in MOD_FIELDS.get(md.type, ()):
        if hasattr(md, f):
            params[f] = plain(getattr(md, f))
    d["params"] = params
    return d


def base_mesh(obj):
    if obj.type != "MESH" or obj.data is None:
        return None
    me = obj.data
    if me.shape_keys is not None or len(me.vertices) > MAX_BASE_VERTS:
        return None
    return {
        "verts": [[float(c) for c in v.co] for v in me.vertices],
        "faces": [list(p.vertices) for p in me.polygons],
    }


def mesh_arrays(me):
    me.calc_loop_triangles()
    nv, nt = len(me.vertices), len(me.loop_triangles)
    co = np.empty(nv * 3, dtype=np.float32)
    me.vertices.foreach_get("co", co)
    tri = np.empty(nt * 3, dtype=np.int32)
    me.loop_triangles.foreach_get("vertices", tri)
    return co, tri


def stats(co, tri):
    if len(tri) == 0:
        return {"verts": len(co) // 3, "tris": 0, "volume": 0.0, "bbox_min": None, "bbox_max": None}
    v = co.astype(np.float64).reshape(-1, 3)
    t = tri.reshape(-1, 3)
    a, b, c = v[t[:, 0]], v[t[:, 1]], v[t[:, 2]]
    cr = np.cross(b - a, c - a)
    vol = float(np.einsum("ij,ij->i", a, np.cross(b, c)).sum() / 6.0)
    area = float(0.5 * np.sqrt(np.einsum("ij,ij->i", cr, cr)).sum())
    return {
        "area": area,
        "verts": int(v.shape[0]),
        "tris": int(t.shape[0]),
        "volume": vol,
        "bbox_min": [float(x) for x in v.min(axis=0)],
        "bbox_max": [float(x) for x in v.max(axis=0)],
    }


def write_bin(path, co, tri):
    with open(path, "wb") as fh:
        fh.write(b"CSMB")
        fh.write(struct.pack("<III", 1, len(co) // 3, len(tri) // 3))
        fh.write(co.astype("<f4").tobytes())
        fh.write(tri.astype("<u4").tobytes())


def decimate(me, target):
    """Collapse-decimate a world-space mesh copy below `target` triangles; returns a new mesh."""
    tmp = bpy.data.objects.new("codesculpt_decimate_tmp", me)
    bpy.context.scene.collection.objects.link(tmp)
    md = tmp.modifiers.new("codesculpt_decimate", "DECIMATE")
    me.calc_loop_triangles()
    ratio = max(0.0001, min(1.0, 0.97 * target / max(1, len(me.loop_triangles))))
    out = None
    for _ in range(4):
        md.ratio = ratio
        dg = bpy.context.evaluated_depsgraph_get()
        dg.update()
        if out is not None:
            bpy.data.meshes.remove(out)
        out = bpy.data.meshes.new_from_object(tmp.evaluated_get(dg))
        out.calc_loop_triangles()
        if len(out.loop_triangles) <= target:
            break
        ratio *= 0.9 * target / max(1, len(out.loop_triangles))
    bpy.data.objects.remove(tmp)
    return out


def evaluated(obj_eval, matrix, index):
    """Write obj_<index>.bin from an evaluated object; returns its stats dict (or an error)."""
    me = bpy.data.meshes.new_from_object(obj_eval)
    try:
        me.transform(matrix)
        co, tri = mesh_arrays(me)
        info = stats(co, tri)
        if MAX_FACES > 0 and info["tris"] > MAX_FACES:
            small = decimate(me, MAX_FACES)
            try:
                co, tri = mesh_arrays(small)
            finally:
                bpy.data.meshes.remove(small)
            info["decimated"] = stats(co, tri)
        name = "obj_%d.bin" % index
        write_bin(os.path.join(OUT_DIR, name), co, tri)
        info["bin"] = name
        return info
    finally:
        if me is not None and me.name in bpy.data.meshes:
            bpy.data.meshes.remove(me)


def object_entry(obj, paths, scene_coll):
    coll = None
    for c in obj.users_collection:
        if c == scene_coll:
            coll = []
            break
        if c.name in paths:
            coll = paths[c.name]
            break
    return {
        "name": obj.name,
        "type": obj.type,
        "visible": bool(obj.visible_get()),
        "hide_render": bool(obj.hide_render),
        "display_type": obj.display_type,
        "instance": False,
        "collection": coll or [],
        "matrix_world": matrix_rows(obj.matrix_world),
        "materials": [material_info(s.material) for s in obj.material_slots],
        "modifiers": [modifier_info(m) for m in obj.modifiers] if hasattr(obj, "modifiers") else [],
        "base_mesh": base_mesh(obj),
        "base_counts": [len(obj.data.vertices), len(obj.data.polygons)] if obj.type == "MESH" and obj.data else None,
        "eval": None,
    }


def main():
    if np is None:
        raise RuntimeError("this Blender has no numpy; CodeSculpt needs Blender 2.83 or newer")
    os.makedirs(OUT_DIR, exist_ok=True)
    scene = bpy.context.scene
    unit = scene.unit_settings
    paths = collection_paths(scene)
    entries, by_name, skipped = [], {}, {}
    for obj in scene.objects:
        if obj.type not in GEOM_TYPES:
            skipped[obj.type] = skipped.get(obj.type, 0) + 1
            continue
        e = object_entry(obj, paths, scene.collection)
        by_name[obj.name] = e
        entries.append(e)

    dg = bpy.context.evaluated_depsgraph_get()
    counter = 0
    for inst in dg.object_instances:
        ob = inst.object
        if getattr(ob, "type", None) not in GEOM_TYPES:
            continue
        own = False
        try:
            own = inst.is_instance and inst.parent is not None and inst.parent.original == ob.original
            if inst.is_instance and not own:
                orig = ob.original
                parent = inst.parent.original.name if inst.parent is not None else ""
                e = object_entry(orig, paths, scene.collection)
                e["name"] = "%s.%s" % (parent, orig.name) if parent else orig.name
                e["instance"] = True
                e["visible"] = True
                e["matrix_world"] = matrix_rows(inst.matrix_world)
                if inst.parent is not None:
                    e["collection"] = by_name.get(inst.parent.original.name, {}).get("collection", e["collection"])
                entries.append(e)
                e["eval"] = evaluated(ob, inst.matrix_world.copy(), counter)
            else:
                # a plain object, or an object's own geometry handed out as an instance of itself
                # (curves and text in Blender 3+): one evaluated mesh per object
                e = by_name.get(ob.original.name)
                if e is None or not e["visible"] or (e["eval"] is not None and e["eval"].get("tris", 0) > 0):
                    continue
                e["eval"] = evaluated(ob, (inst.matrix_world if own else ob.matrix_world).copy(), counter)
        except Exception as exc:  # one broken object must not hide the rest
            if inst.is_instance and not own:
                continue
            e = by_name.get(ob.original.name)
            if e is not None:
                e["error"] = "%s: %s" % (type(exc).__name__, exc)
        counter += 1

    out = {
        "format": 1,
        "blender": bpy.app.version_string,
        "file": os.path.basename(bpy.data.filepath),
        "unit": {
            "system": unit.system,
            "scale_length": float(unit.scale_length),
            "length_unit": getattr(unit, "length_unit", ""),
        },
        "objects": entries,
        "skipped": skipped,
    }
    with open(os.path.join(OUT_DIR, "scene.json"), "w", encoding="utf-8") as fh:
        json.dump(out, fh)


main()
