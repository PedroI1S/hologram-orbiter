"""Ensaio de vibração C0 com MPU6050 (plano 04): grava pela serial e acha as frequências.

Firmware: `firmware/esp32-base/src/bin/vibracao-mpu.rs` (1 kHz, 921600 baud).

Uso (na pasta Hologram_Orbiter_v4):
    uv run --with pyserial --with numpy --with matplotlib python scripts/ensaio_vibracao.py gravar --rotulo palco_solto_x --segundos 15
    uv run --with numpy --with matplotlib python scripts/ensaio_vibracao.py analisar ensaios/vibracao/<arquivo>.csv
    uv run --with numpy --with matplotlib python scripts/ensaio_vibracao.py autoteste

Cada gravação gera <data>_<rotulo>.csv (t_s, ax_g, ay_g, az_g, gx_dps, gy_dps, gz_dps),
um .png com o sinal e os espectros e um .txt com os picos e a comparação com o plano 04.
"""
from __future__ import annotations

import argparse
import datetime as dt
import glob
import struct
import sys
import time
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[1]
OUT_DIR = ROOT / "ensaios" / "vibracao"
FRAME = struct.Struct("<2sHI6h")  # A5 5A, seq, t_us, ax ay az gx gy gz
SYNC = b"\xa5\x5a"
AXES = ["ax_g", "ay_g", "az_g", "gx_dps", "gy_dps", "gz_dps"]

# Faixas do plano 04 (C0) e do modelo v4.0 (FISICA.json).
BANDS = [
    # nome, faixa de busca (Hz), eixos, faixa esperada, como julgar
    ("Translação do palco", (2.0, 9.0), ["ax_g", "ay_g", "gx_dps", "gy_dps"], (4.0, 5.0)),
    ("Giro (yaw) do palco", (9.0, 20.0), ["gz_dps"], (12.0, 15.0)),
    ("Flexão / balanço combinado", (50.0, 200.0), ["ax_g", "ay_g", "gx_dps", "gy_dps"], (95.0, 200.0)),
]


# ---------------------------------------------------------------------------
# Leitura da serial
# ---------------------------------------------------------------------------

def parse_header(line: str) -> dict:
    out = {}
    for tok in line.split()[1:]:
        if "=" in tok:
            k, v = tok.split("=", 1)
            out[k] = int(v, 16) if v.startswith("0x") else int(v)
    return out


def parse_stream(data: bytes) -> tuple[dict | None, np.ndarray, int]:
    """Separa cabeçalhos de texto e quadros binários. Devolve (cabeçalho, amostras, quadros_perdidos)."""
    header = None
    rows = []
    i = 0
    n = len(data)
    while i < n:
        if data.startswith(b"MPU6050", i) or data.startswith(b"ERRO", i):
            j = data.find(b"\n", i)
            if j < 0:
                break
            line = data[i:j].decode("ascii", "replace").strip()
            if line.startswith("MPU6050"):
                header = parse_header(line)
            else:
                print(line, file=sys.stderr)
            i = j + 1
            continue
        if data.startswith(SYNC, i) and i + FRAME.size <= n:
            _, seq, t_us, *v = FRAME.unpack_from(data, i)
            rows.append((seq, t_us, *v))
            i += FRAME.size
            continue
        i += 1
    if not rows:
        return header, np.zeros((0, 8)), 0
    arr = np.array(rows, dtype=np.int64)
    # seq de 16 bits: desembrulha e conta lacunas.
    seq = np.unwrap(arr[:, 0].astype(float), period=65536)
    lost = int(np.sum(np.clip(np.diff(seq) - 1, 0, None)))
    return header, arr, lost


def to_physical(header: dict, arr: np.ndarray) -> np.ndarray:
    a = header.get("accel_lsb_g", 16384)
    g = header.get("gyro_lsb_dps_x10", 1310) / 10.0
    t_us = np.unwrap(arr[:, 1].astype(float), period=2.0 ** 32)
    t = (t_us - t_us[0]) / 1e6
    out = np.column_stack([t, arr[:, 2:5] / a, arr[:, 5:8] / g])
    return out


