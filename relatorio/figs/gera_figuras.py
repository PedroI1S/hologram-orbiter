# -*- coding: utf-8 -*-
"""Figuras do relatório final (saída em PDF vetorial).

Uso: uv run --with numpy --with matplotlib python relatorio/figs/gera_figuras.py
"""
import math
import os
from datetime import date

import numpy as np
import matplotlib
matplotlib.use('Agg')
import matplotlib.pyplot as plt
import matplotlib.dates as mdates

plt.rcParams.update({
    'font.family': 'sans-serif',
    'font.sans-serif': ['Helvetica', 'Arial', 'DejaVu Sans'],
    'font.size': 8,
    'axes.linewidth': 0.7,
    'axes.labelsize': 8,
    'xtick.labelsize': 7.5,
    'ytick.labelsize': 7.5,
    'legend.fontsize': 7,
    'lines.linewidth': 1.4,
})

AZUL = '#1f4e79'
LARANJA = '#c55a11'
VERDE = '#2e7d32'
VERMELHO = '#b71c1c'
CINZA = '#888888'

OUT = os.path.dirname(os.path.abspath(__file__))

# Modelo médio do acionamento (Hologram_Orbiter_v4/CAD/physics.py, FISICA.json):
# duty·V = Kt·ω + R·I_d·(ω/ω_1800)²,  duty = (pulso − 1148)/684
KT = 60 / (2 * math.pi * 750)          # N·m/A, AX-2810Q 750KV
R = 0.225                              # Ω/fase, medido 13/11/2026
TD = 0.05143887760730057               # N·m, arrasto de projeto a 1800 rpm
W1800 = 1800 * 2 * math.pi / 60
ID = TD / KT


def rpm_modelo(pulso, v):
    duty = (pulso - 1148) / 684
    a = R * ID / W1800 ** 2
    w = (-KT + np.sqrt(KT * KT + 4 * a * duty * v)) / (2 * a)
    return w * 60 / (2 * math.pi)


def torque_ensaio(rpm, v, pulso=1250):
    """Torque de arrasto implícito no ponto medido, pelo mesmo modelo."""
    w = rpm * 2 * math.pi / 60
    duty = (pulso - 1148) / 684
    i = (duty * v - KT * w) / R
    return KT * i


# ---------------------------------------------------------------
# Figura 1: (a) pulso × rotação, modelo e medição, com zonas de ressonância
#           (b) torque de arrasto × rotação, projeto e extrapolação do ensaio
# ---------------------------------------------------------------
fig, (ax1, ax2) = plt.subplots(1, 2, figsize=(7.0, 2.75))

pulso = np.linspace(1150, 1400, 300)
ax1.plot(pulso, rpm_modelo(pulso, 10.4), color=AZUL, ls='-', label='modelo, 10,4 V')
for (lo, hi, txt) in [(223, 302, 'translação 1×'), (645, 873, 'giro do palco 1×'),
                      (1518, 2054, 'balanço+torre 3×')]:
    ax1.axhspan(lo, hi, color=LARANJA, alpha=0.13, lw=0)
    ax1.text(1153, lo + 25 if lo > 1000 else (lo + hi) / 2, txt, fontsize=6.2, color=LARANJA,
             va='bottom' if lo > 1000 else 'center')
ax1.axhline(1800, color=VERDE, lw=0.9, ls='-.')
ax1.text(1153, 1830, 'projeto: 1800 rpm', fontsize=6.5, color=VERDE, ha='left', va='bottom')
ax1.plot([1250], [660], 'o', color=VERMELHO, ms=5, zorder=5, label='medido (07/12)')
ax1.annotate('1250 µs: 660 rpm\n(33 FPS, 5–10 min)', xy=(1250, 660), xytext=(1290, 330),
             fontsize=6.6, arrowprops=dict(arrowstyle='->', lw=0.7))
ax1.axvline(1300, color=CINZA, lw=0.8, ls=':')
ax1.text(1303, 120, 'teto atual\n1300 µs', fontsize=6.2, color=CINZA)
ax1.set_xlim(1150, 1400)
ax1.set_ylim(0, 2300)
ax1.set_xlabel('Pulso do ESC [µs]')
ax1.set_ylabel('Rotação [rpm]')
ax1.set_title('(a) comando × rotação', fontsize=8)
ax1.legend(loc='center right', frameon=False, bbox_to_anchor=(1.0, 0.52))
ax1.grid(alpha=0.25, lw=0.5)

rpm = np.linspace(0, 2000, 300)
ax2.plot(rpm, TD * (rpm / 1800) ** 2 * 1000, color=AZUL, label='arrasto de projeto')
t10 = t12 = torque_ensaio(660, 10.4)
ax2.plot(rpm, t10 * (rpm / 660) ** 2 * 1000, color=VERMELHO, ls='--',
         label='hipótese: extrapolado do ensaio ($\\propto n^2$)')
