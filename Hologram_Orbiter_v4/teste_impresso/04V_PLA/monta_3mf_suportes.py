#!/usr/bin/env python3
"""Monta projetos 3MF do PrusaSlicer com os setores da 04V e forçadores de suporte só onde falta apoio.

    python3 -I monta_3mf_suportes.py

As regiões vieram da análise camada a camada do G-code sem suporte (unsup_N.jsonl, iguais nos 4 setores),
em coordenadas do STL congelado (X -99..99, Y 73..140, Z 0..79, teto na mesa):

- aba de grampo, Z 71,2: face da aba entre as mãos-francesas + contorno do furo Ø5 no meio da ponte;
- fundo do bolso de EVA do batente, Z 73,2 (vira teto na impressão invertida);
- parede da casca sobre as 2 janelas, Z 14,2.

Fora delas não há suporte: furos horizontais Ø3,4/Ø7, juntas, sextavados e o interior da casca ficam livres.
Gera um 3MF por setor (centrado na mesa) e as mesas A (1+2) e B (3+4), dois setores por mesa.
"""

from __future__ import annotations

import glob
import struct
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent

# (x0, x1, y0, y1, z0, z1) — bbox da região sem apoio com 1 mm de folga no plano; Z cobre a camada da saliência
ENFORCERS = {
    # aba em duas caixas: o canto X -79,5..-73,5 / Y < 118,5 é o furo horizontal Ø7 (acesso), que fica sem suporte
    "aba_grampo": (-93.0, -79.5, 113.0, 133.5, 70.0, 71.8),
    "aba_grampo_b": (-79.5, -73.5, 118.5, 133.5, 70.0, 71.8),
    "bolso_EVA": (62.0, 75.5, 98.0, 109.5, 72.0, 73.8),
    "janela_esq": (-75.0, -60.5, 95.0, 106.5, 13.0, 14.8),
    "janela_dir": (15.0, 31.5, 115.5, 122.0, 13.0, 14.8),
}
SECTOR_CENTER_Y = 106.5  # centro do bbox do setor em Y


def read_stl(path: Path):
    b = path.read_bytes()
    n = struct.unpack_from("<I", b, 80)[0]
    return [struct.unpack_from("<12f", b, 84 + 50 * i)[3:] for i in range(n)]


def box_tris(x0, x1, y0, y1, z0, z1):
    v = [(x0, y0, z0), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0), (x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)]
    faces = [(0, 2, 1), (0, 3, 2), (4, 5, 6), (4, 6, 7), (0, 1, 5), (0, 5, 4),
             (1, 2, 6), (1, 6, 5), (2, 3, 7), (2, 7, 6), (3, 0, 4), (3, 4, 7)]
    return [tuple(c for k in f for c in v[k]) for f in faces]


def mesh_xml(tri_groups):
    """Vértices compartilhados (dedup exato) e lista de (primeiro, último) triângulo de cada volume."""
    verts, vidx, tris, ranges = [], {}, [], []
    for tris_in in tri_groups:
        first = len(tris)
        for t in tris_in:
            ids = []
            for k in range(3):
                p = (round(t[3 * k], 5), round(t[3 * k + 1], 5), round(t[3 * k + 2], 5))
                if p not in vidx:
                    vidx[p] = len(verts)
                    verts.append(p)
                ids.append(vidx[p])
            tris.append(ids)
        ranges.append((first, len(tris) - 1))
    vx = "".join(f'<vertex x="{x}" y="{y}" z="{z}"/>' for x, y, z in verts)
    tx = "".join(f'<triangle v1="{a}" v2="{b}" v3="{c}"/>' for a, b, c in tris)
    return f"<mesh><vertices>{vx}</vertices><triangles>{tx}</triangles></mesh>", ranges


def write_3mf(out: Path, objects):
    """objects: lista de (nome, stl, dx, dy) — dx/dy = translação do setor na mesa."""
    res, build, cfg = [], [], []
    for oid, (name, stl, dx, dy) in enumerate(objects, start=1):
        groups = [read_stl(stl)] + [box_tris(*b) for b in ENFORCERS.values()]
        mesh, ranges = mesh_xml(groups)
        res.append(f'<object id="{oid}" type="model">{mesh}</object>')
        build.append(f'<item objectid="{oid}" transform="1 0 0 0 1 0 0 0 1 {dx} {dy} 0" printable="1"/>')
        vols = [f'<volume firstid="{ranges[0][0]}" lastid="{ranges[0][1]}">'
                f'<metadata type="volume" key="name" value="{name}"/>'
                '<metadata type="volume" key="volume_type" value="ModelPart"/></volume>']
        for (vname, _), (a, b) in zip(ENFORCERS.items(), ranges[1:]):
            vols.append(f'<volume firstid="{a}" lastid="{b}">'
                        f'<metadata type="volume" key="name" value="suporte_{vname}"/>'
                        '<metadata type="volume" key="volume_type" value="SupportEnforcer"/></volume>')
        cfg.append(f'<object id="{oid}" instances_count="1"><metadata type="object" key="name" value="{name}"/>'
                   + "".join(vols) + "</object>")
    model = ('<?xml version="1.0" encoding="UTF-8"?>'
             '<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" '
             'xmlns:slic3rpe="http://schemas.slic3r.org/3mf/2017/06">'
             '<metadata name="slic3rpe:Version3mf">1</metadata>'
             f'<resources>{"".join(res)}</resources><build>{"".join(build)}</build></model>')
    config = '<?xml version="1.0" encoding="UTF-8"?><config>' + "".join(cfg) + "</config>"
    ctypes = ('<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
              '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
              '<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>')
    rels = ('<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>')
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", ctypes)
        z.writestr("_rels/.rels", rels)
        z.writestr("3D/3dmodel.model", model)
        z.writestr("Metadata/Slic3r_PE_model.config", config)
    print(out.name)


def stl_of(n: int) -> Path:
    return Path(glob.glob(str(HERE / f"04V_setor_{n}de4_*.stl"))[0])


def main() -> None:
    for n in range(1, 5):
        write_3mf(HERE / f"04V_setor_{n}de4_suportes.3mf", [(f"setor{n}", stl_of(n), 110.0, 110.0 - SECTOR_CENTER_Y)])
    for plate, (a, b) in (("A", (1, 2)), ("B", (3, 4))):
        write_3mf(HERE / f"04V_mesa{plate}_suportes.3mf",
                  [(f"setor{a}", stl_of(a), 110.0, 65.5 - SECTOR_CENTER_Y),
                   (f"setor{b}", stl_of(b), 110.0, 154.5 - SECTOR_CENTER_Y)])


if __name__ == "__main__":
    main()
