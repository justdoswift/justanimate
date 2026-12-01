"""把一段走路动作重定向到 RigAnything 产出的骨架上，渲染成对齐用的原始帧。

用法：
  blender -b --factory-startup --python scripts/blender/retarget_walk.py -- \\
      <rig.glb> <source.glb> <out_prefix> [--view side] [--frames 8] [--action walk]

产物是 `<out_prefix>_00.png … _NN.png`，512²、透明底、正交相机、整周期均匀采样。
再交给 `ja-frames` 做跨帧对齐和像素化。

要点（踩过的坑都在这里）：
- 位移增量必须只在「骨架空间」里算：delta = pose.matrix @ rest.matrix_local⁻¹，
  再套到目标静置矩阵上；只取朝向，位置沿用当前值。设完整矩阵会把子骨拽离父骨。
- 采样要覆盖整个循环（cycle = f1-f0+1，f1 与 f0 等价），否则循环接不上。
- 走路是前后摆腿，正面机位几乎看不出剪影变化，默认侧视。
"""

import argparse
import math
import sys

import bpy
from mathutils import Matrix, Vector

argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else sys.argv[-3:]
parser = argparse.ArgumentParser()
parser.add_argument("rig", help="目标骨架（RigAnything 输出的 *_rig.glb）")
parser.add_argument("source", help="动作来源（带 walk 动作的 glb）")
parser.add_argument("out_prefix", help="输出帧前缀")
parser.add_argument("--view", choices=("side", "front"), default="side")
parser.add_argument("--frames", type=int, default=8)
parser.add_argument("--action", default="walk")
parser.add_argument("--ortho", type=float, default=1.2, help="正交相机取景倍数，越小越紧")
args = parser.parse_args(argv)


def import_new(path):
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=path)
    return [o for o in bpy.data.objects if o not in before]


def rest_heads(arm):
    """各骨头的静置位置，归一化到「高 1、脚底 z=0、水平居中」。"""
    heads = {b.name: arm.matrix_world @ b.head_local for b in arm.data.bones}
    zs = [v.z for v in heads.values()]
    lo, hi = min(zs), max(zs)
    scale = 1.0 / max(hi - lo, 1e-6)
    cx = sum(v.x for v in heads.values()) / len(heads)
    cy = sum(v.y for v in heads.values()) / len(heads)
    return {
        k: Vector(((v.x - cx) * scale, (v.y - cy) * scale, (v.z - lo) * scale))
        for k, v in heads.items()
    }


def bone_depth(pb):
    d, p = 0, pb.parent
    while p:
        d += 1
        p = p.parent
    return d


bpy.ops.wm.read_factory_settings(use_empty=True)
target_objs = import_new(args.rig)
target = next(o for o in target_objs if o.type == "ARMATURE")
source_objs = import_new(args.source)
source = next(o for o in source_objs if o.type == "ARMATURE")

action = bpy.data.actions.get(args.action) or bpy.data.actions.get(args.action.capitalize())
if action is None:
    sys.exit(f"找不到动作 {args.action}，有的是：{[a.name for a in bpy.data.actions]}")
source.animation_data_create()
source.animation_data.action = action
f0, f1 = int(action.frame_range[0]), int(action.frame_range[1])

# 骨骼配对：归一化静置位置最近者胜，一对一
tgt_heads, src_heads = rest_heads(target), rest_heads(source)
pairs, used = [], set()
for name, pos in sorted(tgt_heads.items(), key=lambda kv: kv[1].z):
    for sname, spos in sorted(src_heads.items(), key=lambda kv: (pos - kv[1]).length):
        if sname not in used:
            pairs.append((name, sname))
            used.add(sname)
            break
print("pairs:", [(t, s.replace("mixamorig:", "")) for t, s in pairs])

bpy.context.view_layer.objects.active = target
bpy.ops.object.mode_set(mode="POSE")
for pb in target.pose.bones:
    pb.rotation_mode = "QUATERNION"
    pb.matrix_basis = Matrix.Identity(4)

