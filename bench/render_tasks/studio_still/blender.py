import bpy, math
from mathutils import Vector

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=MODEL_GLB)
s = bpy.context.scene
s.render.resolution_x, s.render.resolution_y, s.render.resolution_percentage = W, H, 100

# helper: studio set (floor, sky light, soft key light) and a camera that frames every vertex,
# which `.studio.png` does by itself
pts = [o.matrix_world @ v.co for o in s.objects if o.type == 'MESH' for v in o.data.vertices]
lo = Vector([min(p[i] for p in pts) for i in range(3)])
hi = Vector([max(p[i] for p in pts) for i in range(3)])
size = (hi - lo).length
bpy.ops.mesh.primitive_plane_add(size=size * 30, location=((lo.x + hi.x) / 2, (lo.y + hi.y) / 2, lo.z))
floor = bpy.data.materials.new("floor")
floor.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (0.74, 0.74, 0.76, 1)
floor.node_tree.nodes["Principled BSDF"].inputs["Roughness"].default_value = 0.9
bpy.context.object.data.materials.append(floor)
s.world = bpy.data.worlds.new("studio")
s.world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.9, 0.9, 0.93, 1)
key = bpy.data.objects.new("key", bpy.data.lights.new("key", 'SUN'))
key.data.energy, key.data.angle = 3.0, math.radians(20)
key.rotation_euler = Vector((-0.9, -0.7, 1.5)).to_track_quat('Z', 'Y').to_euler()
s.collection.objects.link(key)
cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
s.collection.objects.link(cam)
s.camera = cam
cam.data.sensor_fit = 'VERTICAL'
cam.data.angle_y = 2 * math.atan(math.tan(math.radians(14)) * 0.92)  # 8% margin while fitting
cam.rotation_euler = (-Vector((0.95, -1.25, 0.95))).to_track_quat('-Z', 'Y').to_euler()
cam.location = cam.camera_fit_coords(bpy.context.evaluated_depsgraph_get(), [c for p in pts for c in p])[0]
cam.data.angle_y = math.radians(28)
# end helper

s.render.engine = 'CYCLES'
s.cycles.device = 'CPU'
s.cycles.samples = SPP
s.cycles.use_adaptive_sampling = False
s.cycles.max_bounces = 4
s.cycles.use_denoising = DENOISE
s.cycles.denoising_use_gpu = False
s.render.image_settings.color_mode = 'RGB'
s.render.filepath = OUT_PATH
bpy.ops.render.render(write_still=True)