def find_port() -> str:
    cands = [p for pat in ("/dev/cu.usbserial*", "/dev/cu.SLAB*", "/dev/cu.wchusbserial*", "/dev/cu.usbmodem*",
                           "/dev/ttyUSB*", "/dev/ttyACM*") for p in glob.glob(pat)]
    if not cands:
        sys.exit("Nenhuma porta da ESP32 encontrada. Conecte o cabo USB ou passe --porta.")
    return cands[0]


def record(port: str, seconds: float, baud: int) -> tuple[dict, np.ndarray, int]:
    import serial  # pyserial

    with serial.Serial(port, baud, timeout=0.2) as ser:
        # Sem reiniciar a placa: DTR/RTS ficam como estão. Espera um cabeçalho (sai a cada 5 s).
        ser.reset_input_buffer()
        buf = bytearray()
        t0 = time.time()
        print(f"Porta {port} @ {baud}. Esperando o cabeçalho do MPU6050 (até 6 s)...")
        while b"MPU6050" not in buf:
            buf += ser.read(4096)
            if b"ERRO" in buf:
                sys.exit(buf.decode("ascii", "replace"))
            if time.time() - t0 > 6.5:
                sys.exit("Sem cabeçalho: confira se o firmware vibracao-mpu está gravado e o baud (921600).")
        buf = buf[buf.index(b"MPU6050"):]
        print(f"Gravando {seconds:.0f} s. Bata agora (e repita a cada ~3 s se quiser várias batidas).")
        t_end = time.time() + seconds
        while time.time() < t_end:
            buf += ser.read(8192)
    header, arr, lost = parse_stream(bytes(buf))
    if header is None or len(arr) == 0:
        sys.exit("Nenhuma amostra recebida.")
    return header, arr, lost


# ---------------------------------------------------------------------------
# Análise
# ---------------------------------------------------------------------------

def spectrum(x: np.ndarray, fs: float, pad: int = 4) -> tuple[np.ndarray, np.ndarray]:
    x = x - np.mean(x)
    w = np.hanning(len(x))
    nfft = 1 << int(np.ceil(np.log2(len(x) * pad)))
    amp = np.abs(np.fft.rfft(x * w, nfft)) * 2.0 / np.sum(w)
    f = np.fft.rfftfreq(nfft, 1.0 / fs)
    return f, amp


def find_taps(data: np.ndarray, fs: float, min_gap_s: float = 1.5) -> list[int]:
    """Índices das batidas: saltos da aceleração muito acima do ruído, separados por min_gap_s."""
    acc = data[:, 1:4] - np.mean(data[:, 1:4], axis=0)
    jerk = np.linalg.norm(np.diff(acc, axis=0), axis=1)
    thr = 12.0 * (np.median(jerk) + 1e-9)
    taps, last = [], -10**9
    for k in np.where(jerk > thr)[0]:
        if k - last >= min_gap_s * fs:
            taps.append(int(k))
            last = k
    return taps


def tap_spectrum(x: np.ndarray, taps: list[int], fs: float, pad: int = 8) -> tuple[np.ndarray, np.ndarray]:
    """Média dos módulos dos espectros de cada batida (janela que só decai no fim).

    Somar as batidas num FFT único cria um pente de interferência entre elas; a média dos
    módulos não. A janela é a metade descendente de um Hann: não apaga o início, onde está a resposta.
    """
    skip = int(0.01 * fs)  # descarta os 10 ms do golpe: ele tem espectro plano e esconde os modos altos
    taps = [s + skip for s in taps]
    ends = taps[1:] + [len(x)]
    seg_len = int(min(e - s for s, e in zip(taps, ends)) - 0.05 * fs)
    seg_len = max(seg_len, int(0.5 * fs))
    nfft = 1 << int(np.ceil(np.log2(seg_len * pad)))
    w = np.hanning(2 * seg_len)[seg_len:]
    acc = None
    for s in taps:
        seg = x[s:s + seg_len]
        if len(seg) < seg_len:
            continue
        pre = x[max(0, s - skip - int(0.2 * fs)):s - skip]
        seg = seg - (np.mean(pre) if len(pre) else seg[-1])
        amp = np.abs(np.fft.rfft(seg * w, nfft)) * 2.0 / np.sum(w)
        acc = amp if acc is None else acc + amp
    return np.fft.rfftfreq(nfft, 1.0 / fs), acc / len(taps)


