import bpy, math
from mathutils import Vector

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=MODEL_GLB)
s = bpy.context.scene
s.render.resolution_x, s.render.resolution_y, s.render.resolution_percentage = W, H, 100
meshes = [o for o in s.objects if o.type == 'MESH']
pts = [o.matrix_world @ v.co for o in meshes for v in o.data.vertices]
lo = Vector([min(p[i] for p in pts) for i in range(3)])
hi = Vector([max(p[i] for p in pts) for i in range(3)])
mid = (lo + hi) / 2

# turntable: parent the parts to an empty that turns once over the frames
pivot = bpy.data.objects.new("pivot", None)
s.collection.objects.link(pivot)
pivot.location = (mid.x, mid.y, 0)
for o in meshes:
    o.parent = pivot
    o.matrix_parent_inverse = pivot.matrix_world.inverted()
pivot.driver_add("rotation_euler", 2).driver.expression = f"(frame - 1) * 2 * pi / {FRAMES}"
s.frame_start, s.frame_end, s.render.fps = 1, FRAMES, FPS

# helper: camera that frames the part at every angle, plus the studio set for the path tracer
r = max(math.hypot(p.x - mid.x, p.y - mid.y) for p in pts)
ring = [(mid.x + r * math.cos(a / 8 * math.pi), mid.y + r * math.sin(a / 8 * math.pi), z) for a in range(16) for z in (lo.z, hi.z)]
cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
s.collection.objects.link(cam)
s.camera = cam
cam.data.sensor_fit = 'VERTICAL'
cam.data.angle_y = 2 * math.atan(math.tan(math.radians(14)) * 0.92)  # 8% margin while fitting
cam.rotation_euler = (-Vector((0.95, -1.25, 0.95))).to_track_quat('-Z', 'Y').to_euler()
cam.location = cam.camera_fit_coords(bpy.context.evaluated_depsgraph_get(), [c for p in ring for c in p])[0]
cam.data.angle_y = math.radians(28)
s.world = bpy.data.worlds.new("studio")
s.world.color = (0.9, 0.9, 0.93)
if ENGINE == 'CYCLES':
    bpy.ops.mesh.primitive_plane_add(size=(hi - lo).length * 30, location=(mid.x, mid.y, lo.z))
    floor = bpy.data.materials.new("floor")
    floor.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (0.74, 0.74, 0.76, 1)
    floor.node_tree.nodes["Principled BSDF"].inputs["Roughness"].default_value = 0.9
    bpy.context.object.data.materials.append(floor)
    s.world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.9, 0.9, 0.93, 1)
    key = bpy.data.objects.new("key", bpy.data.lights.new("key", 'SUN'))
    key.data.energy, key.data.angle = 3.0, math.radians(20)
    key.rotation_euler = Vector((-0.9, -0.7, 1.5)).to_track_quat('Z', 'Y').to_euler()
    s.collection.objects.link(key)
# end helper

s.render.engine = ENGINE
if ENGINE == 'CYCLES':
    s.cycles.device = 'CPU'
    s.cycles.samples = SPP
    s.cycles.use_adaptive_sampling = False
    s.cycles.max_bounces = 4
    s.cycles.use_denoising = True
    s.cycles.denoising_use_gpu = False
    s.render.use_persistent_data = True  # keep the BVH between frames
else:
    s.display.shading.color_type = 'MATERIAL'
    s.display.shading.show_object_outline = True
s.render.image_settings.color_mode = 'RGB'
s.render.filepath = FRAMES_DIR + "/f_"
bpy.ops.render.render(animation=True)
