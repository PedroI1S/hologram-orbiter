"""Grade G01: berço em PLA para a placa principal (47,47 x 57,52 mm) sobre as mísulas da baia da aranha.

    /opt/homebrew/bin/blender -b --factory-startup --python grade_placa.py

Coordenadas do rotor (eixo na origem, Z = 0 no topo do cubo, braço 1 em +x); o STL sai transladado
para Z = 0 na mesa (o fundo da moldura, Z 28 no rotor, é o topo das mísulas).

- bolso 48,07 (x) x 58,12 (y): placa + 0,3 por lado, lado longo em y (como o pack de bateria embaixo);
- paredes 1,6 (externo 51,27 x 61,32), Z 28-33 no rotor;
- aba interna de 1,5 mm (margem livre da placa), Z 28-29,4: a face de baixo da placa fica em Z 29,4,
  2,4 mm acima do topo do pack (Z 27) — sobra para a solda de ~2 mm, que fica dentro do vão aberto;
- fundo aberto (passagem de fiação) + 4 rasgos de 8 mm nas paredes longas até a aba (y = ±22);
- 4 travas (y = ±12) nas paredes longas: braço de 8 mm, livre de Z 29,4 a 37, gancho de 0,5 mm com face
  de baixo em Z 31,1 (placa 1,6 + 0,1) e rampa de entrada até Z 33,6;
- 2 orelhas sobre as mísulas de az 110/290 com furo Ø2,4 para M2 no piloto Ø1,6 existente;
- os cantos de az 50/230 assentam nas outras duas mísulas; a peça é aparada em r 39,3 (baia r 40).
"""

from __future__ import annotations

import math
import sys
from pathlib import Path

import bmesh
import bpy

HERE = Path(__file__).resolve().parent

BOARD = (47.47, 57.52)
GAP = 0.30
WALL = 1.6
LEDGE = 1.5
Z0 = 28.0          # topo das mísulas = fundo da moldura
Z_PCB = 29.4       # face de baixo da placa
PCB = 1.6
Z_WALL = 33.0
CLIP_R = 39.3
SHELF_R = 36.5
SHELF_W = 7.0
TAB_T = 2.5
SCREW_D = 2.4
SNAP_Y = (-12.0, 12.0)
SNAP_W = 8.0
SNAP_SLOT = 0.8
SNAP_TOP = 37.0
HOOK = 0.5
WIRE_Y = (-22.0, 22.0)
WIRE_W = 8.0

px, py = BOARD[0] / 2 + GAP, BOARD[1] / 2 + GAP          # meio-bolso
ox, oy = px + WALL, py + WALL                             # meio-externo


def box(name, x, y, z):
    me = bpy.data.meshes.new(name)
    bm = bmesh.new()
    vs = [bm.verts.new((xx, yy, zz)) for zz in z for yy in y for xx in x]
    bmesh.ops.convex_hull(bm, input=vs)
    bm.to_mesh(me)
    bm.free()
    ob = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(ob)
    return ob


def prism_y(name, pts_xz, y0, y1):
    me = bpy.data.meshes.new(name)
    bm = bmesh.new()
    vs = [bm.verts.new((x, y, z)) for y in (y0, y1) for x, z in pts_xz]
    bmesh.ops.convex_hull(bm, input=vs)
    bm.to_mesh(me)
    bm.free()
    ob = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(ob)
    return ob


def cyl(name, r, x, y, z0, z1, n=96):
    me = bpy.data.meshes.new(name)
    bm = bmesh.new()
    vs = [bm.verts.new((x + r * math.cos(2 * math.pi * i / n), y + r * math.sin(2 * math.pi * i / n), z))
          for z in (z0, z1) for i in range(n)]
    bmesh.ops.convex_hull(bm, input=vs)
    bm.to_mesh(me)
    bm.free()
    ob = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(ob)
    return ob


def boolean(target, operand, op):
    m = target.modifiers.new("b", "BOOLEAN")
    m.operation = op
    m.solver = "EXACT"
    m.object = operand
    bpy.context.view_layer.objects.active = target
    bpy.ops.object.modifier_apply(modifier=m.name)
    bpy.data.objects.remove(operand, do_unlink=True)
    return target