def refine_peak(f: np.ndarray, amp: np.ndarray, k: int) -> float:
    """Interpolação parabólica do pico em log(amplitude)."""
    if 0 < k < len(amp) - 1:
        a, b, c = np.log(amp[k - 1:k + 2] + 1e-30)
        d = a - 2 * b + c
        if d < 0:
            return float(f[k] + 0.5 * (a - c) / d * (f[1] - f[0]))
    return float(f[k])


def decay_damping(x: np.ndarray, fs: float, f0: float, taps: list[int]) -> float | None:
    """ζ pelo decaimento da envoltória do sinal filtrado em ±15 % de f0, média das batidas."""
    n = len(x)
    X = np.fft.fft(x - np.mean(x))
    f = np.fft.fftfreq(n, 1.0 / fs)
    X[(np.abs(f) < 0.85 * f0) | (np.abs(f) > 1.15 * f0)] = 0.0
    X[f < 0] = 0.0
    env = np.abs(np.fft.ifft(2 * X))
    ends = taps[1:] + [n]
    zetas = []
    for s, e in zip(taps, ends):
        s0 = s + int(max(3.0 / f0, 0.02) * fs)  # deixa o filtro assentar
        seg = env[s0:e - int(0.05 * fs)]
        if len(seg) < int(2.0 / f0 * fs):
            continue
        top = seg.max()
        k1 = np.argmax(seg < 0.15 * top) if np.any(seg < 0.15 * top) else len(seg)
        k0 = int(np.argmax(seg))
        if k1 - k0 < int(1.5 / f0 * fs):
            continue
        tt = np.arange(k0, k1) / fs
        slope = np.polyfit(tt, np.log(seg[k0:k1] + 1e-30), 1)[0]
        if slope < 0:
            zetas.append(-slope / (2 * np.pi * f0))
    return float(np.median(zetas)) if zetas else None


def half_power_q(f: np.ndarray, amp: np.ndarray, k: int) -> float | None:
    """Q pela banda de meia potência (amplitude / √2) em volta do pico k."""
    level = amp[k] / np.sqrt(2.0)
    lo = k
    while lo > 0 and amp[lo] > level:
        lo -= 1
    hi = k
    while hi < len(amp) - 1 and amp[hi] > level:
        hi += 1
    if lo == 0 or hi == len(amp) - 1 or f[hi] <= f[lo]:
        return None
    return float(f[k] / (f[hi] - f[lo]))


def analyze(data: np.ndarray, label: str, out_base: Path | None) -> list[dict]:
    t = data[:, 0]
    fs = (len(t) - 1) / (t[-1] - t[0]) if len(t) > 1 else 1000.0
    results = []
    spectra = {}
    taps = find_taps(data, fs)
    use_taps = len(taps) >= 1 and (t[-1] - t[taps[-1]]) > 0.5
    for i, name in enumerate(AXES):
        spectra[name] = tap_spectrum(data[:, i + 1], taps, fs) if use_taps else spectrum(data[:, i + 1], fs)
    for band, (f0, f1), axes, (e0, e1) in BANDS:
        best = None
        for name in axes:
            f, amp = spectra[name]
            sel = np.where((f >= f0) & (f <= f1))[0]
            if len(sel) == 0:
                continue
            k = sel[np.argmax(amp[sel])]
            # Proeminência: pico contra a mediana da faixa.
            prom = float(amp[k] / (np.median(amp[sel]) + 1e-12))
            f_pk = refine_peak(f, amp, k)
            zeta = decay_damping(data[:, AXES.index(name) + 1], fs, f_pk, taps) if use_taps else None
            q_val = (0.5 / zeta) if zeta else half_power_q(f, amp, k)
            cand = {"faixa": band, "eixo": name, "f_hz": f_pk, "amp": float(amp[k]), "proeminencia": prom,
                    "Q": q_val, "zeta": zeta, "esperado": (e0, e1)}
            if best is None or prom > best["proeminencia"]:
                best = cand
        if best is not None:
            results.append(best)
    mode = f"{len(taps)} batidas detectadas (média por batida)" if use_taps else "sem batidas detectadas: espectro do registro inteiro"
    report = [f"Ensaio: {label}", f"Amostras: {len(t)}  duração: {t[-1] - t[0]:.2f} s  taxa medida: {fs:.1f} Hz", mode,
              "Q = 1/(2ζ), ζ pelo decaimento após cada batida (aproximado).", ""]
    for r in results:
        e0, e1 = r["esperado"]
        q = "—" if r["Q"] is None else f"{r['Q']:.0f}"
        clear = r["proeminencia"] >= 6.0
        rpm = r["f_hz"] * 60.0
        verdict = ""
        if not clear:
            verdict = "pico fraco: bater mais forte / mais perto do eixo, ou o modo não foi excitado"
        elif r["faixa"].startswith("Flexão"):
            if r["f_hz"] >= 95:
                verdict = "OK (≥ 95 Hz)"
            elif r["f_hz"] >= 80:
                verdict = f"ATENÇÃO: entre 80 e 95 Hz → limitar a 1600 RPM (3× cruza {r['f_hz'] * 20:.0f} RPM)"
            else:
                verdict = "NÃO GIRAR: abaixo de 80 Hz, investigar fixação/reforço"
        else:
            verdict = "dentro do esperado" if e0 <= r["f_hz"] <= e1 else f"fora do esperado ({e0:g}–{e1:g} Hz)"
        report.append(f"- {r['faixa']}: {r['f_hz']:.2f} Hz ({rpm:.0f} RPM em 1×) no eixo {r['eixo']}, "
                      f"Q ≈ {q}, proeminência {r['proeminencia']:.0f}× → {verdict}")
    text = "\n".join(report)
    print(text)
    if out_base is not None:
        out_base.with_suffix(".txt").write_text(text + "\n", encoding="utf-8")
        plot(data, spectra, results, label, out_base.with_suffix(".png"))
    return results