ax2.plot([660], [t10 * 1000], 'o', color=VERMELHO, ms=4.5)
ax2.axvline(1800, color=VERDE, lw=0.9, ls='-.')
ax2.axhline(8 * KT * 1000, color=CINZA, lw=0.8, ls=':')
ax2.text(60, 8 * KT * 1000 + 6, 'teto de 8 A de fase', fontsize=6.3, color=CINZA)
ax2.text(1780, 300, '≈%.0f mN·m' % (t10 * (1800 / 660) ** 2 * 1000),
         fontsize=6.6, color=VERMELHO, ha='right')
ax2.text(1780, 62, '51 mN·m', fontsize=6.6, color=AZUL, ha='right')
ax2.set_xlim(0, 2000)
ax2.set_ylim(0, 420)
ax2.set_xlabel('Rotação [rpm]')
ax2.set_ylabel('Torque de arrasto [mN·m]')
ax2.set_title('(b) arrasto previsto × indicado pelo ensaio', fontsize=8)
ax2.legend(loc='upper left', frameon=False)
ax2.grid(alpha=0.25, lw=0.5)

fig.tight_layout()
fig.savefig(os.path.join(OUT, 'acionamento.pdf'))
plt.close(fig)

# ---------------------------------------------------------------
# Figura 2: linha do tempo, planejado × realizado
# ---------------------------------------------------------------
d = lambda m, dd: date(2026, m, dd)
marcos = [
    (d(9, 2), 'v3.0: CAD paramétrico e\nrevisão independente', 0),
    (d(9, 8), 'proposta entregue', 1),
    (d(9, 21), 'SPI Quad e ESP32 na base', 0),
    (d(10, 14), 'furação do motor em cruz', 1),
    (d(10, 19), 'primeiro giro do motor\n(firmware Rust da base)', 0),
    (d(10, 27), 'ruptura do braço\nno chute de partida', 1),
    (d(10, 30), 'oscilação a 1300 µs;\ntorre maciça', 0),
    (d(11, 13), 'AX-2810Q e base\nem paralelogramo', 1),
    (d(11, 14), 'v4.0 promovida', 0),
    (d(11, 24), 'base 04V em 4 setores', 1),
    (d(12, 4), 'Hall e bateria\nno rotor', 0),
    (d(12, 6), 'portal Wi-Fi e POV', 1),
    (d(12, 7), '1250 µs, 33 FPS\n5–10 min', 0),
]
fig, ax = plt.subplots(figsize=(7.0, 3.0))
x0 = lambda dt: mdates.date2num(dt)
ax.barh(4.3, (d(11, 9) - d(9, 8)).days, left=x0(d(9, 8)), height=0.45, color=AZUL, alpha=0.35)
ax.text(x0(d(9, 9)), 4.3, 'planejado (proposta): 08/09 – 09/11', fontsize=6.8, va='center')
ax.barh(3.65, (d(12, 7) - d(9, 2)).days, left=x0(d(9, 2)), height=0.45, color=LARANJA, alpha=0.35)
ax.text(x0(d(9, 3)), 3.65, 'realizado: 02/09 – 07/12 (+4 semanas)', fontsize=6.8, va='center')
ax.axhline(0, color='black', lw=0.8)
niveis = [1.0, -1.0, 2.2, -2.2]
for k, (dt, txt, _) in enumerate(marcos):
    x = x0(dt)
    y = niveis[k % 4]
    cor = VERMELHO if ('ruptura' in txt or 'oscila' in txt) else 'black'
    ax.plot([x, x], [0, y], color=cor, lw=0.6)
    ax.plot([x], [0], 'o', color=cor, ms=2.8)
    ax.text(x, y + (0.08 if y > 0 else -0.08), txt.replace('\n', ' ') if False else txt,
            fontsize=5.7, ha='center', va='bottom' if y > 0 else 'top', color=cor)
ax.axvline(x0(d(11, 9)), color=AZUL, lw=0.8, ls='--')
ax.set_ylim(-3.2, 4.7)
ax.set_yticks([])
meses = {9: 'set', 10: 'out', 11: 'nov', 12: 'dez'}
ax.set_xticks([x0(d(m, 1)) for m in (9, 10, 11, 12)])
ax.set_xticklabels(['%s/2026' % meses[m] for m in (9, 10, 11, 12)])
ax.xaxis.set_minor_locator(mdates.WeekdayLocator(byweekday=0))
ax.set_xlim(x0(d(8, 26)), x0(d(12, 16)))
for sp in ('left', 'right', 'top'):
    ax.spines[sp].set_visible(False)
fig.tight_layout()
fig.savefig(os.path.join(OUT, 'linha_do_tempo.pdf'))
plt.close(fig)
print('ok', round(t10 * 1000, 1), round(t12 * 1000, 1),
      round(t10 * (1800 / 660) ** 2 * 1000), round(t12 * (1800 / 660) ** 2 * 1000))
