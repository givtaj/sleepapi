"""Original SleepAPI scene elements. Render with Blender 5 in background mode:
blender -b -t 4 --python site/art/render.py
"""
import math
from pathlib import Path

import bpy
from mathutils import Vector

OUT = Path(__file__).resolve().parents[1] / "dist"
pi = math.pi
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.engine = 'CYCLES'
scene.cycles.samples = 16
scene.cycles.max_bounces = 5
scene.cycles.use_denoising = True
scene.world = bpy.data.worlds.new("Studio")
scene.world.color = (.035, .031, .03)
scene.render.film_transparent = True
scene.render.image_settings.file_format = "WEBP"
scene.render.image_settings.color_mode = 'RGBA'
scene.render.image_settings.quality = 94
scene.view_settings.view_transform = "AgX"
scene.view_settings.look = "AgX - Medium High Contrast"
scene.render.resolution_percentage = 100

def material(name, color, metal=0, rough=.35, glow=0, glass=0):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    shader = mat.node_tree.nodes.get("Principled BSDF")
    for key, value in {
        "Base Color": (*color, 1), "Metallic": metal, "Roughness": rough,
        "Emission Color": (*color, 1), "Emission Strength": glow,
        "Transmission Weight": glass, "Coat Weight": 0 if name == "Ceramic" else .28,
    }.items():
        shader.inputs[key].default_value = value
    return mat

def item(data, mat=None, parent=None, location=(0, 0, 0)):
    obj = bpy.data.objects.new(data.name if data else "Pivot", data)
    scene.collection.objects.link(obj)
    obj.location = location
    if mat:
        data.materials.append(mat)
    if parent:
        obj.parent = parent
    return obj

def block(parent, xy, z, h, bevel, mat):
    n = len(xy)
    mesh = bpy.data.meshes.new(mat.name)
    mesh.from_pydata([(x, y, z + dz) for dz in (-h/2, h/2) for x, y in xy], [],
                     [list(reversed(range(n))), list(range(n, 2*n))] +
                     [(i, (i+1)%n, (i+1)%n+n, i+n) for i in range(n)])
    mesh.update()
    obj = item(mesh, mat, parent)
    edge = obj.modifiers.new("Machined edges", 'BEVEL')
    edge.width = bevel
    edge.segments = 5
    edge.use_clamp_overlap = False
    edge.angle_limit = .36
    for face in mesh.polygons:
        face.use_smooth = True
    obj.modifiers.new('Normals', 'WEIGHTED_NORMAL').keep_sharp = True

def rounded(w, d, r):
    return [(sx*(w/2-r)+r*math.cos(a), sy*(d/2-r)+r*math.sin(a))
            for k, (sx, sy) in enumerate(((1,1),(-1,1),(-1,-1),(1,-1)))
            for i in range(13) for a in [(k+i/12)*pi/2]]

def tube(parent, points, radius, mat, closed=False):
    data = bpy.data.curves.new(mat.name, 'CURVE')
    data.dimensions = '3D'
    data.bevel_depth = radius
    data.bevel_resolution = 4
    path = data.splines.new('POLY')
    path.points.add(len(points)-1)
    for p, xyz in zip(path.points, points):
        p.co = (*xyz, 1)
    path.use_cyclic_u = closed
    item(data, mat, parent)

def aim(obj, target=(0,0,0)):
    obj.rotation_euler = (Vector(target)-obj.location).to_track_quat('-Z','Y').to_euler()

def lamp(location, power, color, width, height):
    data = bpy.data.lights.new("Softbox", 'AREA')
    data.energy, data.color, data.shape = power, color, 'RECTANGLE'
    data.size, data.size_y = width, height
    aim(item(data, location=location))

def render(name, width, height, span, point):
    cam = bpy.data.cameras.new("Camera")
    scene.camera = item(cam, location=point)
    aim(scene.camera)
    cam.type, cam.ortho_scale = 'ORTHO', span
    scene.render.resolution_x, scene.render.resolution_y = width, height
    scene.render.filepath = str(OUT / (name + ".webp"))
    bpy.ops.render.render(write_still=True)
    for obj in list(scene.objects):
        bpy.data.objects.remove(obj, do_unlink=True)

metal = material("Graphite", (.035,.036,.042), .78, .28)
face = material("Ceramic", (.02,.021,.023), .65, .49)
gap = material("Carbon", (.004,.004,.006), .35)
rail = material("Titanium", (.21,.17,.15), .92, .21)
amber = material("Amber", (1,.095,.006), .3, .21, 3.3)
white = material("LED", (1,.36,.078), .13, .2, 8)
copper = material("Copper", (.45,.133,.026), .8, .26)

def cloud():
    # Outline the union of a bar and four lobes.
    from math import cos, sin, radians
    result = []
    for x,y,r,start,end in ((.33,-.073,.172,-90,105),(.167,.074,.186,41,98),
                            (-.063,.059,.26,32,175),(-.302,-.052,.193,83,270)):
        for i in range(33):
            t = radians(start+(end-start)*i/32)
            result.append((x + r*cos(t), y + r*sin(t)))
    return result