depth = {pb.name: bone_depth(pb) for pb in target.pose.bones}
src_rest = {b.name: b.matrix_local for b in source.data.bones}
tgt_rest = {pb.name: pb.bone.matrix_local for pb in target.pose.bones}
# 父骨先算，子骨才拿得到正确的父级变换
ordered = sorted(pairs, key=lambda p: depth[p[0]])

for frame in range(f0, f1 + 1):
    bpy.context.scene.frame_set(frame)
    bpy.context.view_layer.update()
    for tname, sname in ordered:
        delta = source.pose.bones[sname].matrix @ src_rest[sname].inverted()
        want = delta @ tgt_rest[tname]
        want.translation = target.pose.bones[tname].matrix.translation
        target.pose.bones[tname].matrix = want
        bpy.context.view_layer.update()
    for tname, _ in pairs:
        pb = target.pose.bones[tname]
        pb.keyframe_insert("rotation_quaternion", frame=frame)
        if pb.parent is None:
            pb.keyframe_insert("location", frame=frame)
bpy.ops.object.mode_set(mode="OBJECT")

# 相机按整个静置模型的包围盒定，所有帧共用，天然没有推拉
skinned = [o for o in target_objs if o.type == "MESH" and len(o.vertex_groups) > 0]
mn = Vector((1e9,) * 3)
mx = Vector((-1e9,) * 3)
for mesh in skinned:
    for corner in mesh.bound_box:
        w = mesh.matrix_world @ Vector(corner)
        mn = Vector((min(mn[i], w[i]) for i in range(3)))
        mx = Vector((max(mx[i], w[i]) for i in range(3)))
center = (mn + mx) / 2
size = max((mx - mn)[i] for i in range(3))

cam_data = bpy.data.cameras.new("cam")
cam_data.type = "ORTHO"
cam_data.ortho_scale = size * args.ortho
cam = bpy.data.objects.new("cam", cam_data)
bpy.context.scene.collection.objects.link(cam)
if args.view == "front":
    cam.location = center + Vector((0, -size * 3, 0))
    cam.rotation_euler = (math.radians(90), 0, 0)
else:
    cam.location = center + Vector((size * 3, 0, 0))
    cam.rotation_euler = (math.radians(90), 0, math.radians(90))
bpy.context.scene.camera = cam

sun_data = bpy.data.lights.new("sun", type="SUN")
sun_data.energy = 4
sun = bpy.data.objects.new("sun", sun_data)
bpy.context.scene.collection.objects.link(sun)
sun.rotation_euler = (
    math.radians(60),
    0,
    math.radians(30) if args.view == "front" else math.radians(120),
)

scene = bpy.context.scene
scene.render.engine = "BLENDER_EEVEE"
scene.render.resolution_x = scene.render.resolution_y = 512
scene.render.film_transparent = True
scene.render.image_settings.color_mode = "RGBA"
scene.view_settings.view_transform = "Standard"
scene.world = bpy.data.worlds.new("w")
scene.world.use_nodes = True
scene.world.node_tree.nodes["Background"].inputs[0].default_value = (0.12, 0.12, 0.14, 1)
for o in source_objs:
    o.hide_render = True

n = args.frames
cycle = f1 - f0 + 1
picks = [f0 + round(i * cycle / n) for i in range(n)]
print("sample frames", picks, "cycle", cycle)
for i, frame in enumerate(picks):
    scene.frame_set(frame)
    scene.render.filepath = f"{args.out_prefix}_{i:02d}.png"
    bpy.ops.render.render(write_still=True)
    # 自检：目标腿骨相对静置的转角，应当和源动作逐帧一致
    bpy.context.view_layer.update()
    check = []
    for tname, sname in pairs:
        if "UpLeg" in sname:
            d = target.pose.bones[tname].matrix @ tgt_rest[tname].inverted()
            check.append(f"{sname.replace('mixamorig:', '')}={math.degrees(d.to_quaternion().angle):.1f}")
    print("  frame", frame, " ".join(check))
print("rendered", n, "frames ->", args.out_prefix)