def plot(data, spectra, results, label, path):
    import matplotlib
    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    fig, axs = plt.subplots(3, 1, figsize=(11, 11))
    t = data[:, 0]
    for i, name in enumerate(AXES[:3]):
        axs[0].plot(t, data[:, i + 1] - np.mean(data[:, i + 1]), lw=0.6, label=name)
    ax2 = axs[0].twinx()
    for i, name in enumerate(AXES[3:]):
        ax2.plot(t, data[:, i + 4] - np.mean(data[:, i + 4]), lw=0.6, ls="--", label=name)
    axs[0].set_xlabel("tempo (s)")
    axs[0].set_ylabel("aceleração − média (g)")
    ax2.set_ylabel("giro − média (°/s)")
    axs[0].legend(loc="upper left", fontsize=8)
    ax2.legend(loc="upper right", fontsize=8)
    axs[0].set_title(label)
    # Amplitudes absolutas: aceleração (g) à esquerda, giro (°/s) à direita, ambos em log.
    for ax, gyro_names, fmax in ((axs[1], ["gz_dps"], 30), (axs[2], ["gx_dps", "gy_dps"], 250)):
        axg = ax.twinx()
        for name in AXES[:3]:
            f, amp = spectra[name]
            sel = (f > 0.5) & (f <= fmax)
            ax.semilogy(f[sel], amp[sel], lw=0.8, label=name)
        for name, color in zip(gyro_names, ("tab:red", "tab:purple")):
            f, amp = spectra[name]
            sel = (f > 0.5) & (f <= fmax)
            axg.semilogy(f[sel], amp[sel], lw=0.8, ls="--", color=color, label=name)
        for r in results:
            if r["f_hz"] <= fmax:
                ax.axvline(r["f_hz"], color="k", lw=0.6, ls=":")
                ax.annotate(f"{r['f_hz']:.1f} Hz", (r["f_hz"], 1.0), xycoords=("data", "axes fraction"),
                            fontsize=8, ha="center", va="bottom")
        ax.set_xlabel("frequência (Hz)")
        ax.set_ylabel("aceleração (g)")
        axg.set_ylabel("giro (°/s)")
        ax.set_xlim(0, fmax)
        ax.legend(loc="upper left", fontsize=8)
        axg.legend(loc="upper right", fontsize=8)
    axs[1].set_title("0–30 Hz: translação e giro do palco")
    axs[2].set_title("0–250 Hz: flexão / balanço")
    fig.tight_layout()
    fig.savefig(path, dpi=110)
    plt.close(fig)


def save_csv(data: np.ndarray, path: Path) -> None:
    np.savetxt(path, data, delimiter=",", header="t_s," + ",".join(AXES), comments="", fmt="%.6f")


