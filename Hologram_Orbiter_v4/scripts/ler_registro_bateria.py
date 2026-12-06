"""Lê o registro de bateria gravado na flash pelo `teste-hall-bateria` do ESP32-C3.

Uso:
    espflash read-flash --chip esp32c3 0x3F0000 0x10000 bat.bin
    python3 scripts/ler_registro_bateria.py bat.bin

Cada amostra tem 8 bytes little-endian:
    u32  0xB7 << 24 | boot << 16 | t_s
    u32  pulsos << 16 | pino_mV
V_bat = pino_mV × 197 / 47 (divisor 150 kΩ / 47 kΩ); 2S LiFe.
Registros 0xB8 (ensaio de rotação, um por segundo com pulso):
    u32  0xB8 << 24 | boot << 16 | t_s
    u32  pulsos << 24 | menor_intervalo << 12 | maior_intervalo   (100 µs)
RPM = 60 / intervalo. Maior ≈ 2 × menor no mesmo segundo = pulso perdido;
menor muito abaixo do típico = pulso dobrado.
Pino ≥ 2850 mV é suspeito: em 2026-12-04 um mau contato no GPIO0 deu 2878 mV
fixo enquanto o multímetro marcava 1,1–1,5 V.
"""

import struct
import sys

DIVISOR = 197 / 47
SATURADO_MV = 2850


def main() -> None:
    data = open(sys.argv[1], "rb").read()
    boot_atual = None
    total = 0
    for off in range(0, len(data) - 7, 8):
        w0, w1 = struct.unpack_from("<II", data, off)
        if w0 == 0xFFFFFFFF:
            break
        if w0 >> 24 == 0xB8:
            boot, t_s = (w0 >> 16) & 0xFF, w0 & 0xFFFF
            n, mn, mx = w1 >> 24, (w1 >> 12) & 0xFFF, w1 & 0xFFF
            if boot != boot_atual:
                boot_atual = boot
                print(f"\n=== boot {boot} ===")
            if mn and mx:
                rpm_max, rpm_min = 600000 / mn, 600000 / mx
                # Num segundo a rotação muda pouco; intervalo que varia mais de 60 %
                # é pulso perdido (maior ≈ 2× típico) ou dobrado (menor ≪ típico).
                nota = "  << INTERVALO IRREGULAR: pulso perdido/dobrado?" if mx > 1.6 * mn else ""
                if mx >= 0xFFF:
                    # Intervalo no teto do registro (≥ 409,5 ms): só dá para dizer "≤ 147 RPM".
                    faixa = "  ≤ 147 RPM (devagar demais p/ o registro)" if mn >= 0xFFF else f"{rpm_min:7.0f}..{rpm_max:7.0f} RPM (máx. no teto)"
                    nota = ""
                else:
                    faixa = f"{rpm_min:7.0f}..{rpm_max:7.0f} RPM"
                print(f"  {t_s:6d}   ROTACAO {n:3d} pulsos/s   {faixa}{nota}")
            else:
                print(f"  {t_s:6d}   ROTACAO {n:3d} pulso(s), sem intervalo")
            total += 1
            continue
        if w0 >> 24 != 0xB7:
            print(f"0x{off:05x}: palavra inesperada 0x{w0:08x}")
            continue
        boot, t_s = (w0 >> 16) & 0xFF, w0 & 0xFFFF
        pulsos, pino = w1 >> 16, w1 & 0xFFFF
        if boot != boot_atual:
            boot_atual = boot
            print(f"\n=== boot {boot} ===")
            print("   t (s)   pino (mV)   bateria (V)   célula (V)   pulsos")
        vbat = pino * DIVISOR / 1000
        nota = "  SUSPEITO (mau contato no GPIO0?)" if pino >= SATURADO_MV else ""
        print(f"  {t_s:6d}   {pino:9d}   {vbat:11.2f}   {vbat / 2:10.2f}   {pulsos:6d}{nota}")
        total += 1
    print(f"\n{total} amostras")


if __name__ == "__main__":
    main()