def main():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    zb = Z0 - 1.0  # cortadores passam do fundo

    part = box("grade", (-ox, ox), (-oy, oy), (Z0, Z_WALL))
    # vão aberto (aba de 1,5) e bolso da placa
    boolean(part, box("vao", (-(px - LEDGE), px - LEDGE), (-(py - LEDGE), py - LEDGE), (zb, Z_WALL + 1)), "DIFFERENCE")
    boolean(part, box("bolso", (-px, px), (-py, py), (Z_PCB, Z_WALL + 1)), "DIFFERENCE")

    # orelhas sobre as mísulas de az 110 e 290
    ears = []
    for az in (110.0, 290.0):
        cx, cy = SHELF_R * math.cos(math.radians(az)), SHELF_R * math.sin(math.radians(az))
        s = 1 if cy > 0 else -1
        y_in, y_out = s * (oy - 1.0), s * (CLIP_R + 1)
        ears.append(((cx, cy), box(f"orelha{az:.0f}", (cx - SHELF_W / 2, cx + SHELF_W / 2),
                                   (min(y_in, y_out), max(y_in, y_out)), (Z0, Z0 + TAB_T))))
    for _, e in ears:
        boolean(part, e, "UNION")

    # braços das travas (sobem até SNAP_TOP) + gancho com rampa
    for sx in (-1, 1):
        for y in SNAP_Y:
            x_in, x_out = sx * px, sx * ox
            boolean(part, box("braco", (min(x_in, x_out), max(x_in, x_out)), (y - SNAP_W / 2, y + SNAP_W / 2),
                              (Z0, SNAP_TOP)), "UNION")
            hook = [(x_in + 0.05 * sx, Z_PCB + PCB + 0.1), (x_in - sx * HOOK, Z_PCB + PCB + 0.1),
                    (x_in - sx * HOOK, Z_PCB + PCB + 0.6), (x_in + 0.05 * sx, Z_PCB + PCB + 3.1)]
            boolean(part, prism_y("gancho", hook, y - SNAP_W / 2, y + SNAP_W / 2), "UNION")
            # fendas dos dois lados do braço, até a face de cima da aba
            for yy in (y - SNAP_W / 2 - SNAP_SLOT, y + SNAP_W / 2):
                boolean(part, box("fenda", (min(x_in, x_out) - 1, max(x_in, x_out) + 1), (yy, yy + SNAP_SLOT),
                                  (Z_PCB, SNAP_TOP + 1)), "DIFFERENCE")
    # rasgos de fiação nas paredes longas
    for sx in (-1, 1):
        for y in WIRE_Y:
            boolean(part, box("rasgo", (sx * px - 1, sx * ox + 1) if sx > 0 else (sx * ox - 1, sx * px + 1),
                              (y - WIRE_W / 2, y + WIRE_W / 2), (Z_PCB, Z_WALL + 1)), "DIFFERENCE")
    # furos M2 das orelhas
    for (cx, cy), _ in ears:
        boolean(part, cyl("furo", SCREW_D / 2, cx, cy, zb, Z0 + TAB_T + 1, 32), "DIFFERENCE")
    # aparo na parede da baia
    boolean(part, cyl("baia", CLIP_R, 0, 0, Z0 - 0.5, SNAP_TOP + 0.5, 256), "INTERSECT")

    part.location.z = -Z0
    bpy.context.view_layer.objects.active = part
    part.select_set(True)
    bpy.ops.object.transform_apply(location=True)
    out = HERE / "G01_grade_placa_PLA.stl"
    bpy.ops.wm.stl_export(filepath=str(out), export_selected_objects=True, ascii_format=False)
    me = part.data
    bm = bmesh.new()
    bm.from_mesh(me)
    nm = [e for e in bm.edges if not e.is_manifold]
    vol = bm.calc_volume()
    print(f"OK {out.name} verts={len(me.vertices)} non_manifold_edges={len(nm)} volume={vol:.1f} mm3 "
          f"massa_PLA~{vol * 1.24e-3:.2f} g")
    bm.free()


main()