for side in [-1, 1]:
    pivot = item(None, location=(side*2.7,0,0))
    pivot.rotation_euler.z = -side * .54
    # Finely separated layers, illuminated gasket and recessed top.
    for z, size, height, bevel, mat in (
            (-.465,1.81,.12,.038,gap),(-.39,1.94,.13,.035,metal),
            (-.313,1.9,.024,.009,rail),(-.27,1.83,.07,.012,gap),
            (-.18,1.97,.146,.034,metal),(-.107,1.91,.042,.011,rail),
            (-.06,1.82,.075,.016,gap),(-.018,1.86,.025,.009,amber),
            (.115,1.98,.232,.038,metal),(.241,1.9,.025,.009,rail),
            (.281,1.93,.058,.019,gap),(.39,2,.19,.04,metal),
            (.487,1.89,.016,.006,face)):
        block(pivot, rounded(size,size,.18), z,height,bevel,mat)
    for z, width, radius, mat in ((.499,1.815,.007,rail),(.499,1.77,.004,copper),
                                  (-.02,1.879,.011,white),(-.296,1.86,.007,copper)):
        tube(pivot, [(x,y,z) for x,y in rounded(width,width,.15)], radius, mat, True)
    for i in range(16):
        x = -.76 + .055*i
        tube(pivot, [(x,-.993,.063),(x,-.993,.164)],.013,gap)
        tube(pivot, [(side*.993,x,.063),(side*.993,x,.164)],.013,gap)
    for i in range(3):
        x = .48+i*.117
        tube(pivot, [(x,-.994,.116),(x+.045,-.994,.116)],.019,white if i==0 else amber)
    for x in (-.77,.77):
        for y in (-.77,.77):
            tube(pivot,[(x,y,.499),(x,y,.506)],.03,rail)
            tube(pivot,[(x-.02,y,.507),(x+.02,y,.507)],.006,gap)
    paths = [[(-.38,.29),(-.09,0),(-.38,-.29)],[(0,-.29),(.418,-.29)]] if side<0 else [cloud()]
    for path in paths:
        for z,r,mat in [(.48,.068,gap),(.518,.052,amber),(.547,.04,white)]:
            tube(pivot,[(x,y,z) for x,y in path],r,mat,side>0)

lamp((0,2,2),95,(1,.19,.035),2,3)
lamp((0,4,.9),135,(1,.35,.085),8,.25)
lamp((-6,-3,4),350,(1,.85,.77),2,4)
lamp((6,2,3),470,(1,.88,.79),1,4)
lamp((1,-4,5),170,(.92,.93,1),6,1)
lamp((-5,3,2),120,(1,.31,.06),2,.35)
render("terminals", 2000, 560, 10, (0,-15,8.5))

# A folded, backlit envelope, modeled face up then tilted toward camera.
pivot = item(None)
pivot.rotation_euler = (1.16, -.22, -.46)
scene.view_settings.look = "None"
scene.view_settings.view_transform = "Standard"
scene.view_settings.exposure = -1.6
resin = material("Tangerine resin", (.68,.048,.002), .42, .16, 1, .32)
fold = material("Fold", (.85,.08,.008), .48, .21, 1, .24)
edge = material("Optical edge", (1,.31,.04), .2, .12, 6)
frame = material("Glass", (1,.14,.012), .22, .125, .32, .72)
block(pivot,rounded(3.21,2.18,.216),0,.29,.078,frame)
block(pivot,rounded(3.09,2.07,.15),.14,.056,.021,amber)
for z in (-.094,.088):
    tube(pivot,[(x,y,z) for x,y in rounded(3.21,2.18,.216)],.018,edge, True)
for side in (-1,1):
    xy = [(1.48,-.77),(.51,-.067),(1.48,.642)]
    block(pivot,[(side*x,y) for x,y in (xy if side<0 else reversed(xy))],.205,.132,.047,resin)
block(pivot,[(-1.37,-.92),(1.37,-.92),(.42,-.145),(.11,-.365),(-.11,-.365),(-.42,-.145)],.214,.134,.052,resin)
block(pivot,[(-1.422,.794),(-.091,-.212),(.091,-.212),(1.422,.794),(1.35,.942),(-1.35,.942)],.282,.162,.065,fold)
tube(pivot,[(-1.43,.731,.222),(-.085,-.286,.222),(.085,-.286,.222),(1.43,.731,.222)],.032,white)
for side in (-1,1):
    tube(pivot,[(side*1.438,-.825,.21),(side*.464,-.119,.21)],.024,edge)
lamp((-3.9,-4,4.4),165,(1,.79,.64),3,3)
lamp((-1.2,-4,4.7),280,(1,.82,.59),1.2,3.8)
lamp((4,2,5),140,(1,.41,.11),4,2)
lamp((-3,2,-1),65,(1,.19,.012),1,3)
lamp((1,-4,-3),80,(1,.28,.09),5,.4)
render("envelope", 744, 600, 3.72, (0,-12,0))
