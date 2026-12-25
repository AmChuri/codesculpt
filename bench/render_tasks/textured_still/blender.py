import bpy, math
from mathutils import Vector

bpy.ops.wm.read_factory_settings(use_empty=True)
s = bpy.context.scene

def aim(o, at):
    o.rotation_euler = (Vector(at) - o.location).to_track_quat('-Z', 'Y').to_euler()

# box-projected photo material: colour, roughness and bump maps, one tile per 40 mm
brick = bpy.data.materials.new("brick")
nt = brick.node_tree
bsdf = nt.nodes["Principled BSDF"]
coord = nt.nodes.new("ShaderNodeTexCoord")
mapping = nt.nodes.new("ShaderNodeMapping")
mapping.inputs["Scale"].default_value = (1 / 0.04,) * 3
nt.links.new(coord.outputs["Object"], mapping.inputs["Vector"])
def tex(file, colour=True):
    t = nt.nodes.new("ShaderNodeTexImage")
    t.image = bpy.data.images.load(TEX_DIR + "/" + file)
    t.image.colorspace_settings.name = 'sRGB' if colour else 'Non-Color'
    t.projection, t.projection_blend = 'BOX', 0.2
    nt.links.new(mapping.outputs["Vector"], t.inputs["Vector"])
    return t
nt.links.new(tex("brick.png").outputs["Color"], bsdf.inputs["Base Color"])
nt.links.new(tex("brick_rough.png", False).outputs["Color"], bsdf.inputs["Roughness"])
bump = nt.nodes.new("ShaderNodeBump")
bump.inputs["Distance"].default_value = 0.002
nt.links.new(tex("brick_bump.png", False).outputs["Color"], bump.inputs["Height"])
nt.links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

# parts (metres): grey floor, brick crate, brick column
bpy.ops.mesh.primitive_cube_add(size=1, location=(0, 0, -0.002), scale=(0.4, 0.3, 0.004))
floor = bpy.data.materials.new("floor")
floor.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (0.319, 0.319, 0.319, 1)  # sRGB 0.6
floor.node_tree.nodes["Principled BSDF"].inputs["Roughness"].default_value = 0.8
bpy.context.object.data.materials.append(floor)
bpy.ops.mesh.primitive_cube_add(size=0.07, location=(-0.04, 0, 0.035))
bpy.context.object.data.materials.append(brick)
bpy.ops.mesh.primitive_cylinder_add(radius=0.028, depth=0.11, vertices=64, location=(0.05, 0.02, 0.055))
bpy.ops.object.shade_auto_smooth()
bpy.context.object.data.materials.append(brick)

# camera (30 degree vertical field of view), one soft key light, grey world
cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
s.collection.objects.link(cam)
s.camera = cam
cam.data.sensor_fit = 'VERTICAL'
cam.data.angle_y = math.radians(30)
cam.location = (0.25, -0.33, 0.2)
aim(cam, (0.005, 0.005, 0.045))
key = bpy.data.objects.new("key", bpy.data.lights.new("key", 'AREA'))
key.data.size, key.data.energy = 0.2, 5
s.collection.objects.link(key)
key.location = (0.25, -0.15, 0.3)
aim(key, (0, 0, 0))
s.world = bpy.data.worlds.new("grey")
s.world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.12, 0.12, 0.12, 1)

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
