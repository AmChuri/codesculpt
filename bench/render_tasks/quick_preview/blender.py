import bpy
from mathutils import Vector

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=MODEL_GLB)
s = bpy.context.scene
s.render.resolution_x = s.render.resolution_y = SIZE
s.render.resolution_percentage = 100

# helper: orthographic iso camera that frames every vertex, which `--view iso` does by itself
pts = [c for o in s.objects if o.type == 'MESH' for v in o.data.vertices for c in o.matrix_world @ v.co]
cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
s.collection.objects.link(cam)
s.camera = cam
cam.data.type = 'ORTHO'
cam.rotation_euler = Vector((-1, 1, -0.78)).to_track_quat('-Z', 'Y').to_euler()
cam.location, cam.data.ortho_scale = cam.camera_fit_coords(bpy.context.evaluated_depsgraph_get(), pts)
cam.data.ortho_scale *= 1.1
# end helper

s.render.engine = ENGINE
s.world = bpy.data.worlds.new("sky")
s.world.color = (0.9, 0.9, 0.93)  # Workbench background
if ENGINE == 'BLENDER_WORKBENCH':
    s.display.shading.color_type = 'MATERIAL'
    s.display.shading.show_object_outline = True
else:  # EEVEE needs lights: grey sky + a sun
    s.eevee.taa_render_samples = 16
    s.world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.8, 0.8, 0.82, 1)
    sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", 'SUN'))
    sun.rotation_euler = Vector((-0.9, -0.7, 1.5)).to_track_quat('Z', 'Y').to_euler()
    s.collection.objects.link(sun)
s.render.image_settings.color_mode = 'RGB'
s.render.filepath = OUT_PATH
bpy.ops.render.render(write_still=True)
