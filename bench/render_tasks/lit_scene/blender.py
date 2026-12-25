import bpy, math
from mathutils import Vector

bpy.ops.wm.read_factory_settings(use_empty=True)
s = bpy.context.scene

def mat(name, color, metal=0.0, rough=0.5):
    m = bpy.data.materials.new(name)
    p = m.node_tree.nodes["Principled BSDF"]
    p.inputs["Base Color"].default_value = (*color, 1)
    p.inputs["Metallic"].default_value = metal
    p.inputs["Roughness"].default_value = rough
    bpy.context.object.data.materials.append(m)

def aim(o, at):
    o.rotation_euler = (Vector(at) - o.location).to_track_quat('-Z', 'Y').to_euler()

# parts (metres; colours are the linear values of codesculpt.sculpt's sRGB ones):
# stage, chrome ball, rounded red block, ceramic vase, gold ring
bpy.ops.mesh.primitive_cube_add(size=1, location=(0, 0, -0.006), scale=(0.32, 0.22, 0.012))
mat("stage", (0.263, 0.233, 0.196), rough=0.6)
bpy.ops.mesh.primitive_uv_sphere_add(radius=0.032, segments=64, ring_count=32, location=(-0.07, 0.025, 0.032))
bpy.ops.object.shade_smooth()
mat("chrome", (0.787, 0.787, 0.828), metal=1, rough=0.12)
bpy.ops.mesh.primitive_cube_add(size=0.056, location=(0.025, -0.02, 0.028))
bpy.context.object.modifiers.new("round", 'BEVEL').width, bpy.context.object.modifiers["round"].segments = 0.006, 4
mat("red", (0.523, 0.007, 0.005), rough=0.35)
bpy.ops.mesh.primitive_cylinder_add(radius=0.022, depth=0.09, vertices=64, location=(0.085, 0.045, 0.045))
bpy.ops.object.shade_auto_smooth()
mat("ceramic", (0.828, 0.787, 0.711), rough=0.2)
bpy.ops.mesh.primitive_torus_add(major_radius=0.028, minor_radius=0.008, major_segments=64, minor_segments=24, location=(-0.01, -0.07, 0.008))
bpy.ops.object.shade_smooth()
mat("gold", (1.0, 0.554, 0.095), metal=1, rough=0.25)

# camera: 30 degree vertical field of view
cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
s.collection.objects.link(cam)
s.camera = cam
cam.data.sensor_fit = 'VERTICAL'
cam.data.angle_y = math.radians(30)
cam.location = (0.26, -0.38, 0.21)
aim(cam, (0.01, 0, 0.035))

# key / fill / rim area lights, all aimed at the origin, on a dark grey world
for name, loc, size, power, color in [("key", (0.35, -0.3, 0.45), 0.25, 9, (1.0, 0.95, 0.88)),
                                      ("fill", (-0.45, -0.35, 0.2), 0.4, 2.5, (0.85, 0.9, 1.0)),
                                      ("rim", (-0.1, 0.45, 0.35), 0.15, 7, (1.0, 1.0, 1.0))]:
    light = bpy.data.lights.new(name, 'AREA')
    light.size, light.energy, light.color = size, power, color
    o = bpy.data.objects.new(name, light)
    s.collection.objects.link(o)
    o.location = loc
    aim(o, (0, 0, 0))
s.world = bpy.data.worlds.new("dark")
s.world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.03, 0.03, 0.03, 1)

s.render.engine = 'CYCLES'
s.cycles.device = 'CPU'
s.cycles.samples = SPP
s.cycles.use_adaptive_sampling = False
s.cycles.max_bounces = 4
s.cycles.use_denoising = DENOISE
s.cycles.denoising_use_gpu = False
s.render.resolution_x, s.render.resolution_y, s.render.resolution_percentage = W, H, 100
s.render.image_settings.color_mode = 'RGB'
s.render.filepath = OUT_PATH
bpy.ops.render.render(write_still=True)
