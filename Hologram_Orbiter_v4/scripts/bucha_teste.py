#!/usr/bin/env python3
"""Bucha cilíndrica furada Ø5,85 x Ø4,03 x 6,1 mm (STL + G-code PLA/ABS para a Ender-3 V3 KE).

    python3 scripts/bucha_teste.py               # PLA 210/60 °C (padrão)
    python3 scripts/bucha_teste.py --material ABS

Saídas em teste_impresso/ (fora de fabricacao/, que o build republica inteira):
- B01_bucha_5.85x4.03x6.1.stl      peça nominal
- B01_bucha_<MAT>_Creality.gcode   4 cópias lado a lado, furo modelado em degraus

A parede tem só 0,91 mm (dois filetes de ~0,45 mm). Furo vertical impresso sai ~0,2 mm menor que o
modelado (mesma regra do r01_placa_teste.py), então as 4 cópias variam só o furo modelado:
    X-22,5: Ø4,03 (nominal)   X-7,5: Ø4,13   X+7,5: Ø4,23   X+22,5: Ø4,33
O Ø externo fica sempre 5,85. Meça e escolha a que encaixar; as cópias também alongam o tempo
de camada (peça minúscula derrete se a camada for rápida demais).
"""

from __future__ import annotations

import argparse
import math
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = ROOT / "teste_impresso"
NAME = "B01_bucha"

D_OUT, D_IN, HEIGHT = 5.85, 4.03, 6.1
HOLE_STEPS = [0.0, 0.10, 0.20, 0.30]  # acréscimo no Ø do furo modelado, por cópia
PITCH = 15.0

# Ender-3 V3 KE: mesa 220 x 220, peça no centro
BED_X0, BED_Y0 = 110.0, 110.0
MATERIAL = "PLA"
NOZZLE_T, BED_T = 210, 60
FAN = 255  # PLA 100 % (ABS: 15 %), a partir da 3a camada
FIL_A = math.pi * (1.75 / 2) ** 2
H1, H = 0.3, 0.2  # 0,3 + 29 x 0,2 = 6,1
BRIM_LOOPS, BRIM_W = 7, 0.45
RETRACT, RETRACT_F = 0.8, 2400
V_L1, V_WALL, V_MIN, V_TRAVEL = 15, 20, 6, 150
MIN_LAYER_T = 12.0  # s


def layer_zs() -> list[float]:
    n = round((HEIGHT - H1) / H)
    zs = [H1 + H * k for k in range(n + 1)]
    assert abs(zs[-1] - HEIGHT) < 1e-6, zs[-1]
    return zs


def area(w: float, h: float) -> float:
    """Seção do filete (modelo Slic3r: retângulo com pontas arredondadas)."""
    return (w - h) * h + math.pi * (h / 2) ** 2


def circle(cx: float, cy: float, r: float, start: float) -> list[tuple[float, float]]:
    n = max(96, int(2 * math.pi * r / 0.15))
    return [(cx + r * math.cos(start + 2 * math.pi * k / n), cy + r * math.sin(start + 2 * math.pi * k / n))
            for k in range(n)]


class GCode:
    def __init__(self) -> None:
        self.lines: list[str] = []
        self.x = self.y = 0.0
        self.e_total = 0.0
        self.time = 0.0

    def emit(self, s: str) -> None:
        self.lines.append(s)

    def travel(self, x: float, y: float) -> None:
        d = math.hypot(x - self.x, y - self.y)
        if d < 1e-6:
            return
        if d > 1.5:
            self.emit(f"G1 E-{RETRACT:.2f} F{RETRACT_F}")
        self.emit(f"G0 X{x + BED_X0:.3f} Y{y + BED_Y0:.3f} F{V_TRAVEL * 60}")
        if d > 1.5:
            self.emit(f"G1 E{RETRACT:.2f} F{RETRACT_F}")
            self.time += 2 * RETRACT / (RETRACT_F / 60)
        self.time += d / V_TRAVEL
        self.x, self.y = x, y

    def loop(self, pts, v: float, e_per_mm: float) -> None:
        self.travel(*pts[0])
        for x, y in pts[1:] + pts[:1]:
            d = math.hypot(x - self.x, y - self.y)
            e = d * e_per_mm
            self.emit(f"G1 X{x + BED_X0:.3f} Y{y + BED_Y0:.3f} E{e:.5f} F{v * 60:.0f}")
            self.e_total += e
            self.time += d / v
            self.x, self.y = x, y