# ---------------------------------------------------------------------------

def cmd_gravar(args):
    port = args.porta or find_port()
    header, arr, lost = record(port, args.segundos, args.baud)
    data = to_physical(header, arr)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    stamp = dt.datetime.now().strftime("%Y-%m-%d_%H%M%S")
    base = OUT_DIR / f"{stamp}_{args.rotulo}"
    save_csv(data, base.with_suffix(".csv"))
    print(f"Cabeçalho: {header}; quadros perdidos: {lost}")
    sat = [AXES[i] for i in range(6) if np.max(np.abs(arr[:, 2 + i])) >= 32000]
    if sat:
        print(f"AVISO: saturou em {sat}. Bater mais fraco ou aumentar ACCEL_FS/GYRO_FS no firmware.")
    analyze(data, args.rotulo, base)
    print(f"Arquivos: {base}.csv / .png / .txt")


def cmd_analisar(args):
    path = Path(args.arquivo)
    data = np.loadtxt(path, delimiter=",", skiprows=1)
    analyze(data, path.stem, path.with_suffix(""))


def cmd_autoteste(_args):
    """Gera um fluxo binário sintético com modos conhecidos e confere o parser e a análise."""
    rng = np.random.default_rng(1)
    fs, dur = 1000.0, 12.0
    n = int(fs * dur)
    t = np.arange(n) / fs
    sig = np.zeros((n, 6))
    for tap in (1.0, 5.0, 9.0):
        m = t >= tap
        tt = t[m] - tap
        sig[m, 0] += 0.20 * np.exp(-2 * np.pi * 4.4 * 0.03 * tt) * np.sin(2 * np.pi * 4.4 * tt)
        sig[m, 0] += 0.05 * np.exp(-2 * np.pi * 98 * 0.02 * tt) * np.sin(2 * np.pi * 98 * tt)
        sig[m, 5] += 8.0 * np.exp(-2 * np.pi * 13.1 * 0.02 * tt) * np.sin(2 * np.pi * 13.1 * tt)
        k0 = int(tap * fs)
        sig[k0:k0 + 2, 0] += 0.6  # o golpe em si: 2 ms de pancada
    sig[:, 2] += 1.0
    sig += rng.normal(0, [0.004, 0.004, 0.004, 0.05, 0.05, 0.05], size=sig.shape)
    raw = np.column_stack([sig[:, :3] * 16384, sig[:, 3:] * 131.0]).round().clip(-32768, 32767).astype(int)
    stream = bytearray(b"lixo\x00\x01MPU6050 whoami=0x68 taxa_hz=1000 dlpf=1 accel_lsb_g=16384 gyro_lsb_dps_x10=1310 quadro=20\n")
    for k in range(n):
        if k == 5000:
            continue  # um quadro perdido
        stream += FRAME.pack(SYNC, k & 0xFFFF, int(t[k] * 1e6), *raw[k])
    header, arr, lost = parse_stream(bytes(stream))
    assert header["accel_lsb_g"] == 16384 and lost == 1, (header, lost)
    data = to_physical(header, arr)
    assert len(find_taps(data, 1000.0)) == 3
    res = {r["faixa"]: r["f_hz"] for r in analyze(data, "autoteste", None)}
    assert abs(res["Translação do palco"] - 4.4) < 0.08, res
    assert abs(res["Giro (yaw) do palco"] - 13.1) < 0.1, res
    assert abs(res["Flexão / balanço combinado"] - 98) < 0.5, res
    q = {r["faixa"]: r["Q"] for r in analyze(data, "autoteste (Q)", None)}
    assert 12 < q["Translação do palco"] < 22 and 18 < q["Giro (yaw) do palco"] < 32, q  # verdadeiros: 16,7 e 25
    print("autoteste OK")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gravar")
    g.add_argument("--rotulo", required=True, help="ex.: palco_solto_bate_x, torre_topo_travado")
    g.add_argument("--segundos", type=float, default=15.0)
    g.add_argument("--porta")
    g.add_argument("--baud", type=int, default=921600)
    g.set_defaults(func=cmd_gravar)
    a = sub.add_parser("analisar")
    a.add_argument("arquivo")
    a.set_defaults(func=cmd_analisar)
    s = sub.add_parser("autoteste")
    s.set_defaults(func=cmd_autoteste)
    args = p.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