def copies() -> list[tuple[float, float]]:
    """(centro X, Ø do furo modelado) de cada cópia."""
    n = len(HOLE_STEPS)
    return [((k - (n - 1) / 2) * PITCH, D_IN + s) for k, s in enumerate(HOLE_STEPS)]


def wall_loops(d_hole: float) -> list[tuple[float, float]]:
    """Dois filetes que preenchem a parede: (raio da linha de centro, largura)."""
    r_in, r_out = d_hole / 2, D_OUT / 2
    w = (r_out - r_in) / 2
    return [(r_in + w / 2, w), (r_out - w / 2, w)]


def build_gcode() -> GCode:
    gc = GCode()
    zs = layer_zs()
    gc.emit(f"; {NAME} — bucha Ø{D_OUT} x Ø{D_IN} x {HEIGHT} mm, 4 copias")
    gc.emit("; Gerado por Hologram_Orbiter_v4/scripts/bucha_teste.py")
    gc.emit(f"; {MATERIAL} {NOZZLE_T}/{BED_T} C, bico 0.4, camada {H1}+{len(zs) - 1}x{H}, 2 paredes (macica), brim 3 mm")
    for cx, dh in copies():
        gc.emit(f";   copia X{cx + BED_X0:.1f}: furo modelado {dh:.2f} mm")
    gc.emit("G90")
    gc.emit("M83")
    gc.emit(f"M140 S{BED_T}")
    gc.emit("M104 S170")
    gc.emit("G28")
    gc.emit(f"M190 S{BED_T}")
    gc.emit(f"M109 S{NOZZLE_T}")
    gc.emit("M107")
    gc.emit("G92 E0")
    gc.emit("; linha de purga")
    gc.emit("G0 Z5 F600")
    gc.emit(f"G0 X20 Y30 F{V_TRAVEL * 60}")
    gc.emit("G0 Z0.3 F600")
    gc.emit("G1 X20 Y130 E8 F1200")
    gc.emit("G1 X20.5 Y130 F1200")
    gc.emit("G1 X20.5 Y40 E7 F1200")
    gc.x, gc.y = 20.5 - BED_X0, 40 - BED_Y0
    gc.time += 190 / 20

    prev_z = 0.0
    for i, z in enumerate(zs):
        h = z - prev_z
        prev_z = z
        first = i == 0
        gc.emit(f";LAYER:{i}")
        gc.emit(f"G0 Z{z:.3f} F600")
        if i == 2:
            gc.emit(f"M106 S{FAN}")
        if first:
            gc.emit(";TYPE:SKIRT")
            for cx, _ in copies():
                for k in reversed(range(BRIM_LOOPS)):
                    r = D_OUT / 2 + BRIM_W / 2 + k * (BRIM_W - h * (1 - math.pi / 4))
                    gc.loop(circle(cx, 0, r, math.pi / 2), V_L1, area(BRIM_W, h) / FIL_A)

        # velocidade: respeita o tempo mínimo de camada
        length = sum(2 * math.pi * r for _, dh in copies() for r, _ in wall_loops(dh))
        v = V_L1 if first else max(V_MIN, min(V_WALL, length / MIN_LAYER_T))
        gc.emit(";TYPE:WALL-OUTER")
        seam = math.radians(90 + 37 * i)  # costura girando, sem cicatriz vertical
        order = copies() if i % 2 == 0 else list(reversed(copies()))
        for cx, dh in order:
            for r, w in wall_loops(dh):  # de dentro para fora
                gc.loop(circle(cx, 0, r, seam), v, area(w, h) / FIL_A)

    gc.emit("; fim")
    gc.emit(f"G1 E-{RETRACT:.2f} F{RETRACT_F}")
    gc.emit("M107")
    gc.emit(f"G0 Z{prev_z + 10:.1f} F600")
    gc.emit(f"G0 X{BED_X0:.0f} Y200 F{V_TRAVEL * 60}")
    gc.emit("M104 S0")
    gc.emit("M140 S0")
    gc.emit("M84")
    return gc


def write_stl(path: Path, n: int = 128) -> None:
    ro, ri, hz = D_OUT / 2, D_IN / 2, HEIGHT
    tris = []
    for k in range(n):
        a0, a1 = 2 * math.pi * k / n, 2 * math.pi * (k + 1) / n
        o0, o1 = (ro * math.cos(a0), ro * math.sin(a0)), (ro * math.cos(a1), ro * math.sin(a1))
        i0, i1 = (ri * math.cos(a0), ri * math.sin(a0)), (ri * math.cos(a1), ri * math.sin(a1))
        am = (a0 + a1) / 2
        out_n, in_n = (math.cos(am), math.sin(am), 0), (-math.cos(am), -math.sin(am), 0)
        tris += [(out_n, (*o0, 0), (*o1, 0), (*o1, hz)), (out_n, (*o0, 0), (*o1, hz), (*o0, hz))]
        tris += [(in_n, (*i1, 0), (*i0, 0), (*i0, hz)), (in_n, (*i1, 0), (*i0, hz), (*i1, hz))]
        tris += [((0, 0, 1), (*o0, hz), (*o1, hz), (*i1, hz)), ((0, 0, 1), (*o0, hz), (*i1, hz), (*i0, hz))]
        tris += [((0, 0, -1), (*o0, 0), (*i1, 0), (*o1, 0)), ((0, 0, -1), (*o0, 0), (*i0, 0), (*i1, 0))]
    with path.open("wb") as f:
        f.write(f"{NAME} {D_OUT}x{D_IN}x{HEIGHT} mm".encode().ljust(80, b" "))
        f.write(struct.pack("<I", len(tris)))
        for t in tris:
            f.write(struct.pack("<12fH", *t[0], *t[1], *t[2], *t[3], 0))


def verify(gc: GCode) -> list[str]:
    errs = []
    xs, ys = [], []
    for ln in gc.lines:
        if ln.startswith(("G0 X", "G1 X")):
            p = dict((t[0], float(t[1:])) for t in ln.split()[1:] if t[0] in "XY")
            xs.append(p["X"]); ys.append(p["Y"])
    if min(xs) < 5 or max(xs) > 215 or min(ys) < 5 or max(ys) > 215:
        errs.append(f"fora da mesa: X {min(xs)}-{max(xs)}, Y {min(ys)}-{max(ys)}")
    for _, dh in copies():
        (r1, w1), (r2, w2) = wall_loops(dh)
        if not (r1 - w1 / 2 - dh / 2 > -1e-9 and abs((r2 + w2 / 2) - D_OUT / 2) < 1e-9):
            errs.append(f"parede errada no furo {dh}")
        if not 0.3 <= w1 <= 0.5:
            errs.append(f"largura de filete {w1:.3f} fora de 0,3-0,5 mm")
    return errs


def main() -> None:
    global MATERIAL, NOZZLE_T, BED_T, FAN
    ap = argparse.ArgumentParser()
    ap.add_argument("--material", choices=["PLA", "ABS"], default="PLA")
    if ap.parse_args().material == "ABS":
        MATERIAL, NOZZLE_T, BED_T, FAN = "ABS", 250, 100, 38
    OUT_DIR.mkdir(exist_ok=True)
    stl = OUT_DIR / f"{NAME}_{D_OUT}x{D_IN}x{HEIGHT}.stl"
    write_stl(stl)
    gc = build_gcode()
    errs = verify(gc)
    if errs:
        raise SystemExit("\n".join(errs))
    mass = gc.e_total * FIL_A / 1000 * (1.24 if MATERIAL == "PLA" else 1.04)
    gc.lines.insert(3 + len(HOLE_STEPS), f"; filamento ~{gc.e_total / 1000:.2f} m ({mass:.1f} g {MATERIAL}), tempo estimado ~{gc.time / 60:.0f} min")
    out = OUT_DIR / f"{NAME}_{MATERIAL}_Creality.gcode"
    out.write_text("\n".join(gc.lines) + "\n", encoding="utf-8")
    print(f"STL: {stl}")
    print(f"G-code: {out} — {len(gc.lines)} linhas, {gc.e_total / 1000:.2f} m, {mass:.1f} g, ~{gc.time / 60:.0f} min")
    for cx, dh in copies():
        (r1, w1), _ = wall_loops(dh)
        print(f"  copia X{cx + BED_X0:.1f}: furo {dh:.2f}, filetes {w1:.3f} mm")


if __name__ == "__main__":
    main()
